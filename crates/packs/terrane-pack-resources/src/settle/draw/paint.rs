//! Shapes on a tile. A shape is a function of the world position that gives its share of the
//! pixel; the order of the shapes is fixed, so tiles agree.

use crate::look::Rgb;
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

/// A color times its share, and the share of the pixel that is painted.
pub type Paint = [f32; 4];

/// Lays `color` with the share `t` on a pixel.
#[inline]
pub fn lay(o: &mut Paint, color: Rgb, t: f32) {
    for k in 0..3 {
        o[k] += (color[k] - o[k]) * t;
    }
    o[3] += (1.0 - o[3]) * t;
}

/// `ground` below a painted pixel.
#[inline]
pub fn over(ground: Rgb, o: &Paint) -> Rgb {
    [0, 1, 2].map(|k| ground[k] * (1.0 - o[3]) + o[k])
}

/// A clear sheet on a tile, on which the places are painted.
pub struct Canvas {
    pub region: Region,
    pub pixels: Vec<Paint>,
}

impl Canvas {
    pub fn new(region: Region) -> Self {
        Self {
            region,
            pixels: vec![[0.0; 4]; region.pixel_count() as usize],
        }
    }

    /// A clear sheet on the part of `region` in the box `min..max`.
    pub fn blank(region: Region, min: DVec2, max: DVec2) -> Self {
        let (xs, ys) = pixels_in(region, min, max);
        let (w, h) = (xs.len() as u32, ys.len() as u32);
        let origin = region.origin + DVec2::new(xs.start.into(), ys.start.into()) * region.px;
        Self {
            region: Region {
                origin,
                w,
                h,
                ..region
            },
            pixels: vec![[0.0; 4]; w as usize * h as usize],
        }
    }

    /// Lays `color` on the pixels where `on` is painted.
    pub fn over(&mut self, on: &Canvas, color: Rgb, full: f32) {
        let (r, small) = (self.region, on.region);
        let from = ((small.origin - r.origin) / r.px).round();
        for (i, v) in on.pixels.iter().enumerate().filter(|v| v.1[3] > 0.0) {
            let x = from.x as usize + i % small.w as usize;
            let y = from.y as usize + i / small.w as usize;
            let c = &mut self.pixels[y * r.w as usize + x];
            lay(c, color, v[3] * full);
        }
    }

    /// Changes each pixel in the box `min..max`.
    pub fn each(&mut self, min: DVec2, max: DVec2, mut f: impl FnMut(DVec2, &mut Paint)) {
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
                lay(c, color, t);
            }
        });
    }

    /// The ground inside of a closed line, which can have bays. Each pixel has four rows.
    pub fn area(&mut self, line: &[DVec2], color: Rgb, full: f32) {
        const ROWS: u32 = 4;
        let r = self.region;
        let Some(first) = line.first() else { return };
        let (min, max) = (line.iter()).fold((*first, *first), |(a, b), p| (a.min(*p), b.max(*p)));
        let half = DVec2::splat(0.5 * r.px);
        let (xs, ys) = pixels_in(r, min - half, max + half);
        let mut hits: Vec<f64> = Vec::new();
        let mut share = vec![0.0f32; xs.len()];
        for y in ys {
            share.fill(0.0);
            for row in 0..ROWS {
                let up = (f64::from(row) + 0.5) / f64::from(ROWS) - 0.5;
                let at = r.pixel_center(0, i64::from(y)).y + up * r.px;
                hits.clear();
                for (k, a) in line.iter().enumerate() {
                    let b = line[(k + 1) % line.len()];
                    if (a.y > at) != (b.y > at) {
                        hits.push(a.x + (b.x - a.x) * (at - a.y) / (b.y - a.y));
                    }
                }
                hits.sort_by(f64::total_cmp);
                for ab in hits.chunks_exact(2) {
                    for x in xs.clone() {
                        let m = r.pixel_center(i64::from(x), i64::from(y)).x;
                        let part = |e: f64| ((m - e) / r.px + 0.5).clamp(0.0, 1.0);
                        share[(x - xs.start) as usize] +=
                            (part(ab[0]) - part(ab[1])) as f32 / ROWS as f32;
                    }
                }
            }
            for x in xs.clone() {
                let t = share[(x - xs.start) as usize];
                if t > 0.0 {
                    let c = &mut self.pixels[y as usize * r.w as usize + x as usize];
                    lay(c, color, t.min(1.0) * full);
                }
            }
        }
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
                    lay(c, color, t * on(x, y));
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
