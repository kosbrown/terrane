//! CPU picking: a ray against the height field, accelerated by a max pyramid (plan 2.6).
//!
//! Owner: L1.
//!
//! The surface is the bilinear interpolation of the heights between pixel centres (the same
//! surface the viewport draws). Patch `(i, j)` spans the centres of pixels `i, i+1` and `j, j+1`;
//! a max pyramid ([`crate::pyramid::MaxPyramid`]) over the patch maxima (the largest of the four
//! corner heights) bounds the surface, so the traversal skips every cell the ray passes above
//! and only solves the exact ray-patch equation (a quadratic) in level-0 cells it may hit.
//! Orthographic picking passes parallel rays (one origin per pixel, the same direction);
//! perspective picking passes rays from the eye. Coordinates are world metres: x east, y north,
//! z height.

use glam::DVec3;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::par;
use terrane_core::region::Region;

use crate::pyramid::MaxPyramid;

/// A ray hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickHit {
    /// World position of the hit (metres).
    pub pos: DVec3,
    /// Ray parameter: `pos = origin + t * dir`.
    pub t: f64,
    /// Field pixel coordinates of the hit (pixel centres at integers).
    pub pixel: [f64; 2],
}

/// A picker over one height field.
#[derive(Clone, Debug)]
pub struct Picker {
    heights: Field,
    /// Pyramid over patch maxima; patch `(i, j)` stored at local pixel `(i, j)`.
    pyr: MaxPyramid,
}

impl Picker {
    /// Builds the picker (channel 0 of `height`, metres). Needs at least 2 x 2 pixels.
    pub fn new(height: &Field) -> Result<Picker, NodeError> {
        let r = height.region;
        if r.w < 2 || r.h < 2 || r.is_empty() {
            return Err(NodeError::Contract(
                "picker: field smaller than 2 x 2".into(),
            ));
        }
        let pr = Region::on_grid(1.0, 0, 0, r.w - 1, r.h - 1);
        let mut patches = Field::new(FieldKind::Scalar, pr);
        let ch = height.channels as usize;
        let w = r.w as usize;
        let src = height.data();
        let pw = pr.w as usize;
        par::for_rows_mut(&mut patches, |rows, band| {
            for (rr, y) in rows.enumerate() {
                let y = y as usize;
                for x in 0..pw {
                    let mut m = f32::NEG_INFINITY;
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let v = src[((y + dy) * w + x + dx) * ch];
                        if v.is_finite() {
                            m = m.max(v);
                        } else {
                            // A missing corner removes the patch.
                            m = f32::NEG_INFINITY;
                            break;
                        }
                    }
                    band[rr * pw + x] = m;
                }
            }
        });
        Ok(Picker {
            pyr: MaxPyramid::build(&patches, 0)?,
            heights: height.clone(),
        })
    }

    /// The first hit of the ray `origin + t * dir` (t >= 0), if any. `dir` need not be unit.
    pub fn pick(&self, origin: DVec3, dir: DVec3) -> Option<PickHit> {
        if !(origin.is_finite() && dir.is_finite()) || dir.length_squared() == 0.0 {
            return None;
        }
        let (o, d) = self.to_patch_space(origin, dir);
        let r = self.heights.region;
        let zmax = self.pyr.global_max() as f64;
        if !zmax.is_finite() {
            return None;
        }
        let (t0, t1) = clip_to_bounds(o, d, (r.w - 1) as f64, (r.h - 1) as f64, zmax)?;
        let th = self.traverse(o, d, t0, t1)?;
        let pos = origin + dir * th;
        let pp = o + d * th;
        Some(PickHit {
            pos: DVec3::new(pos.x, pos.y, self.height_at(pp.x, pp.y)),
            t: th,
            pixel: [pp.x, pp.y],
        })
    }

    /// The bilinear surface height at patch coordinates (pixel centres at integers), clamped
    /// into the field.
    pub fn height_at(&self, u: f64, v: f64) -> f64 {
        let r = self.heights.region;
        let u = u.clamp(0.0, (r.w - 1) as f64);
        let v = v.clamp(0.0, (r.h - 1) as f64);
        let i = (u.floor() as u32).min(r.w - 2);
        let j = (v.floor() as u32).min(r.h - 2);
        let c = self.corners(i, j);
        let (fu, fv) = (u - i as f64, v - j as f64);
        (c[0] * (1.0 - fu) + c[1] * fu) * (1.0 - fv) + (c[2] * (1.0 - fu) + c[3] * fu) * fv
    }

    fn corners(&self, i: u32, j: u32) -> [f64; 4] {
        let g = |x, y| self.heights.get(x, y, 0).unwrap_or(f32::NAN) as f64;
        [g(i, j), g(i + 1, j), g(i, j + 1), g(i + 1, j + 1)]
    }

    /// First root in `[ta, tb]` of ray z = bilinear patch z over patch `(i, j)`.
    fn hit_patch(&self, i: i64, j: i64, o: DVec3, d: DVec3, ta: f64, tb: f64) -> Option<f64> {
        let r = self.heights.region;
        if i < 0 || j < 0 || i >= (r.w - 1) as i64 || j >= (r.h - 1) as i64 {
            return None;
        }
        let [z00, z10, z01, z11] = self.corners(i as u32, j as u32);
        if !(z00.is_finite() && z10.is_finite() && z01.is_finite() && z11.is_finite()) {
            return None;
        }
        // Patch z(u, v) = a + b u + c v + e u v, with u = ou + du t, v = ov + dv t.
        let (a, b, c, e) = (z00, z10 - z00, z01 - z00, z11 - z10 - z01 + z00);
        let (ou, du) = (o.x - i as f64, d.x);
        let (ov, dv) = (o.y - j as f64, d.y);
        // f(t) = ray z - patch z = A t^2 + B t + C.
        let qa = -e * du * dv;
        let qb = d.z - (b * du + c * dv + e * (ou * dv + ov * du));
        let qc = o.z - (a + b * ou + c * ov + e * ou * ov);
        let f = |t: f64| (qa * t + qb) * t + qc;
        let eps = 1e-9 * (1.0 + tb.abs());
        if f(ta) <= 0.0 {
            return Some(ta);
        }
        let mut roots = [f64::NAN; 2];
        if qa.abs() < 1e-14 {
            if qb.abs() > 0.0 {
                roots[0] = -qc / qb;
            }
        } else {
            let disc = qb * qb - 4.0 * qa * qc;
            if disc >= 0.0 {
                let s = disc.sqrt();
                // Numerically stable form.
                let q = -0.5 * (qb + if qb >= 0.0 { s } else { -s });
                roots = [q / qa, if q != 0.0 { qc / q } else { f64::NAN }];
            }
        }
        let mut best: Option<f64> = None;
        for rt in roots {
            if rt.is_finite() && rt >= ta - eps && rt <= tb + eps {
                best = Some(best.map_or(rt, |b: f64| b.min(rt)));
            }
        }
        best.map(|t| t.clamp(ta, tb))
    }

    /// The ray in patch space: `u = (x - region origin) / px - 0.5` (pixel centres at
    /// integers), the same in y; z stays in metres.
    fn to_patch_space(&self, origin: DVec3, dir: DVec3) -> (DVec3, DVec3) {
        let r = self.heights.region;
        let px = r.px;
        let o = DVec3::new(
            (origin.x - r.origin.x) / px - 0.5,
            (origin.y - r.origin.y) / px - 0.5,
            origin.z,
        );
        let d = DVec3::new(dir.x / px, dir.y / px, dir.z);
        (o, d)
    }

    /// The ray parameter of the first hit in `t0 ..= t1`: a walk down and up the max pyramid
    /// that skips every cell the ray passes above, solving the patch equation in level-0 cells.
    fn traverse(&self, o: DVec3, d: DVec3, t0: f64, t1: f64) -> Option<f64> {
        let r = self.heights.region;
        let top = self.pyr.len() - 1;
        let mut level = top;
        let mut t = t0;
        let mut guard = 0u64;
        let limit = MAX_STEPS_PER_CELL * (r.w as u64 + r.h as u64) * (top as u64 + 2);
        while t <= t1 {
            guard += 1;
            if guard > limit {
                return None;
            }
            let p = o + d * t;
            let cs = (1u64 << level) as f64;
            let cx = cell_index(p.x, d.x, cs);
            let cy = cell_index(p.y, d.y, cs);
            let te = cell_exit(cx, o.x, d.x, cs)
                .min(cell_exit(cy, o.y, d.y, cs))
                .min(t1)
                .max(t);
            let m = self
                .pyr
                .cell_max(level, cx, cy)
                .unwrap_or(f32::NEG_INFINITY) as f64;
            let zmin = (o.z + d.z * t).min(o.z + d.z * te);
            if zmin > m {
                // The ray passes above everything in this cell.
                if !te.is_finite() {
                    return None;
                }
                t = next_t(te);
                level = (level + 1).min(top);
                continue;
            }
            if level > 0 {
                level -= 1;
                continue;
            }
            if let Some(th) = self.hit_patch(cx, cy, o, d, t, te) {
                return Some(th);
            }
            if !te.is_finite() {
                return None;
            }
            t = next_t(te);
        }
        None
    }
}

fn next_t(te: f64) -> f64 {
    te + 1e-9 * (1.0 + te.abs())
}

/// A direction component smaller than this (in magnitude) counts as 0: the ray is parallel to
/// that axis.
const PARALLEL_EPS: f64 = 1e-300;
/// Guard of the traversal: at most this many steps per boundary pixel and pyramid level, so a
/// ray that makes no progress (rounding) ends instead of looping.
const MAX_STEPS_PER_CELL: u64 = 64;

/// The ray interval `(t0, t1)` inside the box `[0, pw] x [0, ph] x [-inf, zmax]` (patch space),
/// `None` if the ray misses it.
fn clip_to_bounds(o: DVec3, d: DVec3, pw: f64, ph: f64, zmax: f64) -> Option<(f64, f64)> {
    let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
    for (oc, dc, lo, hi) in [(o.x, d.x, 0.0, pw), (o.y, d.y, 0.0, ph)] {
        if dc.abs() < PARALLEL_EPS {
            if oc < lo || oc > hi {
                return None;
            }
        } else {
            let a = (lo - oc) / dc;
            let b = (hi - oc) / dc;
            t0 = t0.max(a.min(b));
            t1 = t1.min(a.max(b));
        }
    }
    if d.z.abs() < PARALLEL_EPS {
        if o.z > zmax {
            return None;
        }
    } else {
        let tz = (zmax - o.z) / d.z;
        if d.z > 0.0 {
            if o.z > zmax {
                return None;
            }
            t1 = t1.min(tz);
        } else {
            t0 = t0.max(tz);
        }
    }
    if t0.is_nan() || t1.is_nan() || t0 > t1 {
        return None;
    }
    Some((t0, t1))
}

/// The index of the cell of size `cell_size` that holds coordinate `c`, biased in the ray
/// direction `dc` so that a point on an edge goes forward.
fn cell_index(c: f64, dc: f64, cell_size: f64) -> i64 {
    let f = (c / cell_size).floor();
    if dc < 0.0 && (c / cell_size) == f {
        f as i64 - 1
    } else {
        f as i64
    }
}

/// The ray parameter where the ray (origin `oc`, direction `dc` on one axis) leaves cell `c`
/// of size `cell_size` on that axis.
fn cell_exit(c: i64, oc: f64, dc: f64, cell_size: f64) -> f64 {
    if dc > 0.0 {
        (((c + 1) as f64) * cell_size - oc) / dc
    } else if dc < 0.0 {
        ((c as f64) * cell_size - oc) / dc
    } else {
        f64::INFINITY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bumpy(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (x, y) = (x as f32, y as f32);
            10.0 + 3.0 * ((x * 0.31).floor() % 3.0)
                + 0.5 * y
                + if x as u32 == 40 && y as u32 == 30 {
                    60.0
                } else {
                    0.0
                }
        })
    }

    #[test]
    fn vertical_ray_hits_the_known_point() {
        let r = Region::on_grid(2.0, -10, 4, 64, 48);
        let f = bumpy(r);
        let p = Picker::new(&f).unwrap();
        // Pixel (17, 9): centre at world (origin + (17.5, 9.5) * px).
        let x = r.origin.x + 17.5 * 2.0;
        let y = r.origin.y + 9.5 * 2.0;
        let hit = p
            .pick(DVec3::new(x, y, 1000.0), DVec3::new(0.0, 0.0, -1.0))
            .unwrap();
        let h = f.get(17, 9, 0).unwrap() as f64;
        assert!((hit.pos.z - h).abs() < 1e-6, "{hit:?} vs {h}");
        assert!((hit.t - (1000.0 - h)).abs() < 1e-6);
        assert!((hit.pixel[0] - 17.0).abs() < 1e-9 && (hit.pixel[1] - 9.0).abs() < 1e-9);
        assert!((hit.pos.x - x).abs() < 1e-9 && (hit.pos.y - y).abs() < 1e-9);
    }

    #[test]
    fn oblique_and_parallel_rays_hit_the_target_first() {
        let r = Region::on_grid(1.0, 0, 0, 80, 60);
        let f = Field::filled(FieldKind::Height, r, 5.0);
        let p = Picker::new(&f).unwrap();
        // Orthographic: parallel rays of the isometric view hit the flat plane at the aimed point.
        let dir = DVec3::new(-1.0, -1.0, -1.0);
        for (tx, ty) in [(10.5, 10.5), (40.25, 33.75), (70.0, 50.0)] {
            let target = DVec3::new(tx, ty, 5.0);
            let hit = p.pick(target - dir * 30.0, dir).unwrap();
            assert!((hit.pos - target).length() < 1e-6, "{hit:?}");
        }
        // A tower blocks a ray aimed past it.
        let mut g = f.clone();
        for y in 20..24 {
            for x in 20..24 {
                g.set(x, y, 0, 50.0);
            }
        }
        let p = Picker::new(&g).unwrap();
        let o = DVec3::new(0.5, 22.0, 30.0);
        let hit = p.pick(o, DVec3::new(1.0, 0.0, -0.2)).unwrap();
        assert!(hit.pixel[0] > 18.0 && hit.pixel[0] < 21.0, "{hit:?}");
        // Bilinear surface consistency: the hit lies on the surface.
        assert!((hit.pos.z - (o.z - 0.2 * hit.t)).abs() < 1e-6);
    }

    #[test]
    fn misses_and_bad_input() {
        let r = Region::on_grid(1.0, 0, 0, 16, 16);
        let p = Picker::new(&Field::filled(FieldKind::Height, r, 0.0)).unwrap();
        assert!(
            p.pick(DVec3::new(5.0, 5.0, 10.0), DVec3::new(0.0, 0.0, 1.0))
                .is_none()
        );
        assert!(
            p.pick(DVec3::new(50.0, 5.0, 10.0), DVec3::new(0.0, 0.0, -1.0))
                .is_none()
        );
        assert!(p.pick(DVec3::new(5.0, 5.0, 10.0), DVec3::ZERO).is_none());
        assert!(p.pick(DVec3::new(f64::NAN, 5.0, 10.0), DVec3::Z).is_none());
        assert!(
            p.pick(DVec3::new(-5.0, 5.0, 10.0), DVec3::new(1.0, 0.0, 0.0))
                .is_none()
        );
        let tiny = Field::filled(FieldKind::Height, Region::on_grid(1.0, 0, 0, 1, 4), 0.0);
        assert!(Picker::new(&tiny).is_err());
        assert_eq!(p.height_at(3.5, 100.0), 0.0);
    }

    #[test]
    fn random_rays_agree_with_brute_force_march() {
        let r = Region::on_grid(1.5, 3, -2, 50, 40);
        let f = bumpy(r);
        let p = Picker::new(&f).unwrap();
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f64 / (1u32 << 24) as f64
        };
        for _ in 0..200 {
            let o = DVec3::new(
                r.origin.x + rnd() * 75.0,
                r.origin.y + rnd() * 60.0,
                80.0 + rnd() * 40.0,
            );
            let d = DVec3::new(rnd() - 0.5, rnd() - 0.5, -0.2 - rnd());
            let hit = p.pick(o, d);
            // Brute force: march in small steps on the same surface.
            let mut brute = None;
            let n = 40000;
            let tmax = 400.0;
            for k in 0..n {
                let t = tmax * k as f64 / n as f64;
                let q = o + d * t;
                let u = (q.x - r.origin.x) / r.px - 0.5;
                let v = (q.y - r.origin.y) / r.px - 0.5;
                if u < 0.0 || v < 0.0 || u > 49.0 || v > 39.0 {
                    continue;
                }
                if q.z <= p.height_at(u, v) {
                    brute = Some(t);
                    break;
                }
            }
            match (hit, brute) {
                (Some(h), Some(b)) => assert!((h.t - b).abs() < 0.05, "{} vs {b}", h.t),
                (None, None) => {}
                (h, b) => panic!("pick {h:?} brute {b:?}"),
            }
        }
    }
}
