//! The "?" button in the header of the Node tab (Guide 2, design part D.3): it is named
//! "Node guide for <node>", has the minimum target size, and asks for the Node guide on the
//! node's type (`help.node_reference` with `type_id`).

mod common;

use common::*;
use egui::Context;
use terrane_app_core::action::Action;
use terrane_app_core::state::document::Document;
use terrane_core::graph::NodeId;
use terrane_core::project::format::Project;
use terrane_ui_kit::hit::HitRole;
use terrane_ui_kit::tokens::metrics;

#[test]
fn the_node_tab_has_a_node_guide_button_for_the_selected_node() {
    let d = tempfile::tempdir().expect("temp dir");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    let path = repo_tests().join("fixtures/trial-landscape.terrane");
    let loaded = Project::load(&path).expect("fixture loads");
    c.app_mut()
        .replace_document(Document::from_project(loaded.project, Some(path)));
    c.app_mut().queue(Action::Select(vec![NodeId(0)]));
    settle(&ctx, &mut c);
    let type_id = c.app().doc.project.graph.nodes[&NodeId(0)].type_id.clone();
    let label = c.app().registry().spec(&type_id).expect("registered").label;
    let name = format!("Node guide for {label}");
    let button = inspector_entries(&ctx)
        .into_iter()
        .find(|e| e.label == name && e.role == HitRole::Button)
        .unwrap_or_else(|| panic!("no button `{name}`"));
    assert!(
        button.rect.width() >= metrics::MIN_TARGET && button.rect.height() >= metrics::MIN_TARGET,
        "{:?}",
        button.rect.size()
    );
    click_at(&ctx, &mut c, button.center());
    frame(&ctx, &mut c, window());
    let ran: Vec<&str> = c.app().action_log.records().map(|r| r.id).collect();
    assert!(ran.contains(&"help.node_reference"), "{ran:?}");
}
