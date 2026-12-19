//! Bench `aeolian`: the kernels of the pack.
//!
//! `cargo bench -p terrane-pack-aeolian --bench aeolian`. The node speeds of the docs page
//! (`docs/nodes/aeolian.md`) come from `tests/speed.rs`.
//!
//! - `slab_run_256`: 50 sweeps of the slab model on a 256 x 256 wind-aligned grid (west wind).
//! - `relax_talus_512`: 16 steps of the layered relaxation (the tile phase of Wind Sand).
//! - `snow_runout_512`: the avalanche run-out of Snow Cover on 512 x 512 pixels.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use glam::DVec2;
use std::hint::black_box;
use terrane_core::ops::fmath;
use terrane_core::region::DRect;
use terrane_pack_aeolian::relax::{self, Grid, Rule};
use terrane_pack_aeolian::slab::{self, SlabCfg, SlabIn, WindGrid};
use terrane_pack_aeolian::snow;

fn bumps(n: usize, amp: f32) -> Vec<f32> {
    (0..n * n)
        .map(|i| {
            let (x, y) = ((i % n) as f32, (i / n) as f32);
            amp * fmath::sin(x * 0.05) * fmath::cos(y * 0.043)
                + 0.2 * amp * fmath::sin(x * 0.31 + y * 0.17)
        })
        .collect()
}

fn slab_run(c: &mut Criterion) {
    let g = WindGrid::new(DRect::new(DVec2::ZERO, DVec2::splat(256.0)), 1.0, DVec2::X);
    let bed = vec![0.0f32; g.w * g.h];
    let cfg = SlabCfg {
        hop: 3,
        slab: 0.2,
        px: 1.0,
        shadow_tan: 0.268,
        repose_tan: 0.649,
        p_sand: 0.6,
        p_bare: 0.4,
        sweeps: 50,
        seed: 1,
    };
    c.bench_function("slab_run_256", |b| {
        b.iter(|| {
            let inp = SlabIn {
                bed: &bed,
                collect: None,
                block: None,
            };
            black_box(slab::run(&g, &cfg, &inp, vec![8; g.w * g.h], |_| Ok(())).unwrap())
        })
    });
}

fn relax_talus(c: &mut Criterion) {
    let n = 512;
    let bed = bumps(n, 30.0);
    let layer0: Vec<f32> = bumps(n, 4.0).iter().map(|v| v.abs()).collect();
    c.bench_function("relax_talus_512", |b| {
        b.iter(|| {
            let mut l = layer0.clone();
            relax::relax(
                Grid {
                    w: n,
                    h: n,
                    px: 4.0,
                },
                &bed,
                &mut l,
                Rule::Talus {
                    tan: 0.65,
                    rate: 0.125,
                },
                16,
                || Ok(()),
            )
            .unwrap();
            black_box(l)
        })
    });
}

fn snow_runout(c: &mut Criterion) {
    let n = 512;
    let bed = bumps(n, 200.0);
    let snow0 = vec![1.0f32; n * n];
    c.bench_function("snow_runout_512", |b| {
        b.iter(|| black_box(snow::runout(n, n, 8.0, &bed, &snow0, 0.84, || Ok(())).unwrap()))
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = slab_run, relax_talus, snow_runout
}
criterion_main!(benches);
