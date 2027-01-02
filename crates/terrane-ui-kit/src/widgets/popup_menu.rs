//! Pop-up menu (K1): a drop-down button that picks one of several options (`select.tl-input`
//! in the mockup, e.g. "No override", "Draft 4K"), and [`MenuItem`], the 26 px menu row shared
//! by pop-up menus, context menus and the toolbar overflow.
//!
//! Keyboard: Tab focuses the button, Enter or Space opens the list with focus on the current
//! option, Up and Down move, Enter picks, Escape closes. A list that is taller than the room
//! above or below the button gets a scroll bar; it opens at the current option and follows the
//! keyboard.

use egui::{
    Align, Align2, Color32, CornerRadius, Id, Key, Painter, Popup, PopupCloseBehavior, Rect,
    Response, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, Widget, WidgetInfo,
};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::{self, Icon};
use crate::theme::controls::focus_ring;
use crate::theme::tokens;
use crate::tokens::metrics;

/// Space between the parts of a row.
const ITEM_GAP: f32 = 8.0;

/// A 26 px menu row: optional check mark or icon, label, trailing key cap text.
#[derive(Clone, Debug)]
pub struct MenuItem {
    label: String,
    shortcut: Option<String>,
    icon: Option<Icon>,
    checked: Option<bool>,
    destructive: bool,
    preview: f32,
}

impl MenuItem {
    /// A plain item.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            shortcut: None,
            icon: None,
            checked: None,
            destructive: false,
            preview: 0.0,
        }
    }

    /// Trailing shortcut text (e.g. `"Ctrl Z"`).
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }

    /// Optional shortcut.
    pub fn shortcut_opt(mut self, keys: Option<&str>) -> Self {
        self.shortcut = keys.map(str::to_owned);
        self
    }

    /// Leading icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Check-mark item (radio or toggle); `true` shows the mark and the accent tint.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    /// Free room `width` points wide before the label, for a small picture ([`PopupMenu::preview`]).
    pub fn preview_room(mut self, width: f32) -> Self {
        self.preview = width.max(0.0);
        self
    }

    /// Width before the label: the check mark or icon, then the room of the picture.
    fn lead(&self) -> f32 {
        let mark = if self.icon.is_some() || self.checked.is_some() {
            metrics::ICON + ITEM_GAP
        } else {
            0.0
        };
        let preview = if self.preview > 0.0 {
            self.preview + ITEM_GAP
        } else {
            0.0
        };
        mark + preview
    }

    /// Error-coloured label (delete and similar).
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }
}

impl Widget for MenuItem {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let color = if self.destructive { t.error } else { t.text };
        let label_g = ui
            .painter()
            .layout_no_wrap(self.label.clone(), TextRole::Body.font(), color);
        let key_g = self.shortcut.as_ref().map(|k| {
            ui.painter()
                .layout_no_wrap(k.clone(), TextRole::Key.font(), t.text_secondary)
        });
        let lead = self.lead();
        let natural =
            8.0 + lead + label_g.size().x + key_g.as_ref().map_or(0.0, |k| 24.0 + k.size().x) + 8.0;
        let width = natural.max(ui.available_width()).max(metrics::MIN_TARGET);
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(width, metrics::CONTROL_HEIGHT_DENSE),
            Sense::click(),
        );
        response.widget_info(|| match self.checked {
            Some(c) => {
                WidgetInfo::selected(Role::MenuItemCheckBox, ui.is_enabled(), c, &self.label)
            }
            None => WidgetInfo::labeled(Role::MenuItem, ui.is_enabled(), &self.label),
        });
        if ui.is_rect_visible(rect) {
            let hot = response.hovered() || response.has_focus();
            let fill = if hot {
                t.row_hover
            } else if self.checked == Some(true) {
                t.tint_over(t.card)
            } else {
                Color32::TRANSPARENT
            };
            ui.painter()
                .rect_filled(rect, CornerRadius::same(metrics::RADIUS_CONTROL), fill);
            let mut x = rect.left() + 8.0;
            let icon_rect = Rect::from_min_size(
                egui::pos2(x, rect.center().y - metrics::ICON * 0.5),
                Vec2::splat(metrics::ICON),
            );
            if self.checked == Some(true) {
                icons::paint(ui, icon_rect, Icon::Check, metrics::ICON, t.accent_text);
            } else if let Some(icon) = self.icon {
                icons::paint(ui, icon_rect, icon, metrics::ICON, t.text_secondary);
            }
            x += lead;
            ui.painter().galley(
                egui::pos2(x, rect.center().y - label_g.size().y * 0.5),
                label_g,
                color,
            );
            if let Some(k) = key_g {
                let pos = Align2::RIGHT_CENTER
                    .align_size_within_rect(k.size(), rect.shrink2(egui::vec2(8.0, 0.0)))
                    .min;
                ui.painter().galley(pos, k, t.text_secondary);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(metrics::RADIUS_CONTROL),
                    Stroke::new(metrics::FOCUS_RING, t.focus),
                    StrokeKind::Inside,
                );
            }
        }
        let mut entry = HitEntry::from_response(self.label.as_str(), HitRole::MenuItem, &response);
        if let Some(c) = self.checked {
            entry = entry.with_selected(c);
        }
        HitRegistry::register(ui.ctx(), entry);
        response
    }
}

/// Room between a long list and the edge of the window, with the frame of the list.
const LIST_MARGIN: f32 = 20.0;
/// Size of the small picture of an option.
const PREVIEW_SIZE: Vec2 = Vec2::new(56.0, 12.0);
/// Width of the scroll bar of a long list.
const SCROLL_BAR_WIDTH: f32 = 8.0;
/// A list keeps at least this height, also beside a button in the middle of a very low window.
const MIN_LIST_HEIGHT: f32 = 4.0 * metrics::CONTROL_HEIGHT_DENSE;

/// The most height of the list of a button at `button` in the window `screen`: the larger room,
/// above or below the button, without the height `other` of the other rows.
fn list_height(button: Rect, screen: Rect, other: f32) -> f32 {
    let below = screen.bottom() - button.bottom();
    let above = button.top() - screen.top();
    (below.max(above) - LIST_MARGIN - other).max(MIN_LIST_HEIGHT)
}

/// The rows `add` of the pop-up of a button at `button`. They get a scroll bar when they are
/// taller than the room above or below the button. `other` is the height of the rows of the
/// pop-up that do not scroll. The caller keeps the row with the keyboard focus in view
/// (`scroll_to_me`).
pub fn scrolling_rows<R>(
    ui: &mut Ui,
    button: Rect,
    other: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    // the bar has its own room beside the rows: it is always in view when it is needed
    ui.spacing_mut().scroll = egui::style::ScrollStyle {
        foreground_color: true, // the fill of a button is too dark for the handle
        bar_width: SCROLL_BAR_WIDTH,
        ..egui::style::ScrollStyle::solid()
    };
    ScrollArea::vertical()
        .max_height(list_height(button, ui.ctx().content_rect(), other))
        .show(ui, add)
        .inner
}

/// A drop-down that picks one of `options` into `selected`.
pub struct PopupMenu<'a> {
    label: String,
    selected: &'a mut usize,
    options: &'a [&'a str],
    width: Option<f32>,
    preview: Option<PaintPreview<'a>>,
}

/// Paints the small picture of an option (by its index) into the rectangle.
type PaintPreview<'a> = &'a dyn Fn(usize, &Painter, Rect);

impl<'a> PopupMenu<'a> {
    /// `label` is the accessible name and HitRegistry label of the button (e.g. "Resolution");
    /// the button shows the current option.
    pub fn new(label: impl Into<String>, selected: &'a mut usize, options: &'a [&'a str]) -> Self {
        Self {
            label: label.into(),
            selected,
            options,
            width: None,
            preview: None,
        }
    }

    /// A small picture before the name of every option in the list (for example the colours of a
    /// palette): `paint` gets the index of the option.
    pub fn preview(mut self, paint: PaintPreview<'a>) -> Self {
        self.preview = Some(paint);
        self
    }

    /// Fixed button width.
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w.max(metrics::MIN_TARGET));
        self
    }

    /// The width of a button that shows a text of this width in full.
    pub fn width_for(text: f32) -> f32 {
        8.0 + text + 6.0 + metrics::ICON_SMALL + 6.0
    }
}

impl Widget for PopupMenu<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let t = tokens(ui.ctx());
        let current = self
            .options
            .get(*self.selected)
            .copied()
            .unwrap_or_default()
            .to_owned();
        let g = ui
            .painter()
            .layout_no_wrap(current.clone(), TextRole::Button.font(), t.text);
        let width = self.width.unwrap_or(PopupMenu::width_for(g.size().x));
        let (rect, mut response) = ui.allocate_exact_size(
            egui::vec2(width, metrics::CONTROL_HEIGHT_DENSE),
            Sense::click(),
        );
        let popup_id = Popup::default_response_id(&response);
        let open_before = Popup::is_id_open(ui.ctx(), popup_id);
        response.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), &self.label);
            info.current_text_value = Some(current.clone());
            info
        });
        if ui.is_rect_visible(rect) {
            let hot = response.hovered() || response.has_focus() || open_before;
            let (fill, border) = if open_before {
                (t.tint_over(t.card), t.accent)
            } else if hot {
                (t.row_hover, t.control_border_hover)
            } else {
                (t.card, t.control_border)
            };
            ui.painter().rect(
                rect,
                CornerRadius::same(metrics::RADIUS_CONTROL),
                fill,
                Stroke::new(metrics::BORDER, border),
                StrokeKind::Inside,
            );
            let clip = rect.shrink2(egui::vec2(8.0, 0.0));
            ui.painter().with_clip_rect(clip).galley(
                egui::pos2(clip.left(), rect.center().y - g.size().y * 0.5),
                g,
                t.text,
            );
            let chev = Rect::from_center_size(
                egui::pos2(
                    rect.right() - 6.0 - metrics::ICON_SMALL * 0.5,
                    rect.center().y,
                ),
                Vec2::splat(metrics::ICON_SMALL),
            );
            icons::paint(
                ui,
                chev,
                Icon::ChevronDown,
                metrics::ICON_SMALL,
                t.text_secondary,
            );
            focus_ring(ui, rect, &response);
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(self.label.as_str(), HitRole::MenuButton, &response)
                .with_value(current)
                .with_selected(open_before),
        );

        let focus_key = Id::unique(("terrane-ui-kit::popup-focus", popup_id));
        if response.clicked() && !open_before {
            ui.data_mut(|d| d.insert_temp(focus_key, true));
        }
        let mut picked = None;
        let escape = ui.input(|i| i.key_pressed(Key::Escape));
        let popup = Popup::menu(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(width.max(120.0));
        let shown = popup.show(|ui| {
            ui.set_min_width(width.max(120.0));
            let focus_first = ui
                .data_mut(|d| d.remove_temp::<bool>(focus_key))
                .unwrap_or(false);
            scrolling_rows(ui, rect, 0.0, |ui| {
                for (i, opt) in self.options.iter().enumerate() {
                    let mut item = MenuItem::new(*opt).checked(i == *self.selected);
                    if self.preview.is_some() {
                        item = item.preview_room(PREVIEW_SIZE.x);
                    }
                    let r = ui.add(item);
                    if let Some(paint) = self.preview
                        && ui.is_rect_visible(r.rect)
                    {
                        let left = r.rect.left() + ITEM_GAP + metrics::ICON + ITEM_GAP;
                        let top = r.rect.center().y - 0.5 * PREVIEW_SIZE.y;
                        let at = Rect::from_min_size(egui::pos2(left, top), PREVIEW_SIZE);
                        paint(i, ui.painter(), at);
                    }
                    if focus_first && i == *self.selected {
                        r.request_focus();
                        r.scroll_to_me(Some(Align::Center));
                    } else if r.gained_focus() {
                        r.scroll_to_me(None);
                    }
                    if r.clicked() {
                        picked = Some(i);
                    }
                }
            });
        });
        if shown.is_some() && (picked.is_some() || escape) {
            Popup::close_id(ui.ctx(), popup_id);
            response.request_focus();
        }
        if let Some(i) = picked
            && i != *self.selected
        {
            *self.selected = i;
            response.mark_changed();
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_item_registers_and_sizes() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = ui.add(MenuItem::new("Copy").shortcut("Ctrl C").icon(Icon::Copy));
            assert!(r.rect.height() >= metrics::MIN_TARGET);
            let _ = ui.add(MenuItem::new("Delete").destructive(true));
            let _ = ui.add(MenuItem::new("Grid").checked(true).shortcut_opt(None));
            let mut sel = 1;
            let opts = ["A", "B"];
            let r = ui.add(PopupMenu::new("Choice", &mut sel, &opts).width(90.0));
            assert_eq!(r.rect.width(), 90.0);
        });
        out.textures_delta.clear();
        let reg = HitRegistry::frame(&ctx);
        assert_eq!(reg.by_label("Grid").and_then(|e| e.selected), Some(true));
        assert_eq!(
            reg.by_label("Choice")
                .and_then(|e| e.value.clone())
                .as_deref(),
            Some("B")
        );
        assert!(reg.undersized_targets().is_empty());
    }
}
