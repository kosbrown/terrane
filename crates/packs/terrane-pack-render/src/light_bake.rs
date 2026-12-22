//! `render.light_bake`: sun, sky and reflected light baked into colour maps (plan 3.20).
//!
//! The texture-space bake of terrane-light ([`terrane_light::bake::bake`], L2): for every pixel
//! the light a Lambert surface of the input colour reflects, `L = albedo / pi * E`, for three
//! kinds of irradiance `E`:
//!
//! - **direct**: the sun through the default atmosphere, times `max(0, n . s)` and the soft-shadow
//!   lit fraction of the sun sweep;
//! - **sky**: the sky table's cosine-weighted irradiance around the bent normal, times the sky
//!   visibility of the horizon scan (Landis 2002, ambient occlusion with bent normals);
//! - **bounce**: one or two diffuse bounces gathered by a second horizon march (Mayaux, GPU Zen
//!   2018; Jimenez et al. 2016).
//!
//! `combined = direct + sky + bounce`. Outputs `shadow` (lit fraction) and `ao` (sky visibility)
//! are masks; `normal` is the Horn surface normal encoded as a colour `0.5 + 0.5 n` (x east,
//! y north, z up), the usual normal-map encoding. Not path tracing.
//!
//! **Far field.** As Occlusion and Sun Shadow: the full-resolution march stays inside the halo of
//! [`crate::light::LightSettings::halo_px`], farther steps read the coarse world field
//! (`context_inputs = ["height"]`). A tile equals the direct result at the same context
//! resolution (rule 3b, bound 4/255).
//!
//! **Versions.** `impl_version` is raised on any change of the result (GP8 may attach a GPU
//! kernel to this type id in the end phase; parameter and output ids stay as they are).

use std::borrow::Cow;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, FAR_FIELD_TILE_TOL, Node};
use terrane_core::params::{ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_light::bake::{BakeInputs, BakeOutput, bake};
use terrane_light::horizon::CoarseHeights;
use terrane_light::sun_sweep::CoarseShadow;

use crate::common::{
    SUN_PARAMS, channel0, coarse_on_lattice, color_from3, input, number, on_region, opaque,
};
use crate::light::{LIGHT_GROUP, LIGHT_PARAMS, LightSettings};

static PARAMS: &[ParamSpec] = &[
    SUN_PARAMS[0],
    SUN_PARAMS[1],
    SUN_PARAMS[2],
    SUN_PARAMS[3],
    SUN_PARAMS[4],
    SUN_PARAMS[5],
    SUN_PARAMS[6],
    LIGHT_PARAMS[0],
    LIGHT_PARAMS[1],
    LIGHT_PARAMS[2],
    number(
        "brightness",
        "Brightness",
        (0.0, 16.0),
        (0.25, 4.0),
        1.0,
        Unit::None,
    )
    .group(LIGHT_GROUP)
    .help("Multiplies all light. At 1 a white surface facing a high sun is about 1."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Bakes the light of the sun and the sky into colour maps: direct sunlight with soft shadows, light from the open sky, and light reflected between slopes. Combined is the sum. Use it as a lit texture or to check the look of a terrain.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
    ],
    outputs: &[
        OutputSpec::new("combined", "Combined", PortKind::Color),
        OutputSpec::new("direct", "Direct", PortKind::Color),
        OutputSpec::new("sky", "Sky", PortKind::Color),
        OutputSpec::new("bounce", "Bounce", PortKind::Color),
        OutputSpec::new("shadow", "Shadow", PortKind::Mask),
        OutputSpec::new("ao", "Occlusion", PortKind::Mask),
        OutputSpec::new("normal", "Normal", PortKind::Color),
    ],
    locality: Locality::Halo,
    primary: Some(("color", "combined")),
    context_inputs: &["height"],
    cost: NodeCost {
        ns_per_px: 9000.0,
        mem_layers: 24,
    },
    impl_version: 1,
    ..NodeSpec::new("render.light_bake", "Light Bake", "render")
};

/// Conformance size (as the far-field nodes of datamaps: the scans are slow).
pub const TEST_SIZE: u32 = 256;

/// Rule 4 bound (RMS of the range, 128 against 256 box-filtered). Shadow edges and horizon
/// heights move by a pixel when the grid halves (Sun Shadow: 10 %, Occlusion: 5 %); the bake sums
/// both, so the bound is that of Sun Shadow (see the handoff note for the measured value).
pub const COHERENCE_RMS: f32 = 0.10;

/// The settings of one Light Bake evaluation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub light: LightSettings,
    pub brightness: f32,
}

impl Settings {
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        Ok(Settings {
            light: LightSettings::read(p)?,
            brightness: p.float32("brightness")?,
        })
    }
}

/// The Light Bake node.
pub struct LightBake;

impl Node for LightBake {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        let Ok(s) = Settings::read(p) else {
            return 0.0;
        };
        let halo = match input {
            "color" => s.light.bounce_halo_px(px),
            _ => s.light.halo_px(px),
        };
        halo as f64 * px
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = Settings::read(ctx.p())?;
        let bs = s
            .light
            .bake_settings(ctx.quality(), r.px, Some(s.light.halo_px(r.px)))?;
        let light = s.light.sky_light(s.brightness);
        let coarse = match ctx.coarse("height") {
            Some(c) => Some(coarse_light(c, r.px, &s.light, ctx)?),
            None => None,
        };
        ctx.cancelled()?;
        let height = channel0(input(ctx, "height")?);
        let albedo = albedo_input(ctx, r.expand_px(s.light.bounce_halo_px(r.px)))?;
        let cancel = ctx.cancel_handle();
        let out = bake(
            &BakeInputs {
                height: &height,
                albedo: albedo.as_deref(),
                coarse_heights: coarse.as_ref().map(|c| &c.0),
                coarse_shadow: coarse.as_ref().map(|c| &c.1),
                light: &light,
            },
            r,
            &bs,
            cancel.as_deref(),
        )?;
        ctx.cancelled()?;
        set_outputs(ctx, out);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            size: TEST_SIZE,
            far_field: true,
            coherence_rms: Some(COHERENCE_RMS),
            tile_tol: FAR_FIELD_TILE_TOL,
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

/// The coarse heights and the coarse sun sweep of the context field (on a lattice of the fine
/// pixel size).
fn coarse_light(
    c: &Field,
    px: f64,
    s: &LightSettings,
    ctx: &EvalCtx,
) -> Result<(CoarseHeights, CoarseShadow), NodeError> {
    let heights = CoarseHeights::new(coarse_on_lattice(c, px)?.as_ref())?;
    let cancel = ctx.cancel_handle();
    let shadow =
        CoarseShadow::compute(heights.heights(), s.sun, s.softness_deg, cancel.as_deref())?;
    Ok((heights, shadow))
}

/// The colour input on `needed` (the output plus the bounce reach), if connected.
fn albedo_input<'a>(
    ctx: &'a EvalCtx,
    needed: terrane_core::region::Region,
) -> Result<Option<Cow<'a, Field>>, NodeError> {
    match ctx.field("color") {
        Some(f) => Ok(Some(on_region(f, &needed)?)),
        None => Ok(None),
    }
}

/// Writes the bake's passes to the node's outputs (colours opaque, the normal encoded).
fn set_outputs(ctx: &mut EvalCtx, out: BakeOutput) {
    let BakeOutput {
        combined,
        direct,
        sky,
        bounce,
        shadow,
        ao,
        normal,
    } = out;
    ctx.set("combined", opaque(combined));
    if ctx.wants("direct") {
        ctx.set("direct", opaque(direct));
    }
    if ctx.wants("sky") {
        ctx.set("sky", opaque(sky));
    }
    if ctx.wants("bounce") {
        ctx.set("bounce", opaque(bounce));
    }
    if ctx.wants("shadow") {
        ctx.set("shadow", as_mask(shadow));
    }
    if ctx.wants("ao") {
        ctx.set("ao", as_mask(ao));
    }
    if ctx.wants("normal") {
        ctx.set("normal", encode_normal(&normal));
    }
}

/// A one-channel field as a Mask clamped to 0 ... 1 (NaN becomes 0).
fn as_mask(f: Field) -> Field {
    let mut m = Field::new(FieldKind::Mask, f.region).with_unit(Unit::None);
    for (d, s) in m.data_mut().iter_mut().zip(f.data()) {
        *d = if s.is_nan() { 0.0 } else { s.clamp(0.0, 1.0) };
    }
    m
}

/// The unit normal (3 channels) as a normal-map colour `0.5 + 0.5 n`.
pub fn encode_normal(normal: &Field) -> Field {
    color_from3(normal, |n| n.map(|c| 0.5 + 0.5 * c))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::{MemBackend, Quality};
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn defaults() -> Params {
        Params::normalize(PARAMS, &Params::new()).unwrap()
    }

    fn run(p: &Params, h: Field, color: Option<Field>, r: Region) -> MemBackend {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .with_quality(Quality::Final)
            .input("height", h);
        if let Some(c) = color {
            b = b.input("color", c);
        }
        b.run(&LightBake).unwrap();
        b
    }

    fn out(b: &MemBackend, id: &str) -> Field {
        b.output_field(id).unwrap().as_ref().clone()
    }

    #[test]
    fn flat_ground_in_sun_has_direct_and_sky_light_only() {
        let px = 10.0;
        let r = Region::on_grid(px, 3, -7, 16, 12);
        let p = defaults().with("elevation", ParamValue::Float(30.0));
        let s = Settings::read(&p).unwrap();
        let h = Field::filled(FieldKind::Height, r.expand_px(s.light.halo_px(px)), 200.0);
        let b = run(&p, h, None, r);
        let (shadow, ao) = (out(&b, "shadow"), out(&b, "ao"));
        assert!(shadow.data().iter().all(|v| *v == 1.0));
        assert!(ao.data().iter().all(|v| *v == 1.0));
        let (d, sky, bounce) = (out(&b, "direct"), out(&b, "sky"), out(&b, "bounce"));
        let c = out(&b, "combined");
        let light = s.light.sky_light(1.0);
        let e = light.sun_irradiance();
        // direct = albedo / pi * E_sun * sin(30 deg) on flat open ground (default albedo 0.3).
        let want = terrane_light::bake::DEFAULT_ALBEDO / std::f32::consts::PI * e[1] * 0.5;
        let got = d.get(5, 5, 1).unwrap();
        assert!(
            (got - want).abs() < 1e-4 * want.max(1e-6),
            "{got} vs {want}"
        );
        assert_eq!(bounce.get(5, 5, 0), Some(0.0));
        for ch in 0..3 {
            let sum = d.get(4, 4, ch).unwrap() + sky.get(4, 4, ch).unwrap();
            assert_eq!(c.get(4, 4, ch), Some(sum));
        }
        assert_eq!(c.get(4, 4, 3), Some(1.0));
        // The normal of flat ground points up: encoded (0.5, 0.5, 1).
        let n = out(&b, "normal");
        assert_eq!(
            [n.get(2, 2, 0), n.get(2, 2, 1), n.get(2, 2, 2)],
            [Some(0.5), Some(0.5), Some(1.0)]
        );
    }

    #[test]
    fn colour_and_brightness_scale_the_light() {
        let px = 10.0;
        let r = Region::on_grid(px, 0, 0, 8, 8);
        let p = defaults();
        let s = Settings::read(&p).unwrap();
        let halo = s.light.halo_px(px);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, y, _| {
            terrane_core::ops::fmath::sin(x as f32 * 0.7) * 30.0 + y as f32 * 2.0
        });
        let grey = |v: f32| {
            let mut c = Field::filled(FieldKind::Color, r.expand_px(halo), v);
            c = opaque(c);
            c
        };
        let a = out(&run(&p, h.clone(), Some(grey(0.3)), r), "combined");
        let b = out(&run(&p, h.clone(), Some(grey(0.6)), r), "combined");
        let p2 = p.with("brightness", ParamValue::Float(2.0));
        let c = out(&run(&p2, h, Some(grey(0.3)), r), "combined");
        for i in [0usize, 17, 40] {
            let (x, y) = ((i % 8) as u32, (i / 8) as u32);
            let (va, vb, vc) = (
                a.get(x, y, 0).unwrap(),
                b.get(x, y, 0).unwrap(),
                c.get(x, y, 0).unwrap(),
            );
            assert!(vb > va && vc > va, "{va} {vb} {vc}");
            assert!((vc - 2.0 * va).abs() < 1e-3 * va, "{va} {vc}");
        }
    }

    #[test]
    fn a_wall_casts_a_shadow_away_from_the_sun() {
        // Sun in the west, 10 degrees up: a 20 m wall at the west border shades about 113 m
        // (11 px) east of it.
        let px = 10.0;
        let r = Region::on_grid(px, 0, 0, 24, 8);
        let p = defaults()
            .with("azimuth", ParamValue::Angle(270.0))
            .with("elevation", ParamValue::Float(10.0))
            .with("bounces", ParamValue::Enum("off".into()));
        let s = Settings::read(&p).unwrap();
        let halo = s.light.halo_px(px);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, _, _| {
            if x as i64 - (halo as i64) < 2 {
                20.0
            } else {
                0.0
            }
        });
        let b = run(&p, h, None, r);
        let shadow = out(&b, "shadow");
        assert!(shadow.get(6, 4, 0).unwrap() < 0.05);
        assert!(shadow.get(23, 4, 0).unwrap() > 0.95);
        assert_eq!(out(&b, "bounce").get(10, 4, 0), Some(0.0));
    }

    #[test]
    fn halo_and_bad_params() {
        let n = LightBake;
        let p = defaults();
        assert!(n.halo_m(&p, 16.0, "height") > n.halo_m(&p, 16.0, "color"));
        let off = p.clone().with("bounces", ParamValue::Enum("off".into()));
        assert_eq!(n.halo_m(&off, 16.0, "color"), 0.0);
        let bad = p.with("bounces", ParamValue::Enum("many".into()));
        assert_eq!(n.halo_m(&bad, 16.0, "height"), 0.0);
        let m = as_mask(Field::from_fn(
            FieldKind::Scalar,
            Region::on_grid(1.0, 0, 0, 3, 1),
            |x, _, _| [f32::NAN, 2.0, 0.5][x as usize],
        ));
        assert_eq!(m.data(), &[0.0, 1.0, 0.5]);
    }
}
