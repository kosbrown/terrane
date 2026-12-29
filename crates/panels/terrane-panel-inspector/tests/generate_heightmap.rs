//! "Generate heightmap" in the inspector (M4 guide): an Import node without a file shows an
//! empty state with "Choose file..." and "Generate heightmap" in both themes, at least the
//! minimum target, reachable with Tab; "Generate heightmap" asks the generate controller to
//! replace that node, "Choose file..." opens the node's file browser. A node of a generated
//! chain shows "Generated heightmap": "New seed" is one undo step, "Save as heightmap..." goes
//! to the generate controller, and the Refine chips work after the chain.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use egui::{Context, Event, Key, Modifiers, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::engine_bridge::EngineBridge;
use terrane_app_core::generate::{
    GENERATE_PANEL, GenKind, GenSettings, GenTarget, GenerateRequest, RESEED_LABEL, SAVE_AS_LABEL,
    TITLE, generated_for_selection, next_seed, starter,
};
use terrane_app_core::import::output_node;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_inspector::generated_section::{CHOOSE_FILE, GENERATED_TITLE, NO_FILE_LINE};
use terrane_ui_kit::hit::HitRole;
use terrane_ui_kit::tokens::metrics;

/// Frames for a new document's inspector to settle its layout.
const SETTLE_FRAMES: usize = 8;

/// Stands in for the sidebar's generate controller: it only keeps the panel id registered, so
/// actions for it are delivered to its inbox (the test reads the inbox).
struct GenerateInbox;

impl Panel for GenerateInbox {
    fn id(&self) -> PanelId {
        GENERATE_PANEL
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}
}

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// A core with the inspector, the generate inbox and `project`, with `select` selected.
fn core_with(dir: &Path, ctx: &Context, project: Project, select: NodeId) -> AppCore {
    let state = AppState::new(Arc::new(real_registry()))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    let mut all = panels();
    all.push(Box::new(GenerateInbox));
    let mut c = AppCore::new(all, HostInfo::default()).with_state(state);
    c.app_mut()
        .replace_document(Document::from_project(project, None));
    c.app_mut().queue(Action::Select(vec![select]));
    // the side panels take a few frames to reach their width
    for _ in 0..SETTLE_FRAMES {
        frame(ctx, &mut c, window());
    }
    c
}

/// An Import node without a file, wired to a height Output.
fn empty_import() -> (Project, NodeId) {
    let mut p = Project::new("empty import");
    let import = p.graph.add_node(NodeDoc::new("import.import"));
    let out = p
        .graph
        .add_node(output_node("height", "height", [304.0, 0.0]));
    p.graph
        .connect(Edge {
            from: PortRef::new(import, "height"),
            to: PortRef::new(out, "height"),
            slot: 0,
        })
        .expect("wire");
    (p, import)
}

fn labels(ctx: &Context) -> Vec<String> {
    inspector_entries(ctx)
        .into_iter()
        .map(|e| e.label)
        .collect()
}

fn click_button(ctx: &Context, c: &mut AppCore, label: &str) {
    let find = || {
        inspector_entries(ctx)
            .into_iter()
            .find(|e| e.label == label && e.role == HitRole::Button)
            .unwrap_or_else(|| panic!("no button `{label}` in {:?}", labels(ctx)))
            .center()
    };
    // a preview result can move the button until the press: the pointer follows it, as a user does
    let mut at = find();
    loop {
        let mut raw = window();
        raw.events = vec![Event::PointerMoved(at)];
        frame(ctx, c, raw);
        let now = find();
        if now == at {
            break;
        }
        at = now;
    }
    press_here(ctx, c, at, egui::PointerButton::Primary);
    frame(ctx, c, window());
    frame(ctx, c, window());
}

#[test]
fn an_import_node_without_a_file_offers_choose_file_and_generate_in_both_themes() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (p, import) = empty_import();
    let mut c = core_with(d.path(), &ctx, p, import);
    for theme in ["dark", "light"] {
        if c.app().prefs.ui.theme != theme {
            c.app_mut().queue(Action::ToggleTheme);
            frame(&ctx, &mut c, window());
            frame(&ctx, &mut c, window());
        }
        let p = probe(&mut c);
        assert_eq!(p["import_empty"], true, "{theme}");
        assert!(
            p["import_settings"].is_null(),
            "{theme}: no settings without a file"
        );
        let found = labels(&ctx);
        for l in [NO_FILE_LINE, CHOOSE_FILE, TITLE] {
            assert!(found.iter().any(|f| f == l), "{theme}: `{l}` in {found:?}");
        }
        for e in inspector_entries(&ctx).into_iter().filter(|e| {
            e.role == HitRole::Button && [CHOOSE_FILE, TITLE].contains(&e.label.as_str())
        }) {
            assert!(
                e.rect.width() >= metrics::MIN_TARGET && e.rect.height() >= metrics::MIN_TARGET,
                "{theme}: `{}` is {:?}",
                e.label,
                e.rect.size()
            );
        }
    }
}

#[test]
fn generate_asks_the_controller_to_replace_the_import_node() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (p, import) = empty_import();
    let mut c = core_with(d.path(), &ctx, p, import);
    click_button(&ctx, &mut c, TITLE);
    let inbox = c.app_mut().take_panel_actions(GENERATE_PANEL);
    assert_eq!(inbox.len(), 1);
    let req = inbox
        .into_iter()
        .next()
        .and_then(|a| a.into_any().downcast::<GenerateRequest>().ok())
        .expect("a GenerateRequest");
    assert_eq!(req.target, GenTarget::ReplaceImport(import));
    assert_eq!(c.app().history.len(), 0, "the sheet edits, not the button");
}

#[test]
fn choose_file_opens_the_file_browser_of_the_node() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (p, import) = empty_import();
    let mut c = core_with(d.path(), &ctx, p, import);
    click_button(&ctx, &mut c, CHOOSE_FILE);
    frame(&ctx, &mut c, window());
    assert!(
        entry(&ctx, "Choose file").is_some_and(|e| e.role == HitRole::Sheet),
        "the browser is open"
    );
}

/// The preview ends while the user clicks: its notice then comes above the button, and the
/// click must not be lost or go to another button.
#[test]
fn a_result_that_comes_during_a_click_does_not_take_the_click() {
    let d = tempfile::tempdir().expect("tmp");
    // the result comes before the press and before the release
    for when in [true, false] {
        let ctx = Context::default();
        let (mut p, import) = empty_import();
        let land = p.graph.add_node(NodeDoc::new("landform.landform"));
        let mut c = core_with(d.path(), &ctx, p, import);
        // the preview does not run the Import node first, so that it has no notice
        c.app_mut().pinned = Some(PortRef::new(land, "height"));
        c.app_mut().bridge = EngineBridge::new(c.app().registry().clone());
        c.app_mut().schedule_preview(false);
        settle(&ctx, &mut c);
        assert!(probe(&mut c)["banner"].is_null(), "no result yet");
        let at = entry(&ctx, CHOOSE_FILE).expect("the button").center();
        let mut moved = window();
        moved.events = vec![Event::PointerMoved(at)];
        frame(&ctx, &mut c, moved);
        for pressed in [true, false] {
            if pressed == when {
                let app = c.app_mut();
                app.pinned = Some(PortRef::new(import, "height"));
                app.schedule_preview(false);
                app.end_frame();
                let end = Instant::now() + Duration::from_secs(60);
                while !app.bridge.has_waiting_results() {
                    assert!(Instant::now() < end, "no result came");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            let mut raw = window();
            raw.events = vec![Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            }];
            frame(&ctx, &mut c, raw);
        }
        settle(&ctx, &mut c);
        assert!(probe(&mut c)["banner"].is_string(), "the notice came");
        assert!(
            entry(&ctx, "Choose file").is_some_and(|e| e.role == HitRole::Sheet),
            "the browser is open"
        );
    }
}

#[test]
fn tab_reaches_both_buttons_of_the_empty_state() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (p, import) = empty_import();
    let mut c = core_with(d.path(), &ctx, p, import);
    let mut reached = std::collections::BTreeSet::new();
    for _ in 0..200 {
        let mut raw = window();
        raw.events = vec![Event::Key {
            key: Key::Tab,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        }];
        frame(&ctx, &mut c, raw);
        frame(&ctx, &mut c, window());
        for e in inspector_entries(&ctx).into_iter().filter(|e| e.focused) {
            reached.insert(e.label);
        }
        if reached.contains(CHOOSE_FILE) && reached.contains(TITLE) {
            return;
        }
    }
    panic!("Tab reached {reached:?}");
}

#[test]
fn a_generated_chain_offers_a_new_seed_save_and_refine() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let reg = real_registry();
    let s = GenSettings {
        kind: GenKind::Mountains,
        ..GenSettings::default()
    };
    let (p, ids) = starter(&s, &reg).expect("starter");
    let end = *ids.chain.last().expect("chain");
    let mut c = core_with(d.path(), &ctx, p, end);
    let found = labels(&ctx);
    for l in [
        GENERATED_TITLE,
        "Mountains, seed 1.",
        RESEED_LABEL,
        SAVE_AS_LABEL,
        "Blur",
        "Hydraulic Erosion",
    ] {
        assert!(found.iter().any(|f| f == l), "`{l}` in {found:?}");
    }
    let p = probe(&mut c);
    assert_eq!(p["generated"]["kind"], "mountains");
    assert_eq!(p["refine"].as_array().map(Vec::len), Some(5));
    // New seed: one undo step, every chain seed moves on
    click_button(&ctx, &mut c, RESEED_LABEL);
    assert_eq!(c.app().history.undo_label(), Some(RESEED_LABEL));
    assert_eq!(c.app().history.len(), 1);
    let record = generated_for_selection(&c.app().doc.project, &[]).expect("record");
    assert_eq!(record.seed, next_seed(1));
    // a Refine chip inserts after the chain, one undo step
    click_button(&ctx, &mut c, "Hydraulic Erosion");
    assert_eq!(c.app().history.undo_label(), Some("Add Hydraulic Erosion"));
    assert_eq!(c.app().doc.project.graph.nodes.len(), ids.chain.len() + 4);
    // Save as heightmap goes to the generate controller
    click_button(&ctx, &mut c, SAVE_AS_LABEL);
    let inbox = c.app_mut().take_panel_actions(GENERATE_PANEL);
    let forwarded: Vec<String> = inbox
        .into_iter()
        .filter_map(|a| a.into_any().downcast::<Forwarded>().ok())
        .map(|f| f.action.id().to_string())
        .collect();
    assert_eq!(forwarded, ["file.save_heightmap"]);
}
