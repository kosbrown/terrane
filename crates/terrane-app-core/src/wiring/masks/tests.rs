//! Masks along the ground, on the real nodes and the built-in table.

use std::sync::Arc;

use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::{Engine, Plan, Step, StepKind};
use terrane_core::eval::request::EvalOpts;
use terrane_core::graph::GraphSnapshot;
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

use super::*;
use crate::wiring::tests::{Graph, HYDRAULIC, LANDFORM, THERMAL, WATER, registry};

const SNOW: &str = "aeolian.snow_cover";
const PLANTS: &str = "life.plant_cover";
const MINERALS: &str = "resources.mineral_deposits";
const WAYS: &str = "resources.natural_ways";
const RIVER: &str = "water.river_channel";
const VOLCANO: &str = "landform.volcano";

const LINE: [&str; 9] = [
    "landform.landform",
    "erosion.hydraulic_erosion",
    "erosion.thermal_erosion",
    "ice.ice_carve",
    "water.water_bodies",
    "aeolian.snow_cover",
    "aeolian.wind_sand",
    "ice.pack_ice",
    "erosion.talus_apron",
];

/// The line of 8 nodes after a Landform, with and without the Masks wires.
fn line(masks: bool) -> Graph {
    let mut s = Graph::new(&LINE, &[]);
    for i in 1..LINE.len() as u64 {
        s.wire((NodeId(i - 1), "height"), (NodeId(i), "height"));
        if masks && i > 1 {
            s.wire((NodeId(i - 1), "masks"), (NodeId(i), "masks"));
        }
    }
    s
}

/// The masks of the nodes of [`LINE`].
const OWN: [&[&str]; 9] = [
    &[],
    &["wear", "deposit", "flow"],
    &["debris", "debris_depth"],
    &["ice", "ice_depth", "wear", "deposit"],
    &[
        "water",
        "water_depth",
        "fresh_water",
        "salt_water",
        "sea",
        "flow",
    ],
    &["snow", "snow_depth"],
    &["sand", "sand_depth"],
    &["ice", "ice_depth"],
    &["debris", "debris_depth"],
];

/// A picture of 2048 pixels at the end of 8 nodes. The Masks wires must cost no run of a node: the
/// nodes read Masks on the same region as Height. What they cost is a copy of the masks where a
/// node needs a border; on the same region the set shares them.
#[test]
fn masks_in_a_line_cost_no_more_runs() {
    let engine = Engine::new(Arc::new(registry()), Budget::new(8 << 30));
    let plans = [false, true].map(|masks| {
        let g = GraphSnapshot::new(line(masks).g, 0);
        let (to, r) = (
            PortRef::new(NodeId(8), "height"),
            WorldInfo::default().grid_region(2048),
        );
        let plan = engine.plan(&g, &to, r, &EvalOpts::default());
        plan.expect("a plan")
    });
    let runs = |p: &Plan| -> Vec<(NodeId, Region, String)> {
        let step = |s: &Step| (s.node, s.region, s.kind.name().to_string());
        p.steps.iter().map(step).collect()
    };
    assert_eq!(runs(&plans[0]), runs(&plans[1]));

    // the copies of the masks beside the maps that the nodes make
    let reg = registry();
    let (mut copies, mut maps, mut largest) = (0, 0, 0);
    let eval = |s: &&Step| matches!(s.kind, StepKind::Eval);
    for s in plans[1].steps.iter().filter(eval) {
        let px = s.region.pixel_count() * 4;
        let outputs = reg.spec(&s.type_id).expect("a node").outputs.iter();
        let channels = outputs.filter_map(|o| o.kind.field_kind().map(|k| u64::from(k.channels())));
        maps += px * channels.sum::<u64>();
        let b = s.inputs.iter().find(|b| b.input == "masks");
        if b.is_some_and(|b| !b.sources.is_empty() && b.region != s.region) {
            let before = OWN[..s.node.0 as usize].iter().flat_map(|k| k.iter());
            let copy = px * before.collect::<BTreeSet<_>>().len() as u64;
            copies += copy;
            largest = largest.max(copy);
        }
    }
    let mb = [copies, maps, largest].map(|b| b >> 20);
    println!(
        "MB: {} copies of masks, {} maps of the nodes, {} largest copy",
        mb[0], mb[1], mb[2]
    );
    // the cache can drop the copies of the steps before: only the masks of one step must fit
    assert!(mb[2] < 300, "{mb:?} MB");
}

impl Graph {
    /// Add `new` after `from`, or into the Height wire from `from` to `to`, as the user does.
    /// Returns the message.
    fn put(&mut self, new: &str, from: &str, to: Option<&str>) -> Option<String> {
        let (id, from) = (NodeId(self.g.next_id), self.id(from));
        let height = |a: NodeId, b: NodeId| Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, "height"),
            slot: 0,
        };
        let mut patch = add_patch(id, NodeDoc::new(new), Some(&height(from, id)));
        if let Some(to) = to.map(|t| self.id(t)) {
            patch.ops.push(GraphOp::Disconnect(height(from, to)));
            patch.ops.push(GraphOp::Connect(height(id, to)));
        }
        let world = DRect::new(glam::DVec2::ZERO, glam::DVec2::splat(8192.0));
        let rules = AddRules::wires_only(world);
        let more = complete(&self.g, &self.reg, &patch, id, &[from], &rules);
        patch.ops.extend(more.ops());
        patch.apply(&mut self.g).expect("one good step");
        assert!(self.g.topo_order().is_ok());
        more.message
    }

    /// The type of the node that gives the masks of `node`.
    fn masks_of(&self, node: &str) -> Option<&str> {
        let id = self.id(node);
        let mut all = self.g.edges.iter();
        let e = all.find(|e| e.to.node == id && e.to.port == "masks")?;
        assert_eq!(e.from.port, "masks");
        Some(&self.g.nodes[&e.from.node].type_id)
    }

    /// The graph after Auto connect, and the notices; a second run finds nothing.
    fn auto(&self) -> (Graph, Vec<String>) {
        let found = Wiring::new(&self.g, &self.reg).auto_connect(&BTreeSet::new());
        let mut g = self.g.clone();
        found.patch().apply(&mut g).expect("a good patch");
        let again = Wiring::new(&g, &self.reg).auto_connect(&BTreeSet::new());
        assert_eq!(again.changes, []);
        let reg = registry();
        (Graph { reg, g }, found.notices)
    }
}

/// All 19 node types that hand masks on, each one after Hydraulic Erosion.
#[test]
fn each_node_takes_the_masks_of_the_node_before_it() {
    let reg = registry();
    let types: Vec<&str> = (reg.iter().map(|n| n.spec()))
        .filter(|s| !s.type_id.starts_with("trial."))
        .filter(|s| {
            let masks = |k: PortKind| k == PortKind::Masks;
            s.inputs.iter().any(|i| masks(i.kind)) && s.outputs.iter().any(|o| masks(o.kind))
        })
        .map(|s| s.type_id)
        .filter(|t| *t != "life.mask_collector")
        .collect();
    assert_eq!(types.len(), 19, "{types:?}");
    for t in types {
        let mut s = Graph::new(&[LANDFORM], &[]);
        s.put("erosion.cut_deepen", LANDFORM, None);
        assert_eq!(s.masks_of("erosion.cut_deepen"), None);
        if t == "erosion.cut_deepen" {
            continue;
        }
        s.put(t, "erosion.cut_deepen", None);
        assert_eq!(s.masks_of(t), Some("erosion.cut_deepen"), "{t}");
    }
}

/// The nearest node, also with nodes without masks between them.
#[test]
fn the_nearest_masks_win() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(HYDRAULIC, LANDFORM, None);
    s.put(WATER, HYDRAULIC, None);
    s.put("basic.blur", WATER, None);
    s.put(SNOW, "basic.blur", None);
    assert_eq!(s.masks_of(WATER), Some(HYDRAULIC));
    assert_eq!(s.masks_of(SNOW), Some(WATER));
    s.put(MINERALS, SNOW, None);
    assert_eq!(
        s.masks_of(MINERALS),
        Some(SNOW),
        "with the water of Water Bodies"
    );
}

/// A graph from before this rule: the snow has no water, so the wire stays at the water.
#[test]
fn a_node_keeps_the_masks_that_the_nearest_node_does_not_have() {
    let mut s = Graph::new(
        &[LANDFORM, WATER, SNOW],
        &[
            "landform.landform:height -> water.water_bodies:height",
            "water.water_bodies:height -> aeolian.snow_cover:height",
        ],
    );
    s.put(MINERALS, SNOW, None);
    assert_eq!(s.masks_of(MINERALS), Some(WATER));
    // auto connect puts the snow into the line
    let (s, notices) = s.auto();
    assert_eq!(notices, [""; 0]);
    assert_eq!(s.masks_of(SNOW), Some(WATER));
    assert_eq!(s.masks_of(MINERALS), Some(SNOW));
}

#[test]
fn a_node_between_two_others_hands_the_masks_on() {
    // on the ground
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(WATER, LANDFORM, None);
    s.put(MINERALS, WATER, None);
    let text = s.put(SNOW, WATER, Some(MINERALS)).expect("a message");
    assert!(
        text.ends_with("Mask set of Mineral Deposits: now from Snow Cover."),
        "{text}"
    );
    assert_eq!(s.masks_of(SNOW), Some(WATER));
    assert_eq!(s.masks_of(MINERALS), Some(SNOW));
    // beside it: Plant Cover makes no ground
    s.put(PLANTS, SNOW, None);
    assert_eq!(s.masks_of(PLANTS), Some(SNOW));
    assert_eq!(s.masks_of(MINERALS), Some(PLANTS));
    // and a node that comes after all of them
    s.put(WAYS, SNOW, None);
    assert_eq!(s.masks_of(WAYS), Some(MINERALS));
}

/// A branch of its own is not between two nodes, and a wire that the user made stays.
#[test]
fn a_branch_is_no_place_in_the_line() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(WATER, LANDFORM, None);
    s.put(MINERALS, WATER, None);
    s.put(SNOW, WATER, None);
    assert_eq!(s.masks_of(SNOW), Some(WATER));
    assert_eq!(s.masks_of(MINERALS), Some(WATER));
    // two branches that meet: no one of the two is the last one
    s.put(THERMAL, WATER, None);
    let blend = s.g.add_node(NodeDoc::new("basic.mask_blend"));
    s.wire((s.id(SNOW), "height"), (blend, "a"));
    s.wire((s.id(THERMAL), "height"), (blend, "b"));
    s.put("erosion.talus_apron", "basic.mask_blend", None);
    assert_eq!(s.masks_of("erosion.talus_apron"), None);
}

/// Old masks do not go to a new ground, not by itself and not by Auto connect, which says why.
#[test]
fn a_new_ground_stops_the_masks() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(WATER, LANDFORM, None);
    s.put(PLANTS, WATER, None);
    let volcano = s.g.add_node(NodeDoc::new(VOLCANO));
    s.wire((s.id(WATER), "height"), (volcano, "base"));
    for new in [SNOW, MINERALS] {
        s.put(new, VOLCANO, None);
    }
    assert_eq!(s.masks_of(SNOW), None);
    assert_eq!(s.masks_of(MINERALS), None);
    s.put(THERMAL, SNOW, None);
    assert_eq!(s.masks_of(THERMAL), Some(SNOW));
    let (after, notices) = s.auto();
    assert_eq!(after.g.edges, s.g.edges);
    let why = "gets no masks from Water Bodies. Volcano makes a new ground, and the old masks do \
               not fit it.";
    assert_eq!(
        notices,
        ["Snow Cover", "Mineral Deposits"].map(|n| format!("{n} {why}"))
    );

    // a move is a new ground too
    let mut s = Graph::new(&[LANDFORM, "compose.seamless_tile"], &[]);
    s.put(WATER, LANDFORM, None);
    s.wire(
        (s.id(WATER), "height"),
        (s.id("compose.seamless_tile"), "height"),
    );
    s.put(SNOW, "compose.seamless_tile", None);
    assert_eq!(s.masks_of(SNOW), None);
    assert!(s.auto().1[0].starts_with("Snow Cover gets no masks from Water Bodies. Seamless Tile"));
}

/// River Channel has only its river: the lakes and the sea go past it.
#[test]
fn a_river_does_not_take_the_place_of_all_water() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(WATER, LANDFORM, None);
    s.put(MINERALS, WATER, None);
    s.put(RIVER, WATER, Some(MINERALS));
    assert_eq!(s.masks_of(RIVER), Some(WATER));
    assert_eq!(s.masks_of(MINERALS), Some(WATER));
    s.put(SNOW, RIVER, None);
    assert_eq!(s.masks_of(SNOW), Some(WATER));
    // without other masks before it, a river gives its masks
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(RIVER, LANDFORM, None);
    s.put(SNOW, RIVER, None);
    assert_eq!(s.masks_of(SNOW), Some(RIVER));
}

/// A muted node hands masks on, but it is no source for a new wire.
#[test]
fn a_muted_node_is_no_source() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(WATER, LANDFORM, None);
    s.put(SNOW, WATER, None);
    let snow = s.id(SNOW);
    s.g.nodes.get_mut(&snow).expect("snow").bypass = true;
    s.put(THERMAL, SNOW, None);
    assert_eq!(s.masks_of(THERMAL), Some(WATER));
}

/// A node that is in the graph and goes into a wire: only its masks are connected.
#[test]
fn a_node_that_goes_into_a_wire_gets_the_masks() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.put(WATER, LANDFORM, None);
    s.put(MINERALS, WATER, None);
    let snow = s.g.add_node(NodeDoc::new(SNOW));
    let height = |a: NodeId, b: NodeId| Edge {
        from: PortRef::new(a, "height"),
        to: PortRef::new(b, "height"),
        slot: 0,
    };
    let (water, minerals) = (s.id(WATER), s.id(MINERALS));
    let mut patch = GraphPatch {
        ops: vec![
            GraphOp::Disconnect(height(water, minerals)),
            GraphOp::Connect(height(water, snow)),
            GraphOp::Connect(height(snow, minerals)),
        ],
    };
    let more = connect_masks(&s.g, &s.reg, &patch, snow);
    patch.ops.extend(more);
    patch.apply(&mut s.g).expect("one good step");
    assert_eq!(s.masks_of(SNOW), Some(WATER));
    assert_eq!(s.masks_of(MINERALS), Some(SNOW));
}

/// A long line of nodes: an added node and Auto connect run on the window thread, so they must
/// not take seconds. It took 6.4 s when each look at a wire looked at all pairs of nodes, and takes
/// about 0.3 s now.
#[test]
fn a_long_line_does_not_stop_the_window() {
    let kinds = [HYDRAULIC, THERMAL, WATER, SNOW];
    let mut types = vec![LANDFORM];
    types.extend(kinds.iter().cycle().take(120));
    let mut s = Graph::new(&types, &[]);
    for i in 1..types.len() as u64 {
        s.wire((NodeId(i - 1), "height"), (NodeId(i), "height"));
    }
    let start = std::time::Instant::now();
    let found = Wiring::new(&s.g, &s.reg).auto_connect(&BTreeSet::new());
    let auto = start.elapsed();
    found.patch().apply(&mut s.g).expect("a good patch");
    let masks = s.g.edges.iter().filter(|e| e.to.port == "masks").count();
    assert_eq!(masks, types.len() - 2, "each node after the first one");
    let id = NodeId(s.g.next_id);
    let wire = Edge {
        from: PortRef::new(NodeId(60), "height"),
        to: PortRef::new(id, "height"),
        slot: 0,
    };
    let patch = add_patch(id, NodeDoc::new(SNOW), Some(&wire));
    let rules = AddRules::wires_only(DRect::new(glam::DVec2::ZERO, glam::DVec2::ONE));
    let start = std::time::Instant::now();
    complete(&s.g, &s.reg, &patch, id, &[NodeId(60)], &rules);
    let add = start.elapsed();
    println!("auto connect {auto:?}, one node {add:?}");
    // far above the usual time, for a busy computer
    assert!(auto.as_secs_f64() < 3.0 && add.as_secs_f64() < 1.0);
}
