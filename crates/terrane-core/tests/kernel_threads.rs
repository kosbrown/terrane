//! Thread-count determinism of every parallel kernel (plan 2.9: "on the CPU path the result
//! never depends on the thread count"). Each kernel that uses `ops::par` runs in evaluation
//! pools of 1, 2, 3, 4 and 7 threads and must give the same bits every time.
//!
//! Added by the M0 threads verifier: before this file only blur, fbm, warp, scatter and flow
//! routing had a thread test, and only for 1 and 4 threads.
#![allow(clippy::unwrap_used)] // test code

use std::fmt::Debug;

use glam::{DVec2, DVec3};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::noise::fbm::{self, Basis, Fbm, FbmMode};
use terrane_core::noise::value::NoiseKey;
use terrane_core::noise::warp::Warp;
use terrane_core::ops::flow::priority_flood::{Grid, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{self, HashKey, MFD_EXPONENT, Router};
use terrane_core::ops::flow::streams;
use terrane_core::ops::hash::hash_unit;
use terrane_core::ops::scatter::{self, ScatterCfg};
use terrane_core::ops::sdf::{self, Polyline, SegmentGrid};
use terrane_core::ops::{blur, distance, gradient, par, raster, smooth, volume};
use terrane_core::paint::{PaintLayer, PaintOp, Stroke};
use terrane_core::region::Region;

/// The thread counts of the verifier lens: 1, 2, 3, 4 and 7.
const THREADS: [u32; 5] = [1, 2, 3, 4, 7];

/// Runs `f` in a pool of every thread count and asserts equal results (`key` maps a result to
/// something comparable by bits).
fn same_for_all_threads<T: Send, K: PartialEq + Debug>(
    name: &str,
    f: impl Fn() -> T + Send + Sync,
    key: impl Fn(&T) -> K,
) {
    let mut first: Option<K> = None;
    for t in THREADS {
        let pool = EvalPool::new("verify-kt", t, 0).unwrap();
        let k = key(&pool.install(&f));
        match &first {
            None => first = Some(k),
            Some(a) => assert!(*a == k, "{name}: {t} threads differ from 1 thread"),
        }
    }
}

fn bits(f: &Field) -> Vec<u32> {
    f.data().iter().map(|v| v.to_bits()).collect()
}

fn bits_of(v: &[f32]) -> Vec<u32> {
    v.iter().map(|v| v.to_bits()).collect()
}

/// A smooth random terrain (value noise from `hash_unit`) on `r`.
fn terrain(r: Region, seed: u64) -> Field {
    let [ox, oy] = r.world_px();
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let (wx, wy) = ((ox + x as i64) as f64, (oy + y as i64) as f64);
        let mut v = 0.0f64;
        let mut amp = 50.0f64;
        let mut cell = 64.0f64;
        for o in 0..4 {
            let (fx, fy) = (wx / cell, wy / cell);
            let (ix, iy) = (fx.floor() as i64, fy.floor() as i64);
            let (tx, ty) = (fx - ix as f64, fy - iy as f64);
            let h = |a: i64, b: i64| hash_unit(seed, o, a, b, 0) as f64;
            let a = h(ix, iy) * (1.0 - tx) + h(ix + 1, iy) * tx;
            let b = h(ix, iy + 1) * (1.0 - tx) + h(ix + 1, iy + 1) * tx;
            v += (a * (1.0 - ty) + b * ty) * amp;
            amp *= 0.5;
            cell *= 0.5;
        }
        v as f32
    })
}

fn remap(f: &Field, g: impl Fn(f32) -> f32) -> Field {
    let data: Vec<f32> = f.data().iter().map(|&v| g(v)).collect();
    Field::from_vec(FieldKind::Scalar, f.region, 1, &data).unwrap()
}

fn src_and_out() -> (Field, Region) {
    // 197 x 141 output (several bands, a short last band) with a 24 px margin in the source.
    let out = Region::on_grid(2.0, -61, 17, 197, 141);
    let src = Region::on_grid(2.0, -61 - 24, 17 - 24, 197 + 48, 141 + 48);
    (terrain(src, 11), out)
}

#[test]
fn ops_par_reductions_are_ordered() {
    let v: Vec<f32> = (0..100_003)
        .map(|i| hash_unit(3, 1, i, 0, 0) * 1e6)
        .collect();
    same_for_all_threads(
        "map_reduce",
        || {
            par::map_reduce(
                3125,
                |rows| {
                    let mut s = 0.0f32;
                    for y in rows {
                        for x in 0..32 {
                            s += v[(y as usize * 32 + x) % v.len()];
                        }
                    }
                    s
                },
                |a, b| a + b,
            )
        },
        |s| s.to_bits(),
    );
    same_for_all_threads(
        "map_chunks",
        || {
            par::map_chunks(v.len(), 97, |r| v[r].iter().sum::<f32>())
                .into_iter()
                .fold(0.0f32, |a, b| a + b)
        },
        |s| s.to_bits(),
    );
    let r = Region::on_grid(1.0, -77, 13, 301, 129);
    same_for_all_threads(
        "for_blocks_collect",
        || par::for_blocks_collect(r, 40, |id, part| (id, part.w, part.h)),
        |v| v.clone(),
    );
    same_for_all_threads(
        "sort_by_key",
        || {
            let mut s: Vec<(u32, usize)> = v
                .iter()
                .enumerate()
                .map(|(i, x)| ((x.to_bits() >> 20) & 0xff, i))
                .collect();
            par::sort_by_key(&mut s, |p| p.0);
            s
        },
        |s| s.clone(),
    );
}

#[test]
fn filters_and_gradients() {
    let (src, out) = src_and_out();
    same_for_all_threads(
        "blur::gaussian",
        || blur::gaussian(&src, out, 9.0).unwrap(),
        bits,
    );
    same_for_all_threads(
        "blur::low_pass",
        || blur::low_pass(&src, out, 10.0).unwrap(),
        bits,
    );
    same_for_all_threads(
        "gradient::gradient",
        || gradient::gradient(&src, out).unwrap(),
        bits,
    );
    same_for_all_threads(
        "gradient::slope",
        || gradient::slope(&src, out).unwrap(),
        bits,
    );
    same_for_all_threads(
        "gradient::normals",
        || gradient::normals(&src, out).unwrap(),
        bits,
    );
    for kind in [
        gradient::Curvature::General,
        gradient::Curvature::Profile,
        gradient::Curvature::Plan,
    ] {
        same_for_all_threads(
            "gradient::curvature",
            || gradient::curvature(&src, out, kind).unwrap(),
            bits,
        );
    }
    let other = terrain(src.region, 12);
    same_for_all_threads(
        "smooth::smin_fields",
        || smooth::smin_fields(&src, &other, 4.0).unwrap(),
        bits,
    );
    same_for_all_threads(
        "smooth::smax_fields",
        || smooth::smax_fields(&src, &other, 4.0).unwrap(),
        bits,
    );
}

#[test]
fn distance_transforms() {
    let (src, out) = src_and_out();
    let mask = remap(&src, |v| if v > 50.0 { 1.0 } else { 0.0 });
    same_for_all_threads(
        "distance::edt_banded",
        || distance::edt_banded(&mask, out, 0.5, 40.0).unwrap(),
        bits,
    );
    same_for_all_threads(
        "distance::signed_edt_banded",
        || distance::signed_edt_banded(&mask, out, 0.5, 40.0).unwrap(),
        bits,
    );
}

#[test]
fn volume_rule() {
    let (src, out) = src_and_out();
    let cand = terrain(src.region, 5);
    let mask = remap(&terrain(src.region, 6), |v| v / 60.0);
    same_for_all_threads(
        "volume::masked_delta",
        || volume::masked_delta(&src, &cand, Some(&mask), None, 0.7).unwrap(),
        bits,
    );
    let d = volume::masked_delta(&src, &cand, Some(&mask), None, 0.7).unwrap();
    same_for_all_threads(
        "volume::preserve",
        || volume::preserve(&src, &d, out, 20.0).unwrap(),
        bits,
    );
    same_for_all_threads(
        "volume::mean_change",
        || volume::mean_change(&src, &cand, out).unwrap(),
        |v| v.to_bits(),
    );
    same_for_all_threads(
        "volume::mean_abs",
        || volume::mean_abs(&d, out).unwrap(),
        |v| v.to_bits(),
    );
}

#[test]
fn noise_and_warp() {
    let r = Region::on_grid(3.0, -101, 37, 211, 133);
    for basis in [Basis::Value, Basis::Gradient, Basis::Simplex] {
        for mode in [
            FbmMode::Standard,
            FbmMode::Ridged,
            FbmMode::Billow,
            FbmMode::Damped,
        ] {
            let f = Fbm::new(NoiseKey::new(9, 4), basis, mode, 200.0, 6, 2.0, 0.5).unwrap();
            let p = f.plan().unwrap();
            same_for_all_threads(
                "fbm::render",
                || {
                    let mut o = Field::new(FieldKind::Height, r);
                    fbm::render(&mut o, |w| p.eval(w)).unwrap();
                    o
                },
                bits,
            );
            same_for_all_threads(
                "fbm::render_d",
                || {
                    let mut o = Field::new(FieldKind::Height, r);
                    let mut d = Field::new(FieldKind::Vector2, r);
                    fbm::render_d(&mut o, &mut d, |w| p.eval_d(w)).unwrap();
                    (bits(&o), bits(&d))
                },
                |v| v.clone(),
            );
            let warp = Warp::new(&f, 30.0, 2).unwrap();
            same_for_all_threads(
                "warp",
                || {
                    let mut o = Field::new(FieldKind::Height, r);
                    fbm::render(&mut o, |w| p.eval(warp.apply(w))).unwrap();
                    o
                },
                bits,
            );
        }
    }
}

#[test]
fn flow_routing_and_streams() {
    let t = terrain(Region::on_grid(1.0, 0, 0, 160, 147), 2);
    let g = Grid::of(&t.region).unwrap();
    let f = priority_flood(t.data(), g, &Outlets::EDGES).unwrap();
    for router in [
        Router::D8,
        Router::Rho8(HashKey::for_region(1, &t.region, 1)),
    ] {
        same_for_all_threads(
            "routing::route",
            || {
                let (r, _) = routing::route(&f.filled, g, &Outlets::EDGES, &router).unwrap();
                let st = r.stack().unwrap();
                let acc = r.accumulate(&st, None).unwrap();
                let s = streams::extract(&r, &acc, 30.0, &t.region).unwrap();
                (
                    r.recv.clone(),
                    bits_of(&acc),
                    streams::stream_mask(&acc, 30.0),
                    s,
                )
            },
            |v| format!("{v:?}"),
        );
    }
    let (r, _) = routing::route(&f.filled, g, &Outlets::EDGES, &Router::D8).unwrap();
    same_for_all_threads(
        "routing::mfd",
        || {
            let m = routing::mfd(&f.filled, &r, &Outlets::EDGES, MFD_EXPONENT).unwrap();
            let acc = m.accumulate(&m.order().unwrap(), None).unwrap();
            (m, bits_of(&acc))
        },
        |v| format!("{v:?}"),
    );
}

#[test]
fn scatter_points() {
    let c = ScatterCfg::new(5, 9, 2.0, 6).unwrap();
    let r = Region::on_grid(0.5, -37, 11, 130, 101);
    same_for_all_threads(
        "scatter",
        || scatter::scatter(&c, &r, |p| if (p.x >> 34) & 1 == 0 { 1.0 } else { 0.6 }).unwrap(),
        |v| v.clone(),
    );
}

#[test]
fn sdf_and_raster() {
    let out = Region::on_grid(1.0, -40, -30, 170, 133);
    let lines = vec![
        Polyline::new(
            vec![
                DVec2::new(-30.0, -20.0),
                DVec2::new(60.0, 10.0),
                DVec2::new(10.0, 90.0),
            ],
            true,
        ),
        Polyline::new(
            (0..40)
                .map(|i| DVec2::new(i as f64 * 3.0 - 35.0, 50.0 + (i % 5) as f64 * 4.0))
                .collect(),
            false,
        ),
    ];
    let grid = SegmentGrid::new(&lines, 25.0).unwrap();
    same_for_all_threads(
        "sdf::distance_field",
        || sdf::distance_field(&grid, out),
        bits,
    );
    same_for_all_threads(
        "sdf::signed_distance_field",
        || sdf::signed_distance_field(&grid, out),
        bits,
    );
    same_for_all_threads("sdf::fill_mask", || sdf::fill_mask(&grid, out), bits);

    // A small terrain mesh plus overlapping triangles.
    let n = 20u32;
    let mut pos = Vec::new();
    for y in 0..=n {
        for x in 0..=n {
            let (fx, fy) = (x as f64 * 8.0 - 35.0, y as f64 * 6.0 - 25.0);
            pos.push(DVec3::new(fx, fy, (fx * 0.1).abs() * 5.0 + fy * 0.2));
        }
    }
    let mut tris = Vec::new();
    for y in 0..n {
        for x in 0..n {
            let i = y * (n + 1) + x;
            tris.push([i, i + 1, i + n + 1]);
            tris.push([i + 1, i + n + 2, i + n + 1]);
        }
    }
    tris.push([0, (n + 1) * (n + 1) - 1, n]);
    same_for_all_threads(
        "raster::rasterize",
        || raster::rasterize(&pos, &tris, out, -1.0).unwrap(),
        |r| (bits(&r.top), bits(&r.bottom), bits(&r.layers)),
    );
}

#[test]
fn paint_render_and_bake() {
    let mut layer = PaintLayer::with_background(0.25);
    let ops = [
        PaintOp::Paint,
        PaintOp::Add,
        PaintOp::Erase,
        PaintOp::Subtract,
        PaintOp::MaxWith,
    ];
    for (i, op) in ops.iter().enumerate() {
        let pts = (0..12)
            .map(|k| {
                [
                    k as f64 * 9.0 - 50.0 + i as f64 * 3.0,
                    (k * k) as f64 * 0.6 - 20.0,
                ]
            })
            .collect();
        layer.push(Stroke::new(*op, pts, 7.0 + i as f64)).unwrap();
    }
    let r = Region::on_grid(1.0, -60, -30, 150, 131);
    same_for_all_threads(
        "paint::render",
        || layer.render(r, FieldKind::Scalar).unwrap(),
        bits,
    );
    same_for_all_threads(
        "paint::baked",
        || layer.baked(1.0, 32).unwrap(),
        |b| format!("{b:?}"),
    );
}

/// FNV-1a 64 of the bits of a field (with its region and channel count).
fn fnv(f: &Field) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: u64| {
        for i in 0..8 {
            h ^= (b >> (8 * i)) & 0xff;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    };
    let [x, y] = f.region.world_px();
    eat(x as u64);
    eat(y as u64);
    eat(f.region.px.to_bits());
    eat(u64::from(f.region.w));
    eat(u64::from(f.region.h));
    eat(u64::from(f.channels));
    for v in f.data() {
        eat(u64::from(v.to_bits()));
    }
    h
}

/// A two-channel version of [`terrain`] (the second channel is a remapped copy).
fn terrain2(r: Region, seed: u64) -> Field {
    let t = terrain(r, seed);
    let mut f = Field::with_channels(FieldKind::Height, r, 2);
    for y in 0..r.h {
        for x in 0..r.w {
            let v = t.get(x, y, 0).unwrap();
            f.set(x, y, 0, v);
            f.set(x, y, 1, v * 0.37 - 4.0);
        }
    }
    f
}

/// Every resample and pyramid path that runs through `ops::par` (M0 close): the resample filters
/// (`ops::resample`), the box downsample and pyramid (`ops::pyramid`), the residual transfer
/// (`DeltaOf`) and the resample adapter of the evaluator (the tile store's off-grid read calls the
/// same `resample` but has no case here; `read_region_resamples_like_the_whole_field` covers it in
/// `tile::store`). Equal bits at 1, 2, 3, 4 and 7 threads, and equal to checksums taken from the single-threaded code
/// before the change (commit d9f0a42), so the parallel loops did not change one bit.
#[test]
fn resample_and_pyramid() {
    use terrane_core::eval::resample_adapter::{adapt_field, box_down};
    use terrane_core::ops::pyramid::{Pyramid, downsample, residual_transfer};
    use terrane_core::ops::resample::{Filter, resample, upsample};
    use terrane_core::spec::Upsample;

    // Sources with several bands and a short last band (and a one-band case below).
    let coarse = terrain(Region::on_grid(4.0, -5, 3, 37, 45), 21);
    let fine = terrain2(Region::on_grid(1.0, -40, 8, 203, 171), 22);
    let up = Region::on_grid(1.0, -17, 13, 131, 141);
    let down = Region::on_grid(1.5, -20, 10, 97, 77);
    let small = Region::on_grid(1.0, -3, 20, 19, 9);
    let aligned = terrain2(Region::on_grid(1.0, -64, 32, 192, 160), 23);

    type Case<'a> = (&'static str, Box<dyn Fn() -> Field + Send + Sync + 'a>);
    let cases: Vec<Case> = vec![
        (
            "catmull_rom_up",
            Box::new(|| resample(&coarse, up, Filter::CatmullRom)),
        ),
        (
            "bilinear_up",
            Box::new(|| resample(&coarse, up, Filter::Bilinear)),
        ),
        (
            "nearest_up",
            Box::new(|| resample(&coarse, up, Filter::Nearest)),
        ),
        (
            "area_down_2ch",
            Box::new(|| resample(&fine, down, Filter::Area)),
        ),
        (
            "catmull_rom_down_2ch",
            Box::new(|| resample(&fine, down, Filter::CatmullRom)),
        ),
        (
            "one_band",
            Box::new(|| resample(&coarse, small, Filter::CatmullRom)),
        ),
        ("downsample2", Box::new(|| downsample(&aligned, 2).unwrap())),
        ("downsample4", Box::new(|| downsample(&aligned, 4).unwrap())),
        (
            "box_down_unaligned",
            Box::new(|| box_down(&fine, 4).unwrap()),
        ),
        (
            "pyramid_top",
            Box::new(|| Pyramid::build(&aligned, 5).unwrap().levels[5].clone()),
        ),
        (
            "pyramid_level2",
            Box::new(|| Pyramid::build(&aligned, 5).unwrap().levels[2].clone()),
        ),
        (
            "residual_transfer",
            Box::new(|| {
                let lo = resample(&aligned, Region::on_grid(4.0, -16, 8, 48, 40), Filter::Area);
                let mut lo = lo;
                lo.data_mut().iter_mut().for_each(|v| *v = *v * 1.5 + 2.0);
                residual_transfer(&aligned, &lo).unwrap()
            }),
        ),
        (
            "upsample_delta_of",
            Box::new(|| {
                let lo = terrain2(Region::on_grid(4.0, -16, 8, 48, 40), 24);
                let dst = Region::on_grid(1.0, -40, 50, 120, 100);
                upsample(&lo, dst, Upsample::DeltaOf("h"), Some(&aligned)).unwrap()
            }),
        ),
        (
            "adapt_smooth_down",
            Box::new(|| adapt_field(&fine, down, Upsample::Smooth, None).unwrap()),
        ),
    ];
    let mut sums = Vec::new();
    for (name, f) in &cases {
        same_for_all_threads(name, f, bits);
        let pool = EvalPool::new("verify-kt", 1, 0).unwrap();
        sums.push((*name, fnv(&pool.install(f))));
    }
    // Taken from the single-threaded code at commit d9f0a42 (before the ops::par loops).
    let want: &[(&str, u64)] = &[
        ("catmull_rom_up", 0xf5d7_33f0_c5b5_d43c),
        ("bilinear_up", 0xccec_99a1_9fa0_5d6d),
        ("nearest_up", 0x8cc6_b79e_9671_dc7c),
        ("area_down_2ch", 0x91b5_74e3_cc9f_530b),
        ("catmull_rom_down_2ch", 0x3e0b_5b54_df63_4dde),
        ("one_band", 0xb9d9_a55f_d42c_9d6e),
        ("downsample2", 0x871c_3cd4_7de6_6713),
        ("downsample4", 0xa37c_c79b_f132_2f6a),
        ("box_down_unaligned", 0x3d10_95a1_01b4_0e4d),
        ("pyramid_top", 0x8542_7a12_d4d3_6157),
        ("pyramid_level2", 0x6d3c_d457_65e1_09b4),
        ("residual_transfer", 0x071b_0a50_a2d3_c154),
        ("upsample_delta_of", 0x7707_8d1d_6ca5_b2aa),
        ("adapt_smooth_down", 0x91b5_74e3_cc9f_530b),
    ];
    assert_eq!(want.len(), sums.len());
    for (name, s) in want {
        let got = sums.iter().find(|(n, _)| n == name).unwrap().1;
        assert_eq!(got, *s, "{name}: bits differ from the single-threaded code");
    }
}
