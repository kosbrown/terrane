//! Templates (package D3): every document in `assets/templates/` opens, passes the graph check,
//! uses only node types of the registry under their own labels, carries frames and node notes,
//! and evaluates every Output node with finite values and without a node warning.
//!
//! The quick test evaluates at 128 px with a 256 px simulation resolution. The ignored test
//! does the same at the size of a Draft 1K build (1024 px, simulation at 1024):
//!
//! ```sh
//! cargo test --release -p terrane-nodes --test templates -- --ignored --nocapture
//! ```
//!
//! `TEMPLATES_ONLY=canyon,dune-field` picks templates by file stem. The Import path of the
//! Imported Heightmap template is relative to the templates folder (the app's template loader
//! resolves it the same way), so the tests run in that folder.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::graph::{GraphSnapshot, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

/// The template files (`assets/templates/<stem>.terrane`), one per approved template name
/// except Blank, which needs no file (docs/names.md "Templates").
const TEMPLATES: [&str; 19] = [
    "mountain-range",
    "canyon",
    "dune-field",
    "river-valley",
    "island-and-coast",
    "glacial-valley",
    "imported-heightmap",
    "rock-outcrop",
    "cliff-face",
    "layered-construction",
    "layered-erosion",
    "planet-material-tile",
    // the maps of the four map lessons
    "topographic-map",
    "3d-picture",
    "weather-map",
    "life-and-civilization",
    // N21b, M5
    "island-with-climate",
    // 1.2.7
    "first-village",
    "volcano-island",
];

/// Type id of the Output node.
const OUTPUT: &str = "basic.output";
/// The document setting that holds the graph frames.
const FRAMES: &str = "graph.frames";
/// Memory budget of the evaluation engine in the tests.
const BUDGET_BYTES: u64 = 3 << 30;

fn templates_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates")
}

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Arc::new(r)
}

fn chosen() -> Vec<&'static str> {
    let only = std::env::var("TEMPLATES_ONLY").unwrap_or_default();
    TEMPLATES
        .into_iter()
        .filter(|t| only.is_empty() || only.split(',').any(|o| o == *t))
        .collect()
}

fn load(stem: &str) -> Project {
    std::env::set_current_dir(templates_dir()).unwrap();
    let p = templates_dir().join(format!("{stem}.terrane"));
    let loaded = Project::load(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    assert!(
        loaded.report.warnings.is_empty(),
        "{stem}: {:?}",
        loaded.report.warnings
    );
    loaded.project
}

/// The graph check, labels, notes and frames of one template.
fn check_document(stem: &str, doc: &Project, reg: &Registry) {
    let issues = doc.graph.check(reg);
    assert!(issues.is_empty(), "{stem}: {issues:?}");
    for (id, n) in &doc.graph.nodes {
        let spec = reg
            .spec(&n.type_id)
            .unwrap_or_else(|| panic!("{stem}: unknown type {}", n.type_id));
        let label = n.label.as_deref().unwrap_or(spec.label);
        assert_eq!(label, spec.label, "{stem}: node {id:?} has its own label");
        assert!(
            n.note.as_deref().is_some_and(|t| !t.trim().is_empty()),
            "{stem}: node {id:?} ({}) has no note",
            spec.label
        );
    }
    let frames = doc
        .settings
        .get(FRAMES)
        .and_then(|v| v.as_array())
        .unwrap_or_else(|| panic!("{stem}: no frames"));
    let framed: usize = frames
        .iter()
        .map(|f| f["nodes"].as_array().map_or(0, Vec::len))
        .sum();
    assert_eq!(
        framed,
        doc.graph.nodes.len(),
        "{stem}: a node is outside the frames"
    );
}

/// The Output nodes and the port each one exports.
fn outputs(doc: &Project) -> Vec<(NodeId, String)> {
    doc.graph
        .nodes
        .iter()
        .filter(|(_, n)| n.type_id == OUTPUT)
        .map(|(id, n)| {
            let port = match n.params.get("port") {
                Some(ParamValue::Enum(p)) => p.clone(),
                _ => "height".to_string(),
            };
            (*id, port)
        })
        .collect()
}

fn executor(reg: &Arc<Registry>) -> ParallelExecutor {
    ParallelExecutor::new(Arc::new(Engine::new(
        reg.clone(),
        Budget::new(BUDGET_BYTES),
    )))
}

/// Evaluates one output of `doc` at `res` px with simulation resolution `ctx`.
fn evaluate(
    exec: &ParallelExecutor,
    doc: &Project,
    target: &PortRef,
    res: u32,
    ctx: u32,
) -> tiled::RequestOutcome {
    let opts = EvalOpts {
        world: doc.world.clone(),
        resources: doc.resource_table(),
        ..EvalOpts::build(ctx)
    };
    tiled::evaluate(
        exec,
        &GraphSnapshot::new(doc.graph.clone(), 0),
        target,
        doc.world.grid_region(res),
        &opts,
        &TiledOpts::default(),
        &CancelToken::new(),
    )
}

/// Evaluates every Output of `stem` at `res` px with simulation resolution `ctx`; fails on an
/// error, a node warning or a value that is not finite. Returns the seconds taken.
fn evaluate_template(stem: &str, reg: &Arc<Registry>, res: u32, ctx: u32) -> f64 {
    let doc = load(stem);
    check_document(stem, &doc, reg);
    let outs = outputs(&doc);
    assert!(!outs.is_empty(), "{stem}: no Output node");
    let exec = executor(reg);
    let t0 = Instant::now();
    for (id, port) in outs {
        let target = PortRef::new(id, &port);
        let out = evaluate(&exec, &doc, &target, res, ctx);
        assert!(
            out.report.warnings.is_empty(),
            "{stem} {port}: {:?}",
            out.report.warnings
        );
        let data = out
            .result
            .unwrap_or_else(|e| panic!("{stem} {port}: {e:?} {:?}", out.report.status));
        let field = data.as_field().expect("an Output gives a field");
        let bad = field.data().iter().filter(|v| !v.is_finite()).count();
        assert_eq!(bad, 0, "{stem} {port}: {bad} values are not finite");
    }
    t0.elapsed().as_secs_f64()
}

#[test]
fn every_template_file_is_there_with_a_thumbnail() {
    for stem in TEMPLATES {
        let d = templates_dir();
        assert!(
            d.join(format!("{stem}.terrane")).is_file(),
            "{stem}.terrane"
        );
        assert!(d.join(format!("{stem}.png")).is_file(), "{stem}.png");
    }
}

#[test]
fn templates_open_check_and_evaluate() {
    let reg = registry();
    for stem in chosen() {
        evaluate_template(stem, &reg, 128, 256);
    }
}

/// The projects that explain Lava Flow and Lava Tint show steam: hot lava reaches the sea there.
#[test]
fn the_lava_projects_show_steam() {
    let reg = registry();
    let example = templates_dir().join("../examples/color.lava_tint.terrane");
    for file in [templates_dir().join("volcano-island.terrane"), example] {
        let doc = Project::load(&file).expect("the project opens").project;
        let node = |t: &str| {
            let n = doc.graph.nodes.iter().find(|(_, n)| n.type_id == t);
            *n.expect(t).0
        };
        let steam = PortRef::new(node("landform.lava_flow"), "steam");
        let tint = node("color.lava_tint");
        let wired = (doc.graph.edges.iter())
            .any(|e| e.from == steam && e.to == PortRef::new(tint, "steam"));
        assert!(wired, "{}: no wire", file.display());
        let out = evaluate(&executor(&reg), &doc, &steam, 256, 256);
        let data = out.result.expect("the steam");
        let white = (data.as_field().expect("a mask").data().iter()).filter(|v| **v > 0.3);
        let n = white.count();
        assert!(n >= 10, "{}: {n} pixels of steam", file.display());
    }
}

#[test]
#[ignore = "evaluates every template at 1024 px (Draft 1K); run in release, see the module docs"]
fn templates_evaluate_at_1024() {
    let reg = registry();
    for stem in chosen() {
        let s = evaluate_template(stem, &reg, 1024, 1024);
        eprintln!("{stem}: {s:.1} s");
    }
}
