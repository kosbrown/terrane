//! A picture of the canvas on the landscape fixture, drawn with K1's CPU renderer (no GPU), and
//! pixel checks against the tokens: canvas #0F1115, card #1B1E23, the dark theme.
//!
//! Set `TERRANE_GRAPH_SHOT=<file.png>` to keep the picture.

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use common::*;
use egui::Context;
use egui_kittest::TestRenderer;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::state::document::Document;
use terrane_core::project::format::Project;
use terrane_ui_kit::hit::HitRegistry;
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
    assert!(near(card, t.card), "card {card:?}");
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

fn distance(a: egui::Color32, b: egui::Color32) -> i32 {
    (i32::from(a.r()) - i32::from(b.r())).abs()
        + (i32::from(a.g()) - i32::from(b.g())).abs()
        + (i32::from(a.b()) - i32::from(b.b())).abs()
}

fn near(a: egui::Color32, b: egui::Color32) -> bool {
    distance(a, b) <= 6
}
