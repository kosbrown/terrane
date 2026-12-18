//! ops::smooth: smooth minimum and maximum (Field Math, Route Grade, blends).
//!
//! Owner: E2.
//!
//! Polynomial (quadratic) smooth minimum with blend width `k` (in the values' unit):
//!
//! ```text
//! h = max(k - |a - b|, 0) / k
//! smin(a, b, k) = min(a, b) - h^2 * k / 4
//! smax(a, b, k) = -smin(-a, -b, k)
//! ```
//!
//! Properties: `smin <= min(a, b)`; `smin = min(a, b)` when `|a - b| >= k`; the largest change is
//! `k / 4` at `a = b`; continuous first derivative; symmetric in `a` and `b`. `k <= 0` (or NaN)
//! gives the plain `min`/`max`. Pointwise, so tiles equal whole.

use crate::error::NodeError;
use crate::field::Field;
use crate::ops::par;

/// Smooth minimum of `a` and `b` with blend width `k`.
pub fn smin(a: f32, b: f32, k: f32) -> f32 {
    let m = a.min(b);
    if k.is_nan() || k <= 0.0 {
        return m;
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    m - h * h * k * 0.25
}

/// Smooth maximum of `a` and `b` with blend width `k`.
pub fn smax(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, -b, k)
}

/// `x` clamped to `lo..hi` with smooth corners of width `k`: `smax(smin(x, hi, k), lo, k)`.
pub fn smooth_clamp(x: f32, lo: f32, hi: f32, k: f32) -> f32 {
    smax(smin(x, hi, k), lo, k)
}

fn zip_fields(
    op: &str,
    a: &Field,
    b: &Field,
    f: impl Fn(f32, f32) -> f32 + Sync,
) -> Result<Field, NodeError> {
    if a.region != b.region || a.channels != b.channels {
        return Err(NodeError::Contract(format!(
            "smooth::{op}: fields differ in region or channels"
        )));
    }
    let mut out = a.clone();
    let n = a.region.w as usize * a.channels as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        for (k, y) in rows.enumerate() {
            let rb = b.row(y);
            for (v, &w) in band[k * n..(k + 1) * n].iter_mut().zip(rb) {
                *v = f(*v, w);
            }
        }
    });
    Ok(out)
}

/// [`smin`] of two fields on the same region (kind and unit of `a`).
pub fn smin_fields(a: &Field, b: &Field, k: f32) -> Result<Field, NodeError> {
    zip_fields("smin_fields", a, b, |x, y| smin(x, y, k))
}

/// [`smax`] of two fields on the same region (kind and unit of `a`).
pub fn smax_fields(a: &Field, b: &Field, k: f32) -> Result<Field, NodeError> {
    zip_fields("smax_fields", a, b, |x, y| smax(x, y, k))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::region::Region;
    use proptest::prelude::*;

    #[test]
    fn analytic_values() {
        assert_eq!(smin(1.0, 1.0, 2.0), 0.5);
        assert_eq!(smax(1.0, 1.0, 2.0), 1.5);
        assert_eq!(smin(0.0, 5.0, 2.0), 0.0);
        assert_eq!(smax(0.0, 5.0, 2.0), 5.0);
        assert_eq!(smin(3.0, 1.0, 0.0), 1.0);
        assert_eq!(smin(3.0, 1.0, f32::NAN), 1.0);
        assert_eq!(smax(3.0, 1.0, -1.0), 3.0);
        // h = 0.5 at |a - b| = k / 2: change k / 16.
        assert_eq!(smin(0.0, 1.0, 2.0), -0.125);
        assert_eq!(smooth_clamp(5.0, 0.0, 1.0, 0.1), 1.0);
        assert_eq!(smooth_clamp(-5.0, 0.0, 1.0, 0.1), 0.0);
        assert_eq!(smooth_clamp(0.5, 0.0, 1.0, 0.1), 0.5);
    }

    proptest! {
        #[test]
        fn bounds_and_symmetry(a in -100.0f32..100.0, b in -100.0f32..100.0, k in 0.0f32..50.0) {
            let s = smin(a, b, k);
            prop_assert!(s <= a.min(b));
            prop_assert!(s >= a.min(b) - k * 0.25 - 1e-4);
            prop_assert_eq!(s, smin(b, a, k));
            if (a - b).abs() >= k { prop_assert_eq!(s, a.min(b)); }
            let m = smax(a, b, k);
            prop_assert!(m >= a.max(b));
            prop_assert!(m <= a.max(b) + k * 0.25 + 1e-4);
        }
    }

    #[test]
    fn fields() {
        let r = Region::on_grid(1.0, 0, 0, 40, 40);
        let a = Field::from_fn(FieldKind::Height, r, |x, _, _| x as f32);
        let b = Field::filled(FieldKind::Height, r, 20.0);
        let lo = smin_fields(&a, &b, 4.0).unwrap();
        let hi = smax_fields(&a, &b, 4.0).unwrap();
        for y in 0..40 {
            for x in 0..40 {
                let (va, vb) = (x as f32, 20.0);
                assert_eq!(lo.get(x, y, 0).unwrap(), smin(va, vb, 4.0));
                assert_eq!(hi.get(x, y, 0).unwrap(), smax(va, vb, 4.0));
            }
        }
        let other = Field::new(FieldKind::Height, Region::on_grid(1.0, 1, 0, 40, 40));
        assert!(smin_fields(&a, &other, 1.0).is_err());
        assert!(smax_fields(&a, &other, 1.0).is_err());
    }
}
