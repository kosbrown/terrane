//! An Output that writes an input without a wire gives an empty file. The node says so in the
//! graph, but a build does not evaluate the notices of the node. The plan of the build gives the
//! same sentence (version 1.1.3).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use terrane_core::build::plan::{BuildInput, BuildPlan};
use terrane_core::build::profile::BuildProfile;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts, ResourceTable};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;

const EMPTY: &str = "nothing is connected there";

fn engine() -> Engine {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Engine::new(Arc::new(r), Budget::new(1 << 30))
}

/// An Output with these settings, and a Constant node with a wire to each input of `wires`.
fn graph(settings: &[(&str, &str)], wires: &[&str]) -> (GraphDoc, NodeId) {
    let mut g = GraphDoc::new();
    let source = g.add_node(NodeDoc::new("basic.constant"));
    let mut n = NodeDoc::new("basic.output");
    for (k, v) in settings {
        n.params.set(*k, ParamValue::Enum((*v).into()));
    }
    let out = g.add_node(n);
    for port in wires {
        g.connect(Edge {
            from: PortRef::new(source, port),
            to: PortRef::new(out, port),
            slot: 0,
        })
        .unwrap();
    }
    (g, out)
}

fn plan_notices(e: &Engine, g: &GraphDoc) -> Vec<String> {
    BuildPlan::new(&BuildInput {
        engine: e,
        graph: &GraphSnapshot::new(g.clone(), 0),
        world: EvalOpts::default().world,
        resources: Arc::new(ResourceTable::new()),
        profile: &BuildProfile::new("test", 64, 64),
        threads: 1,
        compute: None,
        budget: 1 << 30,
        variant: 0,
    })
    .unwrap()
    .notices
}

/// The notices that the node itself gives in the graph.
fn node_notices(e: &Engine, g: &GraphDoc, out: NodeId, port: &str) -> Vec<String> {
    let opts = EvalOpts::default();
    let reply = e.evaluate_full(
        &GraphSnapshot::new(g.clone(), 0),
        &PortRef::new(out, port),
        opts.world.grid_region(32),
        &opts,
        &CancelToken::new(),
    );
    assert!(reply.result.is_ok());
    reply.report.warnings.into_iter().map(|w| w.1).collect()
}

/// The settings of an Output, and the notices that they must give.
type Case<'a> = (&'a [(&'a str, &'a str)], &'a [&'a str]);

#[test]
fn the_plan_and_the_node_say_the_same_about_an_empty_output() {
    let e = engine();
    let cases: [Case; 7] = [
        (&[("port", "height")], &[]),
        (&[("port", "mask")], &["height"]),
        (&[("port", "height")], &["mask"]),
        (&[("port", "color"), ("depth", "u8")], &["height", "mask"]),
        (&[("port", "points"), ("format", "csv")], &["height"]),
        (&[("port", "height"), ("layout", "normal_map")], &[]),
        (&[("port", "height"), ("format", "obj")], &["mask"]),
    ];
    for (settings, wires) in cases {
        let (g, out) = graph(settings, wires);
        let node = node_notices(&e, &g, out, settings[0].1);
        assert_eq!(node.len(), 1, "{settings:?} {wires:?}: {node:?}");
        assert!(node[0].contains(EMPTY), "{node:?}");
        let plan = plan_notices(&e, &g);
        assert!(plan.contains(&node[0]), "{settings:?} {wires:?}: {plan:?}");
    }
}

#[test]
fn an_output_with_its_wire_gives_no_such_notice() {
    let e = engine();
    for port in ["height", "mask"] {
        let (g, _) = graph(&[("port", port)], &[port]);
        let plan = plan_notices(&e, &g);
        assert!(!plan.iter().any(|n| n.contains(EMPTY)), "{plan:?}");
    }
}

/// Two empty Outputs give the sentence only once.
#[test]
fn the_same_notice_is_given_once() {
    let (mut g, _) = graph(&[("port", "height")], &[]);
    let mut second = NodeDoc::new("basic.output");
    second.params.set("name", ParamValue::Text("second".into()));
    g.add_node(second);
    let plan = plan_notices(&engine(), &g);
    assert_eq!(plan.iter().filter(|n| n.contains(EMPTY)).count(), 1);
}
