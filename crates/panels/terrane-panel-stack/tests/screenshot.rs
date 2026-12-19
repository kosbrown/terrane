//! A picture of the Stack view on the landscape fixture, drawn with K1's CPU renderer (no GPU),
//! and pixel checks against the dark tokens: canvas #121316 behind the cards, card rows #26282D,
//! the selected row tinted with the accent.
//!
//! Set `TERRANE_STACK_SHOT=<file.png>` to keep the picture.

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use common::*;
use egui::Context;
use egui_kittest::TestRenderer;
use terrane_app_core::action::Action;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::state::document::Document;
use terrane_core::graph::NodeId;
use terrane_core::project::format::Project;
use terrane_ui_kit::hit::HitRegistry;
use terrane_ui_kit::tokens::Tokens;

#[test]
fn the_stack_view_draws_cards_and_rows_in_the_dark_tokens() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry(false));
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    c.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
    c.app_mut().queue(Action::ShowStack);
    c.app_mut().queue(Action::Select(vec![NodeId(5)]));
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
    if let Ok(p) = std::env::var("TERRANE_STACK_SHOT") {
        img.save(&p).expect("png written");
    }
    let t = Tokens::dark();
    let px = |p: egui::Pos2| {
        let q = img.get_pixel(p.x.round() as u32, p.y.round() as u32).0;
        egui::Color32::from_rgb(q[0], q[1], q[2])
    };
    let reg = HitRegistry::frame(&ctx);
    // an unselected row (Place): card colour between the grip and the title
    let place = reg.node(2).expect("row").rect;
    let body = place.left_center() + egui::vec2(20.0, 10.0);
    assert!(near(px(body), t.card), "row {:?}", px(body));
    // the selected row (the Stack node) is tinted with the accent
    let sel = reg.node(5).expect("row").rect;
    let tinted = px(sel.left_center() + egui::vec2(20.0, 10.0));
    assert!(near(tinted, t.tint_over(t.card)), "selected {tinted:?}");
    // the canvas in the gap between two columns of cards
    let noise = reg.node(0).expect("row").rect;
    let gap = noise.right_center() + egui::vec2(8.0 + 6.0, 0.0);
    assert!(near(px(gap), t.canvas), "canvas {:?}", px(gap));
    assert!(reg.pane("editor").is_some());
    // the last step is drawn above the step below it
    assert!(sel.top() < reg.node(1).expect("row").rect.top());
}

fn distance(a: egui::Color32, b: egui::Color32) -> i32 {
    (i32::from(a.r()) - i32::from(b.r())).abs()
        + (i32::from(a.g()) - i32::from(b.g())).abs()
        + (i32::from(a.b()) - i32::from(b.b())).abs()
}

fn near(a: egui::Color32, b: egui::Color32) -> bool {
    distance(a, b) <= 6
}
