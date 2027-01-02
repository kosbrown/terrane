//! The wiring rules on the real nodes and the built-in chains table.

use terrane_core::params::Transform2D;

use super::*;

/// A first path is made for this world.
const WORLD: DRect = DRect {
    min: glam::DVec2::ZERO,
    max: glam::DVec2::splat(16384.0),
};

pub(in crate::wiring) fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

/// A graph under test: nodes by type, wires as `type:port`.
pub(in crate::wiring) struct Graph {
    pub(in crate::wiring) reg: Registry,
    pub(in crate::wiring) g: GraphDoc,
}

fn ends(wire: &str) -> [(&str, &str); 2] {
    let (a, b) = wire.split_once(" -> ").expect("a wire");
    [a, b].map(|p| p.split_once(':').expect("type:port"))
}

impl Graph {
    /// One node of each type, in a row, and the wires between them.
    pub(in crate::wiring) fn new(types: &[&str], wires: &[&str]) -> Self {
        let mut s = Self {
            reg: registry(),
            g: GraphDoc::new(),
        };
        for (i, t) in types.iter().enumerate() {
            let mut n = NodeDoc::new(t);
            n.pos = [i as f32 * 240.0, 0.0];
            assert!(s.reg.spec(t).is_some(), "{t}");
            s.g.add_node(n);
        }
        for w in wires {
            let [from, to] = ends(w);
            s.wire((s.id(from.0), from.1), (s.id(to.0), to.1));
        }
        s
    }

    /// Landform, Hydraulic Erosion, Thermal Erosion, Water Bodies, Palette Map: lesson 4.
    pub(in crate::wiring) fn lesson_chain() -> Self {
        Self::new(
            &[LANDFORM, HYDRAULIC, THERMAL, WATER, PALETTE],
            &[
                "landform.landform:height -> erosion.hydraulic_erosion:height",
                "erosion.hydraulic_erosion:height -> erosion.thermal_erosion:height",
                "erosion.thermal_erosion:height -> water.water_bodies:height",
                "water.water_bodies:height -> color.palette_map:value",
                "erosion.hydraulic_erosion:flow -> color.palette_map:flow",
            ],
        )
    }

    /// The first node of a type.
    pub(in crate::wiring) fn id(&self, t: &str) -> NodeId {
        *self
            .g
            .nodes
            .iter()
            .find(|(_, n)| n.type_id == t)
            .unwrap_or_else(|| panic!("no {t}"))
            .0
    }

    pub(in crate::wiring) fn wire(&mut self, from: (NodeId, &str), to: (NodeId, &str)) {
        self.g
            .connect(Edge {
                from: PortRef::new(from.0, from.1),
                to: PortRef::new(to.0, to.1),
                slot: 0,
            })
            .expect("test wire");
    }

    /// Add a `new` node after `from` (`type`, or `type:port` for a wire from that output).
    /// Returns the wires into it as "port <- type:port", in the order they were made, and the
    /// message.
    fn add(&self, new: &str, from: &str) -> (Vec<String>, Option<String>) {
        let (t, port) = match from.split_once(':') {
            Some((t, p)) => (t, Some(p)),
            None => (from, None),
        };
        let (a, b) = (self.reg.spec(t).expect(t), self.reg.spec(new).expect(new));
        let chains = Chains::builtin();
        let link = match port {
            Some(p) => first_input(chains, a, a.output(p).expect(p), b).map(|i| (p, i)),
            None => first_link(chains, a, b),
        };
        let (id, source) = (NodeId(self.g.next_id), self.id(t));
        let first = link.map(|(o, i)| Edge {
            from: PortRef::new(source, o),
            to: PortRef::new(id, i),
            slot: 0,
        });
        self.finish(new, first, &[source])
    }

    fn finish(
        &self,
        new: &str,
        first: Option<Edge>,
        start: &[NodeId],
    ) -> (Vec<String>, Option<String>) {
        let id = NodeId(self.g.next_id);
        let mut patch = add_patch(id, NodeDoc::new(new), first.as_ref());
        let rules = AddRules::wires_only(WORLD);
        let more = complete(&self.g, &self.reg, &patch, id, start, &rules);
        let (wires, text) = (more.wires, more.message);
        patch
            .ops
            .extend(wires.iter().cloned().map(GraphOp::Connect));
        let mut after = self.g.clone();
        patch.apply(&mut after).expect("the wires fit together");
        assert!(after.topo_order().is_ok());
        for e in &self.g.edges {
            assert!(after.edges.contains(e), "{e:?} is still there");
        }
        let made = after
            .edges
            .iter()
            .filter(|e| e.to.node == id)
            .map(|e| {
                let from = &self.g.nodes[&e.from.node].type_id;
                format!("{} <- {}:{}", e.to.port, from, e.from.port)
            })
            .collect();
        (made, text)
    }
}

pub(in crate::wiring) const LANDFORM: &str = "landform.landform";
pub(in crate::wiring) const HYDRAULIC: &str = "erosion.hydraulic_erosion";
pub(in crate::wiring) const THERMAL: &str = "erosion.thermal_erosion";
pub(in crate::wiring) const WATER: &str = "water.water_bodies";
pub(in crate::wiring) const PALETTE: &str = "color.palette_map";
pub(in crate::wiring) const TINT: &str = "color.water_tint";
const VOLCANO: &str = "landform.volcano";
const LAVA_FLOW: &str = "landform.lava_flow";
const LAVA_TINT: &str = "color.lava_tint";
pub(in crate::wiring) const BLEND: &str = "basic.mask_blend";
pub(in crate::wiring) const SLOPE: &str = "datamaps.slope";

fn is(got: (Vec<String>, Option<String>), wires: &[&str], text: Option<&str>) {
    assert_eq!(got.0, wires);
    assert_eq!(got.1.as_deref(), text);
}

#[test]
fn palette_map_gets_the_height_and_the_flow() {
    let g = Graph::lesson_chain();
    is(
        g.add(PALETTE, WATER),
        &[
            "value <- water.water_bodies:height",
            "flow <- erosion.hydraulic_erosion:flow",
            "salt_water <- water.water_bodies:salt_water",
            "fresh_water <- water.water_bodies:fresh_water",
            "water_depth <- water.water_bodies:water_depth",
        ],
        Some("Connected: Value, Flow, Salt water, Fresh water, Water depth."),
    );
    // the wire of the Flow output itself: Value takes the height of the same node
    is(
        g.add(PALETTE, "erosion.hydraulic_erosion:flow"),
        &[
            "flow <- erosion.hydraulic_erosion:flow",
            "value <- erosion.hydraulic_erosion:height",
        ],
        Some("Connected: Value, Flow."),
    );
    // no erosion upstream: the flow of Water Bodies has the same label
    let g = Graph::new(
        &[LANDFORM, WATER],
        &["landform.landform:height -> water.water_bodies:height"],
    );
    is(
        g.add(PALETTE, WATER),
        &[
            "value <- water.water_bodies:height",
            "flow <- water.water_bodies:flow",
            "salt_water <- water.water_bodies:salt_water",
            "fresh_water <- water.water_bodies:fresh_water",
            "water_depth <- water.water_bodies:water_depth",
        ],
        Some("Connected: Value, Flow, Salt water, Fresh water, Water depth."),
    );
}

#[test]
fn water_tint_gets_the_color_and_the_water() {
    is(
        Graph::lesson_chain().add(TINT, PALETTE),
        &[
            "color <- color.palette_map:color",
            "water_depth <- water.water_bodies:water_depth",
            "water_type <- water.water_bodies:water_type",
        ],
        Some("Connected: Color, Water Depth, Water Type."),
    );
}

/// The crater goes to the vents by itself, also when erosion is between the two nodes. The vents
/// of a ground without a volcano stay open, although a mask fits.
#[test]
fn lava_flow_gets_the_crater_of_the_volcano() {
    let vents = "vents <- landform.volcano:crater";
    let g = Graph::new(&[VOLCANO], &[]);
    is(
        g.add(LAVA_FLOW, VOLCANO),
        &["height <- landform.volcano:height", vents],
        Some("Connected: Height, Vents."),
    );
    let g = Graph::new(
        &[VOLCANO, HYDRAULIC],
        &["landform.volcano:height -> erosion.hydraulic_erosion:height"],
    );
    is(
        g.add(LAVA_FLOW, HYDRAULIC),
        &["height <- erosion.hydraulic_erosion:height", vents],
        Some("Connected: Height, Vents."),
    );
    let g = Graph::new(&[LANDFORM], &[]);
    is(
        g.add(LAVA_FLOW, LANDFORM),
        &["height <- landform.landform:height"],
        None,
    );
}

/// The lava goes to Water Bodies by itself, also when erosion is between the two nodes. Without a
/// Lava Flow the input stays open, although a mask fits.
#[test]
fn water_bodies_gets_the_lava_of_the_lava_flow() {
    let lava = "lava <- landform.lava_flow:lava";
    let volcano = [
        "landform.volcano:height -> landform.lava_flow:height",
        "landform.volcano:crater -> landform.lava_flow:vents",
    ];
    let g = Graph::new(&[VOLCANO, LAVA_FLOW], &volcano);
    is(
        g.add(WATER, LAVA_FLOW),
        &["height <- landform.lava_flow:height", lava],
        Some("Connected: Height, Lava."),
    );
    let g = Graph::new(
        &[VOLCANO, LAVA_FLOW, HYDRAULIC],
        &[
            volcano[0],
            volcano[1],
            "landform.lava_flow:height -> erosion.hydraulic_erosion:height",
        ],
    );
    is(
        g.add(WATER, HYDRAULIC),
        &[
            "height <- erosion.hydraulic_erosion:height",
            lava,
            "masks <- erosion.hydraulic_erosion:masks",
        ],
        Some("Connected: Height, Lava, Mask set."),
    );
    // a crater without lava and the mask of a slope are not lava
    let g = Graph::new(
        &[VOLCANO, SLOPE],
        &["landform.volcano:height -> datamaps.slope:height"],
    );
    is(
        g.add(WATER, VOLCANO),
        &["height <- landform.volcano:height"],
        None,
    );
    let (wires, _) = g.add(WATER, SLOPE);
    assert!(wires.iter().all(|w| !w.starts_with("lava")), "{wires:?}");
}

/// A chain Volcano -> Lava Flow -> `types` -> new Water Bodies: the node that its lava comes
/// from. `change` edits the graph before the add; Lava Flow is node 1, the first of `types` is
/// node 2.
fn lava_after(types: &[&str], change: impl Fn(&mut GraphDoc)) -> Option<NodeId> {
    let all: Vec<&str> = [VOLCANO, LAVA_FLOW].iter().chain(types).copied().collect();
    let mut s = Graph::new(&all, &[]);
    let ids: Vec<NodeId> = s.g.nodes.keys().copied().collect();
    for (from, to) in ids.iter().zip(&ids[1..]) {
        let spec = |n: &NodeId| s.reg.spec(&s.g.nodes[n].type_id).expect("spec");
        let (out, to_port) = (spec(from).primary, spec(to).primary);
        let (out, to_port) = (out.map_or("height", |p| p.1), to_port.expect("primary").0);
        s.wire((*from, out), (*to, to_port));
    }
    change(&mut s.g);
    lava_of_new_water(&s, *ids.last().expect("a node"))
}

/// The node that gives the lava of a new Water Bodies after `last`.
fn lava_of_new_water(s: &Graph, last: NodeId) -> Option<NodeId> {
    let id = NodeId(s.g.next_id);
    let first = Edge {
        from: PortRef::new(last, "height"),
        to: PortRef::new(id, "height"),
        slot: 0,
    };
    let patch = add_patch(id, NodeDoc::new(WATER), Some(&first));
    let rules = AddRules::wires_only(WORLD);
    let wires = complete(&s.g, &s.reg, &patch, id, &[last], &rules).wires;
    let lava = wires.iter().find(|w| w.to.port == "lava")?;
    assert_eq!(lava.from.port, "lava");
    Some(lava.from.node)
}

#[test]
fn a_muted_lava_flow_gives_no_lava() {
    let mute =
        |n: u64| move |g: &mut GraphDoc| g.nodes.get_mut(&NodeId(n)).expect("node").bypass = true;
    let flow = Some(NodeId(1));
    assert_eq!(lava_after(&[LAVA_FLOW], |_| {}), Some(NodeId(2)));
    assert_eq!(
        lava_after(&[LAVA_FLOW], mute(2)),
        flow,
        "the live one before it"
    );
    assert_eq!(lava_after(&[], mute(1)), None);
    // a muted node after the lava still hands on the ground
    assert_eq!(lava_after(&[HYDRAULIC], mute(2)), flow);
}

/// The lava stays at its place when a node moves the ground, so it does not fit any more.
#[test]
fn moved_ground_gets_no_lava_from_before_the_move() {
    let flow = Some(NodeId(1));
    let moved = ParamValue::Transform2D(Transform2D {
        translate: [3000.0, 0.0],
        ..Transform2D::default()
    });
    let placed = |v: ParamValue, muted: bool| {
        lava_after(&["compose.placement"], |g| {
            let n = g.nodes.get_mut(&NodeId(2)).expect("placement");
            n.params.set("transform", v.clone());
            n.bypass = muted;
        })
    };
    let still = ParamValue::Transform2D(Transform2D::default());
    assert_eq!(placed(still, false), flow);
    assert_eq!(placed(moved.clone(), false), None);
    assert_eq!(
        placed(moved.clone(), true),
        flow,
        "a muted node moves nothing"
    );
    assert_eq!(lava_after(&["compose.placement"], |_| {}), flow);
    assert_eq!(lava_after(&["compose.seamless_tile"], |_| {}), None);
    assert_eq!(lava_after(&["form3d.variant", HYDRAULIC], |_| {}), None);
    // new lava on the moved ground fits it
    assert_eq!(
        lava_after(&["compose.seamless_tile", LAVA_FLOW], |_| {}),
        Some(NodeId(3))
    );
    // a layer of a Layer Stack, as it is and moved
    let layer = |v: Option<ParamValue>| {
        let mut s = Graph::new(&[LAVA_FLOW, "compose.layer_stack"], &[]);
        let (lava, stack) = (NodeId(0), NodeId(1));
        s.wire((lava, "height"), (stack, "layers"));
        if let Some(v) = v {
            let mut item = terrane_core::params::Params::default();
            item.set("transform", v);
            let node = s.g.nodes.get_mut(&stack).expect("stack");
            node.params.set("layers", ParamValue::List(vec![item]));
        }
        lava_of_new_water(&s, stack)
    };
    assert_eq!(layer(None), Some(NodeId(0)));
    assert_eq!(layer(Some(moved)), None);
}

/// The lava must be on the ground that Water Bodies reads, also through Send and Receive. Two
/// Lava Flows side by side give no wire: one of them alone would leave water on the other.
#[test]
fn the_lava_is_that_of_the_ground() {
    let mut g = Graph::new(
        &[VOLCANO, LAVA_FLOW, HYDRAULIC],
        &[
            "landform.volcano:height -> landform.lava_flow:height",
            "landform.volcano:height -> erosion.hydraulic_erosion:height",
        ],
    );
    g.wire((NodeId(1), "lava"), (NodeId(2), FX_MASK));
    assert_eq!(lava_of_new_water(&g, NodeId(2)), None);

    let mut g = Graph::new(
        &[LAVA_FLOW, "basic.send", "basic.receive"],
        &["landform.lava_flow:height -> basic.send:height"],
    );
    for n in [1, 2] {
        let node = g.g.nodes.get_mut(&NodeId(n)).expect("node");
        node.params
            .set("channel", ParamValue::Text("ground".into()));
    }
    assert_eq!(lava_of_new_water(&g, NodeId(2)), Some(NodeId(0)));

    let mut g = Graph::new(&[LAVA_FLOW, LAVA_FLOW, BLEND], &[]);
    g.wire((NodeId(0), "height"), (NodeId(2), "a"));
    g.wire((NodeId(1), "height"), (NodeId(2), "b"));
    assert_eq!(lava_of_new_water(&g, NodeId(2)), None);
}

#[test]
fn lava_tint_gets_the_color_and_the_lava() {
    let lava = [
        "lava <- landform.lava_flow:lava",
        "heat <- landform.lava_flow:heat",
        "steam <- landform.lava_flow:steam",
    ];
    let mut g = Graph::new(
        &[VOLCANO, LAVA_FLOW, WATER, PALETTE],
        &[
            "landform.volcano:height -> landform.lava_flow:height",
            "landform.volcano:crater -> landform.lava_flow:vents",
            "landform.lava_flow:height -> water.water_bodies:height",
            "landform.lava_flow:lava -> water.water_bodies:lava",
            "water.water_bodies:height -> color.palette_map:value",
        ],
    );
    is(
        g.add(LAVA_TINT, PALETTE),
        &[
            "color <- color.palette_map:color",
            lava[0],
            lava[1],
            lava[2],
        ],
        Some("Connected: Color, Lava, Heat, Steam."),
    );
    let tint = g.g.add_node(NodeDoc::new(TINT));
    g.wire((g.id(PALETTE), "color"), (tint, "color"));
    g.wire((g.id(WATER), "water_depth"), (tint, "water_depth"));
    is(
        g.add(LAVA_TINT, TINT),
        &["color <- color.water_tint:color", lava[0], lava[1], lava[2]],
        Some("Connected: Color, Lava, Heat, Steam."),
    );
    // another mask is not lava
    let g = Graph::new(
        &[LANDFORM, PALETTE],
        &["landform.landform:height -> color.palette_map:value"],
    );
    let (wires, text) = g.add(LAVA_TINT, PALETTE);
    assert_eq!(wires, ["color <- color.palette_map:color"]);
    assert!(text.is_some_and(|t| t.contains("Not connected: Lava")));
}

/// A height is a number too, but it is not the depth of the water.
#[test]
fn water_tint_does_not_take_a_height_as_the_water_depth() {
    let chains = Chains::builtin();
    let r = registry();
    let tint = r.spec(TINT).expect("installed");
    let link = |t: &str| first_link(chains, r.spec(t).expect("installed"), tint);
    for t in [LANDFORM, HYDRAULIC, "basic.noise", WATER] {
        assert_eq!(link(t), None, "{t}");
    }
    // the same label is enough: Water Flow writes a Water Depth
    let flow = r.spec("water.water_flow").expect("installed");
    let depth = flow.outputs.iter().find(|o| o.label == "Water Depth");
    assert!(depth.is_none_or(
        |o| best_input(o, tint, |i| rank(chains, flow, o, tint, i), None) == Some("water_depth")
    ));
    // a wire that the user pulls always works
    let land = r.spec(LANDFORM).expect("installed");
    let height = land.output("height").expect("height");
    assert_eq!(first_input(chains, land, height, tint), Some("water_depth"));
    // after a height, the node takes only what is water
    let g = Graph::new(&[LANDFORM], &[]);
    is(
        g.add(TINT, LANDFORM),
        &[],
        Some("Not connected: Color, Water Depth. Connect Color of Palette Map to Color."),
    );
}

/// The mask of a blend comes from the node in B, also when the node in A is as near.
#[test]
fn the_mask_of_a_blend_follows_b() {
    for blend in [BLEND, "compose.gradient_blend"] {
        let mut g = Graph::new(&["basic.noise", LANDFORM, blend], &[]);
        let (noise, land, id) = (g.id("basic.noise"), g.id(LANDFORM), g.id(blend));
        g.wire((land, "height"), (id, "a"));
        g.wire((noise, "height"), (id, "b"));
        assert_eq!(Wiring::new(&g.g, &g.reg).extra_wires(id, &[]), []);
        let mut g = Graph::new(&["basic.noise", LANDFORM, blend], &[]);
        g.wire((noise, "height"), (id, "a"));
        g.wire((land, "height"), (id, "b"));
        let wires = Wiring::new(&g.g, &g.reg).extra_wires(id, &[]);
        assert!(wires.iter().all(|w| w.from == PortRef::new(land, "mask")));
        assert!(blend != BLEND || wires.len() == 1, "{wires:?}");
    }
}

#[test]
fn an_added_output_writes_the_input_that_has_the_wire() {
    let added = |port: &str| {
        let mut n = NodeDoc::new("basic.output");
        let wire = Edge {
            from: PortRef::new(NodeId(0), "o"),
            to: PortRef::new(NodeId(1), port),
            slot: 0,
        };
        start_values(&mut n, &wire);
        let of = |id: &str| match n.params.get(id) {
            Some(ParamValue::Enum(v)) => v.clone(),
            _ => String::new(),
        };
        [of("port"), of("depth"), of("format")].join(" ")
    };
    assert_eq!(added("height"), "  ");
    assert_eq!(added("color"), "color u8 ");
    assert_eq!(added("mask"), "mask  ");
    assert_eq!(added("points"), "points  csv");
    assert_eq!(added("layers"), "  ");
    // another node keeps its values, and so does an Output with a choice of its own
    let wire = Edge {
        from: PortRef::new(NodeId(0), "o"),
        to: PortRef::new(NodeId(1), "mask"),
        slot: 0,
    };
    let mut other = NodeDoc::new(BLEND);
    start_values(&mut other, &wire);
    assert!(other.params.iter().next().is_none());
    let mut set = crate::import::output_node("color", "map", [0.0, 0.0]);
    let before = set.clone();
    start_values(&mut set, &wire);
    assert_eq!(set.params, before.params);
}

#[test]
fn map_sheet_reads_the_water_and_the_color() {
    let mut g = Graph::lesson_chain();
    is(
        g.add("carto.map_sheet", WATER),
        &[
            "height <- water.water_bodies:height",
            "water <- water.water_bodies:water",
        ],
        Some("Connected: Height, Water."),
    );
    let tint = g.g.add_node(NodeDoc::new(TINT));
    g.wire((g.id(PALETTE), "color"), (tint, "color"));
    g.wire((g.id(WATER), "water_depth"), (tint, "water_depth"));
    is(
        g.add("carto.map_sheet", TINT),
        &[
            "tint <- color.water_tint:color",
            "height <- water.water_bodies:height",
            "water <- water.water_bodies:water",
        ],
        Some("Connected: Height, Colour, Water."),
    );
    // Output makes a file of what the user connects, not of all there is
    is(
        g.add("basic.output", TINT),
        &["color <- color.water_tint:color"],
        None,
    );
    // Camera View only shows its inputs
    let (wires, _) = g.add("render.camera_view", WATER);
    assert_eq!(
        wires,
        [
            "height <- water.water_bodies:height",
            "water <- water.water_bodies:water_depth"
        ]
    );
}

#[test]
fn soil_cover_gets_every_map_of_the_erosion() {
    is(
        Graph::lesson_chain().add("datamaps.soil_cover", HYDRAULIC),
        &[
            "height <- erosion.hydraulic_erosion:height",
            "flow <- erosion.hydraulic_erosion:flow",
            "sediment <- erosion.hydraulic_erosion:sediment",
            "soil_flow <- erosion.hydraulic_erosion:soil_flow",
        ],
        Some("Connected: Height, Flow, Sediment, Soil Flow."),
    );
}

#[test]
fn mask_blend_keeps_b_open() {
    let mut g = Graph::lesson_chain();
    // the mask of the ground in A does not say where B shows
    for blend in [BLEND, "compose.gradient_blend"] {
        is(
            g.add(blend, LANDFORM),
            &["a <- landform.landform:height"],
            Some(
                "Connected: A. Not connected: B, Mask. Connect Height of Landform or Height of Noise to B.",
            ),
        );
    }
    let slope = g.g.add_node(NodeDoc::new(SLOPE));
    g.wire((g.id(THERMAL), "height"), (slope, "height"));
    is(
        g.add(BLEND, SLOPE),
        &[
            "mask <- datamaps.slope:mask",
            "a <- erosion.thermal_erosion:height",
        ],
        Some(
            "Connected: A, Mask. Not connected: B. Connect Height of Landform or Height of Noise to B.",
        ),
    );
}

#[test]
fn controls_stay_open() {
    // Rock Layers has a Hardness output and Hydraulic Erosion a Hardness input
    let g = Graph::new(
        &[LANDFORM, "surface.rock_layers"],
        &["landform.landform:height -> surface.rock_layers:height"],
    );
    is(
        g.add(HYDRAULIC, "surface.rock_layers"),
        &["height <- surface.rock_layers:height"],
        None,
    );
    let g = Graph::lesson_chain();
    for new in ["aeolian.snow_cover", WATER, THERMAL] {
        is(
            g.add(new, THERMAL),
            &[
                "height <- erosion.thermal_erosion:height",
                "masks <- erosion.thermal_erosion:masks",
            ],
            Some("Connected: Height, Mask set."),
        );
    }
    is(
        g.add("basic.blur", THERMAL),
        &["height <- erosion.thermal_erosion:height"],
        None,
    );
    // a Path node draws its own path; the path of River Channel is not its start
    let g = Graph::new(&["water.river_channel"], &[]);
    is(g.add("path.path", "water.river_channel"), &[], None);
}

#[test]
fn the_first_wire_goes_to_the_primary_input_then_by_the_table() {
    let g = Graph::new(&["paint.paint_mask", "basic.noise", SLOPE], &[]);
    // a wire that the user pulls: not Hardness, the first mask input
    is(
        g.add(HYDRAULIC, "paint.paint_mask:mask"),
        &["area <- paint.paint_mask:mask"],
        Some(
            "Connected: Area. Not connected: Height. Connect Height of Landform or Height of Noise to Height.",
        ),
    );
    // the table has Noise to input B, but A is the input the node works on
    is(
        g.add("basic.field_math", "basic.noise"),
        &["a <- basic.noise:height"],
        None,
    );
    // only the framework mask takes a mask here
    is(
        g.add("basic.blur", "paint.paint_mask:mask"),
        &["fx.mask <- paint.paint_mask:mask"],
        Some(
            "Connected: Mask. Not connected: Height. Connect Height of Field Math or Height of Landform to Height.",
        ),
    );
    // nothing fits
    is(
        g.add("path.region_mask", "basic.noise"),
        &[],
        Some("Not connected: Path. Connect Path of Path to Path."),
    );
}

#[test]
fn a_selected_node_gives_no_wire_to_a_control() {
    // a mask fits only the controls of these nodes: Hardness, Rain, Snowfall, Area
    let mut g = Graph::new(
        &[LANDFORM, SLOPE, "paint.paint_mask"],
        &["landform.landform:height -> datamaps.slope:height"],
    );
    for new in [
        HYDRAULIC,
        THERMAL,
        WATER,
        "aeolian.snow_cover",
        "basic.blur",
    ] {
        is(
            g.add(new, SLOPE),
            &["height <- landform.landform:height"],
            None,
        );
        let (wires, text) = g.add(new, "paint.paint_mask");
        assert_eq!(wires, [""; 0]);
        let text = text.unwrap_or_default();
        assert!(
            text.starts_with("Not connected: Height. Connect Height of ")
                && text.ends_with(" to Height."),
            "{text}"
        );
    }
    // a bundle of masks still goes to the node that is made for it
    let masks = Graph::new(&["life.mask_collector"], &[]);
    is(
        masks.add("life.mask_split", "life.mask_collector"),
        &["masks <- life.mask_collector:masks"],
        None,
    );
    // the primary input is no control, and Output only hands its inputs on
    is(
        g.add("compose.layer_stack", LANDFORM),
        &["base <- landform.landform:height"],
        None,
    );
    let palette = g.g.add_node(NodeDoc::new(PALETTE));
    g.wire((g.id(LANDFORM), "height"), (palette, "value"));
    is(
        g.add("basic.output", PALETTE),
        &["color <- color.palette_map:color"],
        None,
    );
}

#[test]
fn of_two_sources_as_near_the_later_one_is_clear() {
    // Palette Map reads Water Bodies and, upstream of that, Hydraulic Erosion: both have a
    // Height and are two wires away from a node after Palette Map
    let g = Graph::lesson_chain();
    let height = "height <- water.water_bodies:height";
    let color = "color <- color.palette_map:color";
    for new in ["render.light_bake", "render.relief_shade"] {
        let (wires, text) = g.add(new, PALETTE);
        assert!(wires.iter().any(|w| w == height), "{new}: {wires:?}");
        assert!(wires.iter().any(|w| w == color), "{new}: {wires:?}");
        assert!(!text.unwrap_or_default().contains("Not connected"), "{new}");
    }
    is(
        g.add("carto.map_sheet", PALETTE),
        &[
            "tint <- color.palette_map:color",
            height,
            "water <- water.water_bodies:water",
        ],
        Some("Connected: Height, Colour, Water."),
    );
    // the same for a source with the same label: the flow of the later node
    let (wires, _) = g.add("datamaps.soil_cover", PALETTE);
    assert!(wires.iter().any(|w| w == height), "{wires:?}");
    assert!(
        wires.iter().any(|w| w == "flow <- water.water_bodies:flow"),
        "{wires:?}"
    );

    // two grounds side by side: the user decides
    let mut g = Graph::new(
        &[LANDFORM, HYDRAULIC, THERMAL, PALETTE],
        &[
            "landform.landform:height -> erosion.hydraulic_erosion:height",
            "landform.landform:height -> erosion.thermal_erosion:height",
            "erosion.thermal_erosion:height -> color.palette_map:value",
            "erosion.hydraulic_erosion:flow -> color.palette_map:flow",
        ],
    );
    let beside = |g: &Graph| g.add("render.light_bake", PALETTE);
    is(
        beside(&g),
        &[color],
        Some(
            "Connected: Color. Not connected: Height. Connect Height of Landform or Height of Noise to Height.",
        ),
    );
    // a wire between them makes one the later one
    g.wire((g.id(HYDRAULIC), "wear"), (g.id(THERMAL), "area"));
    assert_eq!(
        beside(&g).0,
        [color, "height <- erosion.thermal_erosion:height"]
    );
}

#[test]
fn a_required_input_takes_the_only_node_beside_the_chain() {
    let water = "erosion.thermal_erosion:height -> water.water_bodies:height";
    let palette = "erosion.thermal_erosion:height -> color.palette_map:value";
    let mut g = Graph::new(&[THERMAL, WATER, PALETTE], &[water, palette]);
    let depth = "water_depth <- water.water_bodies:water_depth";
    let color = "color <- color.palette_map:color";
    // after the depth, Water Bodies is above the new node and gives the type too
    let kind = "water_type <- water.water_bodies:water_type";
    is(
        g.add(TINT, PALETTE),
        &[color, depth, kind],
        Some("Connected: Color, Water Depth, Water Type."),
    );
    // two of them: the user decides
    let second = g.g.add_node(NodeDoc::new(WATER));
    g.wire((g.id(THERMAL), "height"), (second, "height"));
    is(
        g.add(TINT, PALETTE),
        &[color],
        Some(
            "Connected: Color. Not connected: Water Depth. Connect Water depth of Water Bodies or \
             Water depth of River Channel to Water Depth.",
        ),
    );
    // a node that no wire joins to the chain is not beside it
    let g = Graph::new(&[THERMAL, WATER, PALETTE], &[palette]);
    is(
        g.add(TINT, PALETTE),
        &[color],
        Some(
            "Connected: Color. Not connected: Water Depth. Connect Water depth of Water Bodies or \
             Water depth of River Channel to Water Depth.",
        ),
    );
}

#[test]
fn two_equal_sources_leave_the_input_open() {
    let mut g = Graph::new(&[LANDFORM, "compose.layer_stack"], &[]);
    let stack = g.id("compose.layer_stack");
    for slot in 0..2 {
        let water = g.g.add_node(NodeDoc::new(HYDRAULIC));
        g.wire((g.id(LANDFORM), "height"), (water, "height"));
        g.g.connect(Edge {
            from: PortRef::new(water, "height"),
            to: PortRef::new(stack, "layers"),
            slot,
        })
        .expect("test wire");
    }
    is(
        g.add(PALETTE, "compose.layer_stack"),
        &["value <- compose.layer_stack:height"],
        None,
    );
}

#[test]
fn a_node_before_an_input_starts_from_the_nodes_above_it() {
    let g = Graph::lesson_chain();
    let erosion = g.id(THERMAL);
    // a wire pulled from Area of Thermal Erosion: Slope reads the ground that erosion reads
    is(
        g.finish(SLOPE, None, &feeders(&g.g, erosion)),
        &["height <- erosion.hydraulic_erosion:height"],
        None,
    );
}

#[test]
fn no_wire_makes_a_loop() {
    // Slope is new between Landform and Hydraulic Erosion and feeds it: only Landform is above
    let mut g = Graph::lesson_chain();
    let slope = g.g.add_node(NodeDoc::new(SLOPE));
    g.wire((slope, "mask"), (g.id(HYDRAULIC), "area"));
    let w = Wiring::new(&g.g, &g.reg);
    let to = PortRef::new(slope, "height");
    let from: Vec<NodeId> = w
        .sources_for(&to, &[])
        .iter()
        .map(|s| s.from.node)
        .collect();
    assert_eq!(from, [g.id(LANDFORM)]);
}

#[test]
fn sources_are_ranked_for_suggestions() {
    let mut g = Graph::lesson_chain();
    let tint = g.g.add_node(NodeDoc::new(TINT));
    g.wire((g.id(PALETTE), "color"), (tint, "color"));
    let w = Wiring::new(&g.g, &g.reg);
    let list = w.sources_for(&PortRef::new(tint, "water_depth"), &[]);
    let first = &list[0];
    assert_eq!(first.from, PortRef::new(g.id(WATER), "water_depth"));
    assert_eq!(
        (first.rank, first.wires, first.upstream),
        (Match::Chain, 2, true)
    );
    assert!(list.windows(2).all(|p| p[0].rank <= p[1].rank));
    assert!(list.len() > 3, "the rest fits by its kind");
    // a height is never a depth, so it is no source here
    let of_water: Vec<&str> = list[1..]
        .iter()
        .filter(|s| s.from.node == g.id(WATER))
        .map(|s| s.from.port.as_str())
        .collect();
    assert!(!of_water.contains(&"height"), "the ground is no depth");

    // Mask Blend: the shape at A is no source for B, and the first of equal ranks is the nearest
    let blend = g.g.add_node(NodeDoc::new(BLEND));
    g.wire((g.id(THERMAL), "height"), (blend, "a"));
    let w = Wiring::new(&g.g, &g.reg);
    let list = w.sources_for(&PortRef::new(blend, "b"), &[]);
    let a = PortRef::new(g.id(THERMAL), "height");
    assert!(list.iter().all(|s| s.from != a));
    // an unknown port and an unknown node have no sources
    assert!(w.sources_for(&PortRef::new(blend, "none"), &[]).is_empty());
    assert!(
        w.sources_for(&PortRef::new(NodeId(99), "b"), &[])
            .is_empty()
    );
}

#[test]
fn equal_matches_are_in_order_of_wires_then_distance_then_id() {
    let mut g = Graph::new(&["basic.noise", "basic.noise", "basic.noise"], &[]);
    let blur = g.g.add_node(NodeDoc::new("basic.blur"));
    let at = |g: &mut Graph, i: u64, x: f32| {
        g.g.nodes.get_mut(&NodeId(i)).expect("a node").pos = [x, 0.0];
    };
    for (i, x) in [(0, 500.0), (1, 100.0), (2, -100.0)] {
        at(&mut g, i, x);
    }
    let order = |g: &Graph| -> Vec<u64> {
        Wiring::new(&g.g, &g.reg)
            .sources_for(&PortRef::new(blur, "height"), &[])
            .iter()
            .map(|s| s.from.node.0)
            .collect()
    };
    assert_eq!(order(&g), [1, 2, 0], "near ones first, then the lower id");
    g.wire((NodeId(0), "height"), (blur, "fx.mask"));
    assert_eq!(order(&g), [0, 1, 2], "one wire away goes first");
}

#[test]
fn a_node_that_hands_on_an_open_input_is_no_source() {
    let mut g = Graph::lesson_chain();
    let out = g.g.add_node(NodeDoc::new("basic.output"));
    g.wire((g.id(WATER), "height"), (out, "height"));
    let color = |g: &Graph| {
        Wiring::new(&g.g, &g.reg)
            .extra_wires(NodeId(6), &[])
            .iter()
            .any(|e| e.from.node == out && e.from.port == "color")
    };
    let view = g.g.add_node(NodeDoc::new("render.camera_view"));
    g.wire((out, "height"), (view, "height"));
    assert_eq!(view, NodeId(6));
    assert!(!color(&g));
    g.wire((g.id(PALETTE), "color"), (out, "color"));
    assert!(color(&g));
}

#[test]
fn a_loose_node_needs_no_message_but_its_missing_inputs_are_known() {
    let g = Graph::new(&[BLEND], &[]);
    assert_eq!(missing_inputs(&g.g, &g.reg, NodeId(0)), ["A", "B", "Mask"]);
    assert_eq!(missing_inputs(&g.g, &g.reg, NodeId(9)), Vec::<&str>::new());
    assert_eq!(message(&g.g, &g.reg, NodeId(9), false), None);
}

const MINERALS: &str = "resources.mineral_deposits";
const WAYS: &str = "resources.natural_ways";
const RESOURCE_MAP: &str = "resources.resource_map";
const SETTLEMENTS: &str = "resources.settlements";
const ROADS: &str = "route.road_network";

impl Graph {
    /// Adds a `new` node after `from`, as [`Graph::add`], and keeps it in the graph. The wires
    /// are in the order of the inputs.
    fn keep(&mut self, new: &str, from: &str) -> Vec<String> {
        let (mut wires, _) = self.add(new, from);
        // the wire from the selected node is made first; here only the inputs matter
        let inputs = self.reg.spec(new).expect(new).inputs;
        wires.sort_by_key(|w| {
            inputs
                .iter()
                .position(|i| w.split(" <- ").next() == Some(i.id))
        });
        let x = 240.0 * self.g.nodes.len() as f32;
        let mut n = NodeDoc::new(new);
        n.pos = [x, 0.0];
        let id = self.g.add_node(n);
        for w in &wires {
            let (input, from) = w.split_once(" <- ").expect("a wire");
            let (t, port) = from.split_once(':').expect("type:port");
            self.wire((self.id(t), port), (id, input));
        }
        wires
    }
}

/// Height, water, plants, soil, waves and a volcano: all that the resource nodes can read.
fn land_for_people() -> Graph {
    let mut s = Graph::new(&["landform.volcano", WATER], &[]);
    s.wire(
        (s.id("landform.volcano"), "height"),
        (s.id(WATER), "height"),
    );
    for (new, from) in [
        ("datamaps.soil_cover", WATER),
        ("datamaps.coastal_fetch", WATER),
        ("life.plant_cover", WATER),
    ] {
        s.keep(new, from);
    }
    s
}

/// The wires that end at `inputs`.
fn into(wires: &[String], inputs: &[&str]) -> Vec<String> {
    let of = |w: &&String| {
        w.split_once(" <- ")
            .is_some_and(|(i, _)| inputs.contains(&i))
    };
    wires.iter().filter(of).cloned().collect()
}

#[test]
fn the_resource_nodes_connect_to_the_node_before_them() {
    let mut s = land_for_people();
    // soil and waves are beside the line, so they are neighbours of the new node here
    let beside = |s: &Graph, new: &str, from: &[&str]| -> Vec<String> {
        let start: Vec<NodeId> = from.iter().map(|t| s.id(t)).collect();
        s.finish(new, None, &start).0
    };
    let got = s.keep(MINERALS, "life.plant_cover");
    assert_eq!(
        got,
        [
            "height <- water.water_bodies:height",
            "masks <- life.plant_cover:masks",
            "volcanic <- landform.volcano:volcano",
        ]
    );
    assert_eq!(
        into(
            &beside(&s, WAYS, &[MINERALS, "datamaps.coastal_fetch"]),
            &["masks", "exposure"]
        ),
        [
            "masks <- resources.mineral_deposits:masks",
            "exposure <- datamaps.coastal_fetch:exposure"
        ]
    );
    let got = s.keep(WAYS, MINERALS);
    assert_eq!(
        got,
        [
            "height <- water.water_bodies:height",
            "masks <- resources.mineral_deposits:masks",
        ]
    );
    assert_eq!(
        into(
            &beside(&s, RESOURCE_MAP, &[WAYS, "datamaps.soil_cover"]),
            &["soil"]
        ),
        ["soil <- datamaps.soil_cover:mask"]
    );
    let got = s.keep(RESOURCE_MAP, WAYS);
    assert_eq!(
        got,
        [
            "height <- water.water_bodies:height",
            "masks <- resources.natural_ways:masks",
            "mineral_places <- resources.mineral_deposits:places",
            "harbours_and_passes <- resources.natural_ways:places",
            "natural_ways <- resources.natural_ways:ways",
        ]
    );
    let got = s.keep(SETTLEMENTS, RESOURCE_MAP);
    assert_eq!(
        got,
        [
            "height <- water.water_bodies:height",
            "masks <- resources.resource_map:masks",
            "mineral_places <- resources.resource_map:places",
        ]
    );
    let got = s.keep(ROADS, SETTLEMENTS);
    assert_eq!(
        got,
        [
            "towns <- resources.settlements:places",
            "height <- water.water_bodies:height",
            "trade_links <- resources.settlements:trade_links",
            "lakes_and_rivers <- water.water_bodies:water",
        ]
    );
}

#[test]
fn settlements_reads_the_nearest_masks_without_a_resource_map() {
    let mut s = land_for_people();
    let masks = |s: &Graph, from: &str| {
        let (wires, _) = s.add(SETTLEMENTS, from);
        into(&wires, &["masks", "mineral_places"])
    };
    // also after Water Bodies: Plant Cover beside it has the water and the trees
    assert_eq!(masks(&s, WATER), ["masks <- life.plant_cover:masks"]);
    s.keep(MINERALS, "life.plant_cover");
    assert_eq!(
        masks(&s, MINERALS),
        [
            "masks <- resources.mineral_deposits:masks",
            "mineral_places <- resources.mineral_deposits:places"
        ]
    );
}

/// Ore, springs and passes are no towns, and plants are no towns.
#[test]
fn only_settlements_gives_towns() {
    let mut s = land_for_people();
    let towns = |s: &Graph, from: &str| into(&s.add(ROADS, from).0, &["towns", "trade_links"]);
    assert!(towns(&s, "life.plant_cover").is_empty());
    for (new, from) in [
        (MINERALS, "life.plant_cover"),
        (WAYS, MINERALS),
        (RESOURCE_MAP, WAYS),
    ] {
        s.keep(new, from);
        assert!(towns(&s, new).is_empty(), "{new}");
    }
}

/// The Water of Resource Map says how easy it is to get water. It is not a lake.
#[test]
fn a_score_is_no_water_and_no_ground() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    s.keep(RESOURCE_MAP, LANDFORM);
    s.keep(MINERALS, RESOURCE_MAP);
    s.keep(SETTLEMENTS, RESOURCE_MAP);
    s.keep(PALETTE, LANDFORM);
    let all: Vec<NodeId> = s.g.nodes.keys().copied().collect();
    let resources = [RESOURCE_MAP, MINERALS, SETTLEMENTS];
    let mut types: Vec<&str> = s.reg.iter().map(|n| n.spec().type_id).collect();
    types.retain(|t| !t.starts_with("resources.") && *t != ROADS);
    let mut found = Vec::new();
    for t in types {
        for wire in s.finish(t, None, &all).0 {
            if resources.iter().any(|r| wire.contains(r)) {
                found.push(format!("{t}: {wire}"));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    for t in [
        "climate.climate",
        "climate.weather_state",
        "datamaps.coastal_fetch",
        "water.coastline_shaper",
        "carto.map_sheet",
        "color.water_tint",
        ROADS,
    ] {
        let (wires, _) = s.add(t, RESOURCE_MAP);
        let bad = |w: &String| w.contains("resource_map:water");
        assert!(!wires.iter().any(bad), "{t}: {wires:?}");
    }
}

/// Sun Exposure has the label Exposure too, but it knows nothing about waves.
#[test]
fn the_sun_is_no_wave() {
    let s = Graph::new(
        &[LANDFORM, "datamaps.sun_exposure"],
        &["landform.landform:height -> datamaps.sun_exposure:height"],
    );
    let (wires, _) = s.add(WAYS, "datamaps.sun_exposure");
    assert_eq!(wires, ["height <- landform.landform:height"]);
}

/// The kind alone says nothing for these nodes: the density of the plants is not an area for ore,
/// and a slope is no rain.
#[test]
fn a_mask_does_not_go_to_a_resource_node_by_its_kind() {
    let mut s = land_for_people();
    s.keep(SLOPE, WATER);
    for new in [MINERALS, WAYS, RESOURCE_MAP, SETTLEMENTS] {
        for from in ["life.plant_cover", SLOPE] {
            let (wires, _) = s.add(new, from);
            let bad = |w: &&String| w.contains(":density") || w.contains("slope:");
            assert_eq!(wires.iter().find(bad), None, "{new} after {from}");
        }
    }
}

/// A wire that the user pulls: the label of the output counts, also for a score.
#[test]
fn a_pulled_score_goes_to_the_input_with_its_name() {
    let s = Graph::new(&[LANDFORM, RESOURCE_MAP], &[]);
    let (wires, _) = s.add(RESOURCE_MAP, "resources.resource_map:natural_ways");
    assert!(
        wires.contains(&"natural_ways <- resources.resource_map:natural_ways".to_string()),
        "{wires:?}"
    );
}

/// Plant Cover hands the masks on to the nodes after it.
#[test]
fn plant_cover_takes_the_nearest_masks() {
    let mut s = Graph::new(&[LANDFORM], &[]);
    let masks = |s: &Graph, from: &str| into(&s.add("life.plant_cover", from).0, &["masks"]);
    assert!(masks(&s, LANDFORM).is_empty());
    s.keep("aeolian.snow_cover", LANDFORM);
    let snow = ["masks <- aeolian.snow_cover:masks"];
    assert_eq!(masks(&s, "aeolian.snow_cover"), snow);
    s.keep(WATER, "aeolian.snow_cover");
    assert_eq!(masks(&s, WATER), ["masks <- water.water_bodies:masks"]);
}
