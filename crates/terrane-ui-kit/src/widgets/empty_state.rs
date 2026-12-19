//! Empty state (K1; HIG checklist "empty states with one primary button"): an icon, a title,
//! one line of help and at most one primary button, centred in the available space.

use egui::{Response, Ui};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::Button;
use crate::theme::tokens;

/// An empty state.
pub struct EmptyState {
    icon: Icon,
    title: String,
    message: String,
    action: Option<String>,
}

impl EmptyState {
    /// An empty state without a button.
    pub fn new(icon: Icon, title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            icon,
            title: title.into(),
            message: message.into(),
            action: None,
        }
    }

    /// The one primary button.
    pub fn action(mut self, label: impl Into<String>) -> Self {
        self.action = Some(label.into());
        self
    }

    /// Show it; returns the button's response when there is one.
    pub fn show(self, ui: &mut Ui) -> Option<Response> {
        let t = tokens(ui.ctx());
        let mut button = None;
        let r = ui
            .vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                icons::show(ui, self.icon, 32.0, t.text_secondary);
                ui.label(TextRole::Title.rich(&self.title).color(t.text));
                ui.add(
                    egui::Label::new(TextRole::Label.rich(&self.message).color(t.text_secondary))
                        .wrap(),
                );
                if let Some(a) = &self.action {
                    ui.add_space(6.0);
                    button = Some(ui.add(Button::primary(a.as_str())));
                }
            })
            .response;
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(self.title.as_str(), HitRole::Label, r.rect),
        );
        button
    }
}
