//! Sheet (K1; HIG checklist "sheets only for decisions that block", "destructive buttons never
//! default"): a modal dialog over a scrim with a title, a body and a row of buttons.
//!
//! Keyboard: focus starts on the Cancel button (on the default button with
//! [`Sheet::focus_default`]); Tab moves between buttons; Enter on a focused button presses it;
//! Enter elsewhere presses only a button with role [`SheetButtonRole::Default`] (a destructive
//! button is never the default); Escape cancels.

use egui::{Context, CornerRadius, Frame, Id, Key, Margin, Modal, Stroke};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::controls::{Button, ButtonKind};
use crate::theme::tokens;
use crate::tokens::metrics;

/// Role of a sheet button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetButtonRole {
    /// Closes without acting (Escape).
    Cancel,
    /// The safe main action (primary style, Enter).
    Default,
    /// A destructive action (error style, never triggered by Enter alone).
    Destructive,
    /// Any other action (secondary style).
    Other,
}

/// What happened to a sheet this pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SheetResponse {
    /// Index of the button pressed (by click or keyboard).
    pub pressed: Option<usize>,
    /// Cancelled (Escape, the Cancel button or a click outside).
    pub cancelled: bool,
}

/// A modal sheet.
pub struct Sheet {
    id: Id,
    title: String,
    message: Option<String>,
    buttons: Vec<(String, SheetButtonRole)>,
    width: f32,
    focus_default: bool,
}

/// Frames in which a new sheet takes the focus back to its first button.
const FOCUS_FRAMES: u8 = 3;

impl Sheet {
    /// A sheet with a title.
    pub fn new(id_salt: impl std::hash::Hash + std::fmt::Debug, title: impl Into<String>) -> Self {
        Self {
            id: Id::unique(("terrane-ui-kit::sheet", id_salt)),
            title: title.into(),
            message: None,
            buttons: Vec::new(),
            width: 420.0,
            focus_default: false,
        }
    }

    /// Body text under the title.
    pub fn message(mut self, text: impl Into<String>) -> Self {
        self.message = Some(text.into());
        self
    }

    /// Add a button (shown left to right in the order added, right-aligned).
    pub fn button(mut self, label: impl Into<String>, role: SheetButtonRole) -> Self {
        self.buttons.push((label.into(), role));
        self
    }

    /// Width in points.
    pub fn width(mut self, w: f32) -> Self {
        self.width = w.max(240.0);
        self
    }

    /// Start with the focus on the `Default` button instead of Cancel: for a sheet the user
    /// opened to do its main action (a form), so Space does that action, not Cancel. A sheet
    /// that asks before a change keeps the focus on Cancel.
    pub fn focus_default(mut self) -> Self {
        self.focus_default = true;
        self
    }

    /// The index of the button Enter presses: the first `Default` button, never a destructive one.
    pub fn enter_button(&self) -> Option<usize> {
        self.buttons
            .iter()
            .position(|(_, r)| *r == SheetButtonRole::Default)
    }

    /// The index of the Cancel button.
    pub fn cancel_button(&self) -> Option<usize> {
        self.buttons
            .iter()
            .position(|(_, r)| *r == SheetButtonRole::Cancel)
    }

    /// Show the sheet this pass, with `body` under the message.
    pub fn show(self, ctx: &Context, body: impl FnOnce(&mut egui::Ui)) -> SheetResponse {
        let t = tokens(ctx);
        let mut out = SheetResponse::default();
        let enter = self.enter_button();
        let cancel = self.cancel_button();
        let first_focus = if self.focus_default {
            enter.or(cancel)
        } else {
            cancel.or(enter)
        };
        // the first frames of the sheet: its first button asks for the focus while the focus is
        // outside the sheet (a card that appears in the same frame, the tutorial offer, takes it)
        let first_key = self.id.with("opened");
        let frame_no = ctx.data(|d| d.get_temp::<u8>(first_key).unwrap_or(0));
        let focus_outside = ctx
            .memory(|m| m.focused())
            .and_then(|id| ctx.read_response(id))
            .is_none_or(|r| r.layer_id != egui::LayerId::new(egui::Order::Foreground, self.id));
        let first = frame_no < FOCUS_FRAMES && focus_outside;
        let frame_no = if focus_outside {
            frame_no.saturating_add(1)
        } else {
            FOCUS_FRAMES
        };
        ctx.data_mut(|d| d.insert_temp(first_key, frame_no));
        let frame = Frame::new()
            .fill(t.panel)
            .stroke(Stroke::new(metrics::BORDER, t.control_border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_DIALOG))
            .inner_margin(Margin::same(20))
            .shadow(ctx.style_of(ctx.theme()).visuals.window_shadow);
        let modal = Modal::new(self.id)
            .backdrop_color(t.scrim)
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(self.width);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(TextRole::Title.rich(&self.title).color(t.text));
                if let Some(m) = &self.message {
                    ui.add(egui::Label::new(TextRole::Body.rich(m).color(t.text_secondary)).wrap());
                }
                body(ui);
                ui.add_space(8.0);
                let mut any_focus = false;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for (i, (label, role)) in self.buttons.iter().enumerate().rev() {
                        let kind = match role {
                            SheetButtonRole::Default => ButtonKind::Primary,
                            SheetButtonRole::Destructive => ButtonKind::Destructive,
                            SheetButtonRole::Cancel | SheetButtonRole::Other => {
                                ButtonKind::Secondary
                            }
                        };
                        let r = ui.add(Button::new(label.as_str()).kind(kind).min_width(80.0));
                        if first && Some(i) == first_focus {
                            r.request_focus();
                        }
                        any_focus |= r.has_focus();
                        if r.clicked() {
                            out.pressed = Some(i);
                        }
                    }
                });
                any_focus
            });
        let (escape, enter_key) =
            ctx.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
        if out.pressed.is_none() && enter_key && !modal.inner {
            out.pressed = enter;
        }
        if out.pressed.is_some() && out.pressed == cancel {
            out.cancelled = true;
        }
        if escape || modal.backdrop_response.clicked() {
            out.cancelled = true;
            out.pressed = None;
        }
        HitRegistry::register(
            ctx,
            HitEntry::new(self.title.as_str(), HitRole::Sheet, modal.response.rect),
        );
        if out.cancelled || out.pressed.is_some() {
            ctx.data_mut(|d| d.remove::<u8>(first_key));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn destructive_is_never_default() {
        let s = Sheet::new("x", "Delete 3 nodes?")
            .button("Delete", SheetButtonRole::Destructive)
            .button("Cancel", SheetButtonRole::Cancel);
        assert_eq!(s.enter_button(), None);
        assert_eq!(s.cancel_button(), Some(1));
        let s = Sheet::new("y", "Save changes?")
            .button("Don't save", SheetButtonRole::Destructive)
            .button("Cancel", SheetButtonRole::Cancel)
            .button("Save", SheetButtonRole::Default)
            .width(10.0)
            .message("m");
        assert_eq!(s.enter_button(), Some(2));
        assert_eq!(s.width, 240.0);
    }
}
