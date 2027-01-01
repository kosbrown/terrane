//! Which colour goes with which height in the viewport (M4 viewport layers). Owner: the M4
//! viewport layers engine package.
//!
//! The viewport shows the viewed height as 3D relief with the colour that belongs to it, and a
//! viewed colour draped on the height it was made from (design:
//! `docs/dev/m4/viewport-layers-design.md`, section 1). This module only reads the graph: it
//! runs no node. The engine bridge asks for the pair's shape as the preview target and for its
//! colour (and water) as companions of the same evaluation.
//!
//! Terms:
//! - The **terrain port** of a height is the port whose data it shows: a node tagged `output`
//!   only passes its input through, so its `height` is the source of the wire into its `height`
//!   input.
//! - The **shape** of a colour is the height it was made from: walk upstream from the colour,
//!   through an `output` node by the input with the port's name, else through the node's primary
//!   input when it is wired, else through its first wired input in spec order. The first wire that
//!   comes from a height output gives the shape (as a terrain port).
//! - A colour **belongs to** a height when its shape is the height's terrain port.
//!
//! Wires are followed through pass-through nodes (Send, Receive, Wire Point) as evaluation does.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, VecDeque};

use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, NodeId, PortRef, links};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

use crate::engine_bridge::{default_target, water_outputs, water_type_of};

/// Tag of the nodes that only pass their inputs through to the build (the Output node).
const OUTPUT_TAG: &str = "output";
/// Id of the colour port of an Output node (its input and its output).
const COLOR_PORT: &str = "color";

/// What the viewport shows for one viewed output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ViewPair {
    /// The height drawn as relief: the preview target. `None` when the viewed output is shown
    /// as it is (a colour with no height to drape on, a mask, a points set).
    pub shape: Option<PortRef>,
    /// The colour draped on the shape. `None` when no colour belongs to the viewed height.
    pub color: Option<PortRef>,
    /// The water depth shown with the shape (with the Water layer on): an output of the shape's
    /// node, else of the node behind its terrain port. It costs no extra node run.
    pub water: Option<PortRef>,
    /// The water type next to the water depth, when its node has one: salt and fresh water apart.
    pub water_type: Option<PortRef>,
    /// The colour Outputs that belong to the viewed height when there are several of them: the
    /// "Color from" chooser lists them. Empty when there is nothing to choose.
    pub color_choices: Vec<PortRef>,
}

/// The pair for the viewed output `target`. `color_from` is the user's choice among several
/// colours for one height (a node id); a node that is not a candidate gives the default, the
/// first candidate.
///
/// - A height: it is the shape; the colour is the first colour Output that belongs to it, in
///   dependency order, else the nearest other colour node downstream that belongs to it.
/// - A colour: it is the colour; the shape is the height Output whose terrain port is the
///   colour's shape, else that shape itself, else the document's default height.
/// - An Output whose height input has no wire but whose colour input has one (the colour
///   Output of a template) counts as its colour.
/// - Any other output: no pair (`shape` and `color` are `None`).
pub fn pair_for(
    g: &GraphDoc,
    reg: &Registry,
    target: &PortRef,
    color_from: Option<NodeId>,
) -> ViewPair {
    let wires = Wires::new(g);
    let target = colour_output_view(g, reg, &wires, target).unwrap_or_else(|| target.clone());
    let mut pair = match port_kind(g, reg, &target) {
        Some(PortKind::Height) => height_pair(g, reg, &wires, &target, color_from),
        Some(PortKind::Color) => ViewPair {
            shape: shape_for_colour(g, reg, &wires, &target),
            color: Some(target),
            ..ViewPair::default()
        },
        _ => ViewPair::default(),
    };
    pair.water = pair
        .shape
        .as_ref()
        .and_then(|shape| water_for(g, reg, &wires, shape));
    pair.water_type = pair.water.as_ref().and_then(|w| water_type_of(g, reg, w));
    pair
}

/// The terrain port of height `height`: the port whose data it shows (see the module
/// documentation).
pub fn terrain_port(g: &GraphDoc, reg: &Registry, height: &PortRef) -> PortRef {
    terrain(g, reg, &Wires::new(g), height)
}

/// The port whose data output `p` shows: through every `output` node by the input of the same
/// name (the colour Output of a template shows its Palette Map, Water Tint or Color Layers).
/// The captions name this node, not the Output.
pub fn shown_port(g: &GraphDoc, reg: &Registry, p: &PortRef) -> PortRef {
    terrain(g, reg, &Wires::new(g), p)
}

/// The water depth that goes with height `height` (pairing rule 4, also with the Color layer
/// off): an output of its node, else of the node behind its terrain port. `None` without water.
pub fn water_of(g: &GraphDoc, reg: &Registry, height: &PortRef) -> Option<PortRef> {
    water_for(g, reg, &Wires::new(g), height)
}

/// The shape of colour `color`: the terrain port of the height it was made from, or `None`
/// when no height is upstream of it.
pub fn shape_of(g: &GraphDoc, reg: &Registry, color: &PortRef) -> Option<PortRef> {
    shape(g, reg, &Wires::new(g), color)
}

/// Whether some colour belongs to height `height` (the default target prefers such an Output).
pub fn has_colour(g: &GraphDoc, reg: &Registry, height: &PortRef) -> bool {
    let wires = Wires::new(g);
    !colour_candidates(g, reg, &wires, height).is_empty()
}

// ---------------------------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------------------------

/// Rule for a viewed height: the height is the shape, the colour is chosen among the colours
/// that belong to it.
fn height_pair(
    g: &GraphDoc,
    reg: &Registry,
    wires: &Wires,
    height: &PortRef,
    color_from: Option<NodeId>,
) -> ViewPair {
    let candidates = colour_candidates(g, reg, wires, height);
    let color = color_from
        .and_then(|n| candidates.iter().find(|c| c.node == n))
        .or_else(|| candidates.first())
        .cloned();
    let color_choices = if candidates.len() >= 2 {
        candidates
    } else {
        Vec::new()
    };
    ViewPair {
        shape: Some(height.clone()),
        color,
        water: None,
        water_type: None,
        color_choices,
    }
}

/// The colours that belong to `height`, in order of preference: the colour Outputs in
/// dependency order; only when there is none, the other colour outputs downstream of the
/// height's terrain port, the nearest first (wire count, then node id).
fn colour_candidates(
    g: &GraphDoc,
    reg: &Registry,
    wires: &Wires,
    height: &PortRef,
) -> Vec<PortRef> {
    let terrain = terrain(g, reg, wires, height);
    let belongs = |c: &PortRef| shape(g, reg, wires, c).as_ref() == Some(&terrain);
    let order = g.topo_order().unwrap_or_default();
    let outputs: Vec<PortRef> = order
        .iter()
        .filter(|n| is_output(g, reg, **n) && wires.source(**n, COLOR_PORT).is_some())
        .map(|n| PortRef::new(*n, COLOR_PORT))
        .filter(belongs)
        .collect();
    if !outputs.is_empty() {
        return outputs;
    }
    let distance = wires.distances_from(terrain.node);
    let mut others: Vec<(usize, PortRef)> = distance
        .iter()
        .filter(|(n, _)| !is_output(g, reg, **n))
        .flat_map(|(n, d)| colour_ports(g, reg, *n).map(move |p| (*d, p)))
        .filter(|(_, p)| belongs(p))
        .collect();
    others.sort_by_key(|(distance, port)| (*distance, port.node));
    others.into_iter().map(|(_, p)| p).collect()
}

/// Rule for a viewed colour: the height Output whose terrain port is the colour's shape, else
/// the shape itself, else the document's default height.
fn shape_for_colour(
    g: &GraphDoc,
    reg: &Registry,
    wires: &Wires,
    colour: &PortRef,
) -> Option<PortRef> {
    let Some(shape) = shape(g, reg, wires, colour) else {
        // An Output's height with no wire into it shows nothing: not a shape.
        return default_target(g, reg)
            .filter(|t| port_kind(g, reg, t) == Some(PortKind::Height))
            .filter(|t| !is_output(g, reg, t.node) || terrain(g, reg, wires, t) != *t);
    };
    let order = g.topo_order().unwrap_or_default();
    order
        .iter()
        .filter(|n| is_output(g, reg, **n))
        .map(|n| PortRef::new(*n, "height"))
        .filter(|h| wires.source(h.node, &h.port).is_some())
        .find(|h| terrain(g, reg, wires, h) == shape)
        .or(Some(shape))
}

/// An Output that writes only a colour (its height input has no wire, its colour input has
/// one) is viewed as that colour: its height alone would show an empty plate.
fn colour_output_view(
    g: &GraphDoc,
    reg: &Registry,
    wires: &Wires,
    target: &PortRef,
) -> Option<PortRef> {
    let colour_only = is_output(g, reg, target.node)
        && target.port == "height"
        && wires.source(target.node, "height").is_none()
        && wires.source(target.node, COLOR_PORT).is_some();
    colour_only.then(|| PortRef::new(target.node, COLOR_PORT))
}

/// The water depth that goes with height `shape`: an output of its node, else of the node
/// behind its terrain port ([`water_outputs`]).
fn water_for(g: &GraphDoc, reg: &Registry, wires: &Wires, shape: &PortRef) -> Option<PortRef> {
    let of = |p: &PortRef| {
        water_outputs(g, reg, p)
            .into_iter()
            .next()
            .map(|w| PortRef::new(p.node, &w))
    };
    of(shape).or_else(|| of(&terrain(g, reg, wires, shape)))
}

// ---------------------------------------------------------------------------------------------
// Graph walks
// ---------------------------------------------------------------------------------------------

/// The terrain port of `height`: through every `output` node by the input of the same name.
fn terrain(g: &GraphDoc, reg: &Registry, wires: &Wires, height: &PortRef) -> PortRef {
    let mut at = height.clone();
    // Each step moves to another node upstream: at most one step per node (no loop).
    for _ in 0..g.nodes.len() {
        if !is_output(g, reg, at.node) {
            break;
        }
        match wires.source(at.node, &at.port) {
            Some(src) => at = src.clone(),
            None => break,
        }
    }
    at
}

/// The shape of `colour` (see the module documentation).
fn shape(g: &GraphDoc, reg: &Registry, wires: &Wires, colour: &PortRef) -> Option<PortRef> {
    let mut at = colour.clone();
    for _ in 0..g.nodes.len() {
        let spec = spec_of(g, reg, at.node)?;
        let src = upstream_input(spec, wires, &at)?;
        if port_kind(g, reg, src) == Some(PortKind::Height) {
            return Some(terrain(g, reg, wires, src));
        }
        at = src.clone();
    }
    None
}

/// The wire the shape walk follows upstream from output `at` of a node with spec `spec`.
fn upstream_input<'w>(spec: &NodeSpec, wires: &'w Wires, at: &PortRef) -> Option<&'w PortRef> {
    if spec.has_tag(OUTPUT_TAG) {
        return wires.source(at.node, &at.port);
    }
    spec.primary
        .and_then(|(input, _)| wires.source(at.node, input))
        .or_else(|| spec.inputs.iter().find_map(|i| wires.source(at.node, i.id)))
}

/// The colour outputs of node `n`.
fn colour_ports(g: &GraphDoc, reg: &Registry, n: NodeId) -> impl Iterator<Item = PortRef> {
    spec_of(g, reg, n)
        .into_iter()
        .flat_map(|s| s.outputs.iter())
        .filter(|o| o.kind == PortKind::Color)
        .map(move |o| PortRef::new(n, o.id))
}

fn spec_of(g: &GraphDoc, reg: &Registry, n: NodeId) -> Option<&'static NodeSpec> {
    reg.spec(&g.nodes.get(&n)?.type_id)
}

fn is_output(g: &GraphDoc, reg: &Registry, n: NodeId) -> bool {
    spec_of(g, reg, n).is_some_and(|s| s.has_tag(OUTPUT_TAG))
}

/// The kind of output port `p`, `None` for an unknown node, type or port.
fn port_kind(g: &GraphDoc, reg: &Registry, p: &PortRef) -> Option<PortKind> {
    spec_of(g, reg, p.node)?
        .outputs
        .iter()
        .find(|o| o.id == p.port)
        .map(|o| o.kind)
}

/// The wires of a document as evaluation sees them: hidden links added, pass-through nodes
/// skipped.
struct Wires {
    edges: Vec<Edge>,
}

impl Wires {
    fn new(g: &GraphDoc) -> Self {
        Self {
            edges: links::resolved_edges(g),
        }
    }

    /// The source of the first wire (lowest slot) into input `port` of `node`.
    fn source(&self, node: NodeId, port: &str) -> Option<&PortRef> {
        self.edges
            .iter()
            .filter(|e| e.to.node == node && e.to.port == port)
            .min_by_key(|e| e.slot)
            .map(|e| &e.from)
    }

    /// Every node downstream of `from` with its distance in wires (`from` itself at 0).
    fn distances_from(&self, from: NodeId) -> BTreeMap<NodeId, usize> {
        let mut dist = BTreeMap::from([(from, 0)]);
        let mut queue = VecDeque::from([from]);
        while let Some(n) = queue.pop_front() {
            let d = dist[&n] + 1;
            for e in self.edges.iter().filter(|e| e.from.node == n) {
                if let Entry::Vacant(slot) = dist.entry(e.to.node) {
                    slot.insert(d);
                    queue.push_back(e.to.node);
                }
            }
        }
        dist
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Arc;
    use terrane_core::ctx::EvalCtx;
    use terrane_core::error::NodeError;
    use terrane_core::graph::NodeDoc;
    use terrane_core::node::Node;
    use terrane_core::project::format::Project;
    use terrane_core::spec::{InputSpec, OutputSpec};

    /// A height made from a colour (to check that a colour upstream of a height is never
    /// paired with it).
    static FROM_COLOUR: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("color", "Color", PortKind::Color)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.from_colour", "From colour", "t")
    };
    struct FromColour;
    impl Node for FromColour {
        fn spec(&self) -> &'static NodeSpec {
            &FROM_COLOUR
        }
        fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
            Ok(())
        }
    }

    fn registry() -> Arc<Registry> {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r.add(FromColour);
        Arc::new(r)
    }

    fn add(g: &mut GraphDoc, type_id: &str) -> NodeId {
        g.add_node(NodeDoc::new(type_id))
    }

    fn wire(g: &mut GraphDoc, from: NodeId, from_port: &str, to: NodeId, to_port: &str) {
        g.edges.push(Edge {
            from: PortRef::new(from, from_port),
            to: PortRef::new(to, to_port),
            slot: 0,
        });
    }

    fn height(n: NodeId) -> PortRef {
        PortRef::new(n, "height")
    }

    fn colour(n: NodeId) -> PortRef {
        PortRef::new(n, COLOR_PORT)
    }

    /// noise -> output (height); noise -> palette map -> output (colour).
    struct Small {
        g: GraphDoc,
        noise: NodeId,
        palette: NodeId,
        height_out: NodeId,
        colour_out: NodeId,
    }

    fn small() -> Small {
        let mut g = GraphDoc::new();
        let noise = add(&mut g, "basic.noise");
        let palette = add(&mut g, "color.palette_map");
        let height_out = add(&mut g, "basic.output");
        let colour_out = add(&mut g, "basic.output");
        wire(&mut g, noise, "height", palette, "value");
        wire(&mut g, noise, "height", height_out, "height");
        wire(&mut g, palette, "color", colour_out, COLOR_PORT);
        Small {
            g,
            noise,
            palette,
            height_out,
            colour_out,
        }
    }

    fn template(stem: &str) -> GraphDoc {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates");
        let path = dir.join(format!("{stem}.terrane"));
        let loaded = Project::load(&path).unwrap_or_else(|e| panic!("{stem}: {e}"));
        loaded.project.graph
    }

    /// The Output nodes of a document: (with the height wired, with the colour wired).
    fn outputs(g: &GraphDoc, reg: &Registry) -> (Vec<NodeId>, Vec<NodeId>) {
        let wired = |n: NodeId, port: &str| g.edges.iter().any(|e| e.to == PortRef::new(n, port));
        let outs: Vec<NodeId> = g
            .nodes
            .keys()
            .copied()
            .filter(|n| is_output(g, reg, *n))
            .collect();
        (
            outs.iter()
                .copied()
                .filter(|n| wired(*n, "height"))
                .collect(),
            outs.iter()
                .copied()
                .filter(|n| wired(*n, COLOR_PORT))
                .collect(),
        )
    }

    const TEMPLATES: [&str; 11] = [
        "mountain-range",
        "canyon",
        "dune-field",
        "river-valley",
        "island-and-coast",
        "glacial-valley",
        "imported-heightmap",
        "rock-outcrop",
        "cliff-face",
        "layered-construction",
        "layered-erosion",
    ];

    #[test]
    fn every_template_pairs_its_colour_output_with_its_height_output() {
        let reg = registry();
        for stem in TEMPLATES {
            let g = template(stem);
            let (heights, colours) = outputs(&g, &reg);
            let ([h], [c]) = (heights.as_slice(), colours.as_slice()) else {
                panic!("{stem}: one height and one colour Output expected");
            };
            let pair = pair_for(&g, &reg, &height(*h), None);
            assert_eq!(pair.shape, Some(height(*h)), "{stem}");
            assert_eq!(pair.color, Some(colour(*c)), "{stem}");
            assert!(pair.color_choices.is_empty(), "{stem}");
            // The colour Output (viewed by its shown height, which has no wire) drapes on it.
            let viewed = pair_for(&g, &reg, &height(*c), None);
            assert_eq!(viewed.shape, Some(height(*h)), "{stem}");
            assert_eq!(viewed.color, Some(colour(*c)), "{stem}");
            assert_eq!(default_target(&g, &reg), Some(height(*h)), "{stem}");
        }
    }

    /// Design 1.5 (one evaluation per rung): in every template the plan of the height with its
    /// colour as a companion evaluates each node of the height as often as the plan of the
    /// height alone. Palette Map is a Halo node: it reads the height mirrored, not re-planned.
    #[test]
    fn every_template_plans_its_height_once_with_its_colour() {
        use terrane_core::eval::engine::{Engine, StepKind};
        use terrane_core::eval::{budget::Budget, request::EvalOpts};
        use terrane_core::graph::GraphSnapshot;
        let reg = registry();
        let engine = Engine::new(reg.clone(), Budget::new(8 << 30));
        let runs = |plan: &terrane_core::eval::engine::Plan| {
            let mut n: BTreeMap<NodeId, usize> = BTreeMap::new();
            for (st, needed) in plan.steps.iter().zip(plan.needed()) {
                if needed && matches!(st.kind, StepKind::Eval | StepKind::Prepare) {
                    *n.entry(st.node).or_default() += 1;
                }
            }
            n
        };
        for stem in TEMPLATES {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/templates");
            let project = Project::load(&dir.join(format!("{stem}.terrane")))
                .unwrap_or_else(|e| panic!("{stem}: {e}"))
                .project;
            let g = &project.graph;
            let target = default_target(g, &reg).expect("a height");
            let colour = pair_for(g, &reg, &target, None).color.expect("a colour");
            let opts = EvalOpts {
                world: project.world.clone(),
                preview_sim_res: Some(1024),
                ..EvalOpts::default()
            };
            let region = project.world.grid_region(1024);
            let snap = Engine::snapshot(&opts, region);
            let graph = GraphSnapshot::new(g.clone(), 0);
            let plan = |companions: &[PortRef]| {
                engine
                    .plan_with_companions(&graph, &target, companions, region, &opts, &snap)
                    .unwrap_or_else(|e| panic!("{stem}: {e}"))
                    .0
            };
            let alone = runs(&plan(&[]));
            let both = runs(&plan(std::slice::from_ref(&colour)));
            for (node, count) in &alone {
                assert_eq!(both.get(node), Some(count), "{stem}: node {}", node.0);
            }
        }
    }

    #[test]
    fn planet_pairs_only_its_sphere_and_opens_on_it() {
        let reg = registry();
        let g = template("planet-material-tile");
        let (sphere, tile, colour_out) = (NodeId(5), NodeId(7), NodeId(6));
        assert_eq!(
            pair_for(&g, &reg, &height(sphere), None).color,
            Some(colour(colour_out))
        );
        let tile_pair = pair_for(&g, &reg, &height(tile), None);
        assert_eq!(tile_pair.shape, Some(height(tile)));
        assert_eq!(tile_pair.color, None, "the tile is not the sphere's shape");
        assert_eq!(default_target(&g, &reg), Some(height(sphere)));
    }

    #[test]
    fn a_viewed_colour_node_drapes_on_the_height_output_of_its_shape() {
        let reg = registry();
        let g = template("canyon");
        // Palette Map (5) is made from Gully Carve (4), which the height Output (6) shows.
        let pair = pair_for(&g, &reg, &colour(NodeId(5)), None);
        assert_eq!(pair.shape, Some(height(NodeId(6))));
        assert_eq!(pair.color, Some(colour(NodeId(5))));
        // Glacial Valley: Color Layers (7) -> Palette Map (5) <- Snow Cover (4) -> Output (8).
        let g = template("glacial-valley");
        let pair = pair_for(&g, &reg, &colour(NodeId(7)), None);
        assert_eq!(pair.shape, Some(height(NodeId(8))));
    }

    #[test]
    fn an_intermediate_height_has_no_colour() {
        let reg = registry();
        let g = template("canyon");
        let pair = pair_for(&g, &reg, &height(NodeId(1)), None);
        assert_eq!(pair.shape, Some(height(NodeId(1))));
        assert_eq!(pair.color, None);
    }

    #[test]
    fn the_water_comes_from_the_node_behind_the_height_output() {
        let reg = registry();
        let g = template("island-and-coast");
        let pair = pair_for(&g, &reg, &height(NodeId(7)), None);
        assert_eq!(pair.water, Some(PortRef::new(NodeId(4), "water_depth")));
        assert_eq!(pair.water_type, Some(PortRef::new(NodeId(4), "water_type")));
        let dry = template("canyon");
        assert_eq!(pair_for(&dry, &reg, &height(NodeId(6)), None).water, None);
    }

    #[test]
    fn a_height_without_a_colour_gets_none() {
        let reg = registry();
        let mut g = GraphDoc::new();
        let noise = add(&mut g, "basic.noise");
        let out = add(&mut g, "basic.output");
        wire(&mut g, noise, "height", out, "height");
        let pair = pair_for(&g, &reg, &height(out), None);
        assert_eq!(pair.shape, Some(height(out)));
        assert_eq!(pair.color, None);
        assert!(!has_colour(&g, &reg, &height(out)));
    }

    #[test]
    fn a_colour_upstream_of_the_height_is_never_paired() {
        let reg = registry();
        let mut s = small();
        let made = add(&mut s.g, "t.from_colour");
        let out = add(&mut s.g, "basic.output");
        wire(&mut s.g, s.palette, "color", made, COLOR_PORT);
        wire(&mut s.g, made, "height", out, "height");
        assert_eq!(pair_for(&s.g, &reg, &height(out), None).color, None);
        assert_eq!(
            pair_for(&s.g, &reg, &height(s.height_out), None).color,
            Some(colour(s.colour_out))
        );
    }

    #[test]
    fn color_from_picks_among_several_colour_outputs_and_falls_back() {
        let reg = registry();
        let mut s = small();
        let second = add(&mut s.g, "color.palette_map");
        let second_out = add(&mut s.g, "basic.output");
        wire(&mut s.g, s.noise, "height", second, "value");
        wire(&mut s.g, second, "color", second_out, COLOR_PORT);
        let viewed = height(s.height_out);
        let auto = pair_for(&s.g, &reg, &viewed, None);
        assert_eq!(
            auto.color,
            Some(colour(s.colour_out)),
            "first in dependency order"
        );
        assert_eq!(
            auto.color_choices,
            vec![colour(s.colour_out), colour(second_out)]
        );
        let chosen = pair_for(&s.g, &reg, &viewed, Some(second_out));
        assert_eq!(chosen.color, Some(colour(second_out)));
        // A node that is not a candidate (or was deleted) gives Automatic.
        let unpaired = pair_for(&s.g, &reg, &viewed, Some(s.noise));
        assert_eq!(unpaired.color, Some(colour(s.colour_out)));
        let deleted = pair_for(&s.g, &reg, &viewed, Some(NodeId(999)));
        assert_eq!(deleted.color, Some(colour(s.colour_out)));
    }

    #[test]
    fn without_a_colour_output_the_nearest_colour_node_downstream_is_used() {
        let reg = registry();
        let mut s = small();
        s.g.edges.retain(|e| e.to.node != s.colour_out);
        let far = add(&mut s.g, "color.water_tint");
        wire(&mut s.g, s.palette, "color", far, COLOR_PORT);
        let pair = pair_for(&s.g, &reg, &height(s.height_out), None);
        assert_eq!(pair.color, Some(colour(s.palette)));
        assert!(pair.color_choices.contains(&colour(far)));
    }

    #[test]
    fn a_colour_without_a_shape_uses_the_default_height_or_stays_flat() {
        let reg = registry();
        let mut g = GraphDoc::new();
        let lone = add(&mut g, "color.palette_map");
        assert_eq!(pair_for(&g, &reg, &colour(lone), None).shape, None, "flat");
        let noise = add(&mut g, "basic.noise");
        let out = add(&mut g, "basic.output");
        wire(&mut g, noise, "height", out, "height");
        let pair = pair_for(&g, &reg, &colour(lone), None);
        assert_eq!(pair.shape, Some(height(out)));
        assert_eq!(pair.color, Some(colour(lone)));
    }

    #[test]
    fn other_outputs_get_no_pair() {
        let reg = registry();
        let s = small();
        let mask = PortRef::new(s.height_out, "mask");
        assert_eq!(pair_for(&s.g, &reg, &mask, None), ViewPair::default());
        let unknown = PortRef::new(NodeId(999), "height");
        assert_eq!(pair_for(&s.g, &reg, &unknown, None), ViewPair::default());
    }

    #[test]
    fn terrain_and_shape_follow_the_output_nodes() {
        let reg = registry();
        let s = small();
        assert_eq!(
            terrain_port(&s.g, &reg, &height(s.height_out)),
            height(s.noise)
        );
        assert_eq!(terrain_port(&s.g, &reg, &height(s.noise)), height(s.noise));
        assert_eq!(
            shape_of(&s.g, &reg, &colour(s.colour_out)),
            Some(height(s.noise))
        );
        assert_eq!(
            shape_of(&s.g, &reg, &colour(s.palette)),
            Some(height(s.noise))
        );
    }
}
