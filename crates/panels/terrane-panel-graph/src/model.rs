//! Ports and card geometry of the graph canvas (plan 4 "Graph"; workspace layout section 4):
//! which ports a node shows, their data kind, colour and shape, and where a card and its ports
//! sit in canvas units.
//!
//! A card, top to bottom: the header (category bar, title, status), the preview picture when the
//! card has one, the port rows (an input left and an output right on each row), the folded row
//! "+3 inputs, +2 outputs" when some ports are folded away, and the footer (category, time).
//! A folded card shows only its wired ports, its required inputs and its first output; the
//! folded row opens the rest ([`Layout`], [`Geometry`]).
//!
//! Canvas units are pixels at 100 % zoom; `NodeDoc::pos` is the top-left corner of a card.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use terrane_core::data::{Connect, PortKind};
use terrane_core::graph::{Edge, GraphDoc, NodeDoc, NodeId, PortRef, links};
use terrane_core::params::{ParamKind, ParamValue};
use terrane_core::registry::Registry;
use terrane_core::spec::{NodeSpec, framework::FX_MASK};
use terrane_ui_kit::tokens::{Category, DataKind, Tokens};

use crate::card_preview::PreviewModes;
use crate::note;

/// Width of a node card.
pub const CARD_W: f32 = 168.0;
/// Height of the card header (category bar, title and status).
pub const HEADER_H: f32 = 24.0;
/// Height of one port row.
pub const ROW_H: f32 = 18.0;
/// Padding above and below the port rows.
pub const PAD: f32 = 4.0;
/// Height of the footer at the bottom of a card (category, time).
pub const INFO_H: f32 = 18.0;
/// Size of the preview picture under the header.
pub const PREVIEW_W: f32 = 156.0;
pub const PREVIEW_H: f32 = 92.0;
/// Inset of the preview picture from the card edges.
pub const PREVIEW_INSET: f32 = 6.0;
/// Snap step of dragged nodes: the 16 px dot grid.
pub const SNAP: f32 = 16.0;

/// Which side of a card a port is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    /// An input (left edge).
    In,
    /// An output (right edge).
    Out,
}

/// The shape of a port marker: colour is never the only signal (plan 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortShape {
    /// Height, mask, colour fields.
    Circle,
    /// Scalar fields: a ring.
    Ring,
    /// Vector fields: a triangle.
    Triangle,
    /// Paths: a diamond.
    Diamond,
    /// Points: a square.
    Square,
    /// Mask sets: a double ring.
    DoubleRing,
}

/// One port of a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortInfo {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: PortKind,
    pub side: Side,
    pub required: bool,
    pub variadic: bool,
    /// A framework port (`fx.mask` of a maskable node).
    pub framework: bool,
}

/// The inputs a card shows: the spec's inputs (without the hidden input of a Receive node,
/// HL14), then `fx.mask` for a maskable node.
pub fn inputs(spec: &NodeSpec) -> Vec<PortInfo> {
    let mut v: Vec<PortInfo> = spec
        .inputs
        .iter()
        .filter(|i| !links::is_hidden_input(spec.type_id, i.id))
        .map(|i| PortInfo {
            id: i.id,
            label: i.label,
            kind: i.kind,
            side: Side::In,
            required: i.required,
            variadic: i.variadic,
            framework: false,
        })
        .collect();
    if spec.maskable {
        v.push(PortInfo {
            id: FX_MASK,
            label: "Mask",
            kind: PortKind::Mask,
            side: Side::In,
            required: false,
            variadic: false,
            framework: true,
        });
    }
    v
}

/// The outputs a card shows.
pub fn outputs(spec: &NodeSpec) -> Vec<PortInfo> {
    spec.outputs
        .iter()
        .map(|o| PortInfo {
            id: o.id,
            label: o.label,
            kind: o.kind,
            side: Side::Out,
            required: false,
            variadic: false,
            framework: false,
        })
        .collect()
}

/// The ports of one side.
pub fn ports(spec: &NodeSpec, side: Side) -> Vec<PortInfo> {
    match side {
        Side::In => inputs(spec),
        Side::Out => outputs(spec),
    }
}

/// A port by side and id, with its row index.
pub fn port(spec: &NodeSpec, side: Side, id: &str) -> Option<(usize, PortInfo)> {
    ports(spec, side)
        .into_iter()
        .enumerate()
        .find(|(_, p)| p.id == id)
}

/// The colour family of a port kind (plan 4 data-kind colours).
pub fn data_kind(kind: PortKind) -> DataKind {
    match kind {
        PortKind::Height | PortKind::Scalar | PortKind::Vector2 => DataKind::Height,
        PortKind::Mask | PortKind::Masks => DataKind::Mask,
        PortKind::Color => DataKind::Color,
        PortKind::Path => DataKind::Path,
        PortKind::Points => DataKind::Points,
    }
}

/// The marker shape of a port kind.
pub fn shape(kind: PortKind) -> PortShape {
    match kind {
        PortKind::Height | PortKind::Mask | PortKind::Color => PortShape::Circle,
        PortKind::Scalar => PortShape::Ring,
        PortKind::Vector2 => PortShape::Triangle,
        PortKind::Path => PortShape::Diamond,
        PortKind::Points => PortShape::Square,
        PortKind::Masks => PortShape::DoubleRing,
    }
}

/// The word of a port kind (tooltips, labels, messages).
pub fn kind_word(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Height => "Height",
        PortKind::Mask => "Mask",
        PortKind::Scalar => "Scalar",
        PortKind::Vector2 => "Vector",
        PortKind::Color => "Color",
        PortKind::Path => "Path",
        PortKind::Points => "Points",
        PortKind::Masks => "Mask set",
    }
}

/// The colour of a port kind in the current token set.
pub fn kind_color(t: &Tokens, kind: PortKind) -> egui::Color32 {
    t.kind_color(data_kind(kind))
}

/// True if an output of `from` may be wired to an input of `to` without a Convert node.
pub fn direct(from: PortKind, to: PortKind) -> bool {
    from.connect_to(to) != Connect::NeedsConvert
}

/// The category of a spec's category string (pack categories; `None` for others such as the
/// trial pack's `trial`).
pub fn category(cat: &str) -> Option<Category> {
    // case-insensitive: packs write "Weather", "Compose", ...
    Some(match cat.trim().to_ascii_lowercase().as_str() {
        "landform" => Category::Landform,
        "erosion" => Category::Erosion,
        "water" => Category::Water,
        "snow" | "sand" | "aeolian" | "ice" | "weather" | "snow_sand" => Category::SnowSand,
        "rock" => Category::Rock,
        "route" | "path" => Category::RoutePath,
        "color" | "colour" => Category::Color,
        "life" => Category::Life,
        "mask" => Category::Mask,
        "output" => Category::Output,
        _ => return None,
    })
}

/// The colour of the 3 px category bar of a card.
pub fn category_color(t: &Tokens, cat: &str) -> egui::Color32 {
    match category(cat) {
        Some(c) => t.category_color(c),
        None => t.text_secondary,
    }
}

/// What a card shows beyond its spec and its wires.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Show {
    /// The card has a preview picture.
    pub preview: bool,
    /// The folded row is open: every port shows.
    pub open: bool,
}

/// A shown port and its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub port: PortInfo,
    pub row: usize,
}

/// The folded row of a card: how many ports it holds, and whether it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fold {
    pub inputs: usize,
    pub outputs: usize,
    pub open: bool,
}

impl Fold {
    /// The words of the row: "+3 inputs, +2 outputs" (one side only when the other has none).
    pub fn label(&self) -> String {
        let part = |n: usize, one: &str, many: &str| match n {
            0 => None,
            1 => Some(format!("+1 {one}")),
            n => Some(format!("+{n} {many}")),
        };
        [
            part(self.inputs, "input", "inputs"),
            part(self.outputs, "output", "outputs"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
    }
}

/// The geometry of one card relative to its top-left corner: size, picture, port rows, folded
/// row and footer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub size: [f32; 2],
    pub preview: bool,
    /// The shown ports of both sides with their rows.
    pub ports: Vec<Placed>,
    /// Number of port rows (at least one).
    pub rows: usize,
    /// The folded row, when the card has ports that a folded card does not show.
    pub fold: Option<Fold>,
}

/// The layout of a card: `keep` says which ports a folded card shows.
pub fn layout(spec: Option<&NodeSpec>, show: Show, keep: impl Fn(&PortInfo) -> bool) -> Layout {
    let mut placed = Vec::new();
    let mut hidden = [0usize; 2];
    let mut rows = 0;
    if let Some(spec) = spec {
        for (k, side) in [Side::In, Side::Out].into_iter().enumerate() {
            // the shown ports first; an open card adds the others below them, so no port
            // moves when a card opens (a wire held over a card opens it)
            let mut row = 0;
            let mut rest = Vec::new();
            for p in ports(spec, side) {
                if keep(&p) {
                    placed.push(Placed { port: p, row });
                    row += 1;
                } else {
                    hidden[k] += 1;
                    if show.open {
                        rest.push(p);
                    }
                }
            }
            for p in rest {
                placed.push(Placed { port: p, row });
                row += 1;
            }
            rows = rows.max(row);
        }
    }
    let rows = rows.max(1);
    let fold = (hidden != [0, 0]).then_some(Fold {
        inputs: hidden[0],
        outputs: hidden[1],
        open: show.open,
    });
    let preview_h = if show.preview { PREVIEW_H } else { 0.0 };
    let fold_h = if fold.is_some() { ROW_H } else { 0.0 };
    let h = HEADER_H + preview_h + PAD + ROW_H * rows as f32 + fold_h + PAD + INFO_H;
    Layout {
        size: [CARD_W, h],
        preview: show.preview,
        ports: placed,
        rows,
        fold,
    }
}

impl Layout {
    /// The card rectangle `[x0, y0, x1, y1]` at `pos`.
    pub fn rect(&self, pos: [f32; 2]) -> [f32; 4] {
        [pos[0], pos[1], pos[0] + self.size[0], pos[1] + self.size[1]]
    }

    /// Top of the first port row, from the top of the card.
    pub fn rows_top(&self) -> f32 {
        HEADER_H + if self.preview { PREVIEW_H } else { 0.0 } + PAD
    }

    /// Centre of port row `row` on `side` of the card at `pos`.
    pub fn row_pos(&self, pos: [f32; 2], side: Side, row: usize) -> [f32; 2] {
        let x = match side {
            Side::In => pos[0],
            Side::Out => pos[0] + self.size[0],
        };
        [x, pos[1] + self.rows_top() + ROW_H * (row as f32 + 0.5)]
    }

    /// The shown port `id` of `side`.
    pub fn placed(&self, side: Side, id: &str) -> Option<&Placed> {
        self.ports
            .iter()
            .find(|p| p.port.side == side && p.port.id == id)
    }

    /// Where port `id` of `side` is on the card at `pos`: its row, or the folded row for a port
    /// folded away (a wire to it ends there). `None` when the spec has no such port.
    pub fn port_pos(
        &self,
        spec: &NodeSpec,
        pos: [f32; 2],
        side: Side,
        id: &str,
    ) -> Option<[f32; 2]> {
        if let Some(p) = self.placed(side, id) {
            return Some(self.row_pos(pos, side, p.row));
        }
        port(spec, side, id)?;
        Some(self.row_pos(pos, side, self.rows))
    }

    /// The folded row `[x0, y0, x1, y1]` of the card at `pos`.
    pub fn fold_rect(&self, pos: [f32; 2]) -> Option<[f32; 4]> {
        self.fold?;
        let y = pos[1] + self.rows_top() + ROW_H * self.rows as f32;
        Some([pos[0], y, pos[0] + self.size[0], y + ROW_H])
    }

    /// The preview picture `[x0, y0, x1, y1]` of the card at `pos`, under the header.
    pub fn preview_rect(&self, pos: [f32; 2]) -> Option<[f32; 4]> {
        self.preview.then(|| {
            let x = pos[0] + PREVIEW_INSET;
            let y = pos[1] + HEADER_H;
            [x, y, x + PREVIEW_W, y + PREVIEW_H]
        })
    }

    /// Top of the footer of the card at `pos`.
    pub fn footer_top(&self, pos: [f32; 2]) -> f32 {
        pos[1] + self.size[1] - INFO_H
    }
}

/// The ports a folded card shows: wired ports (`wired`), required inputs and the first output.
pub fn kept(spec: &NodeSpec, p: &PortInfo, wired: bool) -> bool {
    wired
        || (p.side == Side::In && p.required)
        || (p.side == Side::Out && spec.outputs.first().is_some_and(|o| o.id == p.id))
}

/// The tallest a card of `spec` can be (every port shown): a cheap bound for culling.
pub fn max_height(spec: Option<&NodeSpec>, preview: bool) -> f32 {
    let rows = spec.map_or(1, |s| {
        let ins = s.inputs.len() + usize::from(s.maskable);
        ins.max(s.outputs.len()).max(1)
    });
    let preview_h = if preview { PREVIEW_H } else { 0.0 };
    HEADER_H + preview_h + PAD + ROW_H * (rows + 1) as f32 + PAD + INFO_H
}

/// The size of a new card of a spec (no wires, folded), with a preview when `preview`.
pub fn new_card_size(spec: Option<&NodeSpec>, preview: bool) -> [f32; 2] {
    let show = Show {
        preview,
        open: false,
    };
    layout(spec, show, |p| spec.is_some_and(|s| kept(s, p, false))).size
}

/// The card geometry of a graph: each card's layout from its spec, its wires, its preview and
/// whether its folded row is open.
pub struct Geometry<'a> {
    g: &'a GraphDoc,
    reg: &'a Registry,
    previews: &'a PreviewModes,
    /// The ports with a wire; made when the first layout asks for it.
    wired: OnceCell<HashSet<(NodeId, Side, &'a str)>>,
    open: Option<&'a BTreeSet<NodeId>>,
    hover: Option<NodeId>,
    wanted: Vec<(NodeId, Side, &'a str)>,
    /// The layouts computed so far (a frame asks for each card's layout many times: wires,
    /// hits, painting).
    cache: RefCell<Layouts>,
}

/// The layouts of cards.
pub type Layouts = HashMap<NodeId, Rc<Layout>>;

impl<'a> Geometry<'a> {
    /// Every card folded.
    pub fn new(g: &'a GraphDoc, reg: &'a Registry, previews: &'a PreviewModes) -> Self {
        Self {
            g,
            reg,
            previews,
            wired: OnceCell::new(),
            open: None,
            hover: None,
            wanted: Vec::new(),
            cache: RefCell::default(),
        }
    }

    /// The cards in `open` and the card `hover` (a wire held over it) show every port.
    pub fn with_open(mut self, open: &'a BTreeSet<NodeId>, hover: Option<NodeId>) -> Self {
        self.open = Some(open);
        self.hover = hover;
        self.cache.get_mut().clear();
        self
    }

    /// Folded cards still show these ports (`in:<id>` or `out:<id>`, the tutorial's ports).
    pub fn with_wanted(mut self, wanted: &'a [(NodeId, String)]) -> Self {
        self.wanted = wanted
            .iter()
            .filter_map(|(n, p)| {
                let (side, id) = p.split_once(':')?;
                let side = match side {
                    "in" => Side::In,
                    "out" => Side::Out,
                    _ => return None,
                };
                Some((*n, side, id))
            })
            .collect();
        self.cache.get_mut().clear();
        self
    }

    /// Take these layouts as those of this graph. They must come from a geometry with the same
    /// node types, wires, previews, open cards and ports shown.
    pub fn with_layouts(mut self, layouts: Layouts) -> Self {
        *self.cache.get_mut() = layouts;
        self
    }

    /// The layouts computed so far.
    pub fn into_layouts(self) -> Layouts {
        self.cache.into_inner()
    }

    pub fn graph(&self) -> &'a GraphDoc {
        self.g
    }

    /// Whether port `port` of `side` of node `id` has a wire.
    pub fn wired(&self, id: NodeId, side: Side, port: &str) -> bool {
        let wired = self.wired.get_or_init(|| {
            let ends = |e: &'a Edge| {
                [
                    (e.from.node, Side::Out, e.from.port.as_str()),
                    (e.to.node, Side::In, e.to.port.as_str()),
                ]
            };
            self.g.edges.iter().flat_map(ends).collect()
        });
        wired.contains(&(id, side, port))
    }

    /// Whether the folded row of node `id` is open.
    pub fn is_open(&self, id: NodeId) -> bool {
        self.hover == Some(id) || self.open.is_some_and(|o| o.contains(&id))
    }

    /// The layout of node `id` of spec `spec`; `open` overrides the open state.
    pub fn layout_as(&self, id: NodeId, spec: Option<&NodeSpec>, open: bool) -> Layout {
        let show = Show {
            preview: self.previews.get(id).is_some(),
            open,
        };
        layout(spec, show, |p| {
            spec.is_some_and(|s| kept(s, p, self.wired(id, p.side, p.id)))
                || self.wanted.contains(&(id, p.side, p.id))
        })
    }

    /// The layout of node `id` of spec `spec` (the spec of the node's type).
    pub fn layout(&self, id: NodeId, spec: Option<&NodeSpec>) -> Layout {
        (*self.shared(id, spec)).clone()
    }

    /// [`Self::layout`], shared with the cache.
    pub fn shared(&self, id: NodeId, spec: Option<&NodeSpec>) -> Rc<Layout> {
        if let Some(l) = self.cache.borrow().get(&id) {
            return l.clone();
        }
        let l = Rc::new(self.layout_as(id, spec, self.is_open(id)));
        self.cache.borrow_mut().insert(id, l.clone());
        l
    }

    /// The layout of node `id` of the graph.
    pub fn layout_of(&self, id: NodeId) -> Option<Layout> {
        let n = self.g.nodes.get(&id)?;
        Some(self.layout(id, self.reg.spec(&n.type_id)))
    }

    /// The card rectangle of node `n` (id `id`).
    pub fn card_rect(&self, id: NodeId, n: &NodeDoc) -> [f32; 4] {
        self.shared(id, self.reg.spec(&n.type_id)).rect(n.pos)
    }

    /// The card rectangle of node `id` of the graph.
    pub fn rect_of(&self, id: NodeId) -> Option<[f32; 4]> {
        let n = self.g.nodes.get(&id)?;
        Some(self.card_rect(id, n))
    }

    /// The place that card `id` takes: its rectangle and, when the node has a note, the note line
    /// under it.
    pub fn block_of(&self, id: NodeId) -> Option<[f32; 4]> {
        let n = self.g.nodes.get(&id)?;
        let mut r = self.card_rect(id, n);
        if n.note.is_some() {
            r[3] += note::LINE_H;
        }
        Some(r)
    }

    /// The canvas position of a port (`side` says whether `p.port` is an input or an output).
    pub fn port_pos(&self, p: &PortRef, side: Side) -> Option<[f32; 2]> {
        let n = self.g.nodes.get(&p.node)?;
        let spec = self.reg.spec(&n.type_id)?;
        self.shared(p.node, Some(spec))
            .port_pos(spec, n.pos, side, &p.port)
    }
}

/// The main choice of a node, shown after its title ("Landform · Range"): the option label of
/// the spec's first parameter when that is a menu that always shows.
pub fn main_choice(spec: &NodeSpec, node: &NodeDoc) -> Option<&'static str> {
    let first = spec.params.first()?;
    let ParamKind::Enum { options, default } = first.kind else {
        return None;
    };
    if first.visible_when.is_some() {
        return None;
    }
    let id = match node.params.get(first.id) {
        Some(ParamValue::Enum(v)) => v.as_str(),
        _ => default,
    };
    options.iter().find(|(o, _)| *o == id).map(|(_, l)| *l)
}

/// Snap a canvas position to the dot grid.
pub fn snap(p: [f32; 2]) -> [f32; 2] {
    [(p[0] / SNAP).round() * SNAP, (p[1] / SNAP).round() * SNAP]
}

/// True if two rectangles `[x0, y0, x1, y1]` overlap.
pub fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] && b[0] < a[2] && a[1] < b[3] && b[1] < a[3]
}

/// The bounding rectangle of rectangles; `None` for none.
pub fn bounds(rects: impl IntoIterator<Item = [f32; 4]>) -> Option<[f32; 4]> {
    rects.into_iter().fold(None, |acc, r| {
        Some(match acc {
            None => r,
            Some(a) => [
                a[0].min(r[0]),
                a[1].min(r[1]),
                a[2].max(r[2]),
                a[3].max(r[3]),
            ],
        })
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_height_bound_is_never_below_a_layout() {
        for open in [false, true] {
            for preview in [false, true] {
                let l = layout(Some(&WIDE), Show { preview, open }, |_| false);
                assert!(l.size[1] <= max_height(Some(&WIDE), preview));
            }
        }
    }

    use super::*;
    use terrane_core::spec::{InputSpec, OutputSpec};

    static SPEC: NodeSpec = NodeSpec {
        inputs: &[
            InputSpec::new("a", "A", PortKind::Height),
            InputSpec::new("b", "B", PortKind::Color),
        ],
        outputs: &[OutputSpec::new("out", "Out", PortKind::Height)],
        maskable: true,
        ..NodeSpec::new("t.n", "N", "erosion")
    };

    #[test]
    fn a_maskable_node_shows_the_framework_mask_last() {
        let i = inputs(&SPEC);
        assert_eq!(i.len(), 3);
        assert_eq!(i[2].id, FX_MASK);
        assert!(i[2].framework && !i[2].required);
        assert_eq!(outputs(&SPEC).len(), 1);
        assert_eq!(port(&SPEC, Side::In, "b").map(|p| p.0), Some(1));
        assert!(port(&SPEC, Side::Out, "a").is_none());
        assert_eq!(ports(&SPEC, Side::Out)[0].side, Side::Out);
    }

    static WIDE: NodeSpec = NodeSpec {
        inputs: &[
            InputSpec::new("a", "A", PortKind::Height).optional(),
            InputSpec::new("b", "B", PortKind::Height),
            InputSpec::new("c", "C", PortKind::Mask).optional(),
        ],
        outputs: &[
            OutputSpec::new("h", "Height", PortKind::Height),
            OutputSpec::new("m", "Mask", PortKind::Mask),
            OutputSpec::new("f", "Flow", PortKind::Scalar),
        ],
        ..NodeSpec::new("t.wide", "Wide", "erosion")
    };

    fn keep_unwired(spec: &'static NodeSpec) -> impl Fn(&PortInfo) -> bool {
        move |p| kept(spec, p, false)
    }

    #[test]
    fn a_folded_card_shows_required_and_first_ports_and_counts_the_rest() {
        let l = layout(Some(&WIDE), Show::default(), keep_unwired(&WIDE));
        let shown: Vec<(Side, &str, usize)> = l
            .ports
            .iter()
            .map(|p| (p.port.side, p.port.id, p.row))
            .collect();
        // the required input B and the first output share the first row
        assert_eq!(shown, vec![(Side::In, "b", 0), (Side::Out, "h", 0)]);
        assert_eq!(l.rows, 1);
        let fold = l.fold.expect("a folded row");
        assert_eq!((fold.inputs, fold.outputs, fold.open), (2, 2, false));
        assert_eq!(fold.label(), "+2 inputs, +2 outputs");
        assert_eq!(
            l.size,
            [CARD_W, HEADER_H + PAD + ROW_H * 2.0 + PAD + INFO_H],
            "one port row and the folded row"
        );
        // a wired port shows on the folded card too
        let wired = layout(Some(&WIDE), Show::default(), |p| {
            kept(&WIDE, p, p.id == "f" || p.id == "c")
        });
        assert_eq!(wired.rows, 2);
        assert_eq!(wired.placed(Side::Out, "f").map(|p| p.row), Some(1));
        assert_eq!(wired.placed(Side::In, "c").map(|p| p.row), Some(1));
        assert_eq!(
            wired.fold.map(|f| f.label()),
            Some("+1 input, +1 output".into())
        );
    }

    #[test]
    fn an_open_card_keeps_its_shown_ports_and_adds_the_others_below() {
        let open = Show {
            preview: false,
            open: true,
        };
        let folded = layout(Some(&WIDE), Show::default(), keep_unwired(&WIDE));
        let l = layout(Some(&WIDE), open, keep_unwired(&WIDE));
        assert_eq!(l.ports.len(), 6);
        assert_eq!(l.rows, 3);
        for p in &folded.ports {
            assert_eq!(
                l.placed(p.port.side, p.port.id).map(|q| q.row),
                Some(p.row),
                "{} stays on its row",
                p.port.id
            );
        }
        // then the others in spec order: a, c on the left, m, f on the right
        assert_eq!(l.placed(Side::In, "a").map(|p| p.row), Some(1));
        assert_eq!(l.placed(Side::In, "c").map(|p| p.row), Some(2));
        assert_eq!(l.placed(Side::Out, "f").map(|p| p.row), Some(2));
        assert!(
            l.fold.is_some_and(|f| f.open),
            "the row stays to fold it again"
        );
        // a card without hidden ports has no folded row
        let all = layout(Some(&SPEC), Show::default(), |_| true);
        assert_eq!(all.fold, None);
        assert_eq!(all.rows, 3);
        assert_eq!(
            Fold {
                inputs: 0,
                outputs: 3,
                open: false
            }
            .label(),
            "+3 outputs"
        );
    }

    #[test]
    fn the_preview_sits_under_the_header_and_the_ports_below_it() {
        let pos = [10.0, 20.0];
        let plain = layout(Some(&WIDE), Show::default(), keep_unwired(&WIDE));
        let show = Show {
            preview: true,
            open: false,
        };
        let l = layout(Some(&WIDE), show, keep_unwired(&WIDE));
        assert_eq!(l.size[1] - plain.size[1], PREVIEW_H);
        let pic = l.preview_rect(pos).expect("a picture");
        assert_eq!(
            pic,
            [
                16.0,
                20.0 + HEADER_H,
                16.0 + PREVIEW_W,
                20.0 + HEADER_H + PREVIEW_H
            ]
        );
        assert_eq!(pic[2] - pic[0], 156.0);
        assert_eq!(pic[3] - pic[1], 92.0);
        assert!(pic[0] - pos[0] == PREVIEW_INSET && pos[0] + CARD_W - pic[2] == PREVIEW_INSET);
        let first = l.row_pos(pos, Side::In, 0);
        assert!(first[1] - ROW_H / 2.0 >= pic[3], "rows below the picture");
        let fold = l.fold_rect(pos).expect("folded row");
        assert!(fold[1] >= first[1] + ROW_H / 2.0);
        assert_eq!(l.footer_top(pos), fold[3] + PAD);
        assert_eq!(l.rect(pos)[3], l.footer_top(pos) + INFO_H);
        assert_eq!(plain.preview_rect(pos), None);
        // a folded port has its wire end on the folded row; an unknown one has none
        let c = l.port_pos(&WIDE, pos, Side::In, "c").expect("folded port");
        assert_eq!(c[1], (fold[1] + fold[3]) / 2.0);
        assert_eq!(c[0], pos[0]);
        assert_eq!(
            l.port_pos(&WIDE, pos, Side::Out, "h"),
            Some(l.row_pos(pos, Side::Out, 0))
        );
        assert_eq!(l.port_pos(&WIDE, pos, Side::In, "zz"), None);
        assert_eq!(l.row_pos(pos, Side::Out, 0)[0], pos[0] + CARD_W);
    }

    #[test]
    fn geometry_follows_wires_previews_open_cards_and_the_wanted_port() {
        use terrane_core::graph::Edge;
        let mut reg = Registry::new();
        reg.add(crate::test_nodes::T(&WIDE));
        let mut g = GraphDoc::default();
        let a = g.add_node(NodeDoc::new("t.wide"));
        let b = g.add_node(NodeDoc::new("t.wide"));
        g.connect(Edge {
            from: PortRef::new(a, "m"),
            to: PortRef::new(b, "c"),
            slot: 0,
        })
        .unwrap();
        let none = PreviewModes::default();
        let geo = Geometry::new(&g, &reg, &none);
        assert!(geo.wired(a, Side::Out, "m") && geo.wired(b, Side::In, "c"));
        assert!(!geo.wired(a, Side::In, "c"));
        let la = geo.layout_of(a).unwrap();
        assert_eq!(la.placed(Side::Out, "m").map(|p| p.row), Some(1));
        let lb = geo.layout_of(b).unwrap();
        assert_eq!(lb.placed(Side::In, "c").map(|p| p.row), Some(1));
        let wire_end = geo.port_pos(&PortRef::new(b, "c"), Side::In).unwrap();
        assert_eq!(wire_end, lb.row_pos(g.nodes[&b].pos, Side::In, 1));
        // open cards and the card under a held wire show every port
        let open = BTreeSet::from([a]);
        let geo = Geometry::new(&g, &reg, &none).with_open(&open, Some(b));
        assert!(geo.is_open(a) && geo.is_open(b));
        assert_eq!(geo.layout_of(a).unwrap().ports.len(), 6);
        // the tutorial's port shows on a folded card
        let want = [(a, "in:a".to_string())];
        let geo = Geometry::new(&g, &reg, &none).with_wanted(&want);
        assert!(geo.layout_of(a).unwrap().placed(Side::In, "a").is_some());
        assert!(geo.layout_of(b).unwrap().placed(Side::In, "a").is_none());
        // a preview makes the card taller
        let modes = none.with(&[a], Some(crate::card_preview::PreviewMode::Grey));
        let geo = Geometry::new(&g, &reg, &modes);
        let r = geo.rect_of(a).unwrap();
        assert_eq!(r[3] - r[1], la.size[1] + PREVIEW_H);
        assert_eq!(
            new_card_size(Some(&WIDE), true)[1],
            la.size[1] - ROW_H + PREVIEW_H
        );
    }

    #[test]
    fn the_main_choice_is_the_first_menu_parameter() {
        use terrane_core::params::ParamSpec;
        static MENU: NodeSpec = NodeSpec {
            params: &[ParamSpec::new(
                "op",
                "Operation",
                ParamKind::Enum {
                    options: &[("add", "Add"), ("max", "Max")],
                    default: "add",
                },
            )],
            ..NodeSpec::new("t.menu", "Field Math", "basic")
        };
        let mut n = NodeDoc::new("t.menu");
        assert_eq!(main_choice(&MENU, &n), Some("Add"));
        n.params.set("op", ParamValue::Enum("max".into()));
        assert_eq!(main_choice(&MENU, &n), Some("Max"));
        assert_eq!(main_choice(&SPEC, &n), None, "no parameters");
    }

    #[test]
    fn kinds_have_a_colour_family_a_shape_and_a_word() {
        let t = Tokens::dark();
        assert_eq!(data_kind(PortKind::Masks), DataKind::Mask);
        assert_eq!(kind_color(&t, PortKind::Mask), t.kind_color(DataKind::Mask));
        assert_eq!(shape(PortKind::Path), PortShape::Diamond);
        assert_eq!(shape(PortKind::Points), PortShape::Square);
        assert_eq!(shape(PortKind::Scalar), PortShape::Ring);
        assert_eq!(shape(PortKind::Vector2), PortShape::Triangle);
        assert_eq!(shape(PortKind::Masks), PortShape::DoubleRing);
        assert_eq!(shape(PortKind::Height), PortShape::Circle);
        assert_eq!(kind_word(PortKind::Color), "Color");
        assert!(direct(PortKind::Mask, PortKind::Scalar));
        assert!(!direct(PortKind::Mask, PortKind::Color));
    }

    #[test]
    fn categories_map_to_tokens_and_unknown_ones_are_neutral() {
        let t = Tokens::dark();
        assert_eq!(category("erosion"), Some(Category::Erosion));
        assert_eq!(category("trial"), None);
        // the packs' category strings are not all lower case (weather writes "Weather")
        assert_eq!(category("Weather"), Some(Category::SnowSand));
        assert_eq!(category(" Water "), Some(Category::Water));
        assert_eq!(category_color(&t, "trial"), t.text_secondary);
        assert_eq!(
            category_color(&t, "landform"),
            t.category_color(Category::Landform)
        );
    }

    /// The planner of missing nodes keeps this much place for a new card.
    #[test]
    fn the_planner_knows_the_height_of_a_card() {
        for spec in [None, Some(&WIDE)] {
            assert_eq!(
                terrane_app_core::wiring::card_height(spec),
                max_height(spec, true)
            );
        }
    }

    #[test]
    fn snapping_bounds_and_overlap() {
        assert_eq!(snap([7.0, 9.0]), [0.0, 16.0]);
        assert_eq!(snap([-9.0, 24.0]), [-16.0, 32.0]);
        assert!(overlaps([0.0, 0.0, 10.0, 10.0], [5.0, 5.0, 20.0, 20.0]));
        assert!(!overlaps([0.0, 0.0, 10.0, 10.0], [10.0, 0.0, 20.0, 10.0]));
        assert_eq!(bounds([]), None);
        assert_eq!(
            bounds([[0.0, 0.0, 1.0, 1.0], [-1.0, 2.0, 0.5, 3.0]]),
            Some([-1.0, 0.0, 1.0, 3.0])
        );
    }
}
