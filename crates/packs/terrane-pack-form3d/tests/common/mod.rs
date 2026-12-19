//! Test helpers: an engine with the form3d pack and the testkit fixture sources.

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
use terrane_testkit::fixtures::{self, Terrain, source_type};

pub fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_pack_form3d::register(&mut r);
    Arc::new(r)
}

pub fn engine() -> Engine {
    Engine::new(registry(), Budget::new(4 << 30))
}

/// A world of `w x h` metres at the origin.
pub fn world(w: f64, h: f64) -> WorldInfo {
    WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::new(w, h)),
        ..WorldInfo::default()
    }
}

/// A graph: an optional height source and the node.
pub struct Rig {
    pub doc: GraphDoc,
    pub node: NodeId,
}

pub fn rig(type_id: &str, params: &Params, terrain: Option<Terrain>) -> Rig {
    let mut g = GraphDoc::new();
    let mut n = NodeDoc::new(type_id);
    n.params = params.clone();
    let node = g.add_node(n);
    if let Some(t) = terrain {
        let mut h = NodeDoc::new(source_type(PortKind::Height));
        h.params.set("variant", ParamValue::Int(t.variant()));
        h.params.set("salt", ParamValue::Int(1));
        let height = g.add_node(h);
        g.connect(Edge {
            from: PortRef::new(height, "out"),
            to: PortRef::new(node, "height"),
            slot: 0,
        })
        .unwrap();
    }
    Rig { doc: g, node }
}

/// The source height alone on `r`.
pub fn source(e: &Engine, terrain: Terrain, r: Region, w: &WorldInfo) -> Field {
    let mut g = GraphDoc::new();
    let mut h = NodeDoc::new(source_type(PortKind::Height));
    h.params.set("variant", ParamValue::Int(terrain.variant()));
    h.params.set("salt", ParamValue::Int(1));
    let id = g.add_node(h);
    eval(e, &g, id, "out", r, w)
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

/// The whole of `parts` pasted together on `whole`.
pub fn tiled(
    e: &Engine,
    doc: &GraphDoc,
    node: NodeId,
    port: &str,
    whole: Region,
    w: &WorldInfo,
) -> Field {
    let mut out = Field::new(terrane_core::field::FieldKind::Height, whole);
    for t in terrane_testkit::cfg::tile_layout(&whole) {
        let f = eval(e, doc, node, port, t, w);
        out.paste(&f).unwrap();
    }
    out
}
