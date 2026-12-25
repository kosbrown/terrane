//! Tier-A tests of the graph panel on the real `AppCore` (headless egui, no wgpu): the UI script
//! `tests/ui/graph_edit_undo.jsonl` on the landscape fixture, the Convert insertion, and the
//! gestures that the script does not cover.

mod common;

use common::*;

#[test]
fn the_graph_edit_script_passes_on_the_landscape_fixture() {
    let d = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let mut c = core(d.path(), registry(false));
    let script = repo_tests().join("ui/graph_edit_undo.jsonl");
    let mut r = runner_file(&script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 20_000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    assert!(
        h.log.iter().any(|l| l.contains("steps passed")),
        "{:?}",
        h.log
    );
    let (_, dump) = &h.dumps[0];
    let hit = dump["hit"].as_array().expect("hit entries");
    assert!(hit.iter().any(|e| e["role"] == "node" && e["node"] == 3));
    assert!(
        hit.iter()
            .any(|e| e["role"] == "port" && e["port"] == "out:height")
    );
}

use std::path::Path;

use egui::Context;
use serde_json::json;
use terrane_app_core::automation::state_json;
use terrane_app_core::core::AppCore;
use terrane_app_core::panel::StatusNotices;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_ui_kit::hit::HitRegistry;

/// A core on a document built in code (test nodes + trial pack), after a few frames.
fn doc_core(dir: &Path, ctx: &Context, build: impl FnOnce(&mut GraphDoc)) -> AppCore {
    let mut c = core(dir, registry(true));
    let mut p = Project::new("Test");
    build(&mut p.graph);
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    for _ in 0..3 {
        frame(ctx, &mut c, window());
    }
    c
}

fn add(g: &mut GraphDoc, t: &str, pos: [f32; 2]) -> NodeId {
    let mut n = NodeDoc::new(t);
    n.pos = pos;
    g.add_node(n)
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

fn port_pos(ctx: &Context, node: u64, port: &str) -> [f32; 2] {
    let r = HitRegistry::frame(ctx);
    let c = r.port(node, port).expect("port registered").center();
    [c.x, c.y]
}

#[test]
fn connecting_a_mask_to_a_color_input_inserts_the_convert_node_with_its_adapter_mark() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        add(g, "t.mask", [0.0, 0.0]);
        add(g, "t.color", [480.0, 0.0]);
    });
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"drag": {"from": {"node": 0, "port": "out:mask"}, "to": {"node": 1, "port": "in:color"}, "steps": 8}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 3}, {"state": "/doc/edges", "eq": 2}, {"state": "/doc/types/2", "eq": "t.mask_to_color"}, {"state": "/panels/graph/adapters", "eq": [2]}, {"state": "/history/undo_label", "eq": "Connect through Mask to Colour"}]}}
{"wait": {"until": {"target": {"node": 2}}}, "timeout": 5}
{"key": "Ctrl+Z"}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 0}]}}
"#,
    );
}

#[test]
fn a_cycle_is_refused_with_the_stated_message() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let a = add(g, "t.chain", [0.0, 0.0]);
        let b = add(g, "t.chain", [240.0, 0.0]);
        wire(g, a, "height", b, "height");
    });
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"drag": {"from": {"node": 1, "port": "out:height"}, "to": {"node": 0, "port": "in:fx.mask"}, "steps": 6}}
{"assert": {"all": [{"state": "/toasts", "contains": "This would create a loop"}, {"state": "/doc/edges", "eq": 1}, {"state": "/history/can_undo", "eq": false}]}}
"#,
    );
}

#[test]
fn a_node_dropped_on_a_wire_goes_into_it_in_one_undo_step() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let a = add(g, "t.source", [0.0, 0.0]);
        let b = add(g, "t.chain", [640.0, 0.0]);
        add(g, "t.chain", [320.0, 160.0]);
        wire(g, a, "height", b, "height");
    });
    let a = port_pos(&ctx, 0, "out:height");
    let b = port_pos(&ctx, 1, "in:height");
    let mid = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    let script = format!(
        r#"{{"drag": {{"from": {{"node": 2}}, "to": {{"pos": [{}, {}]}}, "steps": 10}}}}
{{"assert": {{"all": [{{"state": "/doc/edges", "eq": 2}}, {{"state": "/history/len", "eq": 1}}]}}}}
"#,
        mid[0], mid[1]
    );
    run(&ctx, &mut c, d.path(), &script);
    let g = c.app().doc.project.graph.clone();
    assert_eq!(g.incoming(NodeId(2))[0].from.node, NodeId(0));
    assert_eq!(g.incoming(NodeId(1))[0].from.node, NodeId(2));
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+Z"}
{"assert": {"all": [{"state": "/doc/edges", "eq": 1}, {"state": "/history/can_undo", "eq": false}]}}
"#,
    );
    assert_eq!(
        c.app().doc.project.graph.nodes[&NodeId(2)].pos,
        [320.0, 160.0]
    );
}

#[test]
fn a_wire_picked_up_from_an_input_is_removed_on_the_canvas_and_rewired_on_a_port() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let a = add(g, "t.source", [0.0, 0.0]);
        let b = add(g, "t.chain", [320.0, 0.0]);
        add(g, "t.chain", [320.0, 200.0]);
        wire(g, a, "height", b, "height");
    });
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"drag": {"from": {"node": 1, "port": "in:height"}, "to": {"node": 2, "port": "in:height"}, "steps": 8}}
{"assert": {"all": [{"state": "/doc/edges", "eq": 1}, {"state": "/history/undo_label", "eq": "Connect"}]}}
{"drag": {"from": {"node": 2, "port": "in:height"}, "to": {"pane": "editor", "uv": [0.95, 0.95]}, "steps": 8}}
{"assert": {"all": [{"state": "/doc/edges", "eq": 0}, {"state": "/panels/graph/quick_add", "eq": null}]}}
{"key": "Ctrl+Z"}
{"key": "Ctrl+Z"}
{"assert": {"state": "/doc/edges", "eq": 1}}
"#,
    );
    let g = &c.app().doc.project.graph;
    assert_eq!(g.incoming(NodeId(1))[0].from.node, NodeId(0));
}

#[test]
fn box_select_frames_and_frame_drag() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        add(g, "t.source", [0.0, 0.0]);
        add(g, "t.chain", [240.0, 0.0]);
        add(g, "t.chain", [480.0, 0.0]);
    });
    // a box over the first two cards (empty canvas above-left of them to the middle of node 1)
    let n1 = HitRegistry::frame(&ctx).node(1).unwrap().rect;
    let n0 = HitRegistry::frame(&ctx).node(0).unwrap().rect;
    let script = format!(
        r#"{{"drag": {{"from": {{"pos": [{}, {}]}}, "to": {{"pos": [{}, {}]}}, "steps": 6}}}}
{{"assert": {{"state": "/selection/nodes", "eq": [0, 1]}}}}
{{"action": "graph.add_frame"}}
{{"wait": {{"frames": 2}}}}
{{"assert": {{"state": "/panels/graph/frames", "eq": 1}}}}
{{"wait": {{"until": {{"label": "Frame 1", "role": "row"}}}}, "timeout": 5}}
{{"drag": {{"from": {{"label": "Frame 1", "role": "row", "uv": [0.5, 0.5]}}, "to": {{"label": "Frame 1", "role": "row", "uv": [0.5, 3.0]}}, "steps": 6}}}}
{{"assert": {{"state": "/history/undo_label", "eq": "Move frame"}}}}
"#,
        n0.left() - 30.0,
        n0.top() - 30.0,
        n1.center().x,
        n1.center().y
    );
    run(&ctx, &mut c, d.path(), &script);
    let g = &c.app().doc.project.graph;
    assert!(
        g.nodes[&NodeId(0)].pos[1] > 0.0,
        "frame drag moved its nodes"
    );
    assert_eq!(g.nodes[&NodeId(0)].pos[1], g.nodes[&NodeId(1)].pos[1]);
    assert_eq!(g.nodes[&NodeId(2)].pos, [480.0, 0.0]);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+Z"}
{"assert": {"state": "/history/undo_label", "eq": "Add frame"}}
"#,
    );
    assert_eq!(c.app().doc.project.graph.nodes[&NodeId(0)].pos, [0.0, 0.0]);
}

#[test]
fn zoom_is_clamped_and_text_is_hidden_below_half_zoom() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        add(g, "t.source", [0.0, 0.0]);
    });
    let editor = HitRegistry::frame(&ctx).pane("editor").unwrap().rect;
    let zoom_by = |c: &mut AppCore, f: f32| {
        let mut raw = window();
        raw.events.push(egui::Event::PointerMoved(editor.center()));
        raw.events.push(egui::Event::Zoom(f));
        frame(&ctx, c, raw);
        frame(&ctx, c, window());
    };
    for _ in 0..10 {
        zoom_by(&mut c, 0.5);
    }
    let s = state_json(&mut c, false);
    assert_eq!(s["panels"]["graph"]["zoom"], json!(25));
    assert_eq!(s["panels"]["graph"]["drawn"]["text"], json!(false));
    for _ in 0..10 {
        zoom_by(&mut c, 2.0);
    }
    let s = state_json(&mut c, false);
    assert_eq!(s["panels"]["graph"]["zoom"], json!(200));
    assert_eq!(s["panels"]["graph"]["drawn"]["text"], json!(true));
}

#[test]
fn off_screen_cards_are_culled() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let a = add(g, "t.source", [0.0, 0.0]);
        let b = add(g, "t.chain", [240.0, 0.0]);
        wire(g, a, "height", b, "height");
        add(g, "t.chain", [40_000.0, 0.0]);
    });
    // frame-all fits 40 000 px at 25 %: not everything is visible
    let s = state_json(&mut c, false);
    let drawn = s["panels"]["graph"]["drawn"]["nodes"].as_u64().unwrap();
    assert!(drawn < 3, "{drawn}");
    let hit = HitRegistry::frame(&ctx);
    assert!(hit.node(2).is_none() || hit.node(0).is_none());
}

#[test]
fn delete_with_the_keyboard_bridges_and_the_context_menu_deletes_a_wire() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let a = add(g, "t.source", [0.0, 0.0]);
        let b = add(g, "t.chain", [240.0, 0.0]);
        let e = add(g, "t.chain", [480.0, 0.0]);
        wire(g, a, "height", b, "height");
        wire(g, b, "height", e, "height");
    });
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 1}}
{"key": "Delete"}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}]}}
"#,
    );
    let g = c.app().doc.project.graph.clone();
    assert_eq!(g.edges[0].from.node, NodeId(0));
    assert_eq!(g.edges[0].to.node, NodeId(2));
    // the bridged wire: right-click its middle, Delete
    for _ in 0..2 {
        frame(&ctx, &mut c, window());
    }
    let a = port_pos(&ctx, 0, "out:height");
    let b = port_pos(&ctx, 2, "in:height");
    let script = format!(
        r#"{{"wait": {{"seconds": 0.5}}}}
{{"click": {{"pos": [{}, {}]}}, "button": "secondary"}}
{{"wait": {{"until": {{"label": "Insert Node", "role": "menu_item"}}}}, "timeout": 5}}
{{"click": {{"label": "Delete", "role": "menu_item"}}}}
{{"assert": {{"state": "/doc/edges", "eq": 0}}}}
"#,
        (a[0] + b[0]) / 2.0,
        (a[1] + b[1]) / 2.0
    );
    run(&ctx, &mut c, d.path(), &script);
}

// ---- HA2: frame all keeps node titles readable

/// A chain of `n` cards in a grid of `rows` rows, 260 x 170 canvas px apart. The graph pane of
/// the test window is 1060 x 381 px: at 50 % it shows about 1990 x 630 canvas px.
fn grid(g: &mut GraphDoc, n: usize, rows: usize) {
    let mut prev = add(g, "t.source", [0.0, 0.0]);
    for i in 1..n {
        let pos = [(i / rows) as f32 * 260.0, (i % rows) as f32 * 170.0];
        let id = add(g, "t.chain", pos);
        wire(g, prev, "height", id, "height");
        prev = id;
    }
}

/// Height of the Graph / Stack tab strip at the top of the editor pane (at most).
const EDITOR_TABS_H: f32 = 48.0;

/// View `node`, put the pointer over the graph and press F (frame all).
fn view_and_frame_all(ctx: &Context, c: &mut AppCore, out: &Path, node: u64) {
    c.app_mut().viewed = Some(PortRef::new(NodeId(node), "height"));
    let editor = HitRegistry::frame(ctx)
        .pane("editor")
        .expect("graph pane")
        .rect;
    let mut raw = window();
    raw.events.push(egui::Event::PointerMoved(editor.center()));
    frame(ctx, c, raw);
    run(
        ctx,
        c,
        out,
        r#"{"key": "F"}
{"wait": {"frames": 3}}
"#,
    );
}

/// The frame-all rule on one graph: zoom at least the title zoom, the viewed card fully inside
/// the graph pane, a title entry for every card drawn whole. Returns the graph probe.
fn check_frame_all(n: usize, rows: usize, viewed: u64) -> serde_json::Value {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| grid(g, n, rows));
    view_and_frame_all(&ctx, &mut c, d.path(), viewed);
    let s = state_json(&mut c, false);
    let p = s["panels"]["graph"].clone();
    let zoom = p["zoom"].as_u64().expect("zoom");
    assert!(
        zoom as f32 >= terrane_panel_graph::view::TEXT_MIN_ZOOM * 100.0,
        "{n} nodes: zoom {zoom}"
    );
    assert_eq!(p["drawn"]["text"], json!(true), "{n} nodes");
    let hit = HitRegistry::frame(&ctx);
    let pane = hit.pane("editor").expect("graph pane").rect;
    let card = hit.node(viewed).expect("viewed card on screen").rect;
    assert!(pane.contains_rect(card), "{n} nodes: {card:?} in {pane:?}");
    // every node card drawn whole has its title entry (role label, value "title")
    let titles: Vec<u64> = hit
        .by_role(terrane_ui_kit::hit::HitRole::Label)
        .into_iter()
        .filter(|e| e.value.as_deref() == Some("title"))
        .filter_map(|e| e.node)
        .collect();
    let whole: Vec<u64> = hit
        .by_role(terrane_ui_kit::hit::HitRole::Node)
        .into_iter()
        // a card cut by an edge of the canvas is not whole: its entry is clipped to the
        // canvas (below the tab strip, inside the pane's left, right and bottom edges)
        .filter(|e| pane.contains_rect(e.rect) && e.rect.width() > 40.0)
        .filter(|e| {
            e.rect.top() > pane.top() + EDITOR_TABS_H
                && e.rect.left() > pane.left() + 2.0
                && e.rect.right() < pane.right() - 2.0
                && e.rect.bottom() < pane.bottom() - 2.0
        })
        .filter_map(|e| e.node)
        .collect();
    assert!(!whole.is_empty());
    for id in &whole {
        assert!(
            titles.contains(id),
            "{n} nodes: no title entry for node {id}: {:?} in {pane:?}",
            hit.node(*id).map(|e| e.rect)
        );
    }
    assert_eq!(p["titles"].as_u64().expect("titles") as usize, titles.len());
    p
}

#[test]
fn frame_all_keeps_titles_readable_on_5_20_and_60_nodes() {
    // 5 nodes in a row fit (at more than 50 %)
    let p = check_frame_all(5, 1, 4);
    assert_eq!(p["framed"], json!("fits"));
    assert_eq!(p["drawn"]["nodes"], json!(5));
    assert_eq!(p["notice"], json!(null));
    assert!(p["zoom"].as_u64().expect("zoom") > 50, "{p}");
    // 20 nodes in three rows fit at the title zoom
    let p = check_frame_all(20, 3, 19);
    assert_eq!(p["framed"], json!("fits"), "{p}");
    assert_eq!(p["drawn"]["nodes"], json!(20), "{p}");
    // 20 nodes in one row are wider than the graph pane at 50 %
    let p = check_frame_all(20, 1, 19);
    assert_eq!(p["framed"], json!("larger"), "{p}");
    // 60 nodes do not fit at 50 %: the view shows the viewed node and the notice says so
    let p = check_frame_all(60, 4, 59);
    assert_eq!(p["framed"], json!("larger"));
    assert_eq!(p["zoom"], json!(50));
    assert_eq!(
        p["notice"],
        json!(terrane_panel_graph::canvas::LARGER_NOTICE)
    );
    assert!(p["drawn"]["nodes"].as_u64().expect("drawn nodes") < 60);
    // the viewed node at the start of the chain is shown too
    let p = check_frame_all(60, 4, 0);
    assert_eq!(p["framed"], json!("larger"));
}

#[test]
fn ctrl_minus_over_a_large_graph_zooms_the_canvas_and_clears_the_notice() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| grid(g, 60, 4));
    view_and_frame_all(&ctx, &mut c, d.path(), 30);
    // the notice goes to the status bar (a StatusNotices message of the graph panel), not into
    // the graph pane
    let pass = ctx.cumulative_pass_nr();
    let notices = c.extensions().get_or_default::<StatusNotices>().clone();
    assert_eq!(
        notices.live(pass),
        vec![(
            terrane_panel_graph::canvas::PANEL_ID,
            terrane_panel_graph::canvas::LARGER_NOTICE
        )]
    );
    assert!(
        HitRegistry::frame(&ctx)
            .by_label(terrane_panel_graph::canvas::LARGER_NOTICE)
            .is_none()
    );
    let scale = c.app().prefs.ui.scale;
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+-"}
{"wait": {"frames": 2}}
{"assert": {"all": [{"state": "/panels/graph/zoom", "eq": 40}, {"state": "/panels/graph/notice", "eq": null}, {"state": "/panels/graph/drawn/text", "eq": false}]}}
{"key": "Ctrl+0"}
{"wait": {"frames": 2}}
{"assert": {"state": "/panels/graph/zoom", "eq": 100}}
{"key": "F"}
{"wait": {"frames": 2}}
{"assert": {"all": [{"state": "/panels/graph/zoom", "eq": 50}, {"state": "/panels/graph/framed", "eq": "larger"}]}}
"#,
    );
    // the interface scale did not change: the keys went to the canvas
    assert_eq!(c.app().prefs.ui.scale, scale);
    // after Ctrl - (above) and F again the notice is posted again; a manual zoom clears it
    let pass = ctx.cumulative_pass_nr();
    assert_eq!(
        c.extensions()
            .get_or_default::<StatusNotices>()
            .live(pass)
            .len(),
        1
    );
    // manual zoom below the title zoom stays possible (down to 25 %)
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+-"}
{"key": "Ctrl+-"}
{"key": "Ctrl+-"}
{"key": "Ctrl+-"}
{"wait": {"frames": 2}}
{"assert": {"state": "/panels/graph/zoom", "eq": 25}}
"#,
    );
    let pass = ctx.cumulative_pass_nr();
    assert!(
        c.extensions()
            .get_or_default::<StatusNotices>()
            .live(pass)
            .is_empty()
    );
}

#[test]
fn the_same_document_opened_again_is_framed_and_a_rename_keeps_the_view() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        add(g, "t.source", [0.0, 0.0]);
    });
    let editor = HitRegistry::frame(&ctx).pane("editor").unwrap().rect;
    for _ in 0..4 {
        let mut raw = window();
        raw.events.push(egui::Event::PointerMoved(editor.center()));
        raw.events.push(egui::Event::Zoom(0.5));
        frame(&ctx, &mut c, raw);
    }
    frame(&ctx, &mut c, window());
    let zoomed = state_json(&mut c, false)["panels"]["graph"]["zoom"].clone();
    assert_eq!(zoomed, json!(25));
    // a rename is no new document: the view stays
    c.app_mut().doc.project.name = "Renamed".into();
    frame(&ctx, &mut c, window());
    assert_eq!(state_json(&mut c, false)["panels"]["graph"]["zoom"], zoomed);
    // New, then the same document again before the panel draws a frame (a script, or a fast
    // open): same path and name as before, still a new document, so its nodes are framed
    let same = c.app().doc.project.clone();
    c.app_mut().replace_document(Document::new("Untitled"));
    c.app_mut()
        .replace_document(Document::from_project(same, None));
    for _ in 0..2 {
        frame(&ctx, &mut c, window());
    }
    assert_ne!(state_json(&mut c, false)["panels"]["graph"]["zoom"], zoomed);
}

#[test]
fn a_double_click_right_after_one_on_another_card_views_that_card() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = doc_core(d.path(), &ctx, |g| {
        let a = add(g, "t.chain", [0.0, 0.0]);
        let b = add(g, "t.chain", [260.0, 0.0]);
        wire(g, a, "height", b, "height");
    });
    // the first click on the second card comes soon after the double-click on the first, so
    // egui counts the second double-click as a triple click
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 0, "uv": [0.5, 0.06]}, "count": 2}
{"click": {"node": 1, "uv": [0.5, 0.06]}, "count": 2}
{"wait": {"frames": 3}}
"#,
    );
    assert_eq!(
        c.app().viewed.as_ref().map(|p| p.node),
        Some(NodeId(1)),
        "the second card is viewed"
    );
}
