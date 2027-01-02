//! Graph hints (Guide 2 design part C): help to build a terrain from an empty graph.
//!
//! - The **Start here** card on an empty graph: add a first node, or start the lesson.
//! - The **port tooltip**: the port, what it takes or gives and, with hints on, the ports that it
//!   usually connects to: the words of its Node Guide page, or the common chains of [`Chains`].
//! - The **suggestions** under a selected node ([`crate::suggest_area`]), and where a node that
//!   they add goes.
//! - The quick-add list of a dropped wire shows the common chains first.
//!
//! Help > Graph hints (pref `ui.graph_hints`) turns the hints off; the tooltip then keeps only
//! its first line. The texts and the choices are pure functions here; the canvas calls them.

use std::sync::Arc;

use egui::{Color32, CornerRadius, Galley, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use terrane_app_core::guide::chains::{Chains, End};
use terrane_app_core::guide::pages::NodeDocs;
use terrane_app_core::tutorial::LESSON_FILES;
use terrane_app_core::wiring::MAX_SUGGESTIONS;
use terrane_core::data::PortKind;
use terrane_core::graph::{GraphDoc, NodeId};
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
/// A node added from a chip goes this far beside the selected node (canvas units).
pub const NEXT_DX: f32 = 240.0;
/// The height of a hint button's target, and of a line of chips (HIG: 44 pt).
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

/// The ports that port `port` of `spec` usually connects to (an output) or from (an input), as
/// "Mask set of Plant Cover", in the order of the chains table; installed nodes only.
pub fn connect_names(
    reg: &Registry,
    chains: &Chains,
    spec: &NodeSpec,
    side: Side,
    port: &str,
) -> Vec<String> {
    let (others, other_side): (Vec<&End>, Side) = match side {
        Side::Out => {
            let all = chains.from(spec.type_id, port).map(|c| &c.to);
            (all.collect(), Side::In)
        }
        Side::In => {
            let all = chains.to(spec.type_id, port).map(|c| &c.from);
            (all.collect(), Side::Out)
        }
    };
    let mut names: Vec<String> = Vec::new();
    for end in others {
        let Some(s) = reg.spec(&end.type_id) else {
            continue;
        };
        let Some((_, p)) = model::port(s, other_side, &end.port) else {
            continue;
        };
        let name = format!("{} of {}", p.label, s.label);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.truncate(MAX_SUGGESTIONS);
    names
}

/// "a, b or c".
fn or_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} or {last}", first.join(", ")),
    }
}

/// The tooltip of port `port` on `side` of `spec`:
///
/// ```text
/// Lava input. Where the lava is. Takes one wire.
/// Connect Lava of Lava Flow.
/// ```
///
/// The first line has the first sentence that the Node Guide says about the port, or what its
/// kind carries. The second line has the "Connect" sentences of the guide, or the entries of
/// `chains`. An input adds "Optional." and "Takes one wire." or "Takes many wires."; a Scalar input adds
/// "Takes Height and Mask wires too.". The second line is there only with hints `on`. `None` for a port that `spec` does not have.
pub fn port_tooltip(
    reg: &Registry,
    chains: &Chains,
    spec: &NodeSpec,
    side: Side,
    port: &str,
    on: bool,
) -> Option<String> {
    let (_, p) = model::port(spec, side, port)?;
    let docs = NodeDocs::builtin().section(spec.type_id);
    let text = docs.and_then(|d| d.text.as_ref()?.port(port, side == Side::In));
    let sentences: Vec<&str> = text.map_or_else(Vec::new, |t| {
        t.split_inclusive(". ").map(str::trim).collect()
    });
    let is_connect = |s: &&str| s.starts_with("Connect ") || s.starts_with("Do not connect ");
    let (connect, about): (Vec<&str>, Vec<&str>) = sentences.into_iter().partition(is_connect);
    let about = about.first().copied();
    let mut first = vec![
        match side {
            Side::In => format!("{} input.", p.label),
            Side::Out => format!("{} output.", p.label),
        },
        about.unwrap_or(kind_sentence(p.kind)).to_string(),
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
    if !on {
        return Some(text);
    }
    let mut second = String::new();
    if !connect.iter().any(|s| s.starts_with("Connect ")) {
        let names = or_list(&connect_names(reg, chains, spec, side, port));
        second = match side {
            _ if names.is_empty() => second,
            Side::Out => format!("Connect it to {names}."),
            Side::In => format!("Connect {names}."),
        };
    }
    let lines = std::iter::once(second.as_str()).chain(connect);
    let second: Vec<&str> = lines.filter(|s| !s.is_empty()).collect();
    if !second.is_empty() {
        text.push_str(&format!("\n{}", second.join(" ")));
    }
    Some(text)
}

/// Where a node added from a chip of `node` goes: [`NEXT_DX`] right of it, moved down past
/// cards that are already there.
pub fn next_pos(g: &GraphDoc, reg: &Registry, previews: &PreviewModes, node: NodeId) -> [f32; 2] {
    free_pos(g, reg, previews, node, NEXT_DX)
}

/// Where a node that a chip adds before `node` goes: as [`next_pos`], but at its left.
pub fn prev_pos(g: &GraphDoc, reg: &Registry, previews: &PreviewModes, node: NodeId) -> [f32; 2] {
    free_pos(g, reg, previews, node, -NEXT_DX)
}

fn free_pos(
    g: &GraphDoc,
    reg: &Registry,
    previews: &PreviewModes,
    node: NodeId,
    dx: f32,
) -> [f32; 2] {
    let Some(n) = g.nodes.get(&node) else {
        return [0.0, 0.0];
    };
    let geo = model::Geometry::new(g, reg, previews);
    let mut pos = [n.pos[0] + dx, n.pos[1]];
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
    let (_, resp) = ui.allocate_exact_size(vec2(w, hit_h), Sense::click());
    paint_button(ui, &resp, galley, name, value, kind, paint_h);
    resp
}

/// A secondary button on the target `resp`, with a `paint_h` high drawn body and the text
/// `galley`; the rest as [`hint_button`].
pub(crate) fn button_at(
    ui: &Ui,
    resp: &egui::Response,
    galley: Arc<Galley>,
    name: &str,
    value: &str,
    paint_h: f32,
) {
    paint_button(
        ui,
        resp,
        galley,
        name,
        value,
        ButtonKind::Secondary,
        paint_h,
    );
}

/// Paint a button of `kind` on the target `resp` and register it; the rest as [`button_at`].
pub(crate) fn paint_button(
    ui: &Ui,
    resp: &egui::Response,
    galley: Arc<Galley>,
    name: &str,
    value: &str,
    kind: ButtonKind,
    paint_h: f32,
) {
    paint_button_at(ui, resp, (galley, 0.0), name, value, kind, paint_h);
}

/// [`paint_button`] with the text moved right from the middle by the second number.
pub(crate) fn paint_button_at(
    ui: &Ui,
    resp: &egui::Response,
    (galley, right): (Arc<Galley>, f32),
    name: &str,
    value: &str,
    kind: ButtonKind,
    paint_h: f32,
) {
    let t = tokens(ui.ctx());
    let rect = resp.rect;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let body = Rect::from_center_size(rect.center(), vec2(rect.width(), paint_h));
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
        body.center() - galley.size() * 0.5 + vec2(right, 0.0),
        galley,
        Color32::PLACEHOLDER,
    );
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(name, HitRole::Button, resp)
            .with_value(value)
            .with_pane(crate::canvas::PANE),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::{NodeDoc, PortRef};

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
            Some(
                "Height output. Heights in metres.\nConnect it to Height of Chain, Items of Variadic or \
                 Scalar of Scalar In."
            )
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
                 wires too.\nConnect Height of Source or Mask of Mask Source."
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
    fn connect_names_keep_the_order_and_skip_repeats_and_missing_nodes() {
        let r = reg();
        let src = r.spec("t.source").expect("source");
        assert_eq!(
            connect_names(&r, &chains(), src, Side::Out, "height"),
            [
                "Height of Chain",
                "Items of Variadic",
                "Scalar of Scalar In"
            ]
        );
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
        // a node before it goes left
        assert_eq!(
            prev_pos(&g, &r, &PreviewModes::default(), a),
            [-NEXT_DX, 0.0]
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
    fn the_built_in_chains_are_in_the_tooltip() {
        let mut all = Registry::new();
        terrane_nodes::register_all(&mut all);
        let c = Chains::builtin();
        let spec = all.spec("erosion.hydraulic_erosion").expect("installed");
        let tip = port_tooltip(&all, c, spec, Side::Out, "height", true).expect("port");
        assert!(tip.contains("Height of Thermal Erosion"), "{tip}");
        // the guide names the one right source, also when the table has more
        let spec = all.spec("resources.settlements").expect("installed");
        let tip = port_tooltip(&all, c, spec, Side::In, "masks", true).expect("port");
        assert!(
            tip.ends_with("\nConnect Mask set of Resource Map."),
            "{tip}"
        );
        // every port of every node has a tooltip without a double sentence
        for spec in all.iter().map(|n| n.spec()) {
            let ins = spec.inputs.iter().map(|i| (Side::In, i.id));
            let outs = spec.outputs.iter().map(|o| (Side::Out, o.id));
            for (side, port) in ins.chain(outs) {
                // the open slots of a node with many layers are not on its card
                let Some(tip) = port_tooltip(&all, c, spec, side, port, true) else {
                    continue;
                };
                let second = tip.lines().nth(1).unwrap_or_default();
                let n = second.matches("Connect ").count();
                assert!(n <= 2 && !tip.contains(".."), "{tip}");
            }
        }
    }
}
