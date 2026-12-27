//! Tier-A tests of the colour library on the real `AppCore` (headless egui, no wgpu): the UI
//! script `tests/ui/color_library.jsonl`, a pasted hex list, palettes from the file, and the
//! frame time while scrolling through every palette.

mod common;

use std::time::Instant;

use common::*;
use egui::{Context, Event, MouseWheelUnit, RawInput, pos2, vec2};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::core::AppCore;
use terrane_color::{Gradient, Palette, Rgba};
use terrane_ui_kit::hit::HitRegistry;

fn probe(c: &mut AppCore) -> serde_json::Value {
    c.extensions()
        .get::<ScriptProbes>()
        .and_then(|p| p.get("sidebar").cloned())
        .map(|v| v["colors"].clone())
        .unwrap_or(serde_json::Value::Null)
}

/// A core on the Colors tab with the library loaded.
fn colors_core(dir: &std::path::Path, ctx: &Context) -> AppCore {
    let mut c = core(dir, registry());
    c.app_mut().ui.sidebar_tab = "colors";
    for _ in 0..2000 {
        frame(ctx, &mut c, window());
        if probe(&mut c)["loaded"] == true && probe(&mut c)["total"].as_u64().unwrap_or(0) > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(probe(&mut c)["loaded"], true, "library loads");
    frame(ctx, &mut c, window());
    c
}

#[test]
fn the_color_library_script_passes() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    let script = repo_tests().join("ui").join("color_library.jsonl");
    let mut r = runner_file(&script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 40_000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
    assert_eq!(h.captures, 1);
    // the two user palettes are in the file
    c.app_mut().io().expect("io").wait_idle();
    for _ in 0..5 {
        frame(&ctx, &mut c, window());
        c.app_mut().io().expect("io").wait_idle();
    }
    let saved = terrane_panel_colors::store::load(&palette_dir(d.path())).expect("file");
    let ids: Vec<&str> = saved.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        ["user.pasted-colors", "user.picture-colours"],
        "{ids:?}"
    );
    assert_eq!(saved[0].gradient.len(), 4);
}

#[test]
fn a_pasted_hex_list_becomes_a_gradient() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = colors_core(d.path(), &ctx);
    let side = HitRegistry::frame(&ctx)
        .pane("sidebar")
        .expect("sidebar")
        .rect;
    let at = side.center();
    let mut raw = window();
    raw.events = vec![
        Event::PointerMoved(at),
        Event::Paste("#1f3a2b, #6b8f4e; #c8b98a\n#f2f0e8".into()),
    ];
    frame(&ctx, &mut c, raw);
    for _ in 0..3 {
        let mut raw = window();
        raw.events = vec![Event::PointerMoved(at)];
        frame(&ctx, &mut c, raw);
    }
    let pals = c.app().doc.palettes.palettes().to_vec();
    assert_eq!(pals.len(), 1);
    let p = &pals[0];
    assert_eq!(p.name, "Pasted colors");
    assert_eq!(p.gradient.len(), 4);
    assert_eq!(p.gradient.stops()[0].color.to_hex(), "#1f3a2b");
    assert_eq!(p.gradient.stops()[3].pos, 1.0);
    assert_eq!(p.swatches.len(), 4);
    assert_eq!(c.app().history.undo_label(), Some("Paste palette"));
    let pr = probe(&mut c);
    assert_eq!(pr["selected"], "user.pasted-colors");
    assert_eq!(pr["user"], 1);
    // nothing was pasted into the graph
    assert_eq!(c.app().doc.project.graph.nodes.len(), 0);
    // text that is not a list of colours makes no palette
    let mut raw = window();
    raw.events = vec![Event::PointerMoved(at), Event::Paste("alpine".into())];
    frame(&ctx, &mut c, raw);
    frame(&ctx, &mut c, window());
    assert_eq!(c.app().doc.palettes.len(), 1);
    // undo removes it
    c.app_mut().queue(terrane_app_core::action::Action::Undo);
    frame(&ctx, &mut c, window());
    frame(&ctx, &mut c, window());
    assert!(c.app().doc.palettes.is_empty());
}

#[test]
fn palettes_from_the_file_are_listed_first() {
    let d = tempfile::tempdir().unwrap();
    let p = Palette::new(
        "user.saved",
        "Saved earlier",
        Gradient::two(Rgba::from_u32_rgb(0x203040), Rgba::WHITE),
    );
    terrane_panel_colors::store::save(&palette_dir(d.path()), &[p]).unwrap();
    let ctx = Context::default();
    let mut c = colors_core(d.path(), &ctx);
    for _ in 0..200 {
        frame(&ctx, &mut c, window());
        if probe(&mut c)["user"] == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let pr = probe(&mut c);
    assert_eq!(pr["user"], 1);
    let reg = HitRegistry::frame(&ctx);
    let row = reg.by_label("Saved earlier").expect("first row");
    let list_top = reg.by_label("Palette count").expect("count").rect.bottom();
    assert!(row.rect.top() >= list_top && row.rect.top() < list_top + 60.0);
}

/// Scroll from the top to the bottom of the 2,534 palettes with the mouse wheel and time every
/// frame of the whole window (all panels, tessellation included). The budget is a 60 Hz frame
/// in a release build; a debug build only reports.
#[test]
fn scrolling_every_palette_stays_under_the_frame_budget() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = colors_core(d.path(), &ctx);
    let side = HitRegistry::frame(&ctx)
        .pane("sidebar")
        .expect("sidebar")
        .rect;
    let at = pos2(side.center().x, side.top() + side.height() * 0.5);
    let total = probe(&mut c)["total"].as_u64().unwrap();
    assert!(total >= 2520, "{total}");
    let gpu = terrane_app_core::ctx::GpuHandles::none();
    let mut times = Vec::new();
    let mut frames = 0;
    let mut last_scroll = -1.0;
    let mut time = ctx.input(|i| i.time) + 1.0;
    loop {
        frames += 1;
        time += 1.0 / 60.0;
        let raw = RawInput {
            time: Some(time),
            events: vec![
                Event::PointerMoved(at),
                Event::MouseWheel {
                    unit: MouseWheelUnit::Point,
                    delta: vec2(0.0, -600.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: Default::default(),
                },
            ],
            ..window()
        };
        let t0 = Instant::now();
        let mut out = ctx.run_ui(raw, |ui| c.ui(ui, &gpu));
        out.textures_delta.clear();
        let prims = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        drop(prims);
        let s = probe(&mut c)["scroll"].as_f64().unwrap_or(0.0);
        if (s - last_scroll).abs() < 0.5 && frames > 30 {
            break;
        }
        last_scroll = s;
        assert!(frames < 5000, "the list does not reach its end");
        let drawn = probe(&mut c)["drawn"].as_u64().unwrap_or(0);
        assert!(drawn < 60, "only visible rows are drawn: {drawn}");
    }
    let end = last_scroll;
    // reached the end: about 2,534 rows of 44 points
    assert!(
        end > (total as f64 - 40.0) * 44.0 - 1000.0,
        "scrolled to {end}"
    );
    let reg = HitRegistry::frame(&ctx);
    assert!(
        reg.entries().iter().any(|e| e
            .value
            .as_deref()
            .is_some_and(|v| v.starts_with("gen.autumn-woods"))),
        "last rows shown"
    );
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let mean = times.iter().sum::<f64>() / n as f64;
    let p95 = times[(n * 95 / 100).min(n - 1)];
    let max = times[n - 1];
    eprintln!(
        "scroll {n} frames over {total} palettes: mean {mean:.2} ms, p95 {p95:.2} ms, max {max:.2} ms ({})",
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
    if !cfg!(debug_assertions) {
        assert!(p95 < 16.7, "p95 {p95:.2} ms");
        assert!(mean < 8.0, "mean {mean:.2} ms");
    }
}

/// Browse... asks through the shared file question of the app: the sheet waits behind it, comes
/// back with the chosen picture read, and stays after a cancel.
#[test]
fn browse_goes_through_the_shared_file_question() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = colors_core(d.path(), &ctx);
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let script = format!(
        r#"{{"click": {{"label": "New from image...", "role": "button"}}}}
{{"wait": {{"until": {{"label": "New from Image", "role": "sheet"}}}}, "timeout": 5}}
{{"click": {{"label": "Image file", "role": "text_field"}}}}
{{"type": "{}/none.png"}}
{{"click": {{"label": "Browse...", "role": "button"}}}}
{{"wait": {{"until": {{"label": "bands.png", "role": "row"}}}}, "timeout": 5}}
{{"wait": {{"frames": 2}}}}
{{"assert": {{"not": {{"label": "New from Image", "role": "sheet"}}}}}}
{{"click": {{"label": "Cancel", "role": "button"}}}}
{{"wait": {{"until": {{"label": "New from Image", "role": "sheet"}}}}, "timeout": 5}}
{{"assert": {{"state": "/panels/sidebar/colors/image_colors", "eq": null}}}}
{{"click": {{"label": "Browse...", "role": "button"}}}}
{{"wait": {{"until": {{"label": "bands.png", "role": "row"}}}}, "timeout": 5}}
{{"click": {{"label": "bands.png", "role": "row"}}}}
{{"click": {{"label": "Open", "role": "button"}}}}
{{"wait": {{"until": {{"state": "/panels/sidebar/colors/image_colors", "ge": 3}}}}, "timeout": 20}}
{{"assert": {{"label": "New from Image", "role": "sheet"}}}}
"#,
        fixtures.display()
    );
    let mut r = runner(&script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 40_000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}
