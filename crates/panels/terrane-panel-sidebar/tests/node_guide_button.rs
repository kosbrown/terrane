//! The "?" button of the help card in the Nodes tab (Guide 2, design part D.3): after a click
//! on a node row, the card has a button "Node guide for <node>" of the minimum target size,
//! and a click on it asks for the Node guide (`help.node_reference` with `type_id`).

mod common;

use common::*;
use egui::{Context, Event, PointerButton};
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

#[test]
fn the_help_card_has_a_node_guide_button_for_the_node_under_the_cursor() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    for _ in 0..4 {
        frame(&ctx, &mut c, window());
    }
    let row = sidebar(&ctx)
        .into_iter()
        .find(|e| e.role == HitRole::Row)
        .expect("a node row");
    click(&ctx, &mut c, &row);
    let name = format!("Node guide for {}", row.label);
    let button = sidebar(&ctx)
        .into_iter()
        .find(|e| e.label == name && e.role == HitRole::Button)
        .unwrap_or_else(|| panic!("no button `{name}`"));
    assert!(
        button.rect.width() >= metrics::MIN_TARGET && button.rect.height() >= metrics::MIN_TARGET,
        "{:?}",
        button.rect.size()
    );
    click(&ctx, &mut c, &button);
    let ran: Vec<&str> = c.app().action_log.records().map(|r| r.id).collect();
    assert!(ran.contains(&"help.node_reference"), "{ran:?}");
}
