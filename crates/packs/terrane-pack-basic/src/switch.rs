//! `basic.switch`: picks one of several heights by index (HL14). Pointwise pass-through.
//!
//! Index 1 picks A, index 2 picks B, and index 3 and up pick the wires of More in their order
//! (an index past the last wire picks the last wire and warns). An empty slot of More keeps its
//! number, so a wire that you remove does not move the wires after it. The index of an empty
//! slot picks the next wire and warns.
//! Only the picked input is planned and computed (the node declares only that input region), and
//! its field is handed on without a copy. Own design after the switch nodes of common node
//! editors (plan.json HL14).

use crate::wire_point::{PASS_THROUGH_COST, hand_on};
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Combine, InputSpec, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// The most inputs a Switch can pick from: A, B and 62 wires of More (a limit for the index
/// slider, far above any graph drawn by hand).
pub const MAX_INPUTS: i64 = 64;

/// Index of the first wire of More (1 = A, 2 = B).
const FIRST_MORE_INDEX: i64 = 3;

static PARAMS: &[ParamSpec] = &[ParamSpec::new(
    "index",
    "Index",
    ParamKind::Int {
        min: 1,
        max: MAX_INPUTS,
        default: 1,
    },
)
.help("Which input goes out: 1 is A, 2 is B, 3 and up are the wires of More in their order.")];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Picks one of several heights by its index and passes it on unchanged. Use it to compare versions of a graph quickly.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("a", "A", PortKind::Height).combine(Combine::Own),
        InputSpec::new("b", "B", PortKind::Height)
            .optional()
            .combine(Combine::Own),
        InputSpec::new("more", "More", PortKind::Height)
            .optional()
            .variadic(),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    primary: Some(("a", "height")),
    tags: &["combine"],
    cost: PASS_THROUGH_COST,
    ..NodeSpec::new("basic.switch", "Switch", "basic")
};

/// The input a Switch index picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    A,
    B,
    /// The wire of More in this slot (0 = the first one).
    More(usize),
}

impl Pick {
    /// The pick of the node's `index` parameter.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let index = p.int("index")?;
        Ok(match index {
            i64::MIN..=1 => Pick::A,
            2 => Pick::B,
            i => Pick::More(usize::try_from(i - FIRST_MORE_INDEX).unwrap_or(0)),
        })
    }

    /// The input id that holds the pick.
    pub fn input(self) -> &'static str {
        match self {
            Pick::A => "a",
            Pick::B => "b",
            Pick::More(_) => "more",
        }
    }
}

/// The Switch node.
pub struct Switch;

impl Node for Switch {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        let input = Pick::from_params(p).map_or("a", Pick::input);
        InputPlan::Explicit(vec![InputRequest {
            input,
            region: out,
            lod: 0,
        }])
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let pick = Pick::from_params(ctx.p())?;
        let picked = picked_field(ctx, pick)?;
        hand_on(ctx, picked, "height")
    }
}

/// The field of the picked input, or an error that names the missing wire. The index of an empty
/// slot of More picks the next wire, and one past the last wire picks the last, with a warning.
fn picked_field(ctx: &mut EvalCtx, pick: Pick) -> Result<Arc<Field>, NodeError> {
    let wires = ctx.slot_fields(pick.input());
    let picked = match pick {
        Pick::More(slot) => {
            let next = wires.range(slot..).next();
            match next.or_else(|| wires.last_key_value()) {
                Some((&found, _)) if found > slot => ctx.warn(format!(
                    "Index asks for wire {} of More, which is empty; wire {} is used",
                    slot + 1,
                    found + 1
                )),
                Some((&found, _)) if found < slot => ctx.warn(format!(
                    "Index asks for wire {} of More, which has {} wires; the last one is used",
                    slot + 1,
                    wires.len()
                )),
                _ => {}
            }
            next.or_else(|| wires.last_key_value())
        }
        Pick::A | Pick::B => wires.first_key_value(),
    };
    picked.map(|(_, f)| f.clone()).ok_or_else(|| match pick {
        Pick::A => NodeError::MissingInput("a".into()),
        Pick::B => unwired("B is not connected"),
        Pick::More(_) => unwired("More is not connected"),
    })
}

/// The error of an index that picks an input without a wire.
fn unwired(what: &str) -> NodeError {
    NodeError::bad_param("index", format!("{what}; connect it or pick another index"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;

    fn region() -> Region {
        Region::on_grid(1.0, 0, 0, 4, 4)
    }

    fn flat(v: f32) -> Arc<Field> {
        Arc::new(Field::from_fn(FieldKind::Height, region(), |_, _, _| v))
    }

    fn params(index: i64) -> Params {
        Params::defaults(PARAMS).with("index", ParamValue::Int(index))
    }

    /// A Switch with A = 1, B = 2 and More = 3, 4.
    fn run(index: i64) -> Result<f32, NodeError> {
        let mut b = MemBackend::new(&SPEC, region())
            .with_params(&params(index))?
            .input("a", flat(1.0))
            .input("b", flat(2.0))
            .input("more", flat(3.0))
            .input("more", flat(4.0));
        b.run(&Switch)?;
        let f = b.output_field("height").unwrap();
        Ok(f.data()[0])
    }

    #[test]
    fn the_index_picks_a_then_b_then_the_wires_of_more() {
        assert_eq!(run(1).unwrap(), 1.0);
        assert_eq!(run(2).unwrap(), 2.0);
        assert_eq!(run(3).unwrap(), 3.0);
        assert_eq!(run(4).unwrap(), 4.0);
    }

    #[test]
    fn an_index_past_the_last_wire_of_more_picks_the_last_wire() {
        assert_eq!(run(5).unwrap(), 4.0);
        assert_eq!(run(MAX_INPUTS).unwrap(), 4.0);
    }

    #[test]
    fn an_index_without_a_wire_names_the_fix() {
        let mut b = MemBackend::new(&SPEC, region())
            .with_params(&params(3))
            .unwrap()
            .input("a", flat(1.0));
        let e = b.run(&Switch).unwrap_err().to_string();
        assert!(e.contains("More is not connected"), "{e}");
        let mut b = MemBackend::new(&SPEC, region())
            .with_params(&params(2))
            .unwrap()
            .input("a", flat(1.0));
        let e = b.run(&Switch).unwrap_err().to_string();
        assert!(e.contains("B is not connected"), "{e}");
    }

    #[test]
    fn only_the_picked_input_is_planned() {
        let w = WorldInfo::default();
        for (index, input) in [(1, "a"), (2, "b"), (7, "more")] {
            let InputPlan::Explicit(v) = Switch.input_regions(&params(index), region(), &w) else {
                panic!("explicit plan");
            };
            assert_eq!(v.len(), 1);
            assert_eq!(v[0].input, input);
            assert_eq!(v[0].region, region());
        }
    }

    #[test]
    fn the_picked_field_is_shared_not_copied() {
        let a = flat(1.0);
        let mut b = MemBackend::new(&SPEC, region()).input("a", a.clone());
        b.run(&Switch).unwrap();
        assert!(Arc::ptr_eq(b.output_field("height").unwrap(), &a));
    }
}
