//! Helpers shared by the nodes of the datamaps pack: parameter specs, inputs, the smoothed
//! surface the slope and curvature maps read, the sun settings and the halos of the far-field
//! nodes.

use std::borrow::Cow;
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::{blur, fmath, gradient, par, resample};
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

/// The "Scale" spec of the slope, curvature and soil maps: the ground is smoothed over this
/// distance (Gaussian sigma in metres) before it is measured.
pub const fn scale_param(default: f64) -> ParamSpec {
    number(
        "scale",
        "Scale",
        (0.0, 5000.0),
        (0.0, 500.0),
        default,
        Unit::Metres,
    )
    .help("Smooths the ground over this distance first, in metres, so only features of about this size count. 0 uses every pixel.")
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

/// A one-channel field of `kind` on `a.region`: `out[i] = f(a[i])`, rows through `ops::par`.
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

/// `0` for NaN, else `x` clamped to `0..=1`.
#[inline]
pub fn unit01(x: f32) -> f32 {
    if x.is_nan() { 0.0 } else { x.clamp(0.0, 1.0) }
}

/// Slope in degrees of a rise over run.
#[inline]
pub fn slope_deg(ratio: f32) -> f32 {
    fmath::atan(ratio) * (180.0 / core::f32::consts::PI)
}

/// Halo in pixels of the smoothed surface at Gaussian sigma `sigma_m`: the blur's halo plus the
/// one pixel of the 3 x 3 operators of `ops::gradient`.
pub fn surface_halo_px(sigma_m: f64, px: f64) -> u32 {
    let b = if sigma_m > 0.0 {
        blur::halo_px(sigma_m, px)
    } else {
        0
    };
    b + gradient::HALO_PX
}

/// The height smoothed by a Gaussian of `sigma_m` metres on `out` grown by one pixel (the
/// region the 3 x 3 operators read). With `sigma_m = 0` it is the (cropped) input.
pub fn smoothed_surface(src: &Field, out: Region, sigma_m: f64) -> Result<Field, NodeError> {
    let src = channel0(src);
    let grown = out.expand_px(gradient::HALO_PX);
    if sigma_m > 0.0 {
        blur::gaussian(&src, grown, sigma_m)
    } else {
        Ok(on_region(&src, &grown)?.into_owned())
    }
}

// ---------------------------------------------------------------------------------------------
// Sun settings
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

/// The latitude spec (shared by Sun Shadow and Sun Exposure).
pub const fn latitude_param() -> ParamSpec {
    number(
        "latitude",
        "Latitude",
        (-90.0, 90.0),
        (-70.0, 70.0),
        45.0,
        Unit::Degrees,
    )
    .help("Latitude of the place in degrees. North is positive.")
}

/// The day-of-year spec (shared by Sun Shadow and Sun Exposure).
pub const fn day_param() -> ParamSpec {
    ParamSpec::new(
        "day",
        "Day of Year",
        ParamKind::Int {
            min: 1,
            max: 365,
            default: 172,
        },
    )
    .help("Day of the year, 1 is 1 January. 172 is near midsummer in the north.")
}

/// The "Softness" spec: the angular radius of the sun disc.
pub const fn softness_param() -> ParamSpec {
    number(
        "softness",
        "Softness",
        (0.0, 5.0),
        (0.0, 2.0),
        SUN_DISC_RADIUS_DEG,
        Unit::Degrees,
    )
    .help("Size of the sun in degrees. Larger values give softer shadow edges. 0 gives hard edges.")
}

/// The sun params of Sun Shadow, in order.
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
    .help("Set the sun by its direction, or by place, day and time."),
    ParamSpec::new("azimuth", "Azimuth", ParamKind::Angle { default: 300.0 })
        .visible_when(BY_DIRECTION)
        .help("Compass direction of the sun in degrees: 0 north, 90 east, 180 south, 270 west.")
        .mutation(0.5),
    number(
        "elevation",
        "Elevation",
        (-10.0, 90.0),
        (3.0, 80.0),
        25.0,
        Unit::Degrees,
    )
    .visible_when(BY_DIRECTION)
    .help("Height of the sun above the horizon in degrees. Low suns cast long shadows."),
    latitude_param().visible_when(BY_TIME),
    day_param().visible_when(BY_TIME),
    number("hour", "Time", (0.0, 24.0), (5.0, 19.0), 15.0, Unit::None)
        .visible_when(BY_TIME)
        .help("Local solar time in hours. 12 is noon, when the sun is highest."),
    softness_param(),
];

/// The sun direction of Sun Shadow's params.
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

/// How far the full-resolution shadow sweep looks up-sun, in metres, at most
/// (beyond it the coarse sweep of the context field takes over).
pub const SHADOW_REACH_M: f64 = 8192.0;

/// Halo in pixels of the shadow nodes: [`terrane_light::horizon::BUILD_HALO_PX`] pixels, at most
/// [`SHADOW_REACH_M`] metres (so a coarser grid needs fewer pixels and the evaluator's halo
/// fallback finds a level that fits its cap).
pub fn shadow_halo_px(px: f64) -> u32 {
    if !(px > 0.0 && px.is_finite()) {
        return 0;
    }
    let reach = (SHADOW_REACH_M / px).ceil();
    (terrane_light::horizon::BUILD_HALO_PX as f64)
        .min(reach)
        .max(8.0) as u32
}

/// `px * halo` for `halo_m` (exact in f64, so the evaluator's ceil gives `halo` back).
pub fn halo_m_of(halo_px: u32, px: f64) -> f64 {
    halo_px as f64 * px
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
    fn specs_and_helpers() {
        let s = number("a", "A", (0.0, 90.0), (0.0, 45.0), 30.0, Unit::Degrees);
        assert!(matches!(
            s.kind,
            ParamKind::Float {
                unit: Unit::Degrees,
                default: 30.0,
                ..
            }
        ));
        assert_eq!(unit01(f32::NAN), 0.0);
        assert_eq!(unit01(2.0), 1.0);
        assert!((slope_deg(1.0) - 45.0).abs() < 1e-4);
        let r = Region::on_grid(1.0, 0, 0, 4, 2);
        let mut col = Field::with_channels(FieldKind::Color, r, 4);
        col.set(3, 1, 0, 7.0);
        assert_eq!(channel0(&col).get(3, 1, 0), Some(7.0));
        let m = map1(FieldKind::Mask, Unit::None, &channel0(&col), |v| v + 1.0);
        assert_eq!(m.get(3, 1, 0), Some(8.0));
        assert_eq!(m.get(0, 0, 0), Some(1.0));
    }

    #[test]
    fn surface_halo_and_smoothing() {
        assert_eq!(surface_halo_px(0.0, 4.0), 1);
        assert_eq!(surface_halo_px(8.0, 4.0), blur::halo_px(8.0, 4.0) + 1);
        let out = Region::on_grid(2.0, -3, 4, 10, 6);
        let h = surface_halo_px(5.0, 2.0);
        let src = Field::from_fn(FieldKind::Height, out.expand_px(h), |x, y, _| {
            (x * 3 + y) as f32
        });
        let s = smoothed_surface(&src, out, 5.0).unwrap();
        assert_eq!(s.region, out.expand_px(1));
        // A plane stays a plane under the blur (away from clamped edges, which are not read).
        let a = s.get(3, 3, 0).unwrap() - s.get(2, 3, 0).unwrap();
        assert!((a - 3.0).abs() < 1e-3, "{a}");
        let s0 = smoothed_surface(&src, out, 0.0).unwrap();
        assert_eq!(s0.region, out.expand_px(1));
    }

    #[test]
    fn sun_from_both_modes() {
        let spec_params: &'static [ParamSpec] = &SUN_PARAMS;
        let p = Params::normalize(spec_params, &Params::new()).unwrap();
        let s = sun_of(&p).unwrap();
        assert_eq!((s.azimuth_deg, s.elevation_deg), (300.0, 25.0));
        let p = p
            .with("sun_from", ParamValue::Enum("time".into()))
            .with("hour", ParamValue::Float(12.0));
        let s = sun_of(&p).unwrap();
        // Solar noon at 45 N in June: the sun is due south, high up.
        assert!((s.azimuth_deg - 180.0).abs() < 1.0, "{s:?}");
        assert!(s.elevation_deg > 60.0 && s.elevation_deg < 70.0, "{s:?}");
        let bad = p.with("sun_from", ParamValue::Enum("x".into()));
        assert!(sun_of(&bad).is_err());
    }

    #[test]
    fn shadow_halo_shrinks_on_coarse_grids() {
        assert_eq!(shadow_halo_px(4.0), 256);
        assert_eq!(shadow_halo_px(64.0), 128);
        assert_eq!(shadow_halo_px(1024.0), 8);
        assert_eq!(shadow_halo_px(0.0), 0);
        assert_eq!(halo_m_of(3, 2.5), 7.5);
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
        assert!(matches!(
            coarse_on_lattice(&c, 8.0).unwrap(),
            Cow::Borrowed(_)
        ));
        let r = coarse_on_lattice(&c, 3.0).unwrap();
        assert_eq!(r.region.px, 9.0);
        assert!(r.region.rect().min.x <= 0.0 && r.region.rect().max.x >= 128.0);
        assert!(coarse_on_lattice(&c, 0.0).is_err());
    }

    #[test]
    fn missing_input_reports() {
        static S: NodeSpec = NodeSpec::new("datamaps.t", "T", "datamaps");
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let mut b = MemBackend::new(&S, r);
        let ctx = EvalCtx::new(&mut b);
        assert!(matches!(input(&ctx, "x"), Err(NodeError::MissingInput(_))));
    }
}
