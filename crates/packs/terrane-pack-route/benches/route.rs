//! Bench `route` (N04): Route Grade on the whole default world at 512 x 512 (32 m pixels) and at
//! 2048 x 2048 (8 m pixels), at 1 and 4 threads, the profile solve alone, and the action Assist
//! route on a 1024 grid.
//!
//! Run: `cargo bench -p terrane-pack-route --bench route` (add `-- --quick` for a short run).
//!
//! The road: a smooth open Bezier curve of 6 knots across the world (about 19 km long) and a
//! closed ring of 8 knots (about 13 km), on a wavy tilted terrain; the coarse height is the
//! terrain at 1024 (16 m). ns per pixel = time / pixels. Results are in `docs/nodes/route.md`.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use glam::DVec2;
use std::hint::black_box;
use terrane_core::ctx::{MemBackend, ViewInfo};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_route::assist::ACTION_ID;
use terrane_pack_route::grade::{GradeSettings, RouteGrade, SPEC, solve_road};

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

fn roads() -> PathSet {
    let line = smooth(PathCurve {
        knots: [
            (500.0, 2000.0),
            (4000.0, 6000.0),
            (8000.0, 5000.0),
            (12000.0, 10000.0),
            (14000.0, 13000.0),
            (15800.0, 15000.0),
        ]
        .iter()
        .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
        .collect(),
        closed: false,
        kind: CurveKind::Bezier,
    });
    let ring = smooth(PathCurve {
        knots: (0..8)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / 8.0;
                let (s, c) = fmath::sin_cos64(a);
                Knot::at(DVec2::new(9000.0 + 2000.0 * c, 9000.0 + 2000.0 * s))
            })
            .collect(),
        closed: true,
        kind: CurveKind::Bezier,
    });
    PathSet {
        paths: vec![line, ring],
    }
}

fn terrain(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(x as i64, y as i64);
        (300.0
            + 0.03 * p.x
            + 120.0 * fmath::sin64(p.y / 900.0)
            + 80.0 * fmath::cos64(p.x / 700.0)
            + 15.0 * fmath::sin64((p.x + p.y) / 97.0)) as f32
    })
}

fn bench(c: &mut Criterion) {
    let pools: Vec<EvalPool> = [1u32, 4]
        .iter()
        .map(|&n| EvalPool::new("terrane-bench", n, 0).expect("pool"))
        .collect();
    let world = WorldInfo::default();
    let set = roads();
    let coarse = terrain(world.grid_region(1024));
    let p = Params::defaults(SPEC.params);
    let mut g = c.benchmark_group("route");
    g.sample_size(10);
    for res in [512u32, 2048] {
        let r = world.grid_region(res);
        let h = terrain(r);
        for pool in &pools {
            let t = pool.threads();
            g.bench_with_input(
                BenchmarkId::new(format!("route_grade_{res}"), t),
                &t,
                |b, _| {
                    b.iter(|| {
                        pool.install(|| {
                            let mut mb = MemBackend::new(&SPEC, r)
                                .with_params(&p)
                                .expect("params")
                                .input("height", h.clone())
                                .input("route", set.clone())
                                .coarse_input("height", coarse.clone());
                            mb.run(&RouteGrade).expect("eval");
                            black_box(mb.take_outputs());
                        })
                    })
                },
            );
        }
    }
    let s = GradeSettings::from_params(&Params::normalize(SPEC.params, &p).expect("params"))
        .expect("settings");
    g.bench_function("profile_solve", |b| {
        b.iter(|| {
            black_box(
                solve_road(&set, Some(&coarse), &s)
                    .expect("solve")
                    .lines
                    .len(),
            )
        })
    });
    let ap = p
        .clone()
        .with("assist_from", ParamValue::Int(2))
        .with("assist_to", ParamValue::Int(4));
    g.bench_function("assist_route_1024", |b| {
        b.iter(|| {
            let mut mb = MemBackend::new(&SPEC, world.grid_region(1024))
                .with_params(&ap)
                .expect("params")
                .input("height", coarse.clone())
                .input("route", set.clone());
            black_box(
                mb.run_action(&RouteGrade, ACTION_ID, ViewInfo::default(), None)
                    .expect("action"),
            );
        })
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
