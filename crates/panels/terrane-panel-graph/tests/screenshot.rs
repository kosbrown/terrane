//! A picture of the canvas on the landscape fixture, drawn with K1's CPU renderer (no GPU), and
//! pixel checks against the tokens: canvas #0F1115, card #1B1E23, the dark theme.
//!
//! Set `TERRANE_GRAPH_SHOT=<file.png>` to keep the picture.
//!
//! The card test (workspace layout L5) draws two cards with their previews in the dark and the
//! light theme and checks the order on the card: header, picture, ports, folded row, footer.
//! Set `TERRANE_GRAPH_CARD_SHOTS=<folder>` to keep those pictures.
//!
//! The quick-add test draws the list for a text that finds an output. Set
//! `TERRANE_QUICK_ADD_SHOTS=<folder>` to keep those pictures.

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use common::*;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Context, RawInput, Rect, pos2, vec2};
use egui_kittest::TestRenderer;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::edits::Transaction;
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, NodeDoc, PortRef};
use terrane_core::project::format::Project;
use terrane_panel_graph::GraphPanel;
use terrane_panel_graph::card_preview::{HIT_LABEL, PreviewMode, PreviewModes};
use terrane_panel_graph::model;
use terrane_panel_graph::ops::Pending;
use terrane_panel_graph::quick_add::{self, QuickAdd};
use terrane_panel_graph::tint::{Look, TINT};
use terrane_panel_graph::view::View;
use terrane_ui_kit::hit::HitRegistry;
use terrane_ui_kit::hit::HitRole;
use terrane_ui_kit::theme::Theme;
use terrane_ui_kit::tokens::Tokens;

#[test]
fn the_canvas_draws_cards_wires_and_ports_in_the_dark_tokens() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry(false));
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    c.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
    let gpu = GpuHandles::none();
    let mut r = soft_render::SoftRenderer::new();
    let mut last = None;
    for _ in 0..4 {
        let mut out = ctx.run_ui(window(), |ui| c.ui(ui, &gpu));
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        last = Some(out);
    }
    let out = last.expect("a frame");
    let img = r.render(&ctx, &out).expect("renders");
    if let Ok(p) = std::env::var("TERRANE_GRAPH_SHOT") {
        img.save(&p).expect("png written");
    }
    let t = Tokens::dark();
    let px = |x: f32, y: f32| {
        let p = img.get_pixel(x.round() as u32, y.round() as u32).0;
        egui::Color32::from_rgb(p[0], p[1], p[2])
    };
    let reg = HitRegistry::frame(&ctx);
    // inside a card body, away from text and ports
    let noise = reg.node(0).expect("node card").rect;
    let body = noise.center() + egui::vec2(0.0, 6.0);
    let card = px(body.x, body.y);
    let spec = c.app().registry().spec("trial.noise").expect("noise");
    let look = Look::new(&t, model::category_color(&t, spec.category), TINT, false);
    assert!(near(card, look.tokens.card), "card {card:?}");
    // the header has the color of the category
    let head = px(noise.center().x, noise.top() + 2.0);
    assert!(near(head, look.top), "header {head:?}");
    // the empty canvas right of the Masks card
    let editor = reg.pane("editor").expect("editor").rect;
    let empty = px(editor.right() - 40.0, editor.center().y + 60.0);
    assert!(
        near(empty, t.canvas) || near(empty, t.dot_grid),
        "canvas {empty:?}"
    );
    // a wire leaves Noise's output in the height colour
    let out_port = reg.port(0, "out:height").expect("port").rect.center();
    let wire = px(out_port.x + 10.0, out_port.y);
    let hc = t.kind_color(terrane_ui_kit::tokens::DataKind::Height);
    assert!(
        distance(wire, t.canvas) > 40,
        "a wire is drawn: {wire:?} vs {hc:?}"
    );
}

/// Noise -> Blur with previews, drawn by the panel alone at zoom 1 until both pictures are made.
fn card_picture(theme: &Theme, name: &str) {
    let mut app = AppState::new(Arc::new(registry(false)));
    let mut p = Project::new("Cards");
    let mut a = NodeDoc::new("trial.noise");
    a.pos = [32.0, 32.0];
    let a = p.graph.add_node(a);
    let mut b = NodeDoc::new("trial.blur");
    b.pos = [256.0, 32.0];
    let b = p.graph.add_node(b);
    p.graph
        .connect(Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, "height"),
            slot: 0,
        })
        .expect("wire");
    app.doc = Document::from_project(p, None);
    let modes = PreviewModes::default()
        .with(&[a], Some(PreviewMode::Hillshade))
        .with(&[b], Some(PreviewMode::Grey));
    app.commit(Transaction::new("Card preview").with(modes.store()))
        .expect("modes");
    let ctx = Context::default();
    theme.apply(&ctx);
    let mut panel = GraphPanel::new();
    panel.set_view(View {
        pan: vec2(0.0, 0.0),
        zoom: 1.0,
    });
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(480.0, 280.0));
    let mut r = soft_render::SoftRenderer::new();
    let end = Instant::now() + Duration::from_secs(300);
    let mut f = 0;
    let out = loop {
        let raw = RawInput {
            screen_rect: Some(screen),
            time: Some(f as f64 / 60.0),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, &mut app));
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        f += 1;
        let probe = panel.card_previews().probe(&app);
        let ready = probe["nodes"]
            .as_object()
            .is_some_and(|m| m.len() == 2 && m.values().all(|v| v["ready"] == true));
        if ready && !panel.card_previews().busy() && f > 3 {
            break out;
        }
        assert!(Instant::now() < end, "pictures not ready: {probe}");
        std::thread::sleep(Duration::from_millis(10));
    };
    let img = r.render(&ctx, &out).expect("renders");
    if let Ok(dir) = std::env::var("TERRANE_GRAPH_CARD_SHOTS") {
        img.save(std::path::Path::new(&dir).join(format!("cards_{name}.png")))
            .expect("png written");
    }
    let t = terrane_ui_kit::theme::tokens(&ctx);
    let px = |x: f32, y: f32| {
        let p = img.get_pixel(x.floor() as u32, y.floor() as u32).0;
        egui::Color32::from_rgb(p[0], p[1], p[2])
    };
    let hits = HitRegistry::frame(&ctx);
    for node in [0u64, 1] {
        let card = hits.node(node).expect("card").rect;
        assert_eq!(card.width(), model::CARD_W, "{name}: card width");
        let picture = hits
            .all_by_label(HIT_LABEL)
            .into_iter()
            .find(|e| e.node == Some(node))
            .expect("picture")
            .rect;
        // the picture: under the 24 pt header, inset 6 pt, 156 x 92
        assert_eq!(
            picture.top(),
            card.top() + model::HEADER_H,
            "{name}: under the header"
        );
        assert_eq!(picture.left(), card.left() + model::PREVIEW_INSET);
        assert_eq!(picture.size(), vec2(model::PREVIEW_W, model::PREVIEW_H));
        // drawn: the middle of the picture is not the empty plate
        let mid = picture.center();
        let plate = px(mid.x, mid.y);
        assert!(
            distance(plate, t.card) > 6,
            "{name}: a picture is drawn: {plate:?}"
        );
        // the ports are under the picture
        let out = hits.port(node, "out:height").expect("output").center();
        assert!(out.y > picture.bottom(), "{name}: ports under the picture");
        // the footer line is 18 pt above the bottom
        let line_y = card.bottom() - model::INFO_H;
        let line = (-1..=1)
            .map(|d| px(card.center().x, line_y + d as f32))
            .any(|c| near(c, t.separator));
        assert!(line, "{name}: the footer line");
    }
    // the blur card folds its optional mask input under its ports
    let fold = hits.by_label("+1 input").expect("the folded row");
    assert_eq!((fold.role, fold.node), (HitRole::Disclosure, Some(1)));
    let blur = hits.node(1).expect("card").rect;
    assert!(fold.rect.bottom() <= blur.bottom() - model::INFO_H + 0.5);
    assert!(fold.rect.top() > hits.port(1, "out:height").expect("port").center().y);
}

#[test]
fn a_card_draws_its_picture_ports_folded_row_and_footer_in_both_themes() {
    card_picture(&Theme::dark(), "dark");
    card_picture(&Theme::light(), "light");
}

/// Quick-add with `text`; returns its rows (text, type id).
fn quick_add_picture(theme: &Theme, name: &str, text: &str) -> Vec<(String, String)> {
    let mut reg = terrane_core::registry::Registry::new();
    terrane_nodes::register_all(&mut reg);
    let g = terrane_core::graph::GraphDoc::new();
    let ctx = Context::default();
    theme.apply(&ctx);
    let mut qa = QuickAdd::new([0.0, 0.0], pos2(16.0, 16.0), Pending::None);
    qa.query = text.into();
    let mut r = soft_render::SoftRenderer::new();
    let mut last = None;
    for _ in 0..4 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(330.0, 360.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let t = terrane_ui_kit::theme::tokens(ui.ctx());
            ui.painter()
                .rect_filled(ui.ctx().content_rect(), 0.0, t.canvas);
            quick_add::show(ui, &mut qa, &reg, &g);
        });
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        last = Some(out);
    }
    let img = r.render(&ctx, &last.expect("a frame")).expect("renders");
    if let Ok(dir) = std::env::var("TERRANE_QUICK_ADD_SHOTS") {
        let file = format!("quick_add_{text}_{name}.png");
        img.save(std::path::Path::new(&dir).join(file))
            .expect("png written");
    }
    let hits = HitRegistry::frame(&ctx);
    let rows = hits.entries().iter();
    rows.filter(|e| e.role == HitRole::MenuItem)
        .map(|e| (e.label.clone(), e.value.clone().unwrap_or_default()))
        .collect()
}

#[test]
fn quick_add_names_the_output_that_it_found() {
    for (theme, name) in [(Theme::dark(), "dark"), (Theme::light(), "light")] {
        for (text, label, id) in [
            (
                "firewood",
                "Resource Map: Firewood and Coal",
                "resources.resource_map",
            ),
            ("fuel", "Resource Map", "resources.resource_map"),
            (
                "iron",
                "Mineral Deposits: Iron",
                "resources.mineral_deposits",
            ),
        ] {
            let rows = quick_add_picture(&theme, name, text);
            let found = rows.iter().any(|(l, t)| l == label && t == id);
            assert!(found, "{text}: {rows:?}");
        }
    }
}

fn distance(a: egui::Color32, b: egui::Color32) -> i32 {
    (i32::from(a.r()) - i32::from(b.r())).abs()
        + (i32::from(a.g()) - i32::from(b.g())).abs()
        + (i32::from(a.b()) - i32::from(b.b())).abs()
}

fn near(a: egui::Color32, b: egui::Color32) -> bool {
    distance(a, b) <= 6
}

/// Zoomed out, only a dot shows the state of a card. It must show on a header of its own color.
#[test]
fn the_status_dot_shows_on_the_header_of_a_small_card() {
    let mut app = AppState::new(Arc::new(registry(false)));
    let mut p = Project::new("Dots");
    // a type that is not known here is an error
    let mut node = NodeDoc::new("x.y");
    node.pos = [32.0, 32.0];
    let id = p.graph.add_node(node);
    app.doc = Document::from_project(p, None);
    let ctx = Context::default();
    Theme::dark().apply(&ctx);
    let mut panel = GraphPanel::new();
    let mut r = soft_render::SoftRenderer::new();
    let mut last = None;
    for _ in 0..3 {
        // in each frame: a document that opens sets a view too
        panel.set_view(View {
            pan: vec2(0.0, 0.0),
            zoom: 0.4,
        });
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(320.0, 200.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| panel.canvas_ui(ui, &mut app));
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        last = Some(out);
    }
    let img = r.render(&ctx, &last.expect("a frame")).expect("renders");
    let card = HitRegistry::frame(&ctx).node(id.0).expect("card").rect;
    assert!(card.width() < 100.0, "zoomed out: {card:?}");
    let dot = card.right_top() + vec2(-10.0, 6.0);
    let px = |x: f32, y: f32| {
        let p = img.get_pixel(x as u32, y as u32).0;
        egui::Color32::from_rgb(p[0], p[1], p[2])
    };
    let t = Tokens::dark();
    assert!(near(px(dot.x, dot.y), t.error), "{:?}", px(dot.x, dot.y));
    let ring = px(dot.x - 4.5, dot.y);
    assert!(distance(ring, t.card) < 40, "a plate behind it: {ring:?}");
}
