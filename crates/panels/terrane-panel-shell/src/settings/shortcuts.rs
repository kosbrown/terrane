//! Settings > Shortcuts and Help > Keyboard shortcuts: every binding of the keymap (plan 4
//! "Keyboard"), grouped by the menu of its action, each with its key cap and the action's label.
//! A note says that keys without Ctrl or Alt never act in a text field (HIG checklist item 3:
//! one meaning per key).

use egui::Ui;
use terrane_app_core::action::{self, Menu};
use terrane_app_core::keymap::Keymap;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::theme::controls::{key_cap, section_header};
use terrane_ui_kit::theme::tokens;

/// Width of the label column in points.
const SHORTCUT_COLUMN: f32 = 220.0;

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    /// "Ctrl+Z".
    pub keys: String,
    /// The action's label without a trailing "...".
    pub label: String,
    /// The menu the action is in (`Menu::Hidden` for tool keys).
    pub menu: Menu,
}

/// The rows of `keymap`, in menu-bar order, tool keys last.
pub fn rows(keymap: &Keymap) -> Vec<ShortcutRow> {
    let mut rows: Vec<ShortcutRow> = keymap
        .bindings()
        .iter()
        .map(|b| {
            let info = action::info(b.action);
            ShortcutRow {
                keys: b.chord.to_string(),
                label: info
                    .map_or(b.action, |i| i.label)
                    .trim_end_matches("...")
                    .into(),
                menu: info.map_or(Menu::Hidden, |i| i.menu),
            }
        })
        .collect();
    rows.sort_by_key(|r| menu_order(r.menu));
    rows
}

/// Draw the list into `ui`: one grid of label and key cap per menu.
pub fn ui(ui: &mut Ui) {
    let all = rows(&Keymap::new());
    let t = tokens(ui.ctx());
    for (index, group) in all.chunk_by(|a, b| a.menu == b.menu).enumerate() {
        section_header(ui, group_title(group[0].menu));
        egui::Grid::new(("terrane-shortcuts", index))
            .num_columns(2)
            .min_col_width(SHORTCUT_COLUMN)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                for r in group {
                    ui.label(TextRole::Body.rich(&r.label).color(t.text));
                    key_cap(ui, &r.keys);
                    ui.end_row();
                }
            });
        ui.add_space(4.0);
    }
    ui.add(
        egui::Label::new(
            TextRole::Caption
                .rich("Keys without Ctrl or Alt do nothing while a text field has focus.")
                .color(t.text_secondary),
        )
        .wrap(),
    );
}

/// The heading of a group: the menu's title, "Tools" for the hidden menu.
fn group_title(m: Menu) -> &'static str {
    match m {
        Menu::Hidden => "Tools",
        other => other.title(),
    }
}

fn menu_order(m: Menu) -> usize {
    Menu::BAR
        .iter()
        .position(|b| *b == m)
        .unwrap_or(Menu::BAR.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_binding_has_a_row_with_a_label_and_keys() {
        let km = Keymap::new();
        let r = rows(&km);
        assert_eq!(r.len(), km.bindings().len());
        assert!(r.iter().all(|r| !r.label.is_empty() && !r.keys.is_empty()));
        assert!(r.iter().all(|r| !r.label.ends_with("...")));
        let settings = r.iter().find(|r| r.keys == "Ctrl+,").expect("Ctrl+,");
        assert_eq!(settings.menu, Menu::Edit);
    }

    #[test]
    fn rows_follow_the_menu_bar_and_tools_come_last() {
        let r = rows(&Keymap::new());
        let order: Vec<usize> = r.iter().map(|r| menu_order(r.menu)).collect();
        assert!(order.windows(2).all(|w| w[0] <= w[1]), "{order:?}");
        assert_eq!(group_title(Menu::Hidden), "Tools");
    }
}
