//! Bench `basic`: the Noise node's renderer and the Blur kernel on 512 x 512 pixels of 16 m.
//!
//! `cargo bench -p terrane-pack-basic --bench basic` (the per-pixel tables of the docs page
//! come from `tests/speed.rs`).

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::blur;
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::Region;
use terrane_pack_basic::noise::{NoiseSettings, SPEC, render};

fn region() -> Region {
    Region::on_grid(16.0, 33, 21, 512, 512)
}

fn noise(c: &mut Criterion) {
    let r = region();
    for (name, kind) in [
        ("fbm", "fbm"),
        ("ridged", "ridged"),
        ("cellular", "cellular"),
    ] {
        let p = Params::defaults(SPEC.params).with("kind", ParamValue::Enum(kind.into()));
        let s = NoiseSettings::from_params(&p, 0).unwrap();
        c.bench_function(&format!("noise_{name}_512"), |b| {
            b.iter(|| black_box(render(r, &s).unwrap()))
        });
    }
}

fn gaussian(c: &mut Criterion) {
    let r = region();
    for sigma in [100.0, 400.0] {
        let h = blur::halo_px(sigma, r.px);
        let src = Field::from_fn(FieldKind::Height, r.expand_px(h), |x, y, _| {
            ((x * 7 + y * 13) % 101) as f32
        });
        c.bench_function(&format!("blur_{sigma}m_512"), |b| {
            b.iter(|| black_box(blur::gaussian(&src, r, sigma).unwrap()))
        });
    }
}

criterion_group!(benches, noise, gaussian);
criterion_main!(benches);
