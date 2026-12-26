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

/// Gap between the image and its caption.
const CAPTION_GAP: f32 = 2.0;

/// Height reserved for a one-line caption (gap included).
const CAPTION_MIN_H: f32 = 16.0;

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

    /// Width of the widest word of `label` in the caption font. A caption is never narrower
    /// than this, so a long word ("Temperature", "Precipitation") is not broken in the middle.
    pub fn widest_word(ui: &Ui, label: &str) -> f32 {
        let t = tokens(ui.ctx());
        label
            .split_whitespace()
            .map(|w| {
                ui.painter()
                    .layout_no_wrap(w.to_string(), TextRole::Caption.font(), t.text_secondary)
                    .size()
                    .x
            })
            .fold(0.0, f32::max)
    }
}

impl Widget for Thumbnail {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        // the caption wraps at the image width ("Wetness index", "Shore distance" take two
        // lines): reserve its whole height, so the widget below does not cover the second line.
        // A word wider than the image makes the caption (and the widget) wider: words are
        // never broken in the middle.
        let caption_w = if self.caption {
            self.size.x.max(Self::widest_word(ui, &self.label).ceil())
        } else {
            self.size.x
        };
        let caption = self.caption.then(|| {
            ui.painter().layout(
                self.label.clone(),
                TextRole::Caption.font(),
                t.text_secondary,
                caption_w,
            )
        });
        let cap_h = caption
            .as_ref()
            .map_or(0.0, |g| (g.size().y + CAPTION_GAP).max(CAPTION_MIN_H));
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(caption_w, self.size.y + cap_h), Sense::click());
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
            if let Some(g) = caption {
                ui.painter().galley(
                    egui::pos2(img.left(), img.bottom() + CAPTION_GAP),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The size of a thumbnail of `label` and the number of caption rows.
    fn laid_out(label: &str) -> (egui::Vec2, usize) {
        let ctx = egui::Context::default();
        crate::theme::Theme::dark().apply(&ctx);
        let mut out = (egui::Vec2::ZERO, 0);
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = ui.add(Thumbnail::new(None, label));
            let w = Thumbnail::widest_word(ui, label).ceil().max(56.0);
            let g = ui.painter().layout(
                label.to_string(),
                TextRole::Caption.font(),
                egui::Color32::WHITE,
                w,
            );
            out = (r.rect.size(), g.rows.len());
        });
        full.textures_delta.clear();
        out
    }

    #[test]
    fn a_long_word_widens_the_caption_and_is_not_broken() {
        // Climate's "Temperature" and Weather State's "Precipitation" are wider than 56 px
        for label in ["Temperature", "Precipitation"] {
            let (size, rows) = laid_out(label);
            assert!(size.x > 56.0, "{label}: {size:?}");
            assert_eq!(rows, 1, "{label} is on one line");
        }
        // short labels keep the image width; two words still wrap at a space
        let (mask, _) = laid_out("Mask");
        assert_eq!(mask.x, 56.0);
        let (two, rows) = laid_out("Wetness index");
        assert_eq!(two.x, 56.0);
        assert_eq!(rows, 2);
    }

    /// The height a thumbnail of `label` takes, and the height of its caption text.
    fn heights(label: &str) -> (f32, f32) {
        let ctx = egui::Context::default();
        crate::theme::Theme::dark().apply(&ctx);
        let mut out = (0.0, 0.0);
        let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = ui.add(Thumbnail::new(None, label));
            let g = ui.painter().layout(
                label.to_string(),
                TextRole::Caption.font(),
                egui::Color32::WHITE,
                56.0,
            );
            out = (r.rect.height(), g.size().y);
        });
        full.textures_delta.clear();
        out
    }

    #[test]
    fn a_two_line_caption_gets_its_whole_height() {
        let (one, one_text) = heights("Mask");
        assert_eq!(one, 56.0 + CAPTION_MIN_H);
        assert!(one_text + CAPTION_GAP <= CAPTION_MIN_H);
        // "Wetness index" (Drainage Metrics) wraps at the 56 px image width
        let (two, two_text) = heights("Wetness index");
        assert!(two_text > one_text * 1.5, "the caption wraps: {two_text}");
        assert!(
            two >= 56.0 + CAPTION_GAP + two_text,
            "the caption fits in the widget: {two} < {}",
            56.0 + CAPTION_GAP + two_text
        );
    }
}
