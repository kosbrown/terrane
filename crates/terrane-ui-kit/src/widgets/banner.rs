//! Banner (K1; the inspector's error banner, "Segment 5 to 6 climbs 14 %..."): a status-tinted
//! box with the status icon and word, a message, an optional action button and an optional
//! dismiss button. Colour is never the only signal: the status word is always shown.

use egui::{CornerRadius, Frame, Margin, Response, Stroke, Ui};

use crate::fonts::{self, TextRole, Weight};
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::{Button, ButtonKind, IconButton};
use crate::theme::tokens;
use crate::tokens::{Status, metrics};

/// What happened to a banner this pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BannerResponse {
    /// The action button was clicked.
    pub action: bool,
    /// The dismiss button was clicked.
    pub dismissed: bool,
}

/// A status banner.
pub struct Banner {
    status: Status,
    message: String,
    word: Option<String>,
    action: Option<(String, ButtonKind)>,
    dismissible: bool,
}

/// The icon of a status.
pub const fn status_icon(status: Status) -> Icon {
    match status {
        Status::Info => Icon::Info,
        Status::Ok => Icon::Success,
        Status::Warning => Icon::Warning,
        Status::Error => Icon::Error,
    }
}

impl Banner {
    /// A banner.
    pub fn new(status: Status, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            word: None,
            action: None,
            dismissible: false,
        }
    }

    /// Replace the status word (e.g. "1 issue").
    pub fn word(mut self, word: impl Into<String>) -> Self {
        self.word = Some(word.into());
        self
    }

    /// An action button (secondary by default).
    pub fn action(mut self, label: impl Into<String>, kind: ButtonKind) -> Self {
        self.action = Some((label.into(), kind));
        self
    }

    /// Show a dismiss button.
    pub fn dismissible(mut self, on: bool) -> Self {
        self.dismissible = on;
        self
    }

    /// Show it at full available width.
    pub fn show(self, ui: &mut Ui) -> BannerResponse {
        let t = tokens(ui.ctx());
        let base = ui.visuals().panel_fill;
        let color = t.status_color(self.status);
        let mut out = BannerResponse::default();
        let word = self
            .word
            .clone()
            .unwrap_or_else(|| self.status.word().to_owned());
        let frame = Frame::new()
            .fill(t.status_tint_over(self.status, base))
            .stroke(Stroke::new(metrics::BORDER, color.gamma_multiply(0.55)))
            .corner_radius(CornerRadius::same(metrics::RADIUS_CONTROL))
            .inner_margin(Margin::symmetric(10, 8));
        let resp: Response = frame
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    icons::show(ui, status_icon(self.status), metrics::ICON, color);
                    ui.label(
                        egui::RichText::new(&word)
                            .font(fonts::inter(metrics::TEXT_LABEL, Weight::SemiBold))
                            .color(t.status_text(self.status)),
                    );
                    if self.dismissible {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(IconButton::new(Icon::Close, "Dismiss")).clicked() {
                                out.dismissed = true;
                            }
                        });
                    }
                });
                ui.add(egui::Label::new(TextRole::Label.rich(&self.message).color(t.text)).wrap());
                if let Some((label, kind)) = &self.action {
                    ui.add_space(2.0);
                    let b = Button::new(label.as_str())
                        .kind(*kind)
                        .dense(true)
                        .min_width(ui.available_width());
                    if ui.add(b).clicked() {
                        out.action = true;
                    }
                }
            })
            .response;
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Alert, true, format!("{word}: {}", self.message))
        });
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(self.message.as_str(), HitRole::Banner, resp.rect).with_value(word),
        );
        out
    }
}
