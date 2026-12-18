//! Field comparison, the reported accuracy metric and the structural stream-overlap metric
//! (plan 2.3 rules 3 and 4, plan 9).
//!
//! Owner: E7.
//!
//! All sums are f64 in a fixed order (row-major), so a metric gives the same number every time.

use terrane_core::field::Field;
use terrane_core::ops::pyramid;

/// The difference of two fields on the same region.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldDiff {
    /// Largest absolute difference over finite pairs.
    pub max_abs: f64,
    /// Root mean square difference over finite pairs.
    pub rms: f64,
    /// Value range of the reference (`a`): max - min over all channels, finite values only.
    pub range: f64,
    /// Pairs where exactly one value is non-finite, or both are but with other bits.
    pub nonfinite_mismatch: u64,
    /// True if every value has the same bits.
    pub bits_equal: bool,
}

impl FieldDiff {
    /// `max_abs / range` (`max_abs` itself when the range is 0).
    pub fn rel_max(&self) -> f64 {
        if self.range > 0.0 {
            self.max_abs / self.range
        } else {
            self.max_abs
        }
    }

    /// `rms / range` (`rms` itself when the range is 0).
    pub fn rel_rms(&self) -> f64 {
        if self.range > 0.0 {
            self.rms / self.range
        } else {
            self.rms
        }
    }

    /// True if the fields agree within `tol` of the range: bit-exact for `tol == 0`, else
    /// `max_abs <= tol * range` (range 0 counts as 1) and no non-finite mismatch.
    pub fn within(&self, tol: f32) -> bool {
        if tol <= 0.0 {
            return self.bits_equal;
        }
        let scale = if self.range > 0.0 { self.range } else { 1.0 };
        self.nonfinite_mismatch == 0 && self.max_abs <= tol as f64 * scale
    }
}

/// Value range (max - min) over all channels of `f`, finite values only; 0 for an empty or
/// all-non-finite field.
pub fn value_range(f: &Field) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for v in f.data() {
        if v.is_finite() {
            lo = lo.min(*v as f64);
            hi = hi.max(*v as f64);
        }
    }
    if hi >= lo { hi - lo } else { 0.0 }
}

/// Compare `b` against the reference `a`. Errors if region, channel count or kind differ.
pub fn field_diff(a: &Field, b: &Field) -> Result<FieldDiff, String> {
    if a.region != b.region {
        return Err(format!("regions differ: {:?} and {:?}", a.region, b.region));
    }
    if a.channels != b.channels || a.kind != b.kind {
        return Err(format!(
            "kinds differ: {:?}/{} and {:?}/{}",
            a.kind, a.channels, b.kind, b.channels
        ));
    }
    let mut max_abs = 0.0f64;
    let mut sum = 0.0f64;
    let mut n = 0u64;
    let mut bad = 0u64;
    let mut bits_equal = true;
    for (x, y) in a.data().iter().zip(b.data()) {
        if x.to_bits() != y.to_bits() {
            bits_equal = false;
        }
        if x.is_finite() && y.is_finite() {
            let d = (*x as f64 - *y as f64).abs();
            max_abs = max_abs.max(d);
            sum += d * d;
            n += 1;
        } else if x.to_bits() != y.to_bits() {
            bad += 1;
        }
    }
    Ok(FieldDiff {
        max_abs,
        rms: if n > 0 { (sum / n as f64).sqrt() } else { 0.0 },
        range: value_range(a),
        nonfinite_mismatch: bad,
        bits_equal,
    })
}

/// Box filter by `factor` (the field's region must be aligned to it on the world grid).
pub fn box_down(f: &Field, factor: u32) -> Result<Field, String> {
    pyramid::downsample(f, factor).map_err(|e| e.to_string())
}

/// The accuracy number of rule 3 that is reported, not gated: the tiled coarse-path result
/// against the full-resolution whole-image result.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Accuracy {
    /// Output port.
    pub port: String,
    /// Forced context resolution of the coarse path.
    pub context_res: u32,
    /// RMS difference as a fraction of the reference range.
    pub rel_rms: f64,
    /// Largest difference as a fraction of the reference range.
    pub rel_max: f64,
}

impl Accuracy {
    pub fn from_diff(port: &str, context_res: u32, d: &FieldDiff) -> Self {
        Accuracy {
            port: port.to_string(),
            context_res,
            rel_rms: d.rel_rms(),
            rel_max: d.rel_max(),
        }
    }
}

/// Grow a binary mask (values > 0.5) by `cells` with a square (Chebyshev) structuring element.
/// Returns a 0/1 field on the same region (channel 0 only).
pub fn dilate(mask: &Field, cells: u32) -> Field {
    let r = mask.region;
    let (w, h) = (r.w as i64, r.h as i64);
    let ch = mask.channels as usize;
    let on = |x: i64, y: i64| mask.data()[(y as usize * r.w as usize + x as usize) * ch] > 0.5;
    // separable: rows, then columns
    let k = cells as i64;
    let mut rows = vec![false; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let lo = (x - k).max(0);
            let hi = (x + k).min(w - 1);
            rows[(y * w + x) as usize] = (lo..=hi).any(|i| on(i, y));
        }
    }
    let mut out = Field::new(terrane_core::field::FieldKind::Mask, r);
    let d = out.data_mut();
    for y in 0..h {
        for x in 0..w {
            let lo = (y - k).max(0);
            let hi = (y + k).min(h - 1);
            if (lo..=hi).any(|j| rows[(j * w + x) as usize]) {
                d[(y * w + x) as usize] = 1.0;
            }
        }
    }
    out
}

/// The structural test of rule 4 for simulations: the fraction of the fine result's main-stream
/// pixels (`fine > threshold`) that lie inside the coarse result's stream mask
/// (`coarse > threshold`), dilated by `dilate_cells` coarse cells. `coarse` must lie on a grid
/// whose pixel size is an integer multiple of `fine`'s and cover `fine`'s region. Returns 1.0 when
/// the fine result has no stream pixels.
///
/// Example (plan 2.3): the erosion stream mask at 512, dilated by 2 cells, covers at least 80 %
/// of the main streams of the 1024 result.
pub fn stream_overlap(
    coarse: &Field,
    fine: &Field,
    threshold: f32,
    dilate_cells: u32,
) -> Result<f64, String> {
    let ratio = coarse.region.px / fine.region.px;
    let k = ratio.round();
    if !(k >= 1.0 && (ratio - k).abs() < 1e-9) {
        return Err(format!(
            "coarse pixel size {} is not an integer multiple of {}",
            coarse.region.px, fine.region.px
        ));
    }
    let k = k as i64;
    let bin = |f: &Field| {
        let mut b = Field::new(terrane_core::field::FieldKind::Mask, f.region);
        let ch = f.channels as usize;
        for (o, v) in b.data_mut().iter_mut().zip(f.data().chunks(ch)) {
            *o = if v[0] > threshold { 1.0 } else { 0.0 };
        }
        b
    };
    let cm = dilate(&bin(coarse), dilate_cells);
    let [cx0, cy0] = coarse.region.world_px();
    let [fx0, fy0] = fine.region.world_px();
    let ch = fine.channels as usize;
    let (mut total, mut hit) = (0u64, 0u64);
    for y in 0..fine.region.h as i64 {
        for x in 0..fine.region.w as i64 {
            if fine.data()[(y as usize * fine.region.w as usize + x as usize) * ch] <= threshold {
                continue;
            }
            total += 1;
            let gx = (fx0 + x).div_euclid(k) - cx0;
            let gy = (fy0 + y).div_euclid(k) - cy0;
            if gx < 0 || gy < 0 || gx >= cm.region.w as i64 || gy >= cm.region.h as i64 {
                return Err("coarse field does not cover the fine field".into());
            }
            if cm.data()[(gy as usize) * cm.region.w as usize + gx as usize] > 0.5 {
                hit += 1;
            }
        }
    }
    Ok(if total == 0 {
        1.0
    } else {
        hit as f64 / total as f64
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn ramp(r: Region, s: f32) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| s * (x + 2 * y) as f32)
    }

    #[test]
    fn diff_of_equal_and_offset_fields() {
        let r = Region::on_grid(1.0, 3, 4, 8, 4);
        let a = ramp(r, 1.0);
        let d = field_diff(&a, &a).unwrap();
        assert!(d.bits_equal && d.within(0.0) && d.max_abs == 0.0);
        assert_eq!(d.range, (7 + 6) as f64);
        let mut b = a.clone();
        for v in b.data_mut() {
            *v += 0.5;
        }
        let d = field_diff(&a, &b).unwrap();
        assert!(!d.bits_equal);
        assert!((d.max_abs - 0.5).abs() < 1e-12 && (d.rms - 0.5).abs() < 1e-12);
        assert!((d.rel_max() - 0.5 / 13.0).abs() < 1e-12);
        assert!(d.within(0.5 / 13.0 + 1e-9) && !d.within(0.01) && !d.within(0.0));
        assert!(field_diff(&a, &ramp(Region::on_grid(1.0, 0, 0, 8, 4), 1.0)).is_err());
    }

    #[test]
    fn nonfinite_values_are_mismatches_unless_bits_agree() {
        let r = Region::on_grid(1.0, 0, 0, 2, 1);
        let a = Field::from_vec(FieldKind::Mask, r, 1, &[f32::NAN, 1.0]).unwrap();
        let b = Field::from_vec(FieldKind::Mask, r, 1, &[0.0, 1.0]).unwrap();
        let d = field_diff(&a, &b).unwrap();
        assert_eq!(d.nonfinite_mismatch, 1);
        assert!(!d.within(1.0));
        let d = field_diff(&a, &a).unwrap();
        assert_eq!(d.nonfinite_mismatch, 0);
        assert!(d.bits_equal);
        assert_eq!(value_range(&a), 0.0);
        let c = Field::filled(FieldKind::Mask, r, 2.0);
        let e = Field::filled(FieldKind::Mask, r, 2.5);
        let d = field_diff(&c, &e).unwrap();
        assert_eq!((d.range, d.rel_max(), d.rel_rms()), (0.0, 0.5, 0.5));
    }

    #[test]
    fn box_down_averages() {
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let f = ramp(r, 1.0);
        let d = box_down(&f, 2).unwrap();
        assert_eq!((d.region.w, d.region.h), (2, 1));
        // pixels (0..2, 0..2): 0,1,2,3 -> mean 1.5
        assert_eq!(d.data(), &[1.5, 3.5]);
        assert!(box_down(&ramp(Region::on_grid(1.0, 1, 0, 4, 2), 1.0), 2).is_err());
    }

    #[test]
    fn dilate_grows_a_point_into_a_square() {
        let r = Region::on_grid(1.0, 0, 0, 7, 7);
        let mut m = Field::new(FieldKind::Mask, r);
        m.set(3, 3, 0, 1.0);
        let d = dilate(&m, 2);
        let n = d.data().iter().filter(|v| **v > 0.5).count();
        assert_eq!(n, 25);
        assert_eq!(d.get(1, 1, 0), Some(1.0));
        assert_eq!(d.get(0, 3, 0), Some(0.0));
        assert_eq!(dilate(&m, 0).data(), m.data());
    }

    #[test]
    fn stream_overlap_counts_covered_fine_streams() {
        // fine: a vertical stream at x = 5 on 16 x 16 (px 1); coarse px 2 (8 x 8) at x = 2 (fine 4..6)
        let fr = Region::on_grid(1.0, 0, 0, 16, 16);
        let fine = Field::from_fn(
            FieldKind::Mask,
            fr,
            |x, _, _| if x == 5 { 1.0 } else { 0.0 },
        );
        let cr = Region::on_grid(2.0, 0, 0, 8, 8);
        let on = |cx: u32| {
            Field::from_fn(
                FieldKind::Mask,
                cr,
                move |x, _, _| if x == cx { 1.0 } else { 0.0 },
            )
        };
        assert_eq!(stream_overlap(&on(2), &fine, 0.5, 0).unwrap(), 1.0);
        // shifted by two coarse cells: covered only after dilation by 2
        assert_eq!(stream_overlap(&on(4), &fine, 0.5, 0).unwrap(), 0.0);
        assert_eq!(stream_overlap(&on(4), &fine, 0.5, 1).unwrap(), 0.0);
        assert_eq!(stream_overlap(&on(4), &fine, 0.5, 2).unwrap(), 1.0);
        // half of the stream covered
        let half = Field::from_fn(
            FieldKind::Mask,
            cr,
            |x, y, _| {
                if x == 2 && y < 4 { 1.0 } else { 0.0 }
            },
        );
        assert_eq!(stream_overlap(&half, &fine, 0.5, 0).unwrap(), 0.5);
        // no fine streams
        let empty = Field::new(FieldKind::Mask, fr);
        assert_eq!(stream_overlap(&on(2), &empty, 0.5, 0).unwrap(), 1.0);
        // bad ratio
        let odd = Field::new(FieldKind::Mask, Region::on_grid(1.5, 0, 0, 11, 11));
        assert!(stream_overlap(&odd, &fine, 0.5, 0).is_err());
        // coarse not covering
        let small = Field::new(FieldKind::Mask, Region::on_grid(2.0, 0, 0, 2, 2));
        assert!(stream_overlap(&small, &fine, 0.5, 0).is_err());
    }

    #[test]
    fn accuracy_from_diff() {
        let d = FieldDiff {
            max_abs: 2.0,
            rms: 1.0,
            range: 10.0,
            nonfinite_mismatch: 0,
            bits_equal: false,
        };
        let a = Accuracy::from_diff("height", 128, &d);
        assert_eq!((a.rel_rms, a.rel_max, a.context_res), (0.1, 0.2, 128));
        assert_eq!(a.port, "height");
    }
}
