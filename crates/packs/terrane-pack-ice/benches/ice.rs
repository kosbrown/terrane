//! Bench `ice`: the kernels of the pack.
//!
//! `cargo bench -p terrane-pack-ice --bench ice`. The node speeds of the docs page
//! (`docs/nodes/ice.md`) come from `tests/speed.rs`.
//!
//! - `sia_run_128`: 50 years of the shallow ice kernel (local steps, mass balance) on a
//!   128 x 128 grid of 64 m cells over a cone-shaped mountain.
//! - `pack_ice_512`: the Pack Ice floe function on 512 x 512 pixels of 4 m.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::params::Params;
use terrane_pack_ice::floes;
use terrane_pack_ice::sia::{self, Balance, Grid, SiaCfg};

fn sia_run(c: &mut Criterion) {
    let n = 128;
    let g = Grid {
        w: n,
        h: n,
        dx: 64.0,
    };
    let bed: Vec<f64> = (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f64 - 64.0, (i / n) as f64 - 64.0);
            (3000.0 - 40.0 * (x.abs() + y.abs())).max(500.0)
        })
        .collect();
    let cfg = SiaCfg::temperate(1.0, 0.5, 50.0);
    let bal = Balance {
        ela: 1800.0,
        gradient: 0.007,
        max_accumulation: 2.0,
        max_ablation: 12.0,
        accumulation: None,
    };
    c.bench_function("sia_run_128", |b| {
        b.iter(|| {
            let mut ice = vec![0.0f64; n * n];
            black_box(sia::run(g, &bed, &mut ice, &cfg, Some(&bal), |_| Ok(())).unwrap());
            black_box(ice)
        })
    });
}

fn pack_ice(c: &mut Criterion) {
    let s = floes::settings(&Params::defaults(floes::SPEC.params), 0.0).unwrap();
    let n = 512;
    c.bench_function("pack_ice_512", |b| {
        b.iter(|| {
            let mut sum = 0.0f32;
            for i in 0..n * n {
                let (x, y) = ((i % n) as f64 * 4.0, (i / n) as f64 * 4.0);
                let depth = 1.0 + 0.05 * x;
                sum += floes::floe(&s, x, y, depth, 4.0).top;
            }
            black_box(sum)
        })
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = sia_run, pack_ice
}
criterion_main!(benches);
