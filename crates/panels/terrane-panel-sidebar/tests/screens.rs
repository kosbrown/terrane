//! Pictures of the Main and Welcome screens drawn with K1's CPU renderer (no GPU), with pixel
//! checks against the dark tokens. Set `TERRANE_A6_SHOTS=<folder>` to keep the pictures
//! (`main.png`, `welcome.png`, `main-1100.png`).

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use common::*;
use egui::{Color32, Context};
use egui_kittest::TestRenderer;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::state::document::Document;
use terrane_core::project::format::Project;
use terrane_ui_kit::hit::HitRegistry;
use terrane_ui_kit::tokens::Tokens;

fn shoot(
    ctx: &Context,
    c: &mut AppCore,
    r: &mut soft_render::SoftRenderer,
    w: f32,
    h: f32,
    name: &str,
) -> image::RgbaImage {
    let gpu = GpuHandles::none();
    let mut last = None;
    let t0 = ctx.input(|i| i.time);
    for i in 1..=8 {
        // time moves on (never back) so fades (the sheet's) finish
        let mut input = window_of(w, h);
        input.time = Some(t0 + f64::from(i) * 0.25);
        let mut out = ctx.run_ui(input, |ui| c.ui(ui, &gpu));
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        last = Some(out);
    }
    let out = last.expect("a frame");
    let img = r.render(ctx, &out).expect("renders");
    if let Ok(dir) = std::env::var("TERRANE_A6_SHOTS") {
        let p = std::path::Path::new(&dir).join(name);
        img.save(&p).expect("png written");
    }
    img
}

fn px(img: &image::RgbaImage, p: egui::Pos2) -> Color32 {
    let q = img.get_pixel(p.x.round() as u32, p.y.round() as u32).0;
    Color32::from_rgb(q[0], q[1], q[2])
}

fn near(a: Color32, b: Color32) -> bool {
    let d = |x: u8, y: u8| (i32::from(x) - i32::from(y)).abs();
    d(a.r(), b.r()) + d(a.g(), b.g()) + d(a.b(), b.b()) <= 6
}

#[test]
fn main_and_welcome_screens_use_the_dark_tokens() {
    let t = Tokens::dark();
    let d = tempfile::tempdir().expect("temp dir");
    // Help > Welcome without a document
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    c.app_mut().queue(terrane_app_core::action::Action::Welcome);
    let mut r = soft_render::SoftRenderer::new();
    let img = shoot(&ctx, &mut c, &mut r, 1600.0, 1000.0, "welcome.png");
    let reg = HitRegistry::frame(&ctx);
    let sheet = reg.by_label("Welcome to Terrane").expect("sheet").rect;
    let inside = sheet.left_top() + egui::vec2(6.0, 60.0);
    assert!(
        near(px(&img, inside), t.panel),
        "sheet fill {:?}",
        px(&img, inside)
    );
    let new = reg.by_label("New terrain").expect("button").rect;
    // inside the focus ring the default button keeps the primary fill
    let fill = px(&img, new.left_top() + egui::vec2(8.0, new.height() * 0.5));
    assert!(
        near(fill, t.accent_fill) || near(fill, t.accent_fill_hover),
        "primary button {fill:?}"
    );
    // Main: the landscape fixture, a node selected, the Nodes tab
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    c.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
    c.app_mut().selection.select(terrane_core::graph::NodeId(1));
    let mut r = soft_render::SoftRenderer::new();
    let img = shoot(&ctx, &mut c, &mut r, 1600.0, 1000.0, "main.png");
    let reg = HitRegistry::frame(&ctx);
    let bar = reg.pane("toolbar").expect("toolbar").rect;
    assert!(near(
        px(&img, bar.center() + egui::vec2(-60.0, 18.0)),
        t.panel
    ));
    let side = reg.pane("sidebar").expect("sidebar").rect;
    assert!(near(
        px(&img, side.left_bottom() + egui::vec2(4.0, -60.0)),
        t.panel
    ));
    let tab = reg.by_label("Nodes").expect("tab").rect;
    let edge = px(&img, egui::pos2(tab.center().x, tab.top().floor()));
    assert!(near(edge, t.accent), "selected tab border {edge:?}");
    let status = reg.pane("statusbar").expect("status").rect;
    assert!(near(
        px(&img, status.left_top() + egui::vec2(3.0, 4.0)),
        t.window
    ));
    // the narrowest window (same context and renderer: the font atlas is uploaded once)
    let _ = shoot(&ctx, &mut c, &mut r, 1100.0, 700.0, "main-1100.png");
    assert!(
        HitRegistry::frame(&ctx)
            .by_label("More toolbar items")
            .is_some()
    );
}
