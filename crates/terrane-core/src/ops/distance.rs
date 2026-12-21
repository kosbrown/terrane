//! ops::distance: banded Euclidean distance transforms of masks.
//!
//! Owner: E2.
//!
//! A **seed** is a source pixel whose channel 0 is at least `threshold`. [`edt_banded`] gives, for
//! every pixel of `out`, the distance in metres from its centre to the nearest seed centre, capped
//! at `band_m`. Pixels outside the source field are never seeds (no edge repetition: that would
//! invent seeds). Only seeds within the band can matter, so the halo is [`halo_px`] =
//! `ceil(band_m / px)`: when the source covers `out` grown by it, tiles equal whole bit for bit.
//!
//! The transform is exact (Felzenszwalb-Huttenlocher, 2012): a column pass gives the vertical
//! distance to the nearest seed of each column, a row pass takes the lower envelope of parabolas.
//! Squared distances are whole numbers of pixels, so the minimum is exact and does not depend on
//! how the request is cut; the square root and the scale to metres are the last steps.

use crate::error::NodeError;
use crate::field::{Field, FieldKind, Unit};
use crate::ops::blur::check_grid;
use crate::ops::par;
use crate::region::{PX_RATIO_EPS, Region};

/// Halo in pixels of a band of `band_m` metres: `ceil(band_m / px)`, with float noise above a
/// whole number ignored. Unlike [`crate::node::halo_px`] it also clamps to `u32::MAX / 4` and
/// gives 0 for a non-finite input. The two can also differ by one pixel when the ratio is within
/// about [`PX_RATIO_EPS`] above a whole number, so they stay apart (goldens depend on each).
pub fn halo_px(band_m: f64, px: f64) -> u32 {
    if !(px > 0.0 && px.is_finite() && band_m.is_finite() && band_m > 0.0) {
        return 0;
    }
    (band_m / px - PX_RATIO_EPS)
        .ceil()
        .clamp(0.0, u32::MAX as f64 / 4.0) as u32
}

fn check_band(band_m: f64) -> Result<(), NodeError> {
    if band_m.is_finite() && band_m > 0.0 {
        Ok(())
    } else {
        Err(NodeError::bad_param(
            "band",
            format!("distance band must be positive and finite, got {band_m}"),
        ))
    }
}

/// Squared distance (in pixels^2) from every pixel of `out` to the nearest pixel of `src` for
/// which `seed(value)` holds, `None` where there is no seed within `band_px`.
///
/// Felzenszwalb and Huttenlocher (2012): a column pass gives the distance to the nearest seed in
/// each column, then a row pass takes the lower envelope of the parabolas of those distances.
fn edt_squared(
    src: &Field,
    out: Region,
    band_px: u32,
    seed: impl Fn(f32) -> bool + Sync,
) -> Vec<Option<u64>> {
    let work = out.expand_px(band_px);
    let ww = work.w as usize;
    let [wx, wy] = work.world_px();
    let [sx, sy] = src.region.world_px();
    let sch = src.channels as usize;
    let is_seed = |x: usize, y: usize| -> bool {
        let gx = wx + x as i64 - sx;
        let gy = wy + y as i64 - sy;
        if gx < 0 || gy < 0 || gx >= src.region.w as i64 || gy >= src.region.h as i64 {
            return false;
        }
        seed(src.row(gy as u32)[gx as usize * sch])
    };
    let cols = column_distances(&work, is_seed);
    // Row pass: lower envelope of parabolas (q - v)^2 + g(v)^2 over the work columns, evaluated
    // at out's columns.
    let ow = out.w as usize;
    let b = band_px as usize;
    let band2 = (band_px as u64) * (band_px as u64);
    let rows: Vec<Vec<Vec<Option<u64>>>> =
        par::map_chunks(out.h as usize, par::BAND_ROWS as usize, |ys| {
            let mut res = Vec::with_capacity(ys.len());
            let mut envelope = LowerEnvelope::with_capacity(ww);
            for y in ys {
                envelope.build(&cols, y + b, ww);
                res.push(envelope.sample_row(ow, b, band2));
            }
            res
        });
    rows.into_iter().flatten().flatten().collect()
}

/// A column without a seed in [`column_distances`].
const NO_SEED: f32 = -1.0;

/// The column pass: for each pixel of `work`, the distance in pixels to the nearest seed in its
/// column ([`NO_SEED`] for a column without one). The result is transposed: row x holds column
/// x (`work.h` values).
fn column_distances(work: &Region, is_seed: impl Fn(usize, usize) -> bool + Sync) -> Field {
    let ww = work.w as usize;
    let wh = work.h as usize;
    let mut cols = Field::with_channels(
        FieldKind::Scalar,
        Region::on_grid(1.0, 0, 0, wh as u32, ww as u32),
        1,
    );
    par::for_rows_mut(&mut cols, |xs, band| {
        for (k, x) in xs.enumerate() {
            let col = &mut band[k * wh..(k + 1) * wh];
            let mut last: Option<usize> = None;
            for (y, v) in col.iter_mut().enumerate() {
                if is_seed(x as usize, y) {
                    last = Some(y);
                }
                *v = last.map_or(NO_SEED, |l| (y - l) as f32);
            }
            let mut next: Option<usize> = None;
            for y in (0..wh).rev() {
                if is_seed(x as usize, y) {
                    next = Some(y);
                }
                if let Some(n) = next {
                    let d = (n - y) as f32;
                    if col[y] == NO_SEED || d < col[y] {
                        col[y] = d;
                    }
                }
            }
        }
    });
    cols
}

/// The lower envelope of the parabolas `(q - apex_x)^2 + apex_height` of one work row (the
/// paper's `v`, `f` and `z`).
struct LowerEnvelope {
    /// The column of each parabola's apex (`v`).
    apex_x: Vec<i64>,
    /// The squared column distance at each apex (`f`).
    apex_height: Vec<i64>,
    /// Where each parabola starts to be the lowest (`z`); the first is minus infinity.
    boundary_x: Vec<f64>,
}

impl LowerEnvelope {
    fn with_capacity(columns: usize) -> Self {
        Self {
            apex_x: Vec::with_capacity(columns),
            apex_height: Vec::with_capacity(columns),
            boundary_x: Vec::with_capacity(columns + 1),
        }
    }

    /// Build the envelope of work row `wyrow` from the transposed column distances `cols`.
    fn build(&mut self, cols: &Field, wyrow: usize, ww: usize) {
        let (v, f, z) = (
            &mut self.apex_x,
            &mut self.apex_height,
            &mut self.boundary_x,
        );
        v.clear();
        f.clear();
        z.clear();
        for q in 0..ww {
            let g = cols.row(q as u32)[wyrow];
            if g == NO_SEED {
                continue;
            }
            let fq = (g as i64) * (g as i64);
            let qi = q as i64;
            // Pop parabolas hidden by the new one.
            while let Some(&p) = v.last() {
                let fp = *f.last().unwrap_or(&0);
                let s = ((fq + qi * qi) - (fp + p * p)) as f64 / (2 * (qi - p)) as f64;
                let zl = *z.last().unwrap_or(&f64::NEG_INFINITY);
                if s <= zl {
                    v.pop();
                    f.pop();
                    z.pop();
                } else {
                    z.push(s);
                    break;
                }
            }
            if v.is_empty() {
                z.clear();
                z.push(f64::NEG_INFINITY);
            }
            v.push(qi);
            f.push(fq);
        }
    }

    /// The squared distances of the `ow` output columns (work column `x + b`); `None` above
    /// `band2` or without a seed.
    fn sample_row(&self, ow: usize, b: usize, band2: u64) -> Vec<Option<u64>> {
        let (v, f, z) = (&self.apex_x, &self.apex_height, &self.boundary_x);
        let mut row = vec![None; ow];
        if v.is_empty() {
            return row;
        }
        let mut k = 0usize;
        for (x, slot) in row.iter_mut().enumerate() {
            let q = (x + b) as i64;
            while k + 1 < v.len() && z[k + 1] < q as f64 {
                k += 1;
            }
            let d = q - v[k];
            let d2 = (d * d + f[k]) as u64;
            if d2 <= band2 {
                *slot = Some(d2);
            }
        }
        row
    }
}

/// Distance in metres from each pixel centre of `out` to the nearest seed centre (channel 0 of
/// `mask` >= `threshold`), capped at `band_m`. Seeds themselves are 0. A Scalar field in metres.
pub fn edt_banded(
    mask: &Field,
    out: Region,
    threshold: f32,
    band_m: f64,
) -> Result<Field, NodeError> {
    check_grid("distance::edt_banded", mask, &out)?;
    check_band(band_m)?;
    let bp = halo_px(band_m, out.px);
    let d2 = edt_squared(mask, out, bp, |v| v >= threshold);
    let px = out.px;
    let cap = band_m as f32;
    let data: Vec<f32> = d2
        .iter()
        .map(|d| d.map_or(cap, |d| (((d as f64).sqrt() * px) as f32).min(cap)))
        .collect();
    Ok(Field::from_vec(FieldKind::Scalar, out, 1, &data)?.with_unit(Unit::Metres))
}

/// Signed distance in metres, negative inside the mask (channel 0 >= `threshold`), positive
/// outside, measured to the boundary half-way between an inside and an outside pixel centre:
/// `outside: d_in - px/2`, `inside: -(d_out - px/2)`, clamped to `+-band_m`. Pixels outside the
/// source count as neither inside nor outside seeds.
pub fn signed_edt_banded(
    mask: &Field,
    out: Region,
    threshold: f32,
    band_m: f64,
) -> Result<Field, NodeError> {
    check_grid("distance::signed_edt_banded", mask, &out)?;
    check_band(band_m)?;
    let bp = halo_px(band_m, out.px) + 1;
    let to_in = edt_squared(mask, out, bp, |v| v >= threshold);
    let to_out = edt_squared(mask, out, bp, |v| v < threshold);
    let px = out.px;
    let half = 0.5 * px;
    let cap = band_m;
    let data: Vec<f32> = to_in
        .iter()
        .zip(&to_out)
        .map(|(di, dout)| {
            let v = match (di, dout) {
                // A seed of the inside set: the pixel is inside.
                (Some(0), d) => -(d.map_or(cap, |d| (d as f64).sqrt() * px - half)),
                (d, _) => d.map_or(cap, |d| (d as f64).sqrt() * px - half),
            };
            v.clamp(-cap, cap) as f32
        })
        .collect();
    Ok(Field::from_vec(FieldKind::Scalar, out, 1, &data)?.with_unit(Unit::Metres))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::hash::hash_unit;

    #[test]
    fn halo() {
        assert_eq!(halo_px(10.0, 1.0), 10);
        assert_eq!(halo_px(10.5, 2.0), 6);
        assert_eq!(halo_px(0.0, 1.0), 0);
        assert_eq!(halo_px(f64::INFINITY, 1.0), 0);
    }

    #[test]
    fn point_distance_is_euclidean() {
        let r = Region::on_grid(2.0, -10, 4, 31, 25);
        let mut m = Field::new(FieldKind::Mask, r);
        m.set(15, 12, 0, 1.0);
        let band = 1000.0;
        let d = edt_banded(&m, r, 0.5, band).unwrap();
        assert_eq!(d.unit, Unit::Metres);
        for y in 0..25u32 {
            for x in 0..31u32 {
                let dx = x as f64 - 15.0;
                let dy = y as f64 - 12.0;
                let want = ((dx * dx + dy * dy).sqrt() * 2.0) as f32;
                assert_eq!(d.get(x, y, 0).unwrap(), want, "({x},{y})");
            }
        }
    }

    #[test]
    fn band_caps_and_empty_mask() {
        let r = Region::on_grid(1.0, 0, 0, 40, 10);
        let mut m = Field::new(FieldKind::Mask, r);
        m.set(0, 5, 0, 1.0);
        let d = edt_banded(&m, r, 0.5, 7.5).unwrap();
        assert_eq!(d.get(0, 5, 0), Some(0.0));
        assert_eq!(d.get(7, 5, 0), Some(7.0));
        assert_eq!(d.get(8, 5, 0), Some(7.5));
        assert_eq!(d.get(39, 0, 0), Some(7.5));
        let e = edt_banded(&Field::new(FieldKind::Mask, r), r, 0.5, 3.0).unwrap();
        assert!(e.data().iter().all(|&v| v == 3.0));
        assert!(edt_banded(&m, r, 0.5, 0.0).is_err());
        assert!(edt_banded(&m, r, 0.5, f64::NAN).is_err());
    }

    #[test]
    fn segment_distance() {
        // A horizontal line of seeds: distance is |dy| inside its span, Euclidean past the ends.
        let r = Region::on_grid(1.0, 0, 0, 50, 30);
        let mut m = Field::new(FieldKind::Mask, r);
        for x in 10..40 {
            m.set(x, 15, 0, 1.0);
        }
        let d = edt_banded(&m, r, 0.5, 100.0).unwrap();
        for y in 0..30u32 {
            for x in 0..50u32 {
                let dy = y as f64 - 15.0;
                let dx = if x < 10 {
                    10.0 - x as f64
                } else if x >= 40 {
                    x as f64 - 39.0
                } else {
                    0.0
                };
                let want = (dx * dx + dy * dy).sqrt() as f32;
                assert_eq!(d.get(x, y, 0).unwrap(), want);
            }
        }
    }

    #[test]
    fn brute_force_on_random_masks() {
        let r = Region::on_grid(1.0, 3, -2, 37, 29);
        let m = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            if hash_unit(11, 0, x as i64, y as i64, 0) > 0.93 {
                1.0
            } else {
                0.0
            }
        });
        let band = 9.0;
        let d = edt_banded(&m, r, 0.5, band).unwrap();
        for y in 0..r.h {
            for x in 0..r.w {
                let mut best = f64::INFINITY;
                for sy in 0..r.h {
                    for sx in 0..r.w {
                        if m.get(sx, sy, 0).unwrap() >= 0.5 {
                            let dx = sx as f64 - x as f64;
                            let dy = sy as f64 - y as f64;
                            best = best.min((dx * dx + dy * dy).sqrt());
                        }
                    }
                }
                let want = best.min(band) as f32;
                assert_eq!(d.get(x, y, 0).unwrap(), want, "({x},{y})");
            }
        }
    }

    #[test]
    fn whole_equals_tiled_with_halo() {
        let px = 2.0;
        let band = 13.0;
        let h = halo_px(band, px);
        let out = Region::on_grid(px, -20, 11, 80, 60);
        let src_r = out.expand_px(h + 1);
        let m = Field::from_fn(FieldKind::Mask, src_r, |x, y, _| {
            hash_unit(5, 0, x as i64, y as i64, 0)
        });
        for signed in [false, true] {
            let hh = if signed { h + 1 } else { h };
            let run = |s: &Field, o: Region| {
                if signed {
                    signed_edt_banded(s, o, 0.97, band).unwrap()
                } else {
                    edt_banded(s, o, 0.97, band).unwrap()
                }
            };
            let whole = run(&m, out);
            for (tx, ty, tw, th) in [(-20, 11, 27, 19), (7, 30, 33, 21), (40, 51, 20, 20)] {
                let t = Region::on_grid(px, tx, ty, tw, th);
                let tile = run(&m.crop(&t.expand_px(hh)).unwrap(), t);
                assert!(tile.bits_eq(&whole.crop(&t).unwrap()), "signed {signed}");
            }
        }
    }

    #[test]
    fn signed_disc() {
        let r = Region::on_grid(1.0, -20, -20, 40, 40);
        let m = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let c = r.pixel_center(x as i64, y as i64);
            if c.length() < 10.0 { 1.0 } else { 0.0 }
        });
        let d = signed_edt_banded(&m, r, 0.5, 30.0).unwrap();
        for y in 0..40u32 {
            for x in 0..40u32 {
                let c = r.pixel_center(x as i64, y as i64);
                let want = c.length() - 10.0;
                let got = d.get(x, y, 0).unwrap() as f64;
                assert!((got - want).abs() <= 1.0, "({x},{y}) {got} vs {want}");
                assert_eq!(got < 0.0, c.length() < 10.0);
            }
        }
    }
}
