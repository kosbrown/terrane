//! Bench `weather`: the kernels of the pack on 512 x 512 pixels of 16 m.
//!
//! `cargo bench -p terrane-pack-weather --bench weather`. The node speeds of the docs page
//! (`docs/nodes/weather.md`) come from `tests/speed.rs`.
//!
//! - `route_pigment_512`: flood, MFD routing and the colour mass transport of Pigment Transport.
//! - `streaks_512`: the streak lines of Mineral Staining.
//! - `jbu_4x_256`: joint bilateral upsampling of a 4-channel state to a 256 x 256 tile 4x finer.

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::{fmath, gradient};
use terrane_core::region::Region;
use terrane_pack_weather::jbu;
use terrane_pack_weather::pigment::{PigmentCfg, route_pigment};
use terrane_pack_weather::staining::{LineCfg, StainCfg, sources, streaks};

fn region() -> Region {
    Region::on_grid(16.0, 0, 0, 512, 512)
}

/// Bumpy mountains with valleys (heights in metres).
fn terrain(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let (xf, yf) = (x as f32 * r.px as f32 / 16.0, y as f32 * r.px as f32 / 16.0);
        800.0
            + 2.0 * yf
            + 300.0 * fmath::sin(xf * 0.021) * fmath::cos(yf * 0.017)
            + 40.0 * fmath::sin(xf * 0.13 + yf * 0.07)
    })
}

fn pigment(c: &mut Criterion) {
    let r = region();
    let h = terrain(r);
    let color: Vec<[f32; 4]> = h
        .data()
        .iter()
        .map(|&z| [z / 2000.0, 0.4, 0.3, 1.0])
        .collect();
    let cfg = PigmentCfg {
        pickup: 0.35,
        travel_m: 800.0,
        settle_tan: 0.14,
        focus: 1.1,
    };
    c.bench_function("route_pigment_512", |b| {
        b.iter(|| {
            let run = route_pigment(
                h.data(),
                &color,
                None,
                None,
                512,
                512,
                16.0,
                &cfg,
                || Ok(()),
            );
            black_box(run.unwrap());
        })
    });
}

fn staining(c: &mut Criterion) {
    let r = region();
    let h = terrain(r);
    let grad = gradient::gradient(&h, r).unwrap();
    let g: Vec<[f32; 2]> = grad.data().chunks(2).map(|v| [v[0], v[1]]).collect();
    let slope: Vec<f32> = g
        .iter()
        .map(|v| (v[0] * v[0] + v[1] * v[1]).sqrt())
        .collect();
    let scfg = StainCfg {
        coverage: 0.25,
        patch_m: 60.0,
        source_tan: [0.4, 0.7],
        length_m: 250.0,
        width_m: 40.0,
        seed: 1,
    };
    let src = sources(r, &slope, None, &scfg).unwrap();
    let lcfg = LineCfg {
        length_m: 250.0,
        width_m: 40.0,
        seed: 1,
    };
    c.bench_function("streaks_512", |b| {
        b.iter(|| black_box(streaks(&src, &g, r, &lcfg, || Ok(())).unwrap()))
    });
}

fn upsampling(c: &mut Criterion) {
    let s = Region::on_grid(16.0, 0, 0, 128, 128);
    let guide = terrain(s);
    let state = Field::from_fn(FieldKind::Color, s, |x, y, ch| {
        ((x * 7 + y * 3 + ch as u32) % 13) as f32 / 13.0
    });
    let t = Region::on_grid(4.0, 64, 64, 256, 256);
    let fine = terrain(t);
    c.bench_function("jbu_4x_256", |b| {
        b.iter(|| black_box(jbu::upsample(&state, &guide, fine.data(), t, 15.0).unwrap()))
    });
}

criterion_group!(benches, pigment, staining, upsampling);
criterion_main!(benches);
