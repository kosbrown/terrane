//! Image planes: channel selection, deband, coarser reading levels and the sampler.
//!
//! A [`Plane`] holds one or more channels of an image in **file order** (row 0 is the north
//! row), as f32. Every function here works on the whole image and gives the same bits for
//! every thread count: rows are processed in fixed chunks by `ops::par::map_chunks`, and each
//! value is computed by the same sequential code whatever the chunk.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::error::NodeError;
use terrane_core::io::image_in::{ChannelSel, RasterImage, SampleType};
use terrane_core::ops::par;
use terrane_core::ops::resample::catmull_rom_weights;

/// Rows per parallel chunk.
const CHUNK_ROWS: usize = 32;

/// Largest source coordinate the sampler works with (far beyond any image).
const MAX_COORD: f64 = 1.0e12;

/// The cancel flag of a request, readable inside parallel chunks.
#[derive(Clone, Debug, Default)]
pub struct Cancel(pub Option<Arc<AtomicBool>>);

impl Cancel {
    /// True once the request is cancelled.
    #[inline]
    pub fn is_set(&self) -> bool {
        self.0.as_ref().is_some_and(|c| c.load(Ordering::Relaxed))
    }

    /// `Err(Cancelled)` once the request is cancelled.
    pub fn check(&self) -> Result<(), NodeError> {
        if self.is_set() {
            Err(NodeError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// Channels of an image, rows north first.
#[derive(Clone, Debug, PartialEq)]
pub struct Plane {
    pub w: u32,
    pub h: u32,
    pub c: u32,
    pub data: Vec<f32>,
}

impl Plane {
    /// A plane from parts.
    pub fn new(w: u32, h: u32, c: u32, data: Vec<f32>) -> Result<Plane, NodeError> {
        if data.len() != w as usize * h as usize * c as usize || c == 0 {
            return Err(NodeError::Failed(format!(
                "plane of {w} x {h} x {c} has {} values",
                data.len()
            )));
        }
        Ok(Plane { w, h, c, data })
    }

    /// One channel of `img` chosen by `sel`.
    pub fn channel(img: &RasterImage, sel: ChannelSel) -> Result<Plane, NodeError> {
        Plane::new(img.w, img.h, 1, img.select(sel)?)
    }

    /// The colour of `img` as linear RGBA (sRGB data decoded, grey spread to RGB, missing alpha
    /// 1).
    pub fn rgba_linear(img: &RasterImage) -> Result<Plane, NodeError> {
        let ch = img.channels as usize;
        // 8-bit sRGB data has 256 values: decode them once.
        let lut: Vec<f32> = if img.srgb && img.sample == SampleType::U8 {
            (0..256)
                .map(|i| terrane_color::oklab::srgb_decode(i as f32 / 255.0))
                .collect()
        } else {
            Vec::new()
        };
        let dec = |v: f32| {
            let v = if v.is_finite() { v } else { 0.0 };
            if !lut.is_empty() {
                lut[(v.clamp(0.0, 1.0) * 255.0).round() as usize]
            } else if img.srgb {
                terrane_color::oklab::srgb_decode(v.clamp(0.0, 1.0))
            } else {
                v
            }
        };
        let mut out = Vec::with_capacity(img.w as usize * img.h as usize * 4);
        for p in img.data.chunks_exact(ch) {
            let (rgb, a) = match ch {
                1 => ([p[0]; 3], 1.0),
                2 => ([p[0]; 3], p[1]),
                3 => ([p[0], p[1], p[2]], 1.0),
                _ => ([p[0], p[1], p[2]], p[3]),
            };
            out.extend(rgb.map(dec));
            out.push(if a.is_finite() {
                a.clamp(0.0, 1.0)
            } else {
                1.0
            });
        }
        Plane::new(img.w, img.h, 4, out)
    }

    /// Replace non-finite values by 0; returns how many there were.
    pub fn sanitize(&mut self) -> usize {
        let mut n = 0;
        for v in &mut self.data {
            if !v.is_finite() {
                *v = 0.0;
                n += 1;
            }
        }
        n
    }

    /// Smallest and largest value of channel 0 (`None` for an empty plane).
    pub fn min_max(&self) -> Option<(f32, f32)> {
        let c = self.c as usize;
        let mut it = self.data.iter().step_by(c).copied();
        let first = it.next()?;
        Some(it.fold((first, first), |(a, b), v| (a.min(v), b.max(v))))
    }

    fn row(&self, y: usize) -> &[f32] {
        let n = self.w as usize * self.c as usize;
        &self.data[y * n..(y + 1) * n]
    }

    /// The plane with x and y swapped.
    fn transposed(&self) -> Plane {
        let (w, h, c) = (self.w as usize, self.h as usize, self.c as usize);
        let rows: Vec<Vec<f32>> = par::map_chunks(w, CHUNK_ROWS, |xs| {
            let mut out = Vec::with_capacity(xs.len() * h * c);
            for x in xs {
                for y in 0..h {
                    let i = (y * w + x) * c;
                    out.extend_from_slice(&self.data[i..i + c]);
                }
            }
            out
        });
        Plane {
            w: self.h,
            h: self.w,
            c: self.c,
            data: rows.concat(),
        }
    }
}

/// The quantisation step of a sample type in 0..1 units (`None` for float data).
pub fn quant_step(s: SampleType) -> Option<f32> {
    match s {
        SampleType::U8 => Some(1.0 / 255.0),
        SampleType::U16 => Some(1.0 / 65535.0),
        _ => None,
    }
}

/// Box blur of radius `r` along x, edges clamped (each row in f64, in order).
fn box_rows(p: &Plane, r: usize, cancel: &Cancel) -> Plane {
    let (w, c) = (p.w as usize, p.c as usize);
    let n = (2 * r + 1) as f64;
    let rows: Vec<Vec<f32>> = par::map_chunks(p.h as usize, CHUNK_ROWS, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w * c);
        if cancel.is_set() {
            out.resize(ys.len() * w * c, 0.0);
            return out;
        }
        for y in ys {
            let row = p.row(y);
            let at = |x: i64, k: usize| row[x.clamp(0, w as i64 - 1) as usize * c + k] as f64;
            for k in 0..c {
                let mut s = 0.0f64;
                for x in -(r as i64)..=(r as i64) {
                    s += at(x, k);
                }
                let start = out.len();
                out.resize(start + w, 0.0);
                for x in 0..w {
                    out[start + x] = (s / n) as f32;
                    s += at(x as i64 + r as i64 + 1, k) - at(x as i64 - r as i64, k);
                }
            }
            // `out` holds this row channel by channel: interleave it.
            if c > 1 {
                let start = out.len() - w * c;
                let planar = out[start..].to_vec();
                for x in 0..w {
                    for k in 0..c {
                        out[start + x * c + k] = planar[k * w + x];
                    }
                }
            }
        }
        out
    });
    Plane {
        w: p.w,
        h: p.h,
        c: p.c,
        data: rows.concat(),
    }
}

/// Box blur of radius `r` in x and y.
fn box_blur(p: &Plane, r: usize, cancel: &Cancel) -> Plane {
    let a = box_rows(p, r, cancel).transposed();
    box_rows(&a, r, cancel).transposed()
}

/// Deband channel 0 of `p`, whose values were quantised with step `step`.
///
/// Every value stays inside its quantisation interval `[v - step/2, v + step/2]` (cut to 0..1
/// when the original was inside 0..1): four rounds of a box blur (radius `radius`, `radius`,
/// `radius/2`, `radius/4` pixels, at least 1) each followed by a clamp to the interval. The blur
/// turns the steps of a slow slope into a ramp; the clamp keeps every value a value the file
/// could have come from. Only terraces are changed: the result is blended back to the original
/// by the local relief of the 3 x 3 neighbourhood (`w = clamp((3 - span) / 2, 0, 1)`, `span`
/// in steps), so steep or rough ground, where the steps are not visible, keeps its detail. A
/// blend of two values inside the interval stays inside it.
pub fn deband(p: &Plane, step: f32, radius: f32, cancel: &Cancel) -> Result<Plane, NodeError> {
    if p.c != 1 {
        return Err(NodeError::Failed("deband needs one channel".into()));
    }
    let half = 0.5 * step.abs();
    let in_unit = p.data.iter().all(|v| (0.0..=1.0).contains(v));
    let bounds: Vec<(f32, f32)> = p
        .data
        .iter()
        .map(|&v| {
            let (lo, hi) = (v - half, v + half);
            if in_unit {
                (lo.max(0.0), hi.min(1.0))
            } else {
                (lo, hi)
            }
        })
        .collect();
    let r = if radius.is_finite() {
        radius.max(1.0)
    } else {
        1.0
    };
    let mut cur = p.clone();
    for div in [1.0f32, 1.0, 2.0, 4.0] {
        cancel.check()?;
        let ri = ((r / div).round() as usize).clamp(1, 4096);
        cur = box_blur(&cur, ri, cancel);
        for (v, &(lo, hi)) in cur.data.iter_mut().zip(&bounds) {
            *v = v.clamp(lo, hi);
        }
    }
    cancel.check()?;
    // Blend by the local relief: terraces (span of at most one step) take the debanded value,
    // ground with a span of three steps or more keeps the original.
    let (w, h) = (p.w as usize, p.h as usize);
    let inv = if step > 0.0 { 1.0 / step.abs() } else { 0.0 };
    let rows: Vec<Vec<f32>> = par::map_chunks(h, CHUNK_ROWS, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            for x in 0..w {
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for yy in y.saturating_sub(1)..(y + 2).min(h) {
                    for xx in x.saturating_sub(1)..(x + 2).min(w) {
                        let v = p.data[yy * w + xx];
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                }
                let t = ((3.0 - (hi - lo) * inv) * 0.5).clamp(0.0, 1.0);
                let (q, d) = (p.data[y * w + x], cur.data[y * w + x]);
                let (blo, bhi) = bounds[y * w + x];
                out.push((q + t * (d - q)).clamp(blo, bhi));
            }
        }
        out
    });
    Ok(Plane {
        data: rows.concat(),
        ..cur
    })
}

/// The reading level `n` (`2^n` source pixels per level pixel) for `ratio` source pixels per
/// output pixel: the largest `n` with `2^n <= ratio`, at most 12.
pub fn level_for_ratio(ratio: f64) -> u32 {
    let mut n = 0;
    while n < 12 && ratio.is_finite() && ratio >= f64::from(2u32 << n) {
        n += 1;
    }
    n
}

/// Box average of `2^n x 2^n` blocks (partial blocks at the east and south edges average the
/// pixels they have).
pub fn box_down(p: &Plane, n: u32, cancel: &Cancel) -> Result<Plane, NodeError> {
    if n == 0 {
        return Ok(p.clone());
    }
    let f = 1usize << n;
    let (w, h, c) = (p.w as usize, p.h as usize, p.c as usize);
    let (lw, lh) = (w.div_ceil(f), h.div_ceil(f));
    let rows: Vec<Vec<f32>> = par::map_chunks(lh, CHUNK_ROWS.div_ceil(f).max(1), |ys| {
        let mut out = vec![0.0f32; ys.len() * lw * c];
        if cancel.is_set() {
            return out;
        }
        let mut acc = vec![0.0f64; lw * c];
        for (j, ly) in ys.enumerate() {
            acc.iter_mut().for_each(|a| *a = 0.0);
            let y1 = ((ly + 1) * f).min(h);
            for y in ly * f..y1 {
                let row = p.row(y);
                for x in 0..w {
                    for k in 0..c {
                        acc[(x / f) * c + k] += row[x * c + k] as f64;
                    }
                }
            }
            let rows_in = (y1 - ly * f) as f64;
            for lx in 0..lw {
                let cols = (((lx + 1) * f).min(w) - lx * f) as f64;
                for k in 0..c {
                    out[(j * lw + lx) * c + k] = (acc[lx * c + k] / (rows_in * cols)) as f32;
                }
            }
        }
        out
    });
    cancel.check()?;
    Plane::new(lw as u32, lh as u32, c as u32, rows.concat())
}

/// What the sampler reads outside the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Nothing: coverage 0 (the height is Low, the mask 0, the colour clear).
    Cut,
    /// The edge pixels repeat.
    Clamp,
    /// The image is reflected at its edges.
    Mirror,
    /// The image repeats.
    Wrap,
}

/// Options of the `edge` parameter: `(id, label)`.
pub const EDGE_OPTIONS: &[(&str, &str)] = &[
    ("cut", "Cut"),
    ("clamp", "Clamp"),
    ("mirror", "Mirror"),
    ("wrap", "Wrap"),
];

impl Edge {
    /// The edge of an option id.
    pub fn parse(id: &str) -> Result<Edge, NodeError> {
        Ok(match id {
            "cut" => Edge::Cut,
            "clamp" => Edge::Clamp,
            "mirror" => Edge::Mirror,
            "wrap" => Edge::Wrap,
            o => return Err(NodeError::bad_param("edge", format!("unknown edge `{o}`"))),
        })
    }

    /// The pixel index tap `i` reads on an axis of `n` pixels.
    #[inline]
    pub fn tap(self, i: i64, n: i64) -> usize {
        let j = match self {
            Edge::Cut | Edge::Clamp => i.clamp(0, n - 1),
            Edge::Mirror => {
                let m = i.rem_euclid(2 * n);
                if m >= n { 2 * n - 1 - m } else { m }
            }
            Edge::Wrap => i.rem_euclid(n),
        };
        j as usize
    }
}

/// How values between pixels are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    Nearest,
    Bilinear,
    Bicubic,
}

/// Options of the `filter` parameter: `(id, label)`.
pub const FILTER_OPTIONS: &[(&str, &str)] = &[
    ("nearest", "Nearest"),
    ("bilinear", "Bilinear"),
    ("bicubic", "Bicubic"),
];

impl Filter {
    /// The filter of an option id.
    pub fn parse(id: &str) -> Result<Filter, NodeError> {
        Ok(match id {
            "nearest" => Filter::Nearest,
            "bilinear" => Filter::Bilinear,
            "bicubic" => Filter::Bicubic,
            o => {
                return Err(NodeError::bad_param(
                    "filter",
                    format!("unknown filter `{o}`"),
                ));
            }
        })
    }
}

/// Reads a plane (possibly a coarser level of the full image) at full-resolution coordinates.
pub struct Sampler<'a> {
    plane: &'a Plane,
    /// Full-resolution size (for the Cut coverage).
    full: (f64, f64),
    /// Full-resolution pixels per plane pixel.
    factor: f64,
    edge: Edge,
    filter: Filter,
}

impl<'a> Sampler<'a> {
    /// A sampler of `plane`, which is level `level` of an image of `full_w x full_h` pixels.
    pub fn new(
        plane: &'a Plane,
        full_w: u32,
        full_h: u32,
        level: u32,
        edge: Edge,
        filter: Filter,
    ) -> Sampler<'a> {
        Sampler {
            plane,
            full: (f64::from(full_w), f64::from(full_h)),
            factor: f64::from(1u32 << level.min(30)),
            edge,
            filter,
        }
    }

    /// Coverage at full-resolution source coordinates `(u, v)`: 0 outside the image with Cut,
    /// else 1.
    #[inline]
    pub fn coverage(&self, u: f64, v: f64) -> f32 {
        if self.edge == Edge::Cut && !(u >= 0.0 && u < self.full.0 && v >= 0.0 && v < self.full.1) {
            0.0
        } else {
            1.0
        }
    }

    /// Every channel at full-resolution source coordinates `(u, v)` into `out` (length `c`).
    pub fn read(&self, u: f64, v: f64, out: &mut [f32]) {
        let p = self.plane;
        let (w, h, c) = (i64::from(p.w), i64::from(p.h), p.c as usize);
        let u = (u / self.factor).clamp(-MAX_COORD, MAX_COORD);
        let v = (v / self.factor).clamp(-MAX_COORD, MAX_COORD);
        let row_len = p.w as usize * c;
        // Tap offsets into the data: columns times channels, rows times the row length.
        let col = |x: i64| self.edge.tap(x, w) * c;
        let row = |y: i64| self.edge.tap(y, h) * row_len;
        let d = &p.data;
        match self.filter {
            Filter::Nearest => {
                let i = row(v.floor() as i64) + col(u.floor() as i64);
                for (k, o) in out.iter_mut().enumerate().take(c) {
                    *o = d[i + k];
                }
            }
            Filter::Bilinear => {
                let (x, y) = (u - 0.5, v - 0.5);
                let (x0, y0) = (x.floor(), y.floor());
                let (tx, ty) = (x - x0, y - y0);
                let (x0, y0) = (x0 as i64, y0 as i64);
                let (c0, c1) = (col(x0), col(x0 + 1));
                let (r0, r1) = (row(y0), row(y0 + 1));
                for (k, o) in out.iter_mut().enumerate().take(c) {
                    let g = |i: usize| f64::from(d[i + k]);
                    let a = g(r0 + c0) * (1.0 - tx) + g(r0 + c1) * tx;
                    let b = g(r1 + c0) * (1.0 - tx) + g(r1 + c1) * tx;
                    *o = (a * (1.0 - ty) + b * ty) as f32;
                }
            }
            Filter::Bicubic => {
                let (x, y) = (u - 0.5, v - 0.5);
                let (x0, y0) = (x.floor(), y.floor());
                let wx = catmull_rom_weights(x - x0);
                let wy = catmull_rom_weights(y - y0);
                let (x0, y0) = (x0 as i64, y0 as i64);
                let cs = [col(x0 - 1), col(x0), col(x0 + 1), col(x0 + 2)];
                let rs = [row(y0 - 1), row(y0), row(y0 + 1), row(y0 + 2)];
                for (k, o) in out.iter_mut().enumerate().take(c) {
                    let mut acc = 0.0f64;
                    for (r, wyj) in rs.iter().zip(wy) {
                        let mut s = 0.0f64;
                        for (cc, wxi) in cs.iter().zip(wx) {
                            s += wxi * f64::from(d[r + cc + k]);
                        }
                        acc += wyj * s;
                    }
                    *o = acc as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn plane(w: u32, h: u32, f: impl Fn(u32, u32) -> f32) -> Plane {
        let mut d = Vec::new();
        for y in 0..h {
            for x in 0..w {
                d.push(f(x, y));
            }
        }
        Plane::new(w, h, 1, d).unwrap()
    }

    #[test]
    fn plane_checks_length_and_min_max() {
        assert!(Plane::new(2, 2, 1, vec![0.0; 3]).is_err());
        assert!(Plane::new(2, 2, 0, vec![]).is_err());
        let mut p = plane(3, 2, |x, y| (x + 10 * y) as f32);
        assert_eq!(p.min_max(), Some((0.0, 12.0)));
        p.data[1] = f32::NAN;
        assert_eq!(p.sanitize(), 1);
        assert_eq!(p.data[1], 0.0);
        let t = p.transposed();
        assert_eq!((t.w, t.h), (2, 3));
        assert_eq!(t.transposed(), p);
    }

    #[test]
    fn rgba_of_grey_and_srgb() {
        let img =
            RasterImage::new(2, 1, 2, SampleType::U8, true, vec![1.0, 0.5, 0.0, 1.0]).unwrap();
        let p = Plane::rgba_linear(&img).unwrap();
        assert_eq!(p.c, 4);
        assert_eq!(&p.data[..4], &[1.0, 1.0, 1.0, 0.5]);
        assert_eq!(&p.data[4..], &[0.0, 0.0, 0.0, 1.0]);
        let ch = Plane::channel(&img, ChannelSel::Alpha).unwrap();
        assert_eq!(ch.data, vec![0.5, 1.0]);
    }

    #[test]
    fn box_blur_keeps_constants_and_mean() {
        let c = Cancel::default();
        let p = plane(37, 41, |_, _| 0.25);
        let b = box_blur(&p, 3, &c);
        assert!(b.data.iter().all(|v| (v - 0.25).abs() < 1e-7));
        // An impulse spreads into a (2r+1)^2 square of equal weights.
        let p = plane(9, 9, |x, y| if (x, y) == (4, 4) { 49.0 } else { 0.0 });
        let b = box_blur(&p, 3, &c);
        assert!((b.data[4 * 9 + 4] - 1.0).abs() < 1e-6);
        assert!((b.data[9 + 1] - 1.0).abs() < 1e-6);
        assert_eq!(b.data[0], 0.0);
        // Several channels are blurred independently.
        let p2 = Plane::new(3, 1, 2, vec![0.0, 1.0, 3.0, 1.0, 0.0, 1.0]).unwrap();
        let b2 = box_rows(&p2, 1, &c);
        assert!((b2.data[2] - 1.0).abs() < 1e-6);
        assert!((b2.data[3] - 1.0).abs() < 1e-6);
    }

    /// Deband: every value stays inside its quantisation interval, and an 8-bit ramp gets
    /// closer to the true ramp.
    #[test]
    fn deband_stays_inside_the_interval_and_smooths_a_ramp() {
        let step = 1.0f32 / 255.0;
        let n = 512;
        let truth = |x: u32| 0.2 + 0.03 * x as f32 / n as f32; // about 8 levels over 512 px
        let q = plane(n, 8, |x, _| (truth(x) * 255.0).round() / 255.0);
        let d = deband(&q, step, 16.0, &Cancel::default()).unwrap();
        for (a, b) in q.data.iter().zip(&d.data) {
            assert!(
                (b - a).abs() <= 0.5 * step + 1e-7,
                "left the interval: {a} -> {b}"
            );
        }
        let err = |p: &Plane| {
            (0..n)
                .map(|x| (p.data[(4 * n + x) as usize] - truth(x)).abs() as f64)
                .sum::<f64>()
                / n as f64
        };
        assert!(
            err(&d) < 0.6 * err(&q),
            "deband {} vs quantised {}",
            err(&d),
            err(&q)
        );
        // The largest jump between neighbours shrinks (terraces become a ramp).
        let jump = |p: &Plane| {
            (1..n as usize)
                .map(|x| (p.data[4 * n as usize + x] - p.data[4 * n as usize + x - 1]).abs())
                .fold(0.0f32, f32::max)
        };
        assert!(jump(&d) < 0.5 * jump(&q));
        assert!(
            deband(
                &Plane::new(1, 1, 2, vec![0.0; 2]).unwrap(),
                step,
                2.0,
                &Cancel::default()
            )
            .is_err()
        );
    }

    /// Rough ground (neighbours three or more steps apart) is left exactly as it is.
    #[test]
    fn deband_keeps_rough_ground() {
        let step = 1.0f32 / 255.0;
        let q = plane(32, 32, |x, y| {
            if (x + y) % 2 == 0 {
                0.2
            } else {
                0.2 + 4.0 * step
            }
        });
        let d = deband(&q, step, 4.0, &Cancel::default()).unwrap();
        assert_eq!(d, q);
    }

    #[test]
    fn deband_cancels() {
        let flag = Arc::new(AtomicBool::new(true));
        let q = plane(16, 16, |x, _| x as f32 / 255.0);
        assert!(matches!(
            deband(&q, 1.0 / 255.0, 4.0, &Cancel(Some(flag))),
            Err(NodeError::Cancelled)
        ));
    }

    #[test]
    fn levels_and_box_down() {
        assert_eq!(level_for_ratio(0.5), 0);
        assert_eq!(level_for_ratio(1.99), 0);
        assert_eq!(level_for_ratio(2.0), 1);
        assert_eq!(level_for_ratio(7.9), 2);
        assert_eq!(level_for_ratio(f64::INFINITY), 0);
        assert_eq!(level_for_ratio(1e9), 12);
        let p = plane(5, 3, |x, y| (x + 5 * y) as f32);
        let d = box_down(&p, 1, &Cancel::default()).unwrap();
        assert_eq!((d.w, d.h), (3, 2));
        assert_eq!(d.data[0], (0.0 + 1.0 + 5.0 + 6.0) / 4.0);
        assert_eq!(d.data[2], (4.0 + 9.0) / 2.0); // partial east block
        assert_eq!(d.data[5], 14.0); // partial corner block
        assert_eq!(box_down(&p, 0, &Cancel::default()).unwrap(), p);
    }

    #[test]
    fn edges_map_taps() {
        assert_eq!(Edge::Clamp.tap(-3, 4), 0);
        assert_eq!(Edge::Clamp.tap(9, 4), 3);
        assert_eq!(Edge::Mirror.tap(-1, 4), 0);
        assert_eq!(Edge::Mirror.tap(4, 4), 3);
        assert_eq!(Edge::Mirror.tap(9, 4), 1);
        assert_eq!(Edge::Wrap.tap(-1, 4), 3);
        assert_eq!(Edge::Wrap.tap(9, 4), 1);
        assert!(Edge::parse("x").is_err());
        assert!(Filter::parse("x").is_err());
        assert_eq!(Edge::parse("wrap").unwrap(), Edge::Wrap);
        assert_eq!(Filter::parse("nearest").unwrap(), Filter::Nearest);
    }

    #[test]
    fn sampler_is_exact_at_pixel_centres_and_linear_between() {
        let p = plane(4, 4, |x, y| (x + 4 * y) as f32);
        let mut o = [0.0f32];
        for f in [Filter::Nearest, Filter::Bilinear, Filter::Bicubic] {
            let s = Sampler::new(&p, 4, 4, 0, Edge::Clamp, f);
            s.read(2.5, 1.5, &mut o);
            assert!((o[0] - 6.0).abs() < 1e-6, "{f:?}: {}", o[0]);
        }
        let s = Sampler::new(&p, 4, 4, 0, Edge::Clamp, Filter::Bilinear);
        s.read(2.0, 1.5, &mut o);
        assert!((o[0] - 5.5).abs() < 1e-6);
        // Bicubic reproduces a linear ramp inside the image.
        let s = Sampler::new(&p, 4, 4, 0, Edge::Clamp, Filter::Bicubic);
        s.read(2.0, 2.0, &mut o);
        assert!((o[0] - 7.5).abs() < 1e-5);
        let cut = Sampler::new(&p, 4, 4, 0, Edge::Cut, Filter::Nearest);
        assert_eq!(cut.coverage(-0.1, 1.0), 0.0);
        assert_eq!(cut.coverage(3.99, 3.99), 1.0);
        assert_eq!(cut.coverage(4.0, 1.0), 0.0);
        assert_eq!(s.coverage(-9.0, 1.0), 1.0);
        // Far away coordinates do not overflow.
        let w = Sampler::new(&p, 4, 4, 0, Edge::Wrap, Filter::Bicubic);
        w.read(1e300, -1e300, &mut o);
        assert!(o[0].is_finite());
        // A level-1 plane is read at full-resolution coordinates.
        let d = box_down(&p, 1, &Cancel::default()).unwrap();
        let l = Sampler::new(&d, 4, 4, 1, Edge::Clamp, Filter::Nearest);
        l.read(1.0, 1.0, &mut o);
        assert_eq!(o[0], d.data[0]);
    }
}
