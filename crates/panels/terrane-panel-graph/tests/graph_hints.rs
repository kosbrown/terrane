//! Tier-A tests of the graph hints (Guide 2 design part C) on the real `AppCore` with every
//! installed pack: the Start here card, the Add next chips and their card menu, the port tooltip,
//! the common chains first in the quick-add list of a dropped wire, and the switch. Pictures of
//! the card and the chips in the light and the dark theme, drawn with K1's CPU renderer.
//!
//! Set `TERRANE_GRAPH_HINTS_SHOTS=<folder>` to keep the pictures.

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use std::path::Path;

use common::*;
use egui::{Color32, Context, Pos2, RawInput, Rect};
use egui_kittest::TestRenderer;
use serde_json::{Value, json};
use terrane_app_core::action::Action;
use terrane_app_core::automation::state_json;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::state::document::Document;
use terrane_app_core::wiring::Wiring;
use terrane_core::graph::{Edge, GraphDoc, GraphOp, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::ops::plan_connect;
use terrane_ui_kit::hit::{HitRegistry, HitRole};
use terrane_ui_kit::theme::{ThemeMode, ThemeSettings};
use terrane_ui_kit::tokens::Tokens;

/// Every installed node: the chains table names real node types.
fn all_nodes() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// A core with every pack on a document with the nodes `types` (in a row), before any frame.
fn hints_doc(dir: &Path, types: &[&str]) -> AppCore {
    let mut c = core(dir, all_nodes());
    let mut p = Project::new("Hints");
    for (i, t) in types.iter().enumerate() {
        let mut n = NodeDoc::new(t);
        n.pos = [i as f32 * 240.0, 0.0];
        p.graph.add_node(n);
    }
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    c
}

/// [`hints_doc`] after a few frames.
fn hints_core(dir: &Path, ctx: &Context, types: &[&str]) -> AppCore {
    let mut c = hints_doc(dir, types);
    for _ in 0..3 {
        frame(ctx, &mut c, window());
    }
    c
}

fn hints(c: &mut AppCore) -> Value {
    state_json(c, false)["panels"]["graph"]["hints"].clone()
}

fn run(ctx: &Context, c: &mut AppCore, out: &Path, text: &str) {
    let mut r = runner(text, out);
    let (code, h) = drive(ctx, c, &mut r, 2000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}

/// Frames with the pointer resting on `at`, long enough for a tooltip.
fn hover(ctx: &Context, c: &mut AppCore, at: Pos2) {
    for i in 0..40 {
        let mut raw = window();
        raw.time = Some(ctx.input(|x| x.time) + 0.05 * f64::from(i + 1));
        raw.events.push(egui::Event::PointerMoved(at));
        frame(ctx, c, raw);
    }
}

#[test]
fn the_start_card_and_the_chips_build_a_chain_with_clicks_only() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = hints_core(d.path(), &ctx, &[]);
    let h = hints(&mut c);
    assert_eq!(h["on"], json!(true));
    assert_eq!(h["start_card"], json!(true));
    let reg = HitRegistry::frame(&ctx);
    let card = reg.by_label("Start here").expect("the card is registered");
    assert_eq!(card.role, HitRole::Popover);
    for b in ["Add Landform", "Add Noise"] {
        let e = reg.by_label(b).expect(b);
        assert_eq!(e.role, HitRole::Button);
        assert!(e.rect.height() >= 44.0, "{b}: a 44 pt target");
    }
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Add Landform", "role": "button"}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 1}, {"state": "/doc/types/0", "eq": "landform.landform"}, {"state": "/history/undo_label", "eq": "Add Landform"}, {"state": "/selection/nodes", "eq": [0]}, {"state": "/panels/graph/hints/start_card", "eq": false}]}}
{"assert": {"state": "/panels/graph/hints/chips", "eq": ["erosion.hydraulic_erosion", "basic.field_math", "basic.output"]}}
{"click": {"label": "Add next: Hydraulic Erosion", "role": "button"}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}, {"state": "/doc/types/1", "eq": "erosion.hydraulic_erosion"}, {"state": "/history/undo_label", "eq": "Add Hydraulic Erosion"}, {"state": "/selection/nodes", "eq": [1]}]}}
{"assert": {"state": "/panels/graph/hints/chips", "eq": ["erosion.thermal_erosion", "water.coastline_shaper", "basic.output"]}}
{"key": "Ctrl+Z"}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 1}, {"state": "/doc/edges", "eq": 0}, {"state": "/history/undo_label", "eq": "Add Landform"}]}}
{"key": "Ctrl+Shift+Z"}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}, {"state": "/history/undo_label", "eq": "Add Hydraulic Erosion"}]}}
"#,
    );
    let g = &c.app().doc.project.graph;
    assert!(
        g.nodes.len() == 2 && g.edges.len() == 1,
        "redo adds the node and its wire again"
    );
}

#[test]
fn a_chip_near_the_edge_pans_the_new_card_into_view() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let types = [
        "basic.noise",
        "basic.noise",
        "basic.noise",
        "landform.landform",
    ];
    let mut c = hints_core(d.path(), &ctx, &types);
    c.app_mut().selection.select(NodeId(3));
    frame(&ctx, &mut c, window());
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Add next: Hydraulic Erosion", "role": "button"}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 5}, {"state": "/doc/edges", "eq": 1}, {"state": "/selection/nodes", "eq": [4]}]}}
"#,
    );
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let reg = HitRegistry::frame(&ctx);
    let pane = reg.pane("editor").expect("graph pane").rect;
    let card = reg.node(4).expect("new card").rect;
    assert!(
        pane.x_range().contains(card.left()) && pane.x_range().contains(card.right()),
        "the new card {card:?} is in the pane {pane:?}"
    );
    assert_eq!(
        hints(&mut c)["chips"],
        json!([
            "erosion.thermal_erosion",
            "water.coastline_shaper",
            "basic.output"
        ]),
        "its own chips show next"
    );
}

#[test]
fn the_port_tooltip_says_the_kind_and_the_common_chains() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = hints_core(d.path(), &ctx, &["landform.landform"]);
    let port = HitRegistry::frame(&ctx)
        .port(0, "out:height")
        .expect("port")
        .center();
    hover(&ctx, &mut c, port);
    assert_eq!(
        hints(&mut c)["tooltip"],
        json!(
            "Height output. The ground with the landform on it.\n\
             Connect it to Height of Hydraulic Erosion, A of Field Math or Height of Surface \
             Style."
        )
    );
    // hints off: the first line only
    run(&ctx, &mut c, d.path(), r#"{"action": "help.graph_hints"}"#);
    hover(&ctx, &mut c, port);
    let h = hints(&mut c);
    assert_eq!(h["on"], json!(false));
    assert_eq!(
        h["tooltip"],
        json!("Height output. The ground with the landform on it.")
    );
}

#[test]
fn hints_off_show_the_graph_as_before() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = hints_core(d.path(), &ctx, &[]);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"action": "help.graph_hints"}
{"assert": {"all": [{"state": "/panels/graph/hints/on", "eq": false}, {"state": "/panels/graph/hints/start_card", "eq": false}]}}
"#,
    );
    frame(&ctx, &mut c, window());
    assert!(HitRegistry::frame(&ctx).by_label("Start here").is_none());
    assert!(!c.app().prefs.ui.graph_hints);
    // a selected node shows no chips
    c.app_mut()
        .replace_document(Document::from_project(Project::new("Off"), None));
    c.app_mut().queue(Action::InsertNode {
        type_id: "basic.noise".into(),
        pos: None,
    });
    frame(&ctx, &mut c, window());
    c.app_mut().selection.select(NodeId(0));
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    assert_eq!(c.app().doc.project.graph.nodes.len(), 1);
    assert_eq!(hints(&mut c)["chips"], json!([]));
}

#[test]
fn a_dropped_wire_lists_the_common_chains_first() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = hints_core(d.path(), &ctx, &["basic.field_math"]);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"drag": {"from": {"node": 0, "port": "out:height"}, "to": {"pane": "editor", "uv": [0.8, 0.7]}, "steps": 8}}
{"assert": {"state": "/panels/graph/quick_add", "eq": ""}}
"#,
    );
    frame(&ctx, &mut c, window());
    let reg = HitRegistry::frame(&ctx);
    let rows: Vec<&str> = reg
        .by_role(HitRole::MenuItem)
        .iter()
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(
        &rows[..2],
        ["Hydraulic Erosion", "Blur"],
        "the chains of Field Math's Height first"
    );
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Enter"}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}, {"state": "/doc/types/1", "eq": "erosion.hydraulic_erosion"}]}}
"#,
    );
}

#[test]
fn a_wire_dropped_near_the_edge_pans_the_head_of_the_new_card_into_view() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = hints_core(d.path(), &ctx, &["basic.field_math"]);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"drag": {"from": {"node": 0, "port": "out:height"}, "to": {"pane": "editor", "uv": [0.97, 0.95]}, "steps": 8}}
{"assert": {"state": "/panels/graph/quick_add", "eq": ""}}
{"key": "Enter"}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}]}}
"#,
    );
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let reg = HitRegistry::frame(&ctx);
    let pane = reg.pane("editor").expect("graph pane").rect;
    let card = reg.node(1).expect("new card").rect;
    assert!(
        pane.contains(card.left_top()) && pane.x_range().contains(card.right()),
        "the head of the new card {card:?} is in the pane {pane:?}"
    );
    let out = reg
        .entries()
        .iter()
        .find(|e| e.node == Some(1) && e.port.as_deref() == Some("out:height"))
        .expect("the output of the new card");
    assert!(
        pane.contains_rect(out.rect),
        "its Height output {:?} can be reached",
        out.rect
    );
}

#[test]
fn a_reveal_request_pans_a_card_out_of_view_into_view() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let types = ["basic.noise"; 16];
    let mut c = hints_core(d.path(), &ctx, &types);
    let pane = HitRegistry::frame(&ctx)
        .pane("editor")
        .expect("graph pane")
        .rect;
    let in_view = |c: &mut AppCore, id: u64| {
        frame(&ctx, c, window());
        // a card far out of view is not drawn, so it has no entry
        HitRegistry::frame(&ctx)
            .node(id)
            .is_some_and(|e| pane.contains_rect(e.rect))
    };
    let far = (0..16)
        .rev()
        .find(|&i| !in_view(&mut c, i))
        .expect("a card out of view");
    c.app_mut().ui.graph_reveal = Some(NodeId(far));
    for _ in 0..2 {
        frame(&ctx, &mut c, window());
    }
    assert!(in_view(&mut c, far), "card {far} is in the view");
    assert_eq!(c.app().ui.graph_reveal, None, "the graph took the request");
}

#[test]
fn the_card_menu_has_the_add_next_entries() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = hints_core(d.path(), &ctx, &["basic.noise"]);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 0}, "button": "secondary"}
{"wait": {"until": {"target": {"label": "Add next", "role": "menu_item"}}}, "timeout": 5}
{"click": {"label": "Add next", "role": "menu_item"}}
{"wait": {"until": {"target": {"label": "Add next: Landform", "role": "menu_item"}}}, "timeout": 5}
{"click": {"label": "Add next: Landform", "role": "menu_item"}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}, {"state": "/doc/types/1", "eq": "landform.landform"}, {"state": "/history/undo_label", "eq": "Add Landform"}]}}
"#,
    );
    let e = &c.app().doc.project.graph.edges[0];
    assert_eq!(
        (e.from.port.as_str(), e.to.port.as_str()),
        ("height", "base")
    );
}

/// The Start here card and the chips with a port tooltip, in `mode`: the pictures and their
/// pixels against the tokens.
fn pictures(mode: ThemeMode, t: &Tokens) {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut r = soft_render::SoftRenderer::new();
    let mut shot = |c: &mut AppCore, name: &str, at: Option<Pos2>| {
        let gpu = GpuHandles::none();
        let mut last = None;
        for i in 0..30 {
            let mut raw: RawInput = window();
            raw.time = Some(ctx.input(|x| x.time) + 0.05 * f64::from(i + 1));
            if let Some(p) = at {
                raw.events.push(egui::Event::PointerMoved(p));
            }
            let mut out = ctx.run_ui(raw, |ui| c.ui(ui, &gpu));
            r.handle_delta(&mut out.textures_delta.clone());
            out.textures_delta.clear();
            last = Some(out);
        }
        let img = r.render(&ctx, &last.expect("a frame")).expect("renders");
        if let Ok(dir) = std::env::var("TERRANE_GRAPH_HINTS_SHOTS")
            && !name.is_empty()
        {
            img.save(Path::new(&dir).join(format!("{name}-{mode:?}.png").to_lowercase()))
                .expect("png written");
        }
        img
    };
    let px = |img: &image::RgbaImage, p: Pos2| {
        let q = img.get_pixel(p.x.round() as u32, p.y.round() as u32).0;
        Color32::from_rgb(q[0], q[1], q[2])
    };
    let settings = ThemeSettings {
        mode,
        ..ThemeSettings::default()
    };
    // the card on an empty graph; every frame goes through the renderer, so it has the whole
    // font atlas
    let mut c = hints_doc(d.path(), &[]);
    c.set_theme(settings);
    let img = shot(&mut c, "start-card", None);
    let card = HitRegistry::frame(&ctx)
        .by_label("Start here")
        .expect("card")
        .rect;
    let fill = px(&img, card.left_center() + egui::vec2(8.0, 0.0));
    assert!(near(fill, t.card), "card fill {fill:?} vs {:?}", t.card);
    let add = HitRegistry::frame(&ctx)
        .by_label("Add Landform")
        .expect("button")
        .rect;
    let accent = px(&img, add.left_center() + egui::vec2(6.0, 0.0));
    assert!(near(accent, t.accent_fill), "default button {accent:?}");
    // the chips under a selected Landform, with the tooltip of its Height output
    let mut c = hints_doc(d.path(), &["landform.landform"]);
    c.set_theme(settings);
    c.app_mut().selection.select(NodeId(0));
    shot(&mut c, "", None);
    let port = HitRegistry::frame(&ctx)
        .port(0, "out:height")
        .expect("port")
        .center();
    let img = shot(&mut c, "add-next-chips", Some(port));
    let reg = HitRegistry::frame(&ctx);
    let chip = reg
        .by_label("Add next: Hydraulic Erosion")
        .expect("chip")
        .rect;
    let node = reg.node(0).expect("card").rect;
    assert!(
        chip.top() >= node.bottom() - 1.0,
        "the chips are under the card"
    );
    let body = px(&img, chip.left_center() + egui::vec2(4.0, 0.0));
    assert!(near(body, t.card), "chip fill {body:?} vs {:?}", t.card);
}

#[test]
fn the_card_and_the_chips_draw_in_the_light_and_the_dark_tokens() {
    pictures(ThemeMode::Dark, &Tokens::dark());
    pictures(ThemeMode::Light, &Tokens::light());
}

fn near(a: Color32, b: Color32) -> bool {
    (i32::from(a.r()) - i32::from(b.r())).abs()
        + (i32::from(a.g()) - i32::from(b.g())).abs()
        + (i32::from(a.b()) - i32::from(b.b())).abs()
        <= 12
}

#[test]
fn tab_connects_to_the_selected_node_and_covers_no_card() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = hints_core(d.path(), &ctx, &["landform.landform", "basic.noise"]);
    // the pointer stays on the selected card
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 0, "uv": [0.5, 0.06]}}
{"key": "Tab"}
{"type": "Mask Blend"}
{"wait": {"frames": 2}}
{"key": "Enter"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 3}, {"state": "/doc/edges", "eq": 1}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/message", "eq": null}, {"state": "/panels/graph/hints/missing", "eq": "Missing: B, Mask."}]}}
"#,
    );
    // clear of both cards by their places in the document (a card outside the view is not drawn)
    let pos: Vec<[f32; 2]> = c
        .app()
        .doc
        .project
        .graph
        .nodes
        .values()
        .map(|n| n.pos)
        .collect();
    let size = terrane_panel_graph::model::new_card_size(None, true);
    for other in &pos[..2] {
        let apart = [0, 1].map(|i| (pos[2][i] - other[i]).abs() >= size[i]);
        assert!(apart.contains(&true), "{:?} covers {other:?}", pos[2]);
    }
    // a click on an empty place first, and Tab while a lesson runs: a loose node
    let loose = r#"{"key": "Tab"}
{"type": "Blur"}
{"wait": {"frames": 2}}
{"key": "Enter"}
{"wait": {"frames": 3}}
{"assert": {"state": "/doc/edges", "eq": 1}}
"#;
    let click = r#"{"click": {"pane": "editor", "uv": [0.9, 0.94]}}
"#;
    run(&ctx, &mut c, d.path(), &format!("{click}{loose}"));
    c.app_mut().ui.lesson_running = true;
    c.app_mut().selection.select(NodeId(0));
    run(&ctx, &mut c, d.path(), loose);
    assert_eq!(c.app().doc.project.graph.nodes.len(), 5);
}

/// Nodes at given places without wires, node `selected` selected, after a few frames.
fn placed_core(
    dir: &Path,
    ctx: &Context,
    nodes: &[(&str, [f32; 2])],
    selected: Option<u64>,
) -> AppCore {
    let mut c = core(dir, all_nodes());
    let mut p = Project::new("Suggestions");
    for (t, pos) in nodes {
        let mut n = NodeDoc::new(t);
        n.pos = *pos;
        p.graph.add_node(n);
    }
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    frames(ctx, &mut c, 3);
    if let Some(n) = selected {
        c.app_mut().selection.select(NodeId(n));
    }
    frames(ctx, &mut c, 3);
    c
}

fn frames(ctx: &Context, c: &mut AppCore, n: usize) {
    for _ in 0..n {
        frame(ctx, c, window());
    }
}

fn pane(ctx: &Context) -> Rect {
    let reg = HitRegistry::frame(ctx);
    reg.pane("editor").expect("graph pane").rect
}

/// The rectangles of the chips on the screen.
fn chips(ctx: &Context) -> Vec<Rect> {
    let reg = HitRegistry::frame(ctx);
    let is_chip = |l: &str| {
        [
            "Add next: ",
            "Connect to: ",
            "Connect from: ",
            "Open Build tab",
        ]
        .iter()
        .any(|p| l.starts_with(p))
    };
    reg.by_role(HitRole::Button)
        .iter()
        .filter(|e| is_chip(&e.label))
        .map(|e| e.rect)
        .collect()
}

const PAIR: [(&str, [f32; 2]); 2] = [
    ("landform.landform", [0.0, 0.0]),
    ("erosion.hydraulic_erosion", [480.0, 0.0]),
];

#[test]
fn a_connect_chip_makes_the_wire_in_one_undo_step() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = placed_core(d.path(), &ctx, &PAIR, Some(0));
    let h = hints(&mut c);
    let key = json!(["0:out:height>1:in:height"]);
    assert_eq!(h["connect"], key);
    assert_eq!(h["connect_chips"], key);
    assert_eq!(h["ghosts"], key);
    assert_eq!(h["chips_place"], json!("row"));
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Connect to: Hydraulic Erosion, Height", "role": "button"}}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}, {"state": "/history/len", "eq": 1}, {"state": "/history/undo_label", "eq": "Connect"}, {"state": "/selection/nodes", "eq": [0]}]}}
{"key": "Ctrl+Z"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/edges", "eq": 0}, {"state": "/panels/graph/hints/ghosts", "eq": ["0:out:height>1:in:height"]}]}}
"#,
    );
}

#[test]
fn a_required_input_without_a_source_offers_new_nodes() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = placed_core(d.path(), &ctx, &PAIR[1..], Some(0));
    let h = hints(&mut c);
    assert_eq!(
        h["connect_chips"][0],
        json!("+landform.landform:out:height>0:in:height")
    );
    assert_eq!((&h["connect"], &h["ghosts"]), (&json!([]), &json!([])));
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Connect from: Landform", "role": "button"}}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}, {"state": "/history/len", "eq": 1}, {"state": "/history/undo_label", "eq": "Add Landform"}, {"state": "/selection/nodes", "eq": [1]}]}}
"#,
    );
    let g = &c.app().doc.project.graph;
    let (new, old) = (&g.nodes[&NodeId(1)], &g.nodes[&NodeId(0)]);
    assert!(new.pos[0] < old.pos[0], "the source is at the left");
    assert_eq!(g.edges[0].from.node, NodeId(1));
    // the new node has its output wired, and still says what it can do next
    assert_ne!(hints(&mut c)["chips_place"], Value::Null);
}

#[test]
fn an_output_with_a_wire_opens_the_build_tab() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let nodes = [PAIR[0], ("basic.output", [480.0, 0.0])];
    let mut c = placed_core(d.path(), &ctx, &nodes, Some(1));
    let label = "Open Build tab";
    assert!(HitRegistry::frame(&ctx).by_label(label).is_none());
    let to = PortRef::new(NodeId(1), "height");
    c.app_mut().queue(Action::Connect(Edge {
        from: PortRef::new(NodeId(0), "height"),
        to,
        slot: 0,
    }));
    frames(&ctx, &mut c, 4);
    assert_eq!(
        hints(&mut c)["chips"],
        json!([]),
        "no Add next on an Output"
    );
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Open Build tab", "role": "button"}}
{"wait": {"frames": 3}}
"#,
    );
    assert_eq!(c.app().ui.inspector_tab, "build");
    assert_eq!(c.app().history.len(), 1, "it changes nothing");
}

#[test]
fn a_port_under_the_pointer_shows_its_own_ghosts() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let nodes = [PAIR[0], PAIR[1], ("color.palette_map", [960.0, 0.0])];
    let mut c = placed_core(d.path(), &ctx, &nodes, None);
    assert_eq!(hints(&mut c)["ghosts"], json!([]));
    let port = |c: &mut AppCore, node: u64, id: &str| {
        let reg = HitRegistry::frame(&ctx);
        let at = reg.port(node, id).expect("port").center();
        hover(&ctx, c, at);
        hints(c)["ghosts"].clone()
    };
    let ghosts = port(&mut c, 1, "in:height");
    assert_eq!(ghosts, json!(["0:out:height>1:in:height"]));
    let ghosts = port(&mut c, 0, "out:height");
    assert_eq!(ghosts.as_array().map(Vec::len), Some(2), "{ghosts}");
    // nothing on an empty place, and nothing with the hints off
    let empty = pane(&ctx).center_bottom() - egui::vec2(0.0, 20.0);
    hover(&ctx, &mut c, empty);
    assert_eq!(hints(&mut c)["ghosts"], json!([]));
    run(&ctx, &mut c, d.path(), r#"{"action": "help.graph_hints"}"#);
    assert_eq!(port(&mut c, 0, "out:height"), json!([]));
}

#[test]
fn a_selection_does_not_change_a_card_and_a_lesson_shows_only_add_next() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let nodes = [PAIR[1], ("color.palette_map", [480.0, 0.0])];
    let mut c = placed_core(d.path(), &ctx, &nodes, None);
    let sizes = || {
        let reg = HitRegistry::frame(&ctx);
        [0, 1].map(|n| reg.node(n).expect("card").rect)
    };
    let before = sizes();
    c.app_mut().selection.select(NodeId(0));
    frames(&ctx, &mut c, 3);
    // Flow is folded away on both cards: its ghost ends on the folded rows
    let h = hints(&mut c);
    let flow = json!("0:out:flow>1:in:flow");
    let ghosts = h["ghosts"].as_array().expect("a list");
    assert!(ghosts.contains(&flow), "{ghosts:?}");
    assert_eq!(sizes(), before);
    c.app_mut().ui.lesson_running = true;
    frames(&ctx, &mut c, 3);
    let h = hints(&mut c);
    assert_eq!(h["ghosts"], json!([]));
    assert_eq!(h["connect_chips"], json!([]));
    assert_eq!(h["chips"][0], json!("erosion.thermal_erosion"));
}

/// The new card's chips are directly under it and all of them are in the pane.
fn assert_area_in_view(ctx: &Context, c: &mut AppCore, node: u64, what: &str) {
    frames(ctx, c, 4);
    let pane = pane(ctx).expand(0.5);
    let reg = HitRegistry::frame(ctx);
    let card = reg.node(node).expect(what).rect;
    let chips = chips(ctx);
    assert!(!chips.is_empty(), "{what}: no chips; {}", hints(c));
    for r in &chips {
        assert!(r.top() >= card.bottom() - 0.5, "{what}: {r:?} {card:?}");
        assert!(pane.contains_rect(*r), "{what}: {r:?} in {pane:?}");
    }
}

#[test]
fn every_way_to_add_a_node_makes_room_for_its_suggestions() {
    // the graph pane as it opens, and one that is shorter than a card with its chips
    for graph_frac in [None, Some(0.2)] {
        let d = tempfile::tempdir().unwrap();
        let ctx = Context::default();
        let start = |nodes: &[(&str, [f32; 2])], sel: Option<u64>| {
            let mut c = placed_core(d.path(), &ctx, nodes, sel);
            c.app_mut().ui.layout.graph_frac = graph_frac;
            frames(&ctx, &mut c, 3);
            // frame all in the new pane
            run(
                &ctx,
                &mut c,
                d.path(),
                r#"{"scroll": {"at": {"pane": "editor"}, "delta": [0, 0]}}
{"key": "F"}"#,
            );
            c
        };
        let what = |way: &str| format!("{way}, {graph_frac:?}");
        // quick-add at the bottom edge
        let mut c = start(&PAIR[..1], None);
        run(
            &ctx,
            &mut c,
            d.path(),
            r#"{"drag": {"from": {"node": 0, "port": "out:height"}, "to": {"pane": "editor", "uv": [0.9, 0.93]}, "steps": 8}}
{"wait": {"frames": 2}}
{"key": "Enter"}
{"wait": {"frames": 3}}
"#,
        );
        assert_area_in_view(&ctx, &mut c, 1, &what("quick-add"));
        // the node library asks for the pan in the same way as this action
        let mut c = start(&PAIR[..1], None);
        c.app_mut().queue(Action::InsertNode {
            type_id: "landform.plane".into(),
            pos: Some([2000.0, 1500.0]),
        });
        assert_area_in_view(&ctx, &mut c, 1, &what("insert"));
        assert_eq!(
            hints(&mut c)["chips"],
            json!([
                "erosion.hydraulic_erosion",
                "color.palette_map",
                "basic.output"
            ])
        );
        if graph_frac.is_none() {
            // the Start here card has no room in the short pane
            let mut c = start(&[], None);
            run(
                &ctx,
                &mut c,
                d.path(),
                r#"{"click": {"label": "Add Landform", "role": "button"}}"#,
            );
            assert_area_in_view(&ctx, &mut c, 0, &what("Start here"));
        }
    }
}

#[test]
fn a_click_on_an_old_card_does_not_pan_and_a_step_with_ports_keeps_the_small_pan() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = placed_core(d.path(), &ctx, &PAIR, None);
    let pan = |c: &mut AppCore| state_json(c, false)["panels"]["graph"]["pan"].clone();
    // the card near the bottom edge: no room for the area below it
    c.app_mut().queue(Action::MoveNodes {
        moves: vec![(NodeId(0), [0.0, 160.0])],
        drag: None,
    });
    frames(&ctx, &mut c, 3);
    let before = pan(&mut c);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 0, "uv": [0.5, 0.06]}}
{"wait": {"frames": 5}}
{"assert": {"state": "/selection/nodes", "eq": [0]}}
"#,
    );
    assert_eq!(pan(&mut c), before);
    // a lesson step that holds ports: only the head of the new card comes into view
    c.app_mut().ui.lesson_running = true;
    c.app_mut().ui.graph_ports = vec![(NodeId(0), "out:height".into())];
    frames(&ctx, &mut c, 2);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"drag": {"from": {"node": 0, "port": "out:height"}, "to": {"pane": "editor", "uv": [0.6, 0.85]}, "steps": 8}}
{"wait": {"frames": 2}}
{"key": "Enter"}
{"wait": {"frames": 3}}
{"assert": {"state": "/doc/nodes", "eq": 3}}
"#,
    );
    assert_eq!(c.app().ui.graph_reveal, None);
    let card = HitRegistry::frame(&ctx).node(2).expect("new card").rect;
    let bottom = pane(&ctx).bottom();
    assert!(
        card.bottom() + 44.0 > bottom,
        "no room below {card:?} at {bottom}"
    );
}

#[test]
fn the_keyboard_reaches_the_suggestions_in_the_card_menu() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = placed_core(d.path(), &ctx, &PAIR, None);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 0, "uv": [0.5, 0.06]}}
{"key": "Shift+F10"}
{"wait": {"frames": 3}}
"#,
    );
    let focused = || {
        let reg = HitRegistry::frame(&ctx);
        reg.focused().map(|e| e.label.clone())
    };
    assert_eq!(focused().as_deref(), Some("Connect to"), "the first item");
    let reg = HitRegistry::frame(&ctx);
    let (card, item) = (reg.node(0).unwrap().rect, reg.focused().unwrap().rect);
    let gap = (item.left() - card.right()).max(card.left() - item.right());
    assert!(gap < 20.0, "the menu {item:?} is at its card {card:?}");
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Enter"}
{"wait": {"until": {"target": {"label": "Connect to: Hydraulic Erosion, Height", "role": "menu_item"}, "focused": true}}, "timeout": 5}
{"key": "Enter"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/edges", "eq": 1}, {"state": "/history/len", "eq": 1}, {"state": "/history/undo_label", "eq": "Connect"}, {"state": "/selection/nodes", "eq": [0]}]}}
"#,
    );
    assert!(focused().is_none(), "the graph has its plain keys again");
    // the menu of a new Plane adds a node and its wire
    c.app_mut().queue(Action::InsertNode {
        type_id: "landform.plane".into(),
        pos: Some([0.0, 400.0]),
    });
    frames(&ctx, &mut c, 4);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Shift+F10"}
{"wait": {"until": {"target": {"label": "Add next", "role": "menu_item"}, "focused": true}}, "timeout": 5}
{"key": "Enter"}
{"wait": {"until": {"target": {"label": "Add next: Hydraulic Erosion", "role": "menu_item"}, "focused": true}}, "timeout": 5}
{"key": "Enter"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/doc/edges", "eq": 2}, {"state": "/history/len", "eq": 3}, {"state": "/history/undo_label", "eq": "Add Hydraulic Erosion"}]}}
"#,
    );
}

fn menu_items(ctx: &Context) -> Vec<String> {
    let reg = HitRegistry::frame(ctx);
    let items = reg.by_role(HitRole::MenuItem);
    items.iter().map(|e| e.label.clone()).collect()
}

fn move_pointer(ctx: &Context, c: &mut AppCore, at: Pos2) {
    let mut raw = window();
    raw.events.push(egui::Event::PointerMoved(at));
    frame(ctx, c, raw);
    frames(ctx, c, 2);
}

#[test]
fn the_menu_keys_work_with_the_pointer_on_a_chip_or_in_another_pane() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let menu = r#"{"key": "Shift+F10"}
{"wait": {"frames": 3}}
"#;
    let connect = |c: &AppCore| c.app().selection.primary().is_some();
    // only a pointer that rests on a chip: nothing was pressed in the graph
    let mut c = placed_core(d.path(), &ctx, &PAIR, Some(0));
    let chip = chips(&ctx)[0].center();
    move_pointer(&ctx, &mut c, chip);
    run(&ctx, &mut c, d.path(), menu);
    let items = menu_items(&ctx);
    assert!(items.iter().any(|i| i == "Connect to"), "{items:?}");

    // a node added from another pane, where the pointer stays
    for (at, opens) in [("inspector", true), ("sidebar", true), ("viewport", false)] {
        let ctx = Context::default();
        let mut c = placed_core(d.path(), &ctx, &PAIR, None);
        let other = HitRegistry::frame(&ctx).pane(at).expect(at).rect;
        move_pointer(&ctx, &mut c, other.center());
        c.app_mut().queue(Action::InsertNode {
            type_id: "landform.plane".into(),
            pos: Some([0.0, 400.0]),
        });
        frames(&ctx, &mut c, 4);
        assert!(connect(&c));
        run(&ctx, &mut c, d.path(), menu);
        let items = menu_items(&ctx);
        let open = items.iter().any(|i| i == "Add next");
        assert_eq!(open, opens, "{at}: {items:?}");
    }
}

#[test]
fn the_menu_keys_without_a_selection_open_the_menu_of_the_graph() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = placed_core(d.path(), &ctx, &PAIR, None);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 0, "uv": [0.5, 0.06]}, "button": "secondary"}
{"wait": {"until": {"label": "Connect to", "role": "menu_item"}}, "timeout": 5}
{"key": "Escape"}
{"wait": {"frames": 3}}
{"click": {"pane": "editor", "uv": [0.9, 0.94]}}
{"assert": {"state": "/selection/nodes", "eq": []}}
{"key": "Shift+F10"}
{"wait": {"frames": 3}}
"#,
    );
    let items = menu_items(&ctx);
    assert!(items.iter().any(|i| i == "Frame All"), "{items:?}");
    assert!(!items.iter().any(|i| i == "Connect to"), "{items:?}");
}

#[test]
fn the_wheel_and_the_middle_button_move_the_graph_from_the_suggestions_too() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = placed_core(d.path(), &ctx, &PAIR, Some(0));
    let view = |c: &mut AppCore| {
        let g = state_json(c, false)["panels"]["graph"].clone();
        (g["pan"].clone(), g["zoom"].clone())
    };
    let chip = r#"{"label": "Connect to: Hydraulic Erosion, Height", "role": "button"}"#;
    let start = view(&mut c);
    let scroll = format!(r#"{{"scroll": {{"at": {chip}, "delta": [0, -20]}}}}"#);
    run(&ctx, &mut c, d.path(), &scroll);
    frames(&ctx, &mut c, 20);
    let scrolled = view(&mut c);
    assert_ne!(scrolled.0, start.0, "the wheel");
    // the drag goes on after the area is hidden
    let pan = |c: &AppCore| {
        let r = HitRegistry::frame(&ctx).node(0).expect("card").rect;
        assert_eq!(c.app().selection.primary(), Some(NodeId(0)));
        r.min
    };
    let before = pan(&c);
    let from = chips(&ctx)[0].center();
    move_pointer(&ctx, &mut c, from);
    let button = |at: Pos2, pressed: bool| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let send = |c: &mut AppCore, e: egui::Event| {
        let mut raw = window();
        raw.events.push(e);
        frame(&ctx, c, raw);
    };
    send(&mut c, button(from, true));
    for i in 1..=5 {
        let at = from + egui::vec2(8.0, -4.0) * i as f32;
        send(&mut c, egui::Event::PointerMoved(at));
    }
    send(&mut c, button(from + egui::vec2(40.0, -20.0), false));
    frames(&ctx, &mut c, 3);
    let moved = pan(&c) - before;
    assert!(
        (moved - egui::vec2(40.0, -20.0)).length() < 1.0,
        "{moved:?}"
    );
    assert!(!chips(&ctx).is_empty(), "the suggestions are back");
    // Ctrl + wheel
    let zoom = view(&mut c).1;
    let at = chips(&ctx)[0].center();
    move_pointer(&ctx, &mut c, at);
    send(&mut c, egui::Event::Zoom(1.2));
    assert_ne!(view(&mut c).1, zoom, "the zoom");
}

#[test]
fn every_connect_suggestion_is_one_plain_wire() {
    let reg = all_nodes();
    let types: Vec<&str> = reg.iter().map(|n| n.spec().type_id).collect();
    let mut count = 0;
    for a in &types {
        for b in &types {
            let mut g = GraphDoc::new();
            let ids = [*a, *b].map(|t| g.add_node(NodeDoc::new(t)));
            for id in ids {
                let groups = Wiring::new(&g, &reg).suggestions(id, false);
                for s in groups.iter().flat_map(|g| &g.entries) {
                    let Some((from, to)) = s.wire() else { continue };
                    let plan = plan_connect(&g, &reg, from, to).expect("a wire");
                    assert!(
                        matches!(plan.ops[..], [GraphOp::Connect(_)]),
                        "{a} and {b}: {:?}",
                        plan.ops
                    );
                    assert!(plan.select.is_empty(), "the node stays selected");
                    count += 1;
                }
            }
        }
    }
    assert!(count > 1000, "{count}");
}
