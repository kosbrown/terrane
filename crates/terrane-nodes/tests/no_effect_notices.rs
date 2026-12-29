//! Notices for a setting or a wire that changes nothing (version 1.1.3). Before, the node gave
//! its result without a word.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::mask_blend::MASK_PORT;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;

fn engine() -> Engine {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Engine::new(Arc::new(r), Budget::new(1 << 30))
}

/// A node with these settings. Each wire comes from a Constant node: `(its output, input)`.
fn graph(
    type_id: &str,
    settings: &[(&str, ParamValue)],
    wires: &[(&str, &str)],
) -> (GraphDoc, NodeId) {
    let mut g = GraphDoc::new();
    let source = g.add_node(NodeDoc::new("basic.constant"));
    let mut n = NodeDoc::new(type_id);
    for (k, v) in settings {
        n.params.set(*k, v.clone());
    }
    let node = g.add_node(n);
    for (from, to) in wires {
        g.connect(Edge {
            from: PortRef::new(source, from),
            to: PortRef::new(node, to),
            slot: 0,
        })
        .unwrap();
    }
    (g, node)
}

/// The notices of the node for a view of `res` pixels (the world is 16,384 m wide).
fn notices(e: &Engine, (g, node): (GraphDoc, NodeId), res: u32) -> Vec<String> {
    let opts = EvalOpts::default();
    let reply = e.evaluate_full(
        &GraphSnapshot::new(g, 0),
        &PortRef::new(node, "height"),
        opts.world.grid_region(res),
        &opts,
        &CancelToken::new(),
    );
    assert!(reply.result.is_ok(), "{:?}", reply.result.err());
    reply.report.warnings.into_iter().map(|w| w.1).collect()
}

#[test]
fn point_stamp_says_that_shape_has_no_wire() {
    let e = engine();
    let text = "Shape is Input, but nothing is connected to Shape.";
    let input = [("shape", ParamValue::Enum("input".into()))];
    let without = graph("compose.point_stamp", &input, &[("height", "height")]);
    assert_eq!(notices(&e, without, 64), [text]);
    let wires = [("height", "height"), ("height", "shape")];
    let with = graph("compose.point_stamp", &input, &wires);
    assert_eq!(notices(&e, with, 64), [""; 0]);
    let other = graph("compose.point_stamp", &[], &[("height", "height")]);
    assert_eq!(notices(&e, other, 64), [""; 0]);
}

#[test]
fn droplet_nodes_say_that_the_pixels_are_too_large() {
    let e = engine();
    for type_id in ["erosion.debris_settle", "erosion.rill_lines"] {
        let at = |res| notices(&e, graph(type_id, &[], &[("height", "height")]), res);
        assert_eq!(
            at(128),
            ["No effect: one pixel is 128 m wide, and this node needs 64 m or less."]
        );
        assert_eq!(
            at(255),
            ["No effect: one pixel is 64.3 m wide, and this node needs 64 m or less."]
        );
        assert_eq!(at(256), [""; 0]);
    }
}

#[test]
fn a_mask_without_a_ground_gives_a_notice() {
    let e = engine();
    let mask = ("mask", MASK_PORT);
    for (type_id, input, label) in [
        ("landform.landform", "base", "Base"),
        ("compose.point_stamp", "height", "Height"),
    ] {
        let text = format!("Mask has no effect, because {label} has no wire.");
        assert_eq!(notices(&e, graph(type_id, &[], &[mask]), 64), [text]);
        let both = graph(type_id, &[], &[("height", input), mask]);
        assert_eq!(notices(&e, both, 64), [""; 0]);
        assert_eq!(notices(&e, graph(type_id, &[], &[]), 64), [""; 0]);
    }
}

#[test]
fn talus_apron_says_that_one_angle_replaces_the_other() {
    let e = engine();
    let at = |talus: f64, cliff: f64| {
        let settings = [
            ("talus", ParamValue::Angle(talus)),
            ("cliff_angle", ParamValue::Angle(cliff)),
            ("sim_res", ParamValue::Int(64)),
        ];
        let g = graph("erosion.talus_apron", &settings, &[("height", "height")]);
        notices(&e, g, 64)
    };
    assert_eq!(
        at(50.0, 40.0),
        ["Talus angle is above Cliff angle, so it is used for both."]
    );
    assert_eq!(at(40.0, 40.0), [""; 0]);
    assert_eq!(at(34.0, 50.0), [""; 0]);
}
