//! Auto connect on the real nodes, the built-in table and the templates.

use terrane_core::project::format::Project;

use super::*;
use crate::wiring::tests::{Graph, registry};

/// What a user reads: the changes and the notices.
fn texts(g: &GraphDoc, reg: &Registry, nodes: &[NodeId]) -> (Vec<String>, Vec<String>) {
    let w = Wiring::new(g, reg);
    let found = w.auto_connect(&nodes.iter().copied().collect());
    let changes = found.changes.iter().map(|c| w.change_text(c));
    (changes.collect(), found.notices)
}

/// The graph after the command; a second one must find nothing.
fn applied(g: &GraphDoc, reg: &Registry) -> GraphDoc {
    let found = Wiring::new(g, reg).auto_connect(&BTreeSet::new());
    let mut after = g.clone();
    found.patch().apply(&mut after).expect("a good patch");
    let again = Wiring::new(&after, reg).auto_connect(&BTreeSet::new());
    assert_eq!(again.changes, [], "a second run changes nothing");
    after
}

/// The templates are right: no wire of them changes. Two of them have open inputs with a clear
/// source, which make them better: soil along the streams, and lakes with a color. In many of
/// them the masks can go from node to node.
#[test]
fn no_wire_of_a_template_changes() {
    let reg = registry();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates");
    let mut more = Vec::new();
    for file in std::fs::read_dir(dir).expect("templates") {
        let path = file.expect("a file").path();
        if path.extension().is_none_or(|e| e != "terrane") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("text");
        let g = Project::from_json_str(&text)
            .expect("project")
            .project
            .graph;
        let found = Wiring::new(&g, &reg).auto_connect(&BTreeSet::new());
        assert!(found.changes.iter().all(|c| c.old.is_none()), "{path:?}");
        assert_eq!(found.notices, [""; 0], "{path:?}");
        applied(&g, &reg);
        let inputs = found.changes.iter().filter_map(|c| c.new.as_ref());
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        more.extend(
            inputs.map(|e| format!("{name}: {} of {}", e.to.port, g.nodes[&e.to.node].type_id)),
        );
    }
    more.sort();
    assert_eq!(
        more,
        [
            "3d-picture: masks of aeolian.snow_cover",
            "3d-picture: masks of water.water_bodies",
            "first-village: flow of datamaps.soil_cover",
            "first-village: masks of water.water_bodies",
            "glacial-valley: masks of aeolian.snow_cover",
            "glacial-valley: masks of erosion.thermal_erosion",
            "glacial-valley: masks of ice.ice_flow",
            "imported-heightmap: masks of erosion.thermal_erosion",
            "imported-heightmap: masks of water.water_bodies",
            "island-and-coast: masks of water.water_bodies",
            "island-with-climate: masks of aeolian.snow_cover",
            "island-with-climate: masks of water.water_bodies",
            "layered-erosion: masks of erosion.hydraulic_erosion",
            "layered-erosion: masks of erosion.thermal_erosion",
            "layered-erosion: masks of ice.ice_carve",
            "life-and-civilization: flow of color.palette_map",
            "life-and-civilization: fresh_water of color.palette_map",
            "life-and-civilization: lakes_and_rivers of route.road_network",
            "life-and-civilization: masks of life.fragment_scatter",
            "life-and-civilization: masks of life.plant_cover",
            "life-and-civilization: masks of water.water_bodies",
            "life-and-civilization: salt_water of color.palette_map",
            "life-and-civilization: water_depth of color.palette_map",
            "mountain-range: masks of aeolian.snow_cover",
            "mountain-range: masks of erosion.thermal_erosion",
            "river-valley: masks of water.river_channel",
            "river-valley: masks of water.water_bodies",
            "topographic-map: masks of water.water_bodies",
            "volcano-island: masks of water.water_bodies",
        ]
    );
}

/// The flow of an erosion before a new mountain does not go to the colors after it. With a wire,
/// and without a later flow, the user gets a notice: the program does not know what is meant.
#[test]
fn a_map_from_before_a_new_shape_is_no_source() {
    let mut s = Graph::new(
        &[
            "landform.landform",
            "erosion.hydraulic_erosion",
            "landform.volcano",
            "color.palette_map",
        ],
        &[
            "landform.landform:height -> erosion.hydraulic_erosion:height",
            "erosion.hydraulic_erosion:height -> landform.volcano:base",
            "landform.volcano:height -> color.palette_map:value",
        ],
    );
    let none: (Vec<String>, Vec<String>) = Default::default();
    assert_eq!(texts(&s.g, &s.reg, &[]), none);
    let (flow, map) = (s.id("erosion.hydraulic_erosion"), s.id("color.palette_map"));
    s.wire((flow, "flow"), (map, "flow"));
    let (changes, notices) = texts(&s.g, &s.reg, &[]);
    assert_eq!(changes, [""; 0]);
    assert_eq!(
        notices,
        [
            "Palette Map uses Hydraulic Erosion, which is before Volcano. So Palette Map does not \
             show the new ground. Put Volcano before Hydraulic Erosion."
        ]
    );
}

/// A graph as in a project that a user connected wrongly: the erosion, then a volcano with lava
/// and water, plants, ore, resources and villages, with the colors on two lines.
fn wrong_graph() -> Graph {
    let mut g = Graph::new(
        &[
            "landform.landform",
            "erosion.hydraulic_erosion",
            "landform.volcano",
            "landform.lava_flow",
            "water.water_bodies",
            "datamaps.soil_cover",
            "life.plant_cover",
            "resources.mineral_deposits",
            "life.mask_collector",
            "basic.combine_masks",
            "resources.resource_map",
            "resources.settlements",
            "color.palette_map",
            "color.water_tint",
            "color.color_layers",
            "basic.output",
        ],
        &[
            "landform.landform:height -> erosion.hydraulic_erosion:height",
            "erosion.hydraulic_erosion:height -> landform.volcano:base",
            "landform.volcano:height -> landform.lava_flow:height",
            "landform.volcano:crater -> landform.lava_flow:vents",
            "landform.lava_flow:height -> water.water_bodies:height",
            "landform.lava_flow:lava -> water.water_bodies:lava",
            "water.water_bodies:height -> datamaps.soil_cover:height",
            "water.water_bodies:flow -> datamaps.soil_cover:flow",
            "erosion.hydraulic_erosion:sediment -> datamaps.soil_cover:sediment",
            "water.water_bodies:height -> life.plant_cover:height",
            "water.water_bodies:masks -> life.plant_cover:masks",
            "water.water_bodies:fresh_water -> life.plant_cover:water",
            "water.water_bodies:water -> life.plant_cover:wetness",
            "water.water_bodies:height -> resources.mineral_deposits:height",
            "water.water_bodies:masks -> resources.mineral_deposits:masks",
            "landform.volcano:volcano -> resources.mineral_deposits:volcanic",
            "life.plant_cover:masks -> life.mask_collector:masks",
            "resources.mineral_deposits:masks -> life.mask_collector:masks_2",
            "datamaps.soil_cover:mask -> basic.combine_masks:masks",
            "water.water_bodies:height -> resources.resource_map:height",
            "life.mask_collector:masks -> resources.resource_map:masks",
            "basic.combine_masks:mask -> resources.resource_map:soil",
            "resources.mineral_deposits:places -> resources.resource_map:mineral_places",
            "water.water_bodies:height -> resources.settlements:height",
            "resources.resource_map:masks -> resources.settlements:masks",
            "resources.resource_map:places -> resources.settlements:mineral_places",
            "resources.resource_map:land -> resources.settlements:area",
            "water.water_bodies:height -> color.palette_map:value",
            "erosion.hydraulic_erosion:flow -> color.palette_map:flow",
            "water.water_bodies:salt_water -> color.palette_map:salt_water",
            "water.water_bodies:fresh_water -> color.palette_map:fresh_water",
            "water.water_bodies:water_depth -> color.palette_map:water_depth",
            "color.palette_map:color -> color.water_tint:color",
            "water.water_bodies:water_depth -> color.water_tint:water_depth",
            "water.water_bodies:water_type -> color.water_tint:water_type",
            "color.palette_map:color -> color.color_layers:base",
            "resources.settlements:town_layer -> color.color_layers:layers",
            "color.color_layers:color -> basic.output:color",
        ],
    );
    g.g.connect(Edge {
        from: PortRef::new(g.id("life.plant_cover"), "density"),
        to: PortRef::new(g.id("basic.combine_masks"), "masks"),
        slot: 1,
    })
    .expect("a second mask");
    g
}

#[test]
fn a_graph_with_the_usual_mistakes_is_repaired() {
    let s = wrong_graph();
    let (changes, notices) = texts(&s.g, &s.reg, &[]);
    assert_eq!(
        changes,
        [
            "Disconnected Sediment of Hydraulic Erosion from Sediment of Soil Cover. Sediment of \
             Hydraulic Erosion is from before Volcano changed the ground. Without this wire, Soil \
             Cover looks at the new ground.",
            "Disconnected Water of Water Bodies from Wetness of Plant Cover. Water is not wet \
             ground. Without this wire, flat ground is wet.",
            "Changed Mask set of Mineral Deposits: now Mask set of Plant Cover, before Mask set of Water \
             Bodies. Mask set of Plant Cover has all masks of Water Bodies too.",
            "Changed Mask set of Resource Map: now Mask set of Mineral Deposits, before Mask set of Mask \
             Set Merge. Mask set of Mineral Deposits has all masks of Mask Set Merge too.",
            "Changed Soil of Resource Map: now Soil of Soil Cover, before Mask of Mask Combine. \
             Plants are not soil.",
            "Disconnected Land of Resource Map from Area of Settlements. Mask set has this map \
             already, so it counted two times.",
            "Changed Flow of Palette Map: now Flow of Water Bodies, before Flow of Hydraulic \
             Erosion. Flow of Hydraulic Erosion is from before Volcano changed the ground.",
            "Changed Base of Color Layers: now Color of Water Tint, before Color of Palette Map. \
             Water Tint colors rivers, lakes and the sea. Before, nothing used the result of \
             Water Tint.",
        ]
    );
    assert_eq!(
        notices,
        [
            "Water Bodies gets no masks from Hydraulic Erosion. Volcano makes a new ground, and \
             the old masks do not fit it.",
            "Nothing uses the result of Mask Set Merge. Connect it, or delete the node.",
            "Nothing uses the result of Mask Combine. Connect it, or delete the node.",
        ]
    );
    let after = applied(&s.g, &s.reg);
    assert_eq!(
        after.nodes, s.g.nodes,
        "no node is added, changed or deleted"
    );
    assert_eq!(after.check(&s.reg), s.g.check(&s.reg));
}

#[test]
fn only_the_selected_nodes_change() {
    let s = wrong_graph();
    let (changes, notices) = texts(&s.g, &s.reg, &[s.id("life.plant_cover")]);
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(changes[0].starts_with("Disconnected Water"), "{changes:?}");
    assert_eq!(notices, [""; 0]);
}

/// Loose nodes get their ground and then all other clear wires.
#[test]
fn open_inputs_get_their_clear_source() {
    let s = Graph::new(
        &[
            "landform.landform",
            "water.water_bodies",
            "life.plant_cover",
            "color.water_tint",
        ],
        &["landform.landform:height -> water.water_bodies:height"],
    );
    let (changes, notices) = texts(&s.g, &s.reg, &[]);
    let starts = [
        "Connected Height of Water Bodies to Height of Plant Cover.",
        "Connected Fresh water of Water Bodies to Fresh water of Plant Cover.",
        "Connected Mask set of Water Bodies to Mask set of Plant Cover.",
    ];
    for t in starts {
        assert!(changes.iter().any(|c| c.starts_with(t)), "{t}: {changes:?}");
    }
    // the picture of the plants is no color of the ground
    let open = "Color of Water Tint is not connected. Connect Color of Palette Map to Color.";
    assert!(notices.iter().any(|n| n == open), "{notices:?} {changes:?}");
    applied(&s.g, &s.reg);
}

/// What the rules do not know stays: a painted mask for Soil, a depth through Field Math, an
/// overlap of masks, and a tint that the picture uses in another place.
#[test]
fn a_wire_that_can_be_meant_stays() {
    let mut s = Graph::new(
        &[
            "landform.landform",
            "water.water_bodies",
            "datamaps.soil_cover",
            "paint.paint_mask",
            "resources.resource_map",
            "basic.field_math",
            "color.palette_map",
            "color.water_tint",
            "color.color_layers",
            "basic.output",
        ],
        &[
            "landform.landform:height -> water.water_bodies:height",
            "water.water_bodies:height -> datamaps.soil_cover:height",
            "water.water_bodies:height -> resources.resource_map:height",
            "paint.paint_mask:mask -> resources.resource_map:soil",
            "water.water_bodies:water_depth -> basic.field_math:a",
            "basic.field_math:height -> color.water_tint:water_depth",
            "water.water_bodies:height -> color.palette_map:value",
            "color.palette_map:color -> color.water_tint:color",
            "color.palette_map:color -> color.color_layers:base",
            "color.water_tint:color -> color.color_layers:layers",
            "color.color_layers:color -> basic.output:color",
        ],
    );
    let found = Wiring::new(&s.g, &s.reg).auto_connect(&BTreeSet::new());
    assert!(found.changes.iter().all(|c| c.old.is_none()), "{found:?}");

    s = wrong_graph();
    let join = s.id("basic.combine_masks");
    let overlap = ParamValue::Enum("overlap".into());
    let node = s.g.nodes.get_mut(&join).expect("node");
    node.params.set("operation", overlap);
    let (changes, _) = texts(&s.g, &s.reg, &[s.id("resources.resource_map")]);
    assert!(!changes.iter().any(|c| c.contains("Soil")), "{changes:?}");
}

#[test]
fn settlements_gets_the_masks_of_resource_map() {
    let s = Graph::new(
        &[
            "landform.landform",
            "water.water_bodies",
            "life.plant_cover",
            "resources.resource_map",
            "resources.settlements",
        ],
        &[
            "landform.landform:height -> water.water_bodies:height",
            "water.water_bodies:height -> life.plant_cover:height",
            "water.water_bodies:masks -> life.plant_cover:masks",
            "water.water_bodies:height -> resources.resource_map:height",
            "life.plant_cover:masks -> resources.resource_map:masks",
            "water.water_bodies:height -> resources.settlements:height",
            "life.plant_cover:masks -> resources.settlements:masks",
        ],
    );
    let (changes, _) = texts(&s.g, &s.reg, &[s.id("resources.settlements")]);
    assert!(
        changes[0].starts_with(
            "Changed Mask set of Settlements: now Mask set of Resource Map, before Mask set of Plant Cover."
        ),
        "{changes:?}"
    );
}

#[test]
fn a_wrong_pair_is_never_made_or_suggested() {
    let reg = registry();
    let (water, plants) = (
        reg.spec("water.water_bodies").expect("water"),
        reg.spec("life.plant_cover").expect("plants"),
    );
    let out = water.output("water").expect("output");
    let input = first_input(Chains::builtin(), water, out, plants);
    assert_eq!(input, Some("water"), "not the primary input Wetness");
}

#[test]
fn the_summary_counts_each_kind() {
    let wire = |slot| Edge {
        from: PortRef::new(NodeId(0), "a"),
        to: PortRef::new(NodeId(1), "b"),
        slot,
    };
    let change = |old: bool, new: bool| WireChange {
        old: old.then(|| wire(0)),
        new: new.then(|| wire(1)),
        why: String::new(),
    };
    let text = |changes: &[WireChange]| {
        AutoConnect {
            changes: changes.to_vec(),
            notices: Vec::new(),
        }
        .summary()
    };
    let (new, other, gone) = (change(false, true), change(true, true), change(true, false));
    assert_eq!(text(&[]), "No wires changed.");
    assert_eq!(text(std::slice::from_ref(&new)), "Connected 1 wire.");
    assert_eq!(
        text(&[new.clone(), new, other.clone(), gone.clone()]),
        "Connected 2 wires, changed 1, removed 1."
    );
    assert_eq!(text(&[other, gone]), "Changed 1 wire, removed 1.");
}

/// The good land is the only wire from Resource Map: its masks must come before that wire goes, or
/// Settlements loses the resources.
#[test]
fn settlements_keeps_the_resources_when_the_area_wire_goes() {
    let s = Graph::new(
        &[
            "landform.landform",
            "resources.resource_map",
            "resources.settlements",
        ],
        &[
            "landform.landform:height -> resources.resource_map:height",
            "landform.landform:height -> resources.settlements:height",
            "resources.resource_map:land -> resources.settlements:area",
        ],
    );
    let (changes, _) = texts(&s.g, &s.reg, &[]);
    let has = |t: &str| changes.iter().any(|c| c.starts_with(t));
    assert!(
        has("Connected Mask set of Resource Map to Mask set of Settlements."),
        "{changes:?}"
    );
    assert!(has("Disconnected Land of Resource Map"), "{changes:?}");
    applied(&s.g, &s.reg);
}

/// The mask of a shape shows where that shape is, also when another shape comes later. So its wire
/// gives no notice, such as "Put Volcano before Volcano".
#[test]
fn the_mask_of_a_shape_is_not_old_ground() {
    let mut s = Graph::new(
        &[
            "landform.landform",
            "landform.volcano",
            "basic.blur",
            "resources.mineral_deposits",
        ],
        &[
            "landform.landform:height -> landform.volcano:base",
            "landform.volcano:height -> basic.blur:height",
            "landform.landform:mask -> basic.blur:fx.mask",
            "landform.volcano:volcano -> resources.mineral_deposits:volcanic",
        ],
    );
    let (one, blur) = (s.id("landform.volcano"), s.id("basic.blur"));
    let two = s.g.add_node(NodeDoc::new("landform.volcano"));
    let flat = s.g.add_node(NodeDoc::new("path.flatten_area"));
    s.g.disconnect(&Edge {
        from: PortRef::new(one, "height"),
        to: PortRef::new(blur, "height"),
        slot: 0,
    });
    s.wire((one, "height"), (two, "base"));
    s.wire((two, "height"), (flat, "height"));
    s.wire((flat, "height"), (blur, "height"));
    let ore = s.id("resources.mineral_deposits");
    s.wire((flat, "height"), (ore, "height"));
    let (changes, notices) = texts(&s.g, &s.reg, &[blur, ore]);
    assert_eq!((changes, notices), Default::default());
}

/// A plan for a selected node can only change the inputs of that node.
#[test]
fn a_node_that_is_not_selected_gets_no_wire() {
    let s = Graph::new(
        &[
            "landform.landform",
            "water.water_bodies",
            "color.palette_map",
            "color.water_tint",
        ],
        &["water.water_bodies:water_depth -> color.water_tint:water_depth"],
    );
    let tint = s.id("color.water_tint");
    let found = Wiring::new(&s.g, &s.reg).auto_connect(&[tint].into());
    for c in &found.changes {
        assert_eq!(c.new.as_ref().expect("a new wire").to.node, tint, "{c:?}");
    }
}
