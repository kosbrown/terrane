//! "Generate heightmap" (M4 guide) in the real core with the real packs: the Welcome sheet and
//! the Import heightmap browser offer it; its sheet is reachable with Tab, Escape cancels it,
//! and Generate makes a new document with the chosen kind and seed, its last node selected.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use egui::{Context, Event, Key, Modifiers, RawInput};
use serde_json::Value;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::generate::{GenKind, generated_for_selection, next_seed};
use terrane_app_core::state::AppState;
use terrane_core::registry::Registry;
use terrane_panel_sidebar::generate_flow::{GENERATE_BUTTON, NEW_SEED, TITLE};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::tokens::metrics;

/// Frames for a sheet to finish moving in.
const SETTLE_FRAMES: usize = 30;
/// The time between two frames: sheets animate on the input's clock.
const FRAME_SECONDS: f64 = 1.0 / 30.0;

/// One frame, a frame later on the input's clock than the one before.
fn step(ctx: &Context, c: &mut AppCore, mut raw: RawInput) {
    raw.time = Some(ctx.input(|i| i.time) + FRAME_SECONDS);
    frame(ctx, c, raw);
}

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

fn real_core(dir: &Path) -> AppCore {
    let state = AppState::new(Arc::new(real_registry()))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    AppCore::new(panels(), HostInfo::default()).with_state(state)
}

fn generate_probe(c: &mut AppCore) -> Value {
    c.extensions()
        .get::<terrane_app_core::automation::probes::ScriptProbes>()
        .and_then(|p| p.get("generate").cloned())
        .unwrap_or(Value::Null)
}

/// The last entry labelled `label` with `role` of the last frame.
fn find(ctx: &Context, label: &str, role: HitRole) -> Option<HitEntry> {
    HitRegistry::frame(ctx)
        .entries()
        .iter()
        .rev()
        .find(|e| e.label == label && e.role == role)
        .cloned()
}

fn click(ctx: &Context, c: &mut AppCore, label: &str, role: HitRole) {
    let e = find(ctx, label, role).unwrap_or_else(|| panic!("no {role:?} `{label}`"));
    let at = e.center();
    for pressed in [true, false] {
        let mut raw = window();
        raw.events = vec![
            Event::PointerMoved(at),
            Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            },
        ];
        step(ctx, c, raw);
    }
    step(ctx, c, window());
    step(ctx, c, window());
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

/// Frames until the Welcome sheet is up.
fn welcome_up(ctx: &Context, c: &mut AppCore) {
    for _ in 0..50 {
        step(ctx, c, window());
        if find(ctx, "Welcome to Terrane", HitRole::Sheet).is_some() {
            // the sheet moves in: wait until its buttons stand still
            for _ in 0..SETTLE_FRAMES {
                step(ctx, c, window());
            }
            return;
        }
    }
    panic!("no Welcome sheet");
}

/// Frames until `until` holds for the generate probe.
fn wait_for(ctx: &Context, c: &mut AppCore, until: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..2000 {
        step(ctx, c, window());
        let p = generate_probe(c);
        if until(&p) {
            return p;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("the generate probe never matched: {}", generate_probe(c));
}

#[test]
fn the_welcome_sheet_opens_the_sheet_and_generate_makes_a_new_document() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = real_core(d.path());
    welcome_up(&ctx, &mut c);
    let b = find(&ctx, TITLE, HitRole::Button).expect("Generate heightmap on the Welcome sheet");
    assert!(b.rect.width() >= metrics::MIN_TARGET && b.rect.height() >= metrics::MIN_TARGET);
    click(&ctx, &mut c, TITLE, HitRole::Button);
    let p = wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    assert_eq!(p["target"], "new");
    assert_eq!(p["kind"], "hills");
    assert_eq!(p["size"], serde_json::json!([8192.0, 8192.0]));
    assert_eq!(p["high"], 800.0);
    assert!(find(&ctx, TITLE, HitRole::Sheet).is_some());
    for kind in GenKind::ALL {
        assert!(
            find(&ctx, kind.label(), HitRole::Segment).is_some(),
            "{kind:?}"
        );
    }
    // the thumbnail is computed off the UI thread
    wait_for(&ctx, &mut c, |p| p["thumb"] == "ready");
    click(&ctx, &mut c, "Mountains", HitRole::Segment);
    click(&ctx, &mut c, NEW_SEED, HitRole::Button);
    let p = generate_probe(&mut c);
    assert_eq!(
        (p["kind"].clone(), p["seed"].clone()),
        ("mountains".into(), next_seed(1).into())
    );
    click(&ctx, &mut c, GENERATE_BUTTON, HitRole::Button);
    let p = wait_for(&ctx, &mut c, |p| p["last"]["outcome"] == "new");
    assert_eq!(p["sheet"], false);
    let record = generated_for_selection(&c.app().doc.project, &[]).expect("a generated document");
    assert_eq!(
        (record.kind, record.seed),
        (GenKind::Mountains, next_seed(1))
    );
    assert_eq!(
        c.app().doc.project.graph.nodes.len(),
        5,
        "2 chain nodes, Palette Map, 2 Outputs"
    );
    let selected: Vec<_> = c.app().selection.nodes().iter().copied().collect();
    assert_eq!(selected, [*record.nodes.last().expect("end")]);
    assert!(
        !c.app().history.can_undo(),
        "a new document starts its own history"
    );
}

#[test]
fn tab_reaches_every_control_of_the_sheet_and_escape_cancels() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = real_core(d.path());
    welcome_up(&ctx, &mut c);
    key(&ctx, &mut c, Key::Escape);
    c.app_mut().queue(Action::Generate);
    wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    let want = [
        "Hills",
        "Width",
        "Depth",
        "High",
        "Seed",
        NEW_SEED,
        "Cancel",
        GENERATE_BUTTON,
    ];
    let mut reached = std::collections::BTreeSet::new();
    for _ in 0..80 {
        key(&ctx, &mut c, Key::Tab);
        for e in HitRegistry::frame(&ctx)
            .entries()
            .iter()
            .filter(|e| e.focused)
        {
            reached.insert(e.label.clone());
        }
        if want.iter().all(|w| reached.contains(*w)) {
            break;
        }
    }
    for w in want {
        assert!(reached.contains(w), "Tab reached {reached:?}, not `{w}`");
    }
    key(&ctx, &mut c, Key::Escape);
    let p = wait_for(&ctx, &mut c, |p| p["sheet"] == false);
    assert_eq!(p["last"]["outcome"], "cancelled");
    assert!(
        c.app().doc.project.graph.nodes.is_empty(),
        "nothing changed"
    );
}

#[test]
fn the_sheet_opens_with_the_focus_on_generate() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = real_core(d.path());
    welcome_up(&ctx, &mut c);
    click(&ctx, &mut c, TITLE, HitRole::Button);
    wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    for _ in 0..SETTLE_FRAMES {
        step(&ctx, &mut c, window());
    }
    let focused: Vec<String> = HitRegistry::frame(&ctx)
        .entries()
        .iter()
        .filter(|e| e.focused)
        .map(|e| e.label.clone())
        .collect();
    assert_eq!(focused, [GENERATE_BUTTON], "Space and Enter both generate");
}

#[test]
fn the_import_browser_offers_generate_heightmap() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = real_core(d.path());
    welcome_up(&ctx, &mut c);
    key(&ctx, &mut c, Key::Escape);
    c.app_mut().queue(Action::Import);
    for _ in 0..20 {
        step(&ctx, &mut c, window());
    }
    assert!(
        find(&ctx, "Import heightmap", HitRole::Sheet).is_some(),
        "the browser is open"
    );
    click(&ctx, &mut c, TITLE, HitRole::Button);
    let p = wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    assert_eq!(p["target"], "new");
    assert!(
        find(&ctx, "Import heightmap", HitRole::Sheet).is_none(),
        "the browser closed"
    );
}
