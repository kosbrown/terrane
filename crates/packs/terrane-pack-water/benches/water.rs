//! Bench `water`: the kernels of the pack.
//!
//! `cargo bench -p terrane-pack-water --bench water`. The node speeds of the docs page
//! (`docs/nodes/water.md`) are CLI timings of the fixture project.
//!
//! - `meander_1000`: 1000 migration steps of a perturbed 10 km line, 50 m wide, with cutoffs.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use glam::DVec2;
use std::hint::black_box;
use terrane_core::region::DRect;
use terrane_pack_water::meander::{MeanderCfg, migrate};

fn meander(c: &mut Criterion) {
    let start = vec![DVec2::new(1000.0, 5000.0), DVec2::new(11000.0, 5000.0)];
    let cfg = MeanderCfg {
        width: 50.0,
        steps: 1000,
        rate: 0.1,
        belt: 2500.0,
        wander: 0.5,
        cutoffs: true,
        cutoff_widths: 1.0,
        seed: 7,
        salt: 0,
        bounds: DRect::new(DVec2::ZERO, DVec2::splat(12000.0)),
    };
    c.bench_function("meander_1000", |b| {
        b.iter(|| migrate(black_box(&start), &cfg, |_| 1.0, |_| Ok(())).unwrap())
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = meander
}
criterion_main!(benches);
