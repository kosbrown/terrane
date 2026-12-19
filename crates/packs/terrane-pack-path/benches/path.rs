//! Bench `path` (N03): the field nodes of the path pack on the whole default world at 512 x 512
//! (32 m pixels), at 1 and 4 threads, and the Contour Surface solve.
//!
//! Run: `cargo bench -p terrane-pack-path --bench path` (add `-- --quick` for a short run).
//!
//! The curves: a smooth open curve of 5 knots across the world (about 16 km long) and a closed
//! ring of 14 knots (radius about 3 km), both Bezier. ns per pixel = time / 262,144. The
//! Contour Surface entry is `prepare` at S = 1024 (1,126 x 1,126 cells with the margin) on 8
//! rings, plus the tile phase on the 512 grid. Results are in `docs/nodes/path.md`.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use glam::DVec2;
use std::hint::black_box;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::world::WorldInfo;
use terrane_pack_path::{contour, distance_field, flatten, region_mask, sweep};

const SIZE: u32 = 512;

fn smooth(mut c: PathCurve) -> PathCurve {
    let n = c.knots.len();
    let pos: Vec<DVec2> = c.knots.iter().map(|k| k.pos).collect();
    for i in 0..n {
        let prev = pos[if i > 0 {
            i - 1
        } else if c.closed {
            n - 1
        } else {
            i
        }];
        let next = pos[if i + 1 < n {
            i + 1
        } else if c.closed {
            0
        } else {
            i
        }];
        c.knots[i].handle_out = (next - prev) / 6.0;
        c.knots[i].handle_in = -(next - prev) / 6.0;
    }
    c
}

fn ring(c: DVec2, rad: f64, n: usize, e: Option<f32>) -> PathCurve {
    smooth(PathCurve {
        knots: (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                let (s, co) = fmath::sin_cos64(a);
                let w = 1.0 + 0.15 * fmath::sin64(3.0 * a);
                let mut k = Knot::at(c + DVec2::new(co, s) * rad * w);
                k.elevation = e;
                k
            })
            .collect(),
        closed: true,
        kind: CurveKind::Bezier,
    })
}

fn curves() -> PathSet {
    let line = smooth(PathCurve {
        knots: [
            (500.0, 2000.0),
            (4000.0, 6000.0),
            (8000.0, 5000.0),
            (12000.0, 10000.0),
            (15800.0, 12000.0),
        ]
        .iter()
        .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
        .collect(),
        closed: false,
        kind: CurveKind::Bezier,
    });
    PathSet {
        paths: vec![line, ring(DVec2::new(9000.0, 9000.0), 3000.0, 14, None)],
    }
}

fn run(node: &dyn Node, p: &Params, b: MemBackend) {
    let mut b = b.with_params(p).expect("params");
    b.run(node).expect("eval");
    black_box(b.take_outputs());
}

fn bench(c: &mut Criterion) {
    let pools: Vec<EvalPool> = [1u32, 4]
        .iter()
        .map(|&n| EvalPool::new("terrane-bench", n, 0).expect("pool"))
        .collect();
    let world = WorldInfo::default();
    let r = world.grid_region(SIZE);
    let set = curves();
    let base = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + y) as f32 * 2.0);
    let mut g = c.benchmark_group("path");
    g.sample_size(10);
    for pool in &pools {
        let t = pool.threads();
        let p =
            Params::defaults(region_mask::SPEC.params).with("feather", ParamValue::Float(100.0));
        g.bench_with_input(BenchmarkId::new("region_mask", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| {
                    let mb = MemBackend::new(&region_mask::SPEC, r).input("path", set.clone());
                    run(&region_mask::RegionMask, &p, mb)
                })
            })
        });
        let p = Params::defaults(distance_field::SPEC.params);
        g.bench_with_input(BenchmarkId::new("distance_field", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| {
                    let mb = MemBackend::new(&distance_field::SPEC, r).input("path", set.clone());
                    run(&distance_field::DistanceField, &p, mb)
                })
            })
        });
        let p = Params::defaults(sweep::SPEC.params).with("width", ParamValue::Float(600.0));
        g.bench_with_input(BenchmarkId::new("profile_sweep", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| {
                    let mb = MemBackend::new(&sweep::SPEC, r)
                        .input("path", set.clone())
                        .input("base", base.clone());
                    run(&sweep::ProfileSweep, &p, mb)
                })
            })
        });
        let p = Params::defaults(flatten::SPEC.params)
            .with("level_from", ParamValue::Enum("absolute".into()));
        g.bench_with_input(BenchmarkId::new("flatten_area", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| {
                    let mb = MemBackend::new(&flatten::SPEC, r)
                        .input("area", set.clone())
                        .input("height", base.clone());
                    run(&flatten::FlattenArea, &p, mb)
                })
            })
        });
        let rings = PathSet {
            paths: (0..8)
                .map(|k| {
                    ring(
                        DVec2::new(8192.0, 8192.0),
                        6000.0 - 700.0 * k as f64,
                        14,
                        Some(200.0 * k as f32),
                    )
                })
                .collect(),
        };
        let sr = world.grid_region(1024).expand_px(51);
        let p = Params::defaults(contour::SPEC.params);
        g.bench_with_input(BenchmarkId::new("contour_surface_s1024", t), &t, |b, _| {
            b.iter(|| {
                pool.install(|| {
                    let mut mb = MemBackend::new(&contour::SPEC, sr)
                        .with_params(&p)
                        .expect("params")
                        .input("contours", rings.clone());
                    let st = mb.run_prepare(&contour::ContourSurface).expect("prepare");
                    let mb = MemBackend::new(&contour::SPEC, r)
                        .input("contours", rings.clone())
                        .global(st);
                    run(&contour::ContourSurface, &p, mb)
                })
            })
        });
    }
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
