//! `basic.invert`: turns heights upside down. Pointwise, maskable.
//!
//! `around = world`: `out = (low + high) - h` with the world's height range, so the range maps
//! onto itself. `around = value`: `out = 2 * pivot - h` (a mirror at the pivot height).

use crate::common::{channel0, input_on, map1, number};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params, UiHint};
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

const AROUND: &[(&str, &str)] = &[("world", "World height range"), ("value", "Pivot height")];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "around",
        "Around",
        ParamKind::Enum {
            options: AROUND,
            default: "world",
        },
    )
    .ui(UiHint::Segmented)
    .help("World height range swaps the lowest and highest height of the world. Pivot height mirrors the heights at one height."),
    number(
        "pivot",
        "Pivot",
        (-16_384.0, 16_384.0),
        (0.0, 4096.0),
        2048.0,
        Unit::Metres,
    )
    .visible_when(Cond::Is {
        param: "around",
        value: CondValue::Enum("value"),
    })
    .help("Heights at the pivot stay where they are."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Turns heights upside down: peaks become pits and valleys become ridges.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 2.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.invert", "Invert", "basic")
};

/// The sum `s` of `out = s - h`.
pub fn mirror_sum(p: &Params, w: &WorldInfo) -> Result<f32, NodeError> {
    match p.choice("around")? {
        "world" => Ok(w.height_range.0 + w.height_range.1),
        "value" => Ok(2.0 * p.float32("pivot")?),
        a => Err(NodeError::bad_param("around", format!("unknown `{a}`"))),
    }
}

/// The Invert node.
pub struct Invert;

impl Node for Invert {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = mirror_sum(ctx.p(), ctx.world())?;
        let out = {
            let h = input_on(ctx, "height", &r)?;
            map1(FieldKind::Height, Unit::Metres, &channel0(&h), |v| s - v)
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

    #[test]
    fn mirror_sums() {
        let w = WorldInfo::default();
        let p = Params::defaults(PARAMS);
        assert_eq!(mirror_sum(&p, &w).unwrap(), 4096.0);
        let p = p
            .with("around", ParamValue::Enum("value".into()))
            .with("pivot", ParamValue::Float(100.0));
        assert_eq!(mirror_sum(&p, &w).unwrap(), 200.0);
        let p = p.with("around", ParamValue::Enum("x".into()));
        assert!(mirror_sum(&p, &w).is_err());
    }
}
