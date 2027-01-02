//! The tool in the whole panel: a real engine, and a backend whose terrain is the plane z = 0.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2};
use serde_json::Value;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::HostInfo;
use terrane_core::graph::{Edge, NodeDoc};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;

use super::*;
use crate::ViewportPanel;
use crate::backend::install;
use crate::tools::transform::host_tests::{Plane, drag, frames, key, probe, run};

const SETTLEMENTS: &str = "resources.settlements";

/// Noise, and Settlements with two places of the user.
fn core(ctx: &Context) -> (AppCore, NodeId) {
    let mut r = Registry::new();
    terrane_pack_trial::register(&mut r);
    terrane_pack_resources::register(&mut r);
    let mut core = AppCore::new(vec![Box::new(ViewportPanel::new())], HostInfo::default())
        .with_state(AppState::new(Arc::new(r)));
    install(core.extensions(), Box::new(Plane));
    let g = &mut core.app_mut().doc.project.graph;
    let noise = g.add_node(NodeDoc::new("trial.noise"));
    let mut node = NodeDoc::new(SETTLEMENTS);
    let rows = [
        Row::new(DVec2::splat(8192.0), What::People(300.0)),
        Row::new(DVec2::new(11_000.0, 8192.0), What::Kind(Kind::Town)),
    ];
    node.params.set("my_places", rows::write(&rows));
    node.params.set("years", ParamValue::Float(0.0));
    node.params
        .set("come_from", ParamValue::Enum("mine".into()));
    let towns = g.add_node(node);
    g.edges.push(Edge {
        from: PortRef::new(noise, "height"),
        to: PortRef::new(towns, "height"),
        slot: 0,
    });
    frames(ctx, &mut core, 2);
    (core, towns)
}

fn places(core: &mut AppCore) -> Value {
    probe(core)["tool"]["detail"].clone()
}

/// Runs frames until `done` or for a minute.
fn until(ctx: &Context, core: &mut AppCore, done: impl Fn(&Value) -> bool) -> Value {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        run(ctx, core, vec![]);
        let p = places(core);
        if done(&p) {
            return p;
        }
        assert!(Instant::now() < end, "{p}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The rows, the most western first: an edit can change their order.
fn rows_of(core: &AppCore, id: NodeId) -> Vec<Row> {
    let node = &core.app().doc.project.graph.nodes[&id];
    let mut rows = rows::read(node.params.get("my_places").unwrap());
    rows.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
    rows
}

fn press(ctx: &Context, core: &mut AppCore, at: Pos2, button: PointerButton) {
    run(ctx, core, vec![Event::PointerMoved(at)]);
    for pressed in [true, false] {
        run(
            ctx,
            core,
            vec![Event::PointerButton {
                pos: at,
                button,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    run(ctx, core, vec![]);
}

fn menu(ctx: &Context) -> Vec<String> {
    let reg = HitRegistry::frame(ctx);
    let items = reg.by_role(HitRole::MenuItem);
    items.iter().map(|e| e.label.clone()).collect()
}

fn middle(ctx: &Context, label: &str) -> Pos2 {
    let reg = HitRegistry::frame(ctx);
    reg.by_label(label)
        .unwrap_or_else(|| panic!("{label}"))
        .rect
        .center()
}

fn view(ctx: &Context) -> Rect {
    HitRegistry::frame(ctx).pane("viewport").expect("pane").rect
}

fn start(ctx: &Context, core: &mut AppCore, id: NodeId) {
    core.app_mut().queue(Action::Select(vec![id]));
    core.app_mut().queue(Action::Tool(Tool::Places));
    until(ctx, core, |p| p["ready"] == true);
}

#[test]
fn the_handles_turn_and_scale_a_place_with_one_undo_step_each() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    start(&ctx, &mut core, id);
    // the first place is in the middle of the view
    let mark = middle(&ctx, "Place 1");
    press(&ctx, &mut core, mark, PointerButton::Primary);
    assert_eq!(
        places(&mut core)["selected"]["row"],
        0,
        "{}",
        places(&mut core)
    );
    let camera = probe(&mut core)["camera"].clone();
    let steps = core.app().history.len();

    let size = middle(&ctx, "Size of the settlement");
    drag(
        &ctx,
        &mut core,
        size,
        size + vec2(30.0, 0.0),
        Modifiers::NONE,
    );
    let rows = rows_of(&core, id);
    let What::People(people) = rows[0].what else {
        panic!("{:?}", rows[0].what)
    };
    assert!((20_000.0..25_000.0).contains(&people), "{people}");
    assert_eq!(core.app().history.len(), steps + 1);
    assert_eq!(core.app().history.undo_label(), Some("Change size"));

    let turn = middle(&ctx, "Turn the settlement");
    let around = mark + (turn - mark).rot90();
    drag(&ctx, &mut core, turn, around, Modifiers::NONE);
    let rows = rows_of(&core, id);
    assert!(rows[0].turn() != 0.0 && rows[0].turn().fract() == 0.0);
    assert_eq!(rows[0].what, What::People(people));
    assert_eq!((rows[1].turn(), rows[1].look()), (0.0, 0));
    assert_eq!(core.app().history.len(), steps + 2);

    press(
        &ctx,
        &mut core,
        middle(&ctx, "New look"),
        PointerButton::Primary,
    );
    assert_eq!(rows_of(&core, id)[0].look(), 1);
    assert_eq!(core.app().history.len(), steps + 3);
    // no drag has moved the camera or the place
    assert_eq!(probe(&mut core)["camera"], camera);
    assert!(rows_of(&core, id)[0].pos.distance(DVec2::splat(8192.0)) < 0.01);

    // a drag of the mark moves only the mark
    drag(
        &ctx,
        &mut core,
        mark,
        mark + vec2(60.0, 20.0),
        Modifiers::NONE,
    );
    assert_eq!(probe(&mut core)["camera"], camera);
    assert!(rows_of(&core, id)[0].pos.distance(DVec2::splat(8192.0)) > 50.0);
    assert_eq!(core.app().history.len(), steps + 4);
}

/// Dots have no streets and houses: the handle is away and the controls do nothing.
#[test]
fn dots_do_not_turn() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    let node = core.app_mut().doc.project.graph.nodes.get_mut(&id).unwrap();
    (node.params).set(DRAW_AS, ParamValue::Enum(DOTS.into()));
    start(&ctx, &mut core, id);
    press(
        &ctx,
        &mut core,
        middle(&ctx, "Place 1"),
        PointerButton::Primary,
    );
    frames(&ctx, &mut core, 2);
    let reg = HitRegistry::frame(&ctx);
    assert!(reg.by_label("Size of the settlement").is_some());
    assert!(reg.by_label("Turn the settlement").is_none());
    press(
        &ctx,
        &mut core,
        middle(&ctx, "New look"),
        PointerButton::Primary,
    );
    assert_eq!(rows_of(&core, id)[0].look(), 0);
}

/// Nothing is selected and no result is there: the click waits, then the place comes.
#[test]
fn add_place_here_waits_for_the_places() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    let at = view(&ctx).center() + vec2(-150.0, 60.0);
    press(&ctx, &mut core, at, PointerButton::Secondary);
    assert_eq!(
        menu(&ctx)[..3],
        ["Add settlement here", "Edit settlements", "Frame"]
    );
    press(
        &ctx,
        &mut core,
        middle(&ctx, "Add settlement here"),
        PointerButton::Primary,
    );
    let p = until(&ctx, &mut core, |p| {
        p["waiting"] == false && p["selected"]["row"] == 2
    });
    assert_eq!(p["node"], id.0);
    let rows = rows_of(&core, id);
    assert_eq!(rows.len(), 3);
    assert_eq!(core.app().history.undo_label(), Some("Add settlement"));
    // it is where the click was
    let mark = middle(&ctx, "Place 3");
    assert!(mark.distance(at) < 2.0, "{mark} {at}");

    // on a place the menu is about this place
    core.app_mut().queue(Action::Tool(Tool::Navigate));
    frames(&ctx, &mut core, 3);
    press(&ctx, &mut core, at, PointerButton::Secondary);
    assert_eq!(menu(&ctx)[..2], ["Edit settlement", "Edit settlements"]);
    press(
        &ctx,
        &mut core,
        middle(&ctx, "Edit settlement"),
        PointerButton::Primary,
    );
    until(&ctx, &mut core, |p| p["selected"]["row"] == 2);
    assert_eq!(rows_of(&core, id).len(), 3);
}

#[test]
fn a_click_that_waits_ends_with_the_tool() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    let at = view(&ctx).center() + vec2(-150.0, 60.0);
    press(&ctx, &mut core, at, PointerButton::Secondary);
    press(
        &ctx,
        &mut core,
        middle(&ctx, "Add settlement here"),
        PointerButton::Primary,
    );
    core.app_mut().queue(Action::Tool(Tool::Navigate));
    frames(&ctx, &mut core, 20);
    start(&ctx, &mut core, id);
    frames(&ctx, &mut core, 5);
    assert_eq!(places(&mut core)["waiting"], false);
}

#[test]
fn the_menu_takes_the_selected_node_then_the_shown_one() {
    let ctx = Context::default();
    let (mut core, first) = core(&ctx);
    let g = &mut core.app_mut().doc.project.graph;
    let second = g.add_node(NodeDoc::new(SETTLEMENTS));
    let noise = *g.nodes.keys().next().unwrap();
    let after = g.add_node(NodeDoc::new(SETTLEMENTS));
    g.nodes.get_mut(&after).unwrap().type_id = "trial.noise".into();
    g.edges.push(Edge {
        from: PortRef::new(second, "height"),
        to: PortRef::new(after, "height"),
        slot: 0,
    });
    core.app_mut().selection.select(first);
    assert_eq!(node_for_menu(core.app()), Some(first));
    core.app_mut().selection.select(noise);
    core.app_mut().pinned = Some(PortRef::new(after, "height"));
    assert_eq!(node_for_menu(core.app()), Some(second));
    core.app_mut().pinned = Some(PortRef::new(noise, "height"));
    assert_eq!(node_for_menu(core.app()), Some(first));
    for id in [first, second] {
        core.app_mut().doc.project.graph.nodes.remove(&id);
    }
    assert_eq!(node_for_menu(core.app()), None);
    key(&ctx, &mut core, Key::Escape);
}

/// Types `text` in the field `label` of the card, and stays in the field.
fn type_in(ctx: &Context, core: &mut AppCore, label: &str, text: &str) {
    press(ctx, core, middle(ctx, label), PointerButton::Primary);
    let all = Event::Key {
        key: Key::A,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    run(ctx, core, vec![all]);
    run(ctx, core, vec![Event::Text(text.into())]);
}

/// The click ends the typing: both edits come in one frame. The first one changes the order of the
/// rows, because the town comes first in the result.
#[test]
fn a_click_in_the_card_keeps_the_typed_number() {
    let town = What::Kind(Kind::Town);
    let cases = [
        ("Turn", "45", "New look", What::People(300.0), 45.0, 1),
        ("People", "700", "New look", What::People(700.0), 0.0, 1),
        ("Turn", "45", "Town", town, 45.0, 0),
    ];
    for (field, text, button, what, turn, look) in cases {
        let ctx = Context::default();
        let (mut core, id) = core(&ctx);
        start(&ctx, &mut core, id);
        let mark = middle(&ctx, "Place 1");
        press(&ctx, &mut core, mark, PointerButton::Primary);
        let steps = core.app().history.len();
        type_in(&ctx, &mut core, field, text);
        press(
            &ctx,
            &mut core,
            middle(&ctx, button),
            PointerButton::Primary,
        );
        frames(&ctx, &mut core, 2);
        let rows = rows_of(&core, id);
        let case = format!("{field} {button}");
        let now = |r: &Row| (r.what, r.turn(), r.look());
        assert_eq!(now(&rows[0]), (what, turn, look), "{case}");
        assert_eq!(now(&rows[1]), (town, 0.0, 0), "{case}");
        assert_eq!(core.app().history.len(), steps + 2, "{case}");
        // the click was last
        let last = if button == "Town" {
            "Change settlement"
        } else {
            button
        };
        assert_eq!(core.app().history.undo_label(), Some(last));
        let x = places(&mut core)["selected"]["x"].as_f64().unwrap();
        assert!((x - 8192.0).abs() < 1.0, "{case} {x}");
    }
}

/// Each click that waits gives a place, and each place is one undo step.
#[test]
fn all_clicks_wait_for_the_places() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    let middle_of_view = view(&ctx).center();
    let at = middle_of_view + vec2(-150.0, 60.0);
    press(&ctx, &mut core, at, PointerButton::Secondary);
    let steps = core.app().history.len();
    let add = middle(&ctx, "Add settlement here");
    // the next clicks come before the engine can have a result
    press(&ctx, &mut core, add, PointerButton::Primary);
    frames(&ctx, &mut core, 2);
    press(
        &ctx,
        &mut core,
        middle_of_view + vec2(-150.0, -60.0),
        PointerButton::Primary,
    );
    // on the ring of a place that waits: no second place
    press(&ctx, &mut core, at, PointerButton::Primary);
    until(&ctx, &mut core, |p| {
        p["waiting"] == false && p["ready"] == true
    });
    assert_eq!(rows_of(&core, id).len(), 4);
    assert_eq!(core.app().history.len(), steps + 2);
}

/// The cross is not drawn without the tool: the ground is free.
#[test]
fn a_deleted_place_is_free_ground_for_the_menu() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    start(&ctx, &mut core, id);
    let mark = middle(&ctx, "Place 1");
    let node = core.app_mut().doc.project.graph.nodes.get(&id).unwrap();
    let mut rows = rows::read(node.params.get("my_places").unwrap());
    rows[0].what = What::Deleted;
    let tx = set_param("Delete", id, "my_places", rows::write(&rows));
    core.app_mut().queue(Action::Apply(tx));
    until(&ctx, &mut core, |p| p["ready"] == true && p["deleted"] == 1);
    core.app_mut().queue(Action::Tool(Tool::Navigate));
    frames(&ctx, &mut core, 3);
    press(&ctx, &mut core, mark, PointerButton::Secondary);
    frames(&ctx, &mut core, 2);
    assert_eq!(menu(&ctx)[..2], ["Add settlement here", "Edit settlements"]);
    press(
        &ctx,
        &mut core,
        middle(&ctx, "Add settlement here"),
        PointerButton::Primary,
    );
    until(&ctx, &mut core, |p| {
        p["waiting"] == false && p["ready"] == true && p["places"] == 2
    });
    // the pointer takes the new place, not the cross under it
    key(&ctx, &mut core, Key::Escape);
    press(&ctx, &mut core, mark, PointerButton::Primary);
    let p = places(&mut core);
    assert_eq!(p["selected"]["deleted"], false, "{p}");
}

#[test]
fn a_place_at_the_edge_of_the_view_can_turn() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    start(&ctx, &mut core, id);
    let r = view(&ctx);
    // Shift-drag moves the view: the place comes near the top
    core.app_mut().queue(Action::Tool(Tool::Navigate));
    let mark = middle(&ctx, "Place 1");
    frames(&ctx, &mut core, 2);
    let top = Pos2::new(mark.x, r.top() + 50.0);
    drag(&ctx, &mut core, mark, top, Modifiers::SHIFT);
    start(&ctx, &mut core, id);
    frames(&ctx, &mut core, 2);
    let mark = middle(&ctx, "Place 1");
    assert!(mark.y < r.top() + 70.0, "{mark} {r}");
    press(&ctx, &mut core, mark, PointerButton::Primary);
    frames(&ctx, &mut core, 2);
    let turn = middle(&ctx, "Turn the settlement");
    assert!(r.contains(turn), "{turn}");
    drag(
        &ctx,
        &mut core,
        turn,
        turn + vec2(50.0, 0.0),
        Modifiers::NONE,
    );
    assert_eq!(core.app().history.undo_label(), Some("Turn settlement"));
    assert!(places(&mut core)["selected"]["turn"].as_f64().unwrap() > 0.0);
}

#[test]
fn a_very_large_place_gets_larger_with_a_drag_outward() {
    let ctx = Context::default();
    let (mut core, id) = core(&ctx);
    let node = core.app_mut().doc.project.graph.nodes.get_mut(&id).unwrap();
    let rows = [Row::new(DVec2::splat(8192.0), What::People(200_000.0))];
    node.params.set("my_places", rows::write(&rows));
    start(&ctx, &mut core, id);
    let mark = middle(&ctx, "Place 1");
    press(&ctx, &mut core, mark, PointerButton::Primary);
    let size = middle(&ctx, "Size of the settlement");
    let out = (size - mark).normalized() * 8.0;
    drag(&ctx, &mut core, size, size + out, Modifiers::NONE);
    let What::People(people) = rows_of(&core, id)[0].what else {
        panic!("a number")
    };
    assert!((400_000.0..1_000_000.0).contains(&people), "{people}");
}
