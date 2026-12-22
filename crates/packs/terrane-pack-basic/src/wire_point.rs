//! `basic.wire_point`: a dot on a wire with one input and one output (HL14). Pointwise.
//!
//! The node hands its height on unchanged; it only tidies the wires of a large graph. The
//! evaluation snapshot skips it (`terrane_core::graph::links`), so it costs neither time nor
//! memory and does not change the cache keys of the nodes after it. Its own `eval` runs only when
//! the node itself is viewed or has a resolution override.

use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::graph::links::{PASS_PORT, WIRE_POINT_TYPE};
use terrane_core::node::Node;
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

pub static SPEC: NodeSpec = NodeSpec {
    help: "A dot on a wire. It passes the height on unchanged; use it to route long wires around other nodes.",
    inputs: &[InputSpec::new(PASS_PORT, "Height", PortKind::Height)],
    outputs: &[OutputSpec::new(PASS_PORT, "Height", PortKind::Height)],
    primary: Some((PASS_PORT, PASS_PORT)),
    cost: PASS_THROUGH_COST,
    // Evaluation skips the node, so an Output-adjust group (HL18) would show in its own view
    // but never reach the nodes after it.
    output_adjust: false,
    ..NodeSpec::new(WIRE_POINT_TYPE, "Wire Point", "basic")
};

/// The cost of a pass-through node: it shares its input, it computes and allocates nothing.
pub const PASS_THROUGH_COST: NodeCost = NodeCost {
    ns_per_px: 0.0,
    mem_layers: 0,
};

/// Hands the field of input `input` on to output `output` (see [`hand_on`]);
/// `MissingInput` when the input is not connected.
pub fn pass_on(ctx: &mut EvalCtx, input: &str, output: &str) -> Result<(), NodeError> {
    let f = ctx
        .fields(input)
        .first()
        .cloned()
        .ok_or_else(|| NodeError::MissingInput(input.to_string()))?;
    hand_on(ctx, f, output)
}

/// Sets output `output` to `f` on the request region: the same shared field when it already lies
/// on the region, else its crop.
pub fn hand_on(ctx: &mut EvalCtx, f: Arc<Field>, output: &str) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    if f.region == r {
        ctx.set(output, f);
    } else {
        let cropped = f.crop(&r)?;
        ctx.set(output, cropped);
    }
    Ok(())
}

/// The Wire Point node.
pub struct WirePoint;

impl Node for WirePoint {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        pass_on(ctx, PASS_PORT, PASS_PORT)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn ramp(r: Region) -> Arc<Field> {
        Arc::new(Field::from_fn(FieldKind::Height, r, |x, y, _| {
            (x + 10 * y) as f32
        }))
    }

    #[test]
    fn the_height_is_shared_not_copied() {
        let r = Region::on_grid(1.0, 0, 0, 8, 4);
        let input = ramp(r);
        let mut b = MemBackend::new(&SPEC, r).input(PASS_PORT, input.clone());
        b.run(&WirePoint).unwrap();
        let out = b.output_field(PASS_PORT).unwrap();
        assert!(Arc::ptr_eq(out, &input));
    }

    #[test]
    fn a_larger_input_is_cropped_to_the_request() {
        let big = Region::on_grid(1.0, 0, 0, 8, 8);
        let r = Region::on_grid(1.0, 2, 2, 4, 4);
        let input = ramp(big);
        let mut b = MemBackend::new(&SPEC, r).input(PASS_PORT, input.clone());
        b.run(&WirePoint).unwrap();
        let out = b.output_field(PASS_PORT).unwrap();
        assert_eq!(out.region, r);
        assert_eq!(out.data(), input.crop(&r).unwrap().data());
    }

    #[test]
    fn a_missing_input_is_an_error() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut b = MemBackend::new(&SPEC, r);
        let e = b.run(&WirePoint).unwrap_err();
        assert!(matches!(e, NodeError::MissingInput(_)));
    }
}
