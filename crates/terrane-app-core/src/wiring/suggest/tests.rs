//! The suggestions on the real nodes and the built-in chains table, with a sweep over every
//! installed node type.

use super::*;
use crate::wiring::tests::{
    BLEND, Graph, HYDRAULIC, LANDFORM, PALETTE, SLOPE, THERMAL, TINT, WATER,
};

const NOISE: &str = "basic.noise";
const BLUR: &str = "basic.blur";
const OUTPUT: &str = "basic.output";

/// The groups as lines: the caption, then the entries by key.
fn show(groups: &[Group]) -> Vec<String> {
    groups
        .iter()
        .map(|g| {
            let keys: Vec<String> = g.entries.iter().map(Suggestion::key).collect();
            format!("{:?} {}", g.kind, keys.join(" "))
        })
        .collect()
}

fn of(g: &Graph, t: &str) -> Vec<String> {
    show(&Wiring::new(&g.g, &g.reg).suggestions(g.id(t), false))
}

fn texts(list: &[Suggestion]) -> Vec<&str> {
    list.iter().map(|s| s.text.as_str()).collect()
}

fn hover_in(g: &Graph, t: &str, port: &str) -> Vec<String> {
    let list = Wiring::new(&g.g, &g.reg).connect_from(&PortRef::new(g.id(t), port));
    list.iter().map(Suggestion::key).collect()
}

fn hover_out(g: &Graph, t: &str, port: &str) -> Vec<String> {
    let list = Wiring::new(&g.g, &g.reg).connect_to(&PortRef::new(g.id(t), port));
    list.iter().map(Suggestion::key).collect()
}

#[test]
fn a_lone_landform_gets_the_next_nodes_of_the_table() {
    let g = Graph::new(&[LANDFORM], &[]);
    let groups = Wiring::new(&g.g, &g.reg).suggestions(NodeId(0), false);
    assert_eq!(
        show(&groups),
        ["AddNext 0:out:height>+erosion.hydraulic_erosion:in:height \
             0:out:height>+basic.field_math:in:a 0:out:height>+basic.output:in:height"],
        "a graph without an Output gets one as the last chip"
    );
    let first = &groups[0].entries[0];
    assert_eq!(first.text, "Hydraulic Erosion");
    assert_eq!(first.name(), "Add next: Hydraulic Erosion");
    assert_eq!(
        first.why.as_deref(),
        Some("Water cuts valleys into the large shape.")
    );
}

/// No node in the graph can feed the Height: the table names node types.
#[test]
fn a_required_input_without_a_source_gets_node_types() {
    let g = Graph::new(&[HYDRAULIC], &[]);
    let groups = Wiring::new(&g.g, &g.reg).suggestions(NodeId(0), false);
    let kinds: Vec<GroupKind> = groups.iter().map(|g| g.kind).collect();
    assert_eq!(kinds, [GroupKind::ConnectFrom, GroupKind::AddNext]);
    assert_eq!(
        show(&groups)[0],
        "ConnectFrom +landform.landform:out:height>0:in:height \
         +basic.noise:out:height>0:in:height +basic.field_math:out:height>0:in:height"
    );
    assert_eq!(groups[0].entries[0].name(), "Connect from: Landform");
    assert!(groups[0].entries[0].why.is_some());
}

#[test]
fn ports_in_the_graph_go_before_node_types_and_connect_to_is_the_other_side() {
    let g = Graph::new(&[LANDFORM, HYDRAULIC], &[]);
    assert_eq!(
        of(&g, HYDRAULIC)[0],
        "ConnectFrom 0:out:height>1:in:height",
        "no node types when the graph has a source"
    );
    let groups = Wiring::new(&g.g, &g.reg).suggestions(NodeId(0), false);
    let kinds: Vec<GroupKind> = groups.iter().map(|g| g.kind).collect();
    assert_eq!(kinds, [GroupKind::AddNext, GroupKind::ConnectTo]);
    let to = &groups[1].entries[0];
    assert_eq!(to.key(), "0:out:height>1:in:height");
    assert_eq!(to.name(), "Connect to: Hydraulic Erosion, Height");
    assert_eq!(
        to.why.as_deref(),
        Some("Water cuts valleys into the large shape.")
    );
}

/// Each required input gets its best source before one gets its second, and an output is there
/// once: two chips "Landform, Height" would look the same.
#[test]
fn each_required_input_of_mask_blend_gets_a_source() {
    let mut g = Graph::new(&[LANDFORM, NOISE, BLEND], &[]);
    assert_eq!(
        of(&g, BLEND)[0],
        "ConnectFrom 1:out:height>2:in:a 0:out:height>2:in:b 0:out:mask>2:in:mask"
    );
    // the shape at A is no source for B, also when it is the only one
    g.wire((NodeId(1), "height"), (NodeId(2), "a"));
    assert_eq!(hover_in(&g, BLEND, "b"), ["0:out:height>2:in:b"]);
    assert!(!hover_out(&g, NOISE, "height").contains(&"1:out:height>2:in:b".to_string()));
    // the wired input takes no second wire
    assert!(hover_in(&g, BLEND, "a").is_empty());
}

#[test]
fn a_control_needs_an_entry_of_the_table() {
    let paint = "paint.paint_mask";
    let mut g = Graph::new(
        &[LANDFORM, HYDRAULIC, paint, SLOPE, "surface.rock_layers"],
        &["landform.landform:height -> erosion.hydraulic_erosion:height"],
    );
    // Area has an entry for Paint Mask, but not for Slope
    assert_eq!(hover_in(&g, HYDRAULIC, "area"), ["2:out:mask>1:in:area"]);
    assert!(hover_out(&g, paint, "mask").contains(&"2:out:mask>1:in:area".to_string()));
    // Rock Layers has an output Hardness: the same label is not enough
    for port in ["hardness", "rain", "uplift", "masks"] {
        assert!(hover_in(&g, HYDRAULIC, port).is_empty(), "{port}");
    }
    // the primary input of Landform is a control too: only Noise has an entry for it
    let to = hover_out(&g, "surface.rock_layers", "height");
    assert_eq!(to, ["4:out:height>3:in:height"]);
    assert!(hover_out(&g, "surface.rock_layers", "hardness").is_empty());
    // the optional input is the last group, after the next nodes
    g.wire((NodeId(1), "height"), (NodeId(4), "height"));
    let groups = of(&g, HYDRAULIC);
    assert!(groups[0].starts_with("AddNext "), "{groups:?}");
    assert_eq!(groups.last().unwrap(), "ConnectFrom 2:out:mask>1:in:area");
}

#[test]
fn the_optional_inputs_join_the_required_ones_below_one_caption() {
    let g = Graph::new(&[HYDRAULIC, PALETTE], &[]);
    let groups = of(&g, PALETTE);
    assert_eq!(
        groups[0],
        "ConnectFrom 0:out:height>1:in:value 0:out:flow>1:in:flow"
    );
    let from = groups.iter().filter(|g| g.starts_with("ConnectFrom"));
    assert_eq!(from.count(), 1);
}

#[test]
fn the_next_output_gets_suggestions_when_the_first_has_a_wire() {
    let g = Graph::lesson_chain();
    // Height and Flow of Hydraulic Erosion have wires; Flow direction has only a default
    assert_eq!(
        of(&g, HYDRAULIC)[0],
        "AddNext 1:out:flow_dir>+datamaps.direction_hue:in:vector"
    );
    // Water Bodies: Water surface is a height, but no ground to erode and no final height
    let w = Wiring::new(&g.g, &g.reg);
    let groups = w.suggestions(g.id(WATER), false);
    assert_eq!(
        show(&groups),
        [
            "AddNext 3:out:water_surface>+color.palette_map:in:value",
            "ConnectTo 3:out:water_depth>4:in:water_depth 3:out:fresh_water>4:in:fresh_water 3:out:salt_water>4:in:salt_water",
        ]
    );
    assert_eq!(groups[0].entries[0].why, None, "a default has no sentence");
}

#[test]
fn a_depth_is_no_ground_but_the_height_is() {
    let g = Graph::new(
        &[LANDFORM, THERMAL, BLUR],
        &["landform.landform:height -> erosion.thermal_erosion:height"],
    );
    assert!(hover_out(&g, THERMAL, "debris").is_empty());
    assert_eq!(
        hover_out(&g, THERMAL, "height"),
        ["1:out:height>2:in:height"]
    );
    // a depth goes to a port with its name
    let g = Graph::new(&[WATER, "render.camera_view"], &[]);
    assert_eq!(
        hover_out(&g, WATER, "water_depth"),
        ["0:out:water_depth>1:in:water"]
    );
}

#[test]
fn no_suggestion_makes_a_loop() {
    let g = Graph::new(
        &[NOISE, BLUR, "basic.field_math"],
        &[
            "basic.noise:height -> basic.blur:height",
            "basic.blur:height -> basic.field_math:a",
        ],
    );
    // Field Math has a free input B, and Blur is above it
    assert!(hover_out(&g, "basic.field_math", "height").is_empty());
    // a hidden link of Send and Receive counts too
    let mut g = Graph::new(
        &["basic.receive", BLUR, "basic.send", BLEND],
        &["basic.receive:height -> basic.blur:height"],
    );
    for i in [0, 2] {
        let params = &mut g.g.nodes.get_mut(&NodeId(i)).unwrap().params;
        params.set(
            "channel",
            terrane_core::params::ParamValue::Text("a".into()),
        );
    }
    g.wire((NodeId(3), "height"), (NodeId(2), "height"));
    assert!(hover_in(&g, BLEND, "a").is_empty());
}

#[test]
fn an_input_for_many_wires_stays_open() {
    let mut g = Graph::new(&[LANDFORM, "compose.layer_stack", NOISE], &[]);
    g.wire((NodeId(0), "height"), (NodeId(1), "layers"));
    assert_eq!(
        hover_in(&g, "compose.layer_stack", "layers"),
        ["2:out:height>1:in:layers"],
        "not the layer that is there"
    );
}

#[test]
fn output_opens_the_build_tab_when_it_has_a_wire() {
    let mut g = Graph::new(&[NOISE, OUTPUT, BLUR, PALETTE], &[]);
    assert_eq!(of(&g, OUTPUT).len(), 1);
    assert!(of(&g, OUTPUT)[0].starts_with("ConnectFrom 0:out:height>1:in:height"));
    g.wire((NodeId(0), "height"), (NodeId(1), "height"));
    let groups = Wiring::new(&g.g, &g.reg).suggestions(NodeId(1), false);
    assert_eq!(
        show(&groups),
        ["OpenBuild build", "ConnectFrom 3:out:color>1:in:color"]
    );
    assert_eq!(groups[0].kind.caption(), None);
    assert_eq!(groups[0].entries[0].name(), "Open Build tab");
    // nothing is taken from an Output
    assert!(hover_out(&g, OUTPUT, "height").is_empty());
    assert!(hover_in(&g, BLUR, "height").contains(&"0:out:height>2:in:height".to_string()));
}

/// Placement hands on what it gets, so only an output behind a wired input has data.
#[test]
fn a_node_for_many_kinds_uses_the_output_of_its_wired_input() {
    let mut g = Graph::new(&[PALETTE, "compose.placement"], &[]);
    let next = |g: &Graph| {
        let groups = of(g, "compose.placement");
        groups.into_iter().find(|s| s.starts_with("AddNext"))
    };
    assert!(next(&g).unwrap().contains("1:out:height>"));
    g.wire((NodeId(0), "color"), (NodeId(1), "color"));
    assert_eq!(
        next(&g).unwrap(),
        "AddNext 1:out:color>+basic.output:in:color 1:out:color>+render.light_bake:in:color"
    );
}

#[test]
fn a_lesson_has_only_the_chips_of_the_table() {
    let mut g = Graph::new(&[LANDFORM, HYDRAULIC, "landform.plane", OUTPUT], &[]);
    let of = |g: &Graph, id: u64| show(&Wiring::new(&g.g, &g.reg).suggestions(NodeId(id), true));
    assert_eq!(of(&g, 0).len(), 1);
    assert!(of(&g, 0)[0].starts_with("AddNext 0:out:height>+erosion.hydraulic_erosion"));
    assert!(of(&g, 1)[0].starts_with("AddNext "), "no Connect from");
    assert!(of(&g, 2).is_empty(), "no defaults");
    g.wire((NodeId(0), "height"), (NodeId(3), "height"));
    assert!(of(&g, 0).is_empty(), "only the first output");
    assert!(of(&g, 3).is_empty(), "no Open Build tab");
}

#[test]
fn a_suggestion_has_the_name_that_the_user_gave() {
    let mut g = Graph::new(&[NOISE, BLUR], &[]);
    g.g.nodes.get_mut(&NodeId(1)).unwrap().label = Some("Soft hills".into());
    let w = Wiring::new(&g.g, &g.reg);
    let list = w.connect_to(&PortRef::new(NodeId(0), "height"));
    assert_eq!(texts(&list), ["Soft hills, Height"]);
}

#[test]
fn equal_suggestions_are_in_order_of_distance_then_id() {
    let mut g = Graph::new(&[NOISE, BLUR, BLUR, BLUR, BLUR], &[]);
    for (i, x) in [(1, 900.0), (2, 300.0), (3, -300.0), (4, 100.0)] {
        g.g.nodes.get_mut(&NodeId(i)).unwrap().pos = [x, 0.0];
    }
    assert_eq!(
        hover_out(&g, NOISE, "height"),
        [
            "0:out:height>4:in:height",
            "0:out:height>2:in:height",
            "0:out:height>3:in:height"
        ]
    );
}

#[test]
fn unknown_nodes_and_ports_have_no_suggestions() {
    let g = Graph::new(&[NOISE], &[]);
    let w = Wiring::new(&g.g, &g.reg);
    assert!(w.suggestions(NodeId(9), false).is_empty());
    for port in [
        PortRef::new(NodeId(9), "height"),
        PortRef::new(NodeId(0), "nope"),
    ] {
        assert!(w.connect_to(&port).is_empty());
        assert!(w.connect_from(&port).is_empty());
    }
}

/// The framework mask is offered only when the table names it.
#[test]
fn the_framework_mask_needs_an_entry() {
    let paint = "paint.paint_mask";
    let g = Graph::new(&[paint, BLUR], &[]);
    let port = PortRef::new(NodeId(1), FX_MASK);
    let w = Wiring::new(&g.g, &g.reg);
    assert!(w.connect_from(&port).is_empty());
    let table = Chains::parse(
        r#"{"version": 1, "chains": [{"from": {"type": "paint.paint_mask", "port": "mask"},
            "to": {"type": "basic.blur", "port": "fx.mask"}, "why": "Blur only there."}]}"#,
    )
    .unwrap();
    assert!(table.check(&g.reg).is_empty());
    let w = Wiring {
        chains: &table,
        ..w
    };
    assert_eq!(texts(&w.connect_from(&port)), ["Paint Mask, Mask"]);
    let out = PortRef::new(NodeId(0), "mask");
    assert_eq!(texts(&w.connect_to(&out)), ["Blur, Mask"]);
}

/// Apply one suggestion to a copy of the graph and check every rule on the result, without the
/// code that made the suggestion.
fn check(g: &Graph, s: &Suggestion) {
    let key = s.key();
    let mut after = g.g.clone();
    let (from, to) = match &s.step {
        Step::Connect { from, to } => (from.clone(), to.clone()),
        Step::AddAfter {
            from,
            type_id,
            to_port,
        } => {
            let id = after.add_node(NodeDoc::new(type_id));
            (from.clone(), PortRef::new(id, to_port))
        }
        Step::AddBefore {
            type_id,
            from_port,
            to,
        } => {
            let id = after.add_node(NodeDoc::new(type_id));
            (PortRef::new(id, from_port), to.clone())
        }
        Step::OpenBuild => {
            assert_eq!(g.g.nodes.len(), after.nodes.len());
            return;
        }
    };
    let spec = |id| g.reg.spec(&after.nodes[&id].type_id).expect("installed");
    let (source, target) = (spec(from.node), spec(to.node));
    let out = source.output(&from.port).expect("an output");
    let input = target.input(&to.port).expect("no framework mask");
    assert!(fits(out.kind, input.kind), "{key}: needs a Convert node");
    let control = ["hardness", "rain"].contains(&input.id);
    assert!(!control, "{key}: Hardness and Rain are never offered");
    let into: Vec<&Edge> = g.g.edges.iter().filter(|e| e.to == to).collect();
    assert!(input.variadic || into.is_empty(), "{key}: replaces a wire");
    let twice = g.g.edges.iter().any(|e| {
        e.from == from
            && e.to.node == to.node
            && target
                .input(&e.to.port)
                .is_some_and(|i| i.kind == input.kind)
    });
    assert!(!twice, "{key}: the same data twice");
    let issues = after.check(&g.reg).len();
    let slot = into.len() as u32;
    after
        .connect(Edge { from, to, slot })
        .unwrap_or_else(|e| panic!("{key}: {e}"));
    assert!(after.check(&g.reg).len() <= issues, "{key}: a new issue");
}

/// Check all suggestions of a node, and the ones of each of its ports.
fn check_node(g: &Graph, node: NodeId) -> Vec<Group> {
    let w = Wiring::new(&g.g, &g.reg);
    let groups = w.suggestions(node, false);
    let mut kinds = BTreeSet::new();
    for group in &groups {
        assert!(
            kinds.insert(format!("{:?}", group.kind)),
            "one caption once"
        );
        assert!((1..=MAX_SUGGESTIONS).contains(&group.entries.len()));
        let mut keys = BTreeSet::new();
        for s in &group.entries {
            assert_eq!(s.kind, group.kind);
            assert!(keys.insert(s.key()), "{} is there twice", s.key());
            check(g, s);
        }
    }
    let spec = w.spec(node).expect("installed");
    let outs = spec.outputs.iter().map(|o| PortRef::new(node, o.id));
    let ins = spec.inputs.iter().map(|i| PortRef::new(node, i.id));
    let to = outs.map(|p| w.connect_to(&p));
    for list in to.chain(ins.map(|p| w.connect_from(&p))) {
        assert!(list.len() <= MAX_SUGGESTIONS);
        list.iter().for_each(|s| check(g, s));
    }
    groups
}

/// Every installed type, new and alone: a next step for each one except Output, and it is not a
/// node of the same type.
#[test]
fn every_installed_type_has_a_next_step() {
    let mut g = Graph::new(&[], &[]);
    let types: Vec<&str> = g.reg.iter().map(|n| n.spec().type_id).collect();
    assert!(types.len() >= 100);
    for t in types {
        g.g = GraphDoc::new();
        let id = g.g.add_node(NodeDoc::new(t));
        let groups = check_node(&g, id);
        let next = groups.iter().find(|g| g.kind == GroupKind::AddNext);
        if t == OUTPUT {
            assert!(groups.is_empty(), "{t}: {:?}", show(&groups));
            continue;
        }
        let next = next.unwrap_or_else(|| panic!("{t} has no next step"));
        for s in &next.entries {
            let Step::AddAfter { type_id, .. } = s.step else {
                panic!("{t}: {}", s.key());
            };
            assert_ne!(type_id, t);
        }
    }
}

/// Every installed type beside a finished terrain, and all pairs of types with and without a
/// wire: each suggestion keeps the rules.
#[test]
fn every_suggestion_for_every_installed_type_is_valid() {
    let mut g = Graph::lesson_chain();
    let types: Vec<&'static NodeSpec> = g.reg.iter().map(|n| n.spec()).collect();
    for t in [TINT, "path.path", "paint.paint_mask", "life.plant_cover"] {
        g.g.add_node(NodeDoc::new(t));
    }
    let terrain = g.g.clone();
    let mut seen = 0;
    for t in &types {
        g.g = terrain.clone();
        let id = g.g.add_node(NodeDoc::new(t.type_id));
        seen += check_node(&g, id).len();
        // and with the wires that an add makes
        for wire in Wiring::new(&g.g, &g.reg).extra_wires(id, &[g.id(WATER)]) {
            g.g.connect(wire).expect("fits");
        }
        for id in terrain.nodes.keys().chain([&id]) {
            seen += check_node(&g, *id).len();
        }
    }
    for a in &types {
        for b in &types {
            g.g = GraphDoc::new();
            let from = g.g.add_node(NodeDoc::new(a.type_id));
            let to = g.g.add_node(NodeDoc::new(b.type_id));
            seen += check_node(&g, from).len();
            if let Some((o, i)) = first_link(Chains::builtin(), a, b) {
                g.wire((from, o), (to, i));
                seen += check_node(&g, from).len() + check_node(&g, to).len();
            }
        }
    }
    assert!(seen > 10_000, "{seen}");
}
