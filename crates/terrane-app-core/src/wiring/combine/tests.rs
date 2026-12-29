//! The rules for a second wire on the real nodes. A graph is written as named nodes
//! (`name=type`) and wires (`name:port -> name:port`, with `#slot` for an input that takes many).

use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::GraphSnapshot;
use terrane_core::project::format::Project;

use super::*;
use crate::wiring::tests::registry;

struct Test {
    reg: Registry,
    g: GraphDoc,
    names: Vec<String>,
}

fn port(s: &str) -> (&str, &str, u32) {
    let (name, rest) = s.split_once(':').expect("name:port");
    let (port, slot) = rest.split_once('#').unwrap_or((rest, "0"));
    (name, port, slot.parse().expect("slot"))
}

impl Test {
    fn new(nodes: &[&str], wires: &[&str]) -> Self {
        let mut t = Self {
            reg: registry(),
            g: GraphDoc::new(),
            names: Vec::new(),
        };
        for (i, n) in nodes.iter().enumerate() {
            let (name, type_id) = n.split_once('=').expect("name=type");
            assert!(t.reg.spec(type_id).is_some(), "{type_id}");
            let mut doc = NodeDoc::new(type_id);
            doc.pos = [i as f32 * 240.0, 0.0];
            t.g.add_node(doc);
            t.names.push(name.into());
        }
        for w in wires {
            let (from, to) = w.split_once(" -> ").expect("a wire");
            let slot = port(to).2;
            let (from, to) = (t.at(from), t.at(to));
            let spec = |p: &PortRef| t.reg.spec(&t.g.nodes[&p.node].type_id).unwrap();
            assert!(spec(&from).output(&from.port).is_some(), "{w}");
            assert!(all_inputs(spec(&to)).any(|i| i.id == to.port), "{w}");
            t.g.connect(Edge { from, to, slot }).expect("test wire");
        }
        t
    }

    fn id(&self, name: &str) -> NodeId {
        let i = self.names.iter().position(|n| n == name);
        NodeId(i.unwrap_or_else(|| panic!("no {name}")) as u64)
    }

    fn at(&self, s: &str) -> PortRef {
        let (name, port, _) = port(s);
        PortRef::new(self.id(name), port)
    }

    fn plan(&self, from: &str, to: &str, choice: Choice) -> Result<CombinePlan, String> {
        combine_plan(&self.g, &self.reg, &self.at(from), &self.at(to), choice)
    }

    /// Run a drop; undo must give the graph before it. New nodes get the names `new`, ….
    fn drop(&mut self, from: &str, to: &str) -> CombinePlan {
        self.choose(from, to, Choice::Auto)
    }

    fn choose(&mut self, from: &str, to: &str, choice: Choice) -> CombinePlan {
        let plan = self.plan(from, to, choice).expect("a plan");
        self.run(plan.ops.clone());
        plan
    }

    fn run(&mut self, ops: Vec<GraphOp>) {
        let before = self.g.clone();
        let undo = GraphPatch { ops }
            .apply(&mut self.g)
            .expect("the plan fits");
        let mut back = self.g.clone();
        undo.apply(&mut back).expect("undo");
        assert_eq!(
            (&back.nodes, sorted(&back)),
            (&before.nodes, sorted(&before))
        );
        while (self.names.len() as u64) < self.g.next_id {
            let new = self.names.iter().filter(|n| n.starts_with("new")).count();
            self.names.push(match new {
                0 => "new".into(),
                n => format!("new{}", n + 1),
            });
        }
    }

    /// Remove nodes and wires, then clean up.
    fn cut(&mut self, nodes: &[&str], wires: &[&str]) {
        let mut ops: Vec<GraphOp> = Vec::new();
        for w in wires {
            let (from, to) = w.split_once(" -> ").expect("a wire");
            ops.push(GraphOp::Disconnect(Edge {
                from: self.at(from),
                to: self.at(to),
                slot: port(to).2,
            }));
        }
        let gone = nodes.iter().map(|n| self.id(n));
        ops.extend(gone.map(|id| GraphOp::RemoveNode { id }));
        clean_up(&self.g, &self.reg, &mut ops);
        self.run(ops);
    }

    /// The wires into a node: `port#slot <- name:port`.
    fn fed(&self, name: &str) -> Vec<String> {
        let id = self.id(name);
        let text = |e: &&Edge| {
            let from = &self.names[e.from.node.0 as usize];
            format!("{}#{} <- {from}:{}", e.to.port, e.slot, e.from.port)
        };
        self.g.incoming(id).iter().map(text).collect()
    }

    /// The layers of a node: mode or blend and opacity.
    fn layers(&self, name: &str) -> Vec<(String, f64)> {
        let text = |i: &Params, id| match i.get(id) {
            Some(ParamValue::Enum(s)) => Some(s.clone()),
            _ => None,
        };
        let layer = |i: &Params| {
            let mode = text(i, "mode").or_else(|| text(i, "blend"));
            let opacity = match i.get("opacity") {
                Some(ParamValue::Float(o)) => *o,
                _ => f64::NAN,
            };
            (mode.unwrap_or_default(), (opacity * 100.0).round() / 100.0)
        };
        items(&self.g.nodes[&self.id(name)])
            .iter()
            .map(layer)
            .collect()
    }

    fn type_of(&self, name: &str) -> &str {
        &self.g.nodes[&self.id(name)].type_id
    }

    fn text(&self, plan: &CombinePlan) -> Vec<String> {
        combine_text(&self.g, &self.reg, plan)
    }

    fn picture(&self, port: &str) -> Field {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let engine = Engine::new(std::sync::Arc::new(reg), Budget::new(256 << 20));
        let snap = GraphSnapshot::new(self.g.clone(), 0);
        let opts = EvalOpts::default();
        let region = opts.world.grid_region(128);
        let d = engine.evaluate(&snap, &self.at(port), region, &opts, &CancelToken::new());
        match d.expect("a result") {
            Data::Field(f) => f.as_ref().clone(),
            _ => panic!("no picture"),
        }
    }
}

fn sorted(g: &GraphDoc) -> Vec<Edge> {
    let mut e = g.edges.clone();
    e.sort_by_key(|e| (e.to.clone(), e.slot, e.from.clone()));
    e
}

/// The mean difference of two pictures.
fn difference(a: &Field, b: &Field) -> f64 {
    let pairs = a.data().iter().zip(b.data());
    pairs.map(|(a, b)| f64::from((a - b).abs())).sum::<f64>() / a.data().len() as f64
}

fn enums(v: &str) -> ParamValue {
    ParamValue::Enum(v.into())
}

const TWO_COLORS: [&str; 5] = [
    "land=landform.landform",
    "a=color.palette_map",
    "b=color.palette_map",
    "c=color.palette_map",
    "out=basic.output",
];

#[test]
fn a_second_color_makes_color_layers_and_a_third_is_one_more_layer() {
    let mut t = Test::new(&TWO_COLORS, &["a:color -> out:color"]);
    let plan = t.plan("b:color", "out:color", Choice::Auto).unwrap();
    assert_eq!(plan.outcome, Outcome::New);
    assert!(plan.other && plan.gone.is_empty());
    assert_eq!(
        t.text(&plan),
        ["Combine with Palette Map", "Shift: replace"]
    );
    t.drop("b:color", "out:color");
    assert_eq!(t.type_of("new"), COLOR_LAYERS);
    assert_eq!(t.fed("new"), ["base#0 <- a:color", "layers#0 <- b:color"]);
    assert_eq!(t.fed("out"), ["color#0 <- new:color"]);
    assert_eq!(t.layers("new"), [("normal".into(), 0.5)]);

    let plan = t.plan("c:color", "out:color", Choice::Auto).unwrap();
    assert_eq!((plan.outcome, plan.node), (Outcome::Extended, t.id("new")));
    assert_eq!(
        t.text(&plan),
        ["Adds a layer to Color Layers", "Shift: replace"]
    );
    let nodes = t.g.nodes.len();
    t.drop("c:color", "out:color");
    assert_eq!(t.g.nodes.len(), nodes);
    let layers = [("normal".into(), 0.5), ("normal".into(), 0.33)];
    assert_eq!(t.layers("new"), layers);
    // the same color again
    let again = t.plan("b:color", "out:color", Choice::Auto);
    assert_eq!(again.unwrap_err(), "These ports are already connected.");
    // but Shift can still take one of them alone
    let plan = t.plan("b:color", "out:color", Choice::Replace).unwrap();
    assert_eq!(t.text(&plan), ["Replaces Color Layers"]);
}

/// A color that covers a part of the world lies over the full color, in each order.
#[test]
fn a_color_of_a_part_covers_its_part() {
    for (stain, mask) in [
        ("weather.mineral_staining", Some("stain")),
        ("weather.pigment_transport", Some("pigment")),
        ("life.plant_cover", None),
        ("life.rock_scatter", None),
        ("life.fragment_scatter", None),
    ] {
        let part = format!("part={stain}");
        let nodes = [part.as_str(), "map=color.palette_map", "out=basic.output"];
        let mut want = vec!["base#0 <- map:color".to_string()];
        want.extend(mask.map(|m| format!("layer_masks#0 <- part:{m}")));
        want.push("layers#0 <- part:color".into());
        let mut t = Test::new(&nodes, &["map:color -> out:color"]);
        t.drop("part:color", "out:color");
        assert_eq!(t.fed("new"), want, "{stain}");
        assert_eq!(t.layers("new"), [("normal".into(), 1.0)]);
        let mut t = Test::new(&nodes, &["part:color -> out:color"]);
        t.drop("map:color", "out:color");
        assert_eq!(t.fed("new"), want, "{stain} was there first");
        assert_eq!(t.layers("new"), [("normal".into(), 1.0)]);
    }
}

/// Color Layers with a color of a part as Base: a full color goes below it, not over it.
#[test]
fn a_full_color_goes_below_the_base_of_a_part() {
    let mut t = Test::new(
        &[
            "plants=life.plant_cover",
            "rocks=life.rock_scatter",
            "map=color.palette_map",
            "mix=color.color_layers",
            "out=basic.output",
        ],
        &[
            "plants:color -> mix:base",
            "rocks:color -> mix:layers",
            "mix:color -> out:color",
        ],
    );
    t.drop("map:color", "out:color");
    let want = [
        "base#0 <- map:color",
        "layers#0 <- plants:color",
        "layers#1 <- rocks:color",
    ];
    assert_eq!(t.fed("mix"), want);
}

#[test]
fn two_grounds_add_and_two_versions_share() {
    let nodes = [
        "land=landform.landform",
        "a=erosion.thermal_erosion",
        "b=erosion.hydraulic_erosion",
        "noise=basic.noise",
        "peak=landform.landform",
        "to=water.water_bodies",
        "c=basic.blur",
    ];
    let wires = [
        "land:height -> a:height",
        "land:height -> b:height",
        "land:height -> c:height",
        // a mountain on the same ground
        "land:height -> peak:base",
        "a:height -> to:height",
    ];
    let graph = || Test::new(&nodes, &wires);
    let layer = |mode: &str, opacity| vec![(mode.to_string(), opacity)];
    for (from, want) in [
        ("noise:height", layer("add", 1.0)),
        ("b:height", layer("replace", 0.5)),
        ("peak:height", layer("smooth_max", 1.0)),
    ] {
        let mut t = graph();
        t.drop(from, "to:height");
        assert_eq!(t.type_of("new"), LAYER_STACK);
        assert_eq!(t.layers("new"), want, "{from}");
        assert_eq!(t.fed("new")[0], "base#0 <- a:height");
    }
    // the third version has a third
    let mut t = graph();
    t.drop("b:height", "to:height");
    t.drop("c:height", "to:height");
    let want = [("replace".into(), 0.5), ("replace".into(), 0.33)];
    assert_eq!(t.layers("new"), want);
    // the sum of two grounds is no version of one of them
    let mut t = graph();
    t.drop("noise:height", "to:height");
    t.drop("b:height", "to:height");
    let want = [("add".into(), 1.0), ("smooth_max".into(), 1.0)];
    assert_eq!(t.layers("new"), want);
}

/// Sand on bedrock and the bedrock itself are one ground, a depth is not.
#[test]
fn the_ground_outputs_of_one_node_never_add() {
    for (from, old, mode) in [
        (
            "aeolian.wind_sand:bedrock",
            "aeolian.wind_sand:height",
            "replace",
        ),
        (
            "water.water_bodies:water_surface",
            "water.water_bodies:height",
            "replace",
        ),
        (
            "aeolian.wind_sand:sand_depth",
            "aeolian.wind_sand:height",
            "add",
        ),
    ] {
        let (type_id, new) = from.split_once(':').unwrap();
        let land = format!("n={type_id}");
        let wires = [
            "ground:height -> n:height".to_string(),
            format!("n:{} -> to:height", old.split_once(':').unwrap().1),
        ];
        let mut t = Test::new(
            &["ground=landform.landform", &land, "to=basic.blur"],
            &wires.each_ref().map(String::as_str),
        );
        t.drop(&format!("n:{new}"), "to:height");
        assert_eq!(t.layers("new")[0].0, mode, "{from}");
    }
}

#[test]
fn a_later_or_an_earlier_step_replaces() {
    let land = "land=landform.landform";
    for (nodes, wires, from, to) in [
        (
            vec![land, "e=erosion.thermal_erosion", "to=water.water_bodies"],
            vec!["land:height -> e:height", "land:height -> to:height"],
            "e:height",
            "to:height",
        ),
        // the other way: the user takes a step out
        (
            vec![land, "e=erosion.thermal_erosion", "to=water.water_bodies"],
            vec!["land:height -> e:height", "e:height -> to:height"],
            "land:height",
            "to:height",
        ),
        // through B of a Mask Blend
        (
            vec![land, "n=basic.noise", "m=basic.mask_blend", "to=basic.blur"],
            vec![
                "land:height -> m:b",
                "n:height -> m:a",
                "land:height -> to:height",
            ],
            "m:height",
            "to:height",
        ),
        // through the nodes that only hand on
        (
            vec![
                land,
                "p=compose.placement",
                "o=basic.output",
                "to=basic.blur",
            ],
            vec![
                "land:height -> p:height",
                "p:height -> o:height",
                "land:height -> to:height",
            ],
            "o:height",
            "to:height",
        ),
        (
            vec![
                "s=datamaps.slope",
                "m=basic.mask_morphology",
                "to=basic.mask_blend",
            ],
            vec!["s:mask -> m:mask", "s:mask -> to:mask"],
            "m:mask",
            "to:mask",
        ),
        (
            vec![
                "w=water.water_bodies",
                "s=aeolian.snow_cover",
                "to=life.mask_split",
            ],
            vec!["w:masks -> s:masks", "w:masks -> to:masks"],
            "s:masks",
            "to:masks",
        ),
        (
            vec![
                "p=color.palette_map",
                "w=color.water_tint",
                "to=basic.output",
            ],
            vec!["p:color -> w:color", "p:color -> to:color"],
            "w:color",
            "to:color",
        ),
    ] {
        let t = Test::new(&nodes, &wires);
        let plan = t.plan(from, to, Choice::Auto).unwrap();
        assert_eq!(plan.outcome, Outcome::Replaced, "{nodes:?} {from}");
        assert!(plan.other, "the bar offers Combine");
        assert_eq!((plan.gone.len(), plan.node), (1, t.id("to")));
        let plan = t.plan(from, to, Choice::Combine).unwrap();
        assert_eq!(plan.outcome, Outcome::New);
    }
}

/// A mask is not a later step of the ground that it was measured on.
#[test]
fn a_mask_of_the_ground_is_not_the_ground() {
    let mut t = Test::new(
        &[
            "land=landform.landform",
            "s=datamaps.slope",
            "to=basic.blur",
        ],
        &["land:height -> s:height", "land:height -> to:height"],
    );
    let plan = t.plan("s:mask", "to:height", Choice::Auto).unwrap();
    let text = [
        "Combine with Landform",
        "Adds a Convert node",
        "Shift: replace",
    ];
    assert_eq!(t.text(&plan), text);
    let plan = t.drop("s:mask", "to:height");
    assert_eq!(
        (plan.outcome, plan.converted),
        (Outcome::New, Some(t.id("new2")))
    );
    assert_eq!(
        t.fed("new"),
        ["base#0 <- land:height", "layers#0 <- new2:height"]
    );
    assert_eq!(t.layers("new"), [("add".into(), 1.0)]);
}

#[test]
fn send_and_receive_are_part_of_the_line() {
    let mut t = Test::new(
        &[
            "land=landform.landform",
            "send=basic.send",
            "get=basic.receive",
            "e=erosion.thermal_erosion",
            "to=basic.blur",
        ],
        &[
            "land:height -> send:height",
            "get:height -> e:height",
            "land:height -> to:height",
        ],
    );
    for n in ["send", "get"] {
        let id = t.id(n);
        let node = t.g.nodes.get_mut(&id).unwrap();
        node.params.set("channel", ParamValue::Text("a".into()));
    }
    let plan = t.plan("e:height", "to:height", Choice::Auto).unwrap();
    assert_eq!(plan.outcome, Outcome::Replaced);
    // a loop through the hidden link
    let e = t.plan("e:height", "send:height", Choice::Auto);
    assert_eq!(e.unwrap_err(), LOOP_MESSAGE);
    // the input of Receive is not for a wire
    assert!(t.plan("land:height", "get:height", Choice::Auto).is_err());
}

#[test]
fn a_value_replaces_and_can_combine_two_heights() {
    let mut t = Test::new(
        &[
            "land=landform.landform",
            "noise=basic.noise",
            "flow=erosion.hydraulic_erosion",
            "map=color.palette_map",
        ],
        &["land:height -> map:value"],
    );
    let plan = t.plan("noise:height", "map:value", Choice::Auto).unwrap();
    assert_eq!((plan.outcome, plan.other), (Outcome::Replaced, true));
    assert_eq!(t.text(&plan), ["Replaces Landform"]);
    // Layer Stack takes no plain value
    let plan = t.plan("flow:flow", "map:value", Choice::Combine).unwrap();
    assert_eq!((plan.outcome, plan.other), (Outcome::Replaced, false));
    t.choose("noise:height", "map:value", Choice::Combine);
    assert_eq!(t.layers("new"), [("add".into(), 1.0)]);
}

/// The type of the water says what its one depth is, so two depths have no meaning there.
#[test]
fn a_depth_with_a_class_only_replaces() {
    let nodes = [
        "w=water.water_bodies",
        "f=water.water_flow",
        "to=color.water_tint",
    ];
    let depth = "w:water_depth -> to:water_depth";
    let t = Test::new(&nodes, &[depth]);
    let from = "f:water_depth";
    let plan = t.plan(from, "to:water_depth", Choice::Auto).unwrap();
    assert_eq!(plan.outcome, Outcome::New);
    let t = Test::new(&nodes, &[depth, "w:water_type -> to:water_type"]);
    let plan = t.plan(from, "to:water_depth", Choice::Combine).unwrap();
    assert_eq!((plan.outcome, plan.other), (Outcome::Replaced, false));
}

#[test]
fn field_math_keeps_its_operation() {
    for (operation, mode) in [
        (None, "add"),
        (Some("multiply"), "multiply"),
        (Some("smooth_min"), "smooth_min"),
        (Some("subtract"), "add"),
        (Some("average"), "add"),
    ] {
        let mut t = Test::new(
            &[
                "a=basic.noise",
                "b=landform.landform",
                "c=basic.constant",
                "to=basic.field_math",
            ],
            &["a:height -> to:a", "b:height -> to:b"],
        );
        let id = t.id("to");
        if let Some(o) = operation {
            t.g.nodes
                .get_mut(&id)
                .unwrap()
                .params
                .set("operation", enums(o));
        }
        t.drop("c:height", "to:b");
        assert_eq!(t.layers("new"), [(mode.into(), 1.0)], "{operation:?}");
    }
}

#[test]
fn masks_join_and_a_dark_mask_overlaps() {
    let nodes = [
        "a=datamaps.slope",
        "b=basic.band_select",
        "c=path.region_mask",
        "to=basic.mask_blend",
        "shade=render.relief_shade",
        "blur=basic.blur",
    ];
    let wires = [
        "a:mask -> to:mask",
        "a:mask -> shade:occlusion",
        "a:mask -> blur:fx.mask",
    ];
    let operation = |t: &Test| t.g.nodes[&t.id("new")].params.get("operation").cloned();
    for (to, want) in [
        ("to:mask", "union"),
        ("shade:occlusion", "overlap"),
        // the mask that the framework gives a node
        ("blur:fx.mask", "union"),
    ] {
        let mut t = Test::new(&nodes, &wires);
        t.drop("b:mask", to);
        assert_eq!(t.type_of("new"), COMBINE_MASKS);
        assert_eq!(operation(&t), Some(enums(want)), "{to}");
        let plan = t.plan("c:mask", to, Choice::Auto).unwrap();
        assert_eq!(t.text(&plan)[0], "Adds a mask to Combine Masks");
        t.drop("c:mask", to);
        let want = [
            "masks#0 <- a:mask",
            "masks#1 <- b:mask",
            "masks#2 <- c:mask",
        ];
        assert_eq!(t.fed("new"), want);
    }
}

#[test]
fn mask_sets_go_to_a_collector() {
    let mut t = Test::new(
        &[
            "w=water.water_bodies",
            "s=aeolian.snow_cover",
            "later=aeolian.snow_cover",
            "to=life.mask_split",
        ],
        &["w:masks -> to:masks", "w:masks -> later:masks"],
    );
    t.drop("s:masks", "to:masks");
    assert_eq!(t.type_of("new"), MASK_COLLECTOR);
    assert_eq!(t.fed("new"), ["masks#0 <- w:masks", "masks_2#0 <- s:masks"]);
    // a set that has all of `w` takes the place of `w`: its depths would count twice
    let plan = t.drop("later:masks", "to:masks");
    assert_eq!((plan.outcome, plan.node), (Outcome::Replaced, t.id("new")));
    assert_eq!(
        t.fed("new"),
        ["masks#0 <- later:masks", "masks_2#0 <- s:masks"]
    );
}

#[test]
fn a_full_collector_gets_a_second_one() {
    let mut nodes = vec![
        "c=life.mask_collector".to_string(),
        "to=life.mask_split".into(),
    ];
    let mut wires = vec!["c:masks -> to:masks".to_string()];
    for i in 1..=8 {
        nodes.push(format!("w{i}=water.water_bodies"));
    }
    for i in 1..=6 {
        let port = if i == 1 {
            "masks".into()
        } else {
            format!("masks_{i}")
        };
        wires.push(format!("w{i}:masks -> c:{port}"));
    }
    let nodes: Vec<&str> = nodes.iter().map(String::as_str).collect();
    let wires: Vec<&str> = wires.iter().map(String::as_str).collect();
    let mut t = Test::new(&nodes, &wires);
    t.drop("w7:masks", "to:masks");
    assert_eq!(
        t.fed("new"),
        ["masks#0 <- c:masks", "masks_2#0 <- w7:masks"]
    );
    // on an input of the full node itself
    let mut t = Test::new(&nodes, &wires);
    t.drop("w8:masks", "c:masks");
    assert_eq!(
        t.fed("new"),
        ["masks#0 <- w1:masks", "masks_2#0 <- w8:masks"]
    );
    assert_eq!(t.fed("c")[0], "masks#0 <- new:masks");
}

#[test]
fn a_drop_on_a_node_that_combines_adds_to_it() {
    let nodes = [
        "a=landform.landform",
        "b=basic.noise",
        "c=basic.constant",
        "d=basic.noise",
        "stack=compose.layer_stack",
        "switch=basic.switch",
    ];
    let wires = ["a:height -> stack:base", "a:height -> switch:a"];
    let mut t = Test::new(&nodes, &wires);
    t.drop("b:height", "stack:base");
    assert_eq!(
        t.fed("stack"),
        ["base#0 <- a:height", "layers#0 <- b:height"]
    );
    let plan = t.plan("b:height", "switch:a", Choice::Auto).unwrap();
    assert_eq!(
        t.text(&plan),
        ["Switch keeps both and shows one.", "Shift: replace"]
    );
    let index = |t: &Test| t.g.nodes[&t.id("switch")].params.get("index").cloned();
    for (from, port, i) in [("b", "b#0", 2), ("c", "more#0", 3), ("d", "more#1", 4)] {
        t.drop(&format!("{from}:height"), "switch:a");
        assert!(
            t.fed("switch")
                .contains(&format!("{port} <- {from}:height"))
        );
        assert_eq!(index(&t), Some(ParamValue::Int(i)));
    }
}

/// A node that combines stays as it is when a third source there would change something else.
#[test]
fn a_new_node_when_the_present_one_is_not_free() {
    let nodes = [
        "a=basic.noise",
        "b=landform.landform",
        "c=basic.constant",
        "stack=compose.layer_stack",
        "to=basic.blur",
        "too=basic.clamp",
    ];
    let wires = ["a:height -> stack:base", "b:height -> stack:layers"];
    let check = |name: &str, more: &[&str], change: &dyn Fn(&mut NodeDoc), extends: bool| {
        let mut w = wires.to_vec();
        w.extend(more);
        let mut t = Test::new(&nodes, &w);
        let id = t.id("stack");
        change(t.g.nodes.get_mut(&id).unwrap());
        let plan = t.plan("c:height", "to:height", Choice::Auto).unwrap();
        let want = if extends {
            Outcome::Extended
        } else {
            Outcome::New
        };
        assert_eq!(plan.outcome, want, "{name}");
    };
    let to = "stack:height -> to:height";
    check("free", &[to], &|_| {}, true);
    check(
        "it feeds two inputs",
        &[to, "stack:height -> too:height"],
        &|_| {},
        false,
    );
    check("off", &[to], &|n| n.bypass = true, false);
    let solo = Params::new().with("solo", ParamValue::Bool(true));
    let solo = ParamValue::List(vec![solo]);
    check(
        "solo",
        &[to],
        &|n| n.params.set(LAYERS, solo.clone()),
        false,
    );

    let t = Test::new(
        &[&nodes[..], &["m=basic.mask_blend"]].concat(),
        &[
            &wires[..],
            &["stack:coverage_0 -> m:mask", "c:mask -> to:fx.mask"],
        ]
        .concat(),
    );
    let plan = t.plan("c:mask", "m:mask", Choice::Auto).unwrap();
    assert_eq!(plan.outcome, Outcome::New, "a wire from Coverage");

    let colors = [
        "a=color.palette_map",
        "b=color.palette_map",
        "m=datamaps.slope",
        "mix=color.color_layers",
        "to=basic.output",
    ];
    let wires = [
        "a:color -> mix:base",
        "mix:color -> to:color",
        "m:mask -> mix:fx.mask",
    ];
    let t = Test::new(&colors, &wires);
    let plan = t.plan("b:color", "to:color", Choice::Auto).unwrap();
    assert_eq!(plan.outcome, Outcome::New, "it works only in a mask");
}

/// The number of layers is the one of the node.
#[test]
fn a_full_color_layers_gets_a_second_one() {
    assert_eq!(MAX_COLOR_LAYERS, terrane_pack_color_max());
    let mut nodes = vec![
        "mix=color.color_layers".to_string(),
        "to=basic.output".into(),
    ];
    let mut wires = vec!["mix:color -> to:color".to_string()];
    for i in 0..=MAX_COLOR_LAYERS {
        nodes.push(format!("c{i}=color.palette_map"));
    }
    for i in 0..MAX_COLOR_LAYERS {
        wires.push(format!("c{i}:color -> mix:layers#{i}"));
    }
    let nodes: Vec<&str> = nodes.iter().map(String::as_str).collect();
    let wires: Vec<&str> = wires.iter().map(String::as_str).collect();
    let t = Test::new(&nodes, &wires);
    let last = format!("c{MAX_COLOR_LAYERS}:color");
    let plan = t.plan(&last, "to:color", Choice::Auto).unwrap();
    assert_eq!(plan.outcome, Outcome::New);
}

/// The constant of the pack, read from its source: this crate has no link to one pack.
fn terrane_pack_color_max() -> usize {
    let source = include_str!("../../../../packs/terrane-pack-color/src/color_layers.rs");
    let line = source.lines().find(|l| l.contains("const MAX_LAYERS"));
    let number = line
        .and_then(|l| l.split('=').nth(1))
        .map(|n| n.trim_matches([' ', ';']));
    number.and_then(|n| n.parse().ok()).expect("the constant")
}

#[test]
fn a_free_input_and_an_input_for_many_only_get_a_wire() {
    let t = Test::new(
        &[
            "a=landform.landform",
            "b=basic.noise",
            "stack=compose.layer_stack",
            "to=basic.blur",
        ],
        &["a:height -> stack:layers"],
    );
    for (to, slot) in [("to:height", 0), ("stack:layers", 1)] {
        let plan = t.plan("b:height", to, Choice::Auto).unwrap();
        assert_eq!((plan.outcome, plan.ops.len()), (Outcome::Free, 1));
        assert!(t.text(&plan).is_empty());
        let edge = Edge {
            from: t.at("b:height"),
            to: t.at(to),
            slot,
        };
        assert_eq!(plan.ops, [GraphOp::Connect(edge)]);
    }
}

#[test]
fn a_mask_makes_the_half_layer_full() {
    let mut t = Test::new(
        &[
            "a=color.palette_map",
            "b=color.palette_map",
            "m=datamaps.slope",
            "to=basic.output",
        ],
        &["a:color -> to:color"],
    );
    t.drop("b:color", "to:color");
    let mut changed = Test {
        reg: registry(),
        g: t.g.clone(),
        names: t.names.clone(),
    };
    t.drop("m:mask", "new:layer_masks");
    assert_eq!(t.layers("new"), [("normal".into(), 1.0)]);
    assert!(
        t.fed("new")
            .contains(&"layer_masks#0 <- m:mask".to_string())
    );
    // an opacity of the user stays
    let id = changed.id("new");
    let list = vec![
        Params::new()
            .with("blend", enums("multiply"))
            .with("opacity", ParamValue::Float(0.5)),
    ];
    let node = changed.g.nodes.get_mut(&id).unwrap();
    node.params.set(LAYERS, ParamValue::List(list));
    let plan = changed.drop("m:mask", "new:layer_masks");
    assert_eq!(plan.ops.len(), 1, "only the wire");
}

#[test]
fn a_mask_goes_to_the_highest_layer_without_one() {
    let mut t = three();
    let to = PortRef::new(t.id("new"), LAYER_MASKS);
    assert_eq!(open_mask_slot(&t.g, &to), Some(1));
    for left in [Some(0), None] {
        let slot = open_mask_slot(&t.g, &to).expect("a layer without a mask");
        // one mask output for each layer: the same wire twice is refused
        let from = ["m:mask", "n:mask"][usize::from(left.is_none())];
        t.drop(from, "new:layer_masks");
        let wire = format!("layer_masks#{slot} <- {from}");
        assert!(t.fed("new").contains(&wire), "{:?}", t.fed("new"));
        assert_eq!(open_mask_slot(&t.g, &to), left);
    }
    // only the second layer has a mask: the next one goes to the first, not after the last
    let first = |e: &&Edge| e.to == to && e.slot == 0;
    let first = t.g.edges.iter().find(first).cloned().expect("a mask");
    assert!(t.g.disconnect(&first), "the mask goes");
    t.drop("n:mask", "new:layer_masks");
    assert!(t.fed("new").contains(&"layer_masks#0 <- n:mask".into()));
    // only the masks of a node with layers
    assert_eq!(open_mask_slot(&t.g, &t.at("to:fx.mask")), None);
}

#[test]
fn the_menu_has_the_wired_inputs_and_what_can_come_to_them() {
    let mut t = Test::new(
        &[
            "a=landform.landform",
            "b=basic.noise",
            "to=erosion.thermal_erosion",
        ],
        &["a:height -> to:height"],
    );
    let found = combine_inputs(&t.g, &t.reg, t.id("to"));
    let labels: Vec<_> = found.iter().map(|i| (i.label, i.sources.len())).collect();
    assert_eq!(labels, [("Height", 1)], "{found:?}");
    assert_eq!(
        found[0].sources[0],
        (t.at("b:height"), "Noise: Height".into())
    );
    // each entry makes a combination
    t.choose("b:height", "to:height", Choice::Combine);
    assert_eq!(t.g.nodes[&t.id("new")].type_id, LAYER_STACK);
    assert!(
        combine_inputs(&t.g, &t.reg, t.id("b")).is_empty(),
        "no wire"
    );
}

// ---- clean-up -------------------------------------------------------------------------------

/// Three grounds in one stack that feeds a node.
fn three() -> Test {
    let mut t = Test::new(
        &[
            "a=basic.noise",
            "b=landform.landform",
            "c=basic.constant",
            "to=basic.blur",
            "m=datamaps.slope",
            "n=basic.band_select",
            "a2=basic.noise",
        ],
        &["a:height -> to:height"],
    );
    t.drop("b:height", "to:height");
    t.drop("c:height", "to:height");
    t
}

#[test]
fn a_node_with_one_source_goes_again() {
    let mut t = three();
    t.cut(&["b"], &[]);
    // the layer of `c` moved down with its settings
    assert_eq!(t.fed("new"), ["base#0 <- a:height", "layers#0 <- c:height"]);
    assert_eq!(t.layers("new"), [("add".into(), 1.0)]);
    t.cut(&["c"], &[]);
    assert_eq!(t.fed("to"), ["height#0 <- a:height"]);
    assert_eq!(t.g.nodes.len(), 5);

    // both at once, and with a removed wire
    let mut t = three();
    t.cut(&["b", "c"], &[]);
    assert_eq!(t.fed("to"), ["height#0 <- a:height"]);
    let mut t = three();
    t.cut(&[], &["b:height -> new:layers", "c:height -> new:layers#1"]);
    assert_eq!(t.fed("to"), ["height#0 <- a:height"]);
}

#[test]
fn the_lowest_layer_becomes_the_base() {
    let mut t = three();
    t.cut(&["a"], &[]);
    assert_eq!(t.fed("new"), ["base#0 <- b:height", "layers#0 <- c:height"]);
    assert_eq!(t.layers("new").len(), 1);
    t.cut(&["b"], &[]);
    assert_eq!(t.fed("to"), ["height#0 <- c:height"]);
}

#[test]
fn a_node_that_the_user_changed_stays() {
    let mode = |n: &mut NodeDoc| {
        let mut list = items(n).to_vec();
        list[0].set("mode", enums("subtract"));
        list[0].set("opacity", ParamValue::Float(0.7));
        n.params.set(LAYERS, ParamValue::List(list));
    };
    type Change<'a> = (&'a str, &'a dyn Fn(&mut NodeDoc));
    let changes: [Change<'_>; 5] = [
        ("a name", &|n| n.label = Some("Hills".into())),
        ("a note", &|n| n.note = Some("Ask".into())),
        ("a setting", &|n| n.params.set("filter", enums("bilinear"))),
        ("a layer setting", &mode),
        ("a size", &|n| n.override_res = Some(512)),
    ];
    for (name, change) in changes {
        let mut t = three();
        let id = t.id("new");
        change(t.g.nodes.get_mut(&id).unwrap());
        t.cut(&["b", "c"], &[]);
        assert_eq!(t.fed("new"), ["base#0 <- a:height"], "{name}");
        assert_eq!(t.fed("to"), ["height#0 <- new:height"], "{name}");
    }
    // a mask on the layer that is left
    let mut t = three();
    t.run(vec![GraphOp::Connect(Edge {
        from: t.at("m:mask"),
        to: t.at("new:layer_masks"),
        slot: 1,
    })]);
    t.cut(&["a", "b"], &[]);
    let want = ["layer_masks#0 <- m:mask", "layers#0 <- c:height"];
    assert_eq!(t.fed("new"), want, "the Base has no mask");
}

/// Without its Base, a layer that the user set keeps its settings: the Base has none.
#[test]
fn a_layer_that_the_user_set_does_not_become_the_base() {
    let set = |t: &mut Test, key: &str, value: ParamValue| {
        let id = t.id("new");
        let node = t.g.nodes.get_mut(&id).unwrap();
        let mut list = items(node).to_vec();
        list[0].set(key, value);
        node.params.set(LAYERS, ParamValue::List(list));
    };
    let changes = [
        ("mode", enums("subtract")),
        // Max is no mode of the app for a ground
        ("mode", enums("max")),
        ("opacity", ParamValue::Float(0.4)),
        ("k", ParamValue::Float(90.0)),
        ("z_offset", ParamValue::Float(10.0)),
    ];
    for (key, value) in changes {
        let mut t = three();
        set(&mut t, key, value.clone());
        let before = t.g.nodes[&t.id("new")].params.clone();
        t.cut(&["a"], &[]);
        let want = ["layers#0 <- b:height", "layers#1 <- c:height"];
        assert_eq!(t.fed("new"), want, "{key}");
        assert_eq!(t.g.nodes[&t.id("new")].params, before, "{key}");
        // the next terrain on the Base finds it free
        t.drop("a2:height", "new:base");
        assert!(t.fed("new").contains(&"base#0 <- a2:height".into()));
    }

    // the same for a color, when only the wire goes
    let mut t = Test::new(&TWO_COLORS, &["a:color -> out:color"]);
    t.drop("b:color", "out:color");
    set(&mut t, "blend", enums("multiply"));
    set(&mut t, "opacity", ParamValue::Float(0.4));
    t.cut(&[], &["a:color -> new:base"]);
    assert_eq!(t.fed("new"), ["layers#0 <- b:color"]);
    assert_eq!(t.layers("new"), [("multiply".into(), 0.4)]);
    assert_eq!(t.fed("out"), ["color#0 <- new:color"]);

    // a layer without settings, in a stack that the user made, becomes the Base
    let mut t = Test::new(
        &[
            "a=basic.noise",
            "b=landform.landform",
            "s=compose.layer_stack",
        ],
        &["a:height -> s:base", "b:height -> s:layers"],
    );
    t.cut(&["a"], &[]);
    assert_eq!(t.fed("s"), ["base#0 <- b:height"]);
}

/// A stack that the user made by hand keeps its nodes, also with one layer.
#[test]
fn a_stack_of_the_user_stays() {
    let mut t = Test::new(
        &[
            "a=basic.noise",
            "b=landform.landform",
            "s=compose.layer_stack",
            "to=basic.blur",
        ],
        &[
            "a:height -> s:base",
            "b:height -> s:layers",
            "s:height -> to:height",
        ],
    );
    t.cut(&["b"], &[]);
    assert_eq!(t.fed("to"), ["height#0 <- s:height"]);
}

#[test]
fn masks_and_sets_clean_up_too() {
    let mut t = Test::new(
        &[
            "a=datamaps.slope",
            "b=basic.band_select",
            "c=path.region_mask",
            "to=basic.mask_blend",
        ],
        &["a:mask -> to:mask"],
    );
    t.drop("b:mask", "to:mask");
    t.drop("c:mask", "to:mask");
    t.cut(&["a"], &[]);
    assert_eq!(t.fed("new"), ["masks#0 <- b:mask", "masks#1 <- c:mask"]);
    t.cut(&["c"], &[]);
    assert_eq!(t.fed("to"), ["mask#0 <- b:mask"]);

    let mut t = Test::new(
        &[
            "w=water.water_bodies",
            "s=aeolian.snow_cover",
            "to=life.mask_split",
        ],
        &["w:masks -> to:masks"],
    );
    t.drop("s:masks", "to:masks");
    t.cut(&["w"], &[]);
    assert_eq!(t.fed("to"), ["masks#0 <- s:masks"]);
}

/// The wire of a mask gives no gap: the layer stays with the number that it has.
#[test]
fn a_removed_mask_moves_nothing() {
    let mut t = three();
    t.run(vec![GraphOp::Connect(Edge {
        from: t.at("m:mask"),
        to: t.at("new:layer_masks"),
        slot: 0,
    })]);
    t.cut(&["m"], &[]);
    let want = [
        "base#0 <- a:height",
        "layers#0 <- b:height",
        "layers#1 <- c:height",
    ];
    assert_eq!(t.fed("new"), want);
}

// ---- every node -----------------------------------------------------------------------------

/// Each output of each type on each wired input: the plan runs, gives no loop and no second wire
/// on an input, all kinds fit, undo gives the old graph, and Replace is always possible.
#[test]
fn every_output_on_every_wired_input_gives_a_good_graph() {
    let reg = registry();
    let old = |kind: PortKind| match kind {
        PortKind::Height | PortKind::Scalar => ("landform.landform", "height"),
        PortKind::Mask => ("datamaps.slope", "mask"),
        PortKind::Color => ("color.palette_map", "color"),
        PortKind::Path => ("path.path", "path"),
        PortKind::Points => ("life.plant_cover", "points"),
        PortKind::Masks => ("water.water_bodies", "masks"),
        PortKind::Vector2 => ("erosion.rill_lines", "flow_dir"),
    };
    let specs: Vec<&'static NodeSpec> = reg.iter().map(|n| n.spec()).collect();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for to in &specs {
        for input in all_inputs(to).filter(|i| !i.variadic) {
            let (source, out) = old(input.kind);
            for from in &specs {
                for o in from.outputs {
                    if link(&reg, o.kind, input.kind) == Link::Impossible {
                        continue;
                    }
                    let mut g = GraphDoc::new();
                    let ids =
                        [to.type_id, source, from.type_id].map(|t| g.add_node(NodeDoc::new(t)));
                    let target = PortRef::new(ids[0], input.id);
                    g.connect(Edge {
                        from: PortRef::new(ids[1], out),
                        to: target.clone(),
                        slot: 0,
                    })
                    .unwrap();
                    let name = format!("{}:{} -> {}:{}", from.type_id, o.id, to.type_id, input.id);
                    let new = PortRef::new(ids[2], o.id);
                    for choice in [Choice::Auto, Choice::Combine, Choice::Replace] {
                        let plan = combine_plan(&g, &reg, &new, &target, choice);
                        let plan = plan.unwrap_or_else(|e| panic!("{name}: {e}"));
                        check(&g, &reg, &plan, &name);
                        assert!(choice != Choice::Replace || plan.outcome == Outcome::Replaced);
                        if choice == Choice::Auto {
                            *seen.entry(format!("{:?}", plan.outcome)).or_default() += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(seen["New"] > 1000 && seen["Replaced"] > 100, "{seen:?}");
}

fn check(g: &GraphDoc, reg: &Registry, plan: &CombinePlan, name: &str) {
    let mut after = g.clone();
    let patch = GraphPatch {
        ops: plan.ops.clone(),
    };
    let undo = patch
        .apply(&mut after)
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert!(after.topo_order().is_ok(), "{name}: a loop");
    let mut ends = BTreeSet::new();
    for e in &after.edges {
        assert!(ends.insert((e.to.clone(), e.slot)), "{name}: two wires");
        let spec = |p: &PortRef| reg.spec(&after.nodes[&p.node].type_id).unwrap();
        let (from, to) = (spec(&e.from), spec(&e.to));
        let out = from.output(&e.from.port).expect(name).kind;
        let input = all_inputs(to).find(|i| i.id == e.to.port).expect(name);
        assert!(crate::wiring::fits(out, input.kind), "{name}: {e:?}");
    }
    assert!(after.nodes.contains_key(&plan.node), "{name}");
    undo.apply(&mut after).unwrap();
    assert_eq!(
        (&after.nodes, sorted(&after)),
        (&g.nodes, sorted(g)),
        "{name}"
    );
}

// ---- pictures -------------------------------------------------------------------------------

/// Set a value of a node.
fn set(t: &mut Test, name: &str, param: &str, value: ParamValue) {
    let id = t.id(name);
    t.g.nodes.get_mut(&id).unwrap().params.set(param, value);
}

/// After a drop each of the two sources shows: the result is not one of them alone. The limits
/// are differences that a person sees: 5 % of the brightness, 10 m of ground.
#[test]
fn both_sources_show_in_the_picture() {
    let mut t = Test::new(
        &[
            "land=landform.landform",
            "a=color.palette_map",
            "noise=basic.noise",
            "b=color.palette_map",
            "to=color.water_tint",
        ],
        &[
            "land:height -> a:value",
            "noise:height -> b:value",
            "a:color -> to:color",
        ],
    );
    let (a, b) = (t.picture("a:color"), t.picture("b:color"));
    t.drop("b:color", "to:color");
    let both = t.picture("new:color");
    let d = [&a, &b].map(|p| difference(&both, p));
    assert!(d.iter().all(|d| *d > 0.02), "{d:?}");

    let mut t = Test::new(
        &[
            "land=landform.landform",
            "noise=basic.noise",
            "to=basic.blur",
        ],
        &["land:height -> to:height"],
    );
    set(&mut t, "noise", "amplitude", ParamValue::Float(150.0));
    let (a, b) = (t.picture("land:height"), t.picture("noise:height"));
    t.drop("noise:height", "to:height");
    let both = t.picture("new:height");
    assert!(difference(&both, &a) > 10.0 && difference(&both, &b) > 10.0);

    let mut t = Test::new(
        &[
            "land=basic.noise",
            "low=basic.band_select",
            "high=basic.band_select",
            "to=basic.mask_morphology",
        ],
        &[
            "land:height -> low:height",
            "land:height -> high:height",
            "low:mask -> to:mask",
        ],
    );
    set(&mut t, "land", "amplitude", ParamValue::Float(1500.0));
    for (name, from, to) in [("low", -3000.0, 600.0), ("high", 900.0, 5000.0)] {
        set(&mut t, name, "low", ParamValue::Float(from));
        set(&mut t, name, "high", ParamValue::Float(to));
    }
    let (a, b) = (t.picture("low:mask"), t.picture("high:mask"));
    t.drop("high:mask", "to:mask");
    let both = t.picture("new:mask");
    let d = [&a, &b].map(|p| difference(&both, p));
    assert!(d.iter().all(|d| *d > 0.02), "{d:?}");
    for ((o, a), b) in both.data().iter().zip(a.data()).zip(b.data()) {
        assert_eq!(*o, a.max(*b));
    }
}

/// Two versions of one ground: the result is in the middle, and not twice as high.
#[test]
fn versions_of_one_ground_do_not_double_the_height() {
    let mut t = Test::new(
        &[
            "land=landform.landform",
            "a=basic.blur",
            "b=basic.clamp",
            "to=basic.invert",
        ],
        &[
            "land:height -> a:height",
            "land:height -> b:height",
            "a:height -> to:height",
        ],
    );
    set(&mut t, "b", "high", ParamValue::Float(300.0));
    let (a, b) = (t.picture("a:height"), t.picture("b:height"));
    t.drop("b:height", "to:height");
    let both = t.picture("new:height");
    for ((o, a), b) in both.data().iter().zip(a.data()).zip(b.data()) {
        assert!((o - (a + b) / 2.0).abs() < 0.05, "{o} of {a} and {b}");
    }
}

/// A mountain on the shared ground keeps its full height: a half of it would be wrong.
#[test]
fn a_new_shape_on_the_ground_keeps_its_height() {
    let mut t = Test::new(
        &[
            "land=basic.noise",
            "peak=landform.landform",
            "a=basic.blur",
            "to=basic.invert",
        ],
        &[
            "land:height -> peak:base",
            "land:height -> a:height",
            "a:height -> to:height",
        ],
    );
    set(&mut t, "land", "amplitude", ParamValue::Float(100.0));
    let top = |f: &Field| f.data().iter().copied().fold(f32::MIN, f32::max);
    let peak = top(&t.picture("peak:height"));
    assert!(
        peak - top(&t.picture("a:height")) > 300.0,
        "a high mountain"
    );
    t.drop("peak:height", "to:height");
    let both = top(&t.picture("new:height"));
    assert!((both - peak).abs() < 60.0, "{both} of {peak}");
}

// ---- where a held wire fits -----------------------------------------------------------------

/// What the plan of a drop says about a port, in the words of the marks.
fn fit_of_plan(plan: &Result<CombinePlan, String>) -> Fit {
    match plan {
        Err(_) => Fit::No,
        Ok(p) if p.outcome == Outcome::Replaced => Fit::Replaces,
        Ok(p) if p.converted.is_some() => Fit::Converts,
        Ok(_) => Fit::Fits,
    }
}

/// Compares the marks of a wire from `anchor` with the plan for each port; returns how many
/// ports have each answer.
fn same_as_the_plans(
    g: &GraphDoc,
    reg: &Registry,
    anchor: &PortRef,
    from_output: bool,
    moved: Option<&Edge>,
) -> BTreeMap<Fit, usize> {
    let fits = port_fits(g, reg, anchor, from_output, moved, |_| false);
    let mut seen = BTreeMap::new();
    for (id, n) in &g.nodes {
        let spec = reg.spec(&n.type_id).expect("installed");
        let ports: Vec<&str> = if from_output {
            all_inputs(spec).map(|i| i.id).collect()
        } else {
            spec.outputs.iter().map(|o| o.id).collect()
        };
        for port in ports {
            let p = PortRef::new(*id, port);
            let (from, to) = if from_output {
                (anchor, &p)
            } else {
                (&p, anchor)
            };
            let fit = fits.of(*id, port);
            if moved.is_some_and(|m| m.to == *to) {
                // the canvas puts the wire back there and asks for no plan
                assert_eq!(fit, Fit::Fits, "{to:?} takes its wire back");
            } else {
                let plan = move_plan(g, reg, from, to, moved, Choice::Auto);
                assert_eq!(fit, fit_of_plan(&plan), "{from:?} -> {to:?}: {plan:?}");
            }
            *seen.entry(fit).or_default() += 1;
        }
    }
    seen
}

#[test]
fn the_marks_of_a_held_wire_agree_with_the_drop_on_every_port() {
    let reg = registry();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates");
    let mut seen: BTreeMap<Fit, usize> = BTreeMap::new();
    let mut files = 0;
    for file in std::fs::read_dir(dir).expect("the templates") {
        let path = file.expect("a file").path();
        if path.extension().is_none_or(|e| e != "terrane") {
            continue;
        }
        files += 1;
        let g = Project::load(&path).expect("a template").project.graph;
        let mut add = |m: BTreeMap<Fit, usize>| {
            for (fit, n) in m {
                *seen.entry(fit).or_default() += n;
            }
        };
        for (id, n) in &g.nodes {
            let spec = reg.spec(&n.type_id).expect("installed");
            for o in spec.outputs {
                add(same_as_the_plans(
                    &g,
                    &reg,
                    &PortRef::new(*id, o.id),
                    true,
                    None,
                ));
            }
            for i in all_inputs(spec) {
                let p = PortRef::new(*id, i.id);
                // a wired input that takes one wire gives its wire to the hand
                if i.variadic || !g.edges.iter().any(|e| e.to == p) {
                    add(same_as_the_plans(&g, &reg, &p, false, None));
                }
            }
        }
        for e in &g.edges {
            add(same_as_the_plans(&g, &reg, &e.from, true, Some(e)));
        }
    }
    assert!(files >= 13, "{files}");
    for fit in [Fit::Fits, Fit::Converts, Fit::Replaces, Fit::No] {
        assert!(seen.get(&fit).is_some_and(|n| *n > 50), "{fit:?}: {seen:?}");
    }
}

#[test]
fn a_wired_input_still_fits_when_the_two_sources_come_together() {
    let t = Test::new(
        &[
            "land=landform.landform",
            "noise=basic.noise",
            "erosion=erosion.thermal_erosion",
            "slope=datamaps.slope",
            "end=erosion.thermal_erosion",
        ],
        &[
            "land:height -> erosion:height",
            "erosion:height -> end:height",
            "land:height -> slope:height",
        ],
    );
    let fit = |from: &str, to: &str| {
        let fits = port_fits(&t.g, &t.reg, &t.at(from), true, None, |_| false);
        fits.of(t.id(to.split_once(':').unwrap().0), &t.at(to).port)
    };
    assert_eq!(fit("noise:height", "erosion:height"), Fit::Fits);
    // an earlier step takes the place of the later one: that wire is lost
    assert_eq!(fit("land:height", "end:height"), Fit::Replaces);
    // the same wire again, a loop, the node itself, another side
    assert_eq!(fit("land:height", "erosion:height"), Fit::No);
    assert_eq!(fit("end:height", "erosion:height"), Fit::No);
    assert_eq!(fit("noise:height", "noise:fx.mask"), Fit::No);
    assert_eq!(fit("noise:height", "land:height"), Fit::No);
    assert_eq!(fit("slope:mask", "end:area"), Fit::Fits);
}

#[test]
fn a_wire_that_is_picked_up_fits_where_it_was_and_a_lesson_input_fits() {
    let t = Test::new(
        &[
            "land=landform.landform",
            "a=erosion.thermal_erosion",
            "b=erosion.thermal_erosion",
        ],
        &["land:height -> a:height", "a:height -> b:height"],
    );
    let (land, a, b) = (t.at("land:height"), t.id("a"), t.id("b"));
    let moved = &t.g.edges[0];
    let fits = port_fits(&t.g, &t.reg, &land, true, Some(moved), |_| false);
    assert_eq!(fits.of(a, "height"), Fit::Fits);
    let wanted = t.at("b:height");
    let plain = port_fits(&t.g, &t.reg, &land, true, None, |_| false);
    assert_eq!(plain.of(b, "height"), Fit::Replaces);
    let lesson = port_fits(&t.g, &t.reg, &land, true, None, |p| *p == wanted);
    assert_eq!(lesson.of(b, "height"), Fit::Fits);
    assert_eq!(lesson.of(t.id("land"), "height"), Fit::No);
    // a wire that is not in the graph any more
    let gone = Edge {
        slot: 7,
        ..moved.clone()
    };
    let none = port_fits(&t.g, &t.reg, &land, true, Some(&gone), |_| false);
    assert_eq!(none, Fits::default());
}
