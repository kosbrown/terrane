//! ops::volume: the volume rule of the surface nodes (plan 3.6).
//!
//! Owner: E2.
//!
//! A surface node proposes a candidate `F(h)`. With its own `mask`, `strength` and range weight
//! (slope and altitude bands) the change is
//!
//! ```text
//! delta = F(h) - h
//! d     = mask * strength * range_weight * delta           (masked_delta)
//! out   = h + (d - LP_sigma(d))                            (preserve / preserve_lod)
//! ```
//!
//! The change is high-passed **after** masking, so the mean height is kept with a painted mask
//! too. `sigma` is the node's `keep_scale` in metres. Up to 48 px the low-pass is the exact
//! Gaussian (halo 3 sigma); above it the LOD path of [`crate::ops::blur`] (a Pull node fetches
//! the coarse `d` region of [`plan`]). Accuracy, for a change that lies inside the evaluated area:
//! exact path `|mean(out) - mean(h)| < 1e-4 * mean|d|`, coarse path `< 0.01 * mean|d|`.
//! [`mean_change`] and [`mean_abs`] measure both sides (f64 sums in band order, the same for
//! every thread count).

use crate::error::NodeError;
use crate::field::Field;
use crate::ops::blur::{self, LowPassPlan};
use crate::ops::{fmath, par};
use crate::region::Region;

/// Weight of a value `v` for a band `lo..hi` with a soft edge `feather` wide on both sides:
/// 1 inside, 0 beyond `feather` outside, smoothstep between. `feather <= 0` gives a hard band.
/// An empty band (`lo > hi`) gives 0.
pub fn range_weight(v: f32, lo: f32, hi: f32, feather: f32) -> f32 {
    if lo > hi || v.is_nan() {
        return 0.0;
    }
    if (lo..=hi).contains(&v) {
        return 1.0;
    }
    if feather.is_nan() || feather <= 0.0 {
        return 0.0;
    }
    let d = if v < lo { lo - v } else { v - hi };
    1.0 - fmath::smoothstep(0.0, feather, d)
}

/// Value of `f` (channel 0) at the pixel of `out` with index `(x, y)`, where `f` must cover `out`.
fn offset(f: &Field, out: &Region, name: &str) -> Result<[u32; 2], NodeError> {
    f.region.offset_of(out).ok_or_else(|| {
        NodeError::Contract(format!(
            "volume: `{name}` on {:?} does not cover {out:?}",
            f.region
        ))
    })
}

/// `d = mask * strength * weight * (candidate - h)` on `h`'s region (channel 0). `mask` and
/// `weight` are optional (1 when absent); mask values are clamped to 0..1. Every field must cover
/// `h`'s region on the same grid.
pub fn masked_delta(
    h: &Field,
    candidate: &Field,
    mask: Option<&Field>,
    weight: Option<&Field>,
    strength: f32,
) -> Result<Field, NodeError> {
    let r = h.region;
    let oc = offset(candidate, &r, "candidate")?;
    let om = mask.map(|m| offset(m, &r, "mask")).transpose()?;
    let ow = weight.map(|w| offset(w, &r, "weight")).transpose()?;
    let mut d = Field::new(h.kind, r);
    d.unit = h.unit;
    let w = r.w as usize;
    let hc = h.channels as usize;
    let at = |f: &Field, o: [u32; 2], x: usize, y: u32| -> f32 {
        f.row(o[1] + y)[(o[0] as usize + x) * f.channels as usize]
    };
    par::for_rows_mut(&mut d, |rows, band| {
        for (k, y) in rows.enumerate() {
            let hr = h.row(y);
            for (x, v) in band[k * w..(k + 1) * w].iter_mut().enumerate() {
                let delta = at(candidate, oc, x, y) - hr[x * hc];
                let m = match (mask, om) {
                    (Some(m), Some(o)) => fmath::saturate(at(m, o, x, y)),
                    _ => 1.0,
                };
                let wt = match (weight, ow) {
                    (Some(f), Some(o)) => at(f, o, x, y),
                    _ => 1.0,
                };
                *v = m * strength * wt * delta;
            }
        }
    });
    Ok(d)
}

/// The low-pass plan of the volume rule for `keep_scale_m` on `out`: which level and region of
/// `d` the node must provide (a Halo on `d` for the exact path, a declared LOD region for the
/// coarse path).
pub fn plan(keep_scale_m: f64, out: Region) -> LowPassPlan {
    blur::low_pass_plan(keep_scale_m, out)
}

/// `out = h + (d - lp)` on `out`, from the low-passed change `lp` (any path). All three fields
/// must cover `out`.
pub fn combine(h: &Field, d: &Field, lp: &Field, out: Region) -> Result<Field, NodeError> {
    let oh = offset(h, &out, "h")?;
    let od = offset(d, &out, "d")?;
    let ol = offset(lp, &out, "low-pass")?;
    let mut o = Field::new(h.kind, out);
    o.unit = h.unit;
    let w = out.w as usize;
    par::for_rows_mut(&mut o, |rows, band| {
        for (k, y) in rows.enumerate() {
            let hr = h.row(oh[1] + y);
            let dr = d.row(od[1] + y);
            let lr = lp.row(ol[1] + y);
            for (x, v) in band[k * w..(k + 1) * w].iter_mut().enumerate() {
                let hv = hr[(oh[0] as usize + x) * h.channels as usize];
                let dv = dr[(od[0] as usize + x) * d.channels as usize];
                let lv = lr[(ol[0] as usize + x) * lp.channels as usize];
                *v = hv + (dv - lv);
            }
        }
    });
    Ok(o)
}

/// The volume rule from a full-resolution change: `out = h + (d - LP(d))`, with the low-pass path
/// of [`plan`]. For the exact path `d` should cover `out` grown by the halo (it is edge-clamped
/// otherwise); for the LOD path `d` must cover the plan's region at full resolution.
pub fn preserve(h: &Field, d: &Field, out: Region, keep_scale_m: f64) -> Result<Field, NodeError> {
    let lp = blur::low_pass(d, out, keep_scale_m)?;
    combine(h, d, &lp, out)
}

/// The volume rule with the coarse path: `d_coarse` is the change on the plan's LOD region (for
/// example computed from coarse inputs), `h` and `d` cover `out` at full resolution.
pub fn preserve_lod(
    h: &Field,
    d: &Field,
    d_coarse: &Field,
    out: Region,
    keep_scale_m: f64,
) -> Result<Field, NodeError> {
    let lp = blur::low_pass_lod(d_coarse, out, keep_scale_m)?;
    combine(h, d, &lp, out)
}

/// Mean of channel 0 over the part of `f` on `r` (which must lie inside `f`), in f64.
fn mean_on(f: &Field, r: &Region, abs: bool) -> Result<f64, NodeError> {
    let o = offset(f, r, "field")?;
    let ch = f.channels as usize;
    let w = r.w as usize;
    let sum = par::map_reduce(
        r.h,
        |rows| {
            let mut s = 0.0f64;
            for y in rows {
                let row = &f.row(o[1] + y)[o[0] as usize * ch..];
                for x in 0..w {
                    let v = row[x * ch] as f64;
                    s += if abs { v.abs() } else { v };
                }
            }
            s
        },
        |a, b| a + b,
    );
    Ok(if r.pixel_count() == 0 {
        0.0
    } else {
        sum / r.pixel_count() as f64
    })
}

/// `mean(after) - mean(before)` over `r` (channel 0, f64): the volume change per pixel area.
pub fn mean_change(before: &Field, after: &Field, r: Region) -> Result<f64, NodeError> {
    Ok(mean_on(after, &r, false)? - mean_on(before, &r, false)?)
}

/// `mean(|f|)` over `r` (channel 0, f64).
pub fn mean_abs(f: &Field, r: Region) -> Result<f64, NodeError> {
    mean_on(f, &r, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::ops::hash::hash_unit;

    /// A hill of `amp` metres and radius `rad` metres at the origin on a plain at 300 m (compact
    /// support, so the change of a candidate lies inside the evaluated area).
    fn terrain(r: Region, amp: f64, rad: f64) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let c = r.pixel_center(x as i64, y as i64);
            let q = (1.0 - c.length_squared() / (rad * rad)).max(0.0);
            (300.0 + amp * q * q * q) as f32
        })
    }

    /// Candidate: a flattened copy (terraces of 10 m) of the hill, so the change is inside.
    fn candidate(h: &Field) -> Field {
        let mut c = h.clone();
        for v in c.data_mut() {
            *v = 300.0 + ((*v - 300.0) / 10.0).floor() * 10.0;
        }
        c
    }

    fn disc_mask(r: Region, rad: f64) -> Field {
        Field::from_fn(FieldKind::Mask, r, |x, y, _| {
            let c = r.pixel_center(x as i64, y as i64);
            1.0 - fmath::smoothstep(0.6 * rad as f32, rad as f32, c.length() as f32)
        })
    }

    #[test]
    fn range_weights() {
        assert_eq!(range_weight(5.0, 0.0, 10.0, 2.0), 1.0);
        assert_eq!(range_weight(-3.0, 0.0, 10.0, 2.0), 0.0);
        assert_eq!(range_weight(-1.0, 0.0, 10.0, 2.0), 0.5);
        assert_eq!(range_weight(11.0, 0.0, 10.0, 2.0), 0.5);
        assert_eq!(range_weight(11.0, 0.0, 10.0, 0.0), 0.0);
        assert_eq!(range_weight(1.0, 2.0, 1.0, 1.0), 0.0);
        assert_eq!(range_weight(f32::NAN, 0.0, 1.0, 1.0), 0.0);
    }

    #[test]
    fn masked_delta_values() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let h = Field::filled(FieldKind::Height, r, 10.0);
        let c = Field::filled(FieldKind::Height, r, 14.0);
        let m = Field::filled(FieldKind::Mask, r.expand_px(2), 0.5);
        let w = Field::filled(FieldKind::Scalar, r, 0.25);
        let d = masked_delta(&h, &c, Some(&m), Some(&w), 2.0).unwrap();
        assert!(d.data().iter().all(|&v| v == 1.0));
        let d1 = masked_delta(&h, &c, None, None, 1.0).unwrap();
        assert!(d1.data().iter().all(|&v| v == 4.0));
        let over = Field::filled(FieldKind::Mask, r, 3.0);
        let d2 = masked_delta(&h, &c, Some(&over), None, 1.0).unwrap();
        assert!(d2.data().iter().all(|&v| v == 4.0));
        let small = Field::filled(FieldKind::Mask, Region::on_grid(1.0, 1, 1, 2, 2), 1.0);
        assert!(masked_delta(&h, &c, Some(&small), None, 1.0).is_err());
    }

    fn check_exact(with_mask: bool) {
        // keep_scale 12 m at 1 m pixels: exact path, halo 36.
        let px = 1.0;
        let sigma = 12.0;
        let out = Region::on_grid(px, -100, -100, 200, 200);
        let LowPassPlan::Exact { halo_px, region } = plan(sigma, out) else {
            panic!("expected the exact path");
        };
        assert_eq!(halo_px, 36);
        let h = terrain(region, 80.0, 50.0);
        let cand = candidate(&h);
        let mask = with_mask.then(|| disc_mask(region, 40.0));
        let d = masked_delta(&h, &cand, mask.as_ref(), None, 1.0).unwrap();
        let res = preserve(&h, &d, out, sigma).unwrap();
        let change = mean_change(&h, &res, out).unwrap().abs();
        let md = mean_abs(&d, out).unwrap();
        assert!(md > 0.1, "the test change must not be empty: {md}");
        assert!(
            change < 1e-4 * md,
            "mask {with_mask}: {change} vs {}",
            1e-4 * md
        );
        // Without the high-pass the mean would move by about mean(d).
        let raw = mean_change(&h, &cand, out).unwrap().abs();
        assert!(raw > 100.0 * change.max(1e-9));
    }

    #[test]
    fn exact_path_keeps_the_mean_without_mask() {
        check_exact(false);
    }

    #[test]
    fn exact_path_keeps_the_mean_with_mask() {
        check_exact(true);
    }

    fn check_lod(with_mask: bool) {
        // keep_scale 100 m at 1 m pixels: LOD 2 (sigma 25 coarse pixels).
        let px = 1.0;
        let sigma = 100.0;
        let out = Region::on_grid(px, -512, -512, 1024, 1024);
        let p = plan(sigma, out);
        let LowPassPlan::Lod { lod, region } = p else {
            panic!("expected the LOD path");
        };
        assert_eq!(lod, 2);
        let fine = region.refine(4);
        let h = terrain(fine, 60.0, 100.0);
        let cand = candidate(&h);
        let mask = with_mask.then(|| disc_mask(fine, 90.0));
        let d = masked_delta(&h, &cand, mask.as_ref(), None, 0.8).unwrap();
        let res = preserve(&h, &d, out, sigma).unwrap();
        let change = mean_change(&h, &res, out).unwrap().abs();
        let md = mean_abs(&d, out).unwrap();
        assert!(md > 0.01);
        assert!(
            change < 0.01 * md,
            "mask {with_mask}: {change} vs {}",
            0.01 * md
        );
        // preserve_lod with the coarse change gives the same result as preserve.
        let dc = crate::ops::pyramid::downsample(&d, 4).unwrap();
        let hc = h.crop(&out).unwrap();
        let dd = d.crop(&out).unwrap();
        let res2 = preserve_lod(&hc, &dd, &dc, out, sigma).unwrap();
        assert!(res2.bits_eq(&res));
    }

    #[test]
    fn lod_path_keeps_the_mean_without_mask() {
        check_lod(false);
    }

    #[test]
    fn lod_path_keeps_the_mean_with_mask() {
        check_lod(true);
    }

    #[test]
    fn whole_equals_tiled_with_halo() {
        let px = 2.0;
        let sigma = 9.0;
        let out = Region::on_grid(px, -40, -30, 80, 70);
        let halo = blur::halo_px(sigma, px);
        let src_r = out.expand_px(halo);
        let h = Field::from_fn(FieldKind::Height, src_r, |x, y, _| {
            50.0 * hash_unit(9, 0, x as i64, y as i64, 0)
        });
        let cand = Field::from_fn(FieldKind::Height, src_r, |x, y, _| {
            40.0 * hash_unit(9, 1, x as i64, y as i64, 0)
        });
        let d = masked_delta(&h, &cand, None, None, 0.7).unwrap();
        let whole = preserve(&h, &d, out, sigma).unwrap();
        for (tx, ty, tw, th) in [(-40, -30, 27, 25), (-13, -5, 31, 29), (18, 24, 22, 16)] {
            let t = Region::on_grid(px, tx, ty, tw, th);
            let g = t.expand_px(halo);
            let tile = preserve(&h.crop(&g).unwrap(), &d.crop(&g).unwrap(), t, sigma).unwrap();
            assert!(tile.bits_eq(&whole.crop(&t).unwrap()));
        }
    }

    #[test]
    fn combine_and_means() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let h = Field::filled(FieldKind::Height, r, 1.0);
        let d = Field::filled(FieldKind::Height, r, 3.0);
        let lp = Field::filled(FieldKind::Height, r.expand_px(1), 2.0);
        let o = combine(&h, &d, &lp, r).unwrap();
        assert!(o.data().iter().all(|&v| v == 2.0));
        assert_eq!(mean_change(&h, &o, r).unwrap(), 1.0);
        let neg = Field::filled(FieldKind::Height, r, -2.0);
        assert_eq!(mean_abs(&neg, r).unwrap(), 2.0);
        assert!(combine(&h, &d, &lp, r.expand_px(1)).is_err());
        assert_eq!(
            mean_abs(&neg, Region::on_grid(1.0, 0, 0, 0, 0)).unwrap_or(-1.0),
            0.0
        );
    }
}
