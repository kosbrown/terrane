//! Stamping of rotated superellipsoids with `max`.
//!
//! A stamp is the solid `|u|^n + |v|^n + |w|^m <= 1` with `u, v` the rotated horizontal
//! coordinates over the semi-axes `a, b` and `w = (z - base) / height`. Its top at a point is
//! `base + height * (1 - |u|^n - |v|^n)^(1/m)`. A pixel takes the highest top of all stamps
//! that cover its centre; ties go to the smallest key. So the result does not depend on the
//! order of the stamps, the thread count or the tile split.

use crate::common::Cancel;
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::ops::{fmath, par};
use terrane_core::region::Region;

/// One stamp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stamp {
    /// Centre, world metres.
    pub centre: DVec2,
    /// Cosine and sine of the yaw (rotation counter-clockwise from +X).
    pub cos: f64,
    pub sin: f64,
    /// Semi-axes in metres (along the rotated x and y).
    pub a: f64,
    pub b: f64,
    /// Height of the solid above its base, metres.
    pub height: f32,
    /// Height of the base at the centre, metres.
    pub base: f32,
    /// Slope of the base plane `(dz/dx, dz/dy)`: the base at `p` is `base + tilt . (p - centre)`.
    pub tilt: DVec2,
    /// Horizontal exponent `n` (2 is an ellipse, larger is boxier).
    pub n: f32,
    /// Vertical exponent `m` (2 is round, larger is flatter on top).
    pub m: f32,
    /// A unique key that breaks ties (cell x, cell y, slot of the scatter candidate).
    pub key: (i64, i64, u32),
}

impl Stamp {
    /// The radius of a disc holding the footprint.
    pub fn reach(&self) -> f64 {
        self.a.max(self.b) * core::f64::consts::SQRT_2
    }

    /// The top of the stamp at world point `p`, or `None` outside its footprint.
    #[inline]
    pub fn top(&self, p: DVec2) -> Option<f32> {
        let d = p - self.centre;
        let u = ((d.x * self.cos + d.y * self.sin) / self.a).abs() as f32;
        let v = ((-d.x * self.sin + d.y * self.cos) / self.b).abs() as f32;
        if u >= 1.0 || v >= 1.0 {
            return None;
        }
        let q = if self.n == 2.0 {
            u * u + v * v
        } else {
            fmath::powf(u, self.n) + fmath::powf(v, self.n)
        };
        if q >= 1.0 {
            return None;
        }
        let w = if self.m == 2.0 {
            (1.0 - q).sqrt()
        } else {
            fmath::powf(1.0 - q, 1.0 / self.m)
        };
        Some((self.base as f64 + self.tilt.dot(d)) as f32 + self.height * w)
    }
}

/// No stamp covers the pixel.
pub const NONE: u32 = u32::MAX;

/// The highest top of `stamps` at each pixel centre of `r` (`f32::NEG_INFINITY` where none)
/// and the index of the stamp that gives it ([`NONE`] where none). Bands of rows run in
/// parallel; the cancel flag is checked once per band.
pub fn stamp_max(
    r: &Region,
    stamps: &[Stamp],
    cancel: &Cancel,
) -> Result<(Vec<f32>, Vec<u32>), NodeError> {
    let (w, h) = (r.w as usize, r.h as usize);
    if w == 0 || h == 0 {
        return Ok((Vec::new(), Vec::new()));
    }
    let nb = par::band_count(r.h) as usize;
    // Stamps per band, in index order.
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nb];
    for (i, s) in stamps.iter().enumerate() {
        let reach = s.reach();
        let y0 = ((s.centre.y - reach - r.origin.y) / r.px - 0.5).floor();
        let y1 = ((s.centre.y + reach - r.origin.y) / r.px - 0.5).ceil();
        let x0 = ((s.centre.x - reach - r.origin.x) / r.px - 0.5).floor();
        let x1 = ((s.centre.x + reach - r.origin.x) / r.px - 0.5).ceil();
        if y1 < 0.0 || x1 < 0.0 || y0 >= h as f64 || x0 >= w as f64 {
            continue;
        }
        let (y0, y1) = (y0.max(0.0) as u32, (y1 as u32).min(r.h - 1));
        let (b0, b1) = (y0 / par::BAND_ROWS, y1 / par::BAND_ROWS);
        for bin in bins.iter_mut().take(b1 as usize + 1).skip(b0 as usize) {
            bin.push(i as u32);
        }
    }
    let parts = par::map_chunks(nb, 1, |range| {
        let mut top = Vec::new();
        let mut win = Vec::new();
        for b in range {
            if cancel.is_set() {
                return (top, win);
            }
            let rows = par::band_rows(b as u32, r.h);
            let n = rows.len() * w;
            let (mut t, mut k) = (vec![f32::NEG_INFINITY; n], vec![NONE; n]);
            for &i in &bins[b] {
                let s = &stamps[i as usize];
                let reach = s.reach();
                let x0 = ((s.centre.x - reach - r.origin.x) / r.px - 0.5)
                    .floor()
                    .max(0.0) as usize;
                let x1 = (((s.centre.x + reach - r.origin.x) / r.px - 0.5)
                    .ceil()
                    .max(-1.0)
                    + 1.0)
                    .min(w as f64) as usize;
                for (j, y) in rows.clone().enumerate() {
                    let py = r.origin.y + (y as f64 + 0.5) * r.px;
                    if (py - s.centre.y).abs() > reach {
                        continue;
                    }
                    for x in x0..x1 {
                        let p = DVec2::new(r.origin.x + (x as f64 + 0.5) * r.px, py);
                        if let Some(z) = s.top(p) {
                            let o = j * w + x;
                            let better = z > t[o]
                                || (z == t[o] && k[o] != NONE && s.key < stamps[k[o] as usize].key);
                            if better {
                                t[o] = z;
                                k[o] = i;
                            }
                        }
                    }
                }
            }
            top.extend(t);
            win.extend(k);
        }
        (top, win)
    });
    cancel.check()?;
    let mut top = Vec::with_capacity(w * h);
    let mut win = Vec::with_capacity(w * h);
    for (t, k) in parts {
        top.extend(t);
        win.extend(k);
    }
    Ok((top, win))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(cx: f64, cy: f64, a: f64, h: f32, key: i64) -> Stamp {
        Stamp {
            centre: DVec2::new(cx, cy),
            cos: 1.0,
            sin: 0.0,
            a,
            b: a,
            height: h,
            base: 0.0,
            tilt: DVec2::ZERO,
            n: 2.0,
            m: 2.0,
            key: (key, 0, 0),
        }
    }

    #[test]
    fn a_sphere_has_its_analytic_top() {
        let st = s(0.0, 0.0, 2.0, 3.0, 0);
        assert_eq!(st.top(DVec2::ZERO), Some(3.0));
        let t = st.top(DVec2::new(1.0, 0.0)).unwrap();
        assert!((t - 3.0 * (0.75f32).sqrt()).abs() < 1e-6);
        assert_eq!(st.top(DVec2::new(2.0, 0.0)), None);
        assert_eq!(st.top(DVec2::new(1.5, 1.5)), None);
        // a boxy stamp reaches further into the corners
        let b = Stamp {
            n: 8.0,
            m: 8.0,
            ..st
        };
        assert!(b.top(DVec2::new(1.5, 1.5)).is_some());
        assert!(b.reach() > 2.0);
        // a tilted base follows the plane
        let t = Stamp {
            tilt: DVec2::new(0.5, 0.0),
            ..st
        };
        assert_eq!(t.top(DVec2::ZERO), Some(3.0));
        let up = t.top(DVec2::new(1.0, 0.0)).unwrap();
        assert!((up - (0.5 + 3.0 * (0.75f32).sqrt())).abs() < 1e-6);
    }

    #[test]
    fn rotation_turns_the_footprint() {
        let mut st = s(0.0, 0.0, 4.0, 1.0, 0);
        st.b = 1.0;
        assert!(st.top(DVec2::new(3.0, 0.0)).is_some());
        assert!(st.top(DVec2::new(0.0, 3.0)).is_none());
        let (sn, cs) = fmath::sin_cos64(core::f64::consts::FRAC_PI_2);
        st.cos = cs;
        st.sin = sn;
        assert!(st.top(DVec2::new(3.0, 0.0)).is_none());
        assert!(st.top(DVec2::new(0.0, 3.0)).is_some());
    }

    #[test]
    fn stamping_is_order_and_tile_independent() {
        let r = Region::on_grid(0.5, -20, -10, 80, 70);
        let mut stamps: Vec<Stamp> = (0..60)
            .map(|i| {
                let f = i as f64;
                s(
                    -8.0 + (f * 7.3) % 40.0,
                    -4.0 + (f * 3.1) % 34.0,
                    0.5 + (f % 5.0) * 0.6,
                    1.0 + (i % 3) as f32,
                    i,
                )
            })
            .collect();
        // two equal stamps at the same place: the key decides
        stamps.push(s(3.0, 3.0, 2.0, 9.0, 1000));
        stamps.push(s(3.0, 3.0, 2.0, 9.0, 999));
        let c = Cancel::default();
        let (t1, k1) = stamp_max(&r, &stamps, &c).unwrap();
        let mut rev = stamps.clone();
        rev.reverse();
        let (t2, k2) = stamp_max(&r, &rev, &c).unwrap();
        assert_eq!(t1, t2);
        let n = stamps.len() as u32;
        for (a, b) in k1.iter().zip(&k2) {
            if *a == NONE {
                assert_eq!(*b, NONE);
            } else {
                assert_eq!(stamps[*a as usize].key, rev[*b as usize].key);
                assert_eq!(*a, n - 1 - *b);
            }
        }
        let peak = r.offset_of(&Region::on_grid(0.5, 5, 5, 1, 1)).unwrap();
        let o = peak[1] as usize * 80 + peak[0] as usize;
        assert_eq!(stamps[k1[o] as usize].key, (999, 0, 0));
        // a tile equals the crop of the whole
        let tile = Region::on_grid(0.5, 3, 7, 33, 21);
        let (tt, _) = stamp_max(&tile, &stamps, &c).unwrap();
        let [ox, oy] = r.offset_of(&tile).unwrap();
        for y in 0..21usize {
            for x in 0..33usize {
                let a = t1[(oy as usize + y) * 80 + ox as usize + x];
                assert_eq!(a.to_bits(), tt[y * 33 + x].to_bits());
            }
        }
        assert!(t1.iter().any(|v| v.is_finite()));
        assert!(t1.iter().any(|v| !v.is_finite()));
    }

    #[test]
    fn cancel_is_reported() {
        let r = Region::on_grid(1.0, 0, 0, 40, 40);
        let c = Cancel(Some(std::sync::Arc::new(
            std::sync::atomic::AtomicBool::new(true),
        )));
        assert!(matches!(
            stamp_max(&r, &[s(1.0, 1.0, 1.0, 1.0, 0)], &c),
            Err(NodeError::Cancelled)
        ));
    }
}
