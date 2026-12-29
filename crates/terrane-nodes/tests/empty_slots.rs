//! An input that takes many wires keeps the number of an empty slot (version 1.1.3). When the
//! user removes the mask of layer 2, the mask of layer 3 stays on layer 3, with the settings of
//! layer 3. Before, all later masks moved one layer down and the last layer covered the map.
//!
//! The nodes run through the engine, directly and in tiles, because it is the engine that hands
//! the slot numbers to a node.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::Node;
use terrane_core::params::{ParamSpec, ParamValue, Params};
use terrane_core::registry::Registry;
use terrane_core::spec::{NodeSpec, OutputSpec};

static FLAT: NodeSpec = NodeSpec {
    params: &[
        ParamSpec::float("red", "Red", 0.0, 1.0, 0.0),
        ParamSpec::float("green", "Green", 0.0, 1.0, 0.0),
        ParamSpec::float("blue", "Blue", 0.0, 1.0, 0.0),
    ],
    outputs: &[OutputSpec::new("color", "Color", PortKind::Color)],
    ..NodeSpec::new("t.flat", "Flat", "t")
};
/// One colour everywhere: no installed node makes only that.
struct Flat;
impl Node for Flat {
    fn spec(&self) -> &'static NodeSpec {
        &FLAT
    }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let p = ctx.p();
        let rgba = [
            p.float32("red")?,
            p.float32("green")?,
            p.float32("blue")?,
            1.0,
        ];
        let region = ctx.region();
        let f = Field::from_fn(FieldKind::Color, region, |_, _, c| rgba[usize::from(c)]);
        ctx.set("color", f);
        Ok(())
    }
}

fn engine() -> Engine {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r.add(Flat);
    Engine::new(Arc::new(r), Budget::new(1 << 30))
}

fn node(g: &mut GraphDoc, type_id: &str, params: &[(&str, ParamValue)]) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    for (k, v) in params {
        n.params.set(*k, v.clone());
    }
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str), slot: u32) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot,
    })
    .unwrap();
}

/// A Constant node with this height and mask.
fn constant(g: &mut GraphDoc, height: f64, mask: f64) -> NodeId {
    let values = [
        ("height", ParamValue::Float(height)),
        ("mask", ParamValue::Float(mask)),
    ];
    node(g, "basic.constant", &values)
}

fn flat(g: &mut GraphDoc, [red, green, blue]: [f64; 3]) -> NodeId {
    let values = [
        ("red", ParamValue::Float(red)),
        ("green", ParamValue::Float(green)),
        ("blue", ParamValue::Float(blue)),
    ];
    node(g, "t.flat", &values)
}

fn item(values: &[(&str, ParamValue)]) -> Params {
    let mut p = Params::new();
    for (k, v) in values {
        p.set(*k, v.clone());
    }
    p
}

/// The one value of each channel of `node.port`, the same from a small and from a larger
/// request (another region, so another set of cache keys).
fn value(engine: &Engine, g: &GraphDoc, node: NodeId, port: &str) -> Vec<f32> {
    let snap = GraphSnapshot::new(g.clone(), 0);
    let opts = EvalOpts::default();
    let at = |res: u32| -> Vec<f32> {
        let region = opts.world.grid_region(res);
        let target = PortRef::new(node, port);
        let d = engine
            .evaluate(&snap, &target, region, &opts, &CancelToken::new())
            .unwrap();
        let Data::Field(f) = d else {
            panic!("`{port}` is not a field");
        };
        let c = f.channels as usize;
        let first = f.data()[..c].to_vec();
        let flat = f
            .data()
            .chunks(c)
            .all(|p| p.iter().zip(&first).all(|(a, b)| (a - b).abs() < 1e-4));
        assert!(flat, "`{port}` is not constant");
        first
    };
    let small = at(32);
    let large = at(96);
    assert!(small.iter().zip(&large).all(|(a, b)| (a - b).abs() < 1e-4));
    small
}

const RED: [f64; 3] = [1.0, 0.0, 0.0];
const GREEN: [f64; 3] = [0.0, 1.0, 0.0];
const BLUE: [f64; 3] = [0.0, 0.0, 1.0];

/// Three full colours. The masks are in slots 0 and 2: layer 2 has no mask, layer 3 has a mask
/// of 0. The result is layer 2.
#[test]
fn color_layers_does_not_move_a_mask() {
    let mut g = GraphDoc::new();
    let layers = node(&mut g, "color.color_layers", &[]);
    let mut masks = Vec::new();
    for (slot, (color, mask)) in [(RED, 1.0), (GREEN, 1.0), (BLUE, 0.0)]
        .into_iter()
        .enumerate()
    {
        let c = flat(&mut g, color);
        wire(&mut g, (c, "color"), (layers, "layers"), slot as u32);
        masks.push(constant(&mut g, 0.0, mask));
    }
    let e = engine();
    wire(&mut g, (masks[0], "mask"), (layers, "layer_masks"), 0);
    wire(&mut g, (masks[2], "mask"), (layers, "layer_masks"), 2);
    let got = value(&e, &g, layers, "color");
    assert!(got[1] > 0.9 && got[2] < 0.1, "layer 2 is on top: {got:?}");

    // The same two masks in slots 0 and 1 are another graph with the same sources. The engine
    // still has the first result in its cache and must not give it again.
    let moved: Vec<Edge> = g
        .edges
        .iter()
        .filter(|e| e.to.port == "layer_masks" && e.slot == 2)
        .cloned()
        .collect();
    assert!(g.disconnect(&moved[0]));
    wire(&mut g, (masks[2], "mask"), (layers, "layer_masks"), 1);
    let got = value(&e, &g, layers, "color");
    assert!(got[2] > 0.9 && got[1] < 0.1, "layer 3 is on top: {got:?}");
}

/// A colour that has lost its wire does not give its settings and its mask to the next layer.
#[test]
fn color_layers_does_not_move_a_layer() {
    let mut g = GraphDoc::new();
    let hidden = item(&[("visible", ParamValue::Bool(false))]);
    let layers = node(
        &mut g,
        "color.color_layers",
        &[(
            "layers",
            ParamValue::List(vec![Params::new(), hidden, Params::new()]),
        )],
    );
    let red = flat(&mut g, RED);
    let none = constant(&mut g, 0.0, 0.0);
    let blue = flat(&mut g, BLUE);
    let full = constant(&mut g, 0.0, 1.0);
    wire(&mut g, (red, "color"), (layers, "layers"), 0);
    wire(&mut g, (blue, "color"), (layers, "layers"), 2);
    wire(&mut g, (none, "mask"), (layers, "layer_masks"), 1);
    wire(&mut g, (full, "mask"), (layers, "layer_masks"), 2);
    let got = value(&engine(), &g, layers, "color");
    assert!(got[2] > 0.9 && got[0] < 0.1, "layer 3 shows: {got:?}");
}

/// Slot 1 has no layer. Layer 3 keeps its own mask, its settings and its Coverage output.
#[test]
fn layer_stack_does_not_move_a_layer_or_a_mask() {
    let mut g = GraphDoc::new();
    let add = item(&[("mode", ParamValue::Enum("add".into()))]);
    let subtract = item(&[("mode", ParamValue::Enum("subtract".into()))]);
    let stack = node(
        &mut g,
        "compose.layer_stack",
        &[("layers", ParamValue::List(vec![add.clone(), subtract, add]))],
    );
    let low = constant(&mut g, 100.0, 0.5);
    let high = constant(&mut g, 40.0, 0.25);
    wire(&mut g, (low, "height"), (stack, "layers"), 0);
    wire(&mut g, (high, "height"), (stack, "layers"), 2);
    wire(&mut g, (high, "mask"), (stack, "layer_masks"), 2);
    let e = engine();
    assert_eq!(value(&e, &g, stack, "height"), [110.0]);
    assert_eq!(value(&e, &g, stack, "coverage_0"), [1.0]);
    assert_eq!(value(&e, &g, stack, "coverage_1"), [0.0]);
    assert_eq!(value(&e, &g, stack, "coverage_2"), [0.25]);
}

/// More has wires in slots 0 and 2. Index 3 is slot 0 and index 5 is slot 2.
#[test]
fn switch_does_not_move_a_wire_of_more() {
    let mut g = GraphDoc::new();
    let switch = node(&mut g, "basic.switch", &[]);
    let a = constant(&mut g, 1.0, 0.0);
    let first = constant(&mut g, 3.0, 0.0);
    let second = constant(&mut g, 4.0, 0.0);
    let third = constant(&mut g, 5.0, 0.0);
    wire(&mut g, (a, "height"), (switch, "a"), 0);
    wire(&mut g, (first, "height"), (switch, "more"), 0);
    wire(&mut g, (second, "height"), (switch, "more"), 2);
    wire(&mut g, (third, "height"), (switch, "more"), 3);
    let e = engine();
    let mut pick = |index: i64| {
        let n = g.nodes.get_mut(&switch).unwrap();
        n.params.set("index", ParamValue::Int(index));
        value(&e, &g, switch, "height")[0]
    };
    assert_eq!(pick(3), 3.0);
    // the empty slot gives the next wire
    assert_eq!(pick(4), 4.0);
    assert_eq!(pick(5), 4.0);
    assert_eq!(pick(6), 5.0);
    assert_eq!(pick(20), 5.0);
}

/// A file from another program can have all its wires in slot 0. They still are three layers.
#[test]
fn wires_with_the_same_slot_take_one_slot_after_the_other() {
    let mut g = GraphDoc::new();
    let stack = node(&mut g, "compose.layer_stack", &[]);
    for height in [1.0, 10.0, 100.0] {
        let c = constant(&mut g, height, 0.0);
        g.edges.push(Edge {
            from: PortRef::new(c, "height"),
            to: PortRef::new(stack, "layers"),
            slot: 0,
        });
    }
    let snap = GraphSnapshot::new(g.clone(), 0);
    let slots: Vec<u32> = snap
        .input_slots(stack, "layers")
        .into_iter()
        .map(|(s, _)| s)
        .collect();
    assert_eq!(slots, [0, 1, 2]);
    assert_eq!(value(&engine(), &g, stack, "height"), [111.0]);
}
