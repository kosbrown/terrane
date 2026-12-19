//! Small test nodes for the graph panel's tests (not compiled into the panel): a source, chains,
//! a variadic input and a Convert node from Mask to Color, so the canvas rules can be tested
//! without real packs (M2).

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

pub static SOURCE: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.source", "Source", "landform")
};
pub static MASK: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    ..NodeSpec::new("t.mask", "Mask Source", "mask")
};
pub static CHAIN: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    primary: Some(("height", "height")),
    maskable: true,
    ..NodeSpec::new("t.chain", "Chain", "erosion")
};
pub static COLOR: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("color", "Colour", PortKind::Color)],
    outputs: &[OutputSpec::new("color", "Colour", PortKind::Color)],
    primary: Some(("color", "color")),
    ..NodeSpec::new("t.color", "Colour Step", "color")
};
pub static TO_COLOR: NodeSpec = NodeSpec {
    tags: &["convert"],
    inputs: &[InputSpec::new("mask", "Mask", PortKind::Mask)],
    outputs: &[OutputSpec::new("color", "Colour", PortKind::Color)],
    ..NodeSpec::new("t.mask_to_color", "Mask to Colour", "color")
};
pub static SCALAR: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("s", "Scalar", PortKind::Scalar)],
    outputs: &[OutputSpec::new("value", "Value", PortKind::Scalar)],
    primary: Some(("s", "value")),
    ..NodeSpec::new("t.scalar", "Scalar In", "landform")
};
pub static VAR: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("items", "Items", PortKind::Height)
        .optional()
        .variadic()],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("t.var", "Variadic", "landform")
};
pub static PATHS: NodeSpec = NodeSpec {
    outputs: &[OutputSpec::new("paths", "Paths", PortKind::Path)],
    locality: terrane_core::spec::Locality::Vector,
    ..NodeSpec::new("t.paths", "Paths", "route")
};

/// A registry with every test node.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    for s in [
        &SOURCE, &MASK, &CHAIN, &COLOR, &TO_COLOR, &SCALAR, &VAR, &PATHS,
    ] {
        r.add(T(s));
    }
    assert!(r.problems().is_empty(), "{:?}", r.problems());
    r
}
