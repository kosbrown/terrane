//! "Map style" in the inspector (owner's request of 2026-12-24): a generated chain and a colour
//! Output show the Natural, Old map and Inverse grey chips and "Export color image..." in both
//! themes, at least the minimum target. A chip applies the style as one undo step and then
//! shows a check mark and "Applied"; the export button goes to the export controller; without a
//! height Output the chips are unavailable and say why.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::*;
use egui::{Context, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::generate::{GenKind, GenSettings, starter};
use terrane_app_core::map_style::export::EXPORT_PANEL;
use terrane_app_core::map_style::{
    MapStyleKind, NO_HEIGHT_OUTPUT, SECTION_TITLE, UNDO_LABEL, applied, colour_output,
};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::graph::NodeId;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_inspector::map_style_section::{APPLIED, EXPORT_BUTTON};
use terrane_ui_kit::hit::HitRole;
use terrane_ui_kit::tokens::metrics;

/// Frames for a new document's inspector to settle its layout.
const SETTLE_FRAMES: usize = 8;

/// Stands in for the sidebar's export controller: it keeps the panel id registered, so the
/// export action is delivered to its inbox (the test reads the inbox).
struct ExportInbox;

impl Panel for ExportInbox {
    fn id(&self) -> PanelId {
        EXPORT_PANEL
    }
    fn title(&self) -> &str {
        "Export color image"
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

/// A core with the inspector, the export inbox and `project`, with `select` selected.
fn core_with(dir: &Path, ctx: &Context, project: Project, select: NodeId) -> AppCore {
    let state = AppState::new(Arc::new(real_registry()))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    let mut all = panels();
    all.push(Box::new(ExportInbox));
    let mut c = AppCore::new(all, HostInfo::default()).with_state(state);
    c.app_mut()
        .replace_document(Document::from_project(project, None));
    c.app_mut().queue(Action::Select(vec![select]));
    for _ in 0..SETTLE_FRAMES {
        frame(ctx, &mut c, window());
    }
    c
}

/// A generated Hills document and the last node of its chain.
fn hills() -> (Project, NodeId) {
    let s = GenSettings {
        kind: GenKind::Hills,
        ..GenSettings::default()
    };
    let (p, ids) = starter(&s, &real_registry()).expect("starter");
    let end = *ids.chain.last().expect("chain");
    (p, end)
}

fn labels(ctx: &Context) -> Vec<String> {
    inspector_entries(ctx)
        .into_iter()
        .map(|e| e.label)
        .collect()
}

fn click_button(ctx: &Context, c: &mut AppCore, label: &str) {
    let e = inspector_entries(ctx)
        .into_iter()
        .find(|e| e.label == label && e.role == HitRole::Button)
        .unwrap_or_else(|| panic!("no button `{label}` in {:?}", labels(ctx)));
    click_at(ctx, c, e.center());
    for _ in 0..3 {
        frame(ctx, c, window());
    }
}

#[test]
fn a_generated_chain_shows_the_map_style_chips_in_both_themes() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (p, end) = hills();
    let mut c = core_with(d.path(), &ctx, p, end);
    for theme in ["dark", "light"] {
        if c.app().prefs.ui.theme != theme {
            c.app_mut().queue(Action::ToggleTheme);
            frame(&ctx, &mut c, window());
            frame(&ctx, &mut c, window());
        }
        let p = probe(&mut c);
        assert_eq!(p["map_style"]["available"], true, "{theme}");
        assert!(p["map_style"]["applied"].is_null(), "{theme}");
        assert_eq!(p["map_style"]["chips"].as_array().map(Vec::len), Some(3));
        let found = labels(&ctx);
        assert!(
            found.iter().any(|f| f == SECTION_TITLE),
            "{theme}: {found:?}"
        );
        let buttons: Vec<&str> = MapStyleKind::ALL
            .iter()
            .map(|k| k.label())
            .chain([EXPORT_BUTTON])
            .collect();
        for label in &buttons {
            let e = inspector_entries(&ctx)
                .into_iter()
                .find(|e| e.label == *label && e.role == HitRole::Button)
                .unwrap_or_else(|| panic!("{theme}: no `{label}` in {found:?}"));
            assert!(
                e.rect.width() >= metrics::MIN_TARGET && e.rect.height() >= metrics::MIN_TARGET,
                "{theme}: `{label}` is {:?}",
                e.rect.size()
            );
        }
    }
}

#[test]
fn a_chip_applies_the_style_in_one_undo_step_and_shows_applied() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (p, end) = hills();
    let nodes_before = p.graph.nodes.len();
    let mut c = core_with(d.path(), &ctx, p, end);
    click_button(&ctx, &mut c, MapStyleKind::InverseGrey.label());
    assert_eq!(c.app().history.undo_label(), Some(UNDO_LABEL));
    assert_eq!(c.app().history.len(), 1);
    let record = applied(&c.app().doc.project).expect("applied");
    assert_eq!(record.kind, MapStyleKind::InverseGrey);
    assert!(c.app().doc.project.graph.nodes.len() > nodes_before);
    let p = probe(&mut c);
    assert_eq!(p["map_style"]["applied"], "inverse_grey");
    let chip = entry(&ctx, MapStyleKind::InverseGrey.label()).expect("chip");
    assert_eq!(chip.value.as_deref(), Some(APPLIED));
    // another style replaces it: still one more undo step each
    click_button(&ctx, &mut c, MapStyleKind::Natural.label());
    assert_eq!(c.app().history.len(), 2);
    let record = applied(&c.app().doc.project).expect("applied");
    assert_eq!(record.kind, MapStyleKind::Natural);
}

#[test]
fn the_colour_output_shows_the_section_and_export_goes_to_the_controller() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (p, _) = hills();
    let out = colour_output(&p.graph).expect("colour output");
    let mut c = core_with(d.path(), &ctx, p, out);
    assert_eq!(probe(&mut c)["map_style"]["available"], true);
    click_button(&ctx, &mut c, EXPORT_BUTTON);
    let forwarded: Vec<String> = c
        .app_mut()
        .take_panel_actions(EXPORT_PANEL)
        .into_iter()
        .filter_map(|a| a.into_any().downcast::<Forwarded>().ok())
        .map(|f| f.action.id().to_string())
        .collect();
    assert_eq!(forwarded, ["file.export_color_image"]);
}

#[test]
fn without_a_height_output_the_chips_are_unavailable_and_say_why() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let (mut p, _) = hills();
    let height_out = p
        .graph
        .edges
        .iter()
        .find(|e| e.to.port == "height" && p.graph.nodes[&e.to.node].type_id == "basic.output")
        .map(|e| e.to.node)
        .expect("height output");
    p.graph.remove_node(height_out);
    let out = colour_output(&p.graph).expect("colour output");
    let mut c = core_with(d.path(), &ctx, p, out);
    assert_eq!(probe(&mut c)["map_style"]["available"], false);
    assert!(labels(&ctx).iter().any(|l| l == NO_HEIGHT_OUTPUT));
    click_button(&ctx, &mut c, MapStyleKind::Natural.label());
    assert_eq!(c.app().history.len(), 0, "a disabled chip does nothing");
}
