//! Helpers shared by the render nodes: parameter specs, the sun settings, inputs and small field
//! conversions.
//!
//! Packs never depend on each other, so the sun settings repeat the ones of the datamaps pack
//! (same ids, ranges and meaning; plan 3.16 and 3.20).

use std::borrow::Cow;
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::{par, resample};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_light::sun_pos::{SunDir, sun_position};
use terrane_light::sun_sweep::SUN_DISC_RADIUS_DEG;

/// A float spec with a unit, a hard range `min..max`, a soft (slider and random) range and a
/// default.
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

/// The input field `id` (`MissingInput` when it is not connected).
pub fn input<'a>(ctx: &'a EvalCtx, id: &str) -> Result<&'a Field, NodeError> {
    ctx.field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))
}

/// `f` on exactly `r` (borrowed when it already is, else cropped).
pub fn on_region<'a>(f: &'a Field, r: &Region) -> Result<Cow<'a, Field>, NodeError> {
    if f.region == *r {
        Ok(Cow::Borrowed(f))
    } else {
        f.crop(r).map(Cow::Owned)
    }
}

/// Channel 0 of a field as a single-channel field (borrowed when it has one channel).
pub fn channel0(f: &Field) -> Cow<'_, Field> {
    if f.channels == 1 {
        return Cow::Borrowed(f);
    }
    let c = f.channels as usize;
    let mut o = Field::new(FieldKind::Scalar, f.region).with_unit(f.unit);
    for (d, s) in o.data_mut().iter_mut().zip(f.data().chunks_exact(c)) {
        *d = s[0];
    }
    Cow::Owned(o)
}

/// Sets channel 3 (alpha) of a Color field to 1.
pub fn opaque(mut f: Field) -> Field {
    if f.channels == 4 {
        par::for_rows_mut(&mut f, |_, band| {
            for px in band.chunks_exact_mut(4) {
                px[3] = 1.0;
            }
        });
    }
    f
}

/// A Color field (alpha 1) from three channels of `src` mapped by `f`.
pub fn color_from3(src: &Field, f: impl Fn([f32; 3]) -> [f32; 3] + Sync) -> Field {
    let mut o = Field::new(FieldKind::Color, src.region);
    let c = src.channels as usize;
    let w = src.region.w as usize;
    let data = src.data();
    par::for_rows_mut(&mut o, |rows, band| {
        let start = rows.start as usize * w;
        for (k, px) in band.chunks_exact_mut(4).enumerate() {
            let i = (start + k) * c;
            let v = f([data[i], data[i + 1.min(c - 1)], data[i + 2.min(c - 1)]]);
            px[..3].copy_from_slice(&v);
            px[3] = 1.0;
        }
    });
    o
}

// ---------------------------------------------------------------------------------------------
// Sun settings (the same as Sun Shadow's, plan 3.16)
// ---------------------------------------------------------------------------------------------

/// Options of "Sun From".
pub const SUN_FROM: &[(&str, &str)] = &[("direction", "Direction"), ("time", "Time of Day")];
const BY_DIRECTION: Cond = Cond::Is {
    param: "sun_from",
    value: CondValue::Enum("direction"),
};
const BY_TIME: Cond = Cond::Is {
    param: "sun_from",
    value: CondValue::Enum("time"),
};

/// Group of the sun params in the inspector.
pub const SUN_GROUP: &str = "Sun";

/// The sun params of the render nodes, in order (ids as in Sun Shadow).
pub const SUN_PARAMS: [ParamSpec; 7] = [
    ParamSpec::new(
        "sun_from",
        "Sun From",
        ParamKind::Enum {
            options: SUN_FROM,
            default: "direction",
        },
    )
    .ui(UiHint::Segmented)
    .group(SUN_GROUP)
    .help("Set the sun by its direction, or by place, day and time."),
    ParamSpec::new("azimuth", "Azimuth", ParamKind::Angle { default: 300.0 })
        .visible_when(BY_DIRECTION)
        .group(SUN_GROUP)
        .help("Compass direction of the sun in degrees: 0 north, 90 east, 180 south, 270 west.")
        .mutation(0.5),
    number(
        "elevation",
        "Elevation",
        (-10.0, 90.0),
        (3.0, 80.0),
        30.0,
        Unit::Degrees,
    )
    .visible_when(BY_DIRECTION)
    .group(SUN_GROUP)
    .help("Height of the sun above the horizon in degrees. Low suns cast long shadows."),
    number(
        "latitude",
        "Latitude",
        (-90.0, 90.0),
        (-70.0, 70.0),
        45.0,
        Unit::Degrees,
    )
    .visible_when(BY_TIME)
    .group(SUN_GROUP)
    .help("Latitude of the place in degrees. North is positive."),
    ParamSpec::new(
        "day",
        "Day of Year",
        ParamKind::Int {
            min: 1,
            max: 365,
            default: 172,
        },
    )
    .visible_when(BY_TIME)
    .group(SUN_GROUP)
    .help("Day of the year, 1 is 1 January. 172 is near midsummer in the north."),
    number("hour", "Time", (0.0, 24.0), (5.0, 19.0), 15.0, Unit::None)
        .visible_when(BY_TIME)
        .group(SUN_GROUP)
        .help("Local solar time in hours. 12 is noon, when the sun is highest."),
    number(
        "softness",
        "Softness",
        (0.0, 5.0),
        (0.0, 2.0),
        SUN_DISC_RADIUS_DEG,
        Unit::Degrees,
    )
    .group(SUN_GROUP)
    .help(
        "Size of the sun in degrees. Larger values give softer shadow edges. 0 gives hard edges.",
    ),
];

/// The sun direction of the sun params.
pub fn sun_of(p: &Params) -> Result<SunDir, NodeError> {
    match p.choice("sun_from")? {
        "direction" => Ok(SunDir::new(p.angle_deg("azimuth")?, p.float("elevation")?)),
        "time" => Ok(sun_position(
            p.float("latitude")?,
            p.int("day")? as f64,
            p.float("hour")?,
        )),
        o => Err(NodeError::bad_param("sun_from", format!("unknown `{o}`"))),
    }
}

/// The coarse context field on a lattice whose pixel size is a whole multiple of `fine_px`
/// (the horizon scan needs one): the field itself when it already is, else resampled (smooth)
/// onto the next coarser whole multiple. The result depends only on the context field and
/// `fine_px`, so every tile gets the same.
pub fn coarse_on_lattice(coarse: &Field, fine_px: f64) -> Result<Cow<'_, Field>, NodeError> {
    let cp = coarse.region.px;
    if !(fine_px > 0.0 && cp > 0.0 && fine_px.is_finite() && cp.is_finite()) {
        return Err(NodeError::Contract("coarse field: bad pixel size".into()));
    }
    let ratio = cp / fine_px;
    let f = ratio.round();
    if f >= 1.0 && (ratio - f).abs() < 1e-9 * f {
        return Ok(Cow::Borrowed(coarse));
    }
    let k = (ratio - 1e-9).ceil().max(1.0);
    let npx = fine_px * k;
    let rect = coarse.region.rect();
    let x0 = (rect.min.x / npx).floor() as i64;
    let y0 = (rect.min.y / npx).floor() as i64;
    let x1 = (rect.max.x / npx).ceil() as i64;
    let y1 = (rect.max.y / npx).ceil() as i64;
    let w = (x1 - x0).max(1) as u32;
    let h = (y1 - y0).max(1) as u32;
    let dst = Region::on_grid(npx, x0, y0, w, h);
    let src = channel0(coarse);
    Ok(Cow::Owned(resample::resample_smooth(&src, dst)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::spec::NodeSpec;

    #[test]
    fn field_helpers() {
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let mut col = Field::with_channels(FieldKind::Color, r, 4);
        col.set(3, 1, 0, 7.0);
        assert_eq!(channel0(&col).get(3, 1, 0), Some(7.0));
        let o = opaque(col.clone());
        assert_eq!(o.get(2, 0, 3), Some(1.0));
        let c3 = color_from3(&col, |v| [v[0] + 1.0, v[1], v[2]]);
        assert_eq!(c3.get(3, 1, 0), Some(8.0));
        assert_eq!(c3.get(0, 0, 3), Some(1.0));
        let grey = Field::filled(FieldKind::Mask, r, 0.5);
        let g3 = color_from3(&grey, |v| v);
        assert_eq!(g3.get(1, 1, 2), Some(0.5));
        let sub = Region::on_grid(1.0, 1, 0, 2, 2);
        assert_eq!(on_region(&col, &sub).unwrap().region, sub);
        assert!(matches!(on_region(&col, &r).unwrap(), Cow::Borrowed(_)));
    }

    #[test]
    fn sun_from_both_modes() {
        let spec_params: &'static [ParamSpec] = &SUN_PARAMS;
        let p = Params::normalize(spec_params, &Params::new()).unwrap();
        let s = sun_of(&p).unwrap();
        assert_eq!((s.azimuth_deg, s.elevation_deg), (300.0, 30.0));
        let p = p
            .with("sun_from", ParamValue::Enum("time".into()))
            .with("hour", ParamValue::Float(12.0));
        let s = sun_of(&p).unwrap();
        assert!((s.azimuth_deg - 180.0).abs() < 1.0, "{s:?}");
        let bad = p.with("sun_from", ParamValue::Enum("x".into()));
        assert!(sun_of(&bad).is_err());
    }

    #[test]
    fn coarse_lattice() {
        let c = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(8.0, 0, 0, 16, 16),
            |x, _, _| x as f32,
        );
        assert!(matches!(
            coarse_on_lattice(&c, 4.0).unwrap(),
            Cow::Borrowed(_)
        ));
        let r = coarse_on_lattice(&c, 3.0).unwrap();
        assert_eq!(r.region.px, 9.0);
        assert!(coarse_on_lattice(&c, 0.0).is_err());
    }

    #[test]
    fn missing_input_reports() {
        static S: NodeSpec = NodeSpec::new("render.t", "T", "render");
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let mut b = MemBackend::new(&S, r);
        let ctx = EvalCtx::new(&mut b);
        assert!(matches!(input(&ctx, "x"), Err(NodeError::MissingInput(_))));
    }
}
