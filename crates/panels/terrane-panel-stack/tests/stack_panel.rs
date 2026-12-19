//! Tier-A tests of the stack panel on the real `AppCore` (headless egui, no wgpu): the UI script
//! `tests/ui/stack_reorder.jsonl` on the landscape fixture (undo restores the graph exactly), a
//! type-breaking reorder refused through the UI, and the gestures the script does not cover.

mod common;

use std::path::Path;

use common::*;
use egui::Context;
use terrane_app_core::core::AppCore;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_ui_kit::hit::{HitRegistry, HitRole};

#[test]
fn the_stack_reorder_script_passes_and_undo_restores_the_graph() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry(false));
    // the opened fixture, as the document fingerprint (everything an edit can change)
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    let before = Document::from_project(loaded.project, Some(path)).fingerprint();
    let script = repo_tests().join("ui/stack_reorder.jsonl");
    let mut r = runner_file(&script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 20_000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    assert!(
        h.log.iter().any(|l| l.contains("steps passed")),
        "{:?}",
        h.log
    );
    assert_eq!(c.app().doc.fingerprint(), before, "undo restores the graph");
    let (_, dump) = &h.dumps[0];
    let hit = dump["hit"].as_array().expect("hit entries");
    assert!(hit.iter().any(|e| e["role"] == "node" && e["node"] == 5));
    assert!(hit.iter().any(|e| e["label"] == "Bypass Blur"));
}

/// A core on a document built in code (test nodes + trial pack), Stack tab shown.
fn doc_core(dir: &Path, ctx: &Context, build: impl FnOnce(&mut GraphDoc)) -> AppCore {
    let mut c = core(dir, registry(true));
    let mut p = Project::new("Test");
    build(&mut p.graph);
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    c.app_mut()
        .queue(terrane_app_core::action::Action::ShowStack);
    for _ in 0..3 {
        frame(ctx, &mut c, window());
    }
    c
}

fn add(g: &mut GraphDoc, t: &str) -> NodeId {
    g.add_node(NodeDoc::new(t))
}

fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str) {
    g.connect(Edge {
        from: PortRef::new(a, ap),
        to: PortRef::new(b, bp),
        slot: 0,
    })
    .expect("test wire");
}

fn run(ctx: &Context, c: &mut AppCore, out: &Path, text: &str) {
    let mut r = runner(text, out);
    let (code, h) = drive(ctx, c, &mut r, 2000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}

/// source -> chain -> scalar step (labels "Ground", "Smooth", "Measure").
fn typed(g: &mut GraphDoc) {
    let s = add(g, "t.source");
    let c = add(g, "t.chain");
    let k = add(g, "t.scalar");
    for (id, l) in [(s, "Ground"), (c, "Smooth"), (k, "Measure")] {
        if let Some(n) = g.nodes.get_mut(&id) {
            n.label = Some(l.into());
        }
    }
    wire(g, s, "height", c, "height");
    wire(g, c, "height", k, "s");
}

#[test]
fn a_reorder_that_breaks_types_is_refused_in_the_panel() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, typed);
    let before = c.app().doc.fingerprint();
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"assert": {"all": [{"state": "/tabs/editor", "eq": "stack"}, {"state": "/panels/stack/stacks", "eq": [[0, 1, 2]]}]}}
{"drag": {"from": {"node": 2}, "to": {"node": 1}, "steps": 8}}
{"assert": {"all": [{"state": "/panels/stack/message", "eq": "This order would wire Scalar into the Height input of Smooth. The order was not changed."}, {"state": "/toasts", "contains": "This order would wire Scalar into the Height input of Smooth. The order was not changed."}, {"state": "/history/can_undo", "eq": false}, {"state": "/panels/stack/stacks", "eq": [[0, 1, 2]]}]}}
{"click": {"node": 2}}
{"key": "Alt+Down"}
{"assert": {"all": [{"state": "/history/can_undo", "eq": false}, {"state": "/panels/stack/stacks", "eq": [[0, 1, 2]]}]}}
"#,
    );
    assert_eq!(c.app().doc.fingerprint(), before);
}

#[test]
fn up_and_down_select_neighbours_and_delete_bridges() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let s = add(g, "t.source");
        let a = add(g, "t.chain");
        let b = add(g, "t.chain");
        let e = add(g, "t.chain");
        wire(g, s, "height", a, "height");
        wire(g, a, "height", b, "height");
        wire(g, b, "height", e, "height");
    });
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 1}}
{"key": "ArrowUp"}
{"assert": {"state": "/selection/nodes", "eq": [2]}}
{"key": "ArrowDown"}
{"key": "ArrowDown"}
{"assert": {"state": "/selection/nodes", "eq": [0]}}
{"key": "ArrowUp"}
{"key": "ArrowUp"}
{"key": "Delete"}
{"assert": {"all": [{"state": "/panels/stack/stacks", "eq": [[0, 1, 3]]}, {"state": "/history/undo_label", "eq": "Delete"}]}}
{"key": "Ctrl+Z"}
{"assert": {"state": "/panels/stack/stacks", "eq": [[0, 1, 2, 3]]}}
"#,
    );
}

#[test]
fn chips_select_the_side_source_and_the_menu_adds_below() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let s = add(g, "t.source");
        let a = add(g, "t.chain");
        let m = add(g, "t.mask");
        wire(g, s, "height", a, "height");
        wire(g, m, "mask", a, "mask");
    });
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"assert": {"label": "Mask from Mask Source"}}
{"click": {"label": "Mask from Mask Source"}}
{"assert": {"state": "/selection/nodes", "eq": [2]}}
{"click": {"node": 1}, "button": "secondary"}
{"click": {"label": "Add Below...", "role": "menu_item"}}
{"wait": {"until": {"label": "Search nodes"}}, "timeout": 5}
{"type": "duo"}
{"wait": {"frames": 2}}
{"key": "Enter"}
{"assert": {"all": [{"state": "/panels/stack/stacks", "contains": [0, 3, 1]}, {"state": "/history/undo_label", "eq": "Add Duo"}, {"state": "/panels/stack/adding", "eq": null}]}}
{"click": {"node": 1}, "button": "secondary"}
{"click": {"label": "Add Above...", "role": "menu_item"}}
{"wait": {"until": {"label": "Search nodes"}}, "timeout": 5}
{"key": "Escape"}
{"assert": {"all": [{"state": "/panels/stack/adding", "eq": null}, {"state": "/history/len", "eq": 1}]}}
"#,
    );
    let reg = HitRegistry::frame(&ctx);
    let small: Vec<_> = reg
        .undersized_targets()
        .into_iter()
        .filter(|e| e.pane.as_deref() == Some("editor"))
        .map(|e| e.label.clone())
        .collect();
    assert!(small.is_empty(), "{small:?}");
}

#[test]
fn an_empty_document_shows_the_empty_state_and_rows_meet_the_target_size() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |_| {});
    frame(&ctx, &mut c, window());
    let reg = HitRegistry::frame(&ctx);
    assert!(reg.by_label("No stacks yet").is_some());
    assert!(reg.by_role(HitRole::Node).is_empty());
    let mut c = doc_core(d.path(), &ctx, typed);
    frame(&ctx, &mut c, window());
    let reg = HitRegistry::frame(&ctx);
    let rows = reg.by_role(HitRole::Node);
    assert_eq!(rows.len(), 3);
    // last step on top
    let y = |n: u64| reg.node(n).expect("row").rect.top();
    assert!(y(2) < y(1) && y(1) < y(0));
    let small: Vec<_> = reg
        .undersized_targets()
        .into_iter()
        .filter(|e| e.pane.as_deref() == Some("editor"))
        .map(|e| e.label.clone())
        .collect();
    assert!(small.is_empty(), "{small:?}");
}
