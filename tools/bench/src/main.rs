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
//! `--max-foreign` (default [`DEFAULT_MAX_FOREIGN_CORES`]) and `--attempts` (default
//! [`DEFAULT_ATTEMPTS`]): a point during which other processes used more CPU than that is timed
//! again after [`RETRY_PAUSE`], up to `attempts` times; the quietest attempt is kept and its
//! foreign CPU use is recorded.
//!
//! Q1b additions: `--milestone <name>` labels the report (default M0). `--gate <baseline.json>`
//! runs the 25 % regression gate ([`terrane_bench::gate`]) against a stored report of the same
//! machine, writes `gate.json` and `gate.md` next to the report and exits with 1 when a kernel
//! is slower than the tolerance. `--slow <kernel>=<n>` runs that kernel `n` times per timed run:
//! an artificial slow-down that proves the gate fails (test hook; never record such a report).

use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use glam::DVec3;
use terrane_bench::{
    Class, CostInput, CpuProbe, KernelResult, Machine, Report, THREADS, ThreadRun, TimeCfg, gate,
    load_1min, measure, parse_cpu_model, parse_mem_gb,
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

/// Default of `--max-foreign`: a point during which other processes used more cores than this
/// is timed again. A quarter core is above the noise of an idle machine and below one build job.
const DEFAULT_MAX_FOREIGN_CORES: f64 = 0.25;
/// Default of `--attempts`: timings of one point at most.
const DEFAULT_ATTEMPTS: u32 = 30;
/// Pause before timing a noisy point again, so that a short burst of other work can end.
const RETRY_PAUSE: Duration = Duration::from_secs(10);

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

impl<'a> Kernel<'a> {
    /// A kernel with no byte count, no ns-per-pixel estimate and no note; set those with
    /// [`Kernel::bytes`], [`Kernel::estimate`] and [`Kernel::note`].
    fn new(
        group: &'static str,
        name: &'static str,
        class: Class,
        pixels: u64,
        what: impl Into<String>,
        run: impl FnMut() -> Result<(), String> + Send + 'a,
    ) -> Kernel<'a> {
        Kernel {
            group,
            name,
            what: what.into(),
            class,
            pixels,
            bytes: 0,
            ns_px_estimate: None,
            note: "",
            run: Box::new(run),
        }
    }

    /// Bytes of f32 input one run processes (for the throughput table).
    fn bytes(mut self, bytes: u64) -> Self {
        self.bytes = bytes;
        self
    }

    /// The plan's ns-per-pixel target or estimate.
    fn estimate(mut self, ns_px: Option<[f64; 2]>) -> Self {
        self.ns_px_estimate = ns_px;
        self
    }

    /// A note for the table (why the kernel does or does not scale).
    fn note(mut self, note: &'static str) -> Self {
        self.note = note;
        self
    }
}

struct Args {
    out: PathBuf,
    quick: bool,
    only: Option<String>,
    max_load: Option<f64>,
    max_foreign: f64,
    attempts: u32,
    milestone: String,
    gate: Option<PathBuf>,
    slow: Option<(String, u32)>,
}

fn parse_args() -> Result<Args, String> {
    let mut a = Args {
        out: PathBuf::from("docs/perf/m0"),
        quick: false,
        only: None,
        max_load: None,
        max_foreign: DEFAULT_MAX_FOREIGN_CORES,
        attempts: DEFAULT_ATTEMPTS,
        milestone: "M0".into(),
        gate: None,
        slow: None,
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
            "--milestone" => a.milestone = it.next().ok_or("--milestone needs a name")?,
            "--gate" => a.gate = Some(PathBuf::from(it.next().ok_or("--gate needs a file")?)),
            "--slow" => a.slow = Some(parse_slow(&it.next().ok_or("--slow needs <kernel>=<n>")?)?),
            "--help" | "-h" => {
                return Err(
                    "usage: terrane-bench [--out <dir>] [--quick] [--only <text>] \
                            [--max-load <load>] [--max-foreign <cores>] [--attempts <n>] \
                            [--milestone <name>] [--gate <baseline.json>] [--slow <kernel>=<n>]"
                        .into(),
                );
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(a)
}

/// `--slow <kernel>=<n>`: the kernel name and a repeat count of 2 or more.
fn parse_slow(v: &str) -> Result<(String, u32), String> {
    let (name, n) = v
        .split_once('=')
        .ok_or(format!("bad --slow {v}: <kernel>=<n>"))?;
    let n: u32 = n.parse().map_err(|_| format!("bad --slow count {n}"))?;
    if name.is_empty() || n < 2 {
        return Err(format!("bad --slow {v}: needs a kernel name and n >= 2"));
    }
    Ok((name.to_string(), n))
}

/// Wraps the kernel named by `--slow` so one timed run calls it `n` times.
fn apply_slowdown(list: &mut [Kernel<'_>], slow: &(String, u32)) -> Result<(), String> {
    let (name, n) = slow;
    let k = list
        .iter_mut()
        .find(|k| k.name == name.as_str())
        .ok_or(format!("--slow: no kernel {name}"))?;
    let mut inner = std::mem::replace(&mut k.run, Box::new(|| Ok(())));
    let n = *n;
    k.run = Box::new(move || (0..n).try_for_each(|_| inner()));
    Ok(())
}

/// The text of an error, for the `String` errors of the kernels.
fn to_message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// The bench terrain: value-noise octaves plus a tilt and hash detail, so that blur, flow and
// codecs see realistic relief. Hand-picked; changing them changes every measured input.

/// Amplitude of the first octave, metres (halved per octave).
const TERRAIN_AMP_M: f64 = 60.0;
/// Cell size of the first octave, metres at 1 m/px (halved per octave).
const TERRAIN_CELL_M: f64 = 128.0;
/// Octaves of the value noise.
const TERRAIN_OCTAVES: u32 = 5;
/// Tilt along y, metres per pixel, so that flow has a direction.
const TERRAIN_TILT: f64 = 0.05;
/// Amplitude of the per-pixel hash detail, metres.
const TERRAIN_DETAIL: f64 = 0.3;

/// A height field with broad value-noise relief and fine hash detail, on `region`.
fn terrain(region: Region) -> Field {
    Field::from_fn(FieldKind::Height, region, |x, y, _| {
        let mut v = 0.0f64;
        let mut amp = TERRAIN_AMP_M;
        let mut cell = TERRAIN_CELL_M;
        for o in 0..TERRAIN_OCTAVES {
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
        (v + y as f64 * TERRAIN_TILT
            + TERRAIN_DETAIL * hash_unit(8, 0, x as i64, y as i64, 0) as f64) as f32
    })
}

/// Plan rule 11: pointwise nodes at most 100 ns per pixel per core (an upper bound, written as
/// `[100, 100]`).
const POINTWISE_TARGET: Option<[f64; 2]> = Some([100.0, 100.0]);
/// Plan B1: lz4 at 400 MB/s of f32 input = 10 ns per value (upper bound).
const LZ4_TARGET: Option<[f64; 2]> = Some([10.0, 10.0]);

/// Pixels of a SIZE^2 field.
const PX: u64 = SIZE as u64 * SIZE as u64;

/// The SIZE^2 output region at 1 m/px.
fn out_region() -> Region {
    Region::on_grid(1.0, 0, 0, SIZE, SIZE)
}

/// Every M0 kernel of terrane-core, in report order.
fn kernels<'a>(
    height: &'a Field,
    flow_t: &'a Field,
    tiles: &'a [Field],
    store: &'a TileStore,
    keys: &'a [(u32, u32)],
) -> Result<Vec<Kernel<'a>>, String> {
    let mut v = blur_kernels(height);
    v.extend(noise_kernels()?);
    v.extend(flow_kernels(flow_t)?);
    v.extend(codec_kernels(tiles)?);
    v.extend(store_kernels(tiles, store));
    v.extend(resample_kernels(height)?);
    v.extend(par_kernels(height, keys));
    Ok(v)
}

/// Blur and filters (E2).
fn blur_kernels(height: &Field) -> Vec<Kernel<'_>> {
    let out = out_region();
    // The LOD path of the low-pass reads a wider source than the exact blur.
    let lp_plan = blur::low_pass_plan(64.0, out);
    let lp_src = terrain(lp_plan.region().refine(1 << lp_plan.lod()));
    let mut v = Vec::new();
    for (name, sigma) in [
        ("blur_gaussian_sigma4", 4.0),
        ("blur_gaussian_sigma16", 16.0),
    ] {
        v.push(
            Kernel::new(
                "blur",
                name,
                Class::Halo,
                PX,
                format!("ops::blur::gaussian, sigma {sigma} m at 1 m/px, {SIZE}^2 out"),
                move || {
                    black_box(blur::gaussian(height, out, sigma).map_err(to_message)?);
                    Ok(())
                },
            )
            .note("separable, row bands through ops::par"),
        );
    }
    v.push(
        Kernel::new(
            "blur",
            "low_pass_sigma64",
            Class::Halo,
            PX,
            format!("ops::blur::low_pass (LOD path), sigma 64 m, {SIZE}^2 out"),
            move || {
                black_box(blur::low_pass(&lp_src, out, 64.0).map_err(to_message)?);
                Ok(())
            },
        )
        .note("pyramid + coarse blur + upsample"),
    );
    v.push(
        Kernel::new(
            "blur",
            "gradient_horn",
            Class::Halo,
            PX,
            format!("ops::gradient::gradient (Horn 3x3), {SIZE}^2 out"),
            move || {
                black_box(gradient::gradient(height, out).map_err(to_message)?);
                Ok(())
            },
        )
        .note("3x3 window per pixel"),
    );
    v
}

/// Noise (E3): fBm of three bases, cellular F1 and one domain warp.
fn noise_kernels() -> Result<Vec<Kernel<'static>>, String> {
    let out = out_region();
    let key = NoiseKey::new(1, 2);
    let mut v = Vec::new();
    for (name, basis) in [
        ("fbm8_value", Basis::Value),
        ("fbm8_gradient", Basis::Gradient),
        ("fbm8_simplex", Basis::Simplex),
    ] {
        let plan = Fbm::new(key, basis, FbmMode::Standard, 128.0, 8, 2.0, 0.5)
            .map_err(to_message)?
            .plan()
            .map_err(to_message)?;
        let mut f = Field::new(FieldKind::Height, out);
        v.push(
            Kernel::new(
                "noise",
                name,
                Class::Pointwise,
                PX,
                format!("fBm 8 octaves, period 128 m, {SIZE}^2"),
                move || {
                    render(&mut f, |w| plan.eval(w)).map_err(to_message)?;
                    black_box(f.data()[0]);
                    Ok(())
                },
            )
            .estimate(POINTWISE_TARGET),
        );
    }
    {
        let freq = Freq::from_period_m(16.0).map_err(to_message)?;
        let mut f = Field::new(FieldKind::Height, out);
        v.push(
            Kernel::new(
                "noise",
                "cellular_f1",
                Class::Pointwise,
                PX,
                format!("cellular F1, period 16 m, {SIZE}^2"),
                move || {
                    render(&mut f, |w| cellular2(key, &lattice2(w, freq), 1.0).f1)
                        .map_err(to_message)?;
                    black_box(f.data()[0]);
                    Ok(())
                },
            )
            .estimate(POINTWISE_TARGET),
        );
    }
    {
        let base = Fbm::new(key, Basis::Gradient, FbmMode::Standard, 128.0, 4, 2.0, 0.5)
            .map_err(to_message)?;
        let warp = Warp::new(&base, 30.0, 1).map_err(to_message)?;
        let plan = base.plan().map_err(to_message)?;
        let mut f = Field::new(FieldKind::Height, out);
        v.push(
            Kernel::new(
                "noise",
                "warp1_fbm4_gradient",
                Class::Pointwise,
                PX,
                format!("one warp of a 4-octave gradient fBm, {SIZE}^2"),
                move || {
                    render(&mut f, |w| plan.eval(warp.apply(w))).map_err(to_message)?;
                    black_box(f.data()[0]);
                    Ok(())
                },
            )
            .estimate(POINTWISE_TARGET),
        );
    }
    Ok(v)
}

/// Flow (E4): priority-flood, routing and the two accumulations.
fn flow_kernels(flow_t: &Field) -> Result<Vec<Kernel<'_>>, String> {
    let grid = Grid::of(&flow_t.region).map_err(to_message)?;
    let o = Outlets::EDGES;
    let mut v = Vec::new();
    v.push(
        Kernel::new(
            "flow",
            "priority_flood",
            Class::Sequential,
            PX,
            format!("labelled priority-flood with lake table, {SIZE}^2"),
            move || {
                black_box(priority_flood(flow_t.data(), grid, &o).map_err(to_message)?);
                Ok(())
            },
        )
        .note("sequential by nature; runs on one pool thread"),
    );
    let flooded = priority_flood(flow_t.data(), grid, &o).map_err(to_message)?;
    let filled = flooded.filled;
    let router = Router::Rho8(HashKey::for_region(1, &flow_t.region, 1));
    let (recv, _) = route(&filled, grid, &o, &router).map_err(to_message)?;
    {
        let filled = filled.clone();
        v.push(
            Kernel::new(
                "flow",
                "route_rho8",
                Class::FlowAccumulation,
                PX,
                format!("hashed Rho8 receivers + flat resolution, {SIZE}^2"),
                move || {
                    black_box(route(&filled, grid, &o, &router).map_err(to_message)?);
                    Ok(())
                },
            )
            .note("per-cell steepest neighbour is parallel; the flat pass is sequential"),
        );
    }
    {
        let recv = recv.clone();
        v.push(
            Kernel::new(
                "flow",
                "stack_accumulate_d",
                Class::FlowAccumulation,
                PX,
                format!("topological stack + single-receiver accumulation, {SIZE}^2"),
                move || {
                    let st = recv.stack().map_err(to_message)?;
                    black_box(recv.accumulate(&st, None).map_err(to_message)?);
                    Ok(())
                },
            )
            .note("sequential (order-dependent)"),
        );
    }
    v.push(
        Kernel::new(
            "flow",
            "mfd_accumulate",
            Class::FlowAccumulation,
            PX,
            format!("MFD weights + order + accumulation, {SIZE}^2"),
            move || {
                let m = mfd(&filled, &recv, &o, MFD_EXPONENT).map_err(to_message)?;
                let ord = m.order().map_err(to_message)?;
                black_box(m.accumulate(&ord, None).map_err(to_message)?);
                Ok(())
            },
        )
        .note("weights in parallel, order and accumulation sequential"),
    );
    Ok(v)
}

/// Pixels of one codec or store run: TILES tiles of TILE^2.
const TILE_PX: u64 = TILES as u64 * TILE as u64 * TILE as u64;
/// Bytes of f32 data of one codec or store run.
const TILE_BYTES: u64 = TILE_PX * 4;

/// Tile codecs (B1): encode and decode of TILES tiles of TILE^2, one tile per job.
fn codec_kernels(tiles: &[Field]) -> Result<Vec<Kernel<'_>>, String> {
    let mut v = Vec::new();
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
        v.push(
            Kernel::new(
                "tile_codec",
                name_e,
                Class::TiledBuild,
                TILE_PX,
                format!(
                    "encode_tile {} of {TILES} tiles of {TILE}^2 f32, one per job",
                    codec.name()
                ),
                move || {
                    let r = par::map_chunks(tiles.len(), 1, |c| {
                        c.map(|i| {
                            codec::encode_tile(codec, 1, TILE, TILE, tiles[i].data(), fixed)
                                .map(|(b, _)| b.len())
                        })
                        .sum::<Result<usize, _>>()
                    });
                    for x in r {
                        black_box(x.map_err(to_message)?);
                    }
                    Ok(())
                },
            )
            .bytes(TILE_BYTES)
            .estimate(target)
            .note("one tile is single-threaded; scaling comes from tiles in parallel"),
        );
        let encoded: Vec<Vec<u8>> = tiles
            .iter()
            .map(|t| codec::encode_tile(codec, 1, TILE, TILE, t.data(), fixed).map(|(b, _)| b))
            .collect::<Result<_, _>>()
            .map_err(to_message)?;
        v.push(
            Kernel::new(
                "tile_codec",
                name_d,
                Class::TiledBuild,
                TILE_PX,
                format!(
                    "decode_tile_into {} of {TILES} tiles of {TILE}^2, one per job",
                    codec.name()
                ),
                move || {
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
                        black_box(x.map_err(to_message)?);
                    }
                    Ok(())
                },
            )
            .bytes(TILE_BYTES)
            .estimate(target)
            .note("includes a 4 MB output buffer per tile"),
        );
    }
    Ok(v)
}

/// The keys of the TILES tiles in the stores: a 4 x 2 layout.
fn store_keys() -> Vec<TileKey> {
    (0..TILES)
        .map(|i| TileKey::new(0, 0, i % 4, i / 4))
        .collect()
}

/// Tile store (B1): writes and reads of TILES tiles, one per job, page cache warm.
fn store_kernels<'a>(tiles: &'a [Field], store: &'a TileStore) -> Vec<Kernel<'a>> {
    let write_keys = store_keys();
    let read_keys = store_keys();
    vec![
        Kernel::new(
            "tile_store",
            "store_write_f32lz4",
            Class::TiledBuild,
            TILE_PX,
            format!(
                "TileStore::write_tile (encode, temp file, rename) of {TILES} tiles of {TILE}^2, no fsync"
            ),
            move || {
                let r = par::map_chunks(write_keys.len(), 1, |c| {
                    for i in c {
                        store.write_tile(write_keys[i], tiles[i].clone())?;
                    }
                    Ok::<(), terrane_core::tile::store::TileError>(())
                });
                for x in r {
                    x.map_err(to_message)?;
                }
                Ok(())
            },
        )
        .bytes(TILE_BYTES)
        .note("sync writes from pool jobs to measure the rate; the engine uses the IO threads"),
        Kernel::new(
            "tile_store",
            "store_read_f32lz4",
            Class::TiledBuild,
            TILE_PX,
            format!(
                "TileStore::read_tile from file (RAM cache off) of {TILES} tiles of {TILE}^2"
            ),
            move || {
                let r = par::map_chunks(read_keys.len(), 1, |c| {
                    let mut n = 0usize;
                    for i in c {
                        n += store.read_tile(read_keys[i])?.data().len();
                    }
                    Ok::<usize, terrane_core::tile::store::TileError>(n)
                });
                for x in r {
                    black_box(x.map_err(to_message)?);
                }
                Ok(())
            },
        )
        .bytes(TILE_BYTES)
        .note("page cache warm, so this is decode + copy, not the disk"),
    ]
}

/// Resampling and pyramids (E1/E2 helpers).
fn resample_kernels(height: &Field) -> Result<Vec<Kernel<'_>>, String> {
    let mut v = Vec::new();
    {
        let src = height
            .crop(&Region::on_grid(1.0, 0, 0, SIZE / 2, SIZE / 2))
            .map_err(to_message)?;
        let coarse = resample(
            &src,
            Region::on_grid(2.0, 0, 0, SIZE / 2, SIZE / 2),
            Filter::Area,
        );
        let fine = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
        v.push(
            Kernel::new(
                "resample",
                "resample_catmull_rom_up2",
                Class::Pointwise,
                PX,
                format!(
                    "ops::resample Catmull-Rom, {}^2 at 2 m to {SIZE}^2 at 1 m",
                    SIZE / 2
                ),
                move || {
                    black_box(resample(&coarse, fine, Filter::CatmullRom));
                    Ok(())
                },
            )
            .estimate(POINTWISE_TARGET)
            .note("row bands through ops::par (M0 close)"),
        );
    }
    {
        let dst = Region::on_grid(2.0, 0, 0, SIZE / 2, SIZE / 2);
        v.push(
            Kernel::new(
                "resample",
                "resample_area_down2",
                Class::Pointwise,
                PX / 4,
                format!(
                    "ops::resample area average, {SIZE}^2 at 1 m to {}^2 at 2 m (px = output)",
                    SIZE / 2
                ),
                move || {
                    black_box(resample(height, dst, Filter::Area));
                    Ok(())
                },
            )
            .estimate(POINTWISE_TARGET)
            .note("row bands through ops::par (M0 close)"),
        );
    }
    v.push(
        Kernel::new(
            "resample",
            "pyramid_build4",
            Class::Pointwise,
            PX,
            format!(
                "ops::pyramid::Pyramid::build, 4 levels of 2x box down from {SIZE}^2 (px = input)"
            ),
            move || {
                black_box(pyramid::Pyramid::build(height, 4).map_err(to_message)?);
                Ok(())
            },
        )
        .estimate(POINTWISE_TARGET)
        .note("row bands through ops::par (M0 close); level 0 is copied on the calling thread"),
    );
    {
        let coarse = resample(
            height,
            Region::on_grid(4.0, 0, 0, SIZE / 4, SIZE / 4),
            Filter::Area,
        );
        v.push(
            Kernel::new(
                "resample",
                "residual_transfer_4x",
                Class::Pointwise,
                PX,
                format!(
                    "ops::pyramid::residual_transfer (DeltaOf rule), {}^2 at 4 m onto {SIZE}^2 at 1 m",
                    SIZE / 4
                ),
                move || {
                    black_box(pyramid::residual_transfer(height, &coarse).map_err(to_message)?);
                    Ok(())
                },
            )
            .estimate(POINTWISE_TARGET)
            .note("area down + Catmull-Rom up + two pointwise passes, row bands through ops::par (M0 close)"),
        );
    }
    v.push(
        Kernel::new(
            "resample",
            "pyramid_downsample2",
            Class::Pointwise,
            PX,
            format!("ops::pyramid::downsample by 2 of {SIZE}^2 (px = input)"),
            move || {
                black_box(pyramid::downsample(height, 2).map_err(to_message)?);
                Ok(())
            },
        )
        .estimate(POINTWISE_TARGET)
        .note("row bands through ops::par (M0 close)"),
    );
    Ok(v)
}

/// ops::par (MT1a): a reduction, a per-row map and the parallel sort.
fn par_kernels<'a>(height: &'a Field, keys: &'a [(u32, u32)]) -> Vec<Kernel<'a>> {
    let mut f = Field::new(FieldKind::Height, out_region());
    vec![
        Kernel::new(
            "par",
            "par_map_reduce_sum",
            Class::Pointwise,
            PX,
            format!("par::map_reduce sum of {SIZE}^2 f32 in row bands"),
            move || {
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
            },
        )
        .bytes(PX * 4)
        .note("pure memory read; bandwidth-bound"),
        Kernel::new(
            "par",
            "par_for_rows_mut_sin_exp",
            Class::Pointwise,
            PX,
            format!("par::for_rows_mut, fmath sin * exp per pixel, {SIZE}^2"),
            move || {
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
            },
        )
        .estimate(POINTWISE_TARGET),
        Kernel::new(
            "par",
            "par_sort_by_key_1m",
            Class::None,
            keys.len() as u64,
            "par::sort_by_key of 1,000,000 (u32, u32) pairs (px = elements)",
            move || {
                let mut k = keys.to_vec();
                par::sort_by_key(&mut k, |p| p.0);
                black_box(k[0]);
                Ok(())
            },
        )
        .note("stable parallel sort; includes the copy of the input"),
    ]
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
    let coarse = pyramid::downsample(&wide, 4).map_err(to_message)?;
    drop(wide);
    let sun = SunDir::new(237.0, 18.0);
    Ok(LightInputs {
        padded: terrain(Region::on_grid(1.0, 0, 0, HSIZE, HSIZE).expand_px(256)),
        big: terrain(big_r),
        coarse_heights: CoarseHeights::new(&coarse).map_err(to_message)?,
        coarse_shadow: CoarseShadow::compute(&coarse, sun, SUN_DISC_RADIUS_DEG, None)
            .map_err(to_message)?,
        picker: Picker::new(&padded_big).map_err(to_message)?,
        padded_big,
        coarse,
        sun,
    })
}

/// The light kernels (L1), in report order.
fn light_kernels(li: &LightInputs) -> Vec<Kernel<'_>> {
    let mut v = vec![pyramid_kernel(li)];
    v.extend(horizon_kernels(li));
    v.extend(sun_kernels(li));
    v.extend(picking_kernels(li));
    v
}

fn pyramid_kernel(li: &LightInputs) -> Kernel<'_> {
    Kernel::new(
        "light",
        "light_max_pyramid",
        Class::Pointwise,
        PX,
        format!("terrane_light::pyramid::MaxPyramid::build of {SIZE}^2 (all levels)"),
        move || {
            black_box(MaxPyramid::build(&li.big, 0).map_err(to_message)?);
            Ok(())
        },
    )
    .note("L1; per-level row bands through ops::par; memory bound, no ns/px target in the plan")
}

/// The horizon scan at the three qualities; only Final has a target in the plan.
fn horizon_kernels(li: &LightInputs) -> Vec<Kernel<'_>> {
    let hpx = HSIZE as u64 * HSIZE as u64;
    let hout = Region::on_grid(1.0, 0, 0, HSIZE, HSIZE);
    let mut v = Vec::new();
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
        v.push(
            Kernel::new(
                "light",
                name,
                Class::HorizonScan,
                hpx,
                format!(
                    "terrane_light::horizon::horizon_scan, {what}, radius 1000 m at 1 m/px, \
                     halo 256 px + coarse far field at 4 m/px, {HSIZE}^2 out"
                ),
                move || {
                    black_box(
                        horizon_scan(&li.padded, hout, Some(&li.coarse_heights), &p, None)
                            .map_err(to_message)?,
                    );
                    Ok(())
                },
            )
            .estimate(est)
            .note(if est.is_some() {
                "L1; the plan's ns/px target is for 8K full resolution (1-3 min on 4 cores)"
            } else {
                "L1; half resolution: no ns/px target in the plan (the 1-3 min target is for full resolution)"
            }),
        );
    }
    v
}

/// The sun sweep: whole-image reference, tile path and the coarse preparation.
fn sun_kernels(li: &LightInputs) -> Vec<Kernel<'_>> {
    let big_r = out_region();
    let sp = SunShadowParams::new(li.sun);
    let spw = SunShadowParams::new(li.sun).with_halo(256);
    vec![
        Kernel::new(
            "light",
            "sun_sweep_direct",
            Class::None,
            PX,
            format!(
                "terrane_light::sun_sweep::sun_shadow, unlimited window (whole-image reference), \
                 sun az 237 el 18, {SIZE}^2"
            ),
            move || {
                black_box(sun_shadow(&li.big, big_r, None, &sp, None).map_err(to_message)?);
                Ok(())
            },
        )
        .note("L1; sweep rows in chunks of 8 through ops::par; the plan gives no time or scaling estimate for the sweep"),
        Kernel::new(
            "light",
            "sun_sweep_tile",
            Class::None,
            PX,
            format!(
                "terrane_light::sun_sweep::sun_shadow, tile path: halo 256 px window + coarse sweep \
                 seeds, {SIZE}^2 out"
            ),
            move || {
                black_box(
                    sun_shadow(&li.padded_big, big_r, Some(&li.coarse_shadow), &spw, None)
                        .map_err(to_message)?,
                );
                Ok(())
            },
        )
        .note("L1; the plan gives no time or scaling estimate for the sweep"),
        Kernel::new(
            "light",
            "sun_sweep_coarse",
            Class::None,
            li.coarse.region.pixel_count(),
            format!(
                "terrane_light::sun_sweep::CoarseShadow::compute (prepare), {}x{} context at 4 m/px \
                 (px = context pixels)",
                li.coarse.region.w, li.coarse.region.h
            ),
            move || {
                black_box(
                    CoarseShadow::compute(&li.coarse, li.sun, SUN_DISC_RADIUS_DEG, None)
                        .map_err(to_message)?,
                );
                Ok(())
            },
        )
        .note("L1; the plan gives no time or scaling estimate for the sweep"),
    ]
}

/// The sky table and ray picking: once per sun change and once per click.
fn picking_kernels(li: &LightInputs) -> Vec<Kernel<'_>> {
    vec![
        Kernel::new(
            "light",
            "sky_table",
            Class::None,
            64 * 32,
            "terrane_light::sky::SkyTable::new, 64 x 32 entries, Earth-like atmosphere (px = entries)",
            move || {
                black_box(SkyTable::new(SunDir::new(120.0, 20.0), &Atmosphere::default()));
                Ok(())
            },
        )
        .note("L1; rows through ops::par::map_chunks; once per sun change"),
        Kernel::new(
            "light",
            "pick_rays",
            Class::None,
            RAYS,
            format!("terrane_light::pick::Picker::pick, {RAYS} oblique rays on {SIZE}^2 + halo (px = rays)"),
            move || {
                for i in 0..RAYS {
                    let x = (i % 40) as f64 * 25.0 + 3.0;
                    let y = (i / 40) as f64 * 40.0 + 7.0;
                    black_box(
                        li.picker
                            .pick(DVec3::new(x, y, 1000.0), DVec3::new(0.3, 0.2, -1.0)),
                    );
                }
                Ok(())
            },
        )
        .note("L1; one ray at a time on the calling thread (no ops::par): thread count has no effect"),
    ]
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

/// Longest wait of `--max-load` per kernel.
const MAX_LOAD_WAIT: Duration = Duration::from_secs(600);
/// How often `--max-load` reads the load average.
const LOAD_POLL: Duration = Duration::from_secs(5);

/// Waits until the 1-minute load average is at most `max` (at most [`MAX_LOAD_WAIT`]).
fn wait_for_load(max: Option<f64>) {
    let Some(max) = max else { return };
    let start = Instant::now();
    while load_1min().is_some_and(|l| l > max) && start.elapsed() < MAX_LOAD_WAIT {
        std::thread::sleep(LOAD_POLL);
    }
}

/// Measures the write rate to disk with fsync (the `disk_rate` of the build-time formula) on one
/// thread: TILES tiles of TILE^2 f32 lz4 into a fresh store.
fn disk_rate_fsync(tiles: &[Field], cfg: &TimeCfg) -> Result<f64, String> {
    let dir = tempfile::tempdir_in(".").map_err(to_message)?;
    let opts = StoreOptions {
        ram_cap: 0,
        disk_cap: None,
        fsync: true,
    };
    let s = TileStore::create(dir.path(), store_manifest(), opts).map_err(to_message)?;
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
        .map(|&t| EvalPool::new("terrane-bench", t, 0).map_err(to_message))
        .collect::<Result<_, _>>()?;

    eprintln!("terrane-bench: building inputs");
    let inputs = build_inputs()?;
    let light = light_inputs()?;
    let mut list = kernels(
        &inputs.height,
        &inputs.flow_t,
        &inputs.tiles,
        &inputs.store,
        &inputs.keys,
    )?;
    list.extend(light_kernels(&light));
    if let Some(only) = &args.only {
        list.retain(|k| k.name.contains(only.as_str()) || k.group.contains(only.as_str()));
    }
    if let Some(slow) = &args.slow {
        apply_slowdown(&mut list, slow)?;
    }

    let mut results = Vec::new();
    for k in &mut list {
        wait_for_load(args.max_load);
        let r = time_kernel(k, &pools, &cfg, &args)?;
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

    let cost_inputs = cost_inputs(&results, &inputs.tiles, &cfg, &args)?;
    let report = Report {
        milestone: args.milestone.clone(),
        machine: machine(&args),
        kernels: results,
        missing: Vec::new(),
        cost_inputs,
    };
    write_report(&report, &args.out)?;
    match &args.gate {
        Some(baseline) => run_gate(&report, baseline, &args.out),
        None => Ok(()),
    }
}

/// The regression gate against a stored report; an error (exit 1) when a kernel regressed.
fn run_gate(report: &Report, baseline: &Path, out: &Path) -> Result<(), String> {
    let text =
        std::fs::read_to_string(baseline).map_err(|e| format!("{}: {e}", baseline.display()))?;
    let base: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", baseline.display()))?;
    let g = gate::check(&report.to_json(), &base, gate::GATE_TOLERANCE);
    let json = serde_json::to_string_pretty(&g.to_json()).map_err(to_message)?;
    std::fs::write(out.join("gate.json"), json + "\n").map_err(to_message)?;
    std::fs::write(out.join("gate.md"), g.to_markdown()).map_err(to_message)?;
    if g.passed() {
        eprintln!("terrane-bench: gate passed ({} kernels)", g.checks.len());
        return Ok(());
    }
    let failed: Vec<String> = g
        .regressions()
        .map(|c| format!("{} {:.2}x", c.name, c.slowdown))
        .collect();
    Err(format!("gate failed: {}", failed.join(", ")))
}

/// Inputs of the terrane-core kernels, built once.
struct BenchInputs {
    /// SIZE^2 terrain with a 64 px halo (the padded input a halo filter gets).
    height: Field,
    /// SIZE^2 terrain without halo, for the flow kernels.
    flow_t: Field,
    /// TILES tiles of TILE^2, raised to 800 m with 10x relief (realistic codec input).
    tiles: Vec<Field>,
    /// 1,000,000 (hashed key, index) pairs for the parallel sort.
    keys: Vec<(u32, u32)>,
    /// A store holding `tiles` (RAM cache off). Declared before `_dir` so it drops first.
    store: TileStore,
    /// The store's directory under the working directory (a real disk, not a tmpfs /tmp).
    _dir: tempfile::TempDir,
}

fn build_inputs() -> Result<BenchInputs, String> {
    let out = out_region();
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
    let dir = tempfile::tempdir_in(".").map_err(to_message)?;
    let store = TileStore::create(
        dir.path(),
        store_manifest(),
        StoreOptions {
            ram_cap: 0,
            ..StoreOptions::default()
        },
    )
    .map_err(to_message)?;
    for (i, f) in tiles.iter().enumerate() {
        store
            .write_tile(TileKey::new(0, 0, i as u32 % 4, i as u32 / 4), f.clone())
            .map_err(to_message)?;
    }
    Ok(BenchInputs {
        height,
        flow_t,
        tiles,
        keys,
        store,
        _dir: dir,
    })
}

/// The manifest of the bench stores: one f32 lz4 height layer over 4 x 2 tiles.
fn store_manifest() -> StoreManifest {
    StoreManifest::new(
        Region::on_grid(1.0, 0, 0, TILE * 4, TILE * 2),
        TILE,
        vec![LayerSpec::new("h", FieldKind::Height, Codec::F32Lz4)],
    )
}

/// Times one kernel at every thread count. One checked call first: a kernel that fails is an
/// error of the bench, not a time.
fn time_kernel(
    k: &mut Kernel,
    pools: &[EvalPool],
    cfg: &TimeCfg,
    args: &Args,
) -> Result<KernelResult, String> {
    let mut runs = Vec::new();
    for pool in pools {
        pool.install(&mut *k.run)
            .map_err(|e| format!("{}: {e}", k.name))?;
        if let Some(best) = quietest_run(pool, &mut k.run, k.name, cfg, args) {
            runs.push(best);
        }
    }
    Ok(KernelResult {
        group: k.group.into(),
        name: k.name.into(),
        what: k.what.clone(),
        class: k.class,
        pixels: k.pixels,
        bytes: k.bytes,
        ns_px_estimate: k.ns_px_estimate,
        note: k.note.into(),
        runs,
    })
}

/// Times `run` on `pool` until other processes used at most `--max-foreign` cores during the
/// timing (other agents build on this machine), [`RETRY_PAUSE`] apart, at most `--attempts`
/// times; returns the quietest attempt.
fn quietest_run(
    pool: &EvalPool,
    run: &mut Run,
    name: &str,
    cfg: &TimeCfg,
    args: &Args,
) -> Option<ThreadRun> {
    let mut best: Option<ThreadRun> = None;
    for attempt in 0..args.attempts {
        if attempt > 0 {
            std::thread::sleep(RETRY_PAUSE);
        }
        let tr = time_once(pool, run, cfg);
        let foreign_cores = tr.foreign_cores;
        let quiet = foreign_cores.is_some_and(|f| f <= args.max_foreign);
        let better = match &best {
            None => true,
            Some(b) => tr.foreign_cores.unwrap_or(f64::MAX) < b.foreign_cores.unwrap_or(f64::MAX),
        };
        if better {
            best = Some(tr);
        }
        if quiet {
            break;
        }
        eprintln!(
            "  {} at {}T: other processes used {:.2} cores; repeating",
            name,
            pool.threads(),
            foreign_cores.unwrap_or(f64::NAN)
        );
    }
    best
}

/// One timing of `run` on `pool`, with the load average and the foreign CPU use around it.
fn time_once(pool: &EvalPool, run: &mut Run, cfg: &TimeCfg) -> ThreadRun {
    let l0 = load_1min();
    let probe = CpuProbe::start();
    let timing = pool.install(|| {
        measure(cfg, || {
            let _ = black_box(run());
        })
    });
    let foreign_cores = probe.and_then(|p| p.foreign_cores());
    let l1 = load_1min();
    let load = match (l0, l1) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    ThreadRun {
        threads: pool.threads(),
        timing,
        load,
        foreign_cores,
    }
}

/// The inputs of the build-time formula of plan 2.5: the disk rate with fsync (skipped with
/// `--only`), tile and codec rates, the parallel efficiency per class and the thread count.
fn cost_inputs(
    results: &[KernelResult],
    tiles: &[Field],
    cfg: &TimeCfg,
    args: &Args,
) -> Result<Vec<CostInput>, String> {
    let mut cost_inputs = Vec::new();
    if args.only.is_none() {
        wait_for_load(args.max_load);
        let rate = disk_rate_fsync(tiles, cfg)?;
        cost_inputs.push(CostInput::new(
            "disk_rate (write, fsync)",
            rate,
            "MB/s",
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
            cost_inputs.push(CostInput::new(
                label,
                rate,
                "MB/s",
                "MB of f32 tile data (decoded size)",
            ));
        }
    }
    if let Some(r) = find("codec_f32lz4_encode").and_then(|r| r.mb_per_s(1)) {
        cost_inputs.push(CostInput::new(
            "f32 lz4 encode, one thread (B1 target 400)",
            r,
            "MB/s",
            "MB of f32 input",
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
            cost_inputs.push(CostInput::new(
                label,
                m,
                "speed-up / threads",
                format!(
                    "median over {} kernels; the formula divides by threads, so multiply its \
                     threads by this",
                    s.len()
                ),
            ));
        }
    }
    cost_inputs.push(CostInput::new(
        "threads (C on this machine)",
        available_cores() as f64,
        "threads",
        "available_parallelism",
    ));
    Ok(cost_inputs)
}

/// Writes `baseline.json` and `baseline.md` into `out`.
fn write_report(report: &Report, out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(to_message)?;
    let jp = out.join("baseline.json");
    let mp = out.join("baseline.md");
    let json = serde_json::to_string_pretty(&report.to_json()).map_err(to_message)?;
    std::fs::write(&jp, json + "\n").map_err(|e| format!("{}: {e}", jp.display()))?;
    std::fs::write(&mp, report.to_markdown()).map_err(|e| format!("{}: {e}", mp.display()))?;
    eprintln!("terrane-bench: wrote {} and {}", jp.display(), mp.display());
    Ok(())
}
