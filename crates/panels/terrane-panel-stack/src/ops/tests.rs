//! Tests of the stack edit operations (`ops.rs`).

use super::*;
use crate::chain::detect;
use crate::test_nodes;
use terrane_app_core::state::prefs::MissingNodes;
use terrane_core::graph::GraphError;

fn add(g: &mut GraphDoc, t: &str) -> NodeId {
    g.add_node(NodeDoc::new(t))
}

fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str) {
    g.connect(Edge {
        from: PortRef::new(a, ap),
        to: PortRef::new(b, bp),
        slot: 0,
    })
    .expect("test wire");
}

fn apply(g: &GraphDoc, p: &Plan) -> Result<GraphDoc, GraphError> {
    let mut h = g.clone();
    GraphPatch { ops: p.ops.clone() }.apply(&mut h)?;
    Ok(h)
}

fn order(g: &GraphDoc, reg: &Registry, id: NodeId) -> Vec<u64> {
    let st = detect(g, reg);
    let (_, s) = chain::find(&st, id).expect("in a stack");
    s.nodes.iter().map(|n| n.0).collect()
}

/// source(0) -> a(1) -> b(2) -> c(3) -> sink(4, a chain fed by c) plus a mask on b.
fn chain_doc() -> (GraphDoc, Registry) {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let a = add(&mut g, "t.chain");
    let b = add(&mut g, "t.chain");
    let c = add(&mut g, "t.chain");
    let m = add(&mut g, "t.mask");
    wire(&mut g, s, "height", a, "height");
    wire(&mut g, a, "height", b, "height");
    wire(&mut g, b, "height", c, "height");
    wire(&mut g, m, "mask", b, "mask");
    (g, reg)
}

#[test]
fn a_reorder_rewires_the_chain_and_keeps_side_inputs() {
    let (g, reg) = chain_doc();
    let st = detect(&g, &reg);
    let s = chain::find(&st, NodeId(1)).expect("stack").1.clone();
    assert_eq!(s.nodes, vec![NodeId(0), NodeId(1), NodeId(2), NodeId(3)]);
    // move b (index 2) down to index 1
    let p = plan_reorder(&g, &reg, &s, 2, 1).expect("fits");
    assert_eq!(p.label, "Move Chain down");
    assert_eq!(p.select, vec![NodeId(2)]);
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, NodeId(1)), vec![0, 2, 1, 3]);
    // the mask still feeds b
    assert!(
        h.edges
            .iter()
            .any(|e| e.from.node == NodeId(4) && e.to.node == NodeId(2))
    );
    assert_eq!(h.edges.len(), g.edges.len());
    // and the inverse restores the document exactly
    let mut back = h.clone();
    let inv = GraphPatch { ops: p.ops.clone() }
        .apply(&mut g.clone())
        .expect("applies");
    inv.apply(&mut back).expect("inverse applies");
    let mut e1 = back.edges.clone();
    let mut e2 = g.edges.clone();
    e1.sort_by_key(|e| format!("{e:?}"));
    e2.sort_by_key(|e| format!("{e:?}"));
    assert_eq!(e1, e2);
}

#[test]
fn moving_the_last_step_down_hands_its_consumers_over() {
    let (mut g, reg) = chain_doc();
    // c's output fans out to two consumers (they are stacks of their own)
    let x = add(&mut g, "t.chain");
    let y = add(&mut g, "t.chain");
    wire(&mut g, NodeId(3), "height", x, "height");
    wire(&mut g, NodeId(3), "height", y, "height");
    let st = detect(&g, &reg);
    let s = chain::find(&st, NodeId(3)).expect("stack").1.clone();
    let p = plan_reorder(&g, &reg, &s, 3, 1).expect("fits");
    assert_eq!(p.label, "Move Chain down");
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, NodeId(1)), vec![0, 3, 1, 2]);
    for c in [x, y] {
        assert!(
            h.edges
                .iter()
                .any(|e| e.from.node == NodeId(2) && e.to.node == c)
        );
    }
    // moving up is labelled up; moving to the same place changes nothing
    let up = plan_reorder(&g, &reg, &s, 1, 3).expect("fits");
    assert_eq!(up.label, "Move Chain up");
    assert!(plan_reorder(&g, &reg, &s, 2, 2).expect("no-op").is_empty());
    assert!(plan_reorder(&g, &reg, &s, 0, 9).is_err());
}

#[test]
fn a_reorder_that_breaks_types_is_refused() {
    // source -> chain (height) -> scalar step: a height feeds the scalar input implicitly, but
    // the scalar output cannot feed the chain's height input
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let c = add(&mut g, "t.chain");
    let k = add(&mut g, "t.scalar");
    wire(&mut g, s, "height", c, "height");
    wire(&mut g, c, "height", k, "s");
    let st = detect(&g, &reg);
    let stack = chain::find(&st, c).expect("stack").1.clone();
    assert_eq!(stack.nodes, vec![s, c, k]);
    let err = plan_reorder(&g, &reg, &stack, 2, 1).expect_err("refused");
    assert_eq!(
        err,
        "This order would wire Scalar into the Height input of Chain. The order was not changed."
    );
    // the other direction of the same swap is refused too
    assert!(plan_reorder(&g, &reg, &stack, 1, 2).is_err());
}

#[test]
fn a_source_stays_at_the_bottom() {
    let (g, reg) = chain_doc();
    let st = detect(&g, &reg);
    let s = chain::find(&st, NodeId(0)).expect("stack").1.clone();
    let err = plan_reorder(&g, &reg, &s, 0, 2).expect_err("refused");
    assert!(err.contains("stays at the bottom"), "{err}");
    let err = plan_reorder(&g, &reg, &s, 1, 0).expect_err("refused");
    assert!(err.contains("stays at the bottom"), "{err}");
}

#[test]
fn a_reorder_that_closes_a_loop_is_refused() {
    // source -> duo -> chain, and the duo's mask output also feeds the chain's mask input:
    // moving the chain below the duo would make each feed the other
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source");
    let d = add(&mut g, "t.duo");
    let c = add(&mut g, "t.chain");
    wire(&mut g, s, "height", d, "height");
    wire(&mut g, d, "height", c, "height");
    wire(&mut g, d, "mask", c, "mask");
    let st = detect(&g, &reg);
    let stack = chain::find(&st, c).expect("stack").1.clone();
    assert_eq!(stack.nodes, vec![s, d, c]);
    let err = plan_reorder(&g, &reg, &stack, 2, 1).expect_err("refused");
    assert_eq!(err, LOOP_MESSAGE);
}

#[test]
fn a_stack_that_changed_is_refused() {
    let (g, reg) = chain_doc();
    let stale = Stack {
        nodes: vec![NodeId(0), NodeId(2), NodeId(1)],
    };
    let err = plan_reorder(&g, &reg, &stale, 1, 2).expect_err("refused");
    assert!(err.contains("changed"), "{err}");
    assert!(chain_wires(&g, &reg, &stale).is_none());
}

#[test]
fn add_inserts_a_step_through_its_primary_pair() {
    let (g, reg) = chain_doc();
    let st = detect(&g, &reg);
    let s = chain::find(&st, NodeId(1)).expect("stack").1.clone();
    // above a (index 1): between a and b
    let p = plan_add(&g, &reg, &s, Place::Above(1), "t.chain").expect("fits");
    assert_eq!(p.label, "Add Chain");
    let new = NodeId(g.next_id);
    assert_eq!(p.select, vec![new]);
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, NodeId(1)), vec![0, 1, new.0, 2, 3]);
    // on top: the new last step
    let p = plan_add(&g, &reg, &s, Place::Above(3), "t.chain").expect("fits");
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, NodeId(1)), vec![0, 1, 2, 3, new.0]);
    // below the base: refused, a source has no primary input
    let err = plan_add(&g, &reg, &s, Place::Below(0), "t.chain").expect_err("refused");
    assert!(err.contains("nothing can go below"), "{err}");
    // below a: between the source and a
    let p = plan_add(&g, &reg, &s, Place::Below(1), "t.chain").expect("fits");
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, NodeId(1)), vec![0, new.0, 1, 2, 3]);
    // a node that does not fit
    let err = plan_add(&g, &reg, &s, Place::Above(1), "t.mask_step").expect_err("refused");
    assert!(err.contains("does not fit"), "{err}");
    assert!(plan_add(&g, &reg, &s, Place::Above(1), "t.source").is_err());
    assert!(plan_add(&g, &reg, &s, Place::Above(1), "x.none").is_err());
    assert_eq!(Place::Below(2).index(), 2);
    assert_eq!(Place::Above(2).index(), 3);
}

#[test]
fn add_on_a_lone_base_with_a_primary_input_and_no_wire() {
    let reg = test_nodes::registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.chain");
    let st = detect(&g, &reg);
    let s = st[0].clone();
    let p = plan_add(&g, &reg, &s, Place::Below(0), "t.chain").expect("fits");
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, a), vec![1, 0]);
    let p = plan_add(&g, &reg, &s, Place::Above(0), "t.chain").expect("fits");
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, a), vec![0, 1]);
}

#[test]
fn addable_lists_the_types_that_fit() {
    let (g, reg) = chain_doc();
    let st = detect(&g, &reg);
    let s = chain::find(&st, NodeId(1)).expect("stack").1.clone();
    let names = |v: Vec<&'static NodeSpec>| v.iter().map(|s| s.type_id).collect::<Vec<_>>();
    // between two height steps: the height steps (the scalar step cannot feed b)
    assert_eq!(
        names(addable(&g, &reg, &s, Place::Above(1))),
        vec!["t.chain", "t.duo"]
    );
    // on top (no consumer): the height chain and the scalar step (implicit height -> scalar)
    assert_eq!(
        names(addable(&g, &reg, &s, Place::Above(3))),
        vec!["t.chain", "t.duo", "t.scalar"]
    );
    assert!(addable(&g, &reg, &s, Place::Below(0)).is_empty());
}

#[test]
fn delete_bridges_the_gap_like_the_graph() {
    let (g, reg) = chain_doc();
    let p = plan_delete(&g, &reg, &[NodeId(2)].into_iter().collect());
    assert_eq!(p.label, "Delete");
    let h = apply(&g, &p).expect("applies");
    assert_eq!(order(&h, &reg, NodeId(1)), vec![0, 1, 3]);
    // the transaction form is the same plan
    let project = terrane_core::project::format::Project {
        graph: g.clone(),
        ..terrane_core::project::format::Project::new("T")
    };
    let tx = delete_tx(&project, &reg, &[NodeId(2)].into_iter().collect()).expect("a tx");
    assert_eq!(tx.label, "Delete");
    assert!(delete_tx(&project, &reg, &[NodeId(99)].into_iter().collect()).is_none());
}

#[test]
fn bypass_toggles_one_node() {
    let (mut g, _) = chain_doc();
    let tx = bypass_tx(&g, NodeId(1)).expect("a tx");
    assert_eq!(tx.label, "Bypass");
    match &tx.edits[..] {
        [Edit::SetBypass { node, bypass }] => {
            assert_eq!(*node, NodeId(1));
            assert!(*bypass);
        }
        other => panic!("{other:?}"),
    }
    if let Some(n) = g.nodes.get_mut(&NodeId(1)) {
        n.bypass = true;
    }
    match &bypass_tx(&g, NodeId(1)).expect("a tx").edits[..] {
        [Edit::SetBypass { bypass, .. }] => assert!(!*bypass),
        other => panic!("{other:?}"),
    }
    assert!(bypass_tx(&g, NodeId(42)).is_none());
}

#[test]
fn titles_prefer_the_label() {
    let (mut g, reg) = chain_doc();
    assert_eq!(title(&g, &reg, NodeId(1)), "Chain");
    if let Some(n) = g.nodes.get_mut(&NodeId(1)) {
        n.label = Some("Ridge pass".into());
    }
    assert_eq!(title(&g, &reg, NodeId(1)), "Ridge pass");
    let u = add(&mut g, "x.unknown");
    assert_eq!(title(&g, &reg, u), "x.unknown");
    assert_eq!(title(&g, &reg, NodeId(500)), "Node 500");
}

#[test]
fn chain_wires_lists_upstream_joins_and_consumers() {
    let (mut g, reg) = chain_doc();
    let x = add(&mut g, "t.chain");
    let y = add(&mut g, "t.chain");
    wire(&mut g, NodeId(3), "height", x, "height");
    wire(&mut g, NodeId(3), "height", y, "height");
    let st = detect(&g, &reg);
    // the stack of b... is 0,1,2,3; x and y are their own stacks fed by a fan-out
    let s = chain::find(&st, NodeId(2)).expect("stack").1.clone();
    let w = chain_wires(&g, &reg, &s).expect("wires");
    assert!(w.upstream.is_none(), "the source has no primary input");
    assert_eq!(w.joins.len(), 3);
    assert_eq!(w.downstream.len(), 2);
    let sx = chain::find(&st, x).expect("stack").1.clone();
    let wx = chain_wires(&g, &reg, &sx).expect("wires");
    assert_eq!(wx.upstream.map(|e| e.from.node), Some(NodeId(3)));
}

#[test]
fn a_new_step_gets_its_side_inputs_from_the_steps_below() {
    let mut reg = terrane_core::registry::Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut g = GraphDoc::new();
    let water = add(&mut g, "water.water_bodies");
    let palette = add(&mut g, "color.palette_map");
    g.connect(Edge {
        from: PortRef::new(water, "height"),
        to: PortRef::new(palette, "value"),
        slot: 0,
    })
    .expect("test wire");
    let st = detect(&g, &reg);
    let s = chain::find(&st, palette).expect("stack").1.clone();
    let mut p =
        plan_add(&g, &reg, &s, Place::Above(s.len() - 1), "color.water_tint").expect("fits");
    let rules = AddRules::wires_only(Project::new("Test").world.rect);
    let text = connect_inputs(&g, &reg, &mut p, &rules);
    assert_eq!(
        text.as_deref(),
        Some("Connected: Color, Water Depth, Water Type.")
    );
    let h = apply(&g, &p).expect("applies");
    let tint = p.select[0];
    assert_eq!(h.incoming(tint).len(), 3);
    // the side wires do not change the stack: the new step is still on top of its base
    assert_eq!(order(&h, &reg, palette), vec![palette.0, tint.0]);
    // without a step below, the user reads what is open
    let mut g = GraphDoc::new();
    let blur = add(&mut g, "basic.blur");
    let s = detect(&g, &reg)[0].clone();
    let mut p = plan_add(&g, &reg, &s, Place::Below(0), "basic.blur").expect("fits");
    assert_eq!(
        connect_inputs(&g, &reg, &mut p, &rules).as_deref(),
        Some(
            "Not connected: Height. Connect Height of Field Math or Height of Landform to Height."
        )
    );
    assert_eq!(
        order(&apply(&g, &p).expect("applies"), &reg, blur),
        vec![1, 0]
    );
}

/// With Always a new step at the bottom gets its source in the same plan.
#[test]
fn a_new_step_comes_complete_with_the_setting_always() {
    let mut reg = terrane_core::registry::Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut g = GraphDoc::new();
    add(&mut g, "basic.blur");
    let s = detect(&g, &reg)[0].clone();
    let mut p = plan_add(&g, &reg, &s, Place::Below(0), "basic.blur").expect("fits");
    let rules = AddRules {
        mode: MissingNodes::Always,
        ..AddRules::wires_only(Project::new("Test").world.rect)
    };
    connect_inputs(&g, &reg, &mut p, &rules);
    let h = apply(&g, &p).expect("applies");
    assert_eq!(h.nodes.len(), 3);
    assert_eq!(h.check(&reg), []);
    assert_eq!(p.label, "Add Blur and missing nodes");
}
