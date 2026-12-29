//! `datamaps.direction_hue`: a direction map shown as colour.
//!
//! The direction of a Vector2 field (`vector`, for example an erosion node's `flow_dir`), or,
//! when only `height` is wired, the downhill direction of the ground (`-grad z`, Horn; its length
//! is the slope as rise over run), becomes a hue; the length sets how strong the colour is.
//!
//! The hue of compass bearing `b` (0 north, 90 east, clockwise; `b = atan2(vx, vy)`) is the Oklch
//! colour `L = 0.72, C = 0.13, h = b + 30` degrees, gamut-clipped (north red, east yellow-green,
//! south blue, west purple). [`HueLut`] holds 1,024 of them in linear RGB and is read with
//! linear interpolation. With "Fade Short" the colour is `lerp(grey, hue, clamp(len / full))`
//! (grey = the same lightness without chroma); without it every non-zero vector is full colour.
//! Zero vectors (and NaN) are grey. Alpha is 1.

use crate::common::{channel0, number, on_region};
use terrane_color::oklab::{Oklab, Oklch, oklab_to_rgba_clipped};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::{fmath, gradient, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::spec::{Combine, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    number("full", "Full Length", (1e-6, 1e6), (0.05, 5.0), 1.0, Unit::None)
        .help("A vector this long gets the full colour. For a height it is the slope as rise over run: 1 is 45 degrees."),
    ParamSpec::new("fade", "Fade Short", ParamKind::Bool { default: true })
        .help("Shorter vectors and gentler slopes get paler colours. Off shows every direction in full colour."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shows a direction map as colour: the hue tells the direction, the strength tells the length. Wire a direction map, or a height to see which way the ground faces downhill.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("vector", "Direction", PortKind::Vector2)
            .optional()
            .combine(Combine::One),
        InputSpec::new("height", "Height", PortKind::Height)
            .optional()
            .combine(Combine::Ground),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 61.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("datamaps.direction_hue", "Direction Hue", "datamaps")
};

/// Oklch lightness of the hues.
pub const HUE_LIGHTNESS: f32 = 0.72;
/// Oklch chroma of the hues (before the gamut clip).
pub const HUE_CHROMA: f32 = 0.13;
/// Hue angle (degrees) added to the compass bearing.
pub const HUE_OFFSET_DEG: f32 = 30.0;
/// Entries of the hue table.
pub const LUT_SIZE: usize = 1024;

/// The hue table: linear RGB of [`LUT_SIZE`] bearings and the grey of zero vectors.
#[derive(Clone, Debug)]
pub struct HueLut {
    rgb: Vec<[f32; 3]>,
    grey: [f32; 3],
}

impl Default for HueLut {
    fn default() -> Self {
        Self::new()
    }
}

impl HueLut {
    pub fn new() -> Self {
        let rgb = (0..LUT_SIZE)
            .map(|i| {
                let b = i as f32 * 360.0 / LUT_SIZE as f32;
                let lab = Oklch::new(HUE_LIGHTNESS, HUE_CHROMA, b + HUE_OFFSET_DEG).to_oklab();
                let c = oklab_to_rgba_clipped(lab, 1.0);
                [c.r, c.g, c.b]
            })
            .collect();
        let g = oklab_to_rgba_clipped(Oklab::new(HUE_LIGHTNESS, 0.0, 0.0), 1.0);
        HueLut {
            rgb,
            grey: [g.r, g.g, g.b],
        }
    }

    /// The full colour of compass bearing `deg` (any range).
    pub fn hue(&self, deg: f32) -> [f32; 3] {
        let t = (deg / 360.0).rem_euclid(1.0) * LUT_SIZE as f32;
        let t = if t.is_finite() { t } else { 0.0 };
        let i0 = (t.floor() as usize).min(LUT_SIZE - 1);
        let i1 = (i0 + 1) % LUT_SIZE;
        let f = t - i0 as f32;
        let (a, b) = (self.rgb[i0], self.rgb[i1]);
        [
            a[0] + (b[0] - a[0]) * f,
            a[1] + (b[1] - a[1]) * f,
            a[2] + (b[2] - a[2]) * f,
        ]
    }

    /// The grey of zero vectors.
    pub fn grey(&self) -> [f32; 3] {
        self.grey
    }

    /// The colour of vector `(vx, vy)` (x east, y north).
    pub fn color(&self, vx: f32, vy: f32, full: f32, fade: bool) -> [f32; 3] {
        let len = (vx * vx + vy * vy).sqrt();
        if !(len > 0.0 && len.is_finite()) {
            return self.grey;
        }
        let bearing = fmath::atan2(vx, vy).to_degrees();
        let h = self.hue(bearing);
        let m = if fade {
            (len / full).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let g = self.grey;
        [
            g[0] + (h[0] - g[0]) * m,
            g[1] + (h[1] - g[1]) * m,
            g[2] + (h[2] - g[2]) * m,
        ]
    }
}

/// The Direction Hue node.
pub struct DirectionHue;

impl Node for DirectionHue {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, input: &str) -> f64 {
        if input == "height" {
            gradient::HALO_PX as f64 * px
        } else {
            0.0
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let full = ctx.p().float32("full")?.max(1e-6);
        let fade = ctx.p().bool("fade")?;
        // Directions as (x, y) pairs on the region.
        let dirs: Option<Field> = if let Some(v) = ctx.field("vector") {
            Some(on_region(v, &r)?.into_owned())
        } else if let Some(h) = ctx.field("height") {
            let mut g = gradient::gradient(&channel0(h), r)?;
            for v in g.data_mut() {
                *v = -*v;
            }
            Some(g)
        } else {
            ctx.warn("Direction Hue: no direction or height is wired; the result is grey".into());
            None
        };
        let lut = HueLut::new();
        let mut out = Field::with_channels(FieldKind::Color, r, 4).with_unit(Unit::None);
        let w = r.w as usize;
        let (data, ch) = match &dirs {
            Some(d) => (Some(d.data()), d.channels.max(1) as usize),
            None => (None, 2),
        };
        ctx.cancelled()?;
        par::for_rows_mut(&mut out, |rows, band| {
            let start = rows.start as usize * w;
            for (k, px) in band.chunks_exact_mut(4).enumerate() {
                let i = (start + k) * ch;
                let c = match data {
                    Some(d) if ch >= 2 => lut.color(d[i], d[i + 1], full, fade),
                    _ => lut.grey(),
                };
                px[..3].copy_from_slice(&c);
                px[3] = 1.0;
            }
        });
        ctx.set("color", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    #[test]
    fn hues_wrap_and_differ() {
        let l = HueLut::new();
        let n = l.hue(0.0);
        assert_eq!(n, l.hue(360.0));
        assert_eq!(l.hue(-90.0), l.hue(270.0));
        let s = l.hue(180.0);
        let d: f32 = (0..3).map(|i| (n[i] - s[i]).abs()).sum();
        assert!(d > 0.2, "north and south look alike: {n:?} {s:?}");
        // All colours are in gamut.
        for b in 0..360 {
            let c = l.hue(b as f32);
            assert!(c.iter().all(|v| (0.0..=1.0).contains(v)), "{b}: {c:?}");
        }
        assert_eq!(l.hue(f32::NAN), l.hue(0.0));
    }

    #[test]
    fn length_fades_to_grey() {
        let l = HueLut::new();
        assert_eq!(l.color(0.0, 0.0, 1.0, true), l.grey());
        assert_eq!(l.color(f32::NAN, 1.0, 1.0, true), l.grey());
        assert_eq!(l.color(0.0, 2.0, 1.0, true), l.hue(0.0));
        assert_eq!(l.color(0.0, 0.1, 1.0, false), l.hue(0.0));
        let half = l.color(1.0, 0.0, 2.0, true);
        let (g, h) = (l.grey(), l.hue(90.0));
        for i in 0..3 {
            assert!((half[i] - 0.5 * (g[i] + h[i])).abs() < 1e-6);
        }
    }

    #[test]
    fn vector_and_height_inputs() {
        let r = Region::on_grid(4.0, 0, 0, 6, 4);
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        let l = HueLut::new();
        // East-pointing vectors give the east hue.
        let mut v = Field::with_channels(FieldKind::Vector2, r, 2);
        for px in v.data_mut().chunks_exact_mut(2) {
            px[0] = 3.0;
        }
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("vector", v);
        b.run(&DirectionHue).unwrap();
        let c = b.output_field("color").unwrap();
        let e = l.hue(90.0);
        assert_eq!(&c.data()[..3], &e[..]);
        assert_eq!(c.data()[3], 1.0);
        // Ground rising to the north faces south: downhill is south (bearing 180).
        let h = Field::from_fn(FieldKind::Height, r.expand_px(1), |_, y, _| 4.0 * y as f32);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p.clone().with("fade", ParamValue::Bool(false)))
            .unwrap()
            .input("height", h);
        b.run(&DirectionHue).unwrap();
        let c = b.output_field("color").unwrap();
        let s = l.hue(180.0);
        for (got, want) in c.data()[..3].iter().zip(&s[..3]) {
            assert!((got - want).abs() < 1e-5);
        }
        // Nothing wired: grey with a notice, no failure.
        let mut b = MemBackend::new(&SPEC, r).with_params(&p).unwrap();
        b.run(&DirectionHue).unwrap();
        assert_eq!(&b.output_field("color").unwrap().data()[..3], &l.grey()[..]);
        assert_eq!(b.warnings().len(), 1);
    }
}
