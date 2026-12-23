//! N08: the compose nodes through the conformance harness with transforms the harness does not
//! randomise (it leaves `Transform2D` and `LayerList` parameters at their defaults).
//!
//! A wrapper node runs the real node with the harness parameters plus a fixed transform or a
//! fixed layer list, so every rule (determinism, tiles at an odd offset, declared regions,
//! cancel, finite at the far corner of a 256K grid ...) runs on a rotated placement. The random
//! parameter sets of the harness still vary the edge mode, the filter and the z values.
//!
//! HL9: Point Stamp with a fixed shape and blend, and once without its Points and Path inputs
//! (the harness connects every input of a spec, so only a spec without them runs the node's own
//! scatter through every rule).
//!
//! HL20: Seamless Tile once per mode (rules 3b and 4 included: it is a Global node).

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::node::InputRequest;
use terrane_core::node::{ConformanceCfg, GlobalState, InputPlan, Node};
use terrane_core::params::{ParamValue, Params, Transform2D};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;
use terrane_pack_compose::{detail_transfer, layer_stack, placement, point_stamp, seamless_tile};
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::{Checker, Rule};

#[derive(Clone, Copy)]
enum Which {
    Placement,
    Stack,
    Detail,
    Stamp,
    StampScatter,
}

/// Point Stamp without the Points and Path inputs: it stamps at its own scatter.
static STAMP_SCATTER_SPEC: NodeSpec = NodeSpec {
    help: "Point Stamp at its own scatter (test wrapper).",
    params: point_stamp::PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("shape", "Shape", PortKind::Height).optional(),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    maskable: true,
    primary: Some(("height", "height")),
    ..NodeSpec::new("compose.point_stamp", "Point Stamp", "Compose")
};

/// The node `which` with `fix` applied to its parameters.
struct Fixed {
    which: Which,
    fix: fn(&mut Params),
}

impl Fixed {
    fn params(&self, p: &Params) -> Params {
        let mut p = p.clone();
        (self.fix)(&mut p);
        p
    }
}

impl Node for Fixed {
    fn spec(&self) -> &'static NodeSpec {
        match self.which {
            Which::Placement => &placement::SPEC,
            Which::Stack => &layer_stack::SPEC,
            Which::Detail => &detail_transfer::SPEC,
            Which::Stamp => &point_stamp::SPEC,
            Which::StampScatter => &STAMP_SCATTER_SPEC,
        }
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        match self.which {
            Which::Detail => detail_transfer::DetailTransfer.halo_m(&self.params(p), px, input),
            _ => 0.0,
        }
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        let p = self.params(p);
        match self.which {
            Which::Placement => placement::Placement.input_regions(&p, out, w),
            Which::Stack => layer_stack::LayerStack.input_regions(&p, out, w),
            Which::Detail => detail_transfer::DetailTransfer.input_regions(&p, out, w),
            Which::Stamp => point_stamp::PointStamp.input_regions(&p, out, w),
            Which::StampScatter => match point_stamp::PointStamp.input_regions(&p, out, w) {
                InputPlan::Explicit(v) => InputPlan::Explicit(own_inputs(v)),
                plan => plan,
            },
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let p = self.params(ctx.p());
        match self.which {
            Which::Placement => placement::eval_with(ctx, &p),
            Which::Stack => layer_stack::eval_with(ctx, &p),
            Which::Detail => detail_transfer::eval_with(ctx, &p),
            Which::Stamp | Which::StampScatter => point_stamp::eval_with(ctx, &p),
        }
    }

    fn conformance(&self) -> ConformanceCfg {
        match self.which {
            Which::Detail => detail_transfer::DetailTransfer.conformance(),
            _ => ConformanceCfg::for_locality(self.spec().locality),
        }
    }
}

/// The requests of the inputs [`STAMP_SCATTER_SPEC`] has.
fn own_inputs(v: Vec<InputRequest>) -> Vec<InputRequest> {
    v.into_iter()
        .filter(|q| STAMP_SCATTER_SPEC.inputs.iter().any(|i| i.id == q.input))
        .collect()
}

fn t2(translate: [f64; 2], rotate_deg: f64, scale: [f64; 2]) -> ParamValue {
    ParamValue::Transform2D(Transform2D {
        translate,
        rotate_deg,
        scale,
    })
}

fn check(which: Which, fix: fn(&mut Params), what: &str) {
    let node: Arc<dyn Node> = Arc::new(Fixed { which, fix });
    let rep = Checker::new(node).tier(Tier::from_env()).run();
    println!("{what}\n{}", rep.summary());
    assert!(rep.is_ok(), "{what}\n{}", rep.summary());
    for r in [
        Rule::Determinism,
        Rule::TilesA,
        Rule::DeclaredRegions,
        Rule::Finite,
    ] {
        assert!(rep.passed(r), "{what}: rule {r:?} did not run");
    }
}

/// The definition of done: a 45-degree Placement is tile-invariant and declares its regions.
#[test]
fn placement_at_45_degrees_is_tile_invariant_and_declares_its_regions() {
    check(
        Which::Placement,
        |p| p.set("transform", t2([1234.5, -321.0], 45.0, [1.0, 1.0])),
        "Placement 45 degrees",
    );
}

#[test]
fn placement_turned_and_shrunk_reads_a_coarser_level() {
    check(
        Which::Placement,
        |p| p.set("transform", t2([-2000.0, 900.0], 30.0, [0.4, 0.7])),
        "Placement 30 degrees, scale 0.4 x 0.7",
    );
}

#[test]
fn placement_turned_and_enlarged_with_wrap() {
    check(
        Which::Placement,
        |p| {
            p.set("transform", t2([5000.0, 5000.0], -110.0, [2.5, -1.5]));
            p.set("edge", ParamValue::Enum("wrap".into()));
        },
        "Placement -110 degrees, scale 2.5 x -1.5, wrap",
    );
}

fn item(set: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::defaults(layer_stack::ITEM);
    for (k, v) in set {
        p.set(*k, v.clone());
    }
    p
}

fn e(s: &str) -> ParamValue {
    ParamValue::Enum(s.into())
}

#[test]
fn layer_stack_with_turned_layers() {
    check(
        Which::Stack,
        |p| {
            p.set(
                "layers",
                ParamValue::List(vec![
                    item(&[
                        ("transform", t2([800.0, -400.0], 45.0, [1.0, 1.0])),
                        ("mode", e("max")),
                    ]),
                    item(&[
                        ("transform", t2([-3000.0, 2500.0], -30.0, [0.6, 1.2])),
                        ("mode", e("smooth_max")),
                        ("edge", e("cut")),
                        ("opacity", ParamValue::Float(0.7)),
                    ]),
                ]),
            );
        },
        "Layer Stack: 45 degrees max, -30 degrees smooth max cut",
    );
}

#[test]
fn layer_stack_with_mirror_and_wrap() {
    check(
        Which::Stack,
        |p| {
            p.set(
                "layers",
                ParamValue::List(vec![
                    item(&[
                        ("transform", t2([7000.0, 0.0], 90.0, [1.5, 1.5])),
                        ("mode", e("smooth_min")),
                        ("edge", e("mirror")),
                    ]),
                    item(&[
                        ("transform", t2([0.0, -6000.0], 200.0, [1.0, 0.8])),
                        ("mode", e("subtract")),
                        ("edge", e("wrap")),
                        ("z_scale", ParamValue::Float(0.3)),
                    ]),
                ]),
            );
            p.set("filter", e("bilinear"));
        },
        "Layer Stack: mirror and wrap",
    );
}

/// The definition of done: Detail Transfer in Add mode keeps the target mean with
/// match_amplitude 1 and slope_adapt 1 (rule 8 of the harness on a compact hill, with these
/// settings in every parameter set; the random sets still vary scale, gain and mode).
#[test]
fn detail_transfer_keeps_volume_with_match_and_slope_adapt() {
    let node: Arc<dyn Node> = Arc::new(Fixed {
        which: Which::Detail,
        fix: |p| {
            p.set("match_amplitude", ParamValue::Float(1.0));
            p.set("slope_adapt", ParamValue::Float(1.0));
        },
    });
    let rep = Checker::new(node).tier(Tier::from_env()).run();
    println!("Detail Transfer, match 1, slope adapt 1\n{}", rep.summary());
    assert!(rep.is_ok(), "{}", rep.summary());
    assert!(rep.passed(Rule::Volume), "{}", rep.summary());
}

/// HL9: craters joined by Max at the fixture points and along the fixture paths.
#[test]
fn point_stamp_craters_with_max() {
    check(
        Which::Stamp,
        |p| {
            p.set("shape", e("crater"));
            p.set("blend", e("max"));
        },
        "Point Stamp: crater, max",
    );
}

/// HL9: the Shape input stamped with Add (fixed order) at points and along paths.
#[test]
fn point_stamp_input_shape_with_add() {
    check(
        Which::Stamp,
        |p| {
            p.set("shape", e("input"));
            p.set("blend", e("add"));
            p.set("source", ParamValue::Vec2([-1500.0, 2200.0]));
        },
        "Point Stamp: input shape, add",
    );
}

/// HL9: islands at the node's own scatter (no Points or Path input).
#[test]
fn point_stamp_islands_at_its_own_scatter() {
    check(
        Which::StampScatter,
        |p| {
            p.set("shape", e("island"));
            p.set("blend", e("max"));
        },
        "Point Stamp: islands at its own scatter",
    );
}

/// HL20: Seamless Tile with a fixed mode (the harness randomises border and feather). The node
/// runs as it is (it has a `prepare`), so the mode is fixed through a wrapper that forwards
/// every method.
struct SeamlessFixed(&'static str);

impl SeamlessFixed {
    fn params(&self, p: &Params) -> Params {
        let mut p = p.clone();
        p.set("mode", e(self.0));
        p
    }
}

impl Node for SeamlessFixed {
    fn spec(&self) -> &'static NodeSpec {
        &seamless_tile::SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        seamless_tile::SeamlessTile.input_regions(&self.params(p), out, w)
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let p = self.params(ctx.p());
        let settings = seamless_tile::Settings::from_params(&p)?;
        seamless_tile::prepare_with(ctx, &settings)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        seamless_tile::SeamlessTile.eval(ctx)
    }

    fn conformance(&self) -> ConformanceCfg {
        seamless_tile::SeamlessTile.conformance()
    }
}

fn check_seamless(mode: &'static str) {
    let node: Arc<dyn Node> = Arc::new(SeamlessFixed(mode));
    let rep = Checker::new(node).tier(Tier::from_env()).run();
    println!("Seamless Tile: {mode}\n{}", rep.summary());
    assert!(rep.is_ok(), "{mode}\n{}", rep.summary());
    for r in [
        Rule::Determinism,
        Rule::TilesA,
        Rule::TilesB,
        Rule::Coherence,
        Rule::DeclaredRegions,
        Rule::Finite,
    ] {
        assert!(rep.passed(r), "{mode}: rule {r:?} did not run");
    }
}

#[test]
fn seamless_tile_cross_fade() {
    check_seamless("cross_fade");
}

#[test]
fn seamless_tile_best_cut() {
    check_seamless("best_cut");
}
