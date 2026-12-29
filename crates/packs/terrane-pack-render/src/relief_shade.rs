//! `render.relief_shade`: a cheap relief shade multiplied into a colour (map styles, design A.3).
//!
//! A map hillshade, not a light simulation: per pixel the Horn gradient of `height` (metres per
//! metre, times Exaggeration) gives the unit normal `n`; for a light from azimuth `A` (compass)
//! and elevation `E` the light vector is `l = (sin A cos E, cos A cos E, sin E)` (x east, y
//! north). The shade of one light is `k = max(0, n . l) / l_z`, so flat ground is exactly 1.
//! With Lights = Three the shade is the weighted mean of three lights at `A - 60`, `A`, `A + 60`
//! (weights 1/4, 1/2, 1/4), the usual way to keep relief readable on every side of a ridge.
//!
//! `s = ambient + (1 - ambient) min(k, 1) + highlight max(k - 1, 0)`, then
//! `s = s * lerp(1, occlusion, Occlusion)` when the optional `occlusion` mask is connected.
//! The light a pixel misses takes the Shadow Color: per channel
//! `m = s + (1 - min(s, 1)) shadow`, `out = color (1 + Strength (m - 1))`. With a black Shadow
//! Color this is the plain product `color lerp(1, s, Strength)`. Output `shade` is `s` clamped
//! to 0 ... 1. Alpha is kept.
//!
//! Halo 1 px (the gradient window), pointwise otherwise; maskable. Only `fmath` maths and no
//! randomness, so tiles and thread counts give the same bits. The gradient is in metres, so the
//! shade of a smooth surface does not depend on the resolution.

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, Node};
use terrane_core::ops::{fmath, gradient, par};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

use crate::common::{input, number, on_region};

/// Grey of the colour when the `color` input is not connected (linear): the output is then a
/// grey hillshade.
pub const DEFAULT_GREY: f32 = 0.5;

/// Degrees between the middle light and each side light of Lights = Three.
pub const SIDE_LIGHT_DEG: f64 = 60.0;

/// Weights of the lights at `A - 60`, `A`, `A + 60` for Lights = Three (sum 1).
pub const THREE_LIGHT_WEIGHTS: [f32; 3] = [0.25, 0.5, 0.25];

/// Options of "Lights".
const LIGHTS: &[(&str, &str)] = &[("one", "One"), ("three", "Three")];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "light_azimuth",
        "Light From",
        ParamKind::Angle { default: 315.0 },
    )
    .help("Compass direction the light comes from in degrees: 0 north, 90 east, 315 north-west.")
    .mutation(0.5),
    number(
        "light_elevation",
        "Elevation",
        (5.0, 90.0),
        (10.0, 70.0),
        45.0,
        Unit::Degrees,
    )
    .help("Height of the light above the horizon in degrees. A low light gives stronger relief."),
    ParamSpec::new(
        "lights",
        "Lights",
        ParamKind::Enum {
            options: LIGHTS,
            default: "one",
        },
    )
    .ui(UiHint::Segmented)
    .help(
        "One light, or three: two softer lights 60 degrees to each side show relief on all sides.",
    ),
    number(
        "exaggeration",
        "Exaggeration",
        (0.0, 100.0),
        (0.25, 10.0),
        1.0,
        Unit::None,
    )
    .help("Multiplies the slopes for the shade only. The height does not change."),
    number(
        "strength",
        "Strength",
        (0.0, 1.0),
        (0.0, 1.0),
        0.7,
        Unit::None,
    )
    .help("0 keeps the colour. 1 applies the full shade."),
    number(
        "ambient",
        "Ambient",
        (0.0, 1.0),
        (0.0, 0.6),
        0.2,
        Unit::None,
    )
    .help("The light that faces turned away from the light still get. 0 makes them black."),
    number(
        "highlight",
        "Highlight",
        (0.0, 2.0),
        (0.0, 1.0),
        0.3,
        Unit::None,
    )
    .help("How much faces turned to the light get lighter than flat ground. 0 turns it off."),
    number(
        "occlusion_strength",
        "Occlusion",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::None,
    )
    .help("How much the Occlusion input darkens hollows and valley floors."),
    ParamSpec::new(
        "shadow_color",
        "Shadow Color",
        ParamKind::Color {
            default: [0.0, 0.0, 0.0, 1.0],
        },
    )
    .help("The colour of the shadows. Black darkens only; a warm brown gives a printed look."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shades a colour map by the relief, as on a printed map: slopes turned away from the \
           light get darker, slopes turned to it get lighter. Fast. Without a colour it gives a \
           grey hillshade.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
        InputSpec::new("occlusion", "Occlusion", PortKind::Mask)
            .optional()
            .combine(Combine::Overlap),
    ],
    outputs: &[
        OutputSpec::new("color", "Color", PortKind::Color),
        OutputSpec::new("shade", "Shade", PortKind::Mask),
    ],
    locality: Locality::Halo,
    maskable: true,
    primary: Some(("color", "color")),
    cost: NodeCost {
        ns_per_px: 20.0,
        mem_layers: 3,
    },
    impl_version: 1,
    ..NodeSpec::new("render.relief_shade", "Relief Shade", "render")
};

/// One light: its direction divided by its height above the horizon, so `n . dir` is 1 on
/// flat ground.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Light {
    dir_over_z: [f32; 3],
    weight: f32,
}

impl Light {
    fn new(azimuth_deg: f64, elevation_deg: f64, weight: f32) -> Self {
        let (sin_a, cos_a) = fmath::sin_cos64(fmath::to_radians64(azimuth_deg));
        let (sin_e, cos_e) = fmath::sin_cos64(fmath::to_radians64(elevation_deg));
        let horizontal = cos_e / sin_e;
        Light {
            dir_over_z: [
                (sin_a * horizontal) as f32,
                (cos_a * horizontal) as f32,
                1.0,
            ],
            weight,
        }
    }

    /// `max(0, n . l) / l_z` for the unit normal `n`.
    #[inline]
    fn shade(&self, n: [f32; 3]) -> f32 {
        let d = self.dir_over_z;
        (n[0] * d[0] + n[1] * d[1] + n[2] * d[2]).max(0.0)
    }
}

/// The settings of one Relief Shade evaluation.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    lights: Vec<Light>,
    pub exaggeration: f32,
    pub strength: f32,
    pub ambient: f32,
    pub highlight: f32,
    pub occlusion_strength: f32,
    /// Linear RGB of the shadows.
    pub shadow_color: [f32; 3],
}

impl Settings {
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        let azimuth = p.angle_deg("light_azimuth")?;
        let elevation = p.float("light_elevation")?.clamp(5.0, 90.0);
        let lights = match p.choice("lights")? {
            "one" => vec![Light::new(azimuth, elevation, 1.0)],
            "three" => [-SIDE_LIGHT_DEG, 0.0, SIDE_LIGHT_DEG]
                .iter()
                .zip(THREE_LIGHT_WEIGHTS)
                .map(|(offset, w)| Light::new(azimuth + offset, elevation, w))
                .collect(),
            other => {
                return Err(NodeError::bad_param(
                    "lights",
                    format!("Relief Shade: unknown Lights option `{other}`; use one or three"),
                ));
            }
        };
        let c = p.color("shadow_color")?;
        Ok(Settings {
            lights,
            exaggeration: p.float32("exaggeration")?.max(0.0),
            strength: p.float32("strength")?.clamp(0.0, 1.0),
            ambient: p.float32("ambient")?.clamp(0.0, 1.0),
            highlight: p.float32("highlight")?.max(0.0),
            occlusion_strength: p.float32("occlusion_strength")?.clamp(0.0, 1.0),
            shadow_color: [c[0], c[1], c[2]],
        })
    }

    /// The shade `s` of a pixel with Horn gradient `g` (metres per metre) and sky visibility
    /// `occlusion` (1 open sky). Not finite gradients count as flat ground.
    #[inline]
    pub fn shade(&self, g: [f32; 2], occlusion: f32) -> f32 {
        let (gx, gy) = (g[0] * self.exaggeration, g[1] * self.exaggeration);
        let k = if gx.is_finite() && gy.is_finite() {
            let inv = 1.0 / (gx * gx + gy * gy + 1.0).sqrt();
            let n = [-gx * inv, -gy * inv, inv];
            self.lights.iter().map(|l| l.weight * l.shade(n)).sum()
        } else {
            1.0
        };
        let lit = self.ambient + (1.0 - self.ambient) * k.min(1.0);
        let s = lit + self.highlight * (k - 1.0).max(0.0);
        let occlusion = if occlusion.is_finite() {
            occlusion.clamp(0.0, 1.0)
        } else {
            1.0
        };
        s * fmath::lerp(1.0, occlusion, self.occlusion_strength)
    }

    /// Applies shade `s` to one RGBA pixel (alpha kept).
    #[inline]
    pub fn apply(&self, px: &mut [f32], s: f32) {
        let missing = 1.0 - s.min(1.0);
        for (c, shadow) in px[..3].iter_mut().zip(self.shadow_color) {
            let m = s + missing * shadow;
            *c *= 1.0 + self.strength * (m - 1.0);
        }
    }
}

/// The Relief Shade node.
pub struct ReliefShade;

impl Node for ReliefShade {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        match input {
            "height" => gradient::HALO_PX as f64 * px,
            _ => 0.0,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = Settings::read(ctx.p())?;
        let grad = gradient::gradient(input(ctx, "height")?, r)?;
        let mut color = base_color(ctx, &r)?;
        let occlusion = match ctx.field("occlusion") {
            Some(f) => Some(on_region(f, &r)?),
            None => None,
        };
        let shade = shade_field(&grad, occlusion.as_deref(), &s);
        let sd = shade.data();
        let w = r.w as usize;
        par::for_rows_mut(&mut color, |rows, band| {
            let start = rows.start as usize * w;
            for (k, px) in band.chunks_exact_mut(4).enumerate() {
                s.apply(px, sd[start + k]);
            }
        });
        ctx.cancelled()?;
        if ctx.wants("shade") {
            ctx.set("shade", clamped_mask(shade));
        }
        ctx.set("color", color);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            max_ns_per_px: Some(if cfg!(debug_assertions) { 400.0 } else { 200.0 }),
            ..ConformanceCfg::for_locality(Locality::Halo)
        }
    }
}

/// The colour input on `r` as an owned RGBA field, or the default grey when not connected.
fn base_color(ctx: &EvalCtx, r: &Region) -> Result<Field, NodeError> {
    match ctx.field("color") {
        Some(f) if f.channels == 4 => Ok(on_region(f, r)?.into_owned()),
        Some(_) => Err(NodeError::Contract(
            "Relief Shade: the Color input is not a colour field".into(),
        )),
        None => {
            let mut c = Field::filled(FieldKind::Color, *r, DEFAULT_GREY);
            par::for_rows_mut(&mut c, |_, band| {
                for px in band.chunks_exact_mut(4) {
                    px[3] = 1.0;
                }
            });
            Ok(c)
        }
    }
}

/// The shade `s` of every pixel of the gradient's region (not clamped: lit faces exceed 1).
fn shade_field(grad: &Field, occlusion: Option<&Field>, s: &Settings) -> Field {
    let mut shade = Field::new(FieldKind::Scalar, grad.region).with_unit(Unit::None);
    let w = grad.region.w as usize;
    let gd = grad.data();
    let occ = occlusion.map(|f| (f.data(), f.channels as usize));
    par::for_rows_mut(&mut shade, |rows, band| {
        let start = rows.start as usize * w;
        for (k, v) in band.iter_mut().enumerate() {
            let i = start + k;
            let o = occ.map_or(1.0, |(d, c)| d[i * c]);
            *v = s.shade([gd[2 * i], gd[2 * i + 1]], o);
        }
    });
    shade
}

/// The shade as a Mask clamped to 0 ... 1 (the `shade` output).
fn clamped_mask(shade: Field) -> Field {
    let mut m = Field::new(FieldKind::Mask, shade.region).with_unit(Unit::None);
    for (d, v) in m.data_mut().iter_mut().zip(shade.data()) {
        *d = v.clamp(0.0, 1.0);
    }
    m
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;

    const PX: f64 = 10.0;

    fn defaults() -> Params {
        Params::normalize(PARAMS, &Params::new()).unwrap()
    }

    /// A plane rising `slope` metres per metre towards compass direction `towards_deg`.
    fn plane(r: Region, slope: f64, towards_deg: f64) -> Field {
        let (sin_a, cos_a) = fmath::sin_cos64(fmath::to_radians64(towards_deg));
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (slope * (p.x * sin_a + p.y * cos_a)) as f32
        })
    }

    fn colour(r: Region, rgb: [f32; 3]) -> Field {
        Field::from_fn(FieldKind::Color, r, |_, _, c| {
            if c < 3 { rgb[c as usize] } else { 1.0 }
        })
    }

    fn run(p: &Params, height: Field, color: Option<Field>, occ: Option<Field>) -> MemBackend {
        let r = Region::on_grid(PX, 0, 0, 6, 5);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", height);
        if let Some(c) = color {
            b = b.input("color", c);
        }
        if let Some(o) = occ {
            b = b.input("occlusion", o);
        }
        b.run(&ReliefShade).unwrap();
        b
    }

    fn halo_region() -> Region {
        Region::on_grid(PX, 0, 0, 6, 5).expand_px(1)
    }

    #[test]
    fn flat_ground_keeps_the_colour_exactly() {
        let r = halo_region();
        let c = colour(r, [0.3, 0.6, 0.1]);
        let b = run(
            &defaults(),
            Field::filled(FieldKind::Height, r, 120.0),
            Some(c),
            None,
        );
        let o = b.output_field("color").unwrap();
        assert_eq!(o.get(2, 2, 0), Some(0.3));
        assert_eq!(o.get(2, 2, 1), Some(0.6));
        assert_eq!(o.get(2, 2, 2), Some(0.1));
        assert_eq!(o.get(2, 2, 3), Some(1.0));
        assert_eq!(b.output_field("shade").unwrap().get(3, 1, 0), Some(1.0));
    }

    #[test]
    fn a_slope_facing_away_from_the_light_gets_the_ambient_light() {
        // Light from the north-west at 45 degrees; a slope of 2 rising towards the north-west
        // faces away from it entirely (its normal points south-east and down the light).
        let p = defaults()
            .with("strength", ParamValue::Float(1.0))
            .with("ambient", ParamValue::Float(0.25));
        let s = Settings::read(&p).unwrap();
        let b = run(&p, plane(halo_region(), 2.0, 315.0), None, None);
        let shade = b.output_field("shade").unwrap().get(2, 2, 0).unwrap();
        assert!((shade - 0.25).abs() < 1e-5, "{shade}");
        let grey = b.output_field("color").unwrap().get(2, 2, 0).unwrap();
        assert!((grey - DEFAULT_GREY * 0.25).abs() < 1e-5, "{grey}");
        assert_eq!(s.lights.len(), 1);
    }

    #[test]
    fn a_slope_facing_the_light_gets_the_highlight() {
        // A gentle slope rising away from the light faces it: k = (n . l) / l_z > 1.
        let p = defaults().with("strength", ParamValue::Float(1.0));
        let s = Settings::read(&p).unwrap();
        let slope = 0.5f32;
        let b = run(&p, plane(halo_region(), slope as f64, 135.0), None, None);
        let inv = 1.0 / (slope * slope + 1.0).sqrt();
        // l = (sin 315 cos 45, cos 315 cos 45, sin 45) / sin 45 = (-0.7071, 0.7071, 1).
        let k = (slope * inv) * 1.0 + inv;
        let want = 1.0 + s.highlight * (k - 1.0);
        let got = b.output_field("color").unwrap().get(2, 2, 1).unwrap();
        assert!((got - DEFAULT_GREY * want).abs() < 1e-4, "{got} {want}");
        assert_eq!(b.output_field("shade").unwrap().get(2, 2, 0), Some(1.0));
    }

    #[test]
    fn turning_the_light_with_the_slope_gives_the_same_shade() {
        let base = defaults().with("lights", ParamValue::Enum("three".into()));
        let mut seen = Vec::new();
        for turn in [0.0, 90.0, 180.0, 270.0] {
            let p = base
                .clone()
                .with("light_azimuth", ParamValue::Angle(315.0 + turn));
            let b = run(&p, plane(halo_region(), 0.8, 100.0 + turn), None, None);
            seen.push(b.output_field("shade").unwrap().get(3, 2, 0).unwrap());
        }
        for v in &seen {
            assert!((v - seen[0]).abs() < 1e-5, "{seen:?}");
        }
    }

    #[test]
    fn occlusion_darkens_and_shadow_colour_tints() {
        let r = halo_region();
        let flat = Field::filled(FieldKind::Height, r, 0.0);
        let occ = Field::filled(FieldKind::Mask, r, 0.5);
        let p = defaults()
            .with("strength", ParamValue::Float(1.0))
            .with("occlusion_strength", ParamValue::Float(1.0));
        let b = run(
            &p,
            flat.clone(),
            Some(colour(r, [1.0; 3])),
            Some(occ.clone()),
        );
        let o = b.output_field("color").unwrap();
        assert_eq!(o.get(1, 1, 0), Some(0.5));
        // The missing half of the light takes the shadow colour.
        let warm = p.with("shadow_color", ParamValue::Color([0.4, 0.2, 0.0, 1.0]));
        let b = run(&warm, flat, Some(colour(r, [1.0; 3])), Some(occ));
        let o = b.output_field("color").unwrap();
        for (ch, want) in [0.7f32, 0.6, 0.5].into_iter().enumerate() {
            let got = o.get(1, 1, ch as u8).unwrap();
            assert!((got - want).abs() < 1e-6, "{ch}: {got}");
        }
    }

    #[test]
    fn zero_strength_keeps_the_colour_and_bad_lights_fail() {
        let r = halo_region();
        let c = colour(r, [0.2, 0.4, 0.8]);
        let p = defaults().with("strength", ParamValue::Float(0.0));
        let b = run(&p, plane(r, 3.0, 20.0), Some(c.clone()), None);
        let o = b.output_field("color").unwrap();
        assert_eq!(
            o.data(),
            c.crop(&Region::on_grid(PX, 0, 0, 6, 5)).unwrap().data()
        );
        let bad = defaults().with("lights", ParamValue::Enum("many".into()));
        assert!(Settings::read(&bad).is_err());
        assert_eq!(ReliefShade.halo_m(&bad, 4.0, "height"), 4.0);
        assert_eq!(ReliefShade.halo_m(&bad, 4.0, "color"), 0.0);
    }

    #[test]
    fn not_finite_heights_count_as_flat_ground() {
        let s = Settings::read(&defaults()).unwrap();
        assert_eq!(s.shade([f32::NAN, 0.0], 1.0), 1.0);
        assert_eq!(s.shade([0.0, 0.0], f32::NAN), 1.0);
    }
}
