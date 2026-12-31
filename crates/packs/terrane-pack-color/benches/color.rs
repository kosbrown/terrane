//! Bench `color`: the colour table of Palette Map and the blend loop of Color Layers on
//! 512 x 512 pixels (the per-pixel tables of the docs page come from `tests/speed.rs`).
//!
//! `cargo bench -p terrane-pack-color --bench color`

#![allow(clippy::unwrap_used)]

use criterion::{Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use terrane_color::{Gradient, Rgba};
use terrane_pack_color::color_layers::{Blend, composite};
use terrane_pack_color::lut::ColorLut;
use terrane_pack_color::water_tint::{PRESETS, TintSettings};

const PX: usize = 512 * 512;

fn lut(c: &mut Criterion) {
    let g = Gradient::from_colors_even(&[
        Rgba::rgb(0.02, 0.05, 0.01),
        Rgba::rgb(0.3, 0.25, 0.1),
        Rgba::rgb(0.6, 0.6, 0.6),
        Rgba::WHITE,
    ])
    .unwrap();
    c.bench_function("lut_build", |b| b.iter(|| black_box(ColorLut::new(&g))));
    let l = ColorLut::new(&g);
    c.bench_function("lut_sample_512", |b| {
        b.iter(|| {
            let mut acc = 0.0f32;
            for i in 0..PX {
                acc += l.sample(i as f32 / PX as f32)[1];
            }
            black_box(acc)
        })
    });
}

fn blend(c: &mut Criterion) {
    for m in [Blend::Normal, Blend::Overlay, Blend::SoftLight] {
        c.bench_function(&format!("composite_{m:?}_512"), |b| {
            b.iter(|| {
                let mut px = [0.3f32, 0.4, 0.5, 1.0];
                for i in 0..PX {
                    composite(&mut px, [0.6, 0.2, (i % 7) as f32 / 7.0, 1.0], 0.5, m);
                }
                black_box(px)
            })
        });
    }
}

fn water(c: &mut Criterion) {
    let s = TintSettings {
        presets: [PRESETS[0].2, PRESETS[1].2, PRESETS[3].2, PRESETS[2].2],
        default_type: 2,
        clarity: 1.0,
        turbidity: 0.1,
        shore: 1.0,
        foam: 0.3,
        depth_shading: 1.0,
        full_depth: 500.0,
    };
    c.bench_function("water_tint_512", |b| {
        b.iter(|| {
            let mut acc = 0.0f32;
            for i in 0..PX {
                let mut px = [0.4f32, 0.35, 0.3, 1.0];
                s.tint(&mut px, (i % 300) as f32 * 0.05, 2);
                acc += px[2];
            }
            black_box(acc)
        })
    });
}

criterion_group!(benches, lut, blend, water);
criterion_main!(benches);
