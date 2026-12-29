//! Every way to add a node connects the same inputs (`terrane_app_core::wiring`), in one undo
//! step: the graph (a dropped wire, Tab, an Add next chip), the node library and
//! `graph.connect_types`. While a lesson runs, a node gets only its first wire.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::dispatch::{Outcome, dispatch};
use terrane_app_core::state::AppState;
use terrane_core::graph::{NodeId, PortRef};
use terrane_core::registry::Registry;
use terrane_panel_graph::ops::{self, Pending, Plan};
use terrane_panel_sidebar::nodes_tab;

const WATER: &str = "water.water_bodies";
const PALETTE: &str = "color.palette_map";

/// Landform, Hydraulic Erosion, Thermal Erosion and Water Bodies in a chain (nodes 0 to 3).
fn terrain(dir: &Path) -> AppState {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.join("config")));
    let insert = Action::from_id("graph.insert", &json!({"type_id": "landform.landform"}));
    assert_eq!(dispatch(&mut s, insert.expect("parses")), Outcome::Done);
    for (from, to) in [
        ("landform.landform", "erosion.hydraulic_erosion"),
        ("erosion.hydraulic_erosion", "erosion.thermal_erosion"),
        ("erosion.thermal_erosion", WATER),
    ] {
        connect_types(&mut s, (from, "height"), (to, "height"));
    }
    assert_eq!(s.doc.project.graph.edges.len(), 3);
    assert!(s.pending_toasts().is_empty(), "one wire needs no message");
    s
}

fn connect_types(s: &mut AppState, from: (&str, &str), to: (&str, &str)) {
    let args = json!({"from": {"type": from.0, "port": from.1},
        "to": {"type": to.0, "port": to.1}, "add_to": true});
    let a = Action::from_id("graph.connect_types", &args).expect("parses");
    assert_eq!(dispatch(s, a), Outcome::Done);
}

/// Run what a panel queued.
fn run_queue(s: &mut AppState) {
    for a in s.take_queue() {
        assert_eq!(dispatch(s, a), Outcome::Done);
    }
}

/// The wires as text, without regard to their order.
fn wires(s: &AppState) -> BTreeSet<String> {
    let g = &s.doc.project.graph;
    let end = |p: &PortRef| format!("{}:{}", g.nodes[&p.node].type_id, p.port);
    g.edges
        .iter()
        .map(|e| format!("{} -> {}", end(&e.from), end(&e.to)))
        .collect()
}

/// Add Palette Map after Water Bodies through the graph panel's plans.
fn by_graph(s: &mut AppState, add: impl Fn(&AppState) -> (Plan, Vec<NodeId>)) {
    let (mut plan, start) = add(s);
    let reg = s.registry().clone();
    let text = ops::connect_inputs(&s.doc.project.graph, &reg, &mut plan, &start);
    assert_eq!(text.as_deref(), Some("Connected: Value, Flow."));
    assert_eq!(dispatch(s, Action::Apply(plan.into_tx())), Outcome::Done);
}

fn by_pending(s: &mut AppState, pending: &Pending) {
    by_graph(s, |s| {
        let g = &s.doc.project.graph;
        let plan = ops::plan_add(g, s.registry(), PALETTE, [900.0, 0.0], pending);
        let start = ops::start_nodes(g, pending).expect("not loose");
        (plan.expect("fits"), start)
    });
}

#[test]
fn every_route_makes_the_same_wires_in_one_undo_step() {
    let water = NodeId(3);
    let height = PortRef::new(water, "height");
    type Route<'a> = (&'a str, Box<dyn Fn(&mut AppState) + 'a>);
    let routes: Vec<Route> = vec![
        (
            "a dropped wire",
            Box::new(|s| by_pending(s, &Pending::FromOutput(height.clone()))),
        ),
        (
            "Tab on the selected node",
            Box::new(|s| by_pending(s, &Pending::Node(water))),
        ),
        (
            "an Add next chip",
            Box::new(|s| {
                by_graph(s, |s| {
                    let g = &s.doc.project.graph;
                    let at = [900.0, 0.0];
                    let plan = ops::plan_add_to(g, s.registry(), PALETTE, at, &height, "value");
                    (plan.expect("fits"), vec![water])
                });
            }),
        ),
        (
            "the node library",
            Box::new(|s| {
                s.selection.select(water);
                assert!(nodes_tab::insert(s, PALETTE, None));
                run_queue(s);
                assert_eq!(s.pending_toasts()[0].1, "Connected: Value, Flow.");
            }),
        ),
        (
            "graph.connect_types",
            Box::new(|s| {
                connect_types(s, (WATER, "height"), (PALETTE, "value"));
                assert_eq!(s.pending_toasts()[0].1, "Connected: Value, Flow.");
            }),
        ),
    ];
    for (name, add) in routes {
        let d = tempfile::tempdir().expect("temp dir");
        let mut s = terrain(d.path());
        let before = wires(&s);
        let steps = s.history.len();
        add(&mut s);
        let mut want = before.clone();
        want.insert("water.water_bodies:height -> color.palette_map:value".into());
        want.insert("erosion.hydraulic_erosion:flow -> color.palette_map:flow".into());
        assert_eq!(wires(&s), want, "{name}");
        assert_eq!(s.history.len(), steps + 1, "{name}: one undo step");
        assert_eq!(s.history.undo_label(), Some("Add Palette Map"), "{name}");
        assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
        assert_eq!(wires(&s), before, "{name}: undo removes every wire");
        assert_eq!(s.doc.project.graph.nodes.len(), 4, "{name}");
        assert_eq!(dispatch(&mut s, Action::Redo), Outcome::Done);
        assert_eq!(wires(&s), want, "{name}: redo");
    }
}

#[test]
fn a_node_gets_only_its_first_wire_while_a_lesson_runs() {
    let d = tempfile::tempdir().expect("temp dir");
    let mut s = terrain(d.path());
    s.ui.lesson_running = true;
    s.selection.select(NodeId(3));
    assert!(nodes_tab::insert(&mut s, PALETTE, None));
    run_queue(&mut s);
    assert_eq!(s.doc.project.graph.edges.len(), 4);
    assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
    connect_types(&mut s, (WATER, "height"), (PALETTE, "value"));
    assert_eq!(s.doc.project.graph.edges.len(), 4);
    assert!(s.pending_toasts().is_empty());
}

/// The button of a lesson adds an Output that writes the input with the wire.
#[test]
fn an_output_added_by_an_action_writes_its_wired_input() {
    let d = tempfile::tempdir().expect("temp dir");
    let mut s = terrain(d.path());
    connect_types(&mut s, (WATER, "height"), (PALETTE, "value"));
    connect_types(&mut s, (PALETTE, "color"), ("basic.output", "color"));
    let g = &s.doc.project.graph;
    let output = g.nodes.values().find(|n| n.type_id == "basic.output");
    assert!(terrane_app_core::import::writes(
        output.expect("added"),
        "color"
    ));
}
