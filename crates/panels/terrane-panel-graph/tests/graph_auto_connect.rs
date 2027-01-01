//! Auto connect in the graph: the key, the card menu, and the card that says what changed and
//! why. The rules have their own tests in `terrane-app-core` (`wiring/check`).

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use std::path::Path;

use common::*;
use egui::Context;
use egui_kittest::TestRenderer;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::HitRegistry;

/// Landform, Water Bodies and Plant Cover with the water as its wet ground.
fn project() -> Project {
    let mut p = Project::new("Wires");
    let types = [
        "landform.landform",
        "water.water_bodies",
        "life.plant_cover",
    ];
    for (i, t) in types.iter().enumerate() {
        let mut n = NodeDoc::new(t);
        n.pos = [i as f32 * 240.0, 300.0];
        p.graph.add_node(n);
    }
    for (from, out, to, input) in [
        (0, "height", 1, "height"),
        (1, "height", 2, "height"),
        (1, "water", 2, "wetness"),
    ] {
        let wire = Edge {
            from: PortRef::new(NodeId(from), out),
            to: PortRef::new(NodeId(to), input),
            slot: 0,
        };
        p.graph.connect(wire).expect("a wire");
    }
    p
}

fn open(dir: &Path, ctx: &Context) -> AppCore {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut c = core(dir, r);
    c.app_mut()
        .replace_document(Document::from_project(project(), None));
    for _ in 0..3 {
        frame(ctx, &mut c, window());
    }
    c
}

fn run(ctx: &Context, c: &mut AppCore, out: &Path, text: &str) {
    let mut r = runner(text, out);
    let (code, h) = drive(ctx, c, &mut r, 2000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}

#[test]
fn the_key_repairs_the_graph_and_says_why() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = open(d.path(), &ctx);
    let before = c.app().doc.project.graph.clone();
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+Shift+L"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/history/undo_label", "eq": "Auto connect"}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/wire_report/title", "eq": "Connected 2 wires, removed 1."}]}}
{"click": {"label": "Close", "role": "button"}}
{"wait": {"frames": 3}}
{"assert": {"state": "/panels/graph/wire_report", "eq": null}}
"#,
    );
    let to = |port: &str| {
        let g = &c.app().doc.project.graph;
        let mut all = g.edges.iter();
        all.find(|e| e.to == PortRef::new(NodeId(2), port))
            .map(|e| e.from.port.clone())
    };
    assert_eq!(to("wetness"), None);
    assert_eq!(to("water").as_deref(), Some("fresh_water"));
    assert_eq!(to("masks").as_deref(), Some("masks"));
    // one undo gives the old wires, and the report of old wires is gone
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+Shift+L"}
{"wait": {"frames": 3}}
{"key": "Ctrl+Z"}
{"wait": {"frames": 3}}
{"assert": {"state": "/panels/graph/wire_report", "eq": null}}
"#,
    );
    assert_eq!(c.app().doc.project.graph.edges, before.edges);
}

#[test]
fn the_report_has_each_reason_and_escape_closes_it() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = open(d.path(), &ctx);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"action": "graph.auto_connect"}
{"wait": {"frames": 3}}
"#,
    );
    let report = c.app().ui.wire_report.clone().expect("a report");
    assert!(
        report.lines.iter().any(|l| l
            .ends_with("Water is not wet ground. Without this wire, flat ground is wet.")),
        "{report:?}"
    );
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Escape"}
{"wait": {"frames": 3}}
"#,
    );
    assert_eq!(c.app().ui.wire_report, None);
}

/// The card is on the graph, and its text is inside of it. `TERRANE_WIRE_REPORT_SHOT=<file.png>`
/// keeps the picture.
#[test]
fn the_report_stays_inside_the_graph() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = open(d.path(), &ctx);
    c.app_mut().queue(Action::AutoConnect);
    let gpu = GpuHandles::none();
    let mut r = soft_render::SoftRenderer::new();
    let mut last = None;
    for _ in 0..4 {
        let mut out = ctx.run_ui(window(), |ui| c.ui(ui, &gpu));
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        last = Some(out);
    }
    let hits = HitRegistry::frame(&ctx);
    let report = c.app().ui.wire_report.clone().expect("a report");
    let mut all = hits.entries().iter();
    let card = all
        .find(|e| e.label == report.title)
        .expect("the card")
        .rect;
    let pane = hits.pane("editor").expect("the graph").rect;
    assert!(pane.expand(1.0).contains_rect(card), "{card:?} in {pane:?}");
    if let Ok(path) = std::env::var("TERRANE_WIRE_REPORT_SHOT") {
        let img = r.render(&ctx, &last.expect("a frame")).expect("renders");
        img.save(&path).expect("png written");
    }
}

/// The card menu works on that node: Water Bodies has no open input with a clear source, so the
/// wrong wire of Plant Cover stays.
#[test]
fn the_card_menu_looks_at_its_node() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = open(d.path(), &ctx);
    let before = c.app().doc.project.graph.edges.clone();
    for (node, changes) in [(1, false), (2, true)] {
        let script = format!(
            r#"{{"action": "view.maximize_graph"}}
{{"key": "F"}}
{{"wait": {{"frames": 3}}}}
{{"click": {{"node": {node}, "uv": [0.5, 0.06]}}, "button": "secondary"}}
{{"wait": {{"frames": 3}}}}
{{"click": {{"label": "Auto connect", "role": "menu_item"}}}}
{{"wait": {{"frames": 3}}}}
{{"action": "view.maximize_graph"}}
{{"wait": {{"frames": 3}}}}
"#
        );
        run(&ctx, &mut c, d.path(), &script);
        let now = &c.app().doc.project.graph.edges;
        assert_eq!(*now != before, changes, "node {node}");
    }
}
