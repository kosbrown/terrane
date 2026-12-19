//! Thumbnail (K1; output previews "Height", "Flow", "Wear", "Deposit" in the inspector): an
//! image with a caption under it. Clickable and focusable; the selected one has an accent
//! border. With no texture it shows a placeholder.

use egui::{
    CornerRadius, Rect, Response, Role, Sense, Stroke, StrokeKind, TextureId, Ui, Vec2, Widget,
    WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::focus_ring;
use crate::theme::tokens;
use crate::tokens::metrics;

/// A thumbnail.
pub struct Thumbnail {
    texture: Option<TextureId>,
    label: String,
    size: Vec2,
    selected: bool,
    caption: bool,
}

impl Thumbnail {
    /// A 56 x 56 thumbnail captioned with `label`.
    pub fn new(texture: Option<TextureId>, label: impl Into<String>) -> Self {
        Self {
            texture,
            label: label.into(),
            size: Vec2::splat(56.0),
            selected: false,
            caption: true,
        }
    }

    /// Image size (at least 24 x 24).
    pub fn size(mut self, size: Vec2) -> Self {
        self.size = size.max(Vec2::splat(metrics::MIN_TARGET));
        self
    }

    /// Selected state.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Show the caption under the image (default on).
    pub fn caption(mut self, on: bool) -> Self {
        self.caption = on;
        self
    }
}

impl Widget for Thumbnail {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let cap_h = if self.caption { 16.0 } else { 0.0 };
        let (rect, response) =
            ui.allocate_exact_size(self.size + Vec2::new(0.0, cap_h), Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(Role::Image, ui.is_enabled(), self.selected, &self.label)
        });
        if ui.is_rect_visible(rect) {
            let img = Rect::from_min_size(rect.min, self.size);
            let r = CornerRadius::same(metrics::RADIUS_CONTROL);
            match self.texture {
                Some(tex) => {
                    ui.painter().rect_filled(img, r, t.field);
                    ui.painter().add(
                        egui::epaint::RectShape::filled(img, r, egui::Color32::WHITE).with_texture(
                            tex,
                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        ),
                    );
                }
                None => {
                    ui.painter().rect_filled(img, r, t.field);
                    icons::paint(ui, img, Icon::Image, metrics::ICON, t.text_secondary);
                }
            }
            let (w, c) = if self.selected {
                (2.0, t.accent)
            } else if response.hovered() {
                (1.0, t.control_border_hover)
            } else {
                (1.0, t.separator)
            };
            ui.painter()
                .rect_stroke(img, r, Stroke::new(w, c), StrokeKind::Inside);
            if self.caption {
                let g = ui.painter().layout(
                    self.label.clone(),
                    TextRole::Caption.font(),
                    t.text_secondary,
                    self.size.x,
                );
                ui.painter().galley(
                    egui::pos2(img.left(), img.bottom() + 2.0),
                    g,
                    t.text_secondary,
                );
            }
            focus_ring(ui, img, &response);
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(self.label.as_str(), HitRole::Thumbnail, &response)
                .with_selected(self.selected),
        );
        response
    }
}
