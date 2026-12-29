//! `basic.mask_blend`: `a + (b - a) * t` with `t` from a mask. Pointwise.

use crate::common::{channel0, input_on, map3, unit01};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::float("strength", "Strength", 0.0, 1.0, 1.0)
        .mutation(0.1)
        .help("How much of B is used where the mask is 1. At 0 the result is A."),
    ParamSpec::new("invert", "Invert Mask", ParamKind::Bool { default: false })
        .help("Swap the parts of the mask: B goes where the mask is 0."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Mixes two heights with a mask. Where the mask is 0 you get A, where it is 1 you get B, and in between a smooth mix.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("a", "A", PortKind::Height),
        InputSpec::new("b", "B", PortKind::Height),
        InputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    primary: Some(("a", "height")),
    tags: &["combine"],
    cost: NodeCost {
        ns_per_px: 3.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.mask_blend", "Mask Blend", "mask")
};

/// The blend of one pixel: `t = strength * (invert ? 1 - m : m)` with `m` clamped to `0..1`
/// (NaN counts as 0); `a + (b - a) * t`, exact at `t = 0` and `t = 1`.
#[inline]
pub fn blend(a: f32, b: f32, m: f32, strength: f32, invert: bool) -> f32 {
    let m = unit01(m);
    let t = strength * if invert { 1.0 - m } else { m };
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        a + (b - a) * t
    }
}

/// The Mask Blend node.
pub struct MaskBlend;

impl Node for MaskBlend {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = unit01(ctx.p().float32("strength")?);
        let inv = ctx.p().bool("invert")?;
        let out = {
            let a = input_on(ctx, "a", &r)?;
            let b = input_on(ctx, "b", &r)?;
            let m = input_on(ctx, "mask", &r)?;
            let (a, b, m) = (channel0(&a), channel0(&b), channel0(&m));
            map3(FieldKind::Height, Unit::Metres, &a, &b, &m, |x, y, t| {
                blend(x, y, t, s, inv)
            })?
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
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::Field;
    use terrane_core::params::{ParamValue, Params};
    use terrane_core::region::Region;

    #[test]
    fn blend_ends_and_middle() {
        assert_eq!(blend(1.0, 5.0, 0.0, 1.0, false), 1.0);
        assert_eq!(blend(1.0, 5.0, 1.0, 1.0, false), 5.0);
        assert_eq!(blend(1.0, 5.0, 0.5, 1.0, false), 3.0);
        assert_eq!(blend(1.0, 5.0, 0.5, 0.5, false), 2.0);
        assert_eq!(blend(1.0, 5.0, 1.0, 1.0, true), 1.0);
        assert_eq!(blend(1.0, 5.0, f32::NAN, 1.0, false), 1.0);
        assert_eq!(blend(1.0, 5.0, 3.0, 1.0, false), 5.0);
        // exact ends even for non-finite inputs on the other side
        assert_eq!(blend(1.0, f32::INFINITY, 0.0, 1.0, false), 1.0);
    }

    #[test]
    fn node_blends_fields() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let a = Field::filled(FieldKind::Height, r, 0.0);
        let b = Field::filled(FieldKind::Height, r, 100.0);
        let m = Field::from_fn(FieldKind::Mask, r, |x, _, _| x as f32 / 7.0);
        let p = Params::defaults(PARAMS).with("strength", ParamValue::Float(1.0));
        let mut be = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("a", a)
            .input("b", b)
            .input("mask", m);
        be.run(&MaskBlend).unwrap();
        let o = be.output_field("height").unwrap();
        assert_eq!(o.get(0, 3, 0), Some(0.0));
        assert_eq!(o.get(7, 3, 0), Some(100.0));
        assert!((o.get(3, 3, 0).unwrap() - 300.0 / 7.0).abs() < 1e-3);
    }
}
