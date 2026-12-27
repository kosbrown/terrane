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
use egui::{Color32, Context, Pos2, RawInput};
use egui_kittest::TestRenderer;
use serde_json::{Value, json};
use terrane_app_core::automation::state_json;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::state::document::Document;
use terrane_core::graph::NodeDoc;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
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
{"assert": {"state": "/panels/graph/hints/chips", "eq": ["erosion.hydraulic_erosion", "basic.field_math", "surface.surface_style"]}}
{"click": {"label": "Add next: Hydraulic Erosion", "role": "button"}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 2}, {"state": "/doc/edges", "eq": 1}, {"state": "/doc/types/1", "eq": "erosion.hydraulic_erosion"}, {"state": "/history/undo_label", "eq": "Add Hydraulic Erosion"}, {"state": "/selection/nodes", "eq": [1]}]}}
{"assert": {"state": "/panels/graph/hints/chips", "eq": ["erosion.thermal_erosion", "water.coastline_shaper", "water.water_bodies"]}}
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
    c.app_mut().selection.select(terrane_core::graph::NodeId(3));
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
            "water.water_bodies"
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
            "Height output. Heights in metres.\n\
             Connect to: Hydraulic Erosion, Field Math, Surface Style."
        )
    );
    // hints off: the first line only
    run(&ctx, &mut c, d.path(), r#"{"action": "help.graph_hints"}"#);
    hover(&ctx, &mut c, port);
    let h = hints(&mut c);
    assert_eq!(h["on"], json!(false));
    assert_eq!(h["tooltip"], json!("Height output. Heights in metres."));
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
    c.app_mut()
        .queue(terrane_app_core::action::Action::InsertNode {
            type_id: "basic.noise".into(),
            pos: None,
        });
    frame(&ctx, &mut c, window());
    c.app_mut().selection.select(terrane_core::graph::NodeId(0));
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
    c.app_mut().ui.graph_reveal = Some(terrane_core::graph::NodeId(far));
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
    c.app_mut().selection.select(terrane_core::graph::NodeId(0));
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
{"assert": {"all": [{"state": "/doc/nodes", "eq": 3}, {"state": "/doc/edges", "eq": 2}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/message", "eq": "Connected: A, Mask. Not connected: B."}]}}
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
{"assert": {"state": "/doc/edges", "eq": 2}}
"#;
    let click = r#"{"click": {"pane": "editor", "uv": [0.9, 0.94]}}
"#;
    run(&ctx, &mut c, d.path(), &format!("{click}{loose}"));
    c.app_mut().ui.lesson_running = true;
    c.app_mut().selection.select(terrane_core::graph::NodeId(0));
    run(&ctx, &mut c, d.path(), loose);
    assert_eq!(c.app().doc.project.graph.nodes.len(), 5);
}
