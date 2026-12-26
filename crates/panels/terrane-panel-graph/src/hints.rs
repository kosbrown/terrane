//! Graph hints (Guide 2 design part C): help to build a terrain from an empty graph.
//!
//! - The **Start here** card on an empty graph: add a first node, or start the lesson.
//! - The **port tooltip**: the port, its kind of data and, with hints on, "Connect to:" or
//!   "Connect from:" with the common chains of [`Chains`].
//! - The **Add next** chips under a selected node whose first output has no wire: a click adds
//!   the next node of a common chain and its wire in one undo step.
//! - The quick-add list of a dropped wire shows the common chains first.
//!
//! Help > Graph hints (pref `ui.graph_hints`) turns the hints off; the tooltip then keeps only
//! its first line. The texts and the choices are pure functions here; the canvas calls them.

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use terrane_app_core::guide::chains::Chains;
use terrane_app_core::tutorial::LESSON_FILES;
use terrane_core::data::PortKind;
use terrane_core::graph::{GraphDoc, NodeId, PortRef};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{ButtonKind, button_colors};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;

use crate::card_preview::PreviewModes;
use crate::model::{self, Side};
use crate::ops::Pending;

/// The title of the card on an empty graph.
pub const START_TITLE: &str = "Start here";
/// The text of the card on an empty graph, one sentence per line.
pub const START_TEXT: [&str; 2] = [
    "Add a first node to make a shape.",
    "Or press Tab to find any node.",
];
/// The node types the card offers, in order; the first is the default button.
pub const START_TYPES: [&str; 2] = ["landform.landform", "basic.noise"];
/// The lesson that the card starts.
pub const START_LESSON: &str = "from-scratch";
/// The button that starts [`START_LESSON`].
pub const START_LESSON_LABEL: &str = "Start the lesson";
/// The caption before the chips.
pub const ADD_NEXT: &str = "Add next:";
/// The card menu submenu with the same entries as the chips.
pub const ADD_NEXT_MENU: &str = "Add next";
/// Width of the caption "Add next:" at the start of the chip row.
const CAPTION_W: f32 = 64.0;
/// At most this many suggestions in a tooltip line or a chip row.
pub const MAX_SUGGESTIONS: usize = 3;
/// A node added from a chip goes this far right of the selected node (canvas units).
pub const NEXT_DX: f32 = 240.0;
/// The height of a hint button's target, and of the chip row (HIG: 44 pt).
pub const TARGET_H: f32 = 44.0;
/// The drawn height of a chip on its 44 pt row.
pub const CHIP_H: f32 = 28.0;
/// Card padding and the gap between its parts (8 pt grid).
const PAD: f32 = 16.0;
const GAP: f32 = 8.0;
/// The width of the Start here card.
const CARD_W: f32 = 320.0;

/// One sentence that says what a port of `kind` carries (design G.2).
pub fn kind_sentence(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Height => "Heights in metres.",
        PortKind::Mask => "A value from 0 to 1 at each point. White is 1, black is 0.",
        PortKind::Scalar => "One number at each point.",
        PortKind::Vector2 => "A direction at each point.",
        PortKind::Color => "A color at each point.",
        PortKind::Path => "Lines and curves, such as roads and rivers.",
        PortKind::Points => "Single points, such as trees and rocks.",
        PortKind::Masks => "Many named masks in one wire.",
    }
}

/// The labels of the nodes that port `port` of `spec` usually connects to (an output) or from
/// (an input), in the order of the chains table, without repeats; installed nodes only.
pub fn connect_labels(
    reg: &Registry,
    chains: &Chains,
    spec: &NodeSpec,
    side: Side,
    port: &str,
) -> Vec<&'static str> {
    let others: Vec<&str> = match side {
        Side::Out => chains
            .from(spec.type_id, port)
            .map(|c| c.to.type_id.as_str())
            .collect(),
        Side::In => chains
            .to(spec.type_id, port)
            .map(|c| c.from.type_id.as_str())
            .collect(),
    };
    let mut labels: Vec<&'static str> = Vec::new();
    for t in others {
        if let Some(s) = reg.spec(t)
            && !labels.contains(&s.label)
        {
            labels.push(s.label);
        }
    }
    labels.truncate(MAX_SUGGESTIONS);
    labels
}

/// The tooltip of port `port` on `side` of `spec`:
///
/// ```text
/// Height output. Heights in metres.
/// Connect to: Hydraulic Erosion, Field Math, Surface Style.
/// ```
///
/// An input adds "Optional." and "Takes one wire." or "Takes many wires."; a Scalar input adds
/// "Takes Height and Mask wires too.". The second line is there only with hints `on` and an
/// entry in `chains`. `None` for a port that `spec` does not have.
pub fn port_tooltip(
    reg: &Registry,
    chains: &Chains,
    spec: &NodeSpec,
    side: Side,
    port: &str,
    on: bool,
) -> Option<String> {
    let (_, p) = model::port(spec, side, port)?;
    let mut first = vec![
        match side {
            Side::In => format!("{} input.", p.label),
            Side::Out => format!("{} output.", p.label),
        },
        kind_sentence(p.kind).to_string(),
    ];
    if side == Side::In {
        if !p.required {
            first.push("Optional.".into());
        }
        let wires = if p.variadic {
            "Takes many wires."
        } else {
            "Takes one wire."
        };
        first.push(wires.into());
        if p.kind == PortKind::Scalar {
            first.push("Takes Height and Mask wires too.".into());
        }
    }
    let mut text = first.join(" ");
    let labels = connect_labels(reg, chains, spec, side, port);
    if on && !labels.is_empty() {
        let word = match side {
            Side::Out => "Connect to:",
            Side::In => "Connect from:",
        };
        text.push_str(&format!("\n{word} {}.", labels.join(", ")));
    }
    Some(text)
}

/// One "Add next" suggestion: a node of `type_id`, wired from `from` to its input `to_port`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextChip {
    pub type_id: &'static str,
    pub label: &'static str,
    pub from: PortRef,
    pub to_port: &'static str,
}

impl NextChip {
    /// The accessible name and HitRegistry label of the chip: "Add next: <node>".
    pub fn name(&self) -> String {
        format!("{ADD_NEXT} {}", self.label)
    }
}

/// The "Add next" suggestions for `node`: the chains-table entries of its first output when that
/// output has no wire, installed nodes only, at most [`MAX_SUGGESTIONS`].
pub fn next_chips(g: &GraphDoc, reg: &Registry, chains: &Chains, node: NodeId) -> Vec<NextChip> {
    let Some(spec) = g.nodes.get(&node).and_then(|n| reg.spec(&n.type_id)) else {
        return Vec::new();
    };
    let Some(out) = spec.outputs.first() else {
        return Vec::new();
    };
    if g.edges
        .iter()
        .any(|e| e.from.node == node && e.from.port == out.id)
    {
        return Vec::new();
    }
    let mut chips: Vec<NextChip> = Vec::new();
    for c in chains.from(spec.type_id, out.id) {
        let Some(to) = reg.spec(&c.to.type_id) else {
            continue;
        };
        let Some(input) = to.input(&c.to.port) else {
            continue;
        };
        if chips.iter().any(|x| x.type_id == to.type_id) {
            continue;
        }
        chips.push(NextChip {
            type_id: to.type_id,
            label: to.label,
            from: PortRef::new(node, out.id),
            to_port: input.id,
        });
    }
    chips.truncate(MAX_SUGGESTIONS);
    chips
}

/// Where a node added from a chip of `node` goes: [`NEXT_DX`] right of it, moved down past
/// cards that are already there.
pub fn next_pos(g: &GraphDoc, reg: &Registry, previews: &PreviewModes, node: NodeId) -> [f32; 2] {
    let Some(n) = g.nodes.get(&node) else {
        return [0.0, 0.0];
    };
    let geo = model::Geometry::new(g, reg, previews);
    let mut pos = [n.pos[0] + NEXT_DX, n.pos[1]];
    for _ in 0..16 {
        let size = model::new_card_size(None, true);
        let r = [pos[0], pos[1], pos[0] + size[0], pos[1] + size[1]];
        let taken = g
            .nodes
            .iter()
            .any(|(id, o)| model::overlaps(geo.card_rect(*id, o), r));
        if !taken {
            break;
        }
        pos[1] += size[1] + model::SNAP;
    }
    model::snap(pos)
}

/// The node types that quick-add shows first for `pending`: the chains-table entries of the
/// wire's port, in file order (empty for other pop-ups).
pub fn suggested_types(
    g: &GraphDoc,
    reg: &Registry,
    chains: &Chains,
    pending: &Pending,
) -> Vec<&'static str> {
    let ends: Vec<&str> = match pending {
        Pending::FromOutput(p) => g
            .nodes
            .get(&p.node)
            .map(|n| {
                chains
                    .from(&n.type_id, &p.port)
                    .map(|c| c.to.type_id.as_str())
                    .collect()
            })
            .unwrap_or_default(),
        Pending::FromInput(p) => g
            .nodes
            .get(&p.node)
            .map(|n| {
                chains
                    .to(&n.type_id, &p.port)
                    .map(|c| c.from.type_id.as_str())
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let mut out: Vec<&'static str> = Vec::new();
    for t in ends {
        if let Some(s) = reg.spec(t)
            && !out.contains(&s.type_id)
        {
            out.push(s.type_id);
        }
    }
    out
}

/// The node types of the Start here card that are installed, with their button labels.
pub fn start_nodes(reg: &Registry) -> Vec<(&'static str, String)> {
    START_TYPES
        .iter()
        .filter_map(|t| reg.spec(t))
        .map(|s| (s.type_id, format!("Add {}", s.label)))
        .collect()
}

/// True when the program has the lesson that the card starts.
pub fn lesson_available() -> bool {
    LESSON_FILES.iter().any(|(stem, _)| *stem == START_LESSON)
}

/// What the user picked on the Start here card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartPick {
    /// Add a node of this type.
    Add(&'static str),
    /// Start the lesson.
    Lesson,
}

/// Draw the Start here card in the centre of `canvas`; returns the pick of this frame.
pub fn start_card(ui: &Ui, canvas: Rect, reg: &Registry) -> Option<StartPick> {
    let t = tokens(ui.ctx());
    let nodes = start_nodes(reg);
    let lesson = lesson_available();
    let rows = nodes.len() + usize::from(lesson);
    let text_h = 2.0 * 20.0;
    let height = PAD * 2.0 + 24.0 + GAP + text_h + rows as f32 * (TARGET_H + GAP);
    let at = canvas.center() - vec2(CARD_W, height) * 0.5;
    let mut pick = None;
    let area = egui::Area::new(egui::Id::unique("terrane-graph-start-here"))
        .order(egui::Order::Middle)
        .fixed_pos(at)
        .constrain_to(canvas)
        .show(ui.ctx(), |ui| {
            egui::Frame::new()
                .fill(t.card)
                .stroke(Stroke::new(metrics::BORDER, t.control_border))
                .corner_radius(metrics::RADIUS_SURFACE)
                .inner_margin(egui::Margin::same(PAD as i8))
                .show(ui, |ui| {
                    let inner = CARD_W - 2.0 * PAD;
                    ui.set_width(inner);
                    ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                    ui.label(TextRole::Title.rich(START_TITLE).color(t.text));
                    for line in START_TEXT {
                        ui.label(TextRole::Body.rich(line).color(t.text_secondary));
                    }
                    for (i, (type_id, label)) in nodes.iter().enumerate() {
                        let kind = if i == 0 {
                            ButtonKind::Primary
                        } else {
                            ButtonKind::Secondary
                        };
                        let b =
                            hint_button(ui, label, label, type_id, kind, inner, TARGET_H, TARGET_H);
                        if b.clicked() {
                            pick = Some(StartPick::Add(type_id));
                        }
                    }
                    if lesson
                        && hint_button(
                            ui,
                            START_LESSON_LABEL,
                            START_LESSON_LABEL,
                            START_LESSON,
                            ButtonKind::Plain,
                            inner,
                            TARGET_H,
                            TARGET_H,
                        )
                        .clicked()
                    {
                        pick = Some(StartPick::Lesson);
                    }
                });
        });
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(START_TITLE, HitRole::Popover, area.response.rect)
            .with_pane(crate::canvas::PANE),
    );
    pick
}

/// Where the chip row of a card at `card` (screen) goes: under the card when the row fits in
/// `canvas` there, else above it (a tall card near the bottom); `None` when neither fits or the
/// card's left edge is out of view. The row is `width` wide; a place where it would cover one
/// of the `others` cards does not fit, so the chips never hide the ports of another card.
pub fn chip_anchor(canvas: Rect, card: Rect, width: f32, others: &[Rect]) -> Option<Pos2> {
    let fits = |top: f32| {
        let row = Rect::from_min_size(Pos2::new(card.left(), top), vec2(width, TARGET_H));
        canvas.x_range().contains(card.left())
            && top >= canvas.top()
            && top + TARGET_H <= canvas.bottom()
            && !others.iter().any(|o| o.intersects(row))
    };
    let below = card.bottom();
    let above = card.top() - TARGET_H;
    [below, above]
        .into_iter()
        .find(|y| fits(*y))
        .map(|y| Pos2::new(card.left(), y))
}

/// The width of the chip row of `chips` as [`chip_row`] draws it.
pub fn chip_row_width(ui: &Ui, chips: &[NextChip]) -> f32 {
    let font = TextRole::Button.font();
    let buttons: f32 = chips
        .iter()
        .map(|c| {
            let w = ui
                .painter()
                .layout_no_wrap(c.label.to_string(), font.clone(), Color32::WHITE)
                .size()
                .x;
            GAP + (w + 24.0).max(TARGET_H)
        })
        .sum();
    2.0 * GAP + CAPTION_W + buttons
}

/// Draw the chip row with its top-left corner at `at`, kept inside `canvas`; returns the index
/// of the chip clicked this frame. Each chip is a button in the Tab order, named
/// "Add next: <node>".
pub fn chip_row(ui: &Ui, canvas: Rect, at: Pos2, chips: &[NextChip]) -> Option<usize> {
    let t = tokens(ui.ctx());
    let mut clicked = None;
    egui::Area::new(egui::Id::unique("terrane-graph-add-next"))
        .order(egui::Order::Middle)
        .fixed_pos(at)
        .constrain_to(canvas)
        .show(ui.ctx(), |ui| {
            // a backing, so the row reads well over the cards and the wires below it
            egui::Frame::new()
                .fill(t.panel)
                .stroke(Stroke::new(metrics::BORDER, t.separator))
                .corner_radius(metrics::RADIUS_SURFACE)
                .inner_margin(egui::Margin::symmetric(GAP as i8, 0))
                .show(ui, |ui| chips_in_row(ui, chips, &mut clicked));
        });
    clicked
}

/// The caption and the chips of [`chip_row`], left to right; a click sets `clicked`.
fn chips_in_row(ui: &mut Ui, chips: &[NextChip], clicked: &mut Option<usize>) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, 0.0);
        let (r, _) = ui.allocate_exact_size(vec2(CAPTION_W, TARGET_H), Sense::hover());
        ui.painter().text(
            r.left_center(),
            Align2::LEFT_CENTER,
            ADD_NEXT,
            TextRole::Caption.font(),
            t.text_secondary,
        );
        for (i, c) in chips.iter().enumerate() {
            let resp = hint_button(
                ui,
                c.label,
                &c.name(),
                c.type_id,
                ButtonKind::Secondary,
                0.0,
                TARGET_H,
                CHIP_H,
            );
            if resp.clicked() {
                *clicked = Some(i);
            }
        }
    });
}

/// A theme button with a `hit_h` high target and a `paint_h` high drawn body, at least `width`
/// wide; focus draws the focus ring. `name` is its accessible name and its HitRegistry label.
#[allow(clippy::too_many_arguments)]
fn hint_button(
    ui: &mut Ui,
    label: &str,
    name: &str,
    value: &str,
    kind: ButtonKind,
    width: f32,
    hit_h: f32,
    paint_h: f32,
) -> egui::Response {
    let t = tokens(ui.ctx());
    let text = if kind == ButtonKind::Primary {
        t.on_accent
    } else {
        t.text
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), TextRole::Button.font(), text);
    let w = (galley.size().x + 24.0).max(width).max(TARGET_H);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, hit_h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let body = Rect::from_center_size(rect.center(), vec2(w, paint_h));
    let hovered = resp.hovered() || resp.has_focus();
    let (fill, border) = button_colors(&t, kind, hovered, resp.is_pointer_button_down_on(), false);
    let p = ui.painter();
    p.rect(
        body,
        CornerRadius::same(metrics::RADIUS_CONTROL),
        fill,
        Stroke::new(metrics::BORDER, border),
        StrokeKind::Inside,
    );
    if resp.has_focus() {
        p.rect_stroke(
            body.expand(2.0),
            CornerRadius::same(metrics::RADIUS_CONTROL + 2),
            Stroke::new(metrics::FOCUS_RING, t.accent),
            StrokeKind::Outside,
        );
    }
    p.galley(
        body.center() - galley.size() * 0.5,
        galley,
        Color32::PLACEHOLDER,
    );
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(name, HitRole::Button, &resp)
            .with_value(value)
            .with_pane(crate::canvas::PANE),
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::{Edge, NodeDoc};

    fn chains() -> Chains {
        Chains::parse(
            r#"{"version": 1, "chains": [
                {"from": {"type": "t.source", "port": "height"}, "to": {"type": "t.chain", "port": "height"}, "why": "One."},
                {"from": {"type": "t.source", "port": "height"}, "to": {"type": "t.var", "port": "items"}, "why": "Two."},
                {"from": {"type": "t.source", "port": "height"}, "to": {"type": "t.chain", "port": "height"}, "why": "Again."},
                {"from": {"type": "t.source", "port": "height"}, "to": {"type": "t.scalar", "port": "s"}, "why": "Three."},
                {"from": {"type": "t.source", "port": "height"}, "to": {"type": "t.gone", "port": "x"}, "why": "Not installed."},
                {"from": {"type": "t.mask", "port": "mask"}, "to": {"type": "t.scalar", "port": "s"}, "why": "Four."},
                {"from": {"type": "t.chain", "port": "height"}, "to": {"type": "t.var", "port": "items"}, "why": "Five."}
            ]}"#,
        )
        .expect("test chains parse")
    }

    fn reg() -> Registry {
        crate::test_nodes::registry()
    }

    #[test]
    fn every_kind_has_one_short_sentence() {
        for k in [
            PortKind::Height,
            PortKind::Mask,
            PortKind::Scalar,
            PortKind::Vector2,
            PortKind::Color,
            PortKind::Path,
            PortKind::Points,
            PortKind::Masks,
        ] {
            let s = kind_sentence(k);
            assert!(s.ends_with('.'), "{s}");
            assert!(s.split_whitespace().count() <= 20, "{s}");
        }
    }

    #[test]
    fn the_tooltip_says_the_port_its_kind_and_the_chains() {
        let r = reg();
        let c = chains();
        let src = r.spec("t.source").expect("source");
        assert_eq!(
            port_tooltip(&r, &c, src, Side::Out, "height", true).as_deref(),
            Some("Height output. Heights in metres.\nConnect to: Chain, Variadic, Scalar In.")
        );
        assert_eq!(
            port_tooltip(&r, &c, src, Side::Out, "height", false).as_deref(),
            Some("Height output. Heights in metres."),
            "hints off: the first line only"
        );
        let scalar = r.spec("t.scalar").expect("scalar");
        assert_eq!(
            port_tooltip(&r, &c, scalar, Side::In, "s", true).as_deref(),
            Some(
                "Scalar input. One number at each point. Takes one wire. Takes Height and Mask \
                 wires too.\nConnect from: Source, Mask Source."
            )
        );
        let var = r.spec("t.var").expect("var");
        assert_eq!(
            port_tooltip(&r, &c, var, Side::In, "items", false).as_deref(),
            Some("Items input. Heights in metres. Optional. Takes many wires.")
        );
        let color = r.spec("t.color").expect("color");
        assert_eq!(
            port_tooltip(&r, &c, color, Side::Out, "color", true).as_deref(),
            Some("Colour output. A color at each point."),
            "no chain: no second line"
        );
        assert_eq!(port_tooltip(&r, &c, src, Side::In, "height", true), None);
    }

    #[test]
    fn connect_labels_keep_the_order_and_skip_repeats_and_missing_nodes() {
        let r = reg();
        let src = r.spec("t.source").expect("source");
        assert_eq!(
            connect_labels(&r, &chains(), src, Side::Out, "height"),
            ["Chain", "Variadic", "Scalar In"]
        );
    }

    #[test]
    fn chips_show_for_a_free_first_output_only() {
        let r = reg();
        let c = chains();
        let mut g = GraphDoc::new();
        let a = g.add_node(NodeDoc::new("t.source"));
        let chips = next_chips(&g, &r, &c, a);
        let types: Vec<&str> = chips.iter().map(|x| x.type_id).collect();
        assert_eq!(types, ["t.chain", "t.var", "t.scalar"]);
        assert_eq!(chips[1].to_port, "items");
        assert_eq!(chips[0].from, PortRef::new(a, "height"));
        assert_eq!(chips[0].name(), "Add next: Chain");
        let b = g.add_node(NodeDoc::new("t.chain"));
        g.connect(Edge {
            from: PortRef::new(a, "height"),
            to: PortRef::new(b, "height"),
            slot: 0,
        })
        .expect("wire");
        assert!(next_chips(&g, &r, &c, a).is_empty(), "the output is wired");
        assert_eq!(next_chips(&g, &r, &c, b).len(), 1);
        let d = g.add_node(NodeDoc::new("t.color"));
        assert!(next_chips(&g, &r, &c, d).is_empty(), "no chain");
        assert!(next_chips(&g, &r, &c, NodeId(99)).is_empty());
    }

    #[test]
    fn the_next_node_goes_right_and_past_other_cards() {
        let r = reg();
        let mut g = GraphDoc::new();
        let mut n = NodeDoc::new("t.source");
        n.pos = [0.0, 0.0];
        let a = g.add_node(n);
        assert_eq!(
            next_pos(&g, &r, &PreviewModes::default(), a),
            [NEXT_DX, 0.0]
        );
        let mut m = NodeDoc::new("t.chain");
        m.pos = [NEXT_DX, 0.0];
        g.add_node(m);
        let p = next_pos(&g, &r, &PreviewModes::default(), a);
        assert_eq!(p[0], NEXT_DX);
        assert!(p[1] > 0.0, "moved down past the card: {p:?}");
        assert_eq!(
            next_pos(&g, &r, &PreviewModes::default(), NodeId(99)),
            [0.0, 0.0]
        );
    }

    #[test]
    fn the_chip_row_goes_under_the_card_else_above_it() {
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0));
        let card = |y: f32, h: f32| Rect::from_min_size(Pos2::new(100.0, y), vec2(180.0, h));
        let w = 300.0;
        assert_eq!(
            chip_anchor(canvas, card(100.0, 100.0), w, &[]),
            Some(Pos2::new(100.0, 200.0))
        );
        assert_eq!(
            chip_anchor(canvas, card(200.0, 300.0), w, &[]),
            Some(Pos2::new(100.0, 200.0 - TARGET_H)),
            "a tall card near the bottom: above it"
        );
        assert_eq!(
            chip_anchor(canvas, card(10.0, 380.0), w, &[]),
            None,
            "no room"
        );
        let left = Rect::from_min_size(Pos2::new(-50.0, 100.0), vec2(180.0, 100.0));
        assert_eq!(
            chip_anchor(canvas, left, w, &[]),
            None,
            "left edge out of view"
        );
    }

    #[test]
    fn the_chip_row_does_not_cover_another_card() {
        let canvas = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 400.0));
        let card = Rect::from_min_size(Pos2::new(100.0, 100.0), vec2(180.0, 100.0));
        // a card right of the row's place under the selected card, within the row's width
        let below = Rect::from_min_size(Pos2::new(350.0, 210.0), vec2(180.0, 100.0));
        assert_eq!(
            chip_anchor(canvas, card, 300.0, &[below]),
            Some(Pos2::new(100.0, 100.0 - TARGET_H)),
            "above the card"
        );
        let above = Rect::from_min_size(Pos2::new(120.0, 0.0), vec2(180.0, 80.0));
        assert_eq!(
            chip_anchor(canvas, card, 300.0, &[below, above]),
            None,
            "no free place: no chips"
        );
        assert_eq!(
            chip_anchor(canvas, card, 200.0, &[below]),
            Some(Pos2::new(100.0, 200.0)),
            "a short row ends before the other card"
        );
    }

    #[test]
    fn a_dropped_wire_suggests_the_chain_types() {
        let r = reg();
        let c = chains();
        let mut g = GraphDoc::new();
        let a = g.add_node(NodeDoc::new("t.source"));
        let s = g.add_node(NodeDoc::new("t.scalar"));
        let out = Pending::FromOutput(PortRef::new(a, "height"));
        assert_eq!(
            suggested_types(&g, &r, &c, &out),
            ["t.chain", "t.var", "t.scalar"]
        );
        let inp = Pending::FromInput(PortRef::new(s, "s"));
        assert_eq!(suggested_types(&g, &r, &c, &inp), ["t.source", "t.mask"]);
        assert!(suggested_types(&g, &r, &c, &Pending::None).is_empty());
    }

    #[test]
    fn the_start_card_offers_installed_nodes_only() {
        assert!(start_nodes(&reg()).is_empty());
        let mut all = Registry::new();
        terrane_nodes::register_all(&mut all);
        assert_eq!(
            start_nodes(&all),
            [
                ("landform.landform", "Add Landform".to_string()),
                ("basic.noise", "Add Noise".to_string())
            ]
        );
    }

    #[test]
    fn the_built_in_chains_give_the_lesson_suggestions() {
        let mut all = Registry::new();
        terrane_nodes::register_all(&mut all);
        let c = Chains::builtin();
        let mut g = GraphDoc::new();
        let f = g.add_node(NodeDoc::new("basic.field_math"));
        let chips: Vec<&str> = next_chips(&g, &all, c, f).iter().map(|x| x.label).collect();
        assert_eq!(chips[0], "Hydraulic Erosion");
        let spec = all.spec("erosion.hydraulic_erosion").expect("installed");
        let tip = port_tooltip(&all, c, spec, Side::Out, "height", true).expect("port");
        assert!(tip.contains("Connect to: Thermal Erosion"), "{tip}");
    }
}
