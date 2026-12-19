//! `path.path`: the source of curves. Vector.
//!
//! The output is the curves of the `paths` parameter (drawn and edited with the Path tool in the
//! viewport), followed by the curves of the optional `path` input. `closed` can force every curve
//! open or closed. The result does not depend on any region.

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::node::Node;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "paths",
        "Curves",
        ParamKind::Paths {
            closed: None,
            per_knot: &[],
        },
    )
    .help(
        "The curves. Draw and edit them with the Path tool in the viewport. Each knot has a \
         width, a strength and an optional elevation that other nodes read.",
    ),
    ParamSpec::new(
        "closed",
        "Closed",
        ParamKind::Enum {
            options: &[
                ("as_drawn", "As drawn"),
                ("open", "All open"),
                ("closed", "All closed"),
            ],
            default: "as_drawn",
        },
    )
    .help("Keep each curve as drawn, or make every curve open or closed."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Curves you draw in the viewport. Connect them to Region Mask, Distance Field, \
           Profile Sweep, Contour Surface or Flatten Area.",
    params: PARAMS,
    inputs: &[InputSpec::new("path", "Path", PortKind::Path).optional()],
    outputs: &[OutputSpec::new("path", "Path", PortKind::Path)],
    locality: Locality::Vector,
    primary: Some(("path", "path")),
    cost: NodeCost {
        ns_per_px: 0.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("path.path", "Path", "path")
};

/// The curves of the parameter, then of the input, with the closure rule applied.
pub fn compose(p: &Params, input: Option<&PathSet>) -> Result<PathSet, NodeError> {
    let mut set = p.paths("paths")?.clone();
    if let Some(i) = input {
        set.paths.extend(i.paths.iter().cloned());
    }
    match p.choice("closed")? {
        "open" => set.paths.iter_mut().for_each(|c| c.closed = false),
        "closed" => set.paths.iter_mut().for_each(|c| c.closed = true),
        _ => {}
    }
    Ok(set)
}

/// The Path node.
pub struct PathNode;

impl Node for PathNode {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let set = compose(ctx.p(), ctx.paths("path"))?;
        ctx.set("path", set);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::paths::{Knot, PathCurve};
    use terrane_core::region::Region;

    fn one(x: f64) -> PathSet {
        PathSet {
            paths: vec![PathCurve {
                knots: vec![Knot::at(DVec2::new(x, 0.0)), Knot::at(DVec2::new(x, 9.0))],
                ..PathCurve::default()
            }],
        }
    }

    #[test]
    fn parameter_curves_come_first_then_input() {
        let r = Region::on_grid(16.0, 0, 0, 4, 4);
        let p = Params::defaults(PARAMS).with("paths", ParamValue::Paths(one(1.0)));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("path", one(2.0));
        b.run(&PathNode).unwrap();
        let out = b.outputs().get("path").and_then(|d| d.as_paths()).unwrap();
        assert_eq!(out.paths.len(), 2);
        assert_eq!(out.paths[0], one(1.0).paths[0]);
        assert_eq!(out.paths[1], one(2.0).paths[0]);
    }

    #[test]
    fn closure_rule_and_empty_default() {
        let p = Params::defaults(PARAMS)
            .with("paths", ParamValue::Paths(one(1.0)))
            .with("closed", ParamValue::Enum("closed".into()));
        let p = Params::normalize(PARAMS, &p).unwrap();
        assert!(compose(&p, None).unwrap().paths[0].closed);
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        assert!(compose(&p, None).unwrap().paths.is_empty());
        let mut b = MemBackend::new(&SPEC, Region::on_grid(1.0, 0, 0, 2, 2));
        b.run(&PathNode).unwrap();
        assert!(
            b.outputs()
                .get("path")
                .and_then(|d| d.as_paths())
                .unwrap()
                .is_empty()
        );
    }
}
