//! `basic.clamp`: keeps heights between a low and a high value, with optional smooth corners
//! (`ops::smooth::smooth_clamp`). Pointwise, maskable.

use crate::common::{channel0, input_on, map1, metres, number};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::smooth::smooth_clamp;
use terrane_core::params::ParamSpec;
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    number(
        "low",
        "Low",
        (-16_384.0, 16_384.0),
        (0.0, 2000.0),
        0.0,
        Unit::Metres,
    )
    .help("Heights below this are raised to it."),
    number(
        "high",
        "High",
        (-16_384.0, 16_384.0),
        (500.0, 4096.0),
        4096.0,
        Unit::Metres,
    )
    .help("Heights above this are cut down to it."),
    metres("smoothness", "Smoothness", (0.0, 4096.0), (0.0, 300.0), 0.0)
        .help("Rounds the edges of the cut, in metres. 0 gives a sharp edge."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Keeps heights between Low and High. Use it to cut flat tops or to fill deep holes.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 2.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.clamp", "Clamp", "basic")
};

/// The clamp of one value; `low` and `high` are swapped when out of order.
#[inline]
pub fn clamp_value(h: f32, low: f32, high: f32, k: f32) -> f32 {
    let (lo, hi) = if low <= high {
        (low, high)
    } else {
        (high, low)
    };
    smooth_clamp(h, lo, hi, k)
}

/// The Clamp node.
pub struct Clamp;

impl Node for Clamp {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let p = ctx.p();
        let (lo, hi, k) = (
            p.float32("low")?,
            p.float32("high")?,
            p.float32("smoothness")?,
        );
        let out = {
            let h = input_on(ctx, "height", &r)?;
            map1(FieldKind::Height, Unit::Metres, &channel0(&h), |v| {
                clamp_value(v, lo, hi, k)
            })
        };
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_and_smooth_clamps() {
        assert_eq!(clamp_value(-5.0, 0.0, 10.0, 0.0), 0.0);
        assert_eq!(clamp_value(5.0, 0.0, 10.0, 0.0), 5.0);
        assert_eq!(clamp_value(15.0, 0.0, 10.0, 0.0), 10.0);
        assert_eq!(clamp_value(15.0, 10.0, 0.0, 0.0), 10.0, "swapped");
        // smooth corners stay inside the band and are monotone
        let mut last = f32::NEG_INFINITY;
        for i in -100..200 {
            let v = clamp_value(i as f32 * 0.1, 0.0, 10.0, 2.0);
            assert!((-1e-4..=10.0 + 1e-4).contains(&v));
            assert!(v >= last - 1e-5);
            last = v;
        }
        assert_eq!(clamp_value(5.0, 0.0, 10.0, 2.0), 5.0);
    }
}
