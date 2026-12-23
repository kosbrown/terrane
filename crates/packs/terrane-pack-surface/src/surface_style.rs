//! `surface.surface_style`: Surface Style. One node that stands for a short chain of the other
//! surface nodes (plan 3.6), with the action Expand that replaces it by that chain.
//!
//! # Styles
//!
//! With `s` = Scale (metres) and `a` = Age (0..1):
//!
//! | Style | Chain |
//! |---|---|
//! | Layered rock | Rock Layers (thickness s, risers sharper when young) -> Deposit Smooth (radius s (0.3 + 1.5 a)) -> Fine Detail (scale 0.75 s) |
//! | Jointed rock | Rock Joints (spacing 1.5 s, cracks 0.08 s wide) -> Fine Detail (scale 0.5 s) |
//! | Weathered | Rock Joints (three sets, spacing 1.2 s, wider cracks with age) -> Deposit Smooth (radius s (0.4 + 1.6 a)) -> Fine Detail |
//! | Sediment-soft | Step Terraces (step 0.4 s, soft) -> Deposit Smooth (radius s (0.8 + 2 a)) -> Fine Detail (small) |
//! | Alpine | Rock Joints (spacing 2 s, long joints, tilted blocks) -> Fine Detail (ridged, 1.2 s) |
//! | Desert rock | Rock Layers (thickness 0.8 s, many hard layers) -> Rock Joints (spacing 3 s) -> Deposit Smooth (radius s (0.2 + a)) |
//!
//! Strength, Keep scale and the limits of Surface Style are given to every stage; each stage
//! gets its own seed from the style's seed. [`stages`] makes the stage parameters (normalised
//! by the stage's own spec), and the node evaluates them as one chain ([`crate::rule`]), which
//! gives the same bits as the stages wired as separate nodes. The Expand action returns
//! [`expand_replacement`] (the node replaced by the chain, rewired) when the app gives it its
//! node and graph (`ActionCtx::target`), else [`expand_patch`] (the unwired chain).

use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::graph::{Edge, GraphDoc, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef};
use terrane_core::node::{ActionResult, ConformanceCfg, InputPlan, Node};
use terrane_core::ops::hash::combine_seeds;
use terrane_core::params::{ParamKind, ParamSpec, ParamValue, Params};
use terrane_core::region::Region;
use terrane_core::spec::{ActionNeeds, ActionSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::{COMMON, Common, cost, metres_log, number};
use crate::rule::{self, Chain, Stage, SurfaceOp};
use crate::{deposit_smooth, fine_detail, rock_joints, rock_layers, step_terraces};

/// The style option ids and labels (docs/names.md).
pub static STYLES: &[(&str, &str)] = &[
    ("layered_rock", "Layered rock"),
    ("jointed_rock", "Jointed rock"),
    ("weathered", "Weathered"),
    ("sediment_soft", "Sediment-soft"),
    ("alpine", "Alpine"),
    ("desert_rock", "Desert rock"),
];

/// The id of the Expand action.
pub const EXPAND: &str = "expand";

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "style",
        "Style",
        ParamKind::Enum {
            options: STYLES,
            default: "layered_rock",
        },
    )
    .group("Style")
    .mutation(0.1)
    .help("The kind of rock surface."),
    metres_log("scale", "Scale", (2.0, 2000.0), (10.0, 200.0), 40.0)
        .group("Style")
        .mutation(0.2)
        .help("Size of the main features (layer thickness, joint spacing), in metres."),
    number(
        "age",
        "Age",
        (0.0, 1.0),
        (0.0, 1.0),
        0.3,
        terrane_core::field::Unit::None,
    )
    .group("Style")
    .mutation(0.2)
    .help("Older surfaces are softer: sharp edges wear down and loose material fills the hollows."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Style")
        .help("Picks another random pattern."),
    COMMON[0],
    COMMON[1],
    COMMON[2],
    COMMON[3],
    COMMON[4],
    COMMON[5],
];

static ACTIONS: &[ActionSpec] = &[ActionSpec {
    id: EXPAND,
    label: "Expand",
    help: "Replaces this node by the chain of surface nodes it stands for, with the same settings, so each step can be changed.",
    needs: ActionNeeds::NOTHING,
}];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Gives the ground a rock surface in one step: layered, jointed, weathered, soft sediment, alpine or desert rock. Expand turns it into the chain of nodes it stands for. The average height is kept.",
    params: PARAMS,
    inputs: crate::common::INPUTS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    actions: ACTIONS,
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: cost(8900.0), // Q1b: measured, docs/perf/final/node-costs.json
    // 2: its Deposit Smooth stage has a bounded working area; the M2 contract verifier.
    impl_version: 2,
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("surface.surface_style", "Surface Style", "surface")
};

fn f(v: f64) -> ParamValue {
    ParamValue::Float(v)
}

/// A style of [`STYLES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    LayeredRock,
    JointedRock,
    Weathered,
    SedimentSoft,
    Alpine,
    DesertRock,
}

impl Style {
    /// The style of an option id of [`STYLES`].
    pub fn from_id(id: &str) -> Result<Self, NodeError> {
        Ok(match id {
            "layered_rock" => Style::LayeredRock,
            "jointed_rock" => Style::JointedRock,
            "weathered" => Style::Weathered,
            "sediment_soft" => Style::SedimentSoft,
            "alpine" => Style::Alpine,
            "desert_rock" => Style::DesertRock,
            other => {
                return Err(NodeError::bad_param(
                    "style",
                    format!("unknown style `{other}`"),
                ));
            }
        })
    }
}

/// The parameters a style sets on one stage.
type Set = Vec<(&'static str, ParamValue)>;
/// A stage of a recipe: its spec and the parameters the style sets.
type RawStage = (&'static NodeSpec, Set);

fn layers(set: Set) -> RawStage {
    (&rock_layers::SPEC, set)
}
fn joints(set: Set) -> RawStage {
    (&rock_joints::SPEC, set)
}
fn smooth(set: Set) -> RawStage {
    (&deposit_smooth::SPEC, set)
}
fn detail(set: Set) -> RawStage {
    (&fine_detail::SPEC, set)
}
fn terraces(set: Set) -> RawStage {
    (&step_terraces::SPEC, set)
}

/// The stages of the style: `(spec, normalised params)` in order.
pub fn stages(p: &Params) -> Result<Vec<(&'static NodeSpec, Params)>, NodeError> {
    let style_id = p.choice("style")?;
    let s = p.float("scale")?;
    if !(s.is_finite() && s > 0.0) {
        return Err(NodeError::bad_param("scale", "must be positive"));
    }
    let a = p.float("age")?.clamp(0.0, 1.0);
    let seed = p.seed("seed")?;
    let raw = match Style::from_id(style_id)? {
        Style::LayeredRock => layered_rock_stages(s, a),
        Style::JointedRock => jointed_rock_stages(s),
        Style::Weathered => weathered_stages(s, a),
        Style::SedimentSoft => sediment_soft_stages(s, a),
        Style::Alpine => alpine_stages(s, a),
        Style::DesertRock => desert_rock_stages(s, a),
    };
    normalize_stages(raw, p, seed)
}

/// The recipes below take the scale `s` (metres) and the age `a` (0..1); their numbers are the
/// recipe data of the table in the module docs.
fn layered_rock_stages(s: f64, a: f64) -> Vec<RawStage> {
    vec![
        layers(vec![
            ("thickness", f(s)),
            ("variation", f(0.5)),
            ("hard_ratio", f(0.45)),
            ("riser", f(0.85 - 0.4 * a)),
            ("tilt", f(4.0)),
            ("fold_amount", f(1.5 * s)),
            ("fold_scale", f(60.0 * s)),
            ("distortion", f(0.2 * s)),
        ]),
        smooth(vec![
            ("radius", f(s * (0.3 + 1.5 * a))),
            ("slope_limit", f(30.0)),
        ]),
        detail(vec![
            ("scale", f(0.75 * s)),
            ("amplitude", f(0.04 * s)),
            ("slope_scale", f(0.8)),
        ]),
    ]
}

fn jointed_rock_stages(s: f64) -> Vec<RawStage> {
    vec![
        joints(vec![
            ("sets", ParamValue::Int(2)),
            ("spacing", f(1.5 * s)),
            ("stretch", f(3.0)),
            ("crack_width", f(0.08 * s)),
            ("crack_depth", f(0.12 * s)),
            ("block_offset", f(0.08 * s)),
            ("block_tilt", f(4.0)),
        ]),
        detail(vec![("scale", f(0.5 * s)), ("amplitude", f(0.03 * s))]),
    ]
}

fn weathered_stages(s: f64, a: f64) -> Vec<RawStage> {
    vec![
        joints(vec![
            ("sets", ParamValue::Int(3)),
            ("set_angle", f(60.0)),
            ("spacing", f(1.2 * s)),
            ("stretch", f(2.0)),
            ("crack_width", f(0.12 * s * (1.0 + a))),
            ("crack_depth", f(0.1 * s)),
            ("block_offset", f(0.05 * s)),
            ("block_tilt", f(6.0)),
        ]),
        smooth(vec![
            ("radius", f(s * (0.4 + 1.6 * a))),
            ("slope_limit", f(35.0)),
        ]),
        detail(vec![
            ("scale", f(0.6 * s)),
            ("amplitude", f(0.03 * s)),
            ("roughness", f(0.6)),
        ]),
    ]
}

fn sediment_soft_stages(s: f64, a: f64) -> Vec<RawStage> {
    vec![
        terraces(vec![
            ("step", f(0.4 * s)),
            ("sharpness", f(0.1 + 0.3 * (1.0 - a))),
            ("level_noise", f(0.15 * s)),
            ("noise_scale", f(15.0 * s)),
        ]),
        smooth(vec![
            ("radius", f(s * (0.8 + 2.0 * a))),
            ("slope_limit", f(25.0)),
        ]),
        detail(vec![
            ("scale", f(0.4 * s)),
            ("amplitude", f(0.01 * s)),
            ("slope_scale", f(0.3)),
        ]),
    ]
}

fn alpine_stages(s: f64, a: f64) -> Vec<RawStage> {
    vec![
        joints(vec![
            ("sets", ParamValue::Int(2)),
            ("spacing", f(2.0 * s)),
            ("stretch", f(4.0)),
            ("crack_width", f(0.1 * s)),
            ("crack_depth", f(0.2 * s)),
            ("block_offset", f(0.15 * s)),
            ("block_tilt", f(10.0)),
        ]),
        detail(vec![
            ("kind", ParamValue::Enum("ridged".into())),
            ("scale", f(1.2 * s)),
            ("amplitude", f(0.1 * s * (1.0 - 0.5 * a))),
            ("slope_scale", f(1.0)),
        ]),
    ]
}

fn desert_rock_stages(s: f64, a: f64) -> Vec<RawStage> {
    vec![
        layers(vec![
            ("thickness", f(0.8 * s)),
            ("hard_ratio", f(0.6)),
            ("riser", f(0.95 - 0.3 * a)),
            ("tilt", f(2.0)),
            ("fold_amount", f(0.5 * s)),
            ("fold_scale", f(80.0 * s)),
            ("distortion", f(0.1 * s)),
        ]),
        joints(vec![
            ("sets", ParamValue::Int(2)),
            ("spacing", f(3.0 * s)),
            ("stretch", f(1.5)),
            ("crack_width", f(0.06 * s)),
            ("crack_depth", f(0.15 * s)),
            ("block_offset", f(0.02 * s)),
            ("block_tilt", f(1.0)),
        ]),
        smooth(vec![("radius", f(s * (0.2 + a))), ("slope_limit", f(28.0))]),
    ]
}

/// Each stage's params: its defaults, the recipe values, the common settings of the style
/// and its own seed from the style's `seed`; normalised by the stage's spec.
fn normalize_stages(
    raw: Vec<RawStage>,
    p: &Params,
    seed: u64,
) -> Result<Vec<(&'static NodeSpec, Params)>, NodeError> {
    let mut out = Vec::with_capacity(raw.len());
    for (k, (spec, set)) in raw.into_iter().enumerate() {
        let mut q = Params::defaults(spec.params);
        for (id, v) in set {
            q.set(id, v);
        }
        for c in COMMON.iter() {
            if let Some(v) = p.get(c.id) {
                q.set(c.id, v.clone());
            }
        }
        if spec.params.iter().any(|x| x.id == "seed") {
            q.set("seed", ParamValue::Seed(combine_seeds(seed, k as u64 + 1)));
        }
        out.push((spec, Params::normalize(spec.params, &q)?));
    }
    Ok(out)
}

/// The operation of a stage from its spec and normalised params.
pub fn stage_op(
    spec: &NodeSpec,
    p: &Params,
    world_seed: u64,
) -> Result<Box<dyn SurfaceOp>, NodeError> {
    Ok(match spec.type_id {
        "surface.rock_layers" => Box::new(rock_layers::LayersOp::new(p, world_seed)?),
        "surface.rock_joints" => Box::new(rock_joints::JointsOp::new(p, world_seed)?),
        "surface.fine_detail" => Box::new(fine_detail::DetailOp::new(p, world_seed)?),
        "surface.deposit_smooth" => Box::new(deposit_smooth::SmoothOp::new(p)?),
        "surface.step_terraces" => Box::new(step_terraces::TerracesOp::new(p, world_seed)?),
        other => {
            return Err(NodeError::Contract(format!(
                "surface style: no stage `{other}`"
            )));
        }
    })
}

/// The chain of the style.
pub fn chain(p: &Params, world_seed: u64) -> Result<Chain, NodeError> {
    let keep = Common::from_params(p)?.keep_m;
    let mut v = Vec::new();
    for (spec, q) in stages(p)? {
        v.push(Stage {
            op: stage_op(spec, &q, world_seed)?,
            common: Common::from_params(&q)?,
        });
    }
    Ok(Chain {
        stages: v,
        keep_m: keep,
    })
}

/// The chain as new nodes with local ids `0..n`, each node's `height` wired into the next.
/// The Expand action returns this only when it does not know its node (no `ActionCtx::target`);
/// [`expand_replacement`] also rewires the graph.
pub fn expand_patch(p: &Params) -> Result<GraphPatch, NodeError> {
    let st = stages(p)?;
    let mut ops = Vec::new();
    for (k, (spec, q)) in st.iter().enumerate() {
        let mut n = NodeDoc::new(spec.type_id);
        n.params = q.clone();
        ops.push(GraphOp::AddNode {
            id: NodeId(k as u64),
            node: n,
        });
    }
    for k in 1..st.len() {
        ops.push(GraphOp::Connect(Edge {
            from: PortRef::new(NodeId(k as u64 - 1), "height"),
            to: PortRef::new(NodeId(k as u64), "height"),
            slot: 0,
        }));
    }
    Ok(GraphPatch { ops })
}

/// The patch that replaces the Surface Style node `node` of `doc` by its chain: the chain's
/// nodes (fresh ids, laid out left to right from the node's position), the node's `height`
/// input into the first stage, its `mask` input into every stage, and every wire out of the
/// node from the last stage. Applying it gives one undo step.
pub fn expand_replacement(doc: &GraphDoc, node: NodeId) -> Result<GraphPatch, NodeError> {
    let nd = doc
        .nodes
        .get(&node)
        .ok_or_else(|| NodeError::Failed(format!("no node {node:?}")))?;
    if nd.type_id != SPEC.type_id {
        return Err(NodeError::Failed(format!(
            "node {node:?} is not a Surface Style node"
        )));
    }
    let p = Params::normalize(SPEC.params, &nd.params)?;
    let local = expand_patch(&p)?;
    let base = doc.next_id;
    let id = |k: u64| NodeId(base + k);
    let mut ops = Vec::new();
    let mut n_stages = 0u64;
    for op in local.ops {
        match op {
            GraphOp::AddNode {
                id: NodeId(k),
                mut node,
            } => {
                node.pos = [nd.pos[0] + 220.0 * k as f32, nd.pos[1]];
                node.label = nd.label.as_ref().map(|l| format!("{l} {}", k + 1));
                ops.push(GraphOp::AddNode { id: id(k), node });
                n_stages += 1;
            }
            GraphOp::Connect(e) => ops.push(GraphOp::Connect(Edge {
                from: PortRef::new(id(e.from.node.0), &e.from.port),
                to: PortRef::new(id(e.to.node.0), &e.to.port),
                slot: e.slot,
            })),
            other => ops.push(other),
        }
    }
    if n_stages == 0 {
        return Err(NodeError::Failed("the style has no stages".into()));
    }
    let incoming: Vec<Edge> = doc.incoming(node).into_iter().cloned().collect();
    let outgoing: Vec<Edge> = doc.outgoing(node).into_iter().cloned().collect();
    ops.push(GraphOp::RemoveNode { id: node });
    for e in incoming {
        match e.to.port.as_str() {
            "height" => ops.push(GraphOp::Connect(Edge {
                to: PortRef::new(id(0), "height"),
                ..e
            })),
            "mask" => {
                for k in 0..n_stages {
                    ops.push(GraphOp::Connect(Edge {
                        to: PortRef::new(id(k), "mask"),
                        ..e.clone()
                    }));
                }
            }
            _ => {}
        }
    }
    for e in outgoing {
        ops.push(GraphOp::Connect(Edge {
            from: PortRef::new(id(n_stages - 1), &e.from.port),
            ..e
        }));
    }
    Ok(GraphPatch { ops })
}

/// The Surface Style node.
pub struct SurfaceStyle;

impl Node for SurfaceStyle {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        rule::input_plan(chain(p, w.seed), out)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let c = chain(ctx.p(), ctx.seed())?;
        let (out, _) = rule::eval_node(ctx, &c)?;
        ctx.set("height", out);
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        match id {
            // With its node and graph (the app gives them) Expand replaces the node by the
            // chain and rewires it; without them it returns the unwired chain.
            EXPAND => match (ctx.node(), ctx.graph()) {
                (Some(node), Some(graph)) => {
                    Ok(ActionResult::GraphEdits(expand_replacement(graph, node)?))
                }
                _ => Ok(ActionResult::GraphEdits(expand_patch(ctx.p())?)),
            },
            other => Err(NodeError::Contract(format!("no action `{other}`"))),
        }
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            volume: true,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn every_style_has_valid_stages() {
        for (id, _) in STYLES {
            let p = Params::defaults(PARAMS).with("style", ParamValue::Enum((*id).into()));
            let st = stages(&p).unwrap();
            assert!((2..=3).contains(&st.len()), "{id}");
            for (spec, q) in &st {
                assert_eq!(q.get("keep_scale"), p.get("keep_scale"));
                assert!(Params::normalize(spec.params, q).is_ok());
            }
            assert_eq!(chain(&p, 1).unwrap().stages.len(), st.len());
            let patch = expand_patch(&p).unwrap();
            assert_eq!(patch.ops.len(), 2 * st.len() - 1);
        }
        let bad = Params::defaults(PARAMS).with("style", ParamValue::Enum("nope".into()));
        assert!(stages(&bad).is_err());
    }

    #[test]
    fn stages_differ_in_seed_and_follow_scale() {
        let p = Params::defaults(PARAMS).with("scale", ParamValue::Float(100.0));
        let st = stages(&p).unwrap();
        assert_eq!(st[0].1.float("thickness").unwrap(), 100.0);
        assert_ne!(st[0].1.seed("seed").unwrap(), st[2].1.seed("seed").unwrap());
    }

    #[test]
    fn replacement_rewires_the_graph() {
        let mut g = GraphDoc::new();
        let src = g.add_node(NodeDoc::new("x.src"));
        let m = g.add_node(NodeDoc::new("x.mask"));
        let mut n = NodeDoc::new(SPEC.type_id);
        n.label = Some("Rock".into());
        let ss = g.add_node(n);
        let sink = g.add_node(NodeDoc::new("x.sink"));
        let e = |a: NodeId, pa: &str, b: NodeId, pb: &str| Edge {
            from: PortRef::new(a, pa),
            to: PortRef::new(b, pb),
            slot: 0,
        };
        g.connect(e(src, "out", ss, "height")).unwrap();
        g.connect(e(m, "out", ss, "mask")).unwrap();
        g.connect(e(ss, "height", sink, "in")).unwrap();
        let patch = expand_replacement(&g, ss).unwrap();
        let mut d = g.clone();
        let inverse = patch.apply(&mut d).unwrap();
        assert!(!d.nodes.contains_key(&ss));
        assert_eq!(d.nodes.len(), 3 + 3);
        let first = NodeId(4);
        let last = NodeId(6);
        assert_eq!(d.nodes[&first].type_id, "surface.rock_layers");
        assert_eq!(d.nodes[&first].label.as_deref(), Some("Rock 1"));
        assert!(d.edges.contains(&e(src, "out", first, "height")));
        assert!(d.edges.contains(&e(last, "height", sink, "in")));
        assert_eq!(d.edges.iter().filter(|x| x.from.node == m).count(), 3);
        inverse.apply(&mut d).unwrap();
        assert_eq!(d.nodes, g.nodes);
        assert!(expand_replacement(&g, src).is_err());
    }

    #[test]
    fn expand_action_replaces_its_node_when_it_knows_it() {
        use std::sync::Arc;
        use terrane_core::ctx::{MemBackend, ViewInfo};
        use terrane_core::region::Region;
        let mut g = GraphDoc::new();
        let src = g.add_node(NodeDoc::new("x.src"));
        let ss = g.add_node(NodeDoc::new(SPEC.type_id));
        g.connect(Edge {
            from: PortRef::new(src, "out"),
            to: PortRef::new(ss, "height"),
            slot: 0,
        })
        .unwrap();
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let edits = |b: &mut MemBackend| match b
            .run_action(&SurfaceStyle, EXPAND, ViewInfo::default(), None)
            .unwrap()
        {
            ActionResult::GraphEdits(p) => p,
            other => panic!("{other:?}"),
        };
        let mut plain = MemBackend::new(&SPEC, r);
        assert_eq!(
            edits(&mut plain),
            expand_patch(&Params::defaults(PARAMS)).unwrap()
        );
        let mut aimed = MemBackend::new(&SPEC, r).with_action_target(ss, Arc::new(g.clone()));
        assert_eq!(edits(&mut aimed), expand_replacement(&g, ss).unwrap());
        // aimed at a node that is not a Surface Style node: an error, not a wrong patch
        let mut wrong = MemBackend::new(&SPEC, r).with_action_target(src, Arc::new(g));
        assert!(
            wrong
                .run_action(&SurfaceStyle, EXPAND, ViewInfo::default(), None)
                .is_err()
        );
    }
}
