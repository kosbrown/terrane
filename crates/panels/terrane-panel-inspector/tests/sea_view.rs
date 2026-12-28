//! The side view under the Sea level field (no node selected): a line at the sea level with its
//! height and percentile, dragged with the pointer or moved with the arrow keys.

mod common;

use common::*;
use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, pos2};
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::engine_bridge::WATER_DEPTH_PORT;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, NodeId, PortRef};
use terrane_core::registry::Registry;
use terrane_panel_inspector::sea_view::LABEL;

fn with_events(ctx: &Context, core: &mut AppCore, events: Vec<Event>) {
    let mut raw = window();
    raw.events = events;
    frame(ctx, core, raw);
}

fn button(pos: Pos2, pressed: bool) -> Event {
    button_of(pos, PointerButton::Primary, pressed)
}

fn button_of(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn sea(core: &AppCore) -> f32 {
    core.app().doc.project.world.sea_level
}

/// A viewed Noise and no selection.
fn noise_document(ctx: &Context, core: &mut AppCore) {
    settle(ctx, core);
    let id = core.app().doc.project.graph.next_id;
    core.app_mut().queue(Action::InsertNode {
        type_id: "basic.noise".into(),
        pos: None,
    });
    settle(ctx, core);
    core.app_mut().queue(Action::ViewNode(NodeId(id)));
    core.app_mut().queue(Action::Select(vec![]));
    settle(ctx, core);
}

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

#[test]
fn dragging_the_line_sets_the_sea_level_in_one_undo_step() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    noise_document(&ctx, &mut c);
    let before = sea(&c);
    let view = entry(&ctx, LABEL).expect("side view").rect;
    let field = entry(&ctx, "Sea level").expect("field").rect;
    assert!(view.top() >= field.bottom(), "right under the field");
    assert!(view.top() - field.bottom() < 16.0, "right under the field");
    assert_eq!(probe(&mut c)["sea_view"]["terrain"], true);

    let x = view.center().x;
    let at = |f: f32| pos2(x, view.bottom() - view.height() * f);
    with_events(
        &ctx,
        &mut c,
        vec![Event::PointerMoved(at(0.3)), button(at(0.3), true)],
    );
    for i in 1..=8 {
        with_events(
            &ctx,
            &mut c,
            vec![Event::PointerMoved(at(0.3 + 0.05 * i as f32))],
        );
    }
    let high = probe(&mut c)["sea_view"]["percent"]
        .as_f64()
        .expect("percent");
    with_events(&ctx, &mut c, vec![button(at(0.7), false)]);
    settle(&ctx, &mut c);
    let after = sea(&c);
    assert!(after > before, "{before} -> {after}");
    assert!(high > 50.0, "most of the terrain is below: {high}");
    let text = probe(&mut c)["sea_view"]["text"]
        .as_str()
        .unwrap_or("")
        .to_string();
    assert!(text.contains(" m · ") && text.ends_with('%'), "{text}");
    assert_eq!(after.fract(), 0.0, "whole metres");

    c.app_mut().queue(Action::Undo);
    settle(&ctx, &mut c);
    assert_eq!(sea(&c), before, "one undo step");
}

#[test]
fn the_arrow_keys_move_the_focused_line() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    noise_document(&ctx, &mut c);
    click(&ctx, &mut c, LABEL);
    settle(&ctx, &mut c);
    let start = sea(&c);
    let press = |key, modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    with_events(&ctx, &mut c, vec![press(Key::ArrowUp, Modifiers::NONE)]);
    settle(&ctx, &mut c);
    assert_eq!(sea(&c), start + 1.0);
    with_events(&ctx, &mut c, vec![press(Key::PageDown, Modifiers::NONE)]);
    settle(&ctx, &mut c);
    assert_eq!(sea(&c), start - 9.0);
}

#[test]
fn without_a_terrain_the_line_has_a_height_and_no_percentile() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    settle(&ctx, &mut c);
    let v = probe(&mut c)["sea_view"].clone();
    assert_eq!(v["terrain"], false);
    assert!(v["percent"].is_null());
    assert_eq!(v["text"], "0 m");
    click(&ctx, &mut c, LABEL);
    settle(&ctx, &mut c);
    assert_ne!(sea(&c), 0.0, "the line moves without a terrain too");
}

/// A press on the line that is held while new rungs arrive, then released a little lower: the
/// press sets the sea level, the release does not, and one undo brings the old value back.
#[test]
fn a_click_is_one_undo_step() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    noise_document(&ctx, &mut c);
    let before = sea(&c);
    let at = entry(&ctx, LABEL).expect("side view").rect.center();
    with_events(
        &ctx,
        &mut c,
        vec![Event::PointerMoved(at), button(at, true)],
    );
    frame(&ctx, &mut c, window());
    let pressed = sea(&c);
    assert_ne!(pressed, before);
    let low = at + egui::vec2(0.0, 2.0);
    with_events(
        &ctx,
        &mut c,
        vec![Event::PointerMoved(low), button(low, false)],
    );
    settle(&ctx, &mut c);
    assert_eq!(sea(&c), pressed, "the release does not move the line");
    c.app_mut().queue(Action::Undo);
    settle(&ctx, &mut c);
    assert_eq!(sea(&c), before, "one undo step");
}

#[test]
fn only_the_primary_button_moves_the_line() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    noise_document(&ctx, &mut c);
    let before = sea(&c);
    let at = entry(&ctx, LABEL).expect("side view").rect.center();
    for b in [PointerButton::Secondary, PointerButton::Middle] {
        with_events(
            &ctx,
            &mut c,
            vec![Event::PointerMoved(at), button_of(at, b, true)],
        );
        frame(&ctx, &mut c, window());
        with_events(&ctx, &mut c, vec![button_of(at, b, false)]);
        settle(&ctx, &mut c);
        assert_eq!(sea(&c), before, "{b:?}");
    }
}

#[test]
fn a_new_document_does_not_show_the_old_terrain() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    noise_document(&ctx, &mut c);
    assert_eq!(probe(&mut c)["sea_view"]["terrain"], true);
    c.app_mut().replace_document(Document::new("Untitled"));
    settle(&ctx, &mut c);
    assert_eq!(probe(&mut c)["sea_view"]["terrain"], false);
    noise_document(&ctx, &mut c);
    assert_eq!(
        probe(&mut c)["sea_view"]["terrain"],
        true,
        "its own terrain shows"
    );
}

#[test]
fn a_water_depth_is_not_a_terrain() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    noise_document(&ctx, &mut c);
    let noise = c.app().preview_target().expect("noise");
    let id = c.app().doc.project.graph.next_id;
    c.app_mut().queue(Action::InsertNode {
        type_id: "water.water_bodies".into(),
        pos: None,
    });
    settle(&ctx, &mut c);
    let lake = NodeId(id);
    if !c
        .app()
        .doc
        .project
        .graph
        .edges
        .iter()
        .any(|e| e.to.node == lake)
    {
        let edge = Edge {
            from: noise,
            to: PortRef::new(lake, "height"),
            slot: 0,
        };
        c.app_mut().queue(Action::Apply(
            Transaction::new("Connect").with(Edit::Connect(edge)),
        ));
    }
    c.app_mut().pinned = Some(PortRef::new(lake, WATER_DEPTH_PORT));
    c.app_mut().schedule_preview(false);
    c.app_mut().queue(Action::Select(vec![]));
    settle(&ctx, &mut c);
    let shown = c
        .app()
        .document_preview()
        .expect("a preview")
        .target
        .clone();
    assert_eq!(shown.port, WATER_DEPTH_PORT);
    assert_eq!(probe(&mut c)["sea_view"]["terrain"], false);
}
