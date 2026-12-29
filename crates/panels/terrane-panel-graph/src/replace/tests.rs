//! Tests of Replace with... and the parameter clipboard (`replace.rs`).

use super::*;
use crate::test_nodes::{T, registry};
use terrane_core::graph::GraphPatch;
use terrane_core::params::{ParamSpec, ParamValue};

/// A height chain with a parameter `radius` (0 ... 10) and a second output.
static SMOOTH: NodeSpec = NodeSpec {
    params: &[ParamSpec::float("radius", "Radius", 0.0, 10.0, 1.0)],
    inputs: &[terrane_core::spec::InputSpec::new(
        "base",
        "Base",
        PortKind::Height,
    )],
    outputs: &[
        terrane_core::spec::OutputSpec::new("result", "Result", PortKind::Height),
        terrane_core::spec::OutputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    primary: Some(("base", "result")),
    ..NodeSpec::new("t.smooth", "Smooth", "erosion")
};

/// Like [`SMOOTH`] with a wider `radius` range and an exact-kind second input.
static SHARPEN: NodeSpec = NodeSpec {
    params: &[ParamSpec::float("radius", "Radius", 0.0, 100.0, 5.0)],
    inputs: &[
        terrane_core::spec::InputSpec::new("height", "Height", PortKind::Height),
        terrane_core::spec::InputSpec::new("detail", "Detail", PortKind::Height).optional(),
    ],
    outputs: &[terrane_core::spec::OutputSpec::new(
        "height",
        "Height",
        PortKind::Height,
    )],
    primary: Some(("height", "height")),
    ..NodeSpec::new("t.sharpen", "Sharpen", "erosion")
};

/// A second variadic node with the same input id as `t.var`.
static VAR2: NodeSpec = NodeSpec {
    inputs: &[
        terrane_core::spec::InputSpec::new("items", "Items", PortKind::Height)
            .optional()
            .variadic(),
    ],
    outputs: &[terrane_core::spec::OutputSpec::new(
        "height",
        "Height",
        PortKind::Height,
    )],
    ..NodeSpec::new("t.var2", "Variadic Two", "landform")
};

fn reg() -> Registry {
    let mut r = registry();
    for s in [&SMOOTH, &SHARPEN, &VAR2] {
        r.add(T(s));
    }
    r
}

fn add(g: &mut GraphDoc, t: &str) -> NodeId {
    g.add_node(NodeDoc::new(t))
}

fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str, slot: u32) {
    g.connect(Edge {
        from: PortRef::new(a, ap),
        to: PortRef::new(b, bp),
        slot,
    })
    .expect("test wire");
}

/// source -> chain -> chain, the middle one to be replaced.
fn chain_graph() -> (GraphDoc, NodeId, NodeId, NodeId) {
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let m = add(&mut g, "t.chain");
    let d = add(&mut g, "t.chain");
    wire(&mut g, s, "height", m, "height", 0);
    wire(&mut g, m, "height", d, "height", 0);
    (g, s, m, d)
}

fn apply(g: &mut GraphDoc, p: &Plan) -> GraphPatch {
    GraphPatch { ops: p.ops.clone() }
        .apply(g)
        .expect("plan applies")
}

#[test]
fn replace_keeps_primary_links_through_renamed_ports_and_undoes_in_one_step() {
    let r = reg();
    let (mut g, s, m, d) = chain_graph();
    g.nodes.get_mut(&m).expect("m").label = Some("Hill".into());
    g.nodes.get_mut(&m).expect("m").note = Some("keep".into());
    let before = g.clone();
    let rep = plan_replace(&g, &r, m, "t.smooth").expect("replace");
    assert_eq!((rep.kept, rep.dropped), (2, 0));
    assert_eq!(rep.plan.label, "Replace Chain with Smooth");
    assert_eq!(rep.message(), "Replaced Chain with Smooth: 2 links kept.");
    let undo = apply(&mut g, &rep.plan);
    let n = &g.nodes[&m];
    assert_eq!(n.type_id, "t.smooth");
    assert_eq!(n.label.as_deref(), Some("Hill"));
    assert_eq!(n.note.as_deref(), Some("keep"));
    assert!(
        g.edges
            .iter()
            .any(|e| e.from.node == s && e.to.port == "base")
    );
    assert!(
        g.edges
            .iter()
            .any(|e| e.from.port == "result" && e.to.node == d)
    );
    undo.apply(&mut g).expect("undo");
    assert_eq!(g.nodes, before.nodes);
    let mut a = g.edges.clone();
    let mut b = before.edges.clone();
    a.sort();
    b.sort();
    assert_eq!(a, b);
}

#[test]
fn links_without_a_fitting_port_are_dropped_and_counted() {
    let r = reg();
    let (g, _, m, _) = chain_graph();
    let rep = plan_replace(&g, &r, m, "t.color").expect("replace");
    assert_eq!((rep.kept, rep.dropped), (0, 2));
    assert_eq!(
        rep.message(),
        "Replaced Chain with Colour Step: 0 links kept, 2 could not be connected."
    );
    let mut g2 = g.clone();
    apply(&mut g2, &rep.plan);
    assert!(g2.edges.is_empty());
}

#[test]
fn a_second_input_finds_a_port_of_the_same_kind() {
    let r = reg();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source");
    let b = add(&mut g, "t.source");
    let v = add(&mut g, "t.sharpen");
    wire(&mut g, a, "height", v, "height", 0);
    wire(&mut g, b, "height", v, "detail", 0);
    // Smooth has one Height input: the primary link takes it, the detail link is dropped
    let rep = plan_replace(&g, &r, v, "t.smooth").expect("replace");
    assert_eq!((rep.kept, rep.dropped), (1, 1));
    let mut g2 = g.clone();
    apply(&mut g2, &rep.plan);
    assert_eq!(g2.edges.len(), 1);
    assert_eq!(g2.edges[0].from.node, a);
}

#[test]
fn variadic_links_keep_their_order() {
    let r = reg();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source");
    let b = add(&mut g, "t.source");
    let v = add(&mut g, "t.var");
    wire(&mut g, a, "height", v, "items", 0);
    wire(&mut g, b, "height", v, "items", 1);
    let rep = plan_replace(&g, &r, v, "t.var2").expect("replace");
    assert_eq!((rep.kept, rep.dropped), (2, 0));
    let mut g2 = g.clone();
    apply(&mut g2, &rep.plan);
    let mut slots: Vec<(u32, NodeId)> = g2.edges.iter().map(|e| (e.slot, e.from.node)).collect();
    slots.sort();
    assert_eq!(slots, vec![(0, a), (1, b)]);
}

/// An empty slot has a meaning (a layer without a mask), so it stays empty.
#[test]
fn variadic_links_keep_their_slots() {
    let r = reg();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source");
    let b = add(&mut g, "t.source");
    let v = add(&mut g, "t.var");
    wire(&mut g, a, "height", v, "items", 0);
    wire(&mut g, b, "height", v, "items", 2);
    let rep = plan_replace(&g, &r, v, "t.var2").expect("replace");
    let mut g2 = g.clone();
    apply(&mut g2, &rep.plan);
    let mut slots: Vec<(u32, NodeId)> = g2.edges.iter().map(|e| (e.slot, e.from.node)).collect();
    slots.sort();
    assert_eq!(slots, vec![(0, a), (2, b)]);
}

#[test]
fn parameters_the_new_type_accepts_are_kept() {
    let r = reg();
    let mut g = GraphDoc::new();
    let n = add(&mut g, "t.sharpen");
    g.set_param(n, "radius", Some(ParamValue::Float(50.0)))
        .expect("param");
    // 50 is outside Smooth's 0 ... 10: the value is clamped by the spec check or dropped
    let rep = plan_replace(&g, &r, n, "t.smooth").expect("replace");
    let mut g2 = g.clone();
    apply(&mut g2, &rep.plan);
    let kept = g2.nodes[&n].params.get("radius").cloned();
    let checked = SMOOTH.params[0].check(&ParamValue::Float(50.0)).ok();
    assert_eq!(kept, checked);
    assert_eq!(rep.message(), "Replaced Sharpen with Smooth.");
}

#[test]
fn replace_refuses_the_same_type_and_unknown_types() {
    let r = reg();
    let (g, _, m, _) = chain_graph();
    assert_eq!(
        plan_replace(&g, &r, m, "t.chain").expect_err("same"),
        "The node is already a Chain node."
    );
    assert!(plan_replace(&g, &r, m, "t.none").is_err());
    assert!(plan_replace(&g, &r, NodeId(99), "t.smooth").is_err());
}

#[test]
fn paste_sets_every_parameter_in_one_step() {
    let r = reg();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.smooth");
    let b = add(&mut g, "t.smooth");
    g.set_param(a, "radius", Some(ParamValue::Float(3.0)))
        .expect("param");
    let clip = copy_params(&g, &r, a).expect("copy");
    assert_eq!(clip.type_label, "Smooth");
    let tx = plan_paste_params(&g, &r, &clip, &[b]).expect("paste");
    assert_eq!(tx.label, PASTE_LABEL);
    assert_eq!(tx.edits.len(), 1);
    // pasting defaults back removes the set value
    let empty = copy_params(&g, &r, b).expect("copy b");
    let tx = plan_paste_params(&g, &r, &empty, &[a]).expect("paste defaults");
    assert!(matches!(
        &tx.edits[0],
        Edit::SetParam { value: None, param, .. } if param == "radius"
    ));
}

#[test]
fn paste_on_another_type_is_refused_with_a_message() {
    let r = reg();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.smooth");
    let b = add(&mut g, "t.sharpen");
    let clip = copy_params(&g, &r, a).expect("copy");
    assert_eq!(
        plan_paste_params(&g, &r, &clip, &[b]).expect_err("refused"),
        "Parameters of a Smooth node cannot be pasted on a Sharpen node: the types differ."
    );
    assert_eq!(
        plan_paste_params(&g, &r, &clip, &[a]).expect_err("same values"),
        "The parameters are already the same."
    );
}
