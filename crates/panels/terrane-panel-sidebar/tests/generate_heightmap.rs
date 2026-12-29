//! "Generate heightmap" (M4 guide) in the real core with the real packs: the Welcome sheet and
//! the Import heightmap browser offer it; its sheet is reachable with Tab, Escape cancels it,
//! and Generate makes a new document with the chosen kind and seed, its last node selected.
//! The kind grid (docs/dev/gen-kinds/design.md, section 6): eleven tiles in order, their
//! pictures made once, the map kinds' 2:1 world. Set `TERRANE_A6_SHOTS=<folder>` to keep the
//! pictures of the sheet (`generate-kinds-dark.png`, `generate-kinds-light.png`).

mod common;

#[path = "../../../terrane-ui-kit/tests/common/soft_render.rs"]
mod soft_render;

use std::path::Path;
use std::sync::Arc;

use common::*;
use egui::{Context, Event, Key, Modifiers, RawInput};
use egui_kittest::TestRenderer;
use serde_json::Value;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::generate::{GenKind, generated_for_selection, next_seed};
use terrane_app_core::state::AppState;
use terrane_core::registry::Registry;
use terrane_panel_sidebar::generate_flow::{ASPECT_NOTE, GENERATE_BUTTON, NEW_SEED, TITLE};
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

/// Help > Welcome, and frames until the sheet is up.
fn welcome_up(ctx: &Context, c: &mut AppCore) {
    c.app_mut().queue(Action::Welcome);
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
            find(&ctx, kind.label(), HitRole::Thumbnail).is_some(),
            "{kind:?}"
        );
    }
    // the thumbnail is computed off the UI thread
    wait_for(&ctx, &mut c, |p| p["thumb"] == "ready");
    click(&ctx, &mut c, "Mountains", HitRole::Thumbnail);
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

/// The sheet's kind tiles of the last frame, in the order they are drawn.
fn kind_tiles(ctx: &Context) -> Vec<HitEntry> {
    let labels: Vec<&str> = GenKind::ALL.iter().map(|k| k.label()).collect();
    HitRegistry::frame(ctx)
        .entries()
        .iter()
        .filter(|e| e.role == HitRole::Thumbnail && labels.contains(&e.label.as_str()))
        .cloned()
        .collect()
}

/// A core with the sheet open for a new document.
fn sheet_open(ctx: &Context, dir: &Path) -> AppCore {
    let mut c = real_core(dir);
    welcome_up(ctx, &mut c);
    key(ctx, &mut c, Key::Escape);
    c.app_mut().queue(Action::Generate);
    wait_for(ctx, &mut c, |p| p["sheet"] == true);
    for _ in 0..SETTLE_FRAMES {
        step(ctx, &mut c, window());
    }
    c
}

#[test]
fn picking_a_tile_selects_its_kind() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = sheet_open(&ctx, d.path());
    click(&ctx, &mut c, "Atoll", HitRole::Thumbnail);
    assert_eq!(generate_probe(&mut c)["kind"], "atoll");
    let selected: Vec<String> = kind_tiles(&ctx)
        .into_iter()
        .filter(|e| e.selected == Some(true))
        .map(|e| e.label)
        .collect();
    assert_eq!(selected, ["Atoll"]);
    // the focus moved to the tile: Tab on to Continent's tile is not needed; Space on a focused
    // tile picks it like a click
    for _ in 0..40 {
        key(&ctx, &mut c, Key::Tab);
        if find(&ctx, "Continent", HitRole::Thumbnail).is_some_and(|e| e.focused) {
            break;
        }
    }
    key(&ctx, &mut c, Key::Space);
    assert_eq!(generate_probe(&mut c)["kind"], "continent");
    // Enter still generates
    click(&ctx, &mut c, GENERATE_BUTTON, HitRole::Button);
    let p = wait_for(&ctx, &mut c, |p| p["last"]["outcome"] == "new");
    assert_eq!(p["last"]["kind"], "continent");
}

#[test]
fn picking_equirectangular_makes_the_world_two_to_one() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = sheet_open(&ctx, d.path());
    click(&ctx, &mut c, "Equirectangular", HitRole::Thumbnail);
    let p = generate_probe(&mut c);
    assert_eq!(p["kind"], "equirectangular");
    assert_eq!(p["size"], serde_json::json!([8192.0, 4096.0]));
    assert_eq!(p["aspect_note"], false);
    assert!(find(&ctx, ASPECT_NOTE, HitRole::Label).is_none());
    // another depth: the note shows (a caption, not an alert)
    click(&ctx, &mut c, "Increase Depth", HitRole::Button);
    let p = generate_probe(&mut c);
    assert_eq!(p["size"][1], 4352.0);
    assert_eq!(p["aspect_note"], true);
    // another kind keeps the size and drops the note
    click(&ctx, &mut c, "Hills", HitRole::Thumbnail);
    let p = generate_probe(&mut c);
    assert_eq!(p["size"], serde_json::json!([8192.0, 4352.0]));
    assert_eq!(p["aspect_note"], false);
    // World map makes it 2:1 again
    click(&ctx, &mut c, "World map", HitRole::Thumbnail);
    assert_eq!(
        generate_probe(&mut c)["size"],
        serde_json::json!([8192.0, 4096.0])
    );
}

/// A kind whose nodes are not all installed (here Equirectangular without the Sphere Noise
/// node) shows greyed in the grid and a click does not pick it; the other kinds stay usable.
#[test]
fn a_kind_without_its_nodes_is_greyed_and_cannot_be_picked() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let full = real_registry();
    let mut reg = Registry::new();
    for n in full.iter() {
        if n.spec().type_id != "form3d.sphere_noise" {
            reg.try_add(n.clone()).expect("node");
        }
    }
    let state = AppState::new(Arc::new(reg))
        .with_config_dir(Some(d.path().join("config")))
        .with_autosave_dir(d.path().join("autosave"));
    let mut c = AppCore::new(panels(), HostInfo::default()).with_state(state);
    welcome_up(&ctx, &mut c);
    key(&ctx, &mut c, Key::Escape);
    c.app_mut().queue(Action::Generate);
    wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    for _ in 0..SETTLE_FRAMES {
        step(&ctx, &mut c, window());
    }
    let tiles = kind_tiles(&ctx);
    assert_eq!(tiles.len(), GenKind::ALL.len(), "the tile shows, greyed");
    let disabled: Vec<&str> = tiles
        .iter()
        .filter(|e| !e.enabled)
        .map(|e| e.label.as_str())
        .collect();
    assert_eq!(disabled, ["Equirectangular"]);
    click(&ctx, &mut c, "Equirectangular", HitRole::Thumbnail);
    assert_eq!(generate_probe(&mut c)["kind"], "hills");
    click(&ctx, &mut c, "World map", HitRole::Thumbnail);
    assert_eq!(generate_probe(&mut c)["kind"], "world");
}

/// One frame whose texture changes go to `r`; the frame's output.
fn render_step(
    ctx: &Context,
    c: &mut AppCore,
    r: &mut soft_render::SoftRenderer,
) -> egui::FullOutput {
    let gpu = terrane_app_core::ctx::GpuHandles::none();
    let mut raw = window();
    raw.time = Some(ctx.input(|i| i.time) + FRAME_SECONDS);
    let mut out = ctx.run_ui(raw, |ui| c.ui(ui, &gpu));
    r.handle_delta(&mut out.textures_delta.clone());
    out.textures_delta.clear();
    out
}

#[test]
fn the_kind_grid_shows_eleven_tiles_in_order_and_their_pictures_arrive_once() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut r = soft_render::SoftRenderer::new();
    let mut c = real_core(d.path());
    let mut out = render_step(&ctx, &mut c, &mut r);
    c.app_mut().queue(Action::Generate);
    // eleven chains, two of them with Global nodes, one after the other on a worker
    let start = std::time::Instant::now();
    while start.elapsed() < std::time::Duration::from_secs(600) {
        out = render_step(&ctx, &mut c, &mut r);
        if generate_probe(&mut c)["tiles"] == GenKind::ALL.len() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let p = generate_probe(&mut c);
    assert_eq!(p["tiles"], GenKind::ALL.len(), "{p}");
    for theme in ["dark", "light"] {
        if c.app().prefs.ui.theme != theme {
            c.app_mut().queue(Action::ToggleTheme);
        }
        for _ in 0..SETTLE_FRAMES {
            out = render_step(&ctx, &mut c, &mut r);
        }
        let tiles = kind_tiles(&ctx);
        let labels: Vec<&str> = tiles.iter().map(|e| e.label.as_str()).collect();
        let want: Vec<&str> = GenKind::ALL.iter().map(|k| k.label()).collect();
        assert_eq!(labels, want, "{theme}");
        // reading order: left to right, then top to bottom
        for pair in tiles.windows(2) {
            let (a, b) = (pair[0].rect, pair[1].rect);
            assert!(
                b.top() > a.top() + 1.0
                    || (b.left() > a.right() && (b.top() - a.top()).abs() < 1.0),
                "{theme}: {} then {}",
                pair[0].label,
                pair[1].label
            );
        }
        let reg = HitRegistry::frame(&ctx);
        let small = reg.undersized_targets();
        assert!(small.is_empty(), "{theme}: {small:?}");
        // every caption fits its tile on one line
        for kind in GenKind::ALL {
            let width = ctx.fonts_mut(|f| {
                f.layout_no_wrap(
                    kind.label().to_string(),
                    terrane_ui_kit::fonts::TextRole::Caption.font(),
                    egui::Color32::WHITE,
                )
                .size()
                .x
            });
            let tile = tiles
                .iter()
                .find(|e| e.label == kind.label())
                .expect("tile");
            assert!(
                width <= tile.rect.width(),
                "{theme}: `{}` is {width} wide",
                kind.label()
            );
        }
        let img = r.render(&ctx, &out).expect("renders");
        if let Ok(dir) = std::env::var("TERRANE_A6_SHOTS") {
            let path = Path::new(&dir).join(format!("generate-kinds-{theme}.png"));
            img.save(&path).expect("png written");
        }
    }
    // closing and opening the sheet again starts no new picture jobs
    key(&ctx, &mut c, Key::Escape);
    wait_for(&ctx, &mut c, |p| p["sheet"] == false);
    c.app_mut().queue(Action::Generate);
    let p = wait_for(&ctx, &mut c, |p| p["sheet"] == true);
    assert_eq!(p["tiles"], GenKind::ALL.len());
}
