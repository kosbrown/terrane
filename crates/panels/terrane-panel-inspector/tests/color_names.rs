//! The list "Colors" of the Node tab: it names the colors of the picture that Show selects, and
//! a node without a named color has no list. The pictures are drawn with the CPU renderer.
//!
//! Set `TERRANE_COLORS_SHOT=<folder>` to keep the pictures (light and dark).

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use common::*;
use egui::Context;
use egui_kittest::TestRenderer;
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::GpuHandles;
use terrane_core::graph::NodeId;
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_panel_inspector::color_names::TITLE;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::Theme;

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// Adds a node with one setting and selects it.
fn select(c: &mut AppCore, type_id: &str, show: Option<&str>, mut frame: impl FnMut(&mut AppCore)) {
    let id = NodeId(c.app().doc.project.graph.next_id);
    c.app_mut().queue(Action::Select(vec![]));
    c.app_mut().queue(Action::InsertNode {
        type_id: type_id.into(),
        pos: Some([0.0, 0.0]),
    });
    frame(c);
    if let Some(show) = show {
        let graph = &mut c.app_mut().doc.project.graph;
        let node = graph.nodes.get_mut(&id).expect("the new node");
        node.params.set("show", ParamValue::Enum(show.into()));
    }
    c.app_mut().queue(Action::Select(vec![id]));
    for _ in 0..6 {
        frame(c);
    }
}

/// The hit entry of the heading of the list.
fn heading(ctx: &Context) -> Option<HitEntry> {
    let hits = HitRegistry::frame(ctx);
    let is_heading = |e: &HitEntry| e.label == TITLE && e.role == HitRole::Disclosure;
    hits.entries().iter().find(|e| is_heading(e)).cloned()
}

#[test]
fn the_list_follows_show_and_is_absent_without_names() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let select = |c: &mut AppCore, t: &str, show: Option<&str>| {
        select(c, t, show, |c| frame(&ctx, c, window()));
    };
    let map = "resources.resource_map";
    select(&mut c, map, None);
    assert_eq!(probe(&mut c)["colors"], json!(["Little", "Much"]));
    select(&mut c, map, Some("water"));
    assert_eq!(probe(&mut c)["colors"], json!(["Little", "Much", "Spring"]));
    assert!(heading(&ctx).is_some() && entry(&ctx, "Spring").is_some());
    let much = entry(&ctx, "Much").expect("a color");
    assert_eq!(much.value.as_deref(), Some("#0c54be"));
    select(&mut c, "resources.mineral_deposits", None);
    assert_eq!(probe(&mut c)["colors"].as_array().map(Vec::len), Some(11));
    for t in ["resources.natural_ways", "basic.noise"] {
        select(&mut c, t, None);
        assert!(probe(&mut c)["colors"].is_null(), "{t}");
        assert!(heading(&ctx).is_none(), "{t}");
    }
}

#[test]
fn the_squares_have_their_colors_in_both_themes() {
    for (theme, name) in [(Theme::light(), "light"), (Theme::dark(), "dark")] {
        for (node, show, least) in [
            ("resources.mineral_deposits", None, 11),
            ("resources.resource_map", Some("metals"), 7),
            ("resources.settlements", None, 2),
        ] {
            let d = tempfile::tempdir().expect("tmp");
            let ctx = Context::default();
            let mut c = core(d.path(), real_registry());
            let gpu = GpuHandles::none();
            let mut r = soft_render::SoftRenderer::new();
            let mut last = None;
            // high enough for all settings of the node
            let size = egui::vec2(1600.0, 2200.0);
            let mut draw = |c: &mut AppCore| {
                theme.apply(&ctx);
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..window()
                };
                let mut out = ctx.run_ui(input, |ui| c.ui(ui, &gpu));
                r.handle_delta(&mut out.textures_delta.clone());
                out.textures_delta.clear();
                last = Some(out);
            };
            draw(&mut c);
            select(&mut c, node, show, &mut draw);
            let img = r.render(&ctx, &last.expect("a frame")).expect("renders");
            if let Ok(dir) = std::env::var("TERRANE_COLORS_SHOT") {
                let file = format!("{}-{name}.png", node.replace('.', "-"));
                img.save(std::path::Path::new(&dir).join(file))
                    .expect("png written");
            }
            let mut seen = 0;
            for e in inspector_entries(&ctx) {
                let Some(hex) = e.value.as_deref().and_then(|v| v.strip_prefix('#')) else {
                    continue;
                };
                let Ok(want) = u32::from_str_radix(hex, 16) else {
                    continue;
                };
                let at = e.rect.left_center() + egui::vec2(6.0, 0.0);
                let got = img.get_pixel(at.x as u32, at.y as u32).0;
                let want = [(want >> 16) as u8, (want >> 8) as u8, want as u8];
                assert_eq!(got[..3], want, "{node} {} {name}", e.label);
                seen += 1;
            }
            assert!(seen >= least, "{node} {name}: {seen}");
        }
    }
}
