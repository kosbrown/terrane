//! `basic.constant`: a flat height and a flat mask. Pointwise source.

use crate::common::number;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::params::ParamSpec;
use terrane_core::spec::{NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    number(
        "height",
        "Height",
        (-16_384.0, 16_384.0),
        (0.0, 4096.0),
        0.0,
        Unit::Metres,
    )
    .help("The height of every point, in metres."),
    ParamSpec::float("mask", "Mask", 0.0, 1.0, 1.0)
        .help("The value of every point of the mask output, from 0 to 1."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Gives the same value everywhere: a flat height and a flat mask. Use it as a base or as a value for Field Math.",
    params: PARAMS,
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    cost: NodeCost {
        ns_per_px: 2.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.constant", "Constant", "basic")
};

/// The Constant node.
pub struct Constant;

impl Node for Constant {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        if ctx.wants("height") {
            let h = ctx.p().float32("height")?;
            ctx.set(
                "height",
                Field::filled(FieldKind::Height, r, h).with_unit(Unit::Metres),
            );
        }
        if ctx.wants("mask") {
            let m = crate::common::unit01(ctx.p().float32("mask")?);
            ctx.set("mask", Field::filled(FieldKind::Mask, r, m));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::{ParamValue, Params};
    use terrane_core::region::Region;

    #[test]
    fn fills_both_outputs() {
        let r = Region::on_grid(4.0, -3, 9, 7, 5);
        let p = Params::defaults(PARAMS)
            .with("height", ParamValue::Float(123.5))
            .with("mask", ParamValue::Float(0.25));
        let mut b = MemBackend::new(&SPEC, r).with_params(&p).unwrap();
        b.run(&Constant).unwrap();
        let h = b.output_field("height").unwrap();
        let m = b.output_field("mask").unwrap();
        assert!(h.data().iter().all(|&v| v == 123.5));
        assert!(m.data().iter().all(|&v| v == 0.25));
        assert_eq!((h.region, m.region), (r, r));
    }
}
