//! Search field (K1; "Find a node" in the library): 28 px text field with a search icon and a
//! clear button while it has text. Escape clears the text; with no text it gives up focus.

use egui::{Rect, Response, TextEdit, Ui, Vec2, Widget};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::IconButton;
use crate::theme::tokens;
use crate::tokens::metrics;

/// A search field editing `text`.
pub struct SearchField<'a> {
    text: &'a mut String,
    hint: String,
    label: String,
    width: Option<f32>,
}

impl<'a> SearchField<'a> {
    /// `hint` is the placeholder (e.g. "Find a node"); the label defaults to "Search".
    pub fn new(text: &'a mut String, hint: impl Into<String>) -> Self {
        Self {
            text,
            hint: hint.into(),
            label: "Search".to_owned(),
            width: None,
        }
    }

    /// Accessible name and HitRegistry label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// Width (default: all available).
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w.max(96.0));
        self
    }
}

impl Widget for SearchField<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let w = self.width.unwrap_or_else(|| ui.available_width().max(96.0));
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(w, metrics::CONTROL_HEIGHT), egui::Sense::hover());
        let clear_w = if self.text.is_empty() {
            0.0
        } else {
            metrics::MIN_TARGET + 2.0
        };
        let edit_rect = Rect::from_min_max(
            egui::pos2(rect.left() + 28.0, rect.top()),
            egui::pos2(rect.right() - clear_w - 4.0, rect.bottom()),
        );
        // Field frame (drawn by us so the icon and clear button sit inside it); its shape slot
        // is reserved before the text so it paints behind it.
        let bg = ui.painter().add(egui::Shape::Noop);
        let mut response = ui.put(
            edit_rect,
            TextEdit::singleline(self.text)
                .hint_text(egui::RichText::new(self.hint.as_str()).color(t.text_secondary))
                .font(TextRole::Body.font())
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(0, 5))
                .desired_width(edit_rect.width())
                .align(egui::Align2::LEFT_CENTER),
        );
        let focused = response.has_focus();
        let border = if focused {
            t.accent
        } else if response.hovered() {
            t.control_border_hover
        } else {
            t.control_border
        };
        ui.painter().set(
            bg,
            egui::Shape::rect_filled(rect, metrics::RADIUS_CONTROL, t.field),
        );
        ui.painter().rect_stroke(
            rect,
            metrics::RADIUS_CONTROL,
            egui::Stroke::new(metrics::BORDER, border),
            egui::StrokeKind::Inside,
        );
        let icon_rect = Rect::from_center_size(
            egui::pos2(rect.left() + 14.0, rect.center().y),
            Vec2::splat(metrics::ICON),
        );
        icons::paint(ui, icon_rect, Icon::Search, metrics::ICON, t.text_secondary);
        let mut cleared = false;
        if !self.text.is_empty() {
            let br = Rect::from_center_size(
                egui::pos2(
                    rect.right() - 2.0 - metrics::MIN_TARGET * 0.5,
                    rect.center().y,
                ),
                Vec2::splat(metrics::MIN_TARGET),
            );
            let clear = ui.put(
                br,
                IconButton::new(Icon::Clear, "Clear search")
                    .size(metrics::MIN_TARGET)
                    .tooltip(false),
            );
            if clear.clicked() {
                cleared = true;
                response.request_focus();
            }
        }
        // TextEdit gives up focus on Escape itself; catch that pass too.
        if (focused || response.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.text.is_empty() {
                response.surrender_focus();
            } else {
                cleared = true;
                response.request_focus();
            }
        }
        if cleared {
            self.text.clear();
            response.mark_changed();
        }
        let response = response.accessible_name(self.label.as_str());
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(self.label.as_str(), HitRole::Search, &response)
                .with_value(self.text.clone()),
        );
        response
    }
}
