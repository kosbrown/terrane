//! Tooltip helper (K1; HIG checklist "tooltips with shortcuts").
//!
//! [`tooltip`] shows a short text and, when given, the keyboard shortcut as key caps, on hover
//! after the delay and at once while the widget has keyboard focus (so keyboard users see it).

use egui::{Response, Ui};

use crate::fonts::TextRole;
use crate::hit::{HitEntry, HitRegistry, HitRole};
use crate::theme::controls::key_cap;
use crate::theme::tokens;

/// The tooltip body: text plus key caps (one cap per space-separated key).
pub fn tooltip_ui(ui: &mut Ui, text: &str, shortcut: Option<&str>) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(TextRole::Label.rich(text).color(t.text));
        if let Some(keys) = shortcut {
            ui.add_space(4.0);
            for k in keys.split_whitespace() {
                key_cap(ui, k);
            }
        }
    });
}

/// Attach a tooltip to `response`.
pub fn tooltip(response: Response, text: &str, shortcut: Option<&str>) -> Response {
    let text_owned = text.to_owned();
    let keys = shortcut.map(str::to_owned);
    let show = move |ui: &mut Ui| {
        tooltip_ui(ui, &text_owned, keys.as_deref());
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(text_owned.as_str(), HitRole::Label, ui.min_rect()),
        );
    };
    let focused_by_keyboard = response.has_focus() && !response.ctx.input(|i| i.pointer.any_down());
    if focused_by_keyboard {
        response.show_tooltip_ui(show);
        response
    } else {
        response.on_hover_ui(show)
    }
}

/// The text of a tooltip with a shortcut, for places that need a plain string
/// (`"Build  Ctrl B"`).
pub fn tooltip_text(text: &str, shortcut: Option<&str>) -> String {
    match shortcut {
        Some(k) => format!("{text}  {k}"),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_form() {
        assert_eq!(tooltip_text("Build", Some("Ctrl B")), "Build  Ctrl B");
        assert_eq!(tooltip_text("Build", None), "Build");
    }
}
