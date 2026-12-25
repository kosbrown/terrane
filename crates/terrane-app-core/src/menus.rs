//! Menus built from actions (plan 4, in-window menu bar). Owner: A1.
//!
//! [`MENU_LAYOUT`] lists the action ids of each menu in order (`"-"` is a separator,
//! `"file.open_recent"` the Open recent submenu). [`menu_model`] turns it into items with label,
//! shortcut (from the keymap), enabled state (from the dispatcher) and check marks.
//! [`MenuBarPanel`] draws the model in the menu-bar slot and queues the chosen action; every menu
//! and item registers in the `HitRegistry` under its label. [`overlays_ui`] shows the
//! confirmation sheet of an action ("Discard changes?").

use egui::Ui;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitExt, HitRole};
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::action::{Action, Menu, ViewLayer, info};
use crate::dispatch::{answer_confirm, is_enabled};
use crate::keymap::Keymap;
use crate::panel::{AppCtx, Panel, PanelId, Slot};
use crate::state::AppState;

/// Project setting where the viewport saves its view options (its layers among them).
pub const VIEWPORT_VIEW_KEY: &str = "viewport.view";

/// The items of each menu, in order. `"-"` is a separator.
pub const MENU_LAYOUT: [(Menu, &[&str]); 8] = [
    (
        Menu::File,
        &[
            "file.new",
            "file.new_window",
            "file.open",
            "file.open_recent",
            "-",
            "file.save",
            "file.save_as",
            "file.revert",
            "-",
            "file.import",
            "file.generate",
            "file.export",
            "-",
            "file.close",
            "file.quit",
        ],
    ),
    (
        Menu::Edit,
        &[
            "edit.undo",
            "edit.redo",
            "-",
            "edit.cut",
            "edit.copy",
            "edit.paste",
            "edit.duplicate",
            "edit.delete",
            "-",
            "edit.select_all",
            "edit.escape",
            "-",
            "edit.settings",
        ],
    ),
    (
        Menu::View,
        &[
            "view.sidebar",
            "view.inspector",
            "-",
            "view.graph",
            "view.stack",
            "-",
            "view.zoom_in",
            "view.zoom_out",
            "view.zoom_reset",
            "view.theme",
            "-",
            "view.frame",
            "view.top",
            "view.projection",
            "view.globe",
            "-",
            "view.layer_shape",
            "view.layer_color",
            "view.layer_light",
            "view.layer_water",
            "view.layer_points",
            "view.layer_mask",
            "view.layer_contours",
            "-",
            "view.next_pane",
            "view.prev_pane",
        ],
    ),
    (
        Menu::Graph,
        &[
            "graph.add_node",
            "graph.quick_add",
            "-",
            "graph.bypass",
            "graph.pin",
            "graph.reset",
            "-",
            "graph.tidy",
            "graph.add_frame",
            "-",
            "graph.help",
        ],
    ),
    (
        Menu::Terrain,
        &[
            "tool.navigate",
            "tool.move",
            "tool.rotate",
            "tool.scale",
            "tool.path",
            "tool.paint",
            "tool.region",
            "-",
            "terrain.reference",
            "terrain.variations",
            "terrain.render",
        ],
    ),
    (
        Menu::Build,
        &[
            "build.build",
            "build.cancel",
            "-",
            "build.plan",
            "build.open_folder",
        ],
    ),
    (
        Menu::Window,
        &[
            "window.command_palette",
            "window.library_search",
            "-",
            "window.nodes",
            "window.templates",
            "window.colors",
            "window.outline",
            "-",
            "window.node_tab",
            "window.build_tab",
            "window.view_tab",
        ],
    ),
    (
        Menu::Help,
        &[
            "help.node_reference",
            "help.shortcuts",
            "help.tutorials",
            "help.graph_hints",
            "-",
            "help.welcome",
            "help.about",
        ],
    ),
];

/// One menu item.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub id: &'static str,
    pub label: String,
    pub shortcut: Option<String>,
    pub enabled: bool,
    /// `Some(state)` for items with a check mark.
    pub checked: Option<bool>,
}

/// An entry of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Item(MenuItem),
    Separator,
    /// The Open recent submenu: (index, file name).
    Recent(Vec<(usize, String)>),
}

/// The check mark of a menu item: `Some(on)` for items that toggle a state, `None` for others
/// (the Import heightmap controller reads the layer states through it).
pub fn checked(state: &AppState, id: &str) -> Option<bool> {
    let u = &state.ui;
    Some(match id {
        "view.sidebar" => u.sidebar_visible,
        "view.inspector" => u.inspector_visible,
        "view.graph" => u.editor_tab == "graph",
        "view.stack" => u.editor_tab == "stack",
        "tool.navigate" => u.tool == crate::action::Tool::Navigate,
        "graph.pin" => state.pinned.is_some(),
        "window.nodes" => u.sidebar_tab == "nodes",
        "window.templates" => u.sidebar_tab == "templates",
        "window.colors" => u.sidebar_tab == "colors",
        "window.outline" => u.sidebar_tab == "outline",
        "window.node_tab" => u.inspector_tab == "node",
        "window.build_tab" => u.inspector_tab == "build",
        "window.view_tab" => u.inspector_tab == "view",
        "view.globe" => globe_on(state),
        "help.graph_hints" => state.prefs.ui.graph_hints,
        id => return ViewLayer::from_action_id(id).map(|l| layer_on(state, l)),
    })
}

/// Whether a viewport layer is on: its value in the view options the viewport saved in the
/// document (`viewport.view`), else its default.
fn layer_on(state: &AppState, layer: ViewLayer) -> bool {
    let view = state.doc.project.settings.get(VIEWPORT_VIEW_KEY);
    let value = match layer {
        ViewLayer::Water => view.and_then(|v| v.get(layer.key())),
        _ => view.and_then(|v| v.get("layers")?.get(layer.key())),
    };
    value
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(layer.on_by_default())
}

/// Whether the viewport's Globe view is on: the value the viewport saved in the document
/// (`viewport.view.globe`), else off.
fn globe_on(state: &AppState) -> bool {
    stored_view(state, "globe")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

/// Whether the viewport shows the Globe view: switched on and not in the Flat 2D display mode
/// (the viewport's `ViewOptions::globe_shown`, read from the saved view).
pub fn globe_shown(state: &AppState) -> bool {
    globe_on(state)
        && stored_view(state, "mode").and_then(serde_json::Value::as_str) != Some("flat2d")
}

/// A field of the view options the viewport saved in the document (`viewport.view`).
pub fn stored_view<'a>(state: &'a AppState, field: &str) -> Option<&'a serde_json::Value> {
    state
        .doc
        .project
        .settings
        .get(VIEWPORT_VIEW_KEY)?
        .get(field)
}

/// The menus with their items for the current state.
pub fn menu_model(state: &AppState, keymap: &Keymap) -> Vec<(Menu, Vec<MenuEntry>)> {
    MENU_LAYOUT
        .iter()
        .map(|(m, ids)| {
            let items = ids
                .iter()
                .filter_map(|id| match *id {
                    "-" => Some(MenuEntry::Separator),
                    "file.open_recent" => Some(MenuEntry::Recent(
                        state
                            .prefs
                            .recents
                            .iter()
                            .enumerate()
                            .map(|(i, p)| {
                                let name = p
                                    .file_name()
                                    .map(|s| s.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.display().to_string());
                                (i, name)
                            })
                            .collect(),
                    )),
                    id => info(id).map(|i| {
                        let mut label = i.label.to_string();
                        if id == "edit.undo"
                            && let Some(l) = state.history.undo_label()
                        {
                            label = format!("Undo {}", l.to_lowercase());
                        }
                        if id == "edit.redo"
                            && let Some(l) = state.history.redo_label()
                        {
                            label = format!("Redo {}", l.to_lowercase());
                        }
                        MenuEntry::Item(MenuItem {
                            id: i.id,
                            label,
                            shortcut: keymap.shortcut_text(i.id),
                            enabled: is_enabled(state, i.id),
                            checked: checked(state, i.id),
                        })
                    }),
                })
                .collect();
            (*m, items)
        })
        .collect()
}

/// The in-window menu bar.
#[derive(Debug, Default)]
pub struct MenuBarPanel {
    keymap: Keymap,
}

impl MenuBarPanel {
    pub fn new() -> Self {
        Self::default()
    }
}

fn item_ui(ui: &mut Ui, item: &MenuItem) -> bool {
    let mut text = match item.checked {
        Some(true) => format!("\u{2713} {}", item.label),
        Some(false) => format!("   {}", item.label),
        None => item.label.clone(),
    };
    if text.is_empty() {
        text = item.id.to_string();
    }
    let mut b = egui::Button::new(TextRole::Label.rich(&text));
    if let Some(s) = &item.shortcut {
        b = b.shortcut_text(TextRole::Key.rich(s));
    }
    let r = ui
        .add_enabled(item.enabled, b)
        .hit(ui, &item.label, HitRole::MenuItem);
    r.clicked()
}

impl Panel for MenuBarPanel {
    fn id(&self) -> PanelId {
        PanelId("menubar")
    }
    fn title(&self) -> &str {
        "Menu bar"
    }
    fn slot(&self) -> Slot {
        Slot::MenuBar
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let model = menu_model(cx.app, &self.keymap);
        let mut chosen: Option<Action> = None;
        egui::MenuBar::new().ui(ui, |ui| {
            for (menu, entries) in &model {
                let r = ui.menu_button(TextRole::Label.rich(menu.title()), |ui| {
                    for e in entries {
                        match e {
                            MenuEntry::Separator => {
                                ui.separator();
                            }
                            MenuEntry::Item(item) => {
                                if item_ui(ui, item) {
                                    chosen =
                                        Action::from_id(item.id, &serde_json::Value::Null).ok();
                                }
                            }
                            MenuEntry::Recent(list) => {
                                let r = ui.menu_button(TextRole::Label.rich("Open recent"), |ui| {
                                    if list.is_empty() {
                                        ui.add_enabled(false, egui::Button::new("No recent files"));
                                    }
                                    for (i, name) in list {
                                        let r = ui.button(TextRole::Label.rich(name)).hit(
                                            ui,
                                            name,
                                            HitRole::MenuItem,
                                        );
                                        if r.clicked() {
                                            chosen = Some(Action::OpenRecent(*i));
                                        }
                                    }
                                });
                                r.response.hit(ui, "Open recent", HitRole::MenuButton);
                            }
                        }
                    }
                });
                r.response.hit(ui, menu.title(), HitRole::MenuButton);
            }
        });
        if let Some(a) = chosen {
            cx.app.queue(a);
        }
    }
}

/// Window-level overlays of A1: the confirmation sheet and the command palette.
pub fn overlays_ui(ctx: &egui::Context, state: &mut AppState, keymap: &Keymap) {
    if let Some(c) = state.ui.confirm.clone() {
        let r = Sheet::new("a1-confirm", c.title)
            .message(c.message)
            .button("Cancel", SheetButtonRole::Cancel)
            .button(c.confirm, SheetButtonRole::Destructive)
            .show(ctx, |_| {});
        if r.cancelled || r.pressed == Some(0) {
            answer_confirm(state, false);
        } else if r.pressed == Some(1) {
            answer_confirm(state, true);
        }
    }
    crate::command_palette::show(ctx, state, keymap);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_menu_item_is_a_known_action_in_its_own_menu() {
        let mut seen = std::collections::BTreeSet::new();
        for (m, ids) in MENU_LAYOUT {
            for id in ids.iter().filter(|i| **i != "-") {
                let i = info(id).unwrap_or_else(|| panic!("{id}"));
                if *id != "file.open_recent" {
                    assert_eq!(i.menu, m, "{id}");
                }
                assert!(seen.insert(*id), "{id} twice");
            }
        }
        // every action with a menu appears in it
        for i in crate::action::ACTIONS
            .iter()
            .filter(|i| i.menu != Menu::Hidden)
        {
            assert!(seen.contains(i.id), "{} is in no menu", i.id);
        }
    }

    #[test]
    fn the_model_reflects_the_state() {
        let mut st = AppState::default();
        st.prefs
            .push_recent(std::path::Path::new("/x/Valley.terrane"));
        let k = Keymap::new();
        let m = menu_model(&st, &k);
        assert_eq!(m.len(), 8);
        let find = |m: &Vec<(Menu, Vec<MenuEntry>)>, id: &str| -> MenuItem {
            m.iter()
                .flat_map(|(_, e)| e.iter())
                .find_map(|e| match e {
                    MenuEntry::Item(i) if i.id == id => Some(i.clone()),
                    _ => None,
                })
                .expect(id)
        };
        let undo = find(&m, "edit.undo");
        assert!(!undo.enabled);
        assert_eq!(undo.shortcut.as_deref(), Some("Ctrl+Z"));
        assert_eq!(find(&m, "view.sidebar").checked, Some(true));
        assert_eq!(find(&m, "help.graph_hints").checked, Some(true));
        st.prefs.ui.graph_hints = false;
        assert_eq!(
            find(&menu_model(&st, &k), "help.graph_hints").checked,
            Some(false)
        );
        assert!(
            m[0].1
                .contains(&MenuEntry::Recent(vec![(0, "Valley.terrane".into())]))
        );
        st.commit(crate::edits::Transaction::single(
            crate::edits::Edit::Rename("B".into()),
        ))
        .expect("rename");
        let m = menu_model(&st, &k);
        let undo = find(&m, "edit.undo");
        assert!(undo.enabled);
        assert_eq!(undo.label, "Undo rename document");
    }

    #[test]
    fn the_globe_item_follows_the_stored_view() {
        let mut st = AppState::default();
        let k = Keymap::new();
        let globe = |st: &AppState| -> MenuItem {
            menu_model(st, &k)
                .iter()
                .flat_map(|(_, e)| e.iter())
                .find_map(|e| match e {
                    MenuEntry::Item(i) if i.id == "view.globe" => Some(i.clone()),
                    _ => None,
                })
                .expect("view.globe")
        };
        let item = globe(&st);
        assert_eq!((item.checked, item.enabled), (Some(false), true));
        assert_eq!(item.shortcut.as_deref(), Some("Alt+G"));
        st.doc.project.settings.insert(
            VIEWPORT_VIEW_KEY.into(),
            serde_json::json!({"globe": true, "mode": "lit"}),
        );
        assert_eq!(globe(&st).checked, Some(true));
        st.doc.project.settings.insert(
            VIEWPORT_VIEW_KEY.into(),
            serde_json::json!({"globe": true, "mode": "flat2d"}),
        );
        assert!(!globe(&st).enabled, "no globe in Flat 2D");
        assert!(
            crate::dispatch::is_enabled(&st, "tool.paint"),
            "Flat 2D: no globe"
        );
        st.doc.project.settings.insert(
            VIEWPORT_VIEW_KEY.into(),
            serde_json::json!({"globe": true, "mode": "lit"}),
        );
        assert!(
            !crate::dispatch::is_enabled(&st, "tool.paint"),
            "only Navigate on the globe"
        );
        assert!(crate::dispatch::is_enabled(&st, "tool.navigate"));
    }
}
