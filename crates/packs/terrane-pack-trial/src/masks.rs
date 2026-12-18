//! `trial.masks`: the Masks trial node. Passes the input mask set through on the request region;
//! with `invert` every mask becomes `1 - m`. Keys (fixed and open `user.*`) are kept as they are.

use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::maskset::MaskSet;
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[ParamSpec::new(
    "invert",
    "Invert",
    ParamKind::Bool { default: false },
)];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial Masks node: passes a mask set through (optionally inverted).",
    params: PARAMS,
    inputs: &[InputSpec::new("masks", "Masks", PortKind::Masks)],
    outputs: &[OutputSpec::new("masks", "Masks", PortKind::Masks)],
    primary: Some(("masks", "masks")),
    ..NodeSpec::new("trial.masks", "Trial Masks", "trial")
};

/// Every mask of `set` cropped to `r`, inverted if asked.
pub fn pass(set: &MaskSet, r: &Region, invert: bool) -> Result<MaskSet, NodeError> {
    let mut out = MaskSet::default();
    for (k, f) in &set.maps {
        let mut c: Field = f.crop(r)?;
        if invert {
            for v in c.data_mut() {
                *v = 1.0 - *v;
            }
        }
        out.insert(k.clone(), Arc::new(c))?;
    }
    Ok(out)
}

/// The Masks trial node.
pub struct TrialMasks;

impl Node for TrialMasks {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let invert = ctx.p().bool("invert")?;
        let set = ctx
            .masks("masks")
            .ok_or_else(|| NodeError::MissingInput("masks".into()))?;
        let out = pass(set, &r, invert)?;
        ctx.set("masks", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::FieldKind;
    use terrane_core::params::{ParamValue, Params};

    #[test]
    fn passes_and_inverts_every_key() {
        let big = Region::on_grid(1.0, -2, -2, 8, 8);
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut set = MaskSet::default();
        set.insert("snow", Arc::new(Field::filled(FieldKind::Mask, big, 0.25)))
            .unwrap();
        set.insert(
            "user.trial.a",
            Arc::new(Field::filled(FieldKind::Mask, big, 1.0)),
        )
        .unwrap();
        let p = pass(&set, &r, false).unwrap();
        assert_eq!(p.keys().collect::<Vec<_>>(), vec!["snow", "user.trial.a"]);
        assert!(p.maps.values().all(|f| f.region == r));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&Params::defaults(PARAMS).with("invert", ParamValue::Bool(true)))
            .unwrap()
            .input("masks", set);
        b.run(&TrialMasks).unwrap();
        let m = b.outputs().get("masks").and_then(|d| d.as_masks()).unwrap();
        assert!(m.get("snow").unwrap().data().iter().all(|v| *v == 0.75));
        assert!(
            m.get("user.trial.a")
                .unwrap()
                .data()
                .iter()
                .all(|v| *v == 0.0)
        );
    }

    #[test]
    fn missing_input_is_an_error() {
        let mut b = MemBackend::new(&SPEC, Region::on_grid(1.0, 0, 0, 2, 2));
        assert!(matches!(
            b.run(&TrialMasks),
            Err(NodeError::MissingInput(_))
        ));
    }
}
