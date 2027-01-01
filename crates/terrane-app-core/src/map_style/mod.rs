//! Map styles: one click gives the colour Output a finished map look (owner's request of
//! 2026-12-24; design in `docs/dev/map-styles/design.md`, part D).
//!
//! A [`MapStyleKind`] is a recipe ([`StyleChain`]) of ordinary nodes that reads the end of the
//! height chain and the ports of a Water Bodies node ([`StyleInputs`]) and makes a colour. The
//! recipes live in their own files ([`natural`], [`old_map`], [`inverse_grey`]); this module
//! is the planner that puts a recipe into a document:
//!
//! 1. it finds the height that the height Output writes (the end of the height chain);
//! 2. it reuses a Water Bodies node that reads that height (or the chain's own last node),
//!    else it adds one on a branch, so the height Output keeps the user's height;
//! 3. it removes the nodes of the style applied before (the document setting
//!    [`MAP_STYLE_SETTING`]); colour nodes the user made are kept, unwired, in the frame
//!    [`EARLIER_FRAME`];
//! 4. it adds the recipe's nodes in a frame "Map style: <kind>" below the graph and wires the
//!    recipe's colour into the colour Output (it adds one when the document has none).
//!
//! All of it is one undo step ([`UNDO_LABEL`]). The height chain, the world and the other
//! Outputs do not change. [`export`] writes the colour Output as one image file; [`relief`]
//! shades the mountains of that image, and [`water_look`] paints waves and foam on its water.

pub mod export;
pub mod inverse_grey;
pub mod natural;
pub mod old_map;
pub mod relief;
pub mod water_look;

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use terrane_color::Rgba;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;

use crate::dispatch::Outcome;
use crate::edits::{Edit, FrameDoc, Transaction};
use crate::import::{OUTPUT_TYPE, output_node, writes};
use crate::refine::{FRAMES_SETTING, NODE_STEP_X, ROW_STEP_Y, frame_rect, frames_of};
use crate::state::AppState;
use crate::wiring::Wiring;

/// Document setting that records the applied style ([`MapStyleRecord`]).
pub const MAP_STYLE_SETTING: &str = "map.style";
/// Label of the undo step of a style ("Undo Apply map style").
pub const UNDO_LABEL: &str = "Apply map style";
/// Title of the inspector section with the style chips.
pub const SECTION_TITLE: &str = "Map style";
/// Title of the frame that keeps the colour nodes a style replaced.
pub const EARLIER_FRAME: &str = "Earlier colors";
/// Why the style chips are unavailable in a document without a height Output.
pub const NO_HEIGHT_OUTPUT: &str = "Add a height output first.";
/// Why [`relief`] or [`water_look`] is not available: the colours have light or drawn water in
/// them already.
pub const FINISHED_LOOK: &str = "These colors already have a finished look.";
/// Type id of the Water Bodies node (the sea, lakes, rivers and their depth).
pub const WATER_BODIES_TYPE: &str = crate::generate::WATER_BODIES_TYPE;
/// Type id of the Map Sheet node: a finished map with its own shade, water and labels.
const MAP_SHEET_TYPE: &str = "carto.map_sheet";
/// Type id of the Constant node (the full mask of [`StyleChain::fill_mask_gaps`]).
pub const CONSTANT_TYPE: &str = "basic.constant";
/// The variadic mask input of Color Layers.
const LAYER_MASKS: &str = "layer_masks";
/// Name of the colour Output the planner adds when the document has none (the starter's).
const COLOUR_OUTPUT_NAME: &str = "colour";
/// Free rows between the lowest node of the graph and the style's frame.
const FRAME_GAP_ROWS: f32 = 1.5;
/// Title of the frame that holds the Outputs in documents made by the app.
const OUTPUTS_FRAME: &str = "Outputs";

/// A map style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapStyleKind {
    /// Green and olive land with strong relief shade, a dark sea, bright lakes.
    Natural,
    /// Sepia land on parchment with ink lines along the coast.
    OldMap,
    /// Grey only: dark land, light water and a coast line.
    InverseGrey,
}

impl MapStyleKind {
    /// Every style, in chip order.
    pub const ALL: [MapStyleKind; 3] = [
        MapStyleKind::Natural,
        MapStyleKind::OldMap,
        MapStyleKind::InverseGrey,
    ];

    /// The id of scripts and of the record.
    pub const fn id(self) -> &'static str {
        match self {
            MapStyleKind::Natural => "natural",
            MapStyleKind::OldMap => "old_map",
            MapStyleKind::InverseGrey => "inverse_grey",
        }
    }

    /// The chip label.
    pub const fn label(self) -> &'static str {
        match self {
            MapStyleKind::Natural => "Natural",
            MapStyleKind::OldMap => "Old map",
            MapStyleKind::InverseGrey => "Inverse grey",
        }
    }

    /// The chip's hover text.
    pub const fn hover(self) -> &'static str {
        match self {
            MapStyleKind::Natural => "Green land with relief shade, a dark sea and bright lakes.",
            MapStyleKind::OldMap => "Sepia land on old paper, with ink lines along the coast.",
            MapStyleKind::InverseGrey => "Dark grey land and light grey water, with a coast line.",
        }
    }

    /// The action that applies this style (Terrain menu, command palette, scripts).
    pub const fn action_id(self) -> &'static str {
        match self {
            MapStyleKind::Natural => "terrain.map_style_natural",
            MapStyleKind::OldMap => "terrain.map_style_old_map",
            MapStyleKind::InverseGrey => "terrain.map_style_inverse_grey",
        }
    }

    /// The style of an id ([`MapStyleKind::id`]).
    pub fn parse(id: &str) -> Option<MapStyleKind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// The style of an action id ([`MapStyleKind::action_id`]).
    pub fn of_action(id: &str) -> Option<MapStyleKind> {
        Self::ALL.into_iter().find(|k| k.action_id() == id)
    }

    /// Title of the frame around the style's nodes.
    pub fn frame_title(self) -> String {
        format!("{SECTION_TITLE}: {}", self.label())
    }
}

/// The ports of the Water Bodies node a recipe reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WaterPorts {
    pub node: NodeId,
}

impl WaterPorts {
    /// An output of the Water Bodies node: `water_depth`, `water`, `lakes`, `sea`, `streams`,
    /// `water_type`, `flow`, `shore_distance` ...
    pub fn port(&self, output: &str) -> PortRef {
        PortRef::new(self.node, output)
    }
}

/// What a recipe may read: the end of the height chain, the Water Bodies ports, the world.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleInputs {
    pub height: PortRef,
    pub water: WaterPorts,
    pub world: WorldInfo,
}

/// Where a wire of a recipe comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum StyleFrom {
    /// An output of a node of the recipe: (index in [`StyleChain::nodes`], output id).
    Node(usize, &'static str),
    /// A port of the document (from [`StyleInputs`]).
    Port(PortRef),
}

/// One wire of a recipe into the input `input` of its node `to`.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleWire {
    pub from: StyleFrom,
    pub to: usize,
    pub input: &'static str,
    /// Slot of a variadic input (0 for any other input).
    pub slot: u32,
}

/// A recipe: nodes (positions relative to the frame), wires, and the node output that feeds
/// the colour Output.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleChain {
    pub nodes: Vec<NodeDoc>,
    pub wires: Vec<StyleWire>,
    pub out: (usize, &'static str),
}

impl StyleChain {
    /// An empty chain whose colour comes from node 0's `color` until [`StyleChain::set_out`].
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            wires: Vec::new(),
            out: (0, "color"),
        }
    }

    /// Add `node` at `column` and `row` of the frame with a note for the reader of the graph;
    /// returns its index.
    pub fn add(&mut self, mut node: NodeDoc, column: u32, row: u32, note: &str) -> usize {
        node.pos = [column as f32 * NODE_STEP_X, row as f32 * ROW_STEP_Y];
        node.note = Some(note.to_string());
        self.nodes.push(node);
        self.nodes.len() - 1
    }

    /// Wire the output `out` of node `from` into `input` of node `to`.
    pub fn wire(&mut self, from: usize, out: &'static str, to: usize, input: &'static str) {
        self.wire_slot(from, out, to, input, 0);
    }

    /// Wire the output `out` of node `from` into slot `slot` of the variadic input `input` of
    /// node `to` (Color Layers' `layers` and `layer_masks`).
    pub fn wire_slot(
        &mut self,
        from: usize,
        out: &'static str,
        to: usize,
        input: &'static str,
        slot: u32,
    ) {
        self.wires.push(StyleWire {
            from: StyleFrom::Node(from, out),
            to,
            input,
            slot,
        });
    }

    /// Wire a port of the document into `input` of node `to`.
    pub fn wire_port(&mut self, port: PortRef, to: usize, input: &'static str) {
        self.wire_port_slot(port, to, input, 0);
    }

    /// Wire a port of the document into slot `slot` of the variadic input `input` of node `to`.
    pub fn wire_port_slot(&mut self, port: PortRef, to: usize, input: &'static str, slot: u32) {
        self.wires.push(StyleWire {
            from: StyleFrom::Port(port),
            to,
            input,
            slot,
        });
    }

    /// The node output that feeds the colour Output.
    pub fn set_out(&mut self, node: usize, output: &'static str) {
        self.out = (node, output);
    }

    /// Give a full mask to every Color Layers layer that has no mask below a layer that has
    /// one. Since version 1.1.3 an empty mask slot is a full mask for the engine too. The masks
    /// stay in the file for version 1.1.2 and older, where the masks of the upper layers moved
    /// down into the empty slots. One Constant node (mask 1) feeds all the empty slots of the chain.
    pub fn fill_mask_gaps(&mut self) {
        let targets: BTreeSet<usize> = self
            .wires
            .iter()
            .filter(|w| w.input == LAYER_MASKS)
            .map(|w| w.to)
            .collect();
        let mut full = None;
        for to in targets {
            let used: BTreeSet<u32> = self
                .wires
                .iter()
                .filter(|w| w.to == to && w.input == LAYER_MASKS)
                .map(|w| w.slot)
                .collect();
            let Some(&top) = used.iter().next_back() else {
                continue;
            };
            for slot in (0..top).filter(|s| !used.contains(s)) {
                let f = *full.get_or_insert_with(|| {
                    let mut n = NodeDoc::new(CONSTANT_TYPE);
                    n.params.set("mask", ParamValue::Float(1.0));
                    // One row under the lowest node of the frame.
                    let rows = self.nodes.iter().map(|n| n.pos[1]).fold(0.0, f32::max);
                    let at = (rows / ROW_STEP_Y).round() as u32 + 1;
                    self.add(
                        n,
                        0,
                        at,
                        "A full mask for the layers that cover all of the map.",
                    )
                });
                self.wire_slot(f, "mask", to, LAYER_MASKS, slot);
            }
        }
    }

    /// Every node type and parameter of the chain is installed and every value is valid; the
    /// wires name ports that exist. The message names the node and the parameter.
    pub fn check(&self, reg: &Registry) -> Result<(), String> {
        for (i, n) in self.nodes.iter().enumerate() {
            let spec = reg
                .spec(&n.type_id)
                .ok_or_else(|| format!("the node `{}` is not installed.", n.type_id))?;
            for (id, value) in n.params.iter() {
                let p =
                    spec.params.iter().find(|p| p.id == id).ok_or_else(|| {
                        format!("{} (node {i}) has no parameter `{id}`.", spec.label)
                    })?;
                p.check(value)
                    .map_err(|e| format!("{} (node {i}), `{id}`: {e}", spec.label))?;
            }
        }
        for w in &self.wires {
            let to = self
                .nodes
                .get(w.to)
                .ok_or("a wire goes to a missing node.")?;
            let spec = reg
                .spec(&to.type_id)
                .ok_or("a wire goes to a missing node.")?;
            if !spec.inputs.iter().any(|i| i.id == w.input) {
                return Err(format!("{} has no input `{}`.", spec.label, w.input));
            }
            if let StyleFrom::Node(from, out) = w.from {
                self.check_output(reg, from, out)?;
            }
        }
        self.check_output(reg, self.out.0, self.out.1)
    }

    fn check_output(&self, reg: &Registry, node: usize, out: &str) -> Result<(), String> {
        let n = self
            .nodes
            .get(node)
            .ok_or("a wire comes from a missing node.")?;
        let spec = reg
            .spec(&n.type_id)
            .ok_or("a wire comes from a missing node.")?;
        if spec.outputs.iter().any(|o| o.id == out) {
            Ok(())
        } else {
            Err(format!("{} has no output `{out}`.", spec.label))
        }
    }
}

impl Default for StyleChain {
    fn default() -> Self {
        Self::new()
    }
}

/// The recipe of `kind` for `inputs`.
pub fn recipe(kind: MapStyleKind, inputs: &StyleInputs) -> StyleChain {
    let mut chain = match kind {
        MapStyleKind::Natural => natural::natural(inputs),
        MapStyleKind::OldMap => old_map::old_map(inputs),
        MapStyleKind::InverseGrey => inverse_grey::inverse_grey(inputs),
    };
    chain.fill_mask_gaps();
    chain
}

/// A linear RGBA colour value of a parameter from 8-bit sRGB (the numbers of the analysis are
/// sRGB).
pub fn srgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    let c = Rgba::from_srgb8([r, g, b, 255]);
    [c.r, c.g, c.b, c.a]
}

/// A colour parameter value from 8-bit sRGB.
pub fn srgb_value(r: u8, g: u8, b: u8) -> ParamValue {
    ParamValue::Color(srgb(r, g, b))
}

/// The record of the applied style in the document ([`MAP_STYLE_SETTING`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapStyleRecord {
    pub kind: MapStyleKind,
    /// The recipe's nodes (not the Water Bodies node, not the Output).
    pub nodes: Vec<NodeId>,
}

/// The applied style, when the document has one and some of its nodes are still there.
pub fn applied(project: &Project) -> Option<MapStyleRecord> {
    let value = project.settings.get(MAP_STYLE_SETTING)?;
    let mut record: MapStyleRecord = serde_json::from_value(value.clone()).ok()?;
    record.nodes.retain(|n| project.graph.nodes.contains_key(n));
    (!record.nodes.is_empty()).then_some(record)
}

/// The applied style when `node` is one of its nodes.
pub fn style_for(project: &Project, node: NodeId) -> Option<MapStyleRecord> {
    applied(project).filter(|r| r.nodes.contains(&node))
}

/// The port whose height the height Output writes (the end of the height chain).
pub fn height_end(g: &GraphDoc) -> Option<PortRef> {
    height_ends(g).next()
}

/// The heights that the height Outputs write, in the order of their wires.
fn height_ends(g: &GraphDoc) -> impl Iterator<Item = PortRef> + '_ {
    g.edges
        .iter()
        .filter(|e| e.to.port == "height" && is_output_writing(g, e.to.node, "height"))
        .map(|e| e.from.clone())
}

/// The colour Output: the first Output node that writes a colour.
pub fn colour_output(g: &GraphDoc) -> Option<NodeId> {
    g.nodes
        .iter()
        .find(|(_, n)| n.type_id == OUTPUT_TYPE && writes(n, "color"))
        .map(|(id, _)| *id)
}

/// True when the style chips can work in this document (it has a height Output with a wire).
pub fn can_apply(project: &Project) -> bool {
    height_end(&project.graph).is_some()
}

/// What a style click does once applied.
#[derive(Debug)]
pub struct StylePlan {
    pub tx: Transaction,
    /// The recipe's nodes, once the transaction is applied.
    pub nodes: Vec<NodeId>,
    /// The colour Output the style feeds.
    pub colour_out: NodeId,
    /// The node that makes the style's colour.
    pub last: NodeId,
    /// Colour nodes of the user that are no longer wired to the colour Output.
    pub kept: Vec<NodeId>,
}

/// Plan `kind` for `project`: one transaction ([`UNDO_LABEL`]). Plan and apply it in the same
/// frame: the new node ids follow the graph as it is now.
pub fn plan(project: &Project, reg: &Registry, kind: MapStyleKind) -> Result<StylePlan, String> {
    let g = &project.graph;
    let height = height_end(g).ok_or(NO_HEIGHT_OUTPUT)?;
    let earlier = applied(project);
    let mut b = Builder::new(project);
    for n in earlier.iter().flat_map(|r| r.nodes.iter()) {
        b.remove(*n);
    }
    b.take_style_frames();
    let origin = b.free_origin();
    let water = match water_node(&b.graph, &height) {
        Some(w) => w,
        None => b.add_water(&height, origin, reg)?,
    };
    let inputs = StyleInputs {
        height: height.clone(),
        water: WaterPorts { node: water },
        world: project.world.clone(),
    };
    let chain = recipe(kind, &inputs);
    chain
        .check(reg)
        .map_err(|e| format!("{}: {e}", kind.label()))?;
    let column_shift = if b.added.is_empty() { 0.0 } else { NODE_STEP_X };
    let ids = b.add_chain(&chain, [origin[0] + column_shift, origin[1]]);
    let last = ids[chain.out.0];
    let (colour_out, kept) = b.wire_colour_output(last, chain.out.1, &height)?;
    b.frame_style(kind, &ids, colour_out);
    let record = MapStyleRecord {
        kind,
        nodes: ids.clone(),
    };
    let tx = b.finish(&record);
    Ok(StylePlan {
        tx,
        nodes: ids,
        colour_out,
        last,
        kept,
    })
}

/// Apply `kind` to the open document (the action `terrain.map_style_*`) and turn the view's
/// Color layer on (the view drapes the colour Output's colour on the height it shows). When
/// the selection held a node of the style before, the new style's last node is selected, so the
/// inspector keeps the chips.
pub fn apply(state: &mut AppState, kind: MapStyleKind) -> Outcome {
    let reg = state.registry().clone();
    let plan = match plan(&state.doc.project, &reg, kind) {
        Ok(p) => p,
        Err(e) => return Outcome::Refused(e),
    };
    let had_style_node = applied(&state.doc.project)
        .is_some_and(|r| state.selection.nodes().iter().any(|n| r.nodes.contains(n)));
    if let Err(e) = state.commit(plan.tx) {
        return Outcome::Refused(e.to_string());
    }
    if had_style_node || state.selection.nodes().is_empty() {
        state.queue(crate::action::Action::Select(vec![plan.last]));
    }
    let layer = crate::action::ViewLayer::Color;
    if crate::menus::checked(state, layer.action_id()) == Some(false) {
        state.queue(crate::action::Action::ToggleLayer(layer));
    }
    Outcome::Done
}

/// A Water Bodies node that reads `height`, or the node of `height` itself when it is one.
fn water_node(g: &GraphDoc, height: &PortRef) -> Option<NodeId> {
    let is_water = |n: NodeId| {
        g.nodes
            .get(&n)
            .is_some_and(|d| d.type_id == WATER_BODIES_TYPE)
    };
    if is_water(height.node) {
        return Some(height.node);
    }
    g.edges
        .iter()
        .filter(|e| e.from == *height && e.to.port == "height")
        .map(|e| e.to.node)
        .find(|n| is_water(*n))
}

fn is_output_writing(g: &GraphDoc, node: NodeId, port: &str) -> bool {
    g.nodes
        .get(&node)
        .is_some_and(|n| n.type_id == OUTPUT_TYPE && writes(n, port))
}

/// Every node that `start` depends on, `start` included.
fn upstream(g: &GraphDoc, start: NodeId) -> BTreeSet<NodeId> {
    let mut seen = BTreeSet::from([start]);
    let mut todo = vec![start];
    while let Some(n) = todo.pop() {
        for e in g.edges.iter().filter(|e| e.to.node == n) {
            if seen.insert(e.from.node) {
                todo.push(e.from.node);
            }
        }
    }
    seen
}

/// Builds the transaction while keeping a copy of the graph and the frames up to date.
struct Builder {
    graph: GraphDoc,
    frames: Vec<FrameDoc>,
    edits: Vec<Edit>,
    /// Nodes added for the style that are not recipe nodes (Water Bodies, an Output).
    added: Vec<NodeId>,
    /// Nodes left in the frame of an earlier style (its Water Bodies, its Output): they go
    /// into the new style's frame.
    carried: Vec<NodeId>,
}

impl Builder {
    fn new(project: &Project) -> Self {
        Self {
            graph: project.graph.clone(),
            frames: frames_of(&project.settings),
            edits: Vec::new(),
            added: Vec::new(),
            carried: Vec::new(),
        }
    }

    /// Remove the frames of earlier styles ("Map style: <kind>") and keep their other nodes
    /// for the new style's frame.
    fn take_style_frames(&mut self) {
        let titles: Vec<String> = MapStyleKind::ALL.iter().map(|k| k.frame_title()).collect();
        let (old, keep): (Vec<FrameDoc>, Vec<FrameDoc>) = std::mem::take(&mut self.frames)
            .into_iter()
            .partition(|f| titles.contains(&f.title));
        self.frames = keep;
        self.carried = old.into_iter().flat_map(|f| f.nodes).collect();
    }

    fn remove(&mut self, node: NodeId) {
        if self.graph.remove_node(node).is_some() {
            self.edits.push(Edit::RemoveNode { id: node });
            for f in &mut self.frames {
                f.nodes.retain(|n| *n != node);
            }
        }
    }

    fn add_node(&mut self, node: NodeDoc) -> NodeId {
        let id = NodeId(self.graph.next_id);
        let _ = self.graph.insert_node(id, node.clone());
        self.edits.push(Edit::AddNode { id, node });
        id
    }

    fn connect(&mut self, from: PortRef, to: PortRef) -> Result<(), String> {
        self.connect_slot(from, to, 0)
    }

    fn connect_slot(&mut self, from: PortRef, to: PortRef, slot: u32) -> Result<(), String> {
        let e = Edge { from, to, slot };
        self.graph.connect(e.clone()).map_err(|e| e.to_string())?;
        self.edits.push(Edit::Connect(e));
        Ok(())
    }

    fn disconnect(&mut self, e: &Edge) {
        if self.graph.disconnect(e) {
            self.edits.push(Edit::Disconnect(e.clone()));
        }
    }

    /// The top-left of the style's frame: below every node of the graph, at its left edge.
    fn free_origin(&self) -> [f32; 2] {
        let positions = self.graph.nodes.values().map(|n| n.pos);
        let (min_x, max_y) = positions.fold((f32::INFINITY, f32::NEG_INFINITY), |(x, y), p| {
            (x.min(p[0]), y.max(p[1]))
        });
        if min_x.is_finite() {
            [min_x, max_y + FRAME_GAP_ROWS * ROW_STEP_Y]
        } else {
            [0.0, 0.0]
        }
    }

    /// A Water Bodies node on a branch from `height` at `origin` (its height output is not
    /// wired: the height Output keeps the chain's height). Its other inputs get the same wires as
    /// for a node that the user adds: the lava of a Lava Flow in the chain.
    fn add_water(
        &mut self,
        height: &PortRef,
        origin: [f32; 2],
        reg: &Registry,
    ) -> Result<NodeId, String> {
        let mut node = NodeDoc::new(WATER_BODIES_TYPE);
        node.pos = origin;
        node.note = Some("The sea, lakes and rivers for the map colours.".into());
        let id = self.add_node(node);
        self.connect(height.clone(), PortRef::new(id, "height"))?;
        let wires = Wiring::new(&self.graph, reg).extra_wires(id, &[]);
        // a style reads the outputs of the water, not its Masks
        for wire in wires.into_iter().filter(|w| w.to.port != "masks") {
            self.connect(wire.from, wire.to)?;
        }
        self.added.push(id);
        Ok(id)
    }

    /// Add the recipe's nodes at `origin` with their wires; returns their ids in order.
    fn add_chain(&mut self, chain: &StyleChain, origin: [f32; 2]) -> Vec<NodeId> {
        let ids: Vec<NodeId> = chain
            .nodes
            .iter()
            .cloned()
            .map(|mut n| {
                n.pos = [origin[0] + n.pos[0], origin[1] + n.pos[1]];
                self.add_node(n)
            })
            .collect();
        for w in &chain.wires {
            let from = match &w.from {
                StyleFrom::Node(i, out) => PortRef::new(ids[*i], out),
                StyleFrom::Port(p) => p.clone(),
            };
            // check() saw every port, so only a taken input can refuse; the first wire wins
            let _ = self.connect_slot(from, PortRef::new(ids[w.to], w.input), w.slot);
        }
        ids
    }

    /// Wire `last.out` into the colour Output (added when missing). The colour nodes that fed
    /// it before go into the frame [`EARLIER_FRAME`]; returns the Output and those nodes.
    fn wire_colour_output(
        &mut self,
        last: NodeId,
        out: &'static str,
        height: &PortRef,
    ) -> Result<(NodeId, Vec<NodeId>), String> {
        let output = match colour_output(&self.graph) {
            Some(o) => o,
            None => self.add_colour_output(last),
        };
        let old: Vec<Edge> = self
            .graph
            .edges
            .iter()
            .filter(|e| e.to.node == output && e.to.port == "color")
            .cloned()
            .collect();
        let mut kept = BTreeSet::new();
        let height_side = upstream(&self.graph, height.node);
        for e in old {
            self.disconnect(&e);
            kept.extend(upstream(&self.graph, e.from.node).difference(&height_side));
        }
        let water = water_node(&self.graph, height);
        kept.retain(|n| Some(*n) != water && !self.added.contains(n));
        let kept: Vec<NodeId> = kept.into_iter().collect();
        self.frame_earlier(&kept);
        self.connect(PortRef::new(last, out), PortRef::new(output, "color"))?;
        Ok((output, kept))
    }

    fn add_colour_output(&mut self, last: NodeId) -> NodeId {
        let pos = self.graph.nodes[&last].pos;
        let node = output_node("color", COLOUR_OUTPUT_NAME, [pos[0] + NODE_STEP_X, pos[1]]);
        let id = self.add_node(node);
        match self.frames.iter_mut().find(|f| f.title == OUTPUTS_FRAME) {
            Some(f) => f.nodes.push(id),
            None => self.added.push(id),
        }
        id
    }

    fn frame_earlier(&mut self, kept: &[NodeId]) {
        if kept.is_empty() {
            return;
        }
        for f in &mut self.frames {
            f.nodes.retain(|n| !kept.contains(n));
        }
        self.carried.retain(|n| !kept.contains(n));
        match self.frames.iter_mut().find(|f| f.title == EARLIER_FRAME) {
            Some(f) => f.nodes.extend_from_slice(kept),
            None => self.push_frame(EARLIER_FRAME.to_string(), kept.to_vec()),
        }
    }

    /// The style's frame: the recipe's nodes and the nodes added for it.
    fn frame_style(&mut self, kind: MapStyleKind, ids: &[NodeId], colour_out: NodeId) {
        let mut nodes = self.carried.clone();
        for n in &self.added {
            if !nodes.contains(n) {
                nodes.push(*n);
            }
        }
        nodes.extend_from_slice(ids);
        let in_frame = |f: &FrameDoc| f.nodes.contains(&colour_out);
        if !self.frames.iter().any(in_frame) && !nodes.contains(&colour_out) {
            nodes.push(colour_out);
        }
        self.push_frame(kind.frame_title(), nodes);
    }

    fn push_frame(&mut self, title: String, nodes: Vec<NodeId>) {
        let id = self.frames.iter().map(|f| f.id + 1).max().unwrap_or(1);
        self.frames.push(FrameDoc {
            id,
            title,
            rect: [0.0; 4],
            nodes,
        });
    }

    /// The transaction: the graph edits, the frames (empty ones dropped, all fitted again) and
    /// the record.
    fn finish(mut self, record: &MapStyleRecord) -> Transaction {
        let mut tx = Transaction::new(UNDO_LABEL);
        tx.edits.append(&mut self.edits);
        self.frames.retain(|f| !f.nodes.is_empty());
        for f in &mut self.frames {
            f.rect = frame_rect(&self.graph, &f.nodes);
        }
        tx.push(Edit::SetSetting {
            key: FRAMES_SETTING.to_string(),
            value: serde_json::to_value(&self.frames).ok(),
        });
        tx.push(Edit::SetSetting {
            key: MAP_STYLE_SETTING.to_string(),
            value: serde_json::to_value(record).ok(),
        });
        tx
    }
}

#[cfg(test)]
mod tests;
