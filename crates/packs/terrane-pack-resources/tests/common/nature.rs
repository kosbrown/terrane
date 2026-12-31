//! Ground that looks like nature, and files with pictures: for the tests of package P1 that a
//! person looks at.

#![allow(dead_code, clippy::unwrap_used)]

use crate::common::worlds::{self, TestWorld};
use glam::DVec2;
use std::path::Path;
use std::sync::Arc;
use terrane_core::field::Field;
use terrane_core::ops::fmath;
use terrane_core::region::DRect;

/// A world of `size` km with a ground of its own.
pub fn world(size: f64, f: impl Fn(f64, f64) -> f64 + Send + Sync + 'static) -> TestWorld {
    let mut w = worlds::good_plain().bare();
    w.name = "own";
    w.info.rect = DRect::new(DVec2::ZERO, DVec2::splat(size * 1000.0));
    w.height = Arc::new(f);
    w
}

/// Ground that looks like nature, for the pictures: noise with ridges and plains, and a coast.
pub fn natural(size: f64) -> TestWorld {
    use terrane_core::noise::simplex::simplex2;
    use terrane_core::noise::value::{Freq, NoiseKey, WPos, lattice2};
    let side = size * 1000.0;
    let noise = move |x: f64, y: f64, wave: f64, k: u32| {
        let q = 4_294_967_296.0;
        let p = WPos::new((x * q) as i64, (y * q) as i64);
        let f = Freq::from_period_m(wave as f32).unwrap();
        f64::from(simplex2(NoiseKey::new(11, 5).octave(k), &lattice2(p, f)).v)
    };
    let mut w = world(size, move |x, y| {
        let base = side.min(90_000.0) / 2.0;
        let (mut h, mut a, mut damp) = (0.0, 0.5, 1.0);
        for k in 0..9 {
            let v = 1.0 - noise(x, y, base / f64::from(1 << k), k).abs();
            h += a * v * v * damp;
            damp = (v * v).min(1.0);
            a *= 0.45;
        }
        let tall = (side / 16_000.0).sqrt().min(2.5) * 900.0;
        let high = (0.5 + 0.9 * noise(x, y, side * 0.6, 20)).clamp(0.02, 1.0);
        let bend = 0.12 * noise(x, y, side * 0.4, 21) + 0.03 * noise(x, y, side * 0.09, 22);
        let coast = (x + y) / side - 0.4 + bend;
        tall * (0.15 * coast + h * high * coast.clamp(-0.1, 0.5))
    });
    w.name = "natural";
    w
}

/// A mask as grey, a color as sRGB bytes.
pub fn plain(v: &[f32]) -> [u8; 3] {
    match v {
        [r, g, b, ..] => [*r, *g, *b].map(|v| {
            let v = if v < 0.003_130_8 {
                12.92 * v
            } else {
                1.055 * fmath::powf(v, 1.0 / 2.4) - 0.055
            };
            (v * 255.0 + 0.5) as u8
        }),
        _ => [(v[0] * 255.0) as u8; 3],
    }
}

/// Writes a PPM file, north up.
pub fn save(file: &Path, f: &Field, color: impl Fn(&[f32]) -> [u8; 3]) {
    let (w, h, c) = (
        f.region.w as usize,
        f.region.h as usize,
        f.channels as usize,
    );
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    for y in (0..h).rev() {
        for x in 0..w {
            let i = (y * w + x) * c;
            out.extend(color(&f.data()[i..i + c]));
        }
    }
    std::fs::write(file, out).unwrap();
}
