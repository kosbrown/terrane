//! The graph header (workspace layout L6, spec sections 2.2 and 6): at the right of the Graph /
//! Stack tabs, the port legend (when the header is [`LEGEND_MIN_W`] wide or wider; narrower, the
//! legend stays at the bottom left of the canvas), the node count and zoom, and four icon buttons:
//! Tidy layout (Ctrl+L), Frame All (F), Mini map (Ctrl+Alt+M) and Maximize graph (Ctrl+Alt+E).
//!
//! Each icon button has a HitRegistry label, a hover text with its shortcut and the same
//! AccessKit name, a focus ring, and a 32 x 28 pt target. Mini map and Maximize graph are
//! toggles: they show their state by a fill and by the selected state, not by colour alone. The
//! legend and the count are not focus stops.

use egui::{
    Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use terrane_core::data::PortKind;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::{graph_tokens, tokens};
use terrane_ui_kit::tokens::{Tokens, metrics};
use terrane_ui_kit::widgets::tooltip::tooltip;

use crate::canvas::{PANE, paint_port};
use crate::model;

/// The legend moves into the header from this header width (narrower: the canvas corner).
pub const LEGEND_MIN_W: f32 = 1100.0;
/// Size of a header icon button (the target).
pub const BUTTON: egui::Vec2 = egui::vec2(32.0, 28.0);
/// Space between the header's groups.
const GAP: f32 = 12.0;
/// The port kinds of the legend: the five kinds that ports use.
pub const LEGEND_KINDS: [PortKind; 6] = [
    PortKind::Height,
    PortKind::Mask,
    PortKind::Masks,
    PortKind::Color,
    PortKind::Path,
    PortKind::Points,
];

/// The four header buttons in Tab order: (label, shortcut, toggle).
pub const BUTTONS: [(&str, &str, bool); 4] = [
    (TIDY, "Ctrl L", false),
    (FRAME_ALL, "F", false),
    (MINIMAP, "Ctrl Alt M", true),
    (MAXIMIZE, "Ctrl Alt E", true),
];
/// Labels of the header buttons (the words of the existing actions and of spec section 11).
pub const TIDY: &str = "Tidy layout";
pub const FRAME_ALL: &str = "Frame All";
pub const MINIMAP: &str = "Mini map";
pub const MAXIMIZE: &str = "Maximize graph";

/// A click on a header button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    Tidy,
    FrameAll,
    Minimap,
    Maximize,
}

/// What the header shows this frame.
pub struct HeaderState {
    pub nodes: usize,
    pub zoom_percent: u32,
    pub legend: bool,
    pub minimap: bool,
    pub maximized: bool,
}

/// The count and zoom words: "7 nodes · Zoom 85 %".
pub fn count_text(nodes: usize, zoom_percent: u32) -> String {
    format!(
        "{nodes} node{} \u{b7} Zoom {zoom_percent} %",
        if nodes == 1 { "" } else { "s" }
    )
}

/// The width of the legend in `painter`'s fonts.
pub fn legend_width(painter: &Painter, t: &Tokens) -> f32 {
    let w = |s: &str| {
        painter
            .layout_no_wrap(s.into(), TextRole::Caption.font(), t.text_secondary)
            .size()
            .x
    };
    let items: f32 = LEGEND_KINDS
        .iter()
        .map(|k| w(&model::kind_word(*k).to_lowercase()) + 24.0)
        .sum();
    w("Ports:") + 8.0 + items - 12.0
}

/// Draw the legend with its left end at `left_center`: "Ports:" and a mark and word per kind
/// (the marks have the port shapes, so colour is never the only signal). `hole` is the colour
/// under the legend. Returns its rect.
pub fn paint_legend(painter: &Painter, t: &Tokens, left_center: Pos2, hole: Color32) -> Rect {
    let y = left_center.y;
    let mut x = left_center.x;
    let font = TextRole::Caption.font();
    let g = painter.layout_no_wrap("Ports:".into(), font.clone(), t.text_secondary);
    let mut drawn = Rect::from_min_size(pos2(x, y - g.size().y / 2.0), g.size());
    x += g.size().x + 8.0;
    painter.galley(drawn.min, g, t.text_secondary);
    for k in LEGEND_KINDS {
        paint_port(
            painter,
            pos2(x + 4.0, y),
            4.0,
            model::kind_color(t, k),
            model::shape(k),
            true,
            hole,
        );
        let g = painter.layout_no_wrap(
            model::kind_word(k).to_lowercase(),
            font.clone(),
            t.text_secondary,
        );
        let at = pos2(x + 12.0, y - g.size().y / 2.0);
        drawn = drawn.union(Rect::from_min_size(at, g.size()));
        x += g.size().x + 24.0;
        painter.galley(at, g, t.text_secondary);
    }
    drawn
}

/// The header items in the right-to-left row `ui`; returns the button pressed.
pub fn show(ui: &mut Ui, s: &HeaderState) -> Option<Pressed> {
    let t = tokens(ui.ctx());
    let row = ui.max_rect();
    let cy = row.center().y;
    let painter = ui.painter().clone();
    // from the right: the four buttons, the count, the legend
    let buttons_w = BUTTON.x * 4.0 + 2.0 * 3.0;
    let right = row.right();
    let button_rects: Vec<Rect> = (0..4)
        .map(|i| {
            let x = right - buttons_w + i as f32 * (BUTTON.x + 2.0);
            Rect::from_min_size(pos2(x, cy - BUTTON.y / 2.0), BUTTON)
        })
        .collect();
    let count = painter.layout_no_wrap(
        count_text(s.nodes, s.zoom_percent),
        TextRole::Caption.font(),
        t.text_secondary,
    );
    let count_right = right - buttons_w - GAP;
    let count_rect = Rect::from_min_size(
        pos2(count_right - count.size().x, cy - count.size().y / 2.0),
        count.size(),
    );
    let mut used = Rect::from_min_max(
        pos2(count_rect.left(), row.top()),
        pos2(right, row.bottom()),
    );
    let legend_w = legend_width(&painter, &t);
    let legend_left = count_rect.left() - GAP - legend_w;
    let legend = s.legend && legend_left >= row.left();
    if legend {
        used = used.union(Rect::from_min_max(pos2(legend_left, row.top()), used.max));
    }
    ui.allocate_rect(used, Sense::hover());
    if legend {
        let graph = graph_tokens(ui.ctx());
        let at = pos2(legend_left, cy);
        let ground = graph.ground_on(&t);
        if let Some(c) = ground {
            let plate = Rect::from_center_size(
                pos2(legend_left + legend_w / 2.0, cy),
                vec2(legend_w + 12.0, 20.0),
            );
            painter.rect_filled(plate, metrics::RADIUS_CONTROL, c);
        }
        paint_legend(&painter, &graph, at, ground.unwrap_or(t.panel));
    }
    painter.galley(count_rect.min, count, t.text_secondary);
    let mut pressed = None;
    let states = [None, None, Some(s.minimap), Some(s.maximized)];
    let picks = [
        Pressed::Tidy,
        Pressed::FrameAll,
        Pressed::Minimap,
        Pressed::Maximize,
    ];
    for (i, ((label, key, _), r)) in BUTTONS.iter().zip(&button_rects).enumerate() {
        if button(ui, *r, i, label, key, states[i]).clicked() {
            pressed = Some(picks[i]);
        }
    }
    pressed
}

/// One icon button of the header: hover fill, a fill when on, focus ring, HitRegistry entry,
/// AccessKit name and hover text with the shortcut.
fn button(
    ui: &mut Ui,
    r: Rect,
    which: usize,
    label: &str,
    key: &str,
    on: Option<bool>,
) -> Response {
    let t = tokens(ui.ctx());
    let id = ui.scope_id().with(("terrane-graph-header", label));
    let resp = ui.interact(r, id, Sense::click());
    let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
    let selected = on == Some(true);
    if selected {
        ui.painter().rect_filled(r, radius, t.tint_over(t.panel));
        ui.painter().rect_stroke(
            r,
            radius,
            Stroke::new(metrics::BORDER, t.accent),
            StrokeKind::Inside,
        );
    } else if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, radius, t.row_hover);
    }
    let col = t.text;
    paint_icon(ui, r, which, col);
    if resp.has_focus() {
        ui.painter().rect_stroke(
            r,
            radius,
            Stroke::new(metrics::FOCUS_RING, t.focus),
            StrokeKind::Outside,
        );
    }
    let label_owned = label.to_string();
    resp.widget_info(|| match on {
        Some(v) => egui::WidgetInfo::selected(egui::Role::Button, true, v, &label_owned),
        None => egui::WidgetInfo::labeled(egui::Role::Button, true, &label_owned),
    });
    let mut entry = HitEntry::new(
        label,
        if on.is_some() {
            HitRole::Toggle
        } else {
            HitRole::Button
        },
        r,
    )
    .with_id(id)
    .with_pane(PANE);
    if let Some(v) = on {
        entry = entry.with_selected(v);
    }
    HitRegistry::register(ui.ctx(), entry);
    tooltip(resp, label, Some(key))
}

/// The icon of header button `which` (own strokes, 16 pt, kit stroke width).
fn paint_icon(ui: &Ui, r: Rect, which: usize, col: Color32) {
    let p = ui.painter();
    let c = r.center();
    let stroke = Stroke::new(metrics::ICON_STROKE, col);
    match which {
        // Tidy layout: three lines of different lengths, aligned left
        0 => {
            for (dy, w) in [(-4.5, 12.0), (0.0, 8.0), (4.5, 10.0)] {
                let y = c.y + dy;
                p.line_segment([pos2(c.x - 6.0, y), pos2(c.x - 6.0 + w, y)], stroke);
            }
        }
        // Frame All: the four corners of a square
        1 => {
            let b = Rect::from_center_size(c, vec2(13.0, 13.0));
            let arm = 4.0;
            for (corner, dx, dy) in [
                (b.left_top(), 1.0, 1.0),
                (b.right_top(), -1.0, 1.0),
                (b.left_bottom(), 1.0, -1.0),
                (b.right_bottom(), -1.0, -1.0),
            ] {
                p.line(
                    vec![
                        corner + vec2(dx * arm, 0.0),
                        corner,
                        corner + vec2(0.0, dy * arm),
                    ],
                    stroke,
                );
            }
        }
        // Mini map: a frame with a small filled view at its bottom right
        2 => {
            let b = Rect::from_center_size(c, vec2(15.0, 11.0));
            p.rect_stroke(b, 2.0, stroke, StrokeKind::Middle);
            let v = Rect::from_min_max(
                b.center() + vec2(0.5, 0.5),
                b.right_bottom() - vec2(2.5, 2.5),
            );
            p.rect_filled(v, 1.0, col);
        }
        // Maximize graph: the kit's maximize arrows
        _ => icons::paint(ui, r, Icon::Maximize, metrics::ICON, col),
    }
}

/// Where the count and the legend are drawn on the canvas when the header is narrow: the legend
/// at the bottom left, inset 12 pt.
pub fn canvas_legend_anchor(canvas: Rect) -> Pos2 {
    canvas.left_bottom() + vec2(12.0, -14.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_count_says_nodes_and_zoom() {
        assert_eq!(count_text(7, 85), "7 nodes \u{b7} Zoom 85 %");
        assert_eq!(count_text(1, 100), "1 node \u{b7} Zoom 100 %");
    }

    #[test]
    fn the_buttons_are_in_tab_order_with_their_shortcuts() {
        let labels: Vec<&str> = BUTTONS.iter().map(|b| b.0).collect();
        assert_eq!(labels, [TIDY, FRAME_ALL, MINIMAP, MAXIMIZE]);
        const { assert!(BUTTON.x >= metrics::MIN_TARGET && BUTTON.y >= metrics::MIN_TARGET) };
        assert_eq!(BUTTONS.iter().filter(|b| b.2).count(), 2, "two toggles");
    }
}
