//! Bench `noise` (E3): noise kernels and scatter on 512 x 512 fields at 1 and 4 threads.
//!
//! Run: `cargo bench -p terrane-core --bench noise` (add `-- --quick` for a short run).
//!
//! Each noise kernel is timed twice: pointwise (`render(|w| plan.eval(w))`, one position per
//! call) and row-wise (`render_many` with `eval_many`, `cellular2_many`, `apply_many`, the
//! `_many` ids). Both give the same bits; the row-wise path reuses lattice-cell hashes.

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::noise::cellular::{CellSample, cellular2, cellular2_many};
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, render, render_many};
use terrane_core::noise::value::{Freq, NoiseKey, WPos, lattice2};
use terrane_core::noise::warp::Warp;
use terrane_core::ops::scatter::{ScatterCfg, scatter};
use terrane_core::region::Region;

const SIZE: u32 = 512;

fn bench_noise(c: &mut Criterion) {
    let pools: Vec<EvalPool> = [1u32, 4]
        .iter()
        .map(|&n| EvalPool::new("terrane-bench", n, 0).expect("pool"))
        .collect();
    let region = Region::on_grid(1.0, 0, 0, SIZE, SIZE);
    let key = NoiseKey::new(1, 2);
    let mut g = c.benchmark_group("noise");
    g.sample_size(10);
    for pool in &pools {
        let t = pool.threads();
        for (name, basis) in [
            ("value", Basis::Value),
            ("gradient", Basis::Gradient),
            ("simplex", Basis::Simplex),
        ] {
            let plan = Fbm::new(key, basis, FbmMode::Standard, 128.0, 8, 2.0, 0.5)
                .expect("fbm")
                .plan()
                .expect("plan");
            g.bench_with_input(
                BenchmarkId::new(format!("fbm8_{name}_512"), t),
                &t,
                |b, _| {
                    let mut f = Field::new(FieldKind::Height, region);
                    b.iter(|| pool.install(|| render(black_box(&mut f), |w| plan.eval(w))));
                },
            );
            g.bench_with_input(
                BenchmarkId::new(format!("fbm8_{name}_many_512"), t),
                &t,
                |b, _| {
                    let mut f = Field::new(FieldKind::Height, region);
                    b.iter(|| {
                        pool.install(|| {
                            render_many(black_box(&mut f), |ps, row| plan.eval_many(ps, row))
                        })
                    });
                },
            );
        }
        let freq = Freq::from_period_m(16.0).expect("freq");
        g.bench_with_input(BenchmarkId::new("cellular_512", t), &t, |b, _| {
            let mut f = Field::new(FieldKind::Height, region);
            b.iter(|| {
                pool.install(|| {
                    render(black_box(&mut f), |w| {
                        cellular2(key, &lattice2(w, freq), 1.0).f1
                    })
                })
            });
        });
        g.bench_with_input(BenchmarkId::new("cellular_many_512", t), &t, |b, _| {
            let mut f = Field::new(FieldKind::Height, region);
            b.iter(|| {
                pool.install(|| {
                    render_many(black_box(&mut f), |ps, row| {
                        let mut cs = vec![CellSample::default(); ps.len()];
                        cellular2_many(key, freq, 1.0, ps, &mut cs);
                        for (v, c) in row.iter_mut().zip(&cs) {
                            *v = c.f1;
                        }
                    })
                })
            });
        });
        let base =
            Fbm::new(key, Basis::Gradient, FbmMode::Standard, 128.0, 4, 2.0, 0.5).expect("fbm");
        let warp = Warp::new(&base, 30.0, 1).expect("warp");
        let plan = base.plan().expect("plan");
        g.bench_with_input(BenchmarkId::new("warp1_fbm4_512", t), &t, |b, _| {
            let mut f = Field::new(FieldKind::Height, region);
            b.iter(|| pool.install(|| render(black_box(&mut f), |w| plan.eval(warp.apply(w)))));
        });
        g.bench_with_input(BenchmarkId::new("warp1_fbm4_many_512", t), &t, |b, _| {
            let mut f = Field::new(FieldKind::Height, region);
            b.iter(|| {
                pool.install(|| {
                    render_many(black_box(&mut f), |ps, row| {
                        let mut qs = vec![WPos::default(); ps.len()];
                        warp.apply_many(ps, &mut qs);
                        plan.eval_many(&qs, row);
                    })
                })
            });
        });
        let cfg = ScatterCfg::new(3, 4, 2.0, 8).expect("cfg");
        g.bench_with_input(BenchmarkId::new("scatter_r2_512", t), &t, |b, _| {
            b.iter(|| pool.install(|| scatter(&cfg, black_box(&region), |_| 1.0)));
        });
    }
    g.finish();
}

criterion_group!(benches, bench_noise);
criterion_main!(benches);
