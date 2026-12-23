//! Ports and card geometry of the graph canvas (plan 4 "Graph"): which ports a node shows, their
//! data kind, colour and shape, and where a card and its ports sit in canvas units.
//!
//! Canvas units are pixels at 100 % zoom; `NodeDoc::pos` is the top-left corner of a card.

use terrane_core::data::{Connect, PortKind};
use terrane_core::graph::{NodeDoc, links};
use terrane_core::spec::{NodeSpec, framework::FX_MASK};
use terrane_ui_kit::tokens::{Category, DataKind, Tokens};

/// Width of a node card.
pub const CARD_W: f32 = 184.0;
/// Height of the card header (title and status word).
pub const HEADER_H: f32 = 26.0;
/// Height of one port row.
pub const ROW_H: f32 = 20.0;
/// Padding above and below the port rows.
pub const PAD: f32 = 6.0;
/// Height of the info line at the bottom of a card (category, time).
pub const INFO_H: f32 = 18.0;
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

/// Number of port rows of a card (at least one).
pub fn rows(spec: Option<&NodeSpec>) -> usize {
    spec.map_or(1, |s| inputs(s).len().max(s.outputs.len()).max(1))
}

/// Size of a card in canvas units.
pub fn card_size(spec: Option<&NodeSpec>) -> [f32; 2] {
    [
        CARD_W,
        HEADER_H + PAD * 2.0 + ROW_H * rows(spec) as f32 + INFO_H,
    ]
}

/// The card rectangle `[x0, y0, x1, y1]` of a node.
pub fn card_rect(node: &NodeDoc, spec: Option<&NodeSpec>) -> [f32; 4] {
    let [w, h] = card_size(spec);
    let [x, y] = node.pos;
    [x, y, x + w, y + h]
}

/// Centre of port row `index` on `side` of a card at `pos`.
pub fn port_pos(pos: [f32; 2], side: Side, index: usize) -> [f32; 2] {
    let x = match side {
        Side::In => pos[0],
        Side::Out => pos[0] + CARD_W,
    };
    [x, pos[1] + HEADER_H + PAD + ROW_H * (index as f32 + 0.5)]
}

/// The position of a named port of a node, if the node's spec has it.
pub fn named_port_pos(node: &NodeDoc, spec: &NodeSpec, side: Side, id: &str) -> Option<[f32; 2]> {
    port(spec, side, id).map(|(i, _)| port_pos(node.pos, side, i))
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

    #[test]
    fn geometry_follows_the_rows() {
        assert_eq!(rows(Some(&SPEC)), 3);
        assert_eq!(rows(None), 1);
        let [w, h] = card_size(Some(&SPEC));
        assert_eq!(w, CARD_W);
        assert_eq!(h, HEADER_H + 2.0 * PAD + 3.0 * ROW_H + INFO_H);
        let mut n = NodeDoc::new("t.n");
        n.pos = [10.0, 20.0];
        assert_eq!(card_rect(&n, Some(&SPEC)), [10.0, 20.0, 10.0 + w, 20.0 + h]);
        let p = port_pos(n.pos, Side::Out, 0);
        assert_eq!(p, [10.0 + CARD_W, 20.0 + HEADER_H + PAD + ROW_H / 2.0]);
        assert_eq!(
            named_port_pos(&n, &SPEC, Side::In, "b").map(|p| p[0]),
            Some(10.0)
        );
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
