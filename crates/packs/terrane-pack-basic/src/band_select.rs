//! `basic.band_select`: a mask of the places whose height (or slope) lies in a band. Halo of one
//! pixel when it selects by slope (Horn gradient, `ops::gradient::slope`), none by height.
//!
//! Per pixel, with `v` the height in metres or the slope in degrees (`atan(rise / run)`):
//! `rise = smoothstep(low - falloff, low, v)`, `fall = 1 - smoothstep(high, high + falloff, v)`,
//! `mask = min(rise, fall)`. With `falloff = 0` the band is hard: `low <= v <= high`.

use crate::common::{input_on, map1, metres, number};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::{fmath, gradient};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

const BY: &[(&str, &str)] = &[("height", "Height"), ("slope", "Slope")];
const BY_HEIGHT: Cond = Cond::Is {
    param: "by",
    value: CondValue::Enum("height"),
};
const BY_SLOPE: Cond = Cond::Is {
    param: "by",
    value: CondValue::Enum("slope"),
};

const fn height(id: &'static str, label: &'static str, default: f64) -> ParamSpec {
    number(
        id,
        label,
        (-16_384.0, 16_384.0),
        (0.0, 4096.0),
        default,
        Unit::Metres,
    )
}

const fn degrees(id: &'static str, label: &'static str, default: f64) -> ParamSpec {
    number(id, label, (0.0, 90.0), (0.0, 90.0), default, Unit::Degrees)
}

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "by",
        "Select By",
        ParamKind::Enum {
            options: BY,
            default: "height",
        },
    )
    .ui(UiHint::Segmented)
    .help("Choose places by their height or by the steepness of the ground."),
    height("low", "Low", 800.0)
        .visible_when(BY_HEIGHT)
        .help("The lowest height in the band, in metres."),
    height("high", "High", 2000.0)
        .visible_when(BY_HEIGHT)
        .help("The highest height in the band, in metres."),
    metres("falloff", "Falloff", (0.0, 8192.0), (0.0, 500.0), 200.0)
        .visible_when(BY_HEIGHT)
        .help("Width of the soft edge outside the band, in metres. 0 gives a hard edge."),
    degrees("low_slope", "Low Slope", 20.0)
        .visible_when(BY_SLOPE)
        .help("The gentlest slope in the band, in degrees."),
    degrees("high_slope", "High Slope", 90.0)
        .visible_when(BY_SLOPE)
        .help("The steepest slope in the band, in degrees."),
    degrees("slope_falloff", "Slope Falloff", 5.0)
        .visible_when(BY_SLOPE)
        .help("Width of the soft edge outside the band, in degrees. 0 gives a hard edge."),
    ParamSpec::new("invert", "Invert", ParamKind::Bool { default: false })
        .help("Select everything outside the band instead."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes a mask of the places whose height or slope lies between Low and High. The mask is 1 inside the band and 0 outside, with a soft edge.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 12.0,
        mem_layers: 1,
    },
    ..NodeSpec::new("basic.band_select", "Band Select", "mask")
};

/// A band: `low..high` with a soft edge `falloff` wide on both sides.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub low: f32,
    pub high: f32,
    pub falloff: f32,
    pub invert: bool,
}

impl Band {
    /// The mask value of `v` (NaN gives 0, or 1 when inverted).
    #[inline]
    pub fn mask(&self, v: f32) -> f32 {
        let (lo, hi) = if self.low <= self.high {
            (self.low, self.high)
        } else {
            (self.high, self.low)
        };
        let m = if v.is_nan() {
            0.0
        } else if self.falloff > 0.0 {
            let rise = fmath::smoothstep(lo - self.falloff, lo, v);
            let fall = 1.0 - fmath::smoothstep(hi, hi + self.falloff, v);
            rise.min(fall)
        } else if v >= lo && v <= hi {
            1.0
        } else {
            0.0
        };
        if self.invert { 1.0 - m } else { m }
    }
}

/// Whether the node selects by slope, and its band.
pub fn read(p: &Params) -> Result<(bool, Band), NodeError> {
    let invert = p.bool("invert")?;
    match p.choice("by")? {
        "height" => Ok((
            false,
            Band {
                low: p.float32("low")?,
                high: p.float32("high")?,
                falloff: p.float32("falloff")?,
                invert,
            },
        )),
        "slope" => Ok((
            true,
            Band {
                low: p.float32("low_slope")?,
                high: p.float32("high_slope")?,
                falloff: p.float32("slope_falloff")?,
                invert,
            },
        )),
        b => Err(NodeError::bad_param("by", format!("unknown `{b}`"))),
    }
}

/// Slope in degrees of a rise over run.
#[inline]
pub fn slope_deg(ratio: f32) -> f32 {
    fmath::atan(ratio) * (180.0 / core::f32::consts::PI)
}

/// The Band Select node.
pub struct BandSelect;

impl Node for BandSelect {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        match read(p) {
            Ok((true, _)) => gradient::HALO_PX as f64 * px,
            _ => 0.0,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let (by_slope, band) = read(ctx.p())?;
        let out = if by_slope {
            let src = ctx
                .field("height")
                .ok_or_else(|| NodeError::MissingInput("height".into()))?;
            let s = gradient::slope(src, r)?;
            map1(FieldKind::Mask, Unit::None, &s, |v| band.mask(slope_deg(v)))
        } else {
            let h = input_on(ctx, "height", &r)?;
            let h = crate::common::channel0(&h);
            map1(FieldKind::Mask, Unit::None, &h, |v| band.mask(v))
        };
        ctx.cancelled()?;
        ctx.set("mask", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::Field;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    #[test]
    fn hard_and_soft_bands() {
        let b = Band {
            low: 10.0,
            high: 20.0,
            falloff: 0.0,
            invert: false,
        };
        assert_eq!(b.mask(9.9), 0.0);
        assert_eq!(b.mask(10.0), 1.0);
        assert_eq!(b.mask(20.0), 1.0);
        assert_eq!(b.mask(20.1), 0.0);
        assert_eq!(b.mask(f32::NAN), 0.0);
        let s = Band { falloff: 4.0, ..b };
        assert_eq!(s.mask(15.0), 1.0);
        assert_eq!(s.mask(6.0), 0.0);
        assert_eq!(s.mask(24.0), 0.0);
        assert!((s.mask(8.0) - 0.5).abs() < 1e-6);
        assert!((s.mask(22.0) - 0.5).abs() < 1e-6);
        let i = Band { invert: true, ..s };
        assert_eq!(i.mask(15.0), 0.0);
        assert_eq!(i.mask(30.0), 1.0);
        let swapped = Band {
            low: 20.0,
            high: 10.0,
            ..b
        };
        assert_eq!(swapped.mask(15.0), 1.0);
    }

    #[test]
    fn slope_degrees() {
        assert_eq!(slope_deg(0.0), 0.0);
        assert!((slope_deg(1.0) - 45.0).abs() < 1e-4);
        assert!(slope_deg(1e9) <= 90.0);
    }

    #[test]
    fn selects_a_ramp_by_slope_and_by_height() {
        // a ramp of 1 m per metre (45 degrees) on the west half, flat on the east half
        let r = Region::on_grid(1.0, 0, 0, 16, 8);
        let src = Field::from_fn(FieldKind::Height, r.expand_px(1), |x, _, _| {
            (x as f32).min(9.0)
        });
        let p = Params::defaults(PARAMS)
            .with("by", ParamValue::Enum("slope".into()))
            .with("low_slope", ParamValue::Float(30.0))
            .with("slope_falloff", ParamValue::Float(0.0));
        assert_eq!(BandSelect.halo_m(&p, 2.0, "height"), 2.0);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", src.clone());
        b.run(&BandSelect).unwrap();
        let m = b.output_field("mask").unwrap();
        assert_eq!(m.get(2, 3, 0), Some(1.0));
        assert_eq!(m.get(14, 3, 0), Some(0.0));

        let p = Params::defaults(PARAMS)
            .with("low", ParamValue::Float(3.0))
            .with("high", ParamValue::Float(5.0))
            .with("falloff", ParamValue::Float(0.0));
        assert_eq!(BandSelect.halo_m(&p, 2.0, "height"), 0.0);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", src);
        b.run(&BandSelect).unwrap();
        let m = b.output_field("mask").unwrap();
        // pixel x of the output is source x + 1
        assert_eq!(m.get(1, 0, 0), Some(0.0));
        assert_eq!(m.get(2, 0, 0), Some(1.0));
        assert_eq!(m.get(4, 0, 0), Some(1.0));
        assert_eq!(m.get(5, 0, 0), Some(0.0));
    }
}
