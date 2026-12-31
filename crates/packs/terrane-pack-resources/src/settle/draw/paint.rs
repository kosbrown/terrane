//! Shapes on a tile. A shape is a function of the world position that gives its share of the
//! pixel; the order of the shapes is fixed, so tiles agree.

use crate::look::{Rgb, mix};
use glam::DVec2;
use std::ops::Range;
use terrane_core::region::Region;

/// The columns and rows of `r` whose middles lie in the box `min..max`.
pub fn pixels_in(r: Region, min: DVec2, max: DVec2) -> (Range<u32>, Range<u32>) {
    let a = (min - r.origin) / r.px - 0.5;
    let b = (max - r.origin) / r.px - 0.5;
    let span = |a: f64, b: f64, n: u32| {
        let a = a.ceil().clamp(0.0, f64::from(n)) as u32;
        let b = (b.floor() + 1.0).clamp(0.0, f64::from(n)) as u32;
        a..b.max(a)
    };
    (span(a.x, b.x, r.w), span(a.y, b.y, r.h))
}

/// The colors of a tile.
pub struct Canvas {
    pub region: Region,
    pub pixels: Vec<Rgb>,
}

impl Canvas {
    pub fn new(region: Region, pixels: Vec<Rgb>) -> Self {
        Self { region, pixels }
    }

    /// Changes each pixel in the box `min..max`.
    pub fn each(&mut self, min: DVec2, max: DVec2, mut f: impl FnMut(DVec2, &mut Rgb)) {
        let r = self.region;
        let (xs, ys) = pixels_in(r, min, max);
        for y in ys {
            for x in xs.clone() {
                let p = r.pixel_center(i64::from(x), i64::from(y));
                f(p, &mut self.pixels[y as usize * r.w as usize + x as usize]);
            }
        }
    }

    /// Lays `color` on the pixels within `reach` m of `at`; `share` is cut to 0..1.
    pub fn fill(&mut self, at: DVec2, reach: f64, color: Rgb, share: impl Fn(DVec2) -> f32) {
        let reach = DVec2::splat(reach + self.region.px);
        self.each(at - reach, at + reach, |p, c| {
            let t = share(p).clamp(0.0, 1.0);
            if t > 0.0 {
                *c = mix(*c, color, t);
            }
        });
    }

    /// A line of the width `width` m; `strength(k)` for the piece from point `k` to `k + 1`.
    pub fn line(
        &mut self,
        line: &[DVec2],
        width: f64,
        color: Rgb,
        strength: impl Fn(usize) -> f32,
    ) {
        self.line_where(line, width, color, strength, |_, _| 1.0);
    }

    /// [`Canvas::line`] with a factor `on(x, y)` for each pixel.
    pub fn line_where(
        &mut self,
        line: &[DVec2],
        width: f64,
        color: Rgb,
        strength: impl Fn(usize) -> f32,
        on: impl Fn(u32, u32) -> f32,
    ) {
        let r = self.region;
        let reach = DVec2::splat(0.5 * width + r.px);
        let Some(first) = line.first() else { return };
        let (min, max) = line
            .iter()
            .fold((*first, *first), |(a, b), p| (a.min(*p), b.max(*p)));
        let (xs, ys) = pixels_in(r, min - reach, max + reach);
        if xs.is_empty() || ys.is_empty() {
            return;
        }
        // the pieces of one line meet, so the strongest one counts and not the sum
        let w = xs.len();
        let mut share = vec![0.0f32; w * ys.len()];
        for (k, ab) in line.windows(2).enumerate() {
            let (a, b) = (ab[0], ab[1]);
            let (px, py) = pixels_in(r, a.min(b) - reach, a.max(b) + reach);
            let full = strength(k);
            for y in py {
                for x in px.clone() {
                    let p = r.pixel_center(i64::from(x), i64::from(y));
                    let v = full * line_share(distance(p, a, b), width, r.px);
                    let o = &mut share[(y - ys.start) as usize * w + (x - xs.start) as usize];
                    *o = o.max(v);
                }
            }
        }
        for y in ys.clone() {
            for x in xs.clone() {
                let t = share[(y - ys.start) as usize * w + (x - xs.start) as usize];
                if t > 0.0 {
                    let c = &mut self.pixels[y as usize * r.w as usize + x as usize];
                    *c = mix(*c, color, t * on(x, y));
                }
            }
        }
    }
}

/// The share of a pixel of `px` m that a line of `width` m covers at the distance `d`.
pub fn line_share(d: f64, width: f64, px: f64) -> f32 {
    let v = (0.5 * (width + px) - d).clamp(0.0, width.min(px)) / px;
    v as f32
}

/// Distance of `p` to the piece from `a` to `b`.
pub fn distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let d = b - a;
    let l = d.length_squared();
    let t = if l > 0.0 {
        ((p - a).dot(d) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + d * t)
}
