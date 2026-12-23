//! Bench `flow` (E4): priority-flood, routing, stack and accumulation, MFD (fixed and, since HR8,
//! adaptive exponent), stochastic accumulation (HL6, default density on the adaptive graph)
//! and hierarchical routing at 512 and 1024. The per-cell passes (steepest neighbour, MFD weights) run through
//! ops::par, so the routing benches are measured at 1 and 4 threads; the flood is sequential.
//!
//! Run: `cargo bench -p terrane-core --bench flow` (add `-- --quick` for a short run).

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::flow::priority_flood::{Grid, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{
    HashKey, MFD_EXPONENT, MfdExponent, Router, inherit, mfd, mfd_with, route,
};
use terrane_core::ops::flow::stochastic::{StochasticKey, accumulate};
use terrane_core::ops::hash::hash_unit;
use terrane_core::ops::pyramid::downsample;
use terrane_core::region::Region;

/// Value noise with 5 octaves plus a tilt (the same kind of surface as the unit tests).
fn terrain(res: u32) -> Field {
    let region = Region::on_grid(1.0, 0, 0, res, res);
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
        (v + y as f64 * 0.05) as f32
    })
}

fn bench_flow(c: &mut Criterion) {
    let pools: Vec<EvalPool> = [1u32, 4]
        .iter()
        .map(|&n| EvalPool::new("terrane-bench", n, 0).expect("pool"))
        .collect();
    let mut g = c.benchmark_group("flow");
    g.sample_size(10);
    for res in [512u32, 1024] {
        let t = terrain(res);
        let grid = Grid::of(&t.region).expect("grid");
        let o = Outlets::EDGES;
        g.bench_with_input(BenchmarkId::new("priority_flood", res), &res, |b, _| {
            b.iter(|| black_box(priority_flood(t.data(), grid, &o).expect("flood")))
        });
        let f = priority_flood(t.data(), grid, &o).expect("flood");
        let router = Router::Rho8(HashKey::for_region(1, &t.region, 1));
        for pool in &pools {
            let id = format!("{res}/t{}", pool.threads());
            g.bench_with_input(BenchmarkId::new("route_rho8", &id), &res, |b, _| {
                b.iter(|| {
                    pool.install(|| black_box(route(&f.filled, grid, &o, &router).expect("route")))
                })
            });
        }
        let (r, _) = route(&f.filled, grid, &o, &router).expect("route");
        g.bench_with_input(BenchmarkId::new("stack_accumulate", res), &res, |b, _| {
            b.iter(|| {
                let st = r.stack().expect("stack");
                black_box(r.accumulate(&st, None).expect("acc"))
            })
        });
        for pool in &pools {
            let id = format!("{res}/t{}", pool.threads());
            g.bench_with_input(BenchmarkId::new("mfd_accumulate", &id), &res, |b, _| {
                b.iter(|| {
                    pool.install(|| {
                        let m = mfd(&f.filled, &r, &o, MFD_EXPONENT).expect("mfd");
                        let ord = m.order().expect("order");
                        black_box(m.accumulate(&ord, None).expect("acc"))
                    })
                })
            });
            g.bench_with_input(
                BenchmarkId::new("mfd_adaptive_accumulate", &id),
                &res,
                |b, _| {
                    b.iter(|| {
                        pool.install(|| {
                            let m = mfd_with(&f.filled, &r, &o, MfdExponent::ADAPTIVE, 1.0)
                                .expect("mfd");
                            let ord = m.order().expect("order");
                            black_box(m.accumulate(&ord, None).expect("acc"))
                        })
                    })
                },
            );
            let m = mfd_with(&f.filled, &r, &o, MfdExponent::ADAPTIVE, 1.0).expect("mfd");
            let key = StochasticKey::for_region(1, &t.region);
            g.bench_with_input(
                BenchmarkId::new("stochastic_accumulate", &id),
                &res,
                |b, _| {
                    b.iter(|| pool.install(|| black_box(accumulate(&m, None, &key).expect("acc"))))
                },
            );
        }
        if res == 1024 {
            let coarse = downsample(&t, 2).expect("downsample");
            let pg = Grid::of(&coarse.region).expect("grid");
            let pf = priority_flood(coarse.data(), pg, &o).expect("flood");
            let pr = route(&pf.filled, pg, &o, &Router::D8).expect("route").0;
            g.bench_function("inherit_512_to_1024", |b| {
                b.iter(|| {
                    black_box(
                        inherit(t.data(), &t.region, &o, &pr, &coarse.region, &Router::D8)
                            .expect("inherit"),
                    )
                })
            });
        }
    }
    g.finish();
}

criterion_group!(benches, bench_flow);
criterion_main!(benches);
