//! Bench `noise` (E3): noise kernels and scatter on 512 x 512 fields at 1 and 4 threads.
//!
//! Run: `cargo bench -p terrane-core --bench noise` (add `-- --quick` for a short run).

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::noise::cellular::cellular2;
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, render};
use terrane_core::noise::value::{Freq, NoiseKey, lattice2};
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
        let base =
            Fbm::new(key, Basis::Gradient, FbmMode::Standard, 128.0, 4, 2.0, 0.5).expect("fbm");
        let warp = Warp::new(&base, 30.0, 1).expect("warp");
        let plan = base.plan().expect("plan");
        g.bench_with_input(BenchmarkId::new("warp1_fbm4_512", t), &t, |b, _| {
            let mut f = Field::new(FieldKind::Height, region);
            b.iter(|| pool.install(|| render(black_box(&mut f), |w| plan.eval(warp.apply(w)))));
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
