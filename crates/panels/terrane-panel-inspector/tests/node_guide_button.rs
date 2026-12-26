//! The header of the Node tab (workspace layout, spec section 7) and its way to the Node guide
//! (Guide 2, design part D.3): the name, the status, category and compute tags, the first two
//! sentences of the help text and the link "Open in Node Guide" (hover text "Node guide for
//! <node>"), which asks for the Node guide on the node's type (`help.node_reference` with
//! `type_id`); then Presets and the "Card preview" toggle. Below, a changed value says
//! "Changed", and a folded group header shows the group's value.

mod common;

use std::sync::Arc;

use common::*;
use egui::Context;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{NodeDoc, NodeId};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_ui_kit::hit::HitRole;
use terrane_ui_kit::tokens::metrics;

/// The landscape fixture with node 0 selected.
fn landscape(ctx: &Context, dir: &std::path::Path) -> AppCore {
    let mut c = core(dir, registry());
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    c.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
    c.app_mut().queue(Action::Select(vec![NodeId(0)]));
    settle(ctx, &mut c);
    c
}

/// The texts painted in one frame.
fn painted_texts(ctx: &Context, c: &mut AppCore) -> Vec<String> {
    let gpu = GpuHandles::none();
    let mut out = ctx.run_ui(window(), |ui| c.ui(ui, &gpu));
    out.textures_delta.clear();
    out.shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_header_links_to_the_node_guide_of_the_selected_node() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = landscape(&ctx, d.path());
    let link = inspector_entries(&ctx)
        .into_iter()
        .find(|e| e.label == "Open in Node Guide" && e.role == HitRole::Button)
        .expect("the link `Open in Node Guide`");
    assert!(
        link.rect.width() >= metrics::MIN_TARGET && link.rect.height() >= metrics::MIN_TARGET,
        "{:?}",
        link.rect.size()
    );
    click_at(&ctx, &mut c, link.center());
    frame(&ctx, &mut c, window());
    let ran: Vec<&str> = c.app().action_log.records().map(|r| r.id).collect();
    assert!(ran.contains(&"help.node_reference"), "{ran:?}");
}

#[test]
fn the_header_reads_name_tags_help_link_then_presets_and_card_preview() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = landscape(&ctx, d.path());
    let e = inspector_entries(&ctx);
    let top = |label: &str| {
        e.iter()
            .find(|x| x.label == label)
            .unwrap_or_else(|| panic!("no `{label}`"))
            .rect
            .top()
    };
    let name = top("Node name");
    let backend = top("Backend");
    let link = top("Open in Node Guide");
    let presets = top("Presets");
    let card = top("Card preview");
    assert!(name < backend && backend < link && link < presets, "{e:?}");
    assert_eq!(presets, card, "Presets and Card preview share a row");
    assert!(e.iter().any(|x| x.label == "Last run"));
    // the help text of the header: at most two sentences of the node's help
    let type_id = c.app().doc.project.graph.nodes[&NodeId(0)].type_id.clone();
    let help = c.app().registry().spec(&type_id).expect("spec").help;
    let p = probe(&mut c);
    let shown = p["help"].as_str().expect("help in the probe");
    assert!(help.starts_with(shown), "{shown:?} of {help:?}");
    assert!(shown.matches(". ").count() <= 1, "{shown:?}");
    assert!(
        terrane_ui_kit::hit::HitRegistry::frame(&ctx)
            .undersized_targets()
            .is_empty()
    );
}

#[test]
fn last_run_takes_its_own_line_when_the_narrow_panel_has_no_room_beside_the_tags() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = landscape(&ctx, d.path());
    // node 3 (Thermal) is renamed: three tags (type, category, compute)
    c.app_mut().queue(Action::Select(vec![NodeId(3)]));
    settle(&ctx, &mut c);
    let rect = |e: &[terrane_ui_kit::hit::HitEntry], label: &str| {
        e.iter()
            .find(|x| x.label == label)
            .unwrap_or_else(|| panic!("no `{label}`"))
            .rect
    };
    // 1600 x 1000: the properties panel is 320 wide, "Last run" stays on the line of the tags
    let e = inspector_entries(&ctx);
    let (backend, last) = (rect(&e, "Backend"), rect(&e, "Last run"));
    assert!(!backend.intersects(last), "{backend:?} {last:?}");
    assert!(
        (backend.center().y - last.center().y).abs() < 4.0,
        "one line at 320 pt"
    );
    // 1280 x 800: the panel is 280 wide; "Last run" goes to the next line, inside the panel
    let narrow = || egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::pos2(0.0, 0.0),
            egui::vec2(1280.0, 800.0),
        )),
        ..Default::default()
    };
    for _ in 0..4 {
        frame(&ctx, &mut c, narrow());
    }
    let pane = terrane_ui_kit::hit::HitRegistry::frame(&ctx)
        .pane("inspector")
        .expect("inspector pane")
        .rect;
    assert!(pane.width() <= 281.0, "{pane:?}");
    let e = inspector_entries(&ctx);
    let (backend, last) = (rect(&e, "Backend"), rect(&e, "Last run"));
    assert!(
        !backend.expand(2.0).intersects(last),
        "{backend:?} {last:?}"
    );
    assert!(last.top() >= backend.bottom(), "{backend:?} {last:?}");
    assert!(pane.contains_rect(last), "{pane:?} {last:?}");
}

#[test]
fn the_card_preview_toggle_turns_the_preview_of_the_node_on_and_off() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = landscape(&ctx, d.path());
    let setting = |c: &AppCore| {
        c.app()
            .doc
            .project
            .settings
            .get("graph.card_previews")
            .cloned()
    };
    assert_eq!(setting(&c), None);
    assert_eq!(probe(&mut c)["card_preview"], false);
    click(&ctx, &mut c, "Card preview");
    settle(&ctx, &mut c);
    assert_eq!(
        setting(&c),
        Some(serde_json::json!({"0": "hillshade"})),
        "Trial Noise has a height output"
    );
    assert_eq!(c.app().history.undo_label(), Some("Card preview"));
    assert_eq!(probe(&mut c)["card_preview"], true);
    let toggle = entry(&ctx, "Card preview").expect("toggle");
    assert_eq!(toggle.role, HitRole::Toggle);
    assert_eq!(toggle.selected, Some(true));
    click(&ctx, &mut c, "Card preview");
    settle(&ctx, &mut c);
    assert_eq!(setting(&c), None);
}

/// A document with one Hydraulic Erosion node (real packs), Iterations changed, selected.
fn erosion(ctx: &Context, dir: &std::path::Path) -> AppCore {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let state = AppState::new(Arc::new(r))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    let mut c = AppCore::new(panels(), HostInfo::default()).with_state(state);
    let mut p = Project::new("erosion");
    let mut n = NodeDoc::new("erosion.hydraulic_erosion");
    n.params.set("iterations", ParamValue::Int(40));
    let id = p.graph.add_node(n);
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    c.app_mut().queue(Action::Select(vec![id]));
    for _ in 0..6 {
        frame(ctx, &mut c, window());
    }
    c
}

#[test]
fn a_changed_value_says_changed_and_folded_groups_show_their_value() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = erosion(&ctx, d.path());
    // the changed row says so in words; the label keeps its value for scripts
    let it = inspector_entries(&ctx)
        .into_iter()
        .find(|e| e.label == "Iterations" && e.role == HitRole::Label)
        .expect("the label line of Iterations");
    assert_eq!(it.value.as_deref(), Some("changed"));
    let texts = painted_texts(&ctx, &mut c);
    assert_eq!(
        texts.iter().filter(|t| t.as_str() == "Changed").count(),
        1,
        "only Iterations differs from its default"
    );
    // open groups count their rows
    let groups = probe(&mut c)["groups"].clone();
    let group = |g: &serde_json::Value, name: &str| {
        g.as_array()
            .and_then(|a| a.iter().find(|x| x["name"] == name).cloned())
            .unwrap_or_else(|| panic!("no group {name} in {g}"))
    };
    assert_eq!(group(&groups, "Bedrock")["open"], true);
    let rows: usize = group(&groups, "Bedrock")["trailing"]
        .as_str()
        .and_then(|t| t.parse().ok())
        .expect("a count");
    assert!(rows >= 1, "{groups}");
    // folded: the value of the group; fold from the top, so the next header comes into view
    let names: Vec<String> = groups
        .as_array()
        .expect("groups")
        .iter()
        .filter_map(|g| g["name"].as_str().map(str::to_string))
        .collect();
    let upto = names.iter().position(|n| n == "Uplift").expect("Uplift");
    for name in &names[..=upto] {
        let header = inspector_entries(&ctx)
            .into_iter()
            .find(|e| &e.label == name && e.role == HitRole::Disclosure)
            .unwrap_or_else(|| panic!("no header {name}"));
        click_at(&ctx, &mut c, header.center());
        frame(&ctx, &mut c, window());
    }
    let groups = probe(&mut c)["groups"].clone();
    assert_eq!(group(&groups, "Bedrock")["open"], false);
    assert_eq!(group(&groups, "Bedrock")["trailing"], "None");
    assert_eq!(group(&groups, "Uplift")["trailing"], "Not connected");
    let texts = painted_texts(&ctx, &mut c);
    assert!(texts.iter().any(|t| t == "Not connected"), "{texts:?}");
}
