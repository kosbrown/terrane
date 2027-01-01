//! Tests of the graph edit operations (`ops.rs`).

use super::*;
use crate::test_nodes::registry;

fn add(g: &mut GraphDoc, t: &str, pos: [f32; 2]) -> NodeId {
    let mut n = NodeDoc::new(t);
    n.pos = pos;
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str) -> Edge {
    let e = Edge {
        from: PortRef::new(a, ap),
        to: PortRef::new(b, bp),
        slot: 0,
    };
    g.connect(e.clone()).expect("test wire");
    e
}

fn apply(g: &mut GraphDoc, p: &Plan) {
    GraphPatch { ops: p.ops.clone() }
        .apply(g)
        .expect("plan applies");
}

#[test]
fn a_plain_connect_is_one_wire() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let b = add(&mut g, "t.chain", [240.0, 0.0]);
    let p = plan_connect(
        &g,
        &r,
        &PortRef::new(a, "height"),
        &PortRef::new(b, "height"),
    )
    .unwrap();
    assert_eq!(p.label, "Connect");
    assert_eq!(p.ops.len(), 1);
    assert!(p.converted.is_none());
    apply(&mut g, &p);
    assert_eq!(g.edges.len(), 1);
    // the same wire again is refused
    let again = plan_connect(
        &g,
        &r,
        &PortRef::new(a, "height"),
        &PortRef::new(b, "height"),
    );
    assert!(again.is_err());
}

#[test]
fn a_cycle_is_refused_with_the_stated_message() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.chain", [0.0, 0.0]);
    let b = add(&mut g, "t.chain", [240.0, 0.0]);
    let c = add(&mut g, "t.chain", [480.0, 0.0]);
    wire(&mut g, a, "height", b, "height");
    wire(&mut g, b, "height", c, "height");
    let e = plan_connect(
        &g,
        &r,
        &PortRef::new(c, "height"),
        &PortRef::new(a, "height"),
    );
    assert_eq!(e, Err("This would create a loop".to_string()));
    // a node into itself, too
    let e = plan_connect(
        &g,
        &r,
        &PortRef::new(a, "height"),
        &PortRef::new(a, "fx.mask"),
    );
    assert_eq!(e, Err(LOOP_MESSAGE.to_string()));
}

#[test]
fn connecting_a_mask_to_a_color_input_inserts_the_convert_node() {
    let r = registry();
    let mut g = GraphDoc::new();
    let m = add(&mut g, "t.mask", [0.0, 0.0]);
    let c = add(&mut g, "t.color", [480.0, 0.0]);
    let p = plan_connect(&g, &r, &PortRef::new(m, "mask"), &PortRef::new(c, "color")).unwrap();
    assert_eq!(p.label, "Connect through Mask to Colour");
    let conv = p.converted.expect("a convert node");
    apply(&mut g, &p);
    assert_eq!(g.nodes[&conv].type_id, "t.mask_to_color");
    // half-way between the two cards, on the grid
    let x = g.nodes[&conv].pos[0];
    assert!(x > 0.0 && x < 480.0, "{x}");
    assert_eq!(model::snap(g.nodes[&conv].pos), g.nodes[&conv].pos);
    assert!(g.edges.contains(&Edge {
        from: PortRef::new(m, "mask"),
        to: PortRef::new(conv, "mask"),
        slot: 0
    }));
    assert!(g.edges.contains(&Edge {
        from: PortRef::new(conv, "color"),
        to: PortRef::new(c, "color"),
        slot: 0
    }));
    assert!(g.check(&r).iter().all(|i| !i.msg.contains("Convert")));
    assert_eq!(adapters(&g, &r), BTreeSet::from([conv]));
}

#[test]
fn kinds_without_a_convert_node_are_refused_and_implicit_kinds_wire_directly() {
    let r = registry();
    let mut g = GraphDoc::new();
    let s = add(&mut g, "t.source", [0.0, 0.0]);
    let c = add(&mut g, "t.color", [240.0, 0.0]);
    let e = plan_connect(
        &g,
        &r,
        &PortRef::new(s, "height"),
        &PortRef::new(c, "color"),
    );
    assert!(e.unwrap_err().contains("no Convert node"));
    let sc = add(&mut g, "t.scalar", [240.0, 120.0]);
    let m = add(&mut g, "t.mask", [0.0, 120.0]);
    let p = plan_connect(&g, &r, &PortRef::new(m, "mask"), &PortRef::new(sc, "s")).unwrap();
    assert!(p.converted.is_none());
    assert_eq!(link(&r, PortKind::Mask, PortKind::Scalar), Link::Implicit);
    assert_eq!(link(&r, PortKind::Height, PortKind::Height), Link::Direct);
    assert_eq!(link(&r, PortKind::Height, PortKind::Path), Link::Impossible);
    assert!(matches!(
        link(&r, PortKind::Mask, PortKind::Color),
        Link::Convert(ConvertPick {
            type_id: "t.mask_to_color",
            ..
        })
    ));
    // outputs only from outputs
    let e = plan_connect(
        &g,
        &r,
        &PortRef::new(c, "color"),
        &PortRef::new(s, "height"),
    );
    assert!(e.is_err());
}

#[test]
fn the_trial_convert_node_is_found_by_tag() {
    let mut r = registry();
    terrane_pack_trial::register(&mut r);
    let p = find_convert(&r, PortKind::Color, PortKind::Height).expect("trial convert");
    assert_eq!(p.type_id, "trial.convert_color");
    assert_eq!((p.input, p.output), ("color", "height"));
    // Color to Scalar: implicit after the convert node
    assert!(find_convert(&r, PortKind::Color, PortKind::Scalar).is_some());
    assert!(find_convert(&r, PortKind::Path, PortKind::Height).is_none());
}

#[test]
fn a_new_wire_replaces_the_old_one_on_a_single_input_and_appends_on_a_variadic_one() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let b = add(&mut g, "t.source", [0.0, 120.0]);
    let c = add(&mut g, "t.chain", [240.0, 0.0]);
    let v = add(&mut g, "t.var", [240.0, 120.0]);
    wire(&mut g, a, "height", c, "height");
    let p = plan_connect(
        &g,
        &r,
        &PortRef::new(b, "height"),
        &PortRef::new(c, "height"),
    )
    .unwrap();
    assert_eq!(p.ops.len(), 2);
    apply(&mut g, &p);
    assert_eq!(g.incoming(c).len(), 1);
    assert_eq!(g.incoming(c)[0].from.node, b);
    for (i, src) in [a, b].into_iter().enumerate() {
        let p = plan_connect(
            &g,
            &r,
            &PortRef::new(src, "height"),
            &PortRef::new(v, "items"),
        )
        .unwrap();
        apply(&mut g, &p);
        assert_eq!(g.incoming(v).len(), i + 1);
    }
    let slots: Vec<u32> = g.incoming(v).iter().map(|e| e.slot).collect();
    assert_eq!(slots, vec![0, 1]);
}

#[test]
fn delete_bridges_the_primary_chain() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let b = add(&mut g, "t.chain", [240.0, 0.0]);
    let c = add(&mut g, "t.chain", [480.0, 0.0]);
    let d = add(&mut g, "t.chain", [720.0, 0.0]);
    let e = add(&mut g, "t.chain", [720.0, 120.0]);
    wire(&mut g, a, "height", b, "height");
    wire(&mut g, b, "height", c, "height");
    wire(&mut g, c, "height", d, "height");
    wire(&mut g, c, "height", e, "height");
    // delete two nodes of the chain: A feeds D and E
    let p = plan_delete(&g, &r, &BTreeSet::from([b, c]));
    assert_eq!(p.label, "Delete");
    let before = g.clone();
    apply(&mut g, &p);
    assert_eq!(g.nodes.len(), 3);
    let mut into: Vec<NodeId> = g.outgoing(a).iter().map(|e| e.to.node).collect();
    into.sort();
    assert_eq!(into, vec![d, e]);
    // the inverse restores everything
    let mut g2 = before.clone();
    let inv = GraphPatch { ops: p.ops.clone() }.apply(&mut g2).unwrap();
    inv.apply(&mut g2).unwrap();
    let mut e1 = g2.edges.clone();
    let mut e2 = before.edges.clone();
    e1.sort();
    e2.sort();
    assert_eq!(e1, e2);
    assert_eq!(g2.nodes, before.nodes);
}

/// The masks go past a deleted node too, or the next node loses the lakes and the sea.
#[test]
fn delete_bridges_the_masks() {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut g = GraphDoc::new();
    let water = add(&mut g, "water.water_bodies", [0.0, 0.0]);
    let snow = add(&mut g, "aeolian.snow_cover", [240.0, 0.0]);
    let plants = add(&mut g, "life.plant_cover", [480.0, 0.0]);
    let ore = add(&mut g, "resources.mineral_deposits", [720.0, 0.0]);
    wire(&mut g, water, "height", snow, "height");
    for (a, b) in [(water, snow), (snow, plants), (plants, ore)] {
        wire(&mut g, a, "masks", b, "masks");
    }
    let p = plan_delete(&g, &r, &BTreeSet::from([snow, plants]));
    apply(&mut g, &p);
    assert_eq!(
        g.edges,
        [Edge {
            from: PortRef::new(water, "masks"),
            to: PortRef::new(ore, "masks"),
            slot: 0
        }]
    );
}

#[test]
fn delete_does_not_bridge_kinds_that_do_not_fit_or_nodes_without_a_primary_pair() {
    let r = registry();
    let mut g = GraphDoc::new();
    let m = add(&mut g, "t.mask", [0.0, 0.0]);
    let conv = add(&mut g, "t.mask_to_color", [240.0, 0.0]);
    let c = add(&mut g, "t.color", [480.0, 0.0]);
    wire(&mut g, m, "mask", conv, "mask");
    wire(&mut g, conv, "color", c, "color");
    let p = plan_delete(&g, &r, &BTreeSet::from([conv]));
    assert_eq!(p.ops.len(), 1, "no primary pair: no bridge");
    let s = add(&mut g, "t.source", [0.0, 240.0]);
    let sc = add(&mut g, "t.scalar", [240.0, 240.0]);
    let ch = add(&mut g, "t.chain", [480.0, 240.0]);
    wire(&mut g, s, "height", sc, "s");
    wire(&mut g, sc, "value", ch, "height");
    // a Height feeds the scalar node, its consumer takes Height: the source fits
    let p = plan_delete(&g, &r, &BTreeSet::from([sc]));
    assert_eq!(p.ops.len(), 2);
    // a missing node is ignored
    assert!(plan_delete(&g, &r, &BTreeSet::from([NodeId(999)])).is_empty());
}

#[test]
fn a_node_dropped_on_a_wire_is_inserted() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let b = add(&mut g, "t.chain", [480.0, 0.0]);
    let n = add(&mut g, "t.chain", [240.0, 0.0]);
    let w = wire(&mut g, a, "height", b, "height");
    let p = plan_insert_on_wire(&g, &r, n, &w).unwrap();
    assert_eq!(p.label, "Insert Chain");
    apply(&mut g, &p);
    assert_eq!(g.incoming(n)[0].from.node, a);
    assert_eq!(g.incoming(b)[0].from.node, n);
    // again: the node is on the wire now
    let w2 = g.incoming(b)[0].clone();
    assert!(plan_insert_on_wire(&g, &r, n, &w2).is_err());
    // a colour node does not fit a height wire
    let c = add(&mut g, "t.color", [0.0, 300.0]);
    assert!(plan_insert_on_wire(&g, &r, c, &w2).is_err());
    // the wire must exist
    assert!(plan_insert_on_wire(&g, &r, c, &w).is_err());
}

#[test]
fn quick_add_wires_the_new_node_and_selects_it() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let from = PortRef::new(a, "height");
    let list = addable(&r, &g, &Pending::FromOutput(from.clone()));
    let ids: Vec<&str> = list.iter().map(|s| s.type_id).collect();
    assert!(ids.contains(&"t.chain") && ids.contains(&"t.var") && ids.contains(&"t.scalar"));
    assert!(!ids.contains(&"t.color") && !ids.contains(&"t.source"));
    let p = plan_add(&g, &r, "t.chain", [250.0, 7.0], &Pending::FromOutput(from)).unwrap();
    assert_eq!(p.label, "Add Chain");
    apply(&mut g, &p);
    let n = p.select[0];
    assert_eq!(g.nodes[&n].pos, [256.0, 0.0]);
    assert_eq!(g.incoming(n)[0].from.node, a);
    // from an input: the new node feeds it
    let to = PortRef::new(n, "fx.mask");
    let list = addable(&r, &g, &Pending::FromInput(to.clone()));
    assert!(list.iter().any(|s| s.type_id == "t.mask"));
    let p = plan_add(&g, &r, "t.mask", [0.0, 200.0], &Pending::FromInput(to)).unwrap();
    apply(&mut g, &p);
    assert_eq!(g.incoming(n).len(), 2);
    // into a wire
    let w = g
        .incoming(n)
        .into_iter()
        .find(|e| e.to.port == "height")
        .cloned()
        .unwrap();
    let p = plan_add(&g, &r, "t.chain", [120.0, 0.0], &Pending::Wire(w.clone())).unwrap();
    apply(&mut g, &p);
    assert!(!g.edges.contains(&w));
    let all = addable(&r, &g, &Pending::None);
    assert_eq!(all.len(), r.len());
    assert!(all.windows(2).all(|w| w[0].label <= w[1].label));
    assert!(plan_add(&g, &r, "nope.none", [0.0, 0.0], &Pending::None).is_err());
}

#[test]
fn add_to_wires_the_named_input_in_one_step() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.mask", [0.0, 0.0]);
    let from = PortRef::new(a, "mask");
    // the chain names the mask input, not the primary input that plan_add would pick
    let p = plan_add_to(&g, &r, "t.chain", [240.0, 0.0], &from, "fx.mask").unwrap();
    assert_eq!(p.label, "Add Chain");
    apply(&mut g, &p);
    let n = p.select[0];
    assert_eq!(g.nodes[&n].pos, [240.0, 0.0]);
    let inc = g.incoming(n);
    assert_eq!(inc.len(), 1);
    assert_eq!(inc[0].to.port, "fx.mask");
    assert_eq!(inc[0].from, from);
    // an unknown input, an unknown type and a kind without a Convert node are refused
    assert!(plan_add_to(&g, &r, "t.chain", [0.0, 0.0], &from, "nope").is_err());
    assert!(plan_add_to(&g, &r, "nope.none", [0.0, 0.0], &from, "height").is_err());
    let h = PortRef::new(add(&mut g, "t.source", [0.0, 240.0]), "height");
    assert!(plan_add_to(&g, &r, "t.color", [0.0, 0.0], &h, "color").is_err());
}

#[test]
fn quick_add_from_a_mask_into_a_colour_node_goes_through_convert() {
    let r = registry();
    let mut g = GraphDoc::new();
    let c = add(&mut g, "t.color", [480.0, 0.0]);
    let p = plan_add(
        &g,
        &r,
        "t.mask",
        [0.0, 0.0],
        &Pending::FromInput(PortRef::new(c, "color")),
    );
    // the quick-add list does not offer it (no direct fit) and plan_add refuses it
    assert!(p.is_err());
    let list = addable(&r, &g, &Pending::FromInput(PortRef::new(c, "color")));
    assert!(list.iter().all(|s| s.type_id != "t.mask"));
}

#[test]
fn port_choice_prefers_the_primary_port_then_an_exact_kind() {
    assert_eq!(
        input_for(&crate::test_nodes::CHAIN, PortKind::Height),
        Some("height")
    );
    assert_eq!(
        input_for(&crate::test_nodes::CHAIN, PortKind::Mask),
        Some("fx.mask")
    );
    assert_eq!(
        input_for(&crate::test_nodes::SCALAR, PortKind::Mask),
        Some("s")
    );
    assert_eq!(input_for(&crate::test_nodes::COLOR, PortKind::Mask), None);
    assert_eq!(
        output_for(&crate::test_nodes::CHAIN, PortKind::Scalar),
        Some("height")
    );
    assert_eq!(output_for(&crate::test_nodes::MASK, PortKind::Color), None);
}

#[test]
fn moved_positions_snap_and_skip_missing_nodes() {
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let start = BTreeMap::from([(a, [0.0, 0.0]), (NodeId(77), [1.0, 1.0])]);
    assert_eq!(moved(&g, &start, [9.0, 3.0], true), vec![(a, [16.0, 0.0])]);
    assert_eq!(moved(&g, &start, [9.0, 3.0], false), vec![(a, [9.0, 3.0])]);
}

#[test]
fn plans_become_one_transaction() {
    let r = registry();
    let mut g = GraphDoc::new();
    let a = add(&mut g, "t.source", [0.0, 0.0]);
    let p = plan_delete(&g, &r, &BTreeSet::from([a]));
    let tx = p.into_tx();
    assert_eq!(tx.label, "Delete");
    assert_eq!(tx.edits.len(), 1);
    assert_eq!(spec_of(&g, &r, a).map(|s| s.type_id), Some("t.source"));
    assert_eq!(
        port_kind(&g, &r, &PortRef::new(a, "height"), Side::Out),
        Some(PortKind::Height)
    );
}

/// An added Output writes the input that its first wire goes to, in every way to add it.
#[test]
fn an_added_output_writes_its_wired_input() {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut g = GraphDoc::new();
    let palette = add(&mut g, "color.palette_map", [0.0, 0.0]);
    let slope = add(&mut g, "datamaps.slope", [0.0, 0.0]);
    let land = add(&mut g, "landform.landform", [0.0, 0.0]);
    let written = |p: Plan| {
        let mut g = g.clone();
        apply(&mut g, &p);
        let n = &g.nodes[&p.select[0]];
        match n.params.get("port") {
            Some(terrane_core::params::ParamValue::Enum(v)) => v.clone(),
            _ => String::new(),
        }
    };
    let at = [0.0, 0.0];
    let pick = |p: Pending| written(plan_add(&g, &r, "basic.output", at, &p).expect("plan"));
    assert_eq!(pick(Pending::Node(palette)), "color");
    assert_eq!(pick(Pending::Node(slope)), "mask");
    assert_eq!(pick(Pending::Node(land)), "");
    assert_eq!(pick(Pending::None), "");
    let mask = PortRef::new(land, "mask");
    assert_eq!(pick(Pending::FromOutput(mask.clone())), "mask");
    let hint = plan_add_to(&g, &r, "basic.output", at, &mask, "mask");
    assert_eq!(written(hint.expect("plan")), "mask");
}
