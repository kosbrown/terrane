//! Small helpers shared by the nodes of the basic pack.

use std::borrow::Cow;
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::par;
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;

/// A float spec in metres with a hard range `min..max`, a soft (slider and random) range
/// `soft_min..soft_max` and a default.
pub const fn metres(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit: Unit::Metres,
            log: false,
        },
    )
}

/// A float spec with a unit, a hard range and a soft range.
pub const fn number(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

/// The field of input `id` on exactly `r`: the input itself when it already lies on `r`, else
/// its crop. `MissingInput` when the input is not connected.
pub fn input_on<'a>(ctx: &'a EvalCtx, id: &str, r: &Region) -> Result<Cow<'a, Field>, NodeError> {
    let f = ctx
        .field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))?;
    on_region(f, r)
}

/// An optional input on exactly `r` (`None` when not connected).
pub fn opt_input_on<'a>(
    ctx: &'a EvalCtx,
    id: &str,
    r: &Region,
) -> Result<Option<Cow<'a, Field>>, NodeError> {
    match ctx.field(id) {
        Some(f) => on_region(f, r).map(Some),
        None => Ok(None),
    }
}

/// `f` on exactly `r` (borrowed when it already is, else cropped).
pub fn on_region<'a>(f: &'a Field, r: &Region) -> Result<Cow<'a, Field>, NodeError> {
    if f.region == *r {
        Ok(Cow::Borrowed(f))
    } else {
        f.crop(r).map(Cow::Owned)
    }
}

/// Channel 0 of a field as a single-channel view: the field itself when it has one channel,
/// else a copy of channel 0.
pub fn channel0(f: &Field) -> Cow<'_, Field> {
    if f.channels == 1 {
        return Cow::Borrowed(f);
    }
    let c = f.channels as usize;
    let mut o = Field::new(f.kind_single(), f.region).with_unit(f.unit);
    for (d, s) in o.data_mut().iter_mut().zip(f.data().chunks_exact(c)) {
        *d = s[0];
    }
    Cow::Owned(o)
}

/// Kind helper: the one-channel kind of a field (Vector2 and Color become Scalar).
trait KindSingle {
    fn kind_single(&self) -> FieldKind;
}

impl KindSingle for Field {
    fn kind_single(&self) -> FieldKind {
        match self.kind {
            FieldKind::Height | FieldKind::Mask | FieldKind::Scalar => self.kind,
            _ => FieldKind::Scalar,
        }
    }
}

/// A one-channel field of `kind` on `a.region`: `out[i] = f(a[i])`, rows through `ops::par`.
/// `a` must have one channel.
pub fn map1(kind: FieldKind, unit: Unit, a: &Field, f: impl Fn(f32) -> f32 + Sync) -> Field {
    let mut o = Field::new(kind, a.region).with_unit(unit);
    let w = a.region.w as usize;
    let src = a.data();
    par::for_rows_mut(&mut o, |rows, band| {
        let start = rows.start as usize * w;
        let n = band.len();
        for (d, &x) in band.iter_mut().zip(&src[start..start + n]) {
            *d = f(x);
        }
    });
    o
}

/// A one-channel field of `kind`: `out[i] = f(a[i], b[i])`. `a` and `b` have one channel and
/// the same region (else a Contract error).
pub fn map2(
    kind: FieldKind,
    unit: Unit,
    a: &Field,
    b: &Field,
    f: impl Fn(f32, f32) -> f32 + Sync,
) -> Result<Field, NodeError> {
    same_shape("map2", a, b)?;
    let mut o = Field::new(kind, a.region).with_unit(unit);
    let w = a.region.w as usize;
    let (sa, sb) = (a.data(), b.data());
    par::for_rows_mut(&mut o, |rows, band| {
        let start = rows.start as usize * w;
        let n = band.len();
        for ((d, &x), &y) in band
            .iter_mut()
            .zip(&sa[start..start + n])
            .zip(&sb[start..start + n])
        {
            *d = f(x, y);
        }
    });
    Ok(o)
}

/// A one-channel field of `kind`: `out[i] = f(a[i], b[i], c[i])` (one channel each, one region).
pub fn map3(
    kind: FieldKind,
    unit: Unit,
    a: &Field,
    b: &Field,
    c: &Field,
    f: impl Fn(f32, f32, f32) -> f32 + Sync,
) -> Result<Field, NodeError> {
    same_shape("map3", a, b)?;
    same_shape("map3", a, c)?;
    let mut o = Field::new(kind, a.region).with_unit(unit);
    let w = a.region.w as usize;
    let (sa, sb, sc) = (a.data(), b.data(), c.data());
    par::for_rows_mut(&mut o, |rows, band| {
        let start = rows.start as usize * w;
        let n = band.len();
        for (((d, &x), &y), &z) in band
            .iter_mut()
            .zip(&sa[start..start + n])
            .zip(&sb[start..start + n])
            .zip(&sc[start..start + n])
        {
            *d = f(x, y, z);
        }
    });
    Ok(o)
}

fn same_shape(op: &str, a: &Field, b: &Field) -> Result<(), NodeError> {
    if a.region != b.region || a.channels != 1 || b.channels != 1 {
        return Err(NodeError::Contract(format!(
            "basic::{op}: inputs differ in region or are not single-channel"
        )));
    }
    Ok(())
}

/// Rec.709 luminance of linear RGB.
#[inline]
pub fn luminance(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// `0` for NaN, else `x` clamped to `0..=1`.
#[inline]
pub fn unit01(x: f32) -> f32 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::spec::NodeSpec;

    #[test]
    fn specs_carry_ranges_and_units() {
        let s = metres("r", "R", (0.0, 10.0), (2.0, 5.0), 3.0);
        assert!(matches!(
            s.kind,
            ParamKind::Float {
                min: 0.0,
                max: 10.0,
                soft_min: 2.0,
                soft_max: 5.0,
                default: 3.0,
                unit: Unit::Metres,
                ..
            }
        ));
        let d = number("a", "A", (0.0, 90.0), (0.0, 45.0), 30.0, Unit::Degrees);
        assert!(matches!(
            d.kind,
            ParamKind::Float {
                unit: Unit::Degrees,
                ..
            }
        ));
    }

    #[test]
    fn maps_apply_per_pixel() {
        let r = Region::on_grid(2.0, -3, 5, 37, 70);
        let a = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + 100 * y) as f32);
        let b = Field::filled(FieldKind::Height, r, 2.0);
        let c = Field::filled(FieldKind::Mask, r, 0.5);
        let m1 = map1(FieldKind::Height, Unit::Metres, &a, |v| v + 1.0);
        let m2 = map2(FieldKind::Height, Unit::Metres, &a, &b, |x, y| x * y).unwrap();
        let m3 = map3(FieldKind::Height, Unit::Metres, &a, &b, &c, |x, y, z| {
            x + y * z
        })
        .unwrap();
        for y in 0..r.h {
            for x in 0..r.w {
                let v = (x + 100 * y) as f32;
                assert_eq!(m1.get(x, y, 0), Some(v + 1.0));
                assert_eq!(m2.get(x, y, 0), Some(v * 2.0));
                assert_eq!(m3.get(x, y, 0), Some(v + 1.0));
            }
        }
        let other = Field::new(FieldKind::Height, Region::on_grid(2.0, 0, 0, 3, 3));
        assert!(map2(FieldKind::Height, Unit::Metres, &a, &other, |x, _| x).is_err());
        let wide = Field::with_channels(FieldKind::Color, r, 4);
        assert!(map3(FieldKind::Height, Unit::Metres, &a, &b, &wide, |x, _, _| x).is_err());
    }

    #[test]
    fn regions_crop_and_borrow() {
        let r = Region::on_grid(1.0, 0, 0, 10, 10);
        let f = Field::from_fn(FieldKind::Height, r.expand_px(2), |x, _, _| x as f32);
        let c = on_region(&f, &r).unwrap();
        assert!(matches!(c, Cow::Owned(_)));
        assert_eq!(c.region, r);
        assert_eq!(c.get(0, 0, 0), Some(2.0));
        let same = on_region(&f, &f.region).unwrap();
        assert!(matches!(same, Cow::Borrowed(_)));
    }

    #[test]
    fn channel0_and_helpers() {
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let mut col = Field::with_channels(FieldKind::Color, r, 4);
        col.set(3, 1, 0, 7.0);
        col.set(3, 1, 1, 9.0);
        let z = channel0(&col);
        assert_eq!((z.channels, z.kind), (1, FieldKind::Scalar));
        assert_eq!(z.get(3, 1, 0), Some(7.0));
        let h = Field::new(FieldKind::Height, r);
        assert!(matches!(channel0(&h), Cow::Borrowed(_)));
        assert_eq!(unit01(f32::NAN), 0.0);
        assert_eq!(unit01(2.0), 1.0);
        assert_eq!(unit01(-1.0), 0.0);
        assert!((luminance(1.0, 1.0, 1.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn inputs_report_missing() {
        static S: NodeSpec = NodeSpec::new("basic.t", "T", "basic");
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let mut b = MemBackend::new(&S, r);
        let ctx = EvalCtx::new(&mut b);
        assert!(matches!(
            input_on(&ctx, "x", &r),
            Err(NodeError::MissingInput(_))
        ));
        assert!(opt_input_on(&ctx, "x", &r).unwrap().is_none());
    }
}
