//! The notice of the coast nodes on ground that is all above the sea level: they change nothing
//! there. A part of the map can be dry in a world with a sea, so a tile gives no notice.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use terrane_core::ctx::NO_SEA_NOTICE;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphSnapshot, NodeDoc, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;

const RES: u32 = 64;

/// The run-time notices of `type_id` on ground of the height `ground`, for the whole world or for
/// one tile of it.
fn notices(
    type_id: &str,
    port: &str,
    ground: f64,
    set: &[(&str, ParamValue)],
    tile: bool,
) -> Vec<String> {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut p = Project::new("Coast");
    let mut plane = NodeDoc::new("landform.plane");
    plane.params.set("level", ParamValue::Float(ground));
    let plane = p.graph.add_node(plane);
    let mut node = NodeDoc::new(type_id);
    for (id, value) in set {
        node.params.set(*id, value.clone());
    }
    let node = p.graph.add_node(node);
    let out = reg.spec("landform.plane").unwrap().outputs[0].id;
    p.graph
        .connect(Edge {
            from: PortRef::new(plane, out),
            to: PortRef::new(node, "height"),
            slot: 0,
        })
        .unwrap();
    let whole = p.world.grid_region(RES);
    let region = match tile {
        true => Region {
            w: whole.w / 2,
            h: whole.h / 2,
            ..whole
        },
        false => whole,
    };
    let opts = EvalOpts {
        world: p.world.clone(),
        ..EvalOpts::build(RES)
    };
    let engine = Engine::new(Arc::new(reg), Budget::new(1 << 30));
    let snap = GraphSnapshot::new(p.graph.clone(), 0);
    let to = PortRef::new(node, port);
    let out = engine.evaluate_full(&snap, &to, region, &opts, &CancelToken::new());
    out.result.unwrap();
    out.report.warnings.into_iter().map(|(_, w)| w).collect()
}

#[test]
fn a_coast_node_on_dry_ground_says_that_it_changes_nothing() {
    let all = [
        ("water.coastline_shaper", "height"),
        ("datamaps.coastal_fetch", "fetch"),
        ("ice.pack_ice", "height"),
        ("water.water_bodies", "water"),
    ];
    for (type_id, port) in all {
        // no place has enough rain for a stream of Water Bodies
        let set: &[(&str, ParamValue)] = match type_id {
            "water.water_bodies" => &[("stream_area", ParamValue::Float(10_000.0))],
            _ => &[],
        };
        let dry = notices(type_id, port, 300.0, set, false);
        assert_eq!(dry, [NO_SEA_NOTICE], "{type_id}");
        let sea = notices(type_id, port, -300.0, &[], false);
        assert!(
            !sea.iter().any(|w| w == NO_SEA_NOTICE),
            "{type_id}: {sea:?}"
        );
        if type_id != "water.water_bodies" {
            // Water Bodies always reads the whole world first
            assert!(
                notices(type_id, port, 300.0, &[], true).is_empty(),
                "{type_id}"
            );
        }
    }
}

#[test]
fn the_notice_is_only_for_the_sea() {
    let no_sea = [("sea", ParamValue::Enum("none".into()))];
    assert!(notices("water.water_bodies", "water", 300.0, &no_sea, false).is_empty());
    let own_level = [("use_sea_level", ParamValue::Bool(false))];
    assert!(notices("ice.pack_ice", "height", 300.0, &own_level, false).is_empty());
}
