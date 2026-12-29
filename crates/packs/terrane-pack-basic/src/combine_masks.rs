//! `basic.combine_masks`: joins two or more masks into one. Pointwise.
//!
//! With masks `m0, m1, …` clamped to `0..1` (NaN counts as 0), in slot order:
//!
//! - **Union**: `max(m0, m1, …)`, so an area stays when one of the masks has it.
//! - **Overlap**: `min(m0, m1, …)`.
//! - **Subtract**: `min(m0, 1 - max(m1, …))`, the difference that belongs to max and min: a soft
//!   edge of a removed mask leaves a soft edge.
//! - **Average**: the mean value.
//!
//! An empty slot does not count: Overlap and Average then see only the wires that are there, and
//! the first mask of Subtract is the lowest slot with a wire. That is also the mask that a
//! bypassed node passes on. Without a wire the mask is 0 everywhere.

use crate::common::{channel0, map1, map2, on_region, unit01};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec, UiHint};
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

const OPERATIONS: &[(&str, &str)] = &[
    ("union", "Union"),
    ("overlap", "Overlap"),
    ("subtract", "Subtract"),
    ("average", "Average"),
];

static PARAMS: &[ParamSpec] = &[ParamSpec::new(
    "operation",
    "Operation",
    ParamKind::Enum {
        options: OPERATIONS,
        default: "union",
    },
)
.ui(UiHint::Dropdown)
.help("Union keeps all areas. Overlap keeps only the areas that all masks have. Subtract removes the other masks from the first one. Average takes the mean value.")];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Joins two or more masks into one.",
    params: PARAMS,
    inputs: &[InputSpec::new("masks", "Masks", PortKind::Mask).variadic()],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    primary: Some(("masks", "mask")),
    tags: &["combine"],
    cost: NodeCost {
        ns_per_px: 2.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.combine_masks", "Combine Masks", "mask")
};

/// The Combine Masks node.
pub struct CombineMasks;

impl Node for CombineMasks {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let operation = ctx.p().choice("operation")?.to_string();
        let join = |a: &Field, b: &Field, f: fn(f32, f32) -> f32| {
            map2(FieldKind::Mask, Unit::None, a, b, f)
        };
        // the clamped masks, one by one, into `acc`
        let mut acc: Option<Field> = None;
        let masks = ctx.fields("masks");
        for (i, m) in masks.iter().enumerate() {
            ctx.cancelled()?;
            let m = on_region(m, &r)?;
            let m = map1(FieldKind::Mask, Unit::None, &channel0(&m), unit01);
            acc = Some(match (acc, operation.as_str()) {
                (None, _) => m,
                (Some(a), "union") => join(&a, &m, f32::max)?,
                (Some(a), "overlap") => join(&a, &m, f32::min)?,
                (Some(a), "subtract") => join(&a, &m, |a, m| a.min(1.0 - m))?,
                (Some(a), "average") => {
                    // the running mean: `a` holds the mean of the `i` masks before this one
                    let share = 1.0 / (i + 1) as f32;
                    map2(FieldKind::Mask, Unit::None, &a, &m, |a, m| {
                        unit01(a + (m - a) * share)
                    })?
                }
                (Some(_), other) => {
                    return Err(NodeError::bad_param("operation", other));
                }
            });
        }
        let out = acc.unwrap_or_else(|| ctx.alloc(FieldKind::Mask));
        ctx.set("mask", out);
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

    /// The result of `operation` on the values of each wire (slot and value of every pixel).
    fn run(operation: &str, wires: &[(u32, [f32; 4])]) -> [f32; 4] {
        let r = Region::on_grid(1.0, 0, 0, 4, 1);
        let p = Params::defaults(PARAMS).with("operation", ParamValue::Enum(operation.into()));
        let mut be = MemBackend::new(&SPEC, r).with_params(&p).unwrap();
        for (slot, v) in wires {
            let f = Field::from_fn(FieldKind::Mask, r, |x, _, _| v[x as usize]);
            be = be.input_at("masks", *slot, f);
        }
        be.run(&CombineMasks).unwrap();
        be.output_field("mask").unwrap().data().try_into().unwrap()
    }

    const A: [f32; 4] = [0.0, 1.0, 0.5, 0.25];
    const B: [f32; 4] = [1.0, 1.0, 0.25, 0.5];
    const C: [f32; 4] = [0.5, 0.25, 0.0, 0.75];

    #[test]
    fn two_masks_have_exact_values() {
        let w = [(0, A), (1, B)];
        assert_eq!(run("union", &w), [1.0, 1.0, 0.5, 0.5]);
        assert_eq!(run("overlap", &w), [0.0, 1.0, 0.25, 0.25]);
        assert_eq!(run("subtract", &w), [0.0, 0.0, 0.5, 0.25]);
        assert_eq!(run("average", &w), [0.5, 1.0, 0.375, 0.375]);
    }

    #[test]
    fn three_masks_have_exact_values() {
        let w = [(0, A), (1, B), (2, C)];
        assert_eq!(run("union", &w), [1.0, 1.0, 0.5, 0.75]);
        assert_eq!(run("overlap", &w), [0.0, 0.25, 0.0, 0.25]);
        assert_eq!(run("subtract", &w), [0.0, 0.0, 0.5, 0.25]);
        let mean = run("average", &w);
        for (got, want) in mean.iter().zip([0.5, 0.75, 0.25, 0.5]) {
            assert!((got - want).abs() < 1e-6, "{mean:?}");
        }
    }

    /// An empty slot does not count, also not as "a mask of zeros".
    #[test]
    fn empty_slots_do_not_count() {
        for op in ["union", "overlap", "subtract", "average"] {
            assert_eq!(
                run(op, &[(0, A), (3, B)]),
                run(op, &[(0, A), (1, B)]),
                "{op}"
            );
            // the first mask of Subtract is the first wire
            assert_eq!(
                run(op, &[(2, A), (3, B)]),
                run(op, &[(0, A), (1, B)]),
                "{op}"
            );
            assert_eq!(run(op, &[(1, A)]), A, "{op}");
            assert_eq!(run(op, &[]), [0.0; 4], "{op}");
        }
    }

    #[test]
    fn values_outside_the_range_and_nan_are_safe() {
        let odd = [f32::NAN, 7.0, -3.0, f32::INFINITY];
        assert_eq!(run("union", &[(0, odd)]), [0.0, 1.0, 0.0, 1.0]);
        for op in ["union", "overlap", "subtract", "average"] {
            let v = run(op, &[(0, odd), (1, C), (2, odd)]);
            assert!(v.iter().all(|x| (0.0..=1.0).contains(x)), "{op}: {v:?}");
        }
    }
}
