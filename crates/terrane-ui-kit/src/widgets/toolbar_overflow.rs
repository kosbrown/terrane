//! Toolbar with overflow (K1; HIG checklist "toolbar labels and overflow"): tool buttons with
//! icon, label and key cap ("Navigate V", "Move M", ...). Items that do not fit the width go into
//! a "More tools" menu at the end, in order, with their shortcuts.

use egui::{Response, Ui};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::icons::Icon;
use crate::theme::controls::{Button, ButtonKind, IconButton, text_width};
use crate::tokens::metrics;
use crate::widgets::popup_menu::MenuItem;

/// One tool.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolItem {
    /// Label (always shown in the bar and the overflow menu).
    pub label: String,
    /// Icon.
    pub icon: Option<Icon>,
    /// Shortcut key cap (e.g. `"V"`).
    pub shortcut: Option<String>,
    /// Selected (current tool, toggled option).
    pub selected: bool,
    /// Enabled.
    pub enabled: bool,
}

impl ToolItem {
    /// An enabled, unselected tool.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            selected: false,
            enabled: true,
        }
    }

    /// With an icon.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// With a shortcut.
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = Some(keys.into());
        self
    }

    /// Selected state.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Enabled state.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// What happened in a toolbar this pass.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolbarResponse {
    /// Index of the item clicked (in the bar or the overflow menu).
    pub clicked: Option<usize>,
    /// Indices of the items in the overflow menu.
    pub overflow: Vec<usize>,
}

/// How many leading items fit in `available` given their `widths`, `spacing` between them and a
/// `more` button that is needed only when not everything fits.
pub fn fit_count(widths: &[f32], available: f32, spacing: f32, more: f32) -> usize {
    let total: f32 = widths.iter().sum::<f32>() + spacing * widths.len().saturating_sub(1) as f32;
    if total <= available {
        return widths.len();
    }
    let budget = available - more - spacing;
    let mut used = 0.0;
    let mut n = 0;
    for w in widths {
        let next = used + if n == 0 { *w } else { spacing + *w };
        if next > budget {
            break;
        }
        used = next;
        n += 1;
    }
    n
}

/// Width of a tool button.
pub fn item_width(ui: &Ui, item: &ToolItem) -> f32 {
    let mut w = 16.0 + text_width(ui, &item.label, TextRole::Button);
    if item.icon.is_some() {
        w += metrics::ICON + 6.0;
    }
    if let Some(k) = &item.shortcut {
        w += 6.0 + text_width(ui, k, TextRole::Key) + 8.0;
    }
    w.max(metrics::MIN_TARGET)
}

/// Show `items` in the available width (or `width`).
pub fn toolbar(
    ui: &mut Ui,
    id_salt: &str,
    items: &[ToolItem],
    width: Option<f32>,
) -> ToolbarResponse {
    let spacing = 4.0;
    let avail = width.unwrap_or_else(|| ui.available_width());
    let widths: Vec<f32> = items.iter().map(|i| item_width(ui, i)).collect();
    let n = fit_count(&widths, avail, spacing, metrics::CONTROL_HEIGHT_DENSE);
    let mut out = ToolbarResponse {
        clicked: None,
        overflow: (n..items.len()).collect(),
    };
    let used: f32 = widths.iter().take(n).sum::<f32>()
        + spacing * n as f32
        + if n < items.len() {
            metrics::CONTROL_HEIGHT_DENSE
        } else {
            0.0
        };
    let bar = crate::theme::controls::ltr_row(
        ui,
        egui::vec2(used, metrics::CONTROL_HEIGHT_DENSE),
        |ui| {
            ui.spacing_mut().item_spacing.x = spacing;
            for (i, item) in items.iter().enumerate().take(n) {
                let mut b = Button::new(item.label.as_str())
                    .kind(ButtonKind::Plain)
                    .dense(true)
                    .selected(item.selected);
                if let Some(ic) = item.icon {
                    b = b.icon(ic);
                }
                if let Some(k) = &item.shortcut {
                    b = b.shortcut(k.as_str());
                }
                let r = ui.add_enabled(item.enabled, b);
                if r.clicked() {
                    out.clicked = Some(i);
                }
            }
            if n < items.len() {
                let more: Response = ui.add(IconButton::new(Icon::More, "More tools"));
                let menu = egui::Popup::menu(&more);
                let _ = menu.show(|ui| {
                    ui.set_min_width(180.0);
                    for (i, item) in items.iter().enumerate().skip(n) {
                        let mut mi = MenuItem::new(item.label.as_str())
                            .shortcut_opt(item.shortcut.as_deref());
                        if let Some(ic) = item.icon {
                            mi = mi.icon(ic);
                        }
                        if item.selected {
                            mi = mi.checked(true);
                        }
                        if ui.add_enabled(item.enabled, mi).clicked() {
                            out.clicked = Some(i);
                        }
                    }
                });
            }
        },
    );
    HitRegistry::register(
        ui.ctx(),
        HitEntry::new(id_salt, HitRole::Toolbar, bar.response.rect).with_value(format!(
            "{} of {}",
            n,
            items.len()
        )),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_counts() {
        let w = [50.0, 50.0, 50.0];
        assert_eq!(fit_count(&w, 158.0, 4.0, 26.0), 3);
        assert_eq!(fit_count(&w, 157.0, 4.0, 26.0), 2);
        assert_eq!(fit_count(&w, 100.0, 4.0, 26.0), 1);
        assert_eq!(fit_count(&w, 20.0, 4.0, 26.0), 0);
        assert_eq!(fit_count(&[], 0.0, 4.0, 26.0), 0);
    }

    #[test]
    fn tool_item_builder() {
        let i = ToolItem::new("Move")
            .icon(Icon::Move)
            .shortcut("M")
            .selected(true)
            .enabled(false);
        assert!(i.selected && !i.enabled);
        assert_eq!(i.shortcut.as_deref(), Some("M"));
    }
}
