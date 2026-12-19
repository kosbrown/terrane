//! Small test nodes for the stack panel's tests (not compiled into the panel): sources, height and
//! scalar chains, a mask chain, a node with a side input and a node with two outputs, so the stack
//! rules can be tested without real packs (M2).

#![allow(dead_code)]

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::node::Node;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

/// A node that only has a spec.
pub struct T(pub &'static NodeSpec);

impl Node for T {
    fn spec(&self) -> &'static NodeSpec {
        self.0
    }
    fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
        Ok(())
    }
}

/// Height source (no primary pair).
pub static SOURCE: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.source", "Source", "landform")
};
/// Mask source (no primary pair).
pub static MASK: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    ..NodeSpec::new("t.mask", "Mask Source", "life")
};
/// Height step with a primary pair and an optional mask side input.
pub static CHAIN: NodeSpec = NodeSpec {
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    primary: Some(("height", "height")),
    ..NodeSpec::new("t.chain", "Chain", "erosion")
};
/// Scalar step (a height feeds it implicitly; it cannot feed a height input).
pub static SCALAR: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("s", "Scalar", PortKind::Scalar)],
    outputs: &[OutputSpec::new("value", "Value", PortKind::Scalar)],
    primary: Some(("s", "value")),
    ..NodeSpec::new("t.scalar", "Scalar Step", "landform")
};
/// Mask step.
pub static MASK_STEP: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("mask", "Mask", PortKind::Mask)],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    primary: Some(("mask", "mask")),
    ..NodeSpec::new("t.mask_step", "Mask Step", "life")
};
/// Two outputs, no primary pair.
pub static SPLIT: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("a", "A", PortKind::Height),
        OutputSpec::new("b", "B", PortKind::Height),
    ],
    ..NodeSpec::new("t.split", "Split", "landform")
};

/// Height step with a primary pair and a second output (a mask).
pub static DUO: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    primary: Some(("height", "height")),
    ..NodeSpec::new("t.duo", "Duo", "erosion")
};

/// A registry with every test node.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    for s in [&SOURCE, &MASK, &CHAIN, &SCALAR, &MASK_STEP, &SPLIT, &DUO] {
        r.add(T(s));
    }
    assert!(r.problems().is_empty(), "{:?}", r.problems());
    r
}
