//! Refine: one-click nodes that adjust an imported surface (M4 guide design, part B). The
//! inspector shows a chip per [`RefineKind`] on an Import node; a click inserts the node, ready
//! wired, as one undo step ([`plan`]).
//!
//! The height kinds always end up in one order, whatever order the user clicks:
//! Import -> Blur -> Surface Style -> Hydraulic Erosion -> Thermal Erosion -> height Output.
//! Blur first removes file noise and quantisation steps before erosion turns them into fake
//! gullies; rock detail before erosion gives the water lines to follow; Hydraulic before Thermal
//! is the Imported Heightmap template's order (water cuts steep banks, thermal settling then
//! brings them to a stable slope). Palette Map is a branch: its Value comes from the end of the
//! chain, its Flow from Hydraulic Erosion, its Color goes to the colour Output.

use std::collections::{BTreeMap, BTreeSet};

use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef};
use terrane_core::params::{ParamKind, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

use crate::edits::{Edit, FrameDoc, Transaction};
use crate::import::{
    DEFAULT_PIXEL_M, OUTPUT_TYPE, PALETTE_MAP_TYPE, output_node, palette_map_node, writes,
};

/// The document setting of the graph frames (the graph panel's `frames::SETTING`).
pub const FRAMES_SETTING: &str = "graph.frames";
/// Horizontal step between the columns of a chain, in canvas units (the templates' spacing).
pub const NODE_STEP_X: f32 = 304.0;
/// Vertical step between the rows of a column (the templates' colour row).
pub const ROW_STEP_Y: f32 = 196.0;
/// Width of a node card on the canvas.
pub const CARD_W: f32 = 184.0;
/// Height of a typical node card (the Output card of the templates).
pub const CARD_H: f32 = 156.0;
/// Space between a frame and the cards inside it.
const FRAME_MARGIN: f32 = 24.0;
/// Height of a frame's title bar.
const FRAME_TITLE_H: f32 = 28.0;
/// Smallest Blur radius a chip sets, in metres (the node's soft minimum).
const MIN_BLUR_RADIUS_M: f64 = 10.0;
/// Blur radius of a chip in pixels of the imported file: enough to remove 8-bit steps.
const BLUR_RADIUS_PX: f64 = 1.5;

/// A node the Refine section adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RefineKind {
    Blur,
    SurfaceStyle,
    HydraulicErosion,
    ThermalErosion,
    PaletteMap,
}

impl RefineKind {
    /// The chips in the order the inspector shows them.
    pub const ALL: [RefineKind; 5] = [
        RefineKind::Blur,
        RefineKind::SurfaceStyle,
        RefineKind::HydraulicErosion,
        RefineKind::ThermalErosion,
        RefineKind::PaletteMap,
    ];

    /// The node type the chip adds.
    pub const fn type_id(self) -> &'static str {
        match self {
            RefineKind::Blur => "basic.blur",
            RefineKind::SurfaceStyle => "surface.surface_style",
            RefineKind::HydraulicErosion => "erosion.hydraulic_erosion",
            RefineKind::ThermalErosion => "erosion.thermal_erosion",
            RefineKind::PaletteMap => PALETTE_MAP_TYPE,
        }
    }

    /// Stable id for scripts (`inspector.refine {kind}`, the probe).
    pub const fn id(self) -> &'static str {
        match self {
            RefineKind::Blur => "blur",
            RefineKind::SurfaceStyle => "surface_style",
            RefineKind::HydraulicErosion => "hydraulic_erosion",
            RefineKind::ThermalErosion => "thermal_erosion",
            RefineKind::PaletteMap => "palette_map",
        }
    }

    /// The chip's hover text: why to add it.
    pub const fn hover(self) -> &'static str {
        match self {
            RefineKind::Blur => "Smooths noise and small steps in the file.",
            RefineKind::SurfaceStyle => "Adds rock detail: layers, joints and wear.",
            RefineKind::HydraulicErosion => "Cuts valleys and leaves fans where water runs.",
            RefineKind::ThermalErosion => "Lets loose rock slide until slopes are stable.",
            RefineKind::PaletteMap => "Colours the terrain from height, slope and water flow.",
        }
    }

    /// The kind with this id.
    pub fn parse(id: &str) -> Option<RefineKind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Place in the height chain; `None` for the colour branch.
    fn rank(self) -> Option<u8> {
        match self {
            RefineKind::Blur => Some(1),
            RefineKind::SurfaceStyle => Some(2),
            RefineKind::HydraulicErosion => Some(3),
            RefineKind::ThermalErosion => Some(4),
            RefineKind::PaletteMap => None,
        }
    }

    fn of_type(type_id: &str) -> Option<RefineKind> {
        Self::ALL.into_iter().find(|k| k.type_id() == type_id)
    }

    /// The values the chip sets on the new node.
    fn values(self, ctx: RefineCtx) -> Vec<(&'static str, Raw)> {
        match self {
            RefineKind::Blur => {
                let px = ctx.pixel_m.unwrap_or(DEFAULT_PIXEL_M);
                vec![(
                    "radius",
                    Raw::Num((BLUR_RADIUS_PX * px).max(MIN_BLUR_RADIUS_M)),
                )]
            }
            RefineKind::SurfaceStyle => vec![
                ("style", Raw::Choice("weathered")),
                ("scale", Raw::Num(40.0)),
                ("age", Raw::Num(0.3)),
            ],
            // the Imported Heightmap template's values
            RefineKind::HydraulicErosion => {
                vec![("iterations", Raw::Num(30.0)), ("seed", Raw::Num(6.0))]
            }
            RefineKind::ThermalErosion => vec![("iterations", Raw::Num(40.0))],
            RefineKind::PaletteMap => Vec::new(),
        }
    }
}

/// What the planner knows about the document beyond the graph.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RefineCtx {
    /// Metres per pixel of the imported file (sets the Blur radius).
    pub pixel_m: Option<f64>,
}

/// What a chip click does.
#[derive(Debug)]
pub enum RefinePlan {
    /// Insert the node (one undo step); `node` is its id once applied.
    Insert { tx: Transaction, node: NodeId },
    /// The chain has this kind already: select it, no edit.
    Existing(NodeId),
}

/// The height chain of an Import node: the node itself, then each node that takes the height
/// of the one before through its main input, while there is exactly one such node and it is
/// not an Output.
pub fn chain(g: &GraphDoc, reg: &Registry, import: NodeId) -> Vec<NodeId> {
    let mut chain = vec![import];
    let mut cur = import;
    while let Some(out) = spec_of(g, reg, cur).and_then(height_out) {
        let mut next: Vec<NodeId> = g
            .edges
            .iter()
            .filter(|e| e.from.node == cur && e.from.port == out)
            .filter(|e| is_chain_input(g, reg, &e.to))
            .map(|e| e.to.node)
            .collect();
        next.dedup();
        match next.as_slice() {
            [n] if !chain.contains(n) => {
                chain.push(*n);
                cur = *n;
            }
            _ => break,
        }
    }
    chain
}

/// The node of `kind` the chain of `import` has already (Palette Map: one fed by the chain).
pub fn existing(g: &GraphDoc, reg: &Registry, import: NodeId, kind: RefineKind) -> Option<NodeId> {
    let stages = chain(g, reg, import);
    if kind == RefineKind::PaletteMap {
        return palette_fed_by(g, &stages);
    }
    stages
        .into_iter()
        .find(|n| g.nodes.get(n).is_some_and(|d| d.type_id == kind.type_id()))
}

/// Plan a chip click on the Import node `import`.
pub fn plan(
    g: &GraphDoc,
    reg: &Registry,
    import: NodeId,
    kind: RefineKind,
    ctx: RefineCtx,
    frames: &[FrameDoc],
) -> Result<RefinePlan, String> {
    if !g.nodes.contains_key(&import) {
        return Err("The Import node is not in the document.".into());
    }
    if let Some(n) = existing(g, reg, import, kind) {
        return Ok(RefinePlan::Existing(n));
    }
    let spec = reg
        .spec(kind.type_id())
        .ok_or_else(|| format!("{}: the node is not installed.", kind.id()))?;
    let stages = chain(g, reg, import);
    let mut p = Planner::new(g, format!("Add {}", spec.label));
    p.frames = frames.to_vec();
    let node = match kind.rank() {
        Some(rank) => insert_in_chain(&mut p, reg, &stages, spec, kind, rank, ctx)?,
        None => insert_palette_map(&mut p, reg, &stages)?,
    };
    Ok(RefinePlan::Insert {
        tx: p.finish(),
        node,
    })
}

/// Insert a height kind after the last chain node whose rank is not higher.
fn insert_in_chain(
    p: &mut Planner,
    reg: &Registry,
    stages: &[NodeId],
    spec: &'static NodeSpec,
    kind: RefineKind,
    rank: u8,
    ctx: RefineCtx,
) -> Result<NodeId, String> {
    let import = stages[0];
    let ranks = chain_ranks(&p.graph, stages);
    let at = ranks.iter().rposition(|r| *r <= rank).unwrap_or(0);
    let anchor = stages[at];
    let next = stages.get(at + 1).copied();
    let a_out = spec_of(&p.graph, reg, anchor)
        .and_then(height_out)
        .ok_or("The node before has no height output.")?;
    let (new_in, new_out) = match (height_in(spec), height_out(spec)) {
        (Some(i), Some(o)) => (i, o),
        _ => return Err(format!("{} has no height input and output.", spec.label)),
    };
    let anchor_pos = p.graph.nodes[&anchor].pos;
    p.make_room_after(anchor);
    let mut node = NodeDoc::fresh(spec);
    for (k, v) in typed_values(spec, &kind.values(ctx)).iter() {
        node.params.set(k, v.clone());
    }
    node.pos = [anchor_pos[0] + NODE_STEP_X, anchor_pos[1]];
    let new = p.add_node(node);
    // the wires the new node takes over: to the next chain node, a height Output, a colour value
    let moved: Vec<Edge> = p
        .graph
        .edges
        .iter()
        .filter(|e| e.from.node == anchor && e.from.port == a_out)
        .filter(|e| {
            Some(e.to.node) == next.filter(|_| is_chain_input(&p.graph, reg, &e.to))
                || is_height_output_input(&p.graph, &e.to)
                || is_colour_value(&p.graph, &e.to)
        })
        .cloned()
        .collect();
    for e in moved {
        p.disconnect(&e);
        p.connect_slot(new, new_out, &e.to, e.slot);
    }
    p.connect(anchor, a_out, new, new_in);
    if kind == RefineKind::HydraulicErosion {
        let stages = chain(&p.graph, reg, import);
        if let Some(pm) = palette_fed_by(&p.graph, &stages)
            && !has_input(&p.graph, pm, "flow")
        {
            p.connect(new, "flow", pm, "flow");
        }
    }
    let end = if next.is_none() {
        new
    } else {
        *stages.last().unwrap_or(&new)
    };
    ensure_height_output(p, reg, end);
    p.join_frame(
        new,
        &[
            (anchor, "Import", "Refine"),
            (anchor, crate::generate::GENERATE_FRAME, "Refine"),
            (anchor, "Refine", "Refine"),
        ],
    );
    Ok(new)
}

/// Insert a Palette Map fed by the end of the chain (Flow from a Hydraulic Erosion in it), its
/// Color to a free colour Output or a new one.
fn insert_palette_map(
    p: &mut Planner,
    reg: &Registry,
    stages: &[NodeId],
) -> Result<NodeId, String> {
    let end = *stages.last().ok_or("The chain is empty.")?;
    let end_out = spec_of(&p.graph, reg, end)
        .and_then(height_out)
        .ok_or("The last node has no height output.")?;
    let end_pos = p.graph.nodes[&end].pos;
    p.make_room_after(end);
    let mut node = palette_map_node();
    node.pos = [end_pos[0] + NODE_STEP_X, end_pos[1] + ROW_STEP_Y];
    let pm = p.add_node(node);
    p.connect(end, end_out, pm, "value");
    if let Some(h) = stages.iter().copied().find(|n| {
        p.graph.nodes.get(n).map(|d| d.type_id.as_str())
            == Some(RefineKind::HydraulicErosion.type_id())
    }) {
        p.connect(h, "flow", pm, "flow");
    }
    let colour_out = free_output(&p.graph, "color");
    let out = match colour_out {
        Some(o) => o,
        None => {
            let pos = p.graph.nodes[&pm].pos;
            let o = p.add_node(output_node(
                "color",
                "colour",
                [pos[0] + NODE_STEP_X, pos[1]],
            ));
            p.join_frame(o, &[(o, "", "Outputs")]);
            o
        }
    };
    p.connect(pm, "color", out, "color");
    p.join_frame(pm, &[(pm, "", "Colour")]);
    Ok(pm)
}

/// Add a height Output behind `end` when nothing writes its height.
fn ensure_height_output(p: &mut Planner, reg: &Registry, end: NodeId) {
    let Some(out) = spec_of(&p.graph, reg, end).and_then(height_out) else {
        return;
    };
    let written = p.graph.edges.iter().any(|e| {
        e.from.node == end && e.from.port == out && is_height_output_input(&p.graph, &e.to)
    });
    if written {
        return;
    }
    let pos = p.graph.nodes[&end].pos;
    let o = p.add_node(output_node(
        "height",
        "height",
        [pos[0] + NODE_STEP_X, pos[1]],
    ));
    p.connect(end, out, o, "height");
    p.join_frame(o, &[(o, "", "Outputs")]);
}

/// The rank of each chain node: its kind's rank, else the rank of the node before (user nodes
/// keep their place); the Import node is 0.
fn chain_ranks(g: &GraphDoc, chain: &[NodeId]) -> Vec<u8> {
    let mut last = 0;
    chain
        .iter()
        .map(|n| {
            if let Some(r) = g
                .nodes
                .get(n)
                .and_then(|d| RefineKind::of_type(&d.type_id))
                .and_then(RefineKind::rank)
            {
                last = r;
            }
            last
        })
        .collect()
}

/// A Palette Map whose Value comes from a node of `chain`.
fn palette_fed_by(g: &GraphDoc, chain: &[NodeId]) -> Option<NodeId> {
    g.edges
        .iter()
        .filter(|e| chain.contains(&e.from.node) && e.to.port == "value")
        .map(|e| e.to.node)
        .find(|n| {
            g.nodes
                .get(n)
                .is_some_and(|d| d.type_id == PALETTE_MAP_TYPE)
        })
}

fn has_input(g: &GraphDoc, node: NodeId, port: &str) -> bool {
    g.edges
        .iter()
        .any(|e| e.to.node == node && e.to.port == port)
}

/// The first Output that writes `port` with nothing wired into that input.
fn free_output(g: &GraphDoc, port: &str) -> Option<NodeId> {
    g.nodes
        .iter()
        .filter(|(_, n)| n.type_id == OUTPUT_TYPE && writes(n, port))
        .map(|(id, _)| *id)
        .find(|id| !has_input(g, *id, port))
}

fn spec_of(g: &GraphDoc, reg: &Registry, n: NodeId) -> Option<&'static NodeSpec> {
    reg.spec(&g.nodes.get(&n)?.type_id)
}

/// The main height output of a node: its primary pair's output when that is a height, else its
/// first height output.
fn height_out(spec: &'static NodeSpec) -> Option<&'static str> {
    let kind_of = |id: &str| spec.outputs.iter().find(|o| o.id == id).map(|o| o.kind);
    spec.primary
        .map(|(_, o)| o)
        .filter(|o| kind_of(o) == Some(PortKind::Height))
        .or_else(|| {
            spec.outputs
                .iter()
                .find(|o| o.kind == PortKind::Height)
                .map(|o| o.id)
        })
}

/// The main height input of a node (as [`height_out`]).
fn height_in(spec: &'static NodeSpec) -> Option<&'static str> {
    let kind_of = |id: &str| spec.inputs.iter().find(|i| i.id == id).map(|i| i.kind);
    spec.primary
        .map(|(i, _)| i)
        .filter(|i| kind_of(i) == Some(PortKind::Height))
        .or_else(|| {
            spec.inputs
                .iter()
                .find(|i| i.kind == PortKind::Height)
                .map(|i| i.id)
        })
}

fn is_output_spec(spec: &NodeSpec) -> bool {
    spec.category == "output"
}

/// True when `to` is the main height input of a node that passes a height on (not an Output).
fn is_chain_input(g: &GraphDoc, reg: &Registry, to: &PortRef) -> bool {
    spec_of(g, reg, to.node).is_some_and(|s| {
        !is_output_spec(s) && height_in(s) == Some(to.port.as_str()) && height_out(s).is_some()
    })
}

fn is_height_output_input(g: &GraphDoc, to: &PortRef) -> bool {
    to.port == "height"
        && g.nodes
            .get(&to.node)
            .is_some_and(|n| n.type_id == OUTPUT_TYPE && writes(n, "height"))
}

fn is_colour_value(g: &GraphDoc, to: &PortRef) -> bool {
    to.port == "value"
        && g.nodes
            .get(&to.node)
            .is_some_and(|n| n.type_id == PALETTE_MAP_TYPE)
}

/// A chip value before it is typed by the parameter's kind.
#[derive(Clone, Copy, Debug)]
enum Raw {
    Num(f64),
    Choice(&'static str),
}

/// The chip values as parameters of `spec` (values of unknown or mismatched ids are skipped).
fn typed_values(spec: &NodeSpec, values: &[(&'static str, Raw)]) -> terrane_core::params::Params {
    let mut out = terrane_core::params::Params::new();
    for (id, raw) in values {
        let Some(p) = spec.params.iter().find(|p| p.id == *id) else {
            continue;
        };
        let v = match (&p.kind, raw) {
            (ParamKind::Float { .. }, Raw::Num(x)) => ParamValue::Float(*x),
            (ParamKind::Int { .. }, Raw::Num(x)) => ParamValue::Int(x.round() as i64),
            (ParamKind::Seed, Raw::Num(x)) => ParamValue::Seed(x.max(0.0) as u64),
            (ParamKind::Enum { .. }, Raw::Choice(c)) => ParamValue::Enum((*c).to_string()),
            _ => continue,
        };
        out.set(*id, v);
    }
    out
}

/// Builds one transaction while keeping a copy of the graph up to date, so later steps of a
/// plan see the earlier ones.
#[derive(Debug)]
pub(crate) struct Planner {
    pub(crate) graph: GraphDoc,
    label: String,
    edits: Vec<Edit>,
    moves: BTreeMap<NodeId, [f32; 2]>,
    frames: Vec<FrameDoc>,
    frames_changed: bool,
}

impl Planner {
    pub(crate) fn new(g: &GraphDoc, label: String) -> Self {
        Self {
            graph: g.clone(),
            label,
            edits: Vec::new(),
            moves: BTreeMap::new(),
            frames: Vec::new(),
            frames_changed: false,
        }
    }

    pub(crate) fn add_node(&mut self, node: NodeDoc) -> NodeId {
        let id = NodeId(self.graph.next_id);
        let _ = self.graph.insert_node(id, node.clone());
        self.edits.push(Edit::AddNode { id, node });
        id
    }

    pub(crate) fn connect(&mut self, from: NodeId, out: &str, to: NodeId, input: &str) {
        self.connect_slot(from, out, &PortRef::new(to, input), 0);
    }

    fn connect_slot(&mut self, from: NodeId, out: &str, to: &PortRef, slot: u32) {
        let e = Edge {
            from: PortRef::new(from, out),
            to: to.clone(),
            slot,
        };
        if self.graph.connect(e.clone()).is_ok() {
            self.edits.push(Edit::Connect(e));
        }
    }

    fn disconnect(&mut self, e: &Edge) {
        if self.graph.disconnect(e) {
            self.edits.push(Edit::Disconnect(e.clone()));
        }
    }

    /// Move every node downstream of `anchor` that stands right of it one column further, so
    /// a node can go in after `anchor`.
    fn make_room_after(&mut self, anchor: NodeId) {
        let x0 = self.graph.nodes[&anchor].pos[0];
        for n in downstream(&self.graph, anchor) {
            if let Some(d) = self.graph.nodes.get_mut(&n)
                && d.pos[0] > x0
            {
                d.pos[0] += NODE_STEP_X;
                self.moves.insert(n, d.pos);
            }
        }
    }

    /// Put `node` in a frame: the first rule `(of, frame title, join title)` whose node `of` is
    /// in a frame titled `frame title` (empty: any or none) names the frame to join; it is made
    /// when absent, next to the frame of `of`.
    fn join_frame(&mut self, node: NodeId, rules: &[(NodeId, &str, &str)]) {
        if self.frames.is_empty() {
            return;
        }
        for (of, title, join) in rules {
            let frame_of = self.frames.iter().find(|f| f.nodes.contains(of));
            let matches = title.is_empty() || frame_of.is_some_and(|f| f.title == *title);
            if !matches {
                continue;
            }
            match self.frames.iter_mut().find(|f| f.title == *join) {
                Some(f) => f.nodes.push(node),
                None if title.is_empty() => return,
                None => {
                    let id = self.frames.iter().map(|f| f.id + 1).max().unwrap_or(1);
                    self.frames.push(FrameDoc {
                        id,
                        title: (*join).to_string(),
                        rect: [0.0; 4],
                        nodes: vec![node],
                    });
                }
            }
            self.frames_changed = true;
            return;
        }
    }

    /// The transaction: the moves first, then the graph edits, then the frames fitted again
    /// around the nodes that moved or joined.
    pub(crate) fn finish(mut self) -> Transaction {
        let mut tx = Transaction::new(self.label);
        let touched: BTreeSet<NodeId> = self
            .moves
            .keys()
            .copied()
            .chain(self.edits.iter().filter_map(|e| match e {
                Edit::AddNode { id, .. } => Some(*id),
                _ => None,
            }))
            .collect();
        if !self.moves.is_empty() {
            tx.push(Edit::MoveNodes(self.moves.into_iter().collect()));
        }
        tx.edits.append(&mut self.edits);
        let mut refit = self.frames_changed;
        for f in &mut self.frames {
            if f.nodes.iter().any(|n| touched.contains(n)) {
                f.rect = frame_rect(&self.graph, &f.nodes);
                refit = true;
            }
        }
        if refit && let Ok(v) = serde_json::to_value(&self.frames) {
            tx.push(Edit::SetSetting {
                key: FRAMES_SETTING.to_string(),
                value: Some(v),
            });
        }
        tx
    }
}

/// Every node that depends on `start` (not `start` itself).
fn downstream(g: &GraphDoc, start: NodeId) -> BTreeSet<NodeId> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![start];
    while let Some(n) = todo.pop() {
        for e in g.edges.iter().filter(|e| e.from.node == n) {
            if seen.insert(e.to.node) {
                todo.push(e.to.node);
            }
        }
    }
    seen.remove(&start);
    seen
}

/// A frame rectangle around the cards of `nodes` (margin and title bar as the graph panel's).
pub fn frame_rect(g: &GraphDoc, nodes: &[NodeId]) -> [f32; 4] {
    let pos: Vec<[f32; 2]> = nodes
        .iter()
        .filter_map(|n| g.nodes.get(n).map(|d| d.pos))
        .collect();
    if pos.is_empty() {
        return [0.0; 4];
    }
    let min_x = pos.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min);
    let min_y = pos.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min);
    let max_x = pos.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max);
    let max_y = pos.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
    [
        min_x - FRAME_MARGIN,
        min_y - FRAME_MARGIN - FRAME_TITLE_H,
        max_x + CARD_W + FRAME_MARGIN,
        max_y + CARD_H + FRAME_MARGIN,
    ]
}

/// The frames of a document's settings (a damaged setting reads as none).
pub fn frames_of(settings: &serde_json::Map<String, serde_json::Value>) -> Vec<FrameDoc> {
    settings
        .get(FRAMES_SETTING)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::{FileFacts, FileKind, StarterIds, starter};
    use crate::state::document::Document;
    use std::path::Path;

    fn registry() -> Registry {
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        r
    }

    fn starter_doc(reg: &Registry) -> (Document, StarterIds) {
        let facts = FileFacts {
            kind: FileKind::Image,
            size_px: [512, 512],
            bits: Some(16),
            float_range_m: None,
            sidecar: None,
        };
        let (p, ids) = starter(Path::new("/maps/h.png"), &facts, reg);
        (Document::from_project(p, None), ids)
    }

    /// Click a chip and apply its plan; returns the new node.
    fn click(doc: &mut Document, reg: &Registry, import: NodeId, kind: RefineKind) -> NodeId {
        let frames = frames_of(&doc.project.settings);
        match plan(
            &doc.project.graph,
            reg,
            import,
            kind,
            RefineCtx::default(),
            &frames,
        )
        .unwrap()
        {
            RefinePlan::Insert { tx, node } => {
                assert_eq!(
                    tx.label,
                    format!("Add {}", reg.spec(kind.type_id()).unwrap().label)
                );
                tx.apply(doc).unwrap();
                node
            }
            RefinePlan::Existing(n) => panic!("{kind:?} exists already as {n:?}"),
        }
    }

    fn chain_types(doc: &Document, reg: &Registry, import: NodeId) -> Vec<String> {
        chain(&doc.project.graph, reg, import)
            .iter()
            .map(|n| doc.project.graph.nodes[n].type_id.clone())
            .collect()
    }

    /// The node wired into `port` of `node`.
    fn source(doc: &Document, node: NodeId, port: &str) -> Option<NodeId> {
        doc.project
            .graph
            .edges
            .iter()
            .find(|e| e.to.node == node && e.to.port == port)
            .map(|e| e.from.node)
    }

    #[test]
    fn every_order_of_the_four_height_kinds_gives_the_same_chain() {
        let reg = registry();
        let kinds = [
            RefineKind::Blur,
            RefineKind::SurfaceStyle,
            RefineKind::HydraulicErosion,
            RefineKind::ThermalErosion,
        ];
        let expected: Vec<String> = std::iter::once("import.import".to_string())
            .chain(kinds.iter().map(|k| k.type_id().to_string()))
            .collect();
        let mut orders = 0;
        for a in 0..4 {
            for b in 0..4 {
                for c in 0..4 {
                    for d in 0..4 {
                        let set: BTreeSet<_> = [a, b, c, d].into_iter().collect();
                        if set.len() != 4 {
                            continue;
                        }
                        orders += 1;
                        let (mut doc, ids) = starter_doc(&reg);
                        for i in [a, b, c, d] {
                            click(&mut doc, &reg, ids.import, kinds[i]);
                        }
                        assert_eq!(
                            chain_types(&doc, &reg, ids.import),
                            expected,
                            "{a}{b}{c}{d}"
                        );
                        let end = *chain(&doc.project.graph, &reg, ids.import).last().unwrap();
                        assert_eq!(source(&doc, ids.height_out, "height"), Some(end));
                        let pm = ids.palette_map.unwrap();
                        assert_eq!(source(&doc, pm, "value"), Some(end));
                        let hydro = chain(&doc.project.graph, &reg, ids.import)[3];
                        assert_eq!(source(&doc, pm, "flow"), Some(hydro), "flow from Hydraulic");
                        assert_eq!(doc.project.graph.nodes.len(), 8, "no extra Output");
                        assert!(doc.project.graph.check(&reg).is_empty());
                    }
                }
            }
        }
        assert_eq!(orders, 24);
    }

    #[test]
    fn a_chip_is_one_undo_step_and_already_there_selects() {
        let reg = registry();
        let (mut doc, ids) = starter_doc(&reg);
        let before = doc.project.clone();
        let frames = frames_of(&doc.project.settings);
        let RefinePlan::Insert { tx, node } = plan(
            &doc.project.graph,
            &reg,
            ids.import,
            RefineKind::Blur,
            RefineCtx {
                pixel_m: Some(20.0),
            },
            &frames,
        )
        .unwrap() else {
            panic!("insert expected");
        };
        assert_eq!(tx.label, "Add Blur");
        let inverse = tx.apply(&mut doc).unwrap();
        assert_eq!(
            doc.project.graph.nodes[&node].params.get("radius"),
            Some(&ParamValue::Float(30.0)),
            "1.5 pixels of 20 m"
        );
        // the Blur joined a new Refine frame; the colour and outputs moved right
        let titles: Vec<String> = frames_of(&doc.project.settings)
            .into_iter()
            .map(|f| f.title)
            .collect();
        assert!(titles.contains(&"Refine".to_string()), "{titles:?}");
        assert!(
            doc.project.graph.nodes[&ids.height_out].pos[0]
                > before.graph.nodes[&ids.height_out].pos[0]
        );
        crate::edits::apply_all(&inverse, &mut doc).unwrap();
        assert_eq!(doc.project.graph.nodes, before.graph.nodes);
        let edges = |g: &GraphDoc| g.edges.iter().cloned().collect::<BTreeSet<Edge>>();
        assert_eq!(edges(&doc.project.graph), edges(&before.graph));
        assert_eq!(doc.project.settings, before.settings);
        // the starter has its Palette Map: the chip says "Added" and selects it
        let frames = frames_of(&doc.project.settings);
        match plan(
            &doc.project.graph,
            &reg,
            ids.import,
            RefineKind::PaletteMap,
            RefineCtx::default(),
            &frames,
        )
        .unwrap()
        {
            RefinePlan::Existing(n) => assert_eq!(Some(n), ids.palette_map),
            RefinePlan::Insert { .. } => panic!("the Palette Map is there"),
        }
    }

    #[test]
    fn a_user_node_keeps_its_place_and_a_fork_ends_the_chain() {
        let reg = registry();
        let (mut doc, ids) = starter_doc(&reg);
        let thermal = click(&mut doc, &reg, ids.import, RefineKind::ThermalErosion);
        // the user puts their own Blur between the Import and the Thermal Erosion
        let g = &mut doc.project.graph;
        let user = g.add_node(NodeDoc::new("basic.blur"));
        g.nodes.get_mut(&user).unwrap().label = Some("mine".into());
        let e = g
            .edges
            .iter()
            .find(|e| e.to.node == thermal)
            .unwrap()
            .clone();
        g.disconnect(&e);
        g.connect(Edge {
            from: e.from.clone(),
            to: PortRef::new(user, "height"),
            slot: 0,
        })
        .unwrap();
        g.connect(Edge {
            from: PortRef::new(user, "height"),
            to: e.to.clone(),
            slot: 0,
        })
        .unwrap();
        // the user's Blur counts as the Blur stage: the chip says it is there
        let frames = frames_of(&doc.project.settings);
        assert!(matches!(
            plan(&doc.project.graph, &reg, ids.import, RefineKind::Blur, RefineCtx::default(), &frames).unwrap(),
            RefinePlan::Existing(n) if n == user
        ));
        let hydro = click(&mut doc, &reg, ids.import, RefineKind::HydraulicErosion);
        assert_eq!(source(&doc, hydro, "height"), Some(user));
        assert_eq!(source(&doc, thermal, "height"), Some(hydro));
        // a fork after the Import ends the chain there
        let g = &mut doc.project.graph;
        let other = g.add_node(NodeDoc::new("basic.blur"));
        g.connect(Edge {
            from: PortRef::new(ids.import, "height"),
            to: PortRef::new(other, "height"),
            slot: 0,
        })
        .unwrap();
        assert_eq!(
            chain(&doc.project.graph, &reg, ids.import),
            vec![ids.import]
        );
    }

    #[test]
    fn palette_map_takes_the_chain_end_and_the_flow_and_gets_an_output() {
        let reg = registry();
        let mut doc = Document::new("T");
        let g = &mut doc.project.graph;
        let import = g.add_node(NodeDoc::new("import.import"));
        let hydro = click(&mut doc, &reg, import, RefineKind::HydraulicErosion);
        // no height Output behind the chain: the click made one
        let outs: Vec<NodeId> = doc
            .project
            .graph
            .nodes
            .iter()
            .filter(|(_, n)| n.type_id == OUTPUT_TYPE)
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(outs.len(), 1);
        assert_eq!(source(&doc, outs[0], "height"), Some(hydro));
        let pm = click(&mut doc, &reg, import, RefineKind::PaletteMap);
        assert_eq!(source(&doc, pm, "value"), Some(hydro));
        assert_eq!(source(&doc, pm, "flow"), Some(hydro));
        let colour = doc
            .project
            .graph
            .edges
            .iter()
            .find(|e| e.from.node == pm && e.from.port == "color")
            .map(|e| e.to.node)
            .unwrap();
        assert!(writes(&doc.project.graph.nodes[&colour], "color"));
        // Thermal after: the colour value moves to it, the flow stays on Hydraulic
        let thermal = click(&mut doc, &reg, import, RefineKind::ThermalErosion);
        assert_eq!(source(&doc, pm, "value"), Some(thermal));
        assert_eq!(source(&doc, pm, "flow"), Some(hydro));
        assert!(doc.project.graph.check(&reg).is_empty());
        assert_eq!(
            RefineKind::parse("thermal_erosion"),
            Some(RefineKind::ThermalErosion)
        );
        assert_eq!(RefineKind::parse("smooth"), None);
    }
}
