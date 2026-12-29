//! A wire on an input that has one, on the real `AppCore` with every installed pack: the text at
//! the pointer, the drop and its bar "Combine | Replace", Shift, the card menu, and the clean-up
//! when a source goes. The rules have their own tests in `terrane-app-core::wiring::combine`.

mod common;

use std::path::Path;

use common::*;
use egui::Context;
use serde_json::{Value, json};
use terrane_app_core::automation::state_json;
use terrane_app_core::core::AppCore;
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, GraphDoc, GraphPatch, NodeDoc, PortRef};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_panel_graph::ops::plan_connect;
use terrane_ui_kit::hit::{HitRegistry, HitRole};

/// Landform (0) feeds Hydraulic Erosion (2); two more grounds (1 and 3) have no wire.
fn grounds(dir: &Path, ctx: &Context) -> AppCore {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut c = core(dir, r);
    let mut p = Project::new("Combine");
    let at = [
        ("landform.landform", [0.0, 0.0]),
        ("basic.noise", [-240.0, 0.0]),
        ("erosion.hydraulic_erosion", [320.0, 0.0]),
        ("basic.noise", [-480.0, 0.0]),
    ];
    for (t, pos) in at {
        let mut n = NodeDoc::new(t);
        n.pos = pos;
        p.graph.add_node(n);
    }
    let ids: Vec<_> = p.graph.nodes.keys().copied().collect();
    p.graph
        .connect(Edge {
            from: PortRef::new(ids[0], "height"),
            to: PortRef::new(ids[2], "height"),
            slot: 0,
        })
        .expect("a wire");
    c.app_mut()
        .replace_document(Document::from_project(p, None));
    for _ in 0..4 {
        frame(ctx, &mut c, window());
    }
    c
}

fn run(ctx: &Context, c: &mut AppCore, out: &Path, text: &str) {
    let mut r = runner(text, out);
    let (code, h) = drive(ctx, c, &mut r, 3000);
    assert_eq!(code, 0, "{:#?}\n{:?}", h.log, r.failure());
}

fn probe(c: &mut AppCore) -> Value {
    state_json(c, false)["panels"]["graph"]["combine"].clone()
}

/// The types of the graph, in the order of the node ids.
fn types(c: &AppCore) -> Vec<String> {
    let nodes = c.app().doc.project.graph.nodes.values();
    nodes.map(|n| n.type_id.clone()).collect()
}

/// The wires as `from>to`, sorted.
fn wires(c: &AppCore) -> Vec<String> {
    let edges = c.app().doc.project.graph.edges.iter();
    let text = |e: &Edge| format!("{}>{}:{}", e.from.node.0, e.to.node.0, e.to.port);
    let mut v: Vec<String> = edges.map(text).collect();
    v.sort();
    v
}

const DROP: &str = r#"{"drag": {"from": {"node": 1, "port": "out:height"}, "to": {"node": 2, "port": "in:height"}}}
{"wait": {"frames": 4}}
"#;

#[test]
fn a_drop_keeps_both_and_the_bar_takes_the_other_choice_in_the_same_undo_step() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = grounds(d.path(), &ctx);
    run(&ctx, &mut c, d.path(), DROP);
    assert_eq!(types(&c)[4], "compose.layer_stack");
    assert_eq!(wires(&c), ["0>4:base", "1>4:layers", "4>2:height"]);
    let p = probe(&mut c);
    assert_eq!((&p["bar"], &p["node"]), (&json!("combine"), &json!(4)));
    // both buttons are large enough, under the new card, and the present one is marked
    let reg = HitRegistry::frame(&ctx);
    let card = reg.node(4).expect("the new card is in view").rect;
    for (name, value) in [("Combine", "on"), ("Replace", "off")] {
        let b = reg.by_label(name).expect("a button of the bar");
        assert_eq!(b.role, HitRole::Button);
        assert_eq!(b.value.as_deref(), Some(value), "{name}");
        assert!(b.rect.width() >= 44.0 && b.rect.height() >= 44.0);
        assert!(b.rect.top() >= card.bottom() - 1.0);
    }
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Replace", "role": "button"}}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/combine/bar", "eq": "replace"}, {"state": "/panels/graph/combine/node", "eq": 2}]}}
"#,
    );
    assert_eq!(wires(&c), ["1>2:height"]);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Combine", "role": "button"}}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 5}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/combine/bar", "eq": "combine"}]}}
{"key": "Ctrl+Z"}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/history/can_undo", "eq": false}, {"state": "/panels/graph/combine/bar", "eq": null}]}}
"#,
    );
    assert_eq!(wires(&c), ["0>2:height"]);
}

#[test]
fn the_text_at_the_pointer_says_what_the_drop_does_and_shift_replaces() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = grounds(d.path(), &ctx);
    let hold = r#"{"drag": {"from": {"node": 1, "port": "out:height"}, "to": {"node": 2, "port": "in:height"}, "hold": true}}
{"wait": {"frames": 2}}
{"assert": {"all": [{"state": "/panels/graph/combine/label/0", "eq": "Combine with Landform"}, {"state": "/panels/graph/combine/label/1", "eq": "Shift: replace"}, {"state": "/history/len", "eq": 0}]}}
"#;
    run(&ctx, &mut c, d.path(), hold);
    // with Shift the text is another one, and the drop does what it said
    let on_shift = r#"{"drag": {"from": {"node": 1, "port": "out:height"}, "to": {"node": 2, "port": "in:height"}, "hold": true, "modifiers": ["shift"]}}
{"wait": {"frames": 2}}
{"assert": {"all": [{"state": "/panels/graph/combine/label", "eq": ["Replaces Landform"]}, {"state": "/history/len", "eq": 0}]}}
{"drag": {"to": {"node": 2, "port": "in:height"}, "modifiers": ["shift"]}}
{"wait": {"frames": 3}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/combine/bar", "eq": "replace"}, {"state": "/panels/graph/combine/label", "eq": []}]}}
"#;
    let ctx = Context::default();
    let mut c = grounds(d.path(), &ctx);
    run(&ctx, &mut c, d.path(), on_shift);
    assert_eq!(wires(&c), ["1>2:height"]);
}

#[test]
fn a_third_wire_is_one_more_layer_and_a_deleted_source_leaves_no_gap() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = grounds(d.path(), &ctx);
    run(&ctx, &mut c, d.path(), DROP);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"label": "Frame All", "role": "button"}}
{"wait": {"frames": 4}}
{"drag": {"from": {"node": 3, "port": "out:height"}, "to": {"node": 2, "port": "in:height"}}}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 5}, {"state": "/history/len", "eq": 2}, {"state": "/panels/graph/combine/node", "eq": 4}]}}
{"action": "graph.select", "args": {"nodes": [1]}}
{"wait": {"frames": 2}}
{"assert": {"state": "/panels/graph/combine/bar", "eq": null}}
{"action": "edit.delete"}
{"wait": {"frames": 3}}
{"assert": {"state": "/doc/nodes", "eq": 4}}
"#,
    );
    let layers: Vec<(u64, u32)> = c
        .app()
        .doc
        .project
        .graph
        .edges
        .iter()
        .filter(|e| e.to.port == "layers")
        .map(|e| (e.from.node.0, e.slot))
        .collect();
    assert_eq!(layers, [(3, 0)], "the layer above moved down");
}

#[test]
fn the_keyboard_combines_from_the_card_menu_and_changes_the_choice() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = grounds(d.path(), &ctx);
    run(
        &ctx,
        &mut c,
        d.path(),
        r#"{"click": {"node": 2, "uv": [0.5, 0.06]}}
{"wait": {"frames": 3}}
{"key": "Shift+F10"}
{"wait": {"until": {"target": {"label": "Combine input", "role": "menu_item"}}}, "timeout": 5}
{"click": {"label": "Combine input", "role": "menu_item"}}
{"wait": {"until": {"target": {"label": "Height", "role": "menu_item"}}}, "timeout": 5}
{"click": {"label": "Height", "role": "menu_item"}}
{"wait": {"until": {"target": {"label": "Noise: Height", "role": "menu_item"}}}, "timeout": 5}
{"click": {"label": "Noise: Height", "role": "menu_item"}}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 5}, {"state": "/history/len", "eq": 1}]}}
{"wait": {"until": {"target": {"label": "Combine", "role": "button"}, "focused": true}}, "timeout": 5}
{"key": "ArrowRight"}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 4}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/combine/bar", "eq": "replace"}]}}
{"key": "ArrowLeft"}
{"wait": {"frames": 4}}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 5}, {"state": "/history/len", "eq": 1}, {"state": "/panels/graph/combine/bar", "eq": "combine"}]}}
"#,
    );
}

/// A mask goes to the layer that has none, not to a slot after the last mask.
#[test]
fn a_dropped_mask_goes_to_a_layer_without_one() {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let mut g = GraphDoc::new();
    let mut add = |t: &str| g.add_node(NodeDoc::new(t));
    let colors = [add("color.palette_map"), add("color.palette_map")];
    let masks = [add("datamaps.slope"), add("basic.band_select")];
    let to = add("color.color_layers");
    let mut wire = |from: PortRef, port: &str, slot: u32| {
        let to = PortRef::new(to, port);
        g.connect(Edge { from, to, slot }).unwrap();
    };
    for (slot, n) in (0..).zip(colors) {
        wire(PortRef::new(n, "color"), "layers", slot);
    }
    wire(PortRef::new(masks[0], "mask"), "layer_masks", 1);
    let drop = PortRef::new(to, "layer_masks");
    let plan = plan_connect(&g, &reg, &PortRef::new(masks[1], "mask"), &drop).unwrap();
    GraphPatch { ops: plan.ops }.apply(&mut g).unwrap();
    let into = g.edges.iter().filter(|e| e.to == drop);
    let mut slots: Vec<u32> = into.map(|e| e.slot).collect();
    slots.sort_unstable();
    assert_eq!(slots, [0, 1]);
}
