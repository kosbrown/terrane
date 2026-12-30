//! "Export color image" (owner's request of 2026-12-24) in the real core with the real packs:
//! File > Export... and File > Export color image... open the sheet in both themes with Size and
//! Format; "Show relief" and "Show waves" are on at first and cannot be used, with the reason,
//! for a finished look;
//! Escape closes it; the script action writes the colour Output as a PNG of the asked
//! size. In a document without a colour Output the command says why and opens nothing.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use egui::{Context, Event, Key, Modifiers, RawInput};
use serde_json::Value;
use terrane_app_core::action::{Action, ExportArgs};
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::generate::{GenKind, GenSettings, starter};
use terrane_app_core::map_style::MapStyleKind;
use terrane_app_core::map_style::export::{ExportSettings, TITLE};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::registry::Registry;
use terrane_panel_sidebar::export_color::{EXPORT_BUTTON, RELIEF_LABEL, WAVES_LABEL};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::tokens::metrics;

/// Frames for a sheet to finish moving in.
const SETTLE_FRAMES: usize = 30;
/// The time between two frames: sheets animate on the input's clock.
const FRAME_SECONDS: f64 = 1.0 / 30.0;

fn step(ctx: &Context, c: &mut AppCore, mut raw: RawInput) {
    raw.time = Some(ctx.input(|i| i.time) + FRAME_SECONDS);
    frame(ctx, c, raw);
}

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// A core with an island document.
fn island_core(dir: &Path, ctx: &Context) -> AppCore {
    let reg = real_registry();
    let s = GenSettings {
        kind: GenKind::Island,
        ..GenSettings::default()
    };
    let (project, _) = starter(&s, &reg).expect("starter");
    let state = AppState::new(Arc::new(reg))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    let mut c = AppCore::new(panels(), HostInfo::default()).with_state(state);
    c.app_mut()
        .replace_document(Document::from_project(project, None));
    for _ in 0..SETTLE_FRAMES {
        step(ctx, &mut c, window());
    }
    dismiss_sheets(ctx, &mut c);
    c
}

/// Close the tutorial offer if a first start shows it.
fn dismiss_sheets(ctx: &Context, c: &mut AppCore) {
    for _ in 0..3 {
        key(ctx, c, Key::Escape);
    }
}

fn export_probe(c: &mut AppCore) -> Value {
    c.extensions()
        .get::<terrane_app_core::automation::probes::ScriptProbes>()
        .and_then(|p| p.get("export_color").cloned())
        .unwrap_or(Value::Null)
}

fn find(ctx: &Context, label: &str, role: HitRole) -> Option<HitEntry> {
    HitRegistry::frame(ctx)
        .entries()
        .iter()
        .rev()
        .find(|e| e.label == label && e.role == role)
        .cloned()
}

fn key(ctx: &Context, c: &mut AppCore, key: Key) {
    let mut raw: RawInput = window();
    raw.events = vec![Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    }];
    step(ctx, c, raw);
    step(ctx, c, window());
}

/// How long a test waits for the export (debug builds evaluate the island slowly).
const WAIT: std::time::Duration = std::time::Duration::from_secs(600);

fn wait_for(ctx: &Context, c: &mut AppCore, until: impl Fn(&Value) -> bool) -> Value {
    let start = std::time::Instant::now();
    while start.elapsed() < WAIT {
        step(ctx, c, window());
        let p = export_probe(c);
        if until(&p) {
            return p;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the export probe never matched: {}", export_probe(c));
}

#[test]
fn both_export_commands_open_the_sheet_in_both_themes() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island_core(d.path(), &ctx);
    for (action, theme) in [
        (Action::Export, "dark"),
        (Action::ExportColorImage, "light"),
    ] {
        if c.app().prefs.ui.theme != theme {
            c.app_mut().queue(Action::ToggleTheme);
        }
        c.app_mut().queue(action);
        let p = wait_for(&ctx, &mut c, |p| p["sheet"] == true);
        assert_eq!(p["size"], 2048, "{theme}");
        assert_eq!(p["format"], "png", "{theme}");
        assert_eq!(p["relief"], true, "{theme}: on at first");
        assert_eq!(p["waves"], true, "{theme}: on at first");
        for _ in 0..SETTLE_FRAMES {
            step(&ctx, &mut c, window());
        }
        assert!(find(&ctx, TITLE, HitRole::Sheet).is_some(), "{theme}");
        for (label, role) in [
            ("2048 px", HitRole::Segment),
            ("8192 px", HitRole::Segment),
            ("PNG", HitRole::Segment),
            ("EXR", HitRole::Segment),
            (RELIEF_LABEL, HitRole::Toggle),
            (WAVES_LABEL, HitRole::Toggle),
            (EXPORT_BUTTON, HitRole::Button),
            ("Cancel", HitRole::Button),
        ] {
            let e = find(&ctx, label, role).unwrap_or_else(|| panic!("{theme}: `{label}`"));
            assert!(
                e.rect.height() >= metrics::MIN_TARGET,
                "{theme}: `{label}` is {:?}",
                e.rect.size()
            );
        }
        key(&ctx, &mut c, Key::Escape);
        wait_for(&ctx, &mut c, |p| p["sheet"] == false);
    }
}

/// Click the control `label` of the sheet.
fn click(ctx: &Context, c: &mut AppCore, label: &str, role: HitRole) {
    let e = find(ctx, label, role).unwrap_or_else(|| panic!("`{label}` is not there"));
    let pos = e.rect.center();
    for events in [
        vec![Event::PointerMoved(pos)],
        vec![pointer(pos, true)],
        vec![pointer(pos, false)],
        vec![],
    ] {
        let mut raw = window();
        raw.events = events;
        step(ctx, c, raw);
    }
}

fn pointer(pos: egui::Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::default(),
    }
}

#[test]
fn the_relief_switch_is_on_and_says_why_it_is_not_available() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island_core(d.path(), &ctx);
    c.app_mut().queue(Action::ExportColorImage);
    let p = wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    assert_eq!(p["relief"], true);
    for _ in 0..SETTLE_FRAMES {
        step(&ctx, &mut c, window());
    }
    let switch = find(&ctx, RELIEF_LABEL, HitRole::Toggle).expect("the switch");
    assert_eq!(switch.selected, Some(true));
    click(&ctx, &mut c, RELIEF_LABEL, HitRole::Toggle);
    wait_for(&ctx, &mut c, |p| p["relief"] == false);
    key(&ctx, &mut c, Key::Escape);
    wait_for(&ctx, &mut c, |p| p["sheet"] == false);

    c.app_mut()
        .queue(Action::ApplyMapStyle(MapStyleKind::Natural));
    c.app_mut().queue(Action::ExportColorImage);
    let p = wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    assert_eq!(p["relief"], Value::Null);
}

#[test]
fn enter_on_a_switch_exports_with_the_choice_on_the_screen() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island_core(d.path(), &ctx);
    c.app_mut().queue(Action::ExportColorImage);
    wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    for _ in 0..SETTLE_FRAMES {
        step(&ctx, &mut c, window());
    }
    // a click gives the switch the focus of the keyboard only after Tab
    let focused = |ctx: &Context| {
        let id = ctx.memory(|m| m.focused());
        id.and_then(|id| ctx.read_response(id)).map(|r| r.rect)
    };
    let switch = find(&ctx, RELIEF_LABEL, HitRole::Toggle).expect("the switch");
    let on_switch = |ctx: &Context| focused(ctx).is_some_and(|r| switch.rect.contains(r.center()));
    for _ in 0..20 {
        if on_switch(&ctx) {
            break;
        }
        key(&ctx, &mut c, Key::Tab);
    }
    assert!(on_switch(&ctx), "Tab reaches the switch");
    key(&ctx, &mut c, Key::Space);
    assert_eq!(export_probe(&mut c)["relief"], false, "Space changes it");
    key(&ctx, &mut c, Key::Enter);
    let p = wait_for(&ctx, &mut c, |p| p["browsing"] == true);
    assert_eq!(p["sheet"], false);
    assert_eq!(p["relief"], false, "Enter does not");
}

#[test]
fn show_waves_keeps_its_choice_and_is_disabled_for_a_finished_look() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island_core(d.path(), &ctx);
    let toggle = |ctx: &Context| find(ctx, WAVES_LABEL, HitRole::Toggle).expect("Show waves");
    c.app_mut().queue(Action::ExportColorImage);
    wait_for(&ctx, &mut c, |p| p["sheet"] == true && p["waves"] == true);
    for _ in 0..SETTLE_FRAMES {
        step(&ctx, &mut c, window());
    }
    let e = toggle(&ctx);
    assert!(e.enabled);
    assert_eq!(e.selected, Some(true));
    click(&ctx, &mut c, WAVES_LABEL, HitRole::Toggle);
    assert_eq!(export_probe(&mut c)["waves"], false);

    // the old map has its own water: the switch is off and a click does nothing
    c.app_mut()
        .queue(Action::ApplyMapStyle(MapStyleKind::OldMap));
    wait_for(&ctx, &mut c, |p| p["sheet"] == true && p["waves"].is_null());
    step(&ctx, &mut c, window());
    let e = toggle(&ctx);
    assert!(!e.enabled);
    assert_eq!(e.selected, Some(false));
    click(&ctx, &mut c, WAVES_LABEL, HitRole::Toggle);
    assert!(export_probe(&mut c)["waves"].is_null());

    // the choice of the user is still there with a look that can have waves
    c.app_mut()
        .queue(Action::ApplyMapStyle(MapStyleKind::Natural));
    let p = wait_for(&ctx, &mut c, |p| !p["waves"].is_null());
    assert_eq!(p["waves"], false, "the choice stays");
    click(&ctx, &mut c, WAVES_LABEL, HitRole::Toggle);
    assert_eq!(export_probe(&mut c)["waves"], true);

    // an unavailable switch does not change a choice of "on" either
    c.app_mut()
        .queue(Action::ApplyMapStyle(MapStyleKind::InverseGrey));
    wait_for(&ctx, &mut c, |p| p["waves"].is_null());
    step(&ctx, &mut c, window());
    assert_eq!(toggle(&ctx).selected, Some(false));
    c.app_mut()
        .queue(Action::ApplyMapStyle(MapStyleKind::Natural));
    let p = wait_for(&ctx, &mut c, |p| !p["waves"].is_null());
    assert_eq!(p["waves"], true, "the choice stays");
}

#[test]
fn the_script_action_writes_the_colour_output_at_the_asked_size() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island_core(d.path(), &ctx);
    c.app_mut()
        .queue(Action::ApplyMapStyle(MapStyleKind::InverseGrey));
    let path = d.path().join("island");
    c.app_mut().queue(Action::ExportColorImageTo(ExportArgs {
        path: path.clone(),
        settings: ExportSettings {
            size_px: 64,
            ..ExportSettings::default()
        },
    }));
    let p = wait_for(&ctx, &mut c, |p| p["last"]["outcome"] != Value::Null);
    assert_eq!(p["last"]["outcome"], "saved", "{p}");
    assert_eq!(p["last"]["size_px"], serde_json::json!([64, 64]));
    assert_eq!(p["last"]["waves"], false, "a finished look has no waves");
    let file = path.with_extension("png");
    assert_eq!(p["last"]["path"], file.display().to_string());
    let bytes = std::fs::read(&file).expect("the image");
    assert_eq!(&bytes[1..4], b"PNG");
    // the map style has its own look: no second shade
    assert_eq!(p["last"]["relief"], false);
}

#[test]
fn the_script_action_paints_waves_unless_they_are_off() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island_core(d.path(), &ctx);
    c.app_mut()
        .queue(Action::ApplyMapStyle(MapStyleKind::Natural));
    let mut export = |name: &str, waves: bool| {
        let path = d.path().join(name);
        c.app_mut().queue(Action::ExportColorImageTo(ExportArgs {
            path: path.clone(),
            settings: ExportSettings {
                size_px: 64,
                waves,
                ..ExportSettings::default()
            },
        }));
        let p = wait_for(&ctx, &mut c, |p| {
            let last = &p["last"];
            last["outcome"] == "failed" || last["path"] == path.display().to_string()
        });
        assert_eq!(p["last"]["outcome"], "saved", "{p}");
        assert_eq!(p["last"]["waves"], waves, "{p}");
        std::fs::read(&path).expect("the image")
    };
    assert_ne!(export("waves.png", true), export("plain.png", false));
}

#[test]
fn without_a_colour_output_the_command_says_why() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island_core(d.path(), &ctx);
    let colour_out =
        terrane_app_core::map_style::colour_output(&c.app().doc.project.graph).expect("output");
    c.app_mut().queue(Action::DeleteNodes(vec![colour_out]));
    step(&ctx, &mut c, window());
    c.app_mut().queue(Action::ExportColorImage);
    for _ in 0..5 {
        step(&ctx, &mut c, window());
    }
    assert_eq!(export_probe(&mut c)["sheet"], false);
    assert!(find(&ctx, TITLE, HitRole::Sheet).is_none());
}
