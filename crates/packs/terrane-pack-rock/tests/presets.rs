//! N07: the rock presets parse, name only parameters that Rock Layers and Rock Joints have,
//! keep their values through `Params::normalize` (all inside the hard ranges), and evaluate
//! as a chain through the real engine (the surface pack is a dev-dependency only).

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::sync::Arc;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::region::DRect;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_pack_rock::presets::{PRESETS, ROCK_JOINTS, ROCK_LAYERS, preset};
use terrane_testkit::fixtures::{self, Terrain, source_type};

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    fixtures::register(&mut r);
    terrane_pack_surface::register(&mut r);
    terrane_pack_rock::register(&mut r);
    Arc::new(r)
}

#[test]
fn presets_match_the_surface_specs() {
    let reg = registry();
    for p in PRESETS {
        assert_eq!(p.stages.len(), 2);
        for s in p.stages {
            assert!(s.type_id == ROCK_LAYERS || s.type_id == ROCK_JOINTS);
            let spec = reg.spec(s.type_id).unwrap();
            let raw = s.params().unwrap();
            let norm = Params::normalize(spec.params, &raw).unwrap();
            for (id, v) in raw.iter() {
                assert!(
                    spec.params.iter().any(|q| q.id == id),
                    "{} {}: unknown parameter `{id}`",
                    p.id,
                    s.type_id
                );
                assert_eq!(
                    norm.get(id),
                    Some(v),
                    "{} {} `{id}` was changed",
                    p.id,
                    s.type_id
                );
            }
        }
    }
    assert_eq!(preset("layered_rock").unwrap().label, "Layered rock");
}

#[test]
fn every_preset_evaluates_as_a_chain() {
    let reg = registry();
    let engine = Engine::new(reg, Budget::new(1 << 30));
    let world = WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::splat(2048.0)),
        ..WorldInfo::default()
    };
    for p in PRESETS {
        let mut g = GraphDoc::new();
        let mut h = NodeDoc::new(source_type(terrane_core::data::PortKind::Height));
        h.params
            .set("variant", ParamValue::Int(Terrain::Rolling.variant()));
        let src = g.add_node(h);
        let first = g.next_id;
        p.patch_for(&g).unwrap().apply(&mut g).unwrap();
        let last = NodeId(g.next_id - 1);
        g.connect(Edge {
            from: PortRef::new(src, "out"),
            to: PortRef::new(NodeId(first), "height"),
            slot: 0,
        })
        .unwrap();
        let reg2 = registry();
        assert!(g.check(&reg2).is_empty(), "{:?}", g.check(&reg2));
        let opts = EvalOpts {
            world: world.clone(),
            ..EvalOpts::build(128)
        };
        let d = engine
            .evaluate(
                &GraphSnapshot::new(g.clone(), 0),
                &PortRef::new(last, "height"),
                world.grid_region(128),
                &opts,
                &CancelToken::new(),
            )
            .unwrap();
        let f = d.as_field().unwrap();
        assert!(f.all_finite(), "{}", p.id);
        let base = engine
            .evaluate(
                &GraphSnapshot::new(g.clone(), 0),
                &PortRef::new(src, "out"),
                world.grid_region(128),
                &opts,
                &CancelToken::new(),
            )
            .unwrap();
        assert!(!f.bits_eq(base.as_field().unwrap()), "{}: no change", p.id);
    }
}
