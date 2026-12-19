//! Small helpers shared by the weather nodes: parameter builders, input access and resampling
//! of optional inputs onto the simulation grid. (Packs do not depend on each other, so these
//! few helpers are this pack's own copy.)

use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::ops::fmath;
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;
use terrane_core::spec::framework::SIM_RES;

/// Relative tolerance for "the same pixel size".
pub const PX_EPS: f64 = 1e-9;

/// A float spec with a unit, a hard range `min..max` and a soft (slider and random) range.
pub const fn float_unit(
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

/// A float spec in metres.
pub const fn metres(
    id: &'static str,
    label: &'static str,
    range: (f64, f64),
    soft: (f64, f64),
    default: f64,
) -> ParamSpec {
    float_unit(id, label, range, soft, default, Unit::Metres)
}

/// A plain 0..1 amount.
pub const fn amount(id: &'static str, label: &'static str, default: f64) -> ParamSpec {
    float_unit(id, label, (0.0, 1.0), (0.0, 1.0), default, Unit::None)
}

/// An angle spec in degrees.
pub const fn angle(id: &'static str, label: &'static str, default: f64) -> ParamSpec {
    ParamSpec::new(id, label, ParamKind::Angle { default })
}

/// The `sim_res` parameter every Global node of the pack declares (0 = the build setting).
pub const fn sim_res_param() -> ParamSpec {
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: 8192,
            default: 0,
        },
    )
    .group("Simulation")
    .help("Pixels across the world for the large-scale solve. 0 uses the build setting.")
}

/// The "Height guide" parameter of the joint bilateral upsampling.
pub const fn guide_param() -> ParamSpec {
    metres("guide", "Height guide", (0.1, 1000.0), (1.0, 100.0), 15.0)
        .group("Simulation")
        .help(
            "Height difference that keeps detail apart when the result is made finer. Smaller \
         values follow ridges and valleys of the fine terrain more closely.",
        )
}

/// The field of a required input, or `MissingInput`.
pub fn input<'a>(ctx: &'a EvalCtx, id: &str) -> Result<&'a Field, NodeError> {
    ctx.field(id)
        .ok_or_else(|| NodeError::MissingInput(id.to_string()))
}

/// True when `a` and `b` are the same pixel size.
#[inline]
pub fn same_px(a: f64, b: f64) -> bool {
    (a - b).abs() <= PX_EPS * a.abs().max(b.abs())
}

/// `tan` of an angle in degrees, clamped to 0..89 degrees.
pub fn tan_deg(deg: f64) -> f32 {
    fmath::tan64(fmath::to_radians64(deg.clamp(0.0, 89.0))) as f32
}

/// `f` brought onto `r`, all channels: an exact copy on the same grid (edges clamped), an
/// area average when coarser, bilinear when finer. Every pixel depends only on its world
/// position, so tiles get the same bits.
pub fn onto(f: &Field, r: Region) -> Field {
    let filter = if same_px(f.region.px, r.px) {
        Filter::Nearest
    } else if r.px > f.region.px {
        Filter::Area
    } else {
        Filter::Bilinear
    };
    resample(f, r, filter)
}

/// An optional 0..1 mask input on `r`, or `None` when it is not connected. Non-finite values
/// count as 0.
pub fn mask_on(f: Option<&Field>, r: Region) -> Option<Vec<f32>> {
    f.map(|f| {
        onto(f, r)
            .data()
            .iter()
            .step_by(f.channels.max(1) as usize)
            .map(|v| {
                if v.is_finite() {
                    v.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
            .collect()
    })
}

/// Channel 0 of `f` with non-finite values replaced by 0.
pub fn finite_copy(f: &Field) -> Vec<f32> {
    f.data()
        .iter()
        .step_by(f.channels.max(1) as usize)
        .map(|v| if v.is_finite() { *v } else { 0.0 })
        .collect()
}

/// A colour field on `r` as RGBA values (non-finite values count as 0, alpha 1 when the input
/// has fewer than four channels).
pub fn rgba_on(f: &Field, r: Region) -> Vec<[f32; 4]> {
    let g = onto(f, r);
    let ch = g.channels.max(1) as usize;
    g.data()
        .chunks_exact(ch)
        .map(|px| {
            let get = |c: usize, d: f32| {
                px.get(c)
                    .copied()
                    .filter(|v| v.is_finite())
                    .unwrap_or(if c < ch { 0.0 } else { d })
            };
            [get(0, 0.0), get(1, 0.0), get(2, 0.0), get(3, 1.0)]
        })
        .collect()
}

/// Channel 0 of `f` on exactly `r` (the input covers `r`, normally with the same grid). An
/// input on another grid is resampled.
pub fn values_on(f: &Field, r: Region) -> Vec<f32> {
    if same_px(f.region.px, r.px)
        && f.region.contains_region(&r)
        && f.channels == 1
        && let Ok(c) = f.crop(&r)
    {
        return c.data().to_vec();
    }
    onto(f, r)
        .data()
        .iter()
        .step_by(f.channels.max(1) as usize)
        .copied()
        .collect()
}

/// A one-channel field of `kind` on `r` from values.
pub fn field_of(kind: FieldKind, r: Region, v: Vec<f32>) -> Result<Field, NodeError> {
    Field::from_vec(kind, r, 1, &v)
}

/// Linear RGB of an sRGB colour given as 0..255 values (alpha 1).
pub fn srgb8(r: u8, g: u8, b: u8) -> [f32; 4] {
    let f = |c: u8| {
        let c = c as f64 / 255.0;
        let l = if c <= 0.04045 {
            c / 12.92
        } else {
            fmath::powf64((c + 0.055) / 1.055, 2.4)
        };
        l as f32
    };
    [f(r), f(g), f(b), 1.0]
}

/// Linear blend of the RGB of `a` towards `b` by `t` (alpha of `a` kept).
#[inline]
pub fn mix_rgb(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builders_and_helpers() {
        assert_eq!(sim_res_param().id, SIM_RES);
        assert!(!guide_param().help.is_empty());
        assert!(matches!(
            amount("a", "A", 0.5).kind,
            ParamKind::Float { .. }
        ));
        assert!(matches!(angle("t", "T", 3.0).kind, ParamKind::Angle { .. }));
        assert!((tan_deg(45.0) - 1.0).abs() < 1e-6);
        assert!(tan_deg(120.0).is_finite());
        assert!(same_px(2.0, 2.0) && !same_px(2.0, 2.001));
        let w = srgb8(255, 255, 255);
        assert!((w[0] - 1.0).abs() < 1e-6);
        assert_eq!(srgb8(0, 0, 0)[2], 0.0);
        assert!((srgb8(128, 128, 128)[1] - 0.2158).abs() < 1e-3);
        let m = mix_rgb([0.0, 0.0, 0.0, 0.5], [1.0, 1.0, 1.0, 1.0], 0.25);
        assert_eq!(m, [0.25, 0.25, 0.25, 0.5]);
    }

    #[test]
    fn resampling_helpers() {
        let r = Region::on_grid(2.0, 3, -1, 6, 5);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + 10 * y) as f32);
        assert_eq!(values_on(&f, r), f.data().to_vec());
        let sub = Region::on_grid(2.0, 4, 0, 2, 2);
        assert_eq!(values_on(&f, sub), vec![11.0, 12.0, 21.0, 22.0]);
        let m = mask_on(Some(&f), r).unwrap();
        assert!(m.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(mask_on(None, r).is_none());
        let n = Field::filled(FieldKind::Height, r, f32::NAN);
        assert!(finite_copy(&n).iter().all(|v| *v == 0.0));
        let c = Field::with_channels(FieldKind::Color, r, 4);
        let px = rgba_on(&c, r);
        assert_eq!(px.len(), 30);
        let one = rgba_on(&f, r);
        assert_eq!(one[0][3], 1.0);
        assert_eq!(
            field_of(FieldKind::Mask, r, vec![0.0; 30]).unwrap().region,
            r
        );
    }
}
