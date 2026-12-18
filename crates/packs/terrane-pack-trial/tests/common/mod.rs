//! Helpers shared by the trial pack's integration tests: test graphs fed by the testkit fixture
//! sources, and an engine with the trial nodes.

#![allow(dead_code, clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::data::PortKind;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_testkit::fixtures::source_type;

/// The trial pack and the testkit fixture sources.
pub fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_testkit::fixtures::register(&mut r);
    terrane_pack_trial::register(&mut r);
    assert!(r.problems().is_empty(), "{:?}", r.problems());
    Arc::new(r)
}

pub fn engine() -> Engine {
    Engine::new(registry(), Budget::new(2 << 30))
}

/// A fixture source of `kind` (variant 0) with `salt`.
pub fn source(g: &mut GraphDoc, kind: PortKind, salt: i64) -> NodeId {
    let mut s = NodeDoc::new(source_type(kind));
    s.params.set("variant", ParamValue::Int(0));
    s.params.set("salt", ParamValue::Int(salt));
    g.add_node(s)
}

pub fn wire(g: &mut GraphDoc, from: NodeId, port: &str, to: NodeId, to_port: &str, slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from, port),
        to: PortRef::new(to, to_port),
        slot,
    })
    .unwrap();
}

/// `spec`'s node with `params`, every input fed by a fixture source (two for a variadic input).
pub fn graph_for(spec: &NodeSpec, params: Params) -> (GraphSnapshot, NodeId) {
    let mut g = GraphDoc::new();
    let mut doc = NodeDoc::new(spec.type_id);
    doc.params = params;
    let n = g.add_node(doc);
    for (k, i) in spec.inputs.iter().enumerate() {
        let slots = if i.variadic { 2 } else { 1 };
        for slot in 0..slots {
            let s = source(&mut g, i.kind, (k as i64) * 16 + slot as i64 + 1);
            wire(&mut g, s, "out", n, i.id, slot);
        }
    }
    (GraphSnapshot::new(g, 0), n)
}
