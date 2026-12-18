//! Framework mask blend of `maskable` nodes (plan 2.4 step 6):
//! `out = lerp(primary_in, out, mask * strength)`.
//!
//! Owner: E1.
//!
//! The mask arrives on the framework input port [`MASK_PORT`] of the node; the strength is the
//! framework parameter [`STRENGTH_PARAM`] in the node's raw params (default 1). Both are
//! framework names, so they never collide with a node's own ports and params (`fx.` prefix).
//! The blend is `(1 - t) * a + t * b` per channel, which is exact at `t = 0` and `t = 1`.

use crate::error::NodeError;
use crate::field::Field;
use crate::params::{ParamValue, Params};

/// Framework input port of the blend mask.
pub const MASK_PORT: &str = "fx.mask";
/// Framework parameter of the blend strength (0..1, default 1).
pub const STRENGTH_PARAM: &str = "fx.strength";

/// The blend strength in the raw params of a node, clamped to 0..1 (1 when absent or not a
/// number).
pub fn strength(raw: &Params) -> f32 {
    match raw.get(STRENGTH_PARAM) {
        Some(ParamValue::Float(v)) if v.is_finite() => v.clamp(0.0, 1.0) as f32,
        Some(ParamValue::Int(v)) => (*v).clamp(0, 1) as f32,
        _ => 1.0,
    }
}

/// True if the blend changes nothing (no mask and full strength).
pub fn is_identity(has_mask: bool, strength: f32) -> bool {
    !has_mask && strength >= 1.0
}

/// Blend `out` towards `primary_in` on `out`'s region. `primary_in` and `mask` must cover the
/// region (they are cropped to it); the mask is clamped to 0..1. `mask = None` means 1.
pub fn blend(
    primary_in: &Field,
    out: &Field,
    mask: Option<&Field>,
    strength: f32,
) -> Result<Field, NodeError> {
    let r = out.region;
    if primary_in.channels != out.channels {
        return Err(NodeError::Contract(format!(
            "mask blend: primary input has {} channels, output {}",
            primary_in.channels, out.channels
        )));
    }
    let a = if primary_in.region == r {
        None
    } else {
        Some(primary_in.crop(&r)?)
    };
    let a = a.as_ref().unwrap_or(primary_in);
    let m = match mask {
        Some(m) if m.region != r => Some(m.crop(&r)?),
        Some(m) => Some(m.clone()),
        None => None,
    };
    let s = strength.clamp(0.0, 1.0);
    let ch = out.channels as usize;
    let mch = m.as_ref().map_or(1, |m| m.channels as usize);
    let mut res = out.clone();
    let md = m.as_ref().map(|m| m.data());
    for (i, (o, a)) in res.data_mut().iter_mut().zip(a.data()).enumerate() {
        let px = i / ch;
        // A NaN mask value counts as 0 (keep the input).
        let mv = md.map_or(1.0, |d| {
            let v = d[px * mch];
            if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
        });
        let t = mv * s;
        // t = 0 and t = 1 are exact even for non-finite values on the other side.
        *o = if t <= 0.0 {
            *a
        } else if t >= 1.0 {
            *o
        } else {
            (1.0 - t) * *a + t * *o
        };
    }
    Ok(res)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::region::Region;

    fn r(x: i64, w: u32) -> Region {
        Region::on_grid(1.0, x, 0, w, 1)
    }

    #[test]
    fn ends_are_exact_for_non_finite_values_and_nan_mask_keeps_input() {
        let a = Field::from_vec(
            FieldKind::Height,
            r(0, 3),
            1,
            &[f32::INFINITY, 2.0, f32::NAN],
        )
        .unwrap();
        let o = Field::from_vec(FieldKind::Height, r(0, 3), 1, &[5.0, f32::NAN, 7.0]).unwrap();
        let m = Field::from_vec(FieldKind::Mask, r(0, 3), 1, &[1.0, f32::NAN, 1.0]).unwrap();
        let b = blend(&a, &o, Some(&m), 1.0).unwrap();
        assert_eq!(b.data()[0], 5.0);
        assert_eq!(b.data()[1], 2.0);
        assert_eq!(b.data()[2], 7.0);
        let z = blend(&a, &o, None, 0.0).unwrap();
        assert_eq!(z.data()[1], 2.0);
    }

    #[test]
    fn strength_param() {
        assert_eq!(strength(&Params::new()), 1.0);
        let p = Params::new().with(STRENGTH_PARAM, ParamValue::Float(0.25));
        assert_eq!(strength(&p), 0.25);
        let p = Params::new().with(STRENGTH_PARAM, ParamValue::Float(7.0));
        assert_eq!(strength(&p), 1.0);
        let p = Params::new().with(STRENGTH_PARAM, ParamValue::Int(0));
        assert_eq!(strength(&p), 0.0);
        let p = Params::new().with(STRENGTH_PARAM, ParamValue::Bool(true));
        assert_eq!(strength(&p), 1.0);
        assert!(is_identity(false, 1.0));
        assert!(!is_identity(true, 1.0));
        assert!(!is_identity(false, 0.5));
    }

    #[test]
    fn lerp_by_mask_with_exact_ends() {
        let a = Field::from_fn(FieldKind::Height, r(0, 4), |x, _, _| 10.0 + x as f32);
        let b = Field::filled(FieldKind::Height, r(0, 4), 0.3);
        let m = Field::from_vec(FieldKind::Mask, r(0, 4), 1, &[0.0, 0.5, 1.0, 2.0]).unwrap();
        let o = blend(&a, &b, Some(&m), 1.0).unwrap();
        assert_eq!(o.data()[0], 10.0);
        assert_eq!(o.data()[1], 0.5 * 11.0 + 0.5 * 0.3);
        assert_eq!(o.data()[2], 0.3);
        assert_eq!(o.data()[3], 0.3); // mask clamped
        let o = blend(&a, &b, None, 0.0).unwrap();
        assert!(o.bits_eq(&a));
        let o = blend(&a, &b, None, 1.0).unwrap();
        assert!(o.bits_eq(&b));
    }

    #[test]
    fn crops_padded_inputs_and_checks_channels() {
        let a = Field::from_fn(FieldKind::Height, r(-2, 8), |x, _, _| x as f32);
        let b = Field::filled(FieldKind::Height, r(0, 4), 100.0);
        let m = Field::filled(FieldKind::Mask, r(-1, 6), 0.0);
        let o = blend(&a, &b, Some(&m), 1.0).unwrap();
        assert_eq!(o.region, r(0, 4));
        assert_eq!(o.data(), &[2.0, 3.0, 4.0, 5.0]);
        let c = Field::new(FieldKind::Color, r(0, 4));
        assert!(blend(&c, &b, None, 1.0).is_err());
        let small = Field::new(FieldKind::Height, r(1, 2));
        assert!(blend(&small, &b, None, 1.0).is_err());
    }

    #[test]
    fn colour_uses_one_mask_value_per_pixel() {
        let a = Field::filled(FieldKind::Color, r(0, 2), 0.0);
        let b = Field::filled(FieldKind::Color, r(0, 2), 1.0);
        let m = Field::from_vec(FieldKind::Mask, r(0, 2), 1, &[0.0, 1.0]).unwrap();
        let o = blend(&a, &b, Some(&m), 1.0).unwrap();
        assert_eq!(o.data(), &[0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
    }
}
