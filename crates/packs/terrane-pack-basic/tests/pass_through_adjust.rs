//! M3 cross-pack check: the pass-through nodes (Send, Receive, Wire Point; HL14) and the
//! Output-adjust group (HL18).
//!
//! Evaluation skips a pass-through node (`terrane_core::graph::links`), so an adjust group set on
//! one would change the node's own view but never the nodes after it. The pass-through nodes
//! therefore do not offer the group, and a group left in a file has no effect anywhere.
//!
//! Run: `cargo test -p terrane-pack-basic --test pass_through_adjust`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::eval::adjust::{self, GAIN};
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::links::{RECEIVE_TYPE, SEND_TYPE, WIRE_POINT_TYPE};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// Resolution of the check (the nodes under test only pass fields on).
const CHECK_RES: u32 = 64;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    Arc::new(r)
}

fn wire(g: &mut GraphDoc, from: NodeId, to: NodeId) {
    g.connect(Edge {
        from: PortRef::new(from, "height"),
        to: PortRef::new(to, "height"),
        slot: 0,
    })
    .unwrap();
}

#[test]
fn pass_through_nodes_do_not_offer_the_group() {
    let reg = registry();
    for id in [SEND_TYPE, RECEIVE_TYPE, WIRE_POINT_TYPE] {
        assert!(!adjust::supports(reg.spec(id).unwrap()), "{id}");
    }
}

/// Noise -> Wire Point with Gain 0 left in the file: the Wire Point's own view shows the
/// unchanged noise, as every node after it does (they skip the Wire Point).
#[test]
fn a_group_left_on_a_wire_point_changes_nothing() {
    let mut p = Project::new("pass-through adjust");
    let g = &mut p.graph;
    let noise = g.add_node(NodeDoc::new("basic.noise"));
    let mut dot_doc = NodeDoc::new(WIRE_POINT_TYPE);
    dot_doc.params.set(GAIN, ParamValue::Float(0.0));
    let dot = g.add_node(dot_doc);
    wire(g, noise, dot);

    let engine = Engine::new(registry(), Budget::new(1 << 26));
    let snap = GraphSnapshot::new(p.graph.clone(), 0);
    let opts = EvalOpts {
        world: p.world.clone(),
        ..EvalOpts::build(CHECK_RES)
    };
    let region = p.world.grid_region(CHECK_RES);
    let height = |id: NodeId| {
        let d = engine
            .evaluate(
                &snap,
                &PortRef::new(id, "height"),
                region,
                &opts,
                &CancelToken::new(),
            )
            .unwrap();
        d.as_field().unwrap().data().to_vec()
    };
    assert_eq!(height(dot), height(noise));
}
