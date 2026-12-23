//! `basic.remap`: maps a height range onto another through a curve. Pointwise, maskable.
//!
//! Per pixel: `t = (h - in_min) / (in_max - in_min)` (a step at `in_min` when the range is
//! empty), clamped to `0..1` when `clamp` is on; `c = curve(t)` read from the curve's table
//! (`ops::curve::CurveTable`, 1024 entries); outside `0..1` (clamp off) the curve continues as
//! the straight line through its ends; `out = out_min + c * (out_max - out_min)`.

use crate::common::{channel0, input_on, map1, number};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::curve::{CurveTable, MonotoneCurve, TABLE_SIZE};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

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

static PARAMS: &[ParamSpec] = &[
    height("in_min", "Input Low", 0.0).help("This input height becomes Output Low."),
    height("in_max", "Input High", 4096.0).help("This input height becomes Output High."),
    height("out_min", "Output Low", 0.0).help("The height that Input Low maps to."),
    height("out_max", "Output High", 4096.0).help("The height that Input High maps to."),
    ParamSpec::new("curve", "Curve", ParamKind::Curve1D)
        .help("Shapes the mapping between low and high. A straight line keeps the shape."),
    ParamSpec::new("clamp", "Clamp", ParamKind::Bool { default: true })
        .help("Keep the result between Output Low and Output High."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Moves a range of heights to a new range, through an optional curve. Use it to stretch, flatten or reshape the heights.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 15.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.remap", "Remap", "basic")
};

/// The settings of a Remap node.
#[derive(Clone, Debug, PartialEq)]
pub struct RemapSettings {
    pub in_min: f32,
    pub in_max: f32,
    pub out_min: f32,
    pub out_max: f32,
    pub clamp: bool,
    /// `None` for the identity curve.
    pub table: Option<CurveTable>,
}

impl RemapSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let pts = p.curve("curve")?;
        let identity = pts.len() == 2 && pts[0] == [0.0, 0.0] && pts[1] == [1.0, 1.0];
        let table = if identity || pts.is_empty() {
            None
        } else {
            Some(CurveTable::new(&MonotoneCurve::new(pts)?, TABLE_SIZE))
        };
        Ok(Self {
            in_min: p.float32("in_min")?,
            in_max: p.float32("in_max")?,
            out_min: p.float32("out_min")?,
            out_max: p.float32("out_max")?,
            clamp: p.bool("clamp")?,
            table,
        })
    }

    /// The curve at `t` (identity without a table; straight continuation outside `0..1`).
    #[inline]
    pub fn curve(&self, t: f32) -> f32 {
        match &self.table {
            None => t,
            Some(c) => {
                let c0 = c.sample(0.0);
                let c1 = c.sample(1.0);
                if t < 0.0 {
                    c0 + t * (c1 - c0)
                } else if t > 1.0 {
                    c1 + (t - 1.0) * (c1 - c0)
                } else {
                    c.sample(t)
                }
            }
        }
    }

    /// The remapped value of one height.
    #[inline]
    pub fn apply(&self, h: f32) -> f32 {
        let span = self.in_max - self.in_min;
        let mut t = if span != 0.0 {
            (h - self.in_min) / span
        } else if h >= self.in_min {
            1.0
        } else {
            0.0
        };
        if self.clamp {
            t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        }
        let c = self.curve(t);
        self.out_min + c * (self.out_max - self.out_min)
    }
}

/// The Remap node.
pub struct Remap;

impl Node for Remap {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = RemapSettings::from_params(ctx.p())?;
        let out = {
            let h = input_on(ctx, "height", &r)?;
            map1(FieldKind::Height, Unit::Metres, &channel0(&h), |v| {
                s.apply(v)
            })
        };
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    fn s(p: Params) -> RemapSettings {
        RemapSettings::from_params(&p).unwrap()
    }

    #[test]
    fn default_is_identity_on_the_range_and_clamps() {
        let d = s(Params::defaults(PARAMS));
        assert!(d.table.is_none());
        for h in [0.0, 1.0, 1000.0, 4096.0] {
            assert_eq!(d.apply(h), h);
        }
        assert_eq!(d.apply(-10.0), 0.0);
        assert_eq!(d.apply(5000.0), 4096.0);
        assert_eq!(d.apply(f32::NAN), 0.0);
    }

    #[test]
    fn linear_ranges_and_unclamped_extension() {
        let p = Params::defaults(PARAMS)
            .with("in_min", ParamValue::Float(100.0))
            .with("in_max", ParamValue::Float(200.0))
            .with("out_min", ParamValue::Float(1000.0))
            .with("out_max", ParamValue::Float(0.0))
            .with("clamp", ParamValue::Bool(false));
        let r = s(p.clone());
        assert_eq!(r.apply(150.0), 500.0);
        assert_eq!(r.apply(300.0), -1000.0);
        // a curve keeps the straight continuation outside 0..1
        let c = s(p.with(
            "curve",
            ParamValue::Curve1D(vec![[0.0, 0.0], [0.5, 0.2], [1.0, 1.0]]),
        ));
        assert!(c.table.is_some());
        assert!((c.apply(150.0) - 800.0).abs() < 1.0, "{}", c.apply(150.0));
        assert!((c.apply(300.0) + 1000.0).abs() < 1e-2);
        assert!((c.apply(0.0) - 2000.0).abs() < 1e-2);
    }

    #[test]
    fn empty_input_range_is_a_step() {
        let p = Params::defaults(PARAMS)
            .with("in_min", ParamValue::Float(10.0))
            .with("in_max", ParamValue::Float(10.0));
        let r = s(p);
        assert_eq!(r.apply(9.0), 0.0);
        assert_eq!(r.apply(10.0), 4096.0);
    }

    #[test]
    fn curves_are_monotone_between_points() {
        let p = Params::defaults(PARAMS).with(
            "curve",
            ParamValue::Curve1D(vec![[0.0, 0.0], [0.3, 0.7], [1.0, 1.0]]),
        );
        let r = s(p);
        let mut last = f32::NEG_INFINITY;
        for i in 0..=400 {
            let v = r.apply(i as f32 * 4096.0 / 400.0);
            assert!(v >= last - 1e-3);
            last = v;
        }
    }
}
