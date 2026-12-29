//! Toasts (K1): short notices stacked at the bottom right above the status bar. Each has a
//! status icon and word, a message, optional actions and a close button, and disappears after its
//! time (6 s by default; errors stay until closed).

use egui::{Align2, Area, Context, CornerRadius, Frame, Id, Margin, Order, Stroke, UiBuilder};

use crate::fonts::{self, TextRole, Weight};
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::{Button, IconButton};
use crate::theme::tokens;
use crate::tokens::{Status, Tokens, metrics};
use crate::widgets::banner::status_icon;

/// Default life of a toast, seconds.
pub const DEFAULT_SECONDS: f64 = 6.0;
/// Width of a toast card, in points.
const TOAST_WIDTH_PT: f32 = 340.0;
/// Horizontal inner margin of a toast card, in points (its content is the width less two).
const TOAST_MARGIN_X_PT: i8 = 12;

/// One toast.
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    /// Id, unique within its [`Toasts`].
    pub id: u64,
    /// Status.
    pub status: Status,
    /// Message.
    pub text: String,
    /// Labels of the action buttons; of several, the first is the primary one.
    pub actions: Vec<String>,
    /// Life in seconds; `None` stays until closed.
    pub seconds: Option<f64>,
    created: Option<f64>,
}

/// What the user did with toasts this pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToastEvent {
    /// An action of a toast was clicked (the toast closes): the toast and the action's place.
    Action(u64, usize),
    /// A toast was closed by its button.
    Closed(u64),
    /// A toast timed out.
    Expired(u64),
}

/// The toast queue of a window. A new toast never takes the keyboard focus: the user can be in
/// the middle of something else, and Space or Enter would press its button. Toasts are the
/// last in the Tab order: without a focus anywhere, Shift+Tab goes to their last button.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toasts {
    items: Vec<Toast>,
    next: u64,
}

impl Toasts {
    /// An empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a toast; errors stay until closed, others last [`DEFAULT_SECONDS`]. An error or a
    /// warning that is still on the screen is not added again: a drag past a limit fails in each
    /// frame.
    pub fn push(&mut self, status: Status, text: impl Into<String>) -> u64 {
        let text = text.into();
        if matches!(status, Status::Error | Status::Warning)
            && let Some(t) = self
                .items
                .iter()
                .find(|t| t.status == status && t.text == text && t.actions.is_empty())
        {
            return t.id;
        }
        let seconds = if status == Status::Error {
            None
        } else {
            Some(DEFAULT_SECONDS)
        };
        self.push_full(status, text, None, seconds)
    }

    /// Add a toast with every option.
    pub fn push_full(
        &mut self,
        status: Status,
        text: impl Into<String>,
        action: Option<String>,
        seconds: Option<f64>,
    ) -> u64 {
        self.push_actions(status, text, action.into_iter().collect(), seconds)
    }

    /// Add a toast with several actions.
    pub fn push_actions(
        &mut self,
        status: Status,
        text: impl Into<String>,
        actions: Vec<String>,
        seconds: Option<f64>,
    ) -> u64 {
        self.next += 1;
        self.items.push(Toast {
            id: self.next,
            status,
            text: text.into(),
            actions,
            seconds,
            created: None,
        });
        self.next
    }

    /// Change the text of a toast (a progress line); false when the toast is gone.
    pub fn set_text(&mut self, id: u64, text: impl Into<String>) -> bool {
        match self.items.iter_mut().find(|t| t.id == id) {
            Some(t) => {
                t.text = text.into();
                true
            }
            None => false,
        }
    }

    /// Remove a toast.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let n = self.items.len();
        self.items.retain(|t| t.id != id);
        n != self.items.len()
    }

    /// The toasts, oldest first.
    pub fn items(&self) -> &[Toast] {
        &self.items
    }

    /// Number of toasts.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// No toasts.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Drop toasts older than their life at time `now` (seconds); stamps new ones with `now`.
    pub fn expire(&mut self, now: f64) -> Vec<ToastEvent> {
        let mut events = Vec::new();
        for t in &mut self.items {
            if t.created.is_none() {
                t.created = Some(now);
            }
        }
        self.items.retain(|t| {
            let keep = match (t.seconds, t.created) {
                (Some(s), Some(c)) => now - c < s,
                _ => true,
            };
            if !keep {
                events.push(ToastEvent::Expired(t.id));
            }
            keep
        });
        events
    }

    /// Show the toasts (bottom right of the screen, `bottom_inset` above the bottom edge) and
    /// return what happened.
    pub fn show(&mut self, ctx: &Context, bottom_inset: f32) -> Vec<ToastEvent> {
        let now = ctx.input(|i| i.time);
        let mut events = self.expire(now);
        if self.items.is_empty() {
            return events;
        }
        let t = tokens(ctx);
        let mut remove = Vec::new();
        Area::new(Id::unique("terrane-ui-kit::toasts"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -bottom_inset))
            .show(ctx, |ui| {
                ui.set_max_width(TOAST_WIDTH_PT);
                for toast in self.items.iter().rev() {
                    // Ids from the toast, not from its place: the keyboard focus must not pass
                    // to a button of another toast that comes to the same place.
                    let id = Id::unique(("terrane-ui-kit::toast", toast.id));
                    ui.scope_builder(UiBuilder::new().scope_id(id), |ui| {
                        toast_card(ui, &t, toast, &mut remove);
                    });
                    ui.add_space(8.0);
                }
            });
        for e in &remove {
            if let ToastEvent::Action(id, _) | ToastEvent::Closed(id) = e {
                self.dismiss(*id);
            }
        }
        events.extend(remove);
        // Wake up for the next expiry.
        if let Some(next) = self
            .items
            .iter()
            .filter_map(|t| Some(t.created? + t.seconds? - now))
            .reduce(f64::min)
        {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(next.max(0.0)));
        }
        events
    }
}

/// One toast card: status icon and word, close button, text and action buttons. A click on
/// Close or an action goes to `remove`.
fn toast_card(ui: &mut egui::Ui, t: &Tokens, toast: &Toast, remove: &mut Vec<ToastEvent>) {
    let frame = Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(metrics::BORDER, t.control_border))
        .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
        .inner_margin(Margin::symmetric(TOAST_MARGIN_X_PT, 8))
        .shadow(ui.visuals().popup_shadow);
    let r = frame
        .show(ui, |ui| {
            ui.set_width(TOAST_WIDTH_PT - 2.0 * f32::from(TOAST_MARGIN_X_PT));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                icons::show(
                    ui,
                    status_icon(toast.status),
                    metrics::ICON,
                    t.status_color(toast.status),
                );
                ui.label(
                    egui::RichText::new(toast.status.word())
                        .font(fonts::inter(metrics::TEXT_LABEL, Weight::SemiBold))
                        .color(t.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = format!("Close {}", toast.text);
                    if ui
                        .add(IconButton::new(Icon::Close, close.as_str()).tooltip(false))
                        .clicked()
                    {
                        remove.push(ToastEvent::Closed(toast.id));
                    }
                });
            });
            ui.add(egui::Label::new(TextRole::Label.rich(&toast.text).color(t.text)).wrap());
            if toast.actions.is_empty() {
                return;
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                for (i, a) in toast.actions.iter().enumerate() {
                    let button = if i == 0 && toast.actions.len() > 1 {
                        Button::primary(a.as_str())
                    } else {
                        Button::new(a.as_str())
                    };
                    if ui.add(button.dense(true)).clicked() {
                        remove.push(ToastEvent::Action(toast.id, i));
                    }
                }
            });
        })
        .response;
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(toast.text.as_str(), HitRole::Toast, r.rect).with_value(toast.status.word()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_problem_is_on_the_screen_one_time() {
        let mut q = Toasts::new();
        let a = q.push(Status::Error, "Too large");
        assert_eq!(q.push(Status::Error, "Too large"), a);
        q.push(Status::Error, "Another error");
        let w = q.push(Status::Warning, "Too large");
        assert_eq!(q.push(Status::Warning, "Too large"), w);
        q.push(Status::Ok, "Saved");
        q.push(Status::Ok, "Saved");
        assert_eq!(q.len(), 5, "only problems join");
    }

    #[test]
    fn queue_and_expiry() {
        let mut q = Toasts::new();
        assert!(q.is_empty());
        let a = q.push(Status::Ok, "Saved");
        let b = q.push(Status::Error, "Could not write the file");
        let c = q.push_full(Status::Info, "Build done", Some("Show".into()), Some(1.0));
        assert_eq!(q.len(), 3);
        assert!(q.expire(10.0).is_empty());
        assert_eq!(q.expire(11.5), vec![ToastEvent::Expired(c)]);
        assert_eq!(q.expire(16.0), vec![ToastEvent::Expired(a)]);
        assert_eq!(q.items().len(), 1);
        assert_eq!(q.items()[0].id, b);
        assert!(q.expire(1e6).is_empty());
        assert!(q.set_text(b, "Could not write"));
        assert_eq!(q.items()[0].text, "Could not write");
        assert!(q.dismiss(b));
        assert!(!q.dismiss(b));
        assert!(!q.set_text(b, "gone"));
    }
}
