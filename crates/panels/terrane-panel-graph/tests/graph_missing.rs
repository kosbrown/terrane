//! The line "Missing: ..." under the selected card and its button, on the real `AppCore` with
//! every installed pack: Ask, Always and Never, the choice between two equal nodes, what only
//! the user can give, the message when the line has no place, and the lesson, which has none.

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::*;
use egui::{Context, Event, Modifiers, PointerButton, RawInput};
use serde_json::{Value, json};
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::automation::state_json;
use terrane_app_core::core::AppCore;
use terrane_app_core::engine_bridge::EngineBridge;
use terrane_app_core::panel::PanelId;
use terrane_app_core::state::document::Document;
use terrane_app_core::state::prefs::MissingNodes;
use terrane_app_core::wiring::AddRules;
use terrane_core::graph::{Edge, GraphPatch, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::ops::{self, Pending};
use terrane_ui_kit::hit::{HitRegistry, HitRole};

const TINT: &str = "color.water_tint";

/// A core with every pack on a document with these nodes, `selected` one of them.
fn at(dir: &Path, ctx: &Context, nodes: &[(&str, [f32; 2])], selected: Option<u64>) -> AppCore {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut c = core(dir, r);
    let mut p = Project::new("Missing");
    for (t, pos) in nodes {
        let mut n = NodeDoc::new(t);
        n.pos = *pos;
        p.graph.add_node(n);
    }
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    frame(ctx, &mut c, window());
    if let Some(n) = selected {
        c.app_mut().selection.select(NodeId(n));
    }
    frames(ctx, &mut c, 3);
    c
}

fn frames(ctx: &Context, c: &mut AppCore, n: usize) {
    for _ in 0..n {
        frame(ctx, c, window());
    }
}

fn hints(c: &mut AppCore) -> Value {
    state_json(c, false)["panels"]["graph"]["hints"].clone()
}

fn run(ctx: &Context, c: &mut AppCore, out: &Path, text: &str) {
    let mut r = runner(text, out);
    let (code, h) = drive(ctx, c, &mut r, 2000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}

/// The types of the graph, in the order of the node ids.
fn types(c: &AppCore) -> Vec<String> {
    let nodes = c.app().doc.project.graph.nodes.values();
    nodes.map(|n| n.type_id.clone()).collect()
}

fn complete(c: &AppCore) -> bool {
    let app = c.app();
    app.doc.project.graph.check(app.registry()).is_empty()
}

#[test]
fn ask_shows_the_line_and_one_click_makes_the_node_complete() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = at(d.path(), &ctx, &[(TINT, [0.0, 0.0])], Some(0));
    let h = hints(&mut c);
    assert_eq!(h["missing"], json!("Missing: Color, Water Depth."));
    assert_eq!(h["missing_buttons"], json!(["Add 3 missing nodes"]));
    let reg = HitRegistry::frame(&ctx);
    let button = reg.by_label("Add 3 missing nodes").expect("the button");
    assert!(button.rect.height() >= 44.0 && button.rect.width() >= 44.0);
    let card = reg.node(0).expect("the card").rect;
    assert!(button.rect.top() >= card.bottom() - 1.0, "under the card");
    // the pointer on the button shows the wires that it makes, and changes nothing
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"scroll": {"at": {"label": "Add 3 missing nodes", "role": "button"}, "delta": [0, 0]}, "comment": "only moves the pointer"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/panels/graph/hints/ghosts", "contains": "missing:color"}, {"state": "/doc/nodes", "eq": 1}, {"state": "/history/len", "eq": 0}]}}
{"click": {"label": "Add 3 missing nodes", "role": "button"}}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/history/len", "eq": 1}, {"state": "/history/undo_label", "eq": "Add missing nodes"}, {"state": "/selection/nodes", "eq": [0]}, {"state": "/panels/graph/hints/missing", "eq": null}]}}
"#,
    );
    assert!(complete(&c));
    // the graph shows the selected node and all the new ones
    let reg = HitRegistry::frame(&ctx);
    let pane = reg.pane("editor").expect("the graph").rect;
    let card = reg.node(0).expect("the selected card").rect;
    assert!(pane.contains(card.center_top()), "{card:?} in {pane:?}");
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"key": "Ctrl+Z"}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 1}, {"state": "/panels/graph/hints/missing", "eq": "Missing: Color, Water Depth."}]}}
"#,
    );
}

#[test]
fn the_line_belongs_to_its_own_setting() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = at(d.path(), &ctx, &[(TINT, [0.0, 0.0])], Some(0));
    // the hints off: the line stays, the chips go
    c.app_mut().prefs.ui.graph_hints = false;
    frames(&ctx, &mut c, 3);
    let h = hints(&mut c);
    assert_eq!(h["missing_buttons"], json!(["Add 3 missing nodes"]));
    assert_eq!((&h["chips"], &h["connect_chips"]), (&json!([]), &json!([])));
    // Never: no line, but the card menu has the command
    c.app_mut().prefs.ui.add_missing = MissingNodes::Never;
    frames(&ctx, &mut c, 3);
    assert_eq!(hints(&mut c)["missing"], Value::Null);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 0, "uv": [0.5, 0.06]}, "button": "right"}
{"wait": {"frames": 3}}
{"click": {"label": "Add missing nodes", "role": "menu_item"}}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/history/len", "eq": 1}]}}
"#,
    );
    // a lesson says itself what to do
    let mut c = at(d.path(), &ctx, &[(TINT, [0.0, 0.0])], Some(0));
    c.app_mut().ui.lesson_running = true;
    frames(&ctx, &mut c, 3);
    assert_eq!(hints(&mut c)["missing"], Value::Null);
}

#[test]
fn always_adds_the_node_and_its_missing_nodes_in_one_step() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = at(
        d.path(),
        &ctx,
        &[("landform.landform", [0.0, 0.0])],
        Some(0),
    );
    c.app_mut().prefs.ui.add_missing = MissingNodes::Always;
    let tint = r#"{"key": "Tab"}
{"type": "Water Tint"}
{"wait": {"frames": 2}}
{"key": "Enter"}
{"wait": {"frames": 4}}
"#;
    // the pointer over the graph gives it the keys
    let point = r#"{"click": {"node": 0, "uv": [0.5, 0.06]}}
"#;
    run(&ctx, &mut c, d.path(), &format!("{point}{tint}"));
    assert_eq!(c.app().history.len(), 1, "one undo step");
    assert_eq!(
        c.app().history.undo_label(),
        Some("Add Water Tint and missing nodes")
    );
    assert!(types(&c).len() >= 4 && complete(&c), "{:?}", types(&c));
    let landforms = types(&c)
        .iter()
        .filter(|t| *t == "landform.landform")
        .count();
    assert_eq!(landforms, 1, "the ground of the graph is used");
    assert_eq!(c.app().selection.primary(), Some(NodeId(1)));
    // a node on an empty place stays loose, and the line says what it needs
    let n = types(&c).len();
    c.app_mut().selection.clear();
    let away = r#"{"click": {"pane": "editor", "uv": [0.97, 0.94]}}
"#;
    run(&ctx, &mut c, d.path(), &format!("{away}{tint}"));
    assert_eq!(types(&c).len(), n + 1);
    assert_eq!(
        hints(&mut c)["missing"],
        json!("Missing: Color, Water Depth.")
    );
}

#[test]
fn two_equal_nodes_are_a_choice_and_never_a_guess() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let nodes = [
        ("path.path", [0.0, 0.0]),
        ("path.path", [0.0, 400.0]),
        ("path.region_mask", [500.0, 0.0]),
    ];
    let mut c = at(d.path(), &ctx, &nodes, Some(2));
    // the choice belongs to the line, so it is there without the hints too
    for on in [true, false] {
        c.app_mut().prefs.ui.graph_hints = on;
        frames(&ctx, &mut c, 3);
        let h = hints(&mut c);
        assert_eq!(h["missing"], json!("Missing: Path."));
        assert_eq!(h["missing_buttons"], json!([]));
        assert_eq!(
            h["connect_chips"],
            json!(["0:out:path>2:in:path", "1:out:path>2:in:path"])
        );
    }
}

#[test]
fn what_only_the_user_has_gets_its_own_button() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let of = |t: &str| {
        let mut c = at(d.path(), &ctx, &[(t, [0.0, 0.0])], Some(0));
        let h = hints(&mut c);
        (h["missing"].clone(), h["missing_buttons"].clone())
    };
    assert_eq!(
        of("import.import"),
        (json!("Missing: File."), json!(["Choose file..."]))
    );
    assert_eq!(
        of("path.path"),
        (json!("Missing: Path."), json!(["Edit in viewport"]))
    );
    assert_eq!(
        of("paint.paint_mask"),
        (json!("Missing: Strokes."), json!(["Edit in viewport"]))
    );
    assert_eq!(of("basic.receive"), (json!("Missing: Channel."), json!([])));
    assert_eq!(
        of("route.road_network"),
        (json!("Missing: Towns."), json!(["Edit in viewport"]))
    );
    assert_eq!(of("landform.landform"), (Value::Null, Value::Null));
    // "Choose file..." opens the file browser
    let mut c = at(d.path(), &ctx, &[("import.import", [0.0, 0.0])], Some(0));
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Choose file...", "role": "button", "pane": "editor"}}
{"wait": {"frames": 3}}
"#,
    );
    let reg = HitRegistry::frame(&ctx);
    assert!(reg.by_label("Choose file").is_some(), "the file browser");
}

/// "Choose file...", a file and Open: the node has the file, in one undo step.
#[test]
fn a_chosen_file_goes_into_the_node() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = at(d.path(), &ctx, &[("import.import", [0.0, 0.0])], Some(0));
    // the browser starts in the folder of the document
    let file = d.path().join("hills.png");
    std::fs::write(&file, b"only the name is read here").unwrap();
    c.app_mut().doc.path = Some(d.path().join("isle.terrane"));
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Choose file...", "role": "button", "pane": "editor"}}
{"wait": {"frames": 3}}
{"click": {"label": "hills.png", "role": "row"}}
{"wait": {"frames": 2}}
{"click": {"label": "Open", "role": "button"}}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/history/len", "eq": 1}, {"state": "/panels/graph/hints/missing", "eq": null}]}}
"#,
    );
    let node = &c.app().doc.project.graph.nodes[&NodeId(0)];
    let files = |v: &ParamValue| matches!(v, ParamValue::FilePath(p) if Path::new(p) == file);
    assert!(
        node.params.iter().any(|(_, v)| files(v)),
        "{:?}",
        node.params
    );
}

/// The keyboard focus on the button shows the new wires as the pointer does.
#[test]
fn the_focus_on_the_button_shows_the_new_wires() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = at(d.path(), &ctx, &[(TINT, [0.0, 0.0])], Some(0));
    let shown = |c: &mut AppCore| hints(c)["ghosts"].to_string().contains("missing:color");
    assert!(!shown(&mut c));
    let reg = HitRegistry::frame(&ctx);
    let button = reg.by_label("Add 3 missing nodes").expect("the button");
    let id = button.id;
    ctx.memory_mut(|m| m.request_focus(id));
    frames(&ctx, &mut c, 3);
    assert!(shown(&mut c), "{}", hints(&mut c)["ghosts"]);
}

#[test]
fn without_a_place_for_the_line_the_message_has_the_button() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = at(d.path(), &ctx, &[], None);
    // names are hidden at this zoom, and so is the area under the card
    c.app_mut().queue(Action::InsertNode {
        type_id: "basic.blur".into(),
        pos: Some([0.0, 0.0]),
    });
    // cards on each side and below leave no place
    frames(&ctx, &mut c, 4);
    assert_eq!(hints(&mut c)["missing"], json!("Missing: Height."));
    let mut c = {
        let mut around = vec![("landform.landform", [-200.0, 100.0]); 1];
        for x in -2..=2 {
            around.push(("basic.noise", [f64::from(x) as f32 * 170.0, 220.0]));
        }
        at(d.path(), &ctx, &around, None)
    };
    c.app_mut().queue(Action::InsertNode {
        type_id: "color.water_tint".into(),
        pos: Some([0.0, 0.0]),
    });
    frames(&ctx, &mut c, 4);
    assert_eq!(hints(&mut c)["missing"], Value::Null, "no place");
    let text = state_json(&mut c, false)["toasts"].to_string();
    assert!(
        text.contains("Not connected: Color, Water Depth."),
        "{text}"
    );
    let button = r#"{"click": {"label": "Add 2 missing nodes", "role": "button"}}
{"wait": {"frames": 4}}
{"assert": {"state": "/history/undo_label", "eq": "Add missing nodes"}}
"#;
    run(&ctx, &mut c, d.path(), button);
}

/// Without a place for the line, the message has each button of it: also those for what only the
/// user can give.
#[test]
fn the_message_has_the_button_for_a_file_and_for_a_tool() {
    let d = tempfile::tempdir().unwrap();
    for (type_id, text, label) in [
        ("import.import", "Missing: File.", "Choose file..."),
        ("path.path", "Missing: Path.", "Edit in viewport"),
    ] {
        let ctx = Context::default();
        let mut c = at(d.path(), &ctx, &[("landform.landform", [0.0, 0.0])], None);
        // names are hidden at this zoom, and so is the area under the card
        let out = r#"{"scroll": {"at": {"pane": "editor"}, "delta": [0, -3000], "modifiers": ["ctrl"]}}
{"wait": {"frames": 10}}
{"assert": {"state": "/panels/graph/zoom", "lt": 50}}
"#;
        run(&ctx, &mut c, d.path(), out);
        c.app_mut().queue(Action::InsertNode {
            type_id: type_id.into(),
            pos: Some([400.0, 0.0]),
        });
        frames(&ctx, &mut c, 4);
        assert_eq!(hints(&mut c)["missing"], Value::Null, "{type_id}: no place");
        let toasts = state_json(&mut c, false)["toasts"].to_string();
        assert!(toasts.contains(text), "{toasts}");
        // another selection: the button works on the node of the message
        c.app_mut().queue(Action::Select(vec![NodeId(0)]));
        frames(&ctx, &mut c, 2);
        let reg = HitRegistry::frame(&ctx);
        let mut all = reg.entries().iter();
        let button = all.find(|e| e.label == label && e.role == HitRole::Button);
        let at = button.expect(label).center();
        let click = format!(
            "{{\"click\": {{\"pos\": [{}, {}]}}}}\n{{\"wait\": {{\"frames\": 4}}}}\n",
            at.x, at.y
        );
        run(&ctx, &mut c, d.path(), &click);
        assert_eq!(c.app().selection.primary(), Some(NodeId(1)), "{type_id}");
        if label == "Choose file..." {
            let reg = HitRegistry::frame(&ctx);
            assert!(reg.by_label("Choose file").is_some(), "the file browser");
        } else {
            // the viewport panel, which this test does not have, takes the action
            let inbox = c.app_mut().take_panel_actions(PanelId("viewport"));
            let labels: Vec<String> = inbox.iter().map(|a| a.label()).collect();
            assert_eq!(labels, [Action::Tool(Tool::Path).label()]);
        }
    }
}

/// With Always, a node that goes into a wire, and one from a dropped wire or a chip, comes with
/// the nodes that it needs, in one step.
#[test]
fn always_works_for_each_way_to_add_a_node() {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut p = Project::new("Always");
    let land = p.graph.add_node(NodeDoc::new("landform.landform"));
    let map = p.graph.add_node(NodeDoc::new("color.palette_map"));
    let out = p.graph.add_node(NodeDoc::new("basic.output"));
    for (from, to) in [
        ((land, "height"), (map, "value")),
        ((map, "color"), (out, "color")),
    ] {
        let (from, to) = (PortRef::new(from.0, from.1), PortRef::new(to.0, to.1));
        p.graph.connect(Edge { from, to, slot: 0 }).unwrap();
    }
    let color = p.graph.incoming(out)[0].clone();
    let rules = AddRules {
        mode: MissingNodes::Always,
        line: true,
        world: p.world.rect,
    };
    let g = &p.graph;
    for pending in [
        Pending::Wire(color.clone()),
        Pending::FromOutput(color.from.clone()),
        Pending::FromInput(color.to.clone()),
        Pending::Node(map),
    ] {
        let mut plan = ops::plan_add(g, &reg, TINT, [600.0, 0.0], &pending).unwrap();
        let start = ops::start_nodes(g, &pending).unwrap();
        let (added, _) = ops::connect_inputs(g, &reg, &mut plan, &start, &rules);
        assert!(!added.is_empty(), "{pending:?}: the water is missing");
        assert!(plan.label.ends_with("and missing nodes"), "{}", plan.label);
        let mut after = g.clone();
        let patch = GraphPatch { ops: plan.ops };
        let undo = patch.apply(&mut after).unwrap();
        let open = after.check(&reg);
        assert!(open.is_empty(), "{pending:?}: {open:?}");
        undo.apply(&mut after).unwrap();
        assert_eq!(after.nodes, g.nodes, "{pending:?}: one undo takes all away");
    }
}

#[test]
fn insert_with_add_missing_is_one_step() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = at(d.path(), &ctx, &[], None);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"action": "graph.insert", "args": {"type_id": "color.water_tint", "pos": [900.0, 0.0], "add_missing": true}}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/history/len", "eq": 1}, {"state": "/history/undo_label", "eq": "Add Water Tint and missing nodes"}, {"state": "/selection/nodes", "eq": [0]}]}}
{"action": "graph.insert", "args": {"type_id": "color.water_tint", "pos": [900.0, 800.0]}}
{"wait": {"frames": 3}}
{"assert": {"state": "/doc/nodes", "eq": 5}}
"#,
    );
}

/// The preview fails while the user clicks in the card menu: the menu then has one more item
/// ("Why it failed") above the clicked one, and the click must not be lost or go to another item.
#[test]
fn a_result_that_comes_during_a_click_does_not_change_the_menu() {
    let ev = |pos, button, pressed| Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::default(),
    };
    let d = tempfile::tempdir().unwrap();
    // the result comes before the pointer moves to the item, before the press, before the release
    for when in 0..3 {
        let ctx = Context::default();
        let nodes = [(TINT, [0.0, 0.0]), ("landform.landform", [0.0, 500.0])];
        let mut c = at(d.path(), &ctx, &nodes, Some(0));
        // the preview does not run the card first, so that it has no failure
        c.app_mut().pinned = Some(PortRef::new(NodeId(1), "height"));
        c.app_mut().bridge = EngineBridge::new(c.app().registry().clone());
        c.app_mut().schedule_preview(false);
        assert!(c.app_mut().run_until_idle(Duration::from_secs(60)));
        frames(&ctx, &mut c, 3);
        assert!(c.app().failure_of(NodeId(0)).is_none());
        let card = HitRegistry::frame(&ctx).node(0).expect("the card").rect;
        let on_card = card.center_top() + egui::vec2(0.0, 10.0);
        let input = |events| RawInput { events, ..window() };
        for pressed in [true, false] {
            let press = ev(on_card, PointerButton::Secondary, pressed);
            let events = vec![Event::PointerMoved(on_card), press];
            frame(&ctx, &mut c, input(events));
        }
        frames(&ctx, &mut c, 3);
        let reg = HitRegistry::frame(&ctx);
        assert!(reg.by_label("Why it failed").is_none(), "no failure yet");
        let item = reg.by_label("Add missing nodes").expect("the item");
        let to = item.center();
        let steps = [
            Event::PointerMoved(to),
            ev(to, PointerButton::Primary, true),
            ev(to, PointerButton::Primary, false),
        ];
        for (step, event) in steps.into_iter().enumerate() {
            if step == when {
                let app = c.app_mut();
                app.pinned = Some(PortRef::new(NodeId(0), "color"));
                app.schedule_preview(false);
                app.end_frame();
                let end = Instant::now() + Duration::from_secs(60);
                while !app.bridge.has_waiting_results() {
                    assert!(Instant::now() < end, "no result came");
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            frame(&ctx, &mut c, input(vec![event]));
        }
        frames(&ctx, &mut c, 3);
        assert!(c.app().doc.project.graph.nodes.len() > 2, "{when}");
        assert_eq!(c.app().history.undo_label(), Some("Add missing nodes"));
    }
}
