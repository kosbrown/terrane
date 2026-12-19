//! Disclosure (K1; collapsible inspector sections "Water", "Sediment" and library groups):
//! a 26 px header row with a chevron that shows or hides its body.
//!
//! Keyboard: Tab focuses the header; Enter or Space toggles; Right opens, Left closes.

use egui::{
    CornerRadius, EventFilter, Id, Key, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2,
    WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::tokens;
use crate::tokens::metrics;

/// Result of [`Disclosure::show`].
pub struct DisclosureResponse<R> {
    /// The header row.
    pub header: Response,
    /// Open after this pass.
    pub open: bool,
    /// The body's return value when open.
    pub body: Option<R>,
}

/// A collapsible section.
pub struct Disclosure {
    label: String,
    id: Id,
    default_open: bool,
    trailing: Option<String>,
}

impl Disclosure {
    /// A section; its open state is kept in egui memory under an id from `label`.
    pub fn new(label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            id: Id::unique(("terrane-ui-kit::disclosure", label.clone())),
            label,
            default_open: true,
            trailing: None,
        }
    }

    /// Use an explicit id salt (two sections with the same label).
    pub fn id_salt(mut self, salt: impl std::hash::Hash + std::fmt::Debug) -> Self {
        self.id = Id::unique(("terrane-ui-kit::disclosure", salt));
        self
    }

    /// Initial state.
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Secondary text at the right of the header (a count, a value).
    pub fn trailing(mut self, text: impl Into<String>) -> Self {
        self.trailing = Some(text.into());
        self
    }

    /// Whether the section with this id is open.
    pub fn is_open(&self, ui: &Ui) -> bool {
        ui.data(|d| d.get_temp::<bool>(self.id))
            .unwrap_or(self.default_open)
    }

    /// Show the header and, when open, the body.
    pub fn show<R>(self, ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> DisclosureResponse<R> {
        let t = tokens(ui.ctx());
        let mut open = self.is_open(ui);
        let w = ui.available_width().max(metrics::MIN_TARGET);
        let (rect, mut header) =
            ui.allocate_exact_size(Vec2::new(w, metrics::CONTROL_HEIGHT_DENSE), Sense::click());
        let mut toggled = header.clicked();
        if header.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    header.id,
                    EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let (right, left) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowRight),
                    i.key_pressed(Key::ArrowLeft),
                )
            });
            if (right && !open) || (left && open) {
                toggled = true;
            }
        }
        if toggled {
            open = !open;
            header.mark_changed();
            ui.data_mut(|d| d.insert_temp(self.id, open));
        }
        header.widget_info(|| {
            let mut i = WidgetInfo::labeled(Role::Button, ui.is_enabled(), &self.label);
            i.selected = Some(open);
            i
        });
        if ui.is_rect_visible(rect) {
            if header.hovered() {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    t.row_hover,
                );
            }
            let chev = Rect::from_center_size(
                egui::pos2(
                    rect.left() + 4.0 + metrics::ICON_SMALL * 0.5,
                    rect.center().y,
                ),
                Vec2::splat(metrics::ICON_SMALL),
            );
            let icon = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            icons::paint(ui, chev, icon, metrics::ICON_SMALL, t.text_secondary);
            crate::theme::controls::paint_text(
                ui,
                chev.right() + 6.0,
                rect.center().y,
                &self.label,
                TextRole::Label,
                t.text_secondary,
            );
            if let Some(tr) = &self.trailing {
                let g = ui.painter().layout_no_wrap(
                    tr.clone(),
                    TextRole::Caption.font(),
                    t.text_secondary,
                );
                ui.painter().galley(
                    egui::pos2(
                        rect.right() - 6.0 - g.size().x,
                        rect.center().y - g.size().y * 0.5,
                    ),
                    g,
                    t.text_secondary,
                );
            }
            if header.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    Stroke::new(metrics::FOCUS_RING, t.focus),
                    StrokeKind::Inside,
                );
            }
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(self.label.as_str(), HitRole::Disclosure, &header)
                .with_selected(open),
        );
        let body = if open {
            Some(ui.indent(self.id.with("body"), body).inner)
        } else {
            None
        };
        DisclosureResponse { header, open, body }
    }
}
