//! HL14: the fixture project `tests/fixtures/m3/HL14.terrane` (Switch, Send, Receive and Wire
//! Point in one small graph). The test builds the project in code, checks that the saved file
//! equals it (TERRANE_BLESS=1 writes the file), that it passes `GraphDoc::check`, and that every
//! wiring node gives exactly the height of the node it stands for.
//!
//! The graph: Rolling Hills (fBm) and Ridges (ridged noise) go into Pick (a Switch, index 2 =
//! Ridges), Pick into Send (channel "terrain"); far away, Receive (channel "terrain") feeds Dot (a
//! Wire Point), Dot feeds Smooth (a Blur). The CLI renders of the handoff use these labels.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::Arc;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_testkit::golden::bless_requested;

/// Resolution of the evaluation check (small: the nodes under test only pass fields on).
const CHECK_RES: u32 = 128;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    Arc::new(r)
}

fn project_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/m3/HL14.terrane")
}

fn node(
    g: &mut GraphDoc,
    type_id: &str,
    label: &str,
    pos: [f32; 2],
    set: &[(&str, ParamValue)],
) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    n.label = Some(label.to_string());
    n.pos = pos;
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, from: NodeId, to: NodeId, input: &str, slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from, "height"),
        to: PortRef::new(to, input),
        slot,
    })
    .unwrap();
}

fn text(v: &str) -> ParamValue {
    ParamValue::Text(v.into())
}

/// The HL14 fixture (see the module documentation).
fn project() -> Project {
    let mut p = Project::new("HL14 wiring nodes");
    let g = &mut p.graph;
    let hills = node(
        g,
        "basic.noise",
        "Rolling Hills",
        [0.0, 0.0],
        &[("seed", ParamValue::Seed(5))],
    );
    let ridges = node(
        g,
        "basic.noise",
        "Ridges",
        [0.0, 180.0],
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(17)),
            ("period", ParamValue::Float(5000.0)),
            ("warp", ParamValue::Float(500.0)),
            ("amplitude", ParamValue::Float(1800.0)),
        ],
    );
    let pick = node(
        g,
        "basic.switch",
        "Pick",
        [260.0, 80.0],
        &[("index", ParamValue::Int(2))],
    );
    let send = node(
        g,
        "basic.send",
        "Send",
        [500.0, 80.0],
        &[("channel", text("terrain"))],
    );
    let receive = node(
        g,
        "basic.receive",
        "Receive",
        [260.0, 420.0],
        &[("channel", text("terrain"))],
    );
    let dot = node(g, "basic.wire_point", "Dot", [500.0, 420.0], &[]);
    let smooth = node(
        g,
        "basic.blur",
        "Smooth",
        [740.0, 420.0],
        &[("radius", ParamValue::Float(60.0))],
    );
    wire(g, hills, pick, "a", 0);
    wire(g, ridges, pick, "b", 0);
    wire(g, pick, send, "height", 0);
    wire(g, receive, dot, "height", 0);
    wire(g, dot, smooth, "height", 0);
    p
}

fn load_or_bless() -> Project {
    let path = project_path();
    let built = project();
    if bless_requested() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        built.save(&path).unwrap();
    }
    let loaded = Project::load(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (TERRANE_BLESS=1 writes it)", path.display()))
        .project;
    assert_eq!(
        loaded.graph, built.graph,
        "the file differs from the built project"
    );
    loaded
}

fn label_id(p: &Project, label: &str) -> NodeId {
    *p.graph
        .nodes
        .iter()
        .find(|(_, n)| n.label.as_deref() == Some(label))
        .unwrap()
        .0
}

#[test]
fn the_fixture_loads_checks_and_every_wiring_node_passes_its_source_on() {
    let p = load_or_bless();
    let reg = registry();
    let issues = p.graph.check(&reg);
    assert!(issues.is_empty(), "{issues:?}");
    let engine = Engine::new(reg, Budget::new(1 << 28));
    let snap = GraphSnapshot::new(p.graph.clone(), 0);
    let opts = EvalOpts {
        world: p.world.clone(),
        ..EvalOpts::build(CHECK_RES)
    };
    let region = p.world.grid_region(CHECK_RES);
    let height = |label: &str| {
        let d = engine
            .evaluate(
                &snap,
                &PortRef::new(label_id(&p, label), "height"),
                region,
                &opts,
                &CancelToken::new(),
            )
            .unwrap_or_else(|e| panic!("{label}: {e:?}"));
        let f = d.as_field().unwrap().clone();
        assert!(f.all_finite(), "{label}");
        f.data().to_vec()
    };
    let ridges = height("Ridges");
    assert_ne!(ridges, height("Rolling Hills"));
    for label in ["Pick", "Send", "Receive", "Dot"] {
        assert_eq!(height(label), ridges, "{label} passes Ridges on");
    }
}
