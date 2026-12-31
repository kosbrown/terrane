//! A picture of the inspector on the actions node of a small document, drawn with K1's CPU
//! renderer (no GPU), and pixel checks against the dark tokens: the panel background and the
//! text of the header.
//!
//! Set `TERRANE_INSPECTOR_SHOT=<file.png>` to keep the picture.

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
fn the_node_tab_draws_in_the_dark_tokens() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    c.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
    c.app_mut().queue(Action::Select(vec![NodeId(0)]));
    settle(&ctx, &mut c);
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
    if let Ok(p) = std::env::var("TERRANE_INSPECTOR_SHOT") {
        img.save(&p).expect("png written");
    }
    let t = Tokens::dark();
    let px = |p: egui::Pos2| {
        let p = img.get_pixel(p.x.round() as u32, p.y.round() as u32).0;
        egui::Color32::from_rgb(p[0], p[1], p[2])
    };
    let reg = HitRegistry::frame(&ctx);
    let pane = reg.pane("inspector").expect("inspector pane").rect;
    // the bottom of the pane is empty panel background
    let bg = px(egui::pos2(pane.center().x, pane.bottom() - 8.0));
    assert!(near(bg, t.panel) || near(bg, t.window), "panel {bg:?}");
    // the node name is drawn in the text colour somewhere on its line
    let name = reg
        .entries()
        .iter()
        .find(|e| e.label == "Node name")
        .expect("header")
        .rect;
    let mut brightest = 0;
    let mut x = name.left();
    while x < name.right() {
        let c = px(egui::pos2(x, name.center().y));
        brightest = brightest.max(i32::from(c.r()) + i32::from(c.g()) + i32::from(c.b()));
        x += 1.0;
    }
    assert!(brightest > 450, "the header text is drawn ({brightest})");
}

fn near(a: egui::Color32, b: egui::Color32) -> bool {
    (i32::from(a.r()) - i32::from(b.r())).abs()
        + (i32::from(a.g()) - i32::from(b.g())).abs()
        + (i32::from(a.b()) - i32::from(b.b())).abs()
        <= 6
}

/// The list of palettes of a Palette Map shows the colours of each palette before its name, and
/// stays inside the window (owner's requests of 2026-12-30).
///
/// Set `TERRANE_PALETTE_SHOT=<file.png>` to keep the picture.
#[test]
fn the_palette_list_shows_the_colours_and_stays_in_the_window() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut reg = terrane_core::registry::Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut c = core(d.path(), reg);
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let id = NodeId(c.app().doc.project.graph.next_id);
    c.app_mut().queue(Action::InsertNode {
        type_id: "color.palette_map".into(),
        pos: Some([0.0, 0.0]),
    });
    frame(&ctx, &mut c, window());
    c.app_mut().queue(Action::Select(vec![id]));
    // The node has no input, so its first result is an error, and the line with the error moves
    // the palette button down. Wait for it: else the click can go to the old place.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        frame(&ctx, &mut c, window());
        if entry(&ctx, "Error").is_some() {
            break;
        }
        assert!(std::time::Instant::now() < end, "the node has a result");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    for _ in 0..6 {
        frame(&ctx, &mut c, window());
    }

    let gpu = GpuHandles::none();
    let mut r = soft_render::SoftRenderer::new();
    let at = entry(&ctx, "Palette").expect("the palette button").rect;
    let button = |pressed: bool| egui::Event::PointerButton {
        pos: at.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut events = vec![
        vec![egui::Event::PointerMoved(at.center())],
        vec![button(true)],
        vec![button(false)],
    ];
    events.resize(12, Vec::new());
    let mut last = None;
    for events in events {
        let input = egui::RawInput { events, ..window() };
        let mut out = ctx.run_ui(input, |ui| c.ui(ui, &gpu));
        r.handle_delta(&mut out.textures_delta.clone());
        out.textures_delta.clear();
        last = Some(out);
    }
    let img = r.render(&ctx, &last.expect("a frame")).expect("renders");
    if let Ok(p) = std::env::var("TERRANE_PALETTE_SHOT") {
        img.save(&p).expect("png written");
    }
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
    // the strip of a palette has many colours, the same room of None has one
    let colours = |label: &str| {
        let row = entry(&ctx, label).expect("a row").rect;
        assert!(screen.contains_rect(row), "{label} is in the window");
        let y = row.center().y.round() as u32;
        let from = row.left() as u32 + 34;
        (from..from + 50)
            .map(|x| img.get_pixel(x, y).0)
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    };
    assert!(colours("Alpine dawn") > 15, "{}", colours("Alpine dawn"));
    assert_eq!(colours("None"), 1);
}
