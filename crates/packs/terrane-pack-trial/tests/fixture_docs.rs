//! E1b: the fixture documents for UI scripts, `tests/fixtures/*.terrane` at the workspace root
//! (with their `.assets` folders). Each is built here in code; the test loads the committed file,
//! checks that its graph equals the built one and that it passes `GraphDoc::check`, and evaluates
//! every output of every node with the trial pack.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-trial --test fixture_docs` rewrites the files.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalError, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::paint::{PaintLayer, PaintOp, Stroke};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_pack_trial::fixtures::{KINDS, spec_of};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_trial::register(&mut r);
    Arc::new(r)
}

fn node(g: &mut GraphDoc, type_id: &str, label: &str, pos: [f32; 2]) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    n.label = Some(label.to_string());
    n.pos = pos;
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str, slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from, out),
        to: PortRef::new(to, input),
        slot,
    })
    .unwrap();
}

fn strokes() -> PaintLayer {
    let mut l = PaintLayer::new();
    l.push(
        Stroke::new(
            PaintOp::Paint,
            vec![[2000.0, 3000.0], [6000.0, 5200.0], [9000.0, 4800.0]],
            900.0,
        )
        .hardness(0.4),
    )
    .unwrap();
    l.push(Stroke::dab(PaintOp::Paint, [12000.0, 11000.0], 1500.0).hardness(0.2))
        .unwrap();
    l.push(Stroke::dab(PaintOp::Erase, [6000.0, 5200.0], 400.0).hardness(1.0))
        .unwrap();
    l
}

/// `trial-empty`: a new project with no nodes.
fn empty() -> Project {
    Project::new("Trial empty")
}

/// `trial-landscape`: every trial locality in one graph. Noise feeds Blur (Halo), Place (Pull),
/// Thermal (Global) and Points; Stack composes Blur with two variadic layers (Place, Thermal) and
/// two layer masks (Points density, Thermal deposit); Table and Masks make mask sets from it;
/// Path is a standalone Vector node; Actions carries a paint stroke resource.
fn landscape() -> Project {
    let mut p = Project::new("Trial landscape");
    let rid = p
        .resources
        .insert("Actions strokes", strokes().to_resource().unwrap())
        .unwrap();
    let g = &mut p.graph;
    let noise = node(g, "trial.noise", "Noise", [0.0, 0.0]);
    let blur = node(g, "trial.blur", "Blur", [240.0, -120.0]);
    let place = node(g, "trial.place", "Place", [240.0, 0.0]);
    let thermal = node(g, "trial.thermal", "Thermal", [240.0, 120.0]);
    let points = node(g, "trial.points", "Points", [240.0, 240.0]);
    let stack = node(g, "trial.stack", "Stack", [480.0, 0.0]);
    let table = node(g, "trial.table", "Table", [720.0, -80.0]);
    let masks = node(g, "trial.masks", "Masks", [960.0, -80.0]);
    let actions = node(g, "trial.actions", "Actions", [720.0, 80.0]);
    let path = node(g, "trial.path", "Path", [0.0, 240.0]);
    let _ = path;
    for to in [blur, place, thermal, points] {
        wire(g, noise, "height", to, "height", 0);
    }
    wire(g, blur, "height", stack, "base", 0);
    wire(g, place, "height", stack, "layers", 0);
    wire(g, thermal, "height", stack, "layers", 1);
    wire(g, points, "density", stack, "layer_masks", 0);
    wire(g, thermal, "deposit", stack, "layer_masks", 1);
    wire(g, stack, "height", table, "height", 0);
    wire(g, table, "masks", masks, "masks", 0);
    wire(g, stack, "height", actions, "height", 0);
    if let Some(n) = g.nodes.get_mut(&actions) {
        n.params.set("strokes", ParamValue::Paint(Some(rid)));
    }
    p
}

/// `trial-params`: one fixture node per parameter kind (the Paint one with a stroke resource),
/// the Layer List one fed twice by a Noise, and the `convert` node left unconnected on purpose
/// (it shows the missing-input state).
fn params() -> Project {
    let mut p = Project::new("Trial params");
    let rid = p
        .resources
        .insert("Fixture strokes", strokes().to_resource().unwrap())
        .unwrap();
    let g = &mut p.graph;
    let noise = node(g, "trial.noise", "Noise", [-240.0, 0.0]);
    for (i, k) in KINDS.iter().enumerate() {
        let spec = spec_of(*k);
        let pos = [(i % 6) as f32 * 220.0, (i / 6) as f32 * 140.0];
        let id = node(g, spec.type_id, spec.label, pos);
        if spec.type_id == "trial.param_paint"
            && let Some(n) = g.nodes.get_mut(&id)
        {
            n.params.set("value", ParamValue::Paint(Some(rid)));
        }
        if spec.type_id == "trial.param_layer_list" {
            wire(g, noise, "height", id, "items", 0);
            wire(g, noise, "height", id, "items", 1);
        }
    }
    node(g, "trial.convert_color", "Colour to Height", [0.0, 600.0]);
    p
}

fn documents() -> Vec<(&'static str, Project)> {
    vec![
        ("trial-empty", empty()),
        ("trial-landscape", landscape()),
        ("trial-params", params()),
    ]
}

#[test]
fn fixture_documents_load_check_and_evaluate() {
    let dir = fixtures_dir();
    let bless = std::env::var("TERRANE_BLESS").is_ok_and(|v| v == "1");
    let reg = registry();
    let engine = Engine::new(reg.clone(), Budget::new(1 << 30));
    for (name, built) in documents() {
        let path = dir.join(format!("{name}.terrane"));
        if bless {
            std::fs::create_dir_all(&dir).unwrap();
            built.save(&path).unwrap();
        }
        let loaded = Project::load(&path).unwrap_or_else(|e| {
            panic!(
                "{}: {e} (TERRANE_BLESS=1 writes the fixture documents)",
                path.display()
            )
        });
        assert!(
            loaded.report.resource_problems.is_empty(),
            "{name}: {:?}",
            loaded.report.resource_problems
        );
        let doc = loaded.project;
        assert_eq!(
            doc.graph, built.graph,
            "{name}: the file differs from the built document"
        );
        assert!(
            doc.placeholders(&reg).is_empty(),
            "{name}: unknown node types"
        );
        // the only issue: the `convert` node left unconnected on purpose
        let issues: Vec<_> = doc
            .graph
            .check(&reg)
            .into_iter()
            .filter(|i| {
                doc.graph.nodes.get(&i.node).map(|n| n.type_id.as_str())
                    != Some("trial.convert_color")
            })
            .collect();
        assert!(issues.is_empty(), "{name}: {issues:?}");
        let snap = GraphSnapshot::new(doc.graph.clone(), 0);
        let opts = EvalOpts {
            world: doc.world.clone(),
            resources: doc.resource_table(),
            ..EvalOpts::build(128)
        };
        let region = doc.world.grid_region(128);
        let mut evaluated = 0;
        for (id, n) in &doc.graph.nodes {
            let spec = reg.get(&n.type_id).unwrap().spec();
            for o in spec.outputs {
                let res = engine
                    .evaluate_full(
                        &snap,
                        &PortRef::new(*id, o.id),
                        region,
                        &opts,
                        &CancelToken::new(),
                    )
                    .result;
                if n.type_id == "trial.convert_color" {
                    assert!(
                        matches!(
                            res,
                            Err(EvalError::Node {
                                error: NodeError::MissingInput(_),
                                ..
                            })
                        ),
                        "{name}: {res:?}"
                    );
                    continue;
                }
                let d = res.unwrap_or_else(|e| panic!("{name}: {} `{}`: {e:?}", n.type_id, o.id));
                if let Data::Field(f) = &d {
                    assert!(f.all_finite(), "{name}: {} `{}`", n.type_id, o.id);
                }
                evaluated += 1;
            }
        }
        println!(
            "{name}: {} nodes, {evaluated} outputs evaluated",
            doc.graph.nodes.len()
        );
    }
}
