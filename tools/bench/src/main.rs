//! `terrane-bench` (Q1a): times the M0 kernels of terrane-core and the light kernels of
//! terrane-light (L1) at 1, 2 and 4 threads and writes
//! `baseline.json` and `baseline.md` (the table against plan section 2.9).
//!
//! ```sh
//! tools/agent-env.sh Q1a -- cargo run --release -j 3 --manifest-path tools/bench/Cargo.toml -- \
//!     --out docs/perf/m0 [--quick] [--only <substring>] [--max-load <l>]
//! ```
//!
//! `--quick` runs every kernel three times (a smoke test; never record it). `--only` keeps the
//! kernels whose name or group contains the text. `--max-load` waits (up to 10 minutes per kernel)
//! until the 1-minute load average is below the value before timing a kernel, because other builds
//! on the machine change the numbers; the load seen is recorded with every measurement.
//! `--max-foreign` (default 0.25 cores) and `--attempts` (default 30): a point during which other
//! processes used more CPU than that is timed again after 10 s, up to `attempts` times; the
//! quietest attempt is kept and its foreign CPU use is recorded.

use std::hint::black_box;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use glam::DVec3;
use terrane_bench::{
    Class, CpuProbe, KernelResult, Machine, Report, THREADS, ThreadRun, TimeCfg, load_1min,
    measure, parse_cpu_model, parse_mem_gb,
};
use terrane_core::ctx::Quality;
use terrane_core::eval::threads::{EvalPool, available_cores};
use terrane_core::field::{Field, FieldKind};
use terrane_core::noise::cellular::cellular2;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, render};
use terrane_core::noise::value::{Freq, NoiseKey, lattice2};
use terrane_core::noise::warp::Warp;
use terrane_core::ops::flow::priority_flood::{Grid, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{HashKey, MFD_EXPONENT, Router, mfd, route};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{blur, fmath, gradient, hash::hash_unit, par, pyramid};
use terrane_core::region::Region;
use terrane_core::tile::codec::{self, Codec};
use terrane_core::tile::store::{LayerSpec, StoreManifest, StoreOptions, TileKey, TileStore};
use terrane_light::horizon::{CoarseHeights, HorizonParams, horizon_scan};
use terrane_light::pick::Picker;
use terrane_light::pyramid::MaxPyramid;
use terrane_light::sky::{Atmosphere, SkyTable};
use terrane_light::sun_pos::SunDir;
use terrane_light::sun_sweep::{CoarseShadow, SUN_DISC_RADIUS_DEG, SunShadowParams, sun_shadow};

/// Side of the square fields most kernels run on.
const SIZE: u32 = 1024;
/// Tiles per codec and store run (one tile per job, so the thread counts have work to share).
const TILES: u32 = 8;
/// Side of one tile in the codec and store runs.
const TILE: u32 = 1024;

type Run<'a> = Box<dyn FnMut() -> Result<(), String> + Send + 'a>;

struct Kernel<'a> {
    group: &'static str,
    name: &'static str,
    what: String,
    class: Class,
    pixels: u64,
    bytes: u64,
    ns_px_estimate: Option<[f64; 2]>,
    note: &'static str,
    run: Run<'a>,
}

struct Args {
    out: PathBuf,
    quick: bool,
    only: Option<String>,
    max_load: Option<f64>,
    max_foreign: f64,
    attempts: u32,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        out: PathBuf::from("docs/perf/m0"),
        quick: false,
        only: None,
        max_load: None,
        max_foreign: 0.25,
        attempts: 30,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" => a.out = PathBuf::from(it.next().ok_or("--out needs a directory")?),
            "--quick" => a.quick = true,
            "--only" => a.only = Some(it.next().ok_or("--only needs a text")?),
            "--max-load" => {
                let v = it.next().ok_or("--max-load needs a number")?;
                a.max_load = Some(v.parse().map_err(|_| format!("bad --max-load {v}"))?);
            }
            "--max-foreign" => {
                let v = it.next().ok_or("--max-foreign needs a number")?;
                a.max_foreign = v.parse().map_err(|_| format!("bad --max-foreign {v}"))?;
            }
            "--attempts" => {
                let v = it.next().ok_or("--attempts needs a number")?;
                a.attempts = v
                    .parse::<u32>()
                    .map_err(|_| format!("bad --attempts {v}"))?
                    .max(1);
            }
            "--help" | "-h" => {
                return Err(
                    "usage: terrane-bench [--out <dir>] [--quick] [--only <text>] \
                            [--max-load <load>] [--max-foreign <cores>] [--attempts <n>]"
                        .into(),
                );
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

fn e2s(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// A height field with broad value-noise relief and fine hash detail, on `region`.
fn terrain(region: Region) -> Field {
    Field::from_fn(FieldKind::Height, region, |x, y, _| {
        let mut v = 0.0f64;
        let mut amp = 60.0f64;
        let mut cell = 128.0f64;
        for o in 0..5 {
            let fx = (x as f64 + 0.5) / cell;
            let fy = (y as f64 + 0.5) / cell;
            let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
            let (tx, ty) = (fx - ix as f64, fy - iy as f64);
            let ux = tx * tx * (3.0 - 2.0 * tx);
            let uy = ty * ty * (3.0 - 2.0 * ty);
            let h = |a: i64, b: i64| hash_unit(9, o, a, b, 0) as f64;
            let a = h(ix, iy) * (1.0 - ux) + h(ix + 1, iy) * ux;
            let b = h(ix, iy + 1) * (1.0 - ux) + h(ix + 1, iy + 1) * ux;
            v += amp * (a * (1.0 - uy) + b * uy);
            amp *= 0.5;
            cell *= 0.5;
        }
        (v + y as f64 * 0.05 + 0.3 * hash_unit(8, 0, x as i64, y as i64, 0) as f64) as f32
    })
}

/// Plan rule 11: pointwise nodes at most 100 ns per pixel per core (an upper bound, written as
/// `[100, 100]`).
const POINTWISE_TARGET: Option<[f64; 2]> = Some([100.0, 100.0]);
/// Plan B1: lz4 at 400 MB/s of f32 input = 10 ns per value (upper bound).
const LZ4_TARGET: Option<[f64; 2]> = Some([10.0, 10.0]);

fn kernels<'a>(
    height: &'a Field,
    flow_t: &'a Field,
    tiles: &'a [Field],
    store: &'a TileStore,
    keys: &'a [(u32, u32)],
) -> Result<Vec<Kernel<'a>>, String> {
    let px = SIZE as u64 * SIZE as u64;
    let out = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
    let mut v: Vec<Kernel<'a>> = Vec::new();
    // The LOD path of the low-pass reads a wider source than the exact blur.
    let lp_plan = blur::low_pass_plan(64.0, out);
    let lp_src = terrain(lp_plan.region().refine(1 << lp_plan.lod()));

    // ---- blur and filters (E2)
    for (name, sigma) in [
        ("blur_gaussian_sigma4", 4.0),
        ("blur_gaussian_sigma16", 16.0),
    ] {
        v.push(Kernel {
            group: "blur",
            name,
            what: format!("ops::blur::gaussian, sigma {sigma} m at 1 m/px, {SIZE}^2 out"),
            class: Class::Halo,
            pixels: px,
            bytes: 0,
            ns_px_estimate: None,
            note: "separable, row bands through ops::par",
            run: Box::new(move || {
                black_box(blur::gaussian(height, out, sigma).map_err(e2s)?);
                Ok(())
            }),
        });
    }
    v.push(Kernel {
        group: "blur",
        name: "low_pass_sigma64",
        what: format!("ops::blur::low_pass (LOD path), sigma 64 m, {SIZE}^2 out"),
        class: Class::Halo,
        pixels: px,
        bytes: 0,
        ns_px_estimate: None,
        note: "pyramid + coarse blur + upsample",
        run: Box::new(move || {
            black_box(blur::low_pass(&lp_src, out, 64.0).map_err(e2s)?);
            Ok(())
        }),
    });
    v.push(Kernel {
        group: "blur",
        name: "gradient_horn",
        what: format!("ops::gradient::gradient (Horn 3x3), {SIZE}^2 out"),
        class: Class::Halo,
        pixels: px,
        bytes: 0,
        ns_px_estimate: None,
        note: "3x3 window per pixel",
        run: Box::new(move || {
            black_box(gradient::gradient(height, out).map_err(e2s)?);
            Ok(())
        }),
    });

    // ---- noise (E3)
    let key = NoiseKey::new(1, 2);
    for (name, basis) in [
        ("fbm8_value", Basis::Value),
        ("fbm8_gradient", Basis::Gradient),
        ("fbm8_simplex", Basis::Simplex),
    ] {
        let plan = Fbm::new(key, basis, FbmMode::Standard, 128.0, 8, 2.0, 0.5)
            .map_err(e2s)?
            .plan()
            .map_err(e2s)?;
        let mut f = Field::new(FieldKind::Height, out);
        v.push(Kernel {
            group: "noise",
            name,
            what: format!("fBm 8 octaves, period 128 m, {SIZE}^2"),
            class: Class::Pointwise,
            pixels: px,
            bytes: 0,
            ns_px_estimate: POINTWISE_TARGET,
            note: "",
            run: Box::new(move || {
                render(&mut f, |w| plan.eval(w)).map_err(e2s)?;
                black_box(f.data()[0]);
                Ok(())
            }),
        });
    }
    {
        let freq = Freq::from_period_m(16.0).map_err(e2s)?;
        let mut f = Field::new(FieldKind::Height, out);
        v.push(Kernel {
            group: "noise",
            name: "cellular_f1",
            what: format!("cellular F1, period 16 m, {SIZE}^2"),
            class: Class::Pointwise,
            pixels: px,
            bytes: 0,
            ns_px_estimate: POINTWISE_TARGET,
            note: "",
            run: Box::new(move || {
                render(&mut f, |w| cellular2(key, &lattice2(w, freq), 1.0).f1).map_err(e2s)?;
                black_box(f.data()[0]);
                Ok(())
            }),
        });
    }
    {
        let base =
            Fbm::new(key, Basis::Gradient, FbmMode::Standard, 128.0, 4, 2.0, 0.5).map_err(e2s)?;
        let warp = Warp::new(&base, 30.0, 1).map_err(e2s)?;
        let plan = base.plan().map_err(e2s)?;
        let mut f = Field::new(FieldKind::Height, out);
        v.push(Kernel {
            group: "noise",
            name: "warp1_fbm4_gradient",
            what: format!("one warp of a 4-octave gradient fBm, {SIZE}^2"),
            class: Class::Pointwise,
            pixels: px,
            bytes: 0,
            ns_px_estimate: POINTWISE_TARGET,
            note: "",
            run: Box::new(move || {
                render(&mut f, |w| plan.eval(warp.apply(w))).map_err(e2s)?;
                black_box(f.data()[0]);
                Ok(())
            }),
        });
    }

    // ---- flow (E4)
    let grid = Grid::of(&flow_t.region).map_err(e2s)?;
    let o = Outlets::EDGES;
    v.push(Kernel {
        group: "flow",
        name: "priority_flood",
        what: format!("labelled priority-flood with lake table, {SIZE}^2"),
        class: Class::Sequential,
        pixels: px,
        bytes: 0,
        ns_px_estimate: None,
        note: "sequential by nature; runs on one pool thread",
        run: Box::new(move || {
            black_box(priority_flood(flow_t.data(), grid, &o).map_err(e2s)?);
            Ok(())
        }),
    });
    let flooded = priority_flood(flow_t.data(), grid, &o).map_err(e2s)?;
    let filled = flooded.filled;
    let router = Router::Rho8(HashKey::for_region(1, &flow_t.region, 1));
    let (recv, _) = route(&filled, grid, &o, &router).map_err(e2s)?;
    {
        let filled = filled.clone();
        v.push(Kernel {
            group: "flow",
            name: "route_rho8",
            what: format!("hashed Rho8 receivers + flat resolution, {SIZE}^2"),
            class: Class::FlowAccumulation,
            pixels: px,
            bytes: 0,
            ns_px_estimate: None,
            note: "per-cell steepest neighbour is parallel; the flat pass is sequential",
            run: Box::new(move || {
                black_box(route(&filled, grid, &o, &router).map_err(e2s)?);
                Ok(())
            }),
        });
    }
    {
        let recv = recv.clone();
        v.push(Kernel {
            group: "flow",
            name: "stack_accumulate_d",
            what: format!("topological stack + single-receiver accumulation, {SIZE}^2"),
            class: Class::FlowAccumulation,
            pixels: px,
            bytes: 0,
            ns_px_estimate: None,
            note: "sequential (order-dependent)",
            run: Box::new(move || {
                let st = recv.stack().map_err(e2s)?;
                black_box(recv.accumulate(&st, None).map_err(e2s)?);
                Ok(())
            }),
        });
    }
    v.push(Kernel {
        group: "flow",
        name: "mfd_accumulate",
        what: format!("MFD weights + order + accumulation, {SIZE}^2"),
        class: Class::FlowAccumulation,
        pixels: px,
        bytes: 0,
        ns_px_estimate: None,
        note: "weights in parallel, order and accumulation sequential",
        run: Box::new(move || {
            let m = mfd(&filled, &recv, &o, MFD_EXPONENT).map_err(e2s)?;
            let ord = m.order().map_err(e2s)?;
            black_box(m.accumulate(&ord, None).map_err(e2s)?);
            Ok(())
        }),
    });

    // ---- tile codecs (B1): TILES tiles of TILE^2, one tile per job
    let tile_px = TILES as u64 * TILE as u64 * TILE as u64;
    let tile_bytes = tile_px * 4;
    for (codec, name_e, name_d) in [
        (Codec::F32Lz4, "codec_f32lz4_encode", "codec_f32lz4_decode"),
        (
            Codec::F32Zstd,
            "codec_f32zstd_encode",
            "codec_f32zstd_decode",
        ),
        (
            Codec::U16Zstd,
            "codec_u16zstd_encode",
            "codec_u16zstd_decode",
        ),
    ] {
        let fixed = (codec == Codec::U16Zstd).then_some([0.0, 4096.0]);
        let target = if codec == Codec::F32Lz4 {
            LZ4_TARGET
        } else {
            None
        };
        v.push(Kernel {
            group: "tile_codec",
            name: name_e,
            what: format!(
                "encode_tile {} of {TILES} tiles of {TILE}^2 f32, one per job",
                codec.name()
            ),
            class: Class::TiledBuild,
            pixels: tile_px,
            bytes: tile_bytes,
            ns_px_estimate: target,
            note: "one tile is single-threaded; scaling comes from tiles in parallel",
            run: Box::new(move || {
                let r = par::map_chunks(tiles.len(), 1, |c| {
                    c.map(|i| {
                        codec::encode_tile(codec, 1, TILE, TILE, tiles[i].data(), fixed)
                            .map(|(b, _)| b.len())
                    })
                    .sum::<Result<usize, _>>()
                });
                for x in r {
                    black_box(x.map_err(e2s)?);
                }
                Ok(())
            }),
        });
        let encoded: Vec<Vec<u8>> = tiles
            .iter()
            .map(|t| codec::encode_tile(codec, 1, TILE, TILE, t.data(), fixed).map(|(b, _)| b))
            .collect::<Result<_, _>>()
            .map_err(e2s)?;
        v.push(Kernel {
            group: "tile_codec",
            name: name_d,
            what: format!(
                "decode_tile_into {} of {TILES} tiles of {TILE}^2, one per job",
                codec.name()
            ),
            class: Class::TiledBuild,
            pixels: tile_px,
            bytes: tile_bytes,
            ns_px_estimate: target,
            note: "includes a 4 MB output buffer per tile",
            run: Box::new(move || {
                let r = par::map_chunks(encoded.len(), 1, |c| {
                    let mut out = vec![0.0f32; (TILE * TILE) as usize];
                    let mut n = 0usize;
                    for i in c {
                        codec::decode_tile_into(&encoded[i], &mut out)?;
                        n += out.len();
                    }
                    Ok::<usize, codec::CodecError>(n)
                });
                for x in r {
                    black_box(x.map_err(e2s)?);
                }
                Ok(())
            }),
        });
    }

    // ---- tile store (B1): writes and reads of TILES tiles, one per job, page cache warm
    let store_keys: Vec<TileKey> = (0..TILES)
        .map(|i| TileKey::new(0, 0, i % 4, i / 4))
        .collect();
    {
        let store_keys = store_keys.clone();
        v.push(Kernel {
            group: "tile_store",
            name: "store_write_f32lz4",
            what: format!("TileStore::write_tile (encode, temp file, rename) of {TILES} tiles of {TILE}^2, no fsync"),
            class: Class::TiledBuild,
            pixels: tile_px,
            bytes: tile_bytes,
            ns_px_estimate: None,
            note: "sync writes from pool jobs to measure the rate; the engine uses the IO threads",
            run: Box::new(move || {
                let r = par::map_chunks(store_keys.len(), 1, |c| {
                    for i in c {
                        store.write_tile(store_keys[i], tiles[i].clone())?;
                    }
                    Ok::<(), terrane_core::tile::store::TileError>(())
                });
                for x in r {
                    x.map_err(e2s)?;
                }
                Ok(())
            }),
        });
    }
    v.push(Kernel {
        group: "tile_store",
        name: "store_read_f32lz4",
        what: format!(
            "TileStore::read_tile from file (RAM cache off) of {TILES} tiles of {TILE}^2"
        ),
        class: Class::TiledBuild,
        pixels: tile_px,
        bytes: tile_bytes,
        ns_px_estimate: None,
        note: "page cache warm, so this is decode + copy, not the disk",
        run: Box::new(move || {
            let r = par::map_chunks(store_keys.len(), 1, |c| {
                let mut n = 0usize;
                for i in c {
                    n += store.read_tile(store_keys[i])?.data().len();
                }
                Ok::<usize, terrane_core::tile::store::TileError>(n)
            });
            for x in r {
                black_box(x.map_err(e2s)?);
            }
            Ok(())
        }),
    });

    // ---- resample (E1/E2 helpers)
    {
        let src = height
            .crop(&Region::on_grid(1.0, 0, 0, SIZE / 2, SIZE / 2))
            .map_err(e2s)?;
        let coarse = resample(
            &src,
            Region::on_grid(2.0, 0, 0, SIZE / 2, SIZE / 2),
            Filter::Area,
        );
        let fine = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
        v.push(Kernel {
            group: "resample",
            name: "resample_catmull_rom_up2",
            what: format!(
                "ops::resample Catmull-Rom, {}^2 at 2 m to {SIZE}^2 at 1 m",
                SIZE / 2
            ),
            class: Class::Pointwise,
            pixels: px,
            bytes: 0,
            ns_px_estimate: POINTWISE_TARGET,
            note: "row bands through ops::par (M0 close)",
            run: Box::new(move || {
                black_box(resample(&coarse, fine, Filter::CatmullRom));
                Ok(())
            }),
        });
    }
    {
        let dst = Region::on_grid(2.0, 0, 0, SIZE / 2, SIZE / 2);
        v.push(Kernel {
            group: "resample",
            name: "resample_area_down2",
            what: format!(
                "ops::resample area average, {SIZE}^2 at 1 m to {}^2 at 2 m (px = output)",
                SIZE / 2
            ),
            class: Class::Pointwise,
            pixels: px / 4,
            bytes: 0,
            ns_px_estimate: POINTWISE_TARGET,
            note: "row bands through ops::par (M0 close)",
            run: Box::new(move || {
                black_box(resample(height, dst, Filter::Area));
                Ok(())
            }),
        });
    }
    v.push(Kernel {
        group: "resample",
        name: "pyramid_build4",
        what: format!(
            "ops::pyramid::Pyramid::build, 4 levels of 2x box down from {SIZE}^2 (px = input)"
        ),
        class: Class::Pointwise,
        pixels: px,
        bytes: 0,
        ns_px_estimate: POINTWISE_TARGET,
        note: "row bands through ops::par (M0 close); level 0 is copied on the calling thread",
        run: Box::new(move || {
            black_box(pyramid::Pyramid::build(height, 4).map_err(e2s)?);
            Ok(())
        }),
    });
    {
        let coarse = resample(
            height,
            Region::on_grid(4.0, 0, 0, SIZE / 4, SIZE / 4),
            Filter::Area,
        );
        v.push(Kernel {
            group: "resample",
            name: "residual_transfer_4x",
            what: format!(
                "ops::pyramid::residual_transfer (DeltaOf rule), {}^2 at 4 m onto {SIZE}^2 at 1 m",
                SIZE / 4
            ),
            class: Class::Pointwise,
            pixels: px,
            bytes: 0,
            ns_px_estimate: POINTWISE_TARGET,
            note: "area down + Catmull-Rom up + two pointwise passes, row bands through ops::par (M0 close)",
            run: Box::new(move || {
                black_box(pyramid::residual_transfer(height, &coarse).map_err(e2s)?);
                Ok(())
            }),
        });
    }
    v.push(Kernel {
        group: "resample",
        name: "pyramid_downsample2",
        what: format!("ops::pyramid::downsample by 2 of {SIZE}^2 (px = input)"),
        class: Class::Pointwise,
        pixels: px,
        bytes: 0,
        ns_px_estimate: POINTWISE_TARGET,
        note: "row bands through ops::par (M0 close)",
        run: Box::new(move || {
            black_box(pyramid::downsample(height, 2).map_err(e2s)?);
            Ok(())
        }),
    });

    // ---- ops::par (MT1a)
    v.push(Kernel {
        group: "par",
        name: "par_map_reduce_sum",
        what: format!("par::map_reduce sum of {SIZE}^2 f32 in row bands"),
        class: Class::Pointwise,
        pixels: px,
        bytes: px * 4,
        ns_px_estimate: None,
        note: "pure memory read; bandwidth-bound",
        run: Box::new(move || {
            black_box(par::map_reduce(
                SIZE,
                |rows| {
                    let mut s = 0.0f32;
                    for y in rows {
                        s += height.row(y).iter().sum::<f32>();
                    }
                    s
                },
                |a, b| a + b,
            ));
            Ok(())
        }),
    });
    {
        let mut f = Field::new(FieldKind::Height, out);
        v.push(Kernel {
            group: "par",
            name: "par_for_rows_mut_sin_exp",
            what: format!("par::for_rows_mut, fmath sin * exp per pixel, {SIZE}^2"),
            class: Class::Pointwise,
            pixels: px,
            bytes: 0,
            ns_px_estimate: POINTWISE_TARGET,
            note: "",
            run: Box::new(move || {
                par::for_rows_mut(&mut f, |rows, vals| {
                    let w = SIZE as usize;
                    for (k, y) in rows.enumerate() {
                        let s = height.row(y);
                        for x in 0..w {
                            vals[k * w + x] = fmath::sin(s[x] * 0.06) * fmath::exp(-s[x] * 0.01);
                        }
                    }
                });
                black_box(f.data()[0]);
                Ok(())
            }),
        });
    }
    v.push(Kernel {
        group: "par",
        name: "par_sort_by_key_1m",
        what: "par::sort_by_key of 1,000,000 (u32, u32) pairs (px = elements)".into(),
        class: Class::None,
        pixels: keys.len() as u64,
        bytes: 0,
        ns_px_estimate: None,
        note: "stable parallel sort; includes the copy of the input",
        run: Box::new(move || {
            let mut k = keys.to_vec();
            par::sort_by_key(&mut k, |p| p.0);
            black_box(k[0]);
            Ok(())
        }),
    });
    Ok(v)
}

/// Plan 2.6: horizon scan at 8K full resolution in 1-3 minutes on 4 cores (estimate):
/// 60..180 s * 4 threads / 8192^2 px = 3576..10729 ns per pixel per thread.
const HORIZON_TARGET: Option<[f64; 2]> = Some([
    60e9 * 4.0 / (8192.0 * 8192.0),
    180e9 * 4.0 / (8192.0 * 8192.0),
]);
/// Output side of the horizon scan runs (the input carries a 256 px halo).
const HSIZE: u32 = 512;
/// Rays per picking run.
const RAYS: u64 = 1000;

/// Inputs of the light kernels (L1), built once.
struct LightInputs {
    /// HSIZE^2 output plus a 256 px halo (the tile input of the horizon scan).
    padded: Field,
    /// SIZE^2 plus a 256 px halo (the tile input of the windowed sun sweep).
    padded_big: Field,
    /// SIZE^2 without halo.
    big: Field,
    /// Context field at 4 m/px around the padded SIZE^2 area (the `ctx.coarse` of a node).
    coarse: Field,
    coarse_heights: CoarseHeights,
    coarse_shadow: CoarseShadow,
    picker: Picker,
    sun: SunDir,
}

fn light_inputs() -> Result<LightInputs, String> {
    let big_r = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
    let padded_big = terrain(big_r.expand_px(256));
    // The context field: a fine terrain over the padded area plus 1024 px on every side
    // (aligned to 4), downsampled by 4, so a 1000 m scan radius stays inside it.
    let wide = terrain(big_r.expand_px(256 + 1024));
    let coarse = pyramid::downsample(&wide, 4).map_err(e2s)?;
    drop(wide);
    let sun = SunDir::new(237.0, 18.0);
    Ok(LightInputs {
        padded: terrain(Region::on_grid(1.0, 0, 0, HSIZE, HSIZE).expand_px(256)),
        big: terrain(big_r),
        coarse_heights: CoarseHeights::new(&coarse).map_err(e2s)?,
        coarse_shadow: CoarseShadow::compute(&coarse, sun, SUN_DISC_RADIUS_DEG, None)
            .map_err(e2s)?,
        picker: Picker::new(&padded_big).map_err(e2s)?,
        padded_big,
        coarse,
        sun,
    })
}

fn light_kernels(li: &LightInputs) -> Vec<Kernel<'_>> {
    let px = SIZE as u64 * SIZE as u64;
    let hpx = HSIZE as u64 * HSIZE as u64;
    let big_r = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
    let hout = Region::on_grid(1.0, 0, 0, HSIZE, HSIZE);
    let mut v: Vec<Kernel<'_>> = Vec::new();
    v.push(Kernel {
        group: "light",
        name: "light_max_pyramid",
        what: format!("terrane_light::pyramid::MaxPyramid::build of {SIZE}^2 (all levels)"),
        class: Class::Pointwise,
        pixels: px,
        bytes: 0,
        ns_px_estimate: None,
        note: "L1; per-level row bands through ops::par; memory bound, no ns/px target in the plan",
        run: Box::new(move || {
            black_box(MaxPyramid::build(&li.big, 0).map_err(e2s)?);
            Ok(())
        }),
    });
    for (name, q, est, what) in [
        (
            "horizon_scan_final",
            Quality::Final,
            HORIZON_TARGET,
            "Final: full resolution, 16 near directions",
        ),
        (
            "horizon_scan_preview",
            Quality::Preview,
            None,
            "Preview: half resolution, 16 near directions",
        ),
        (
            "horizon_scan_draft",
            Quality::Draft,
            None,
            "Draft: half resolution, 8 near directions",
        ),
    ] {
        let p = HorizonParams::for_quality(q, 1000.0).with_halo(256);
        v.push(Kernel {
            group: "light",
            name,
            what: format!(
                "terrane_light::horizon::horizon_scan, {what}, radius 1000 m at 1 m/px, \
                 halo 256 px + coarse far field at 4 m/px, {HSIZE}^2 out"
            ),
            class: Class::HorizonScan,
            pixels: hpx,
            bytes: 0,
            ns_px_estimate: est,
            note: if est.is_some() {
                "L1; the plan's ns/px target is for 8K full resolution (1-3 min on 4 cores)"
            } else {
                "L1; half resolution: no ns/px target in the plan (the 1-3 min target is for full resolution)"
            },
            run: Box::new(move || {
                black_box(
                    horizon_scan(&li.padded, hout, Some(&li.coarse_heights), &p, None)
                        .map_err(e2s)?,
                );
                Ok(())
            }),
        });
    }
    let sp = SunShadowParams::new(li.sun);
    v.push(Kernel {
        group: "light",
        name: "sun_sweep_direct",
        what: format!(
            "terrane_light::sun_sweep::sun_shadow, unlimited window (whole-image reference), \
             sun az 237 el 18, {SIZE}^2"
        ),
        class: Class::None,
        pixels: px,
        bytes: 0,
        ns_px_estimate: None,
        note: "L1; sweep rows in chunks of 8 through ops::par; the plan gives no time or scaling estimate for the sweep",
        run: Box::new(move || {
            black_box(sun_shadow(&li.big, big_r, None, &sp, None).map_err(e2s)?);
            Ok(())
        }),
    });
    let spw = SunShadowParams::new(li.sun).with_halo(256);
    v.push(Kernel {
        group: "light",
        name: "sun_sweep_tile",
        what: format!(
            "terrane_light::sun_sweep::sun_shadow, tile path: halo 256 px window + coarse sweep \
             seeds, {SIZE}^2 out"
        ),
        class: Class::None,
        pixels: px,
        bytes: 0,
        ns_px_estimate: None,
        note: "L1; the plan gives no time or scaling estimate for the sweep",
        run: Box::new(move || {
            black_box(
                sun_shadow(&li.padded_big, big_r, Some(&li.coarse_shadow), &spw, None)
                    .map_err(e2s)?,
            );
            Ok(())
        }),
    });
    let cpx = li.coarse.region.pixel_count();
    v.push(Kernel {
        group: "light",
        name: "sun_sweep_coarse",
        what: format!(
            "terrane_light::sun_sweep::CoarseShadow::compute (prepare), {}x{} context at 4 m/px \
             (px = context pixels)",
            li.coarse.region.w, li.coarse.region.h
        ),
        class: Class::None,
        pixels: cpx,
        bytes: 0,
        ns_px_estimate: None,
        note: "L1; the plan gives no time or scaling estimate for the sweep",
        run: Box::new(move || {
            black_box(
                CoarseShadow::compute(&li.coarse, li.sun, SUN_DISC_RADIUS_DEG, None)
                    .map_err(e2s)?,
            );
            Ok(())
        }),
    });
    v.push(Kernel {
        group: "light",
        name: "sky_table",
        what: "terrane_light::sky::SkyTable::new, 64 x 32 entries, Earth-like atmosphere (px = entries)"
            .into(),
        class: Class::None,
        pixels: 64 * 32,
        bytes: 0,
        ns_px_estimate: None,
        note: "L1; rows through ops::par::map_chunks; once per sun change",
        run: Box::new(move || {
            black_box(SkyTable::new(SunDir::new(120.0, 20.0), &Atmosphere::default()));
            Ok(())
        }),
    });
    v.push(Kernel {
        group: "light",
        name: "pick_rays",
        what: format!("terrane_light::pick::Picker::pick, {RAYS} oblique rays on {SIZE}^2 + halo (px = rays)"),
        class: Class::None,
        pixels: RAYS,
        bytes: 0,
        ns_px_estimate: None,
        note: "L1; one ray at a time on the calling thread (no ops::par): thread count has no effect",
        run: Box::new(move || {
            for i in 0..RAYS {
                let x = (i % 40) as f64 * 25.0 + 3.0;
                let y = (i / 40) as f64 * 40.0 + 7.0;
                black_box(
                    li.picker
                        .pick(DVec3::new(x, y, 1000.0), DVec3::new(0.3, 0.2, -1.0)),
                );
            }
            Ok(())
        }),
    });
    v
}

fn cmd_out(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into())
}

fn machine(args: &Args) -> Machine {
    let quick = args.quick;
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    Machine {
        cpu: parse_cpu_model(&read("/proc/cpuinfo")).unwrap_or_else(|| "unknown".into()),
        cores: available_cores(),
        mem_gb: parse_mem_gb(&read("/proc/meminfo")).unwrap_or(0.0),
        kernel: format!("Linux {}", cmd_out("uname", &["-r"])),
        rustc: cmd_out("rustc", &["-V"]),
        profile: if cfg!(debug_assertions) {
            "dev (not for recording)".into()
        } else {
            "release (lto thin, codegen-units 4)".into()
        },
        git_commit: cmd_out("git", &["rev-parse", "--short", "HEAD"]),
        date_utc: cmd_out("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]),
        mode: if quick {
            "quick (3 runs per point; smoke test, not a baseline)".into()
        } else {
            format!(
                "full (median of 7-40 runs per point, at least 1.5 s per point; a point during \
                 which other processes used more than {} cores was timed again, up to {} \
                 attempts)",
                args.max_foreign, args.attempts
            )
        },
    }
}

fn wait_for_load(max: Option<f64>) {
    let Some(max) = max else { return };
    let start = Instant::now();
    while load_1min().is_some_and(|l| l > max) && start.elapsed() < Duration::from_secs(600) {
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// Measures the write rate to disk with fsync (the `disk_rate` of the build-time formula) on one
/// thread: TILES tiles of TILE^2 f32 lz4 into a fresh store.
fn disk_rate_fsync(tiles: &[Field], cfg: &TimeCfg) -> Result<f64, String> {
    let dir = tempfile::tempdir_in(".").map_err(e2s)?;
    let man = StoreManifest::new(
        Region::on_grid(1.0, 0, 0, TILE * 4, TILE * 2),
        TILE,
        vec![LayerSpec::new("h", FieldKind::Height, Codec::F32Lz4)],
    );
    let opts = StoreOptions {
        ram_cap: 0,
        disk_cap: None,
        fsync: true,
    };
    let s = TileStore::create(dir.path(), man, opts).map_err(e2s)?;
    let mut file_bytes = 0u64;
    let mut err = None;
    let t = measure(cfg, || {
        file_bytes = 0;
        for (i, f) in tiles.iter().enumerate() {
            let k = TileKey::new(0, 0, i as u32 % 4, i as u32 / 4);
            if let Err(e) = s.write_tile(k, f.clone()) {
                err = Some(e.to_string());
            }
            if let Ok(p) = s.tile_path(k) {
                file_bytes += std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            }
        }
    });
    if let Some(e) = err {
        return Err(e);
    }
    let ns = t.median_ns().ok_or("no runs")?;
    Ok(file_bytes as f64 / ns * 1e3)
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("terrane-bench: {e}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<(), String> {
    let args = parse_args()?;
    let cfg = if args.quick {
        TimeCfg::QUICK
    } else {
        TimeCfg::FULL
    };
    let pools: Vec<EvalPool> = THREADS
        .iter()
        .map(|&t| EvalPool::new("terrane-bench", t, 0).map_err(e2s))
        .collect::<Result<_, _>>()?;

    eprintln!("terrane-bench: building inputs");
    let out = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
    // The halo filters read a padded input (64 px), as a node would get.
    let height = terrain(out.expand_px(64));
    let flow_t = terrain(out);
    let tiles: Vec<Field> = (0..TILES)
        .map(|i| {
            let r = Region::on_grid(
                1.0,
                (i % 4 * TILE) as i64,
                (i / 4 * TILE) as i64,
                TILE,
                TILE,
            );
            let mut f = terrain(r);
            for v in f.data_mut() {
                *v = 800.0 + *v * 10.0;
            }
            f
        })
        .collect();
    let keys: Vec<(u32, u32)> = (0..1_000_000u32)
        .map(|i| ((hash_unit(2, 0, i as i64, 0, 0) * 1000.0) as u32, i))
        .collect();
    // The store lives under the working directory (a real disk), not in /tmp (often tmpfs).
    let dir = tempfile::tempdir_in(".").map_err(e2s)?;
    let man = StoreManifest::new(
        Region::on_grid(1.0, 0, 0, TILE * 4, TILE * 2),
        TILE,
        vec![LayerSpec::new("h", FieldKind::Height, Codec::F32Lz4)],
    );
    let store = TileStore::create(
        dir.path(),
        man,
        StoreOptions {
            ram_cap: 0,
            ..StoreOptions::default()
        },
    )
    .map_err(e2s)?;
    for (i, f) in tiles.iter().enumerate() {
        store
            .write_tile(TileKey::new(0, 0, i as u32 % 4, i as u32 / 4), f.clone())
            .map_err(e2s)?;
    }

    let light = light_inputs()?;
    let mut list = kernels(&height, &flow_t, &tiles, &store, &keys)?;
    list.extend(light_kernels(&light));
    if let Some(only) = &args.only {
        list.retain(|k| k.name.contains(only.as_str()) || k.group.contains(only.as_str()));
    }

    let mut results = Vec::new();
    for k in &mut list {
        wait_for_load(args.max_load);
        let mut runs = Vec::new();
        for pool in &pools {
            let run = &mut k.run;
            // One checked call: a kernel that fails is an error of the bench, not a time.
            pool.install(&mut *run)
                .map_err(|e| format!("{}: {e}", k.name))?;
            // Repeat a point while other processes used more than `max_foreign` cores during it
            // (other agents build on this machine); keep the quietest attempt.
            let mut best: Option<ThreadRun> = None;
            for attempt in 0..args.attempts {
                if attempt > 0 {
                    std::thread::sleep(Duration::from_secs(10));
                }
                let l0 = load_1min();
                let probe = CpuProbe::start();
                let timing = pool.install(|| {
                    measure(&cfg, || {
                        let _ = black_box(run());
                    })
                });
                let foreign_cores = probe.and_then(|p| p.foreign_cores());
                let l1 = load_1min();
                let load = match (l0, l1) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    (a, b) => a.or(b),
                };
                let tr = ThreadRun {
                    threads: pool.threads(),
                    timing,
                    load,
                    foreign_cores,
                };
                let quiet = foreign_cores.is_some_and(|f| f <= args.max_foreign);
                let better = match &best {
                    None => true,
                    Some(b) => {
                        tr.foreign_cores.unwrap_or(f64::MAX) < b.foreign_cores.unwrap_or(f64::MAX)
                    }
                };
                if better {
                    best = Some(tr);
                }
                if quiet {
                    break;
                }
                eprintln!(
                    "  {} at {}T: other processes used {:.2} cores; repeating",
                    k.name,
                    pool.threads(),
                    foreign_cores.unwrap_or(f64::NAN)
                );
            }
            if let Some(b) = best {
                runs.push(b);
            }
        }
        let r = KernelResult {
            group: k.group.into(),
            name: k.name.into(),
            what: k.what.clone(),
            class: k.class,
            pixels: k.pixels,
            bytes: k.bytes,
            ns_px_estimate: k.ns_px_estimate,
            note: k.note.into(),
            runs,
        };
        eprintln!(
            "{:<28} ns/px 1T {:>9} 2T {:>9} 4T {:>9}  4T/1T {:>6}  ({})",
            r.name,
            terrane_bench::fmt_ns(r.ns_per_px(1)),
            terrane_bench::fmt_ns(r.ns_per_px(2)),
            terrane_bench::fmt_ns(r.ns_per_px(4)),
            terrane_bench::fmt_x(r.speedup(4)),
            r.verdict().label()
        );
        results.push(r);
    }

    let mut cost_inputs = Vec::new();
    if args.only.is_none() {
        wait_for_load(args.max_load);
        let rate = disk_rate_fsync(&tiles, &cfg)?;
        cost_inputs.push((
            "disk_rate (write, fsync)".to_string(),
            rate,
            "MB/s".to_string(),
            format!(
                "f32 lz4 tile files written with fsync, {TILES} tiles of {TILE}^2, one thread, \
                 under the working directory; bytes are file bytes"
            ),
        ));
    }
    let find = |n: &str| results.iter().find(|r| r.name == n);
    for (name, label) in [
        (
            "store_write_f32lz4",
            "tile write rate, page cache (4 threads)",
        ),
        (
            "store_read_f32lz4",
            "tile read rate, page cache (4 threads)",
        ),
        ("codec_f32lz4_encode", "f32 lz4 encode (4 threads)"),
        ("codec_f32zstd_encode", "f32 zstd encode (4 threads)"),
    ] {
        if let Some(rate) = find(name).and_then(|r| r.mb_per_s(4)) {
            cost_inputs.push((
                label.to_string(),
                rate,
                "MB/s".to_string(),
                "MB of f32 tile data (decoded size)".to_string(),
            ));
        }
    }
    if let Some(r) = find("codec_f32lz4_encode").and_then(|r| r.mb_per_s(1)) {
        cost_inputs.push((
            "f32 lz4 encode, one thread (B1 target 400)".to_string(),
            r,
            "MB/s".to_string(),
            "MB of f32 input".to_string(),
        ));
    }
    for (class, label) in [
        (
            Class::Pointwise,
            "parallel efficiency at 4T, pointwise and noise",
        ),
        (Class::Halo, "parallel efficiency at 4T, halo filters"),
        (Class::FlowAccumulation, "parallel efficiency at 4T, flow"),
        (
            Class::TiledBuild,
            "parallel efficiency at 4T, one tile per job",
        ),
    ] {
        let s: Vec<f64> = results
            .iter()
            .filter(|r| r.class == class && !r.note.contains("no ops::par"))
            .filter_map(|r| r.speedup(4))
            .map(|s| s / 4.0)
            .collect();
        if let Some(m) = terrane_bench::median(&s) {
            cost_inputs.push((
                label.to_string(),
                m,
                "speed-up / threads".to_string(),
                format!(
                    "median over {} kernels; the formula divides by threads, so multiply its \
                     threads by this",
                    s.len()
                ),
            ));
        }
    }
    cost_inputs.push((
        "threads (C on this machine)".to_string(),
        available_cores() as f64,
        "threads".to_string(),
        "available_parallelism".to_string(),
    ));

    let report = Report {
        milestone: "M0".into(),
        machine: machine(&args),
        kernels: results,
        missing: Vec::new(),
        cost_inputs,
    };
    std::fs::create_dir_all(&args.out).map_err(e2s)?;
    let jp = args.out.join("baseline.json");
    let mp = args.out.join("baseline.md");
    let json = serde_json::to_string_pretty(&report.to_json()).map_err(e2s)?;
    std::fs::write(&jp, json + "\n").map_err(|e| format!("{}: {e}", jp.display()))?;
    std::fs::write(&mp, report.to_markdown()).map_err(|e| format!("{}: {e}", mp.display()))?;
    eprintln!("terrane-bench: wrote {} and {}", jp.display(), mp.display());
    Ok(())
}
