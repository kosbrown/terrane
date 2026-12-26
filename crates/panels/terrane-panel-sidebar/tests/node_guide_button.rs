//! The Nodes tab of the workspace layout (spec section 5) and its way to the Node guide (Guide 2,
//! design part D.3): after a click on a node row, the help card has the link "Open in Node
//! Guide" of the minimum target size (hover text "Node guide for <node>"), and a click on it or
//! F1 asks for the Node guide on that node (`help.node_reference` with `type_id`). The rows are
//! 28 pt high and show the pack name or the tag "In graph"; the pills All, Favourites and
//! Recent filter the list.

mod common;

use common::*;
use egui::{Context, Event, Key, PointerButton};
use terrane_app_core::action::Action;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::tokens::metrics;

fn click(ctx: &Context, c: &mut terrane_app_core::core::AppCore, e: &HitEntry) {
    let at = e.center();
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    for events in [
        vec![Event::PointerMoved(at)],
        vec![button(true)],
        vec![button(false)],
        vec![],
    ] {
        let mut raw = window();
        raw.events = events;
        frame(ctx, c, raw);
    }
}

/// The entries of the last frame inside the sidebar pane.
fn sidebar(ctx: &Context) -> Vec<HitEntry> {
    let reg = HitRegistry::frame(ctx);
    let pane = reg.pane("sidebar").expect("sidebar").rect;
    reg.entries()
        .iter()
        .filter(|e| pane.contains(e.center()))
        .cloned()
        .collect()
}

/// A key press and release in one frame.
fn press(ctx: &Context, c: &mut terrane_app_core::core::AppCore, key: Key) {
    let mut raw = window();
    for pressed in [true, false] {
        raw.events.push(Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Default::default(),
        });
    }
    frame(ctx, c, raw);
    frame(ctx, c, window());
}

/// A core after the welcome sheet: an empty document replaces the start, so the sheet closes.
fn ready(ctx: &Context, dir: &std::path::Path) -> terrane_app_core::core::AppCore {
    let mut c = core(dir, registry());
    for _ in 0..2 {
        frame(ctx, &mut c, window());
    }
    let p = terrane_core::project::format::Project::new("Library");
    c.app_mut()
        .replace_document(terrane_app_core::state::document::Document::from_project(
            p, None,
        ));
    for _ in 0..4 {
        frame(ctx, &mut c, window());
    }
    c
}

fn ran(c: &terrane_app_core::core::AppCore) -> Vec<&'static str> {
    c.app().action_log.records().map(|r| r.id).collect()
}

/// The pill the Nodes tab reports (`/panels/sidebar/nodes/filter`).
fn filter(c: &mut terrane_app_core::core::AppCore) -> String {
    c.extensions()
        .get::<terrane_app_core::automation::probes::ScriptProbes>()
        .and_then(|p| p.get("sidebar").cloned())
        .and_then(|v| v["nodes"]["filter"].as_str().map(str::to_string))
        .expect("sidebar probe")
}

#[test]
fn the_help_card_links_to_the_node_guide_of_the_node_under_the_cursor() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = ready(&ctx, d.path());
    let row = sidebar(&ctx)
        .into_iter()
        .find(|e| e.role == HitRole::Row)
        .expect("a node row");
    click(&ctx, &mut c, &row);
    let link = sidebar(&ctx)
        .into_iter()
        .find(|e| e.label == "Open in Node Guide" && e.role == HitRole::Button)
        .expect("no link `Open in Node Guide`");
    assert!(
        link.rect.width() >= metrics::MIN_TARGET && link.rect.height() >= metrics::MIN_TARGET,
        "{:?}",
        link.rect.size()
    );
    click(&ctx, &mut c, &link);
    let asked = ran(&c);
    assert!(asked.contains(&"help.node_reference"), "{asked:?}");
}

#[test]
fn f1_in_the_search_field_opens_the_guide_of_the_highlighted_node() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = ready(&ctx, d.path());
    c.app_mut().queue(Action::LibrarySearch);
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let mut raw = window();
    raw.events.push(Event::Text("trial blur".into()));
    frame(&ctx, &mut c, raw);
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    assert!(!ran(&c).contains(&"help.node_reference"));
    press(&ctx, &mut c, Key::F1);
    let asked = ran(&c);
    assert!(asked.contains(&"help.node_reference"), "{asked:?}");
}

#[test]
fn f1_in_the_search_field_wins_over_the_selected_graph_node() {
    // F1 is a global key: the keymap asks for the guide of the selected graph node
    // (`graph.help`) in the same frame. The Node guide shows the last request, so the request of
    // the library must come after it.
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = ready(&ctx, d.path());
    assert!(terrane_panel_sidebar::nodes_tab::insert(
        c.app_mut(),
        "trial.noise",
        None
    ));
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let id = *c
        .app()
        .doc
        .project
        .graph
        .nodes
        .keys()
        .next()
        .expect("a node");
    c.app_mut().queue(Action::Select(vec![id]));
    c.app_mut().queue(Action::LibrarySearch);
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let mut raw = window();
    raw.events.push(Event::Text("trial blur".into()));
    frame(&ctx, &mut c, raw);
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    press(&ctx, &mut c, Key::F1);
    let asked = ran(&c);
    let last = |id: &str| asked.iter().rposition(|a| *a == id);
    let library = last("help.node_reference").expect("the library asked for the guide");
    let graph = last("graph.help").expect("F1 is global: the keymap asked too");
    assert!(graph < library, "{asked:?}");
}

#[test]
fn rows_are_28_points_and_name_their_pack_or_say_in_graph() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = ready(&ctx, d.path());
    let rows: Vec<HitEntry> = sidebar(&ctx)
        .into_iter()
        .filter(|e| e.role == HitRole::Row)
        .collect();
    assert!(rows.len() > 3);
    for r in &rows {
        assert_eq!(r.rect.height(), 28.0, "{}", r.label);
    }
    let rows: Vec<&str> = rows.iter().filter_map(|r| r.value.as_deref()).collect();
    assert_eq!(
        terrane_panel_sidebar::nodes_tab::row_trailing("trial.blur", false),
        "trial"
    );
    assert_eq!(
        terrane_panel_sidebar::nodes_tab::row_trailing("trial.blur", true),
        "In graph"
    );
    assert!(rows.iter().all(|r| r.starts_with("trial.")), "{rows:?}");
    // the probe of the tab names the pill
    assert_eq!(filter(&mut c), "all");
    // a node in the document: its type's rows say "In graph"
    assert!(terrane_panel_sidebar::nodes_tab::insert(
        c.app_mut(),
        "trial.noise",
        None
    ));
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let in_graph = c
        .extensions()
        .get::<terrane_app_core::automation::probes::ScriptProbes>()
        .and_then(|p| p.get("sidebar").cloned())
        .map(|v| v["nodes"]["in_graph"].clone())
        .expect("probe");
    assert_eq!(in_graph, serde_json::json!(["trial.noise"]));
}

#[test]
fn the_pills_filter_the_list_and_are_targets_with_a_selected_state() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = ready(&ctx, d.path());
    let pills: Vec<HitEntry> = sidebar(&ctx)
        .into_iter()
        .filter(|e| e.role == HitRole::Segment)
        .collect();
    let labels: Vec<&str> = pills.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(labels, ["All", "Favourites", "Recent"]);
    assert_eq!(pills[0].selected, Some(true));
    assert_eq!(pills[1].selected, Some(false));
    for p in &pills {
        assert!(p.rect.height() >= metrics::MIN_TARGET, "{}", p.label);
    }
    // no favourites yet: the Favourites pill shows no rows
    click(&ctx, &mut c, &pills[1]);
    let rows = sidebar(&ctx)
        .into_iter()
        .filter(|e| e.role == HitRole::Row)
        .count();
    assert_eq!(rows, 0);
    assert_eq!(filter(&mut c), "favourites");
    // a favourite shows under the pill
    let mut prefs = c.app().prefs.clone();
    prefs.favourites.push("trial.blur".into());
    c.app_mut().queue(Action::SetPrefs(Box::new(prefs)));
    for _ in 0..3 {
        frame(&ctx, &mut c, window());
    }
    let rows: Vec<String> = sidebar(&ctx)
        .into_iter()
        .filter(|e| e.role == HitRole::Row)
        .filter_map(|e| e.value)
        .collect();
    assert_eq!(rows, ["trial.blur"]);
    let all = sidebar(&ctx)
        .into_iter()
        .find(|e| e.label == "All" && e.role == HitRole::Segment)
        .expect("All");
    click(&ctx, &mut c, &all);
    let rows = sidebar(&ctx)
        .into_iter()
        .filter(|e| e.role == HitRole::Row)
        .count();
    assert!(rows > 3, "{rows}");
    assert!(HitRegistry::frame(&ctx).undersized_targets().is_empty());
}
