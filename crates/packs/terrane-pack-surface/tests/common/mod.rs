//! Test helpers: an engine with the surface pack and the testkit fixture sources.

#![allow(clippy::unwrap_used, dead_code)]

use glam::DVec2;
use std::sync::Arc;
use terrane_core::data::PortKind;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::{DRect, Region};
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_testkit::fixtures::{self, MaskShape, Terrain, source_type};

pub fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_pack_surface::register(&mut r);
    Arc::new(r)
}

pub fn engine() -> Engine {
    Engine::new(registry(), Budget::new(4 << 30))
}

/// A square world of `size` metres at the origin.
pub fn world(size: f64) -> WorldInfo {
    WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::splat(size)),
        ..WorldInfo::default()
    }
}

/// A graph: a height source, an optional mask source and the node.
pub struct Rig {
    pub doc: GraphDoc,
    pub node: NodeId,
    pub height: NodeId,
}

pub fn rig(type_id: &str, params: &Params, terrain: Terrain, mask: Option<MaskShape>) -> Rig {
    let mut g = GraphDoc::new();
    let mut h = NodeDoc::new(source_type(PortKind::Height));
    h.params.set("variant", ParamValue::Int(terrain.variant()));
    h.params.set("salt", ParamValue::Int(1));
    let height = g.add_node(h);
    let mut n = NodeDoc::new(type_id);
    n.params = params.clone();
    let node = g.add_node(n);
    g.connect(Edge {
        from: PortRef::new(height, "out"),
        to: PortRef::new(node, "height"),
        slot: 0,
    })
    .unwrap();
    if let Some(m) = mask {
        let mut s = NodeDoc::new(source_type(PortKind::Mask));
        s.params.set("variant", ParamValue::Int(m.variant()));
        s.params.set("salt", ParamValue::Int(2));
        let id = g.add_node(s);
        g.connect(Edge {
            from: PortRef::new(id, "out"),
            to: PortRef::new(node, "mask"),
            slot: 0,
        })
        .unwrap();
    }
    Rig {
        doc: g,
        node,
        height,
    }
}

pub fn eval(
    e: &Engine,
    doc: &GraphDoc,
    node: NodeId,
    port: &str,
    r: Region,
    w: &WorldInfo,
) -> Field {
    let opts = EvalOpts {
        world: w.clone(),
        bypass_cache: true,
        ..EvalOpts::build(1024)
    };
    let snap = GraphSnapshot::new(doc.clone(), 0);
    let d = e
        .evaluate(
            &snap,
            &PortRef::new(node, port),
            r,
            &opts,
            &CancelToken::new(),
        )
        .unwrap_or_else(|err| panic!("{node:?} `{port}`: {err:?}"));
    d.as_field().unwrap().as_ref().clone()
}
