//! The mini map of the graph (workspace layout L6, spec section 2.2): a 168 x 96 pt picture of
//! every card and of the part of the graph in view, at the bottom right of the canvas. A press or
//! a drag in it moves the view there. It is off by default (`ui.layout.minimap`, View > Mini map,
//! Ctrl+Alt+M, the graph header): UI scripts act on that corner of the editor pane.
//!
//! The picture is not a focus stop; it is in the HitRegistry as [`LABEL`] (role thumbnail).

use egui::{Color32, CornerRadius, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::tokens::{Tokens, metrics};

use crate::canvas::PANE;
use crate::model;

/// Size of the mini map.
pub const SIZE: egui::Vec2 = egui::vec2(168.0, 96.0);
/// Distance from the canvas edges.
pub const INSET: f32 = 8.0;
/// Margin of the picture inside the map.
const MARGIN: f32 = 6.0;
/// The HitRegistry label (the word of the View menu item).
pub const LABEL: &str = "Mini map";

/// The mini map rect in a canvas `rect`; `None` when the canvas is too small to hold it.
pub fn rect(canvas: Rect) -> Option<Rect> {
    let room = SIZE + vec2(INSET, INSET) * 4.0;
    (canvas.width() >= room.x && canvas.height() >= room.y)
        .then(|| Rect::from_min_size(canvas.right_bottom() - SIZE - vec2(INSET, INSET), SIZE))
}

/// The mapping between canvas units and the mini map: the cards and the view fit in the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapView {
    origin: [f32; 2],
    scale: f32,
    at: Pos2,
}

impl MapView {
    /// Fit `content` (the cards and the view, canvas units) into `map`, centred, aspect kept.
    pub fn new(map: Rect, content: [f32; 4]) -> Self {
        let area = map.shrink(MARGIN);
        let w = (content[2] - content[0]).max(1.0);
        let h = (content[3] - content[1]).max(1.0);
        let scale = (area.width() / w).min(area.height() / h);
        let at = area.center() - vec2(w, h) * scale * 0.5;
        Self {
            origin: [content[0], content[1]],
            scale,
            at,
        }
    }

    /// A canvas point in the map.
    pub fn to_map(&self, p: [f32; 2]) -> Pos2 {
        self.at + vec2(p[0] - self.origin[0], p[1] - self.origin[1]) * self.scale
    }

    /// A canvas rect in the map.
    pub fn rect_to_map(&self, r: [f32; 4]) -> Rect {
        Rect::from_min_max(self.to_map([r[0], r[1]]), self.to_map([r[2], r[3]]))
    }

    /// The canvas point under a map point.
    pub fn to_canvas(&self, p: Pos2) -> [f32; 2] {
        let d = (p - self.at) / self.scale;
        [self.origin[0] + d.x, self.origin[1] + d.y]
    }
}

/// One card in the map: its rect, its category colour and whether it is selected.
pub struct MapCard {
    pub rect: [f32; 4],
    pub color: Color32,
    pub selected: bool,
}

/// What the map covers: the cards and the view in canvas units.
pub fn content(cards: &[MapCard], visible: [f32; 4]) -> [f32; 4] {
    model::bounds(cards.iter().map(|c| c.rect).chain([visible])).unwrap_or(visible)
}

/// Draw the map: a panel plate, the cards, and the view outline in the accent colour.
pub fn paint(
    ui: &Ui,
    painter: &Painter,
    t: &Tokens,
    map: Rect,
    cards: &[MapCard],
    visible: [f32; 4],
) {
    let radius = CornerRadius::same(metrics::RADIUS_SURFACE);
    painter.rect_filled(map, radius, t.panel.gamma_multiply(0.94));
    painter.rect_stroke(
        map,
        radius,
        Stroke::new(metrics::BORDER, t.control_border),
        StrokeKind::Inside,
    );
    let mv = MapView::new(map, content(cards, visible));
    let inner = painter.with_clip_rect(map.shrink(1.0));
    for c in cards {
        let r = mv.rect_to_map(c.rect);
        let r = Rect::from_min_size(r.min, r.size().max(vec2(2.0, 2.0)));
        inner.rect_filled(r, 1.0, c.color.gamma_multiply(0.8));
        if c.selected {
            inner.rect_stroke(r, 1.0, Stroke::new(1.0, t.accent), StrokeKind::Outside);
        }
    }
    let view = mv.rect_to_map(visible);
    inner.rect_filled(view, 2.0, t.selection_tint());
    inner.rect_stroke(view, 2.0, Stroke::new(1.5, t.accent), StrokeKind::Inside);
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(LABEL, HitRole::Thumbnail, map)
            .with_value(format!("{} cards", cards.len()))
            .with_pane(PANE),
    );
}

/// The pan that puts canvas point `c` in the middle of a view of `rect` at `zoom`.
pub fn pan_to(rect: Rect, zoom: f32, c: [f32; 2]) -> egui::Vec2 {
    vec2(c[0], c[1]) - rect.size() / zoom * 0.5
}

/// The canvas point under `p` in the map of `map`.
pub fn canvas_at(map: Rect, cards: &[MapCard], visible: [f32; 4], p: Pos2) -> [f32; 2] {
    MapView::new(map, content(cards, visible)).to_canvas(pos2(
        p.x.clamp(map.left(), map.right()),
        p.y.clamp(map.top(), map.bottom()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_sits_in_the_bottom_right_corner_and_needs_room() {
        let canvas = Rect::from_min_size(pos2(100.0, 50.0), vec2(1024.0, 324.0));
        let m = rect(canvas).expect("room");
        assert_eq!(m.size(), SIZE);
        assert_eq!(m.right_bottom(), canvas.right_bottom() - vec2(INSET, INSET));
        let small = Rect::from_min_size(pos2(0.0, 0.0), vec2(180.0, 100.0));
        assert_eq!(rect(small), None);
    }

    #[test]
    fn points_map_both_ways_and_the_content_fits() {
        let map = Rect::from_min_size(pos2(0.0, 0.0), SIZE);
        let content = [-100.0, 0.0, 900.0, 300.0];
        let mv = MapView::new(map, content);
        let a = mv.to_map([-100.0, 0.0]);
        let b = mv.to_map([900.0, 300.0]);
        assert!(map.shrink(MARGIN - 0.01).contains(a) && map.shrink(MARGIN - 0.01).contains(b));
        let back = mv.to_canvas(mv.to_map([400.0, 120.0]));
        assert!((back[0] - 400.0).abs() < 1e-3 && (back[1] - 120.0).abs() < 1e-3);
        // a press in the map pans the view so that point is in the middle
        let view = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 400.0));
        let pan = pan_to(view, 0.5, [400.0, 120.0]);
        assert_eq!(pan, vec2(400.0 - 1000.0, 120.0 - 400.0));
    }
}
