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
use terrane_ui_kit::hit::{HitExt, HitRegistry, HitRole};
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

use crate::action::{Action, Menu, ViewLayer, info};
use crate::dispatch::{answer_confirm, is_enabled};
use crate::keymap::Keymap;
use crate::layout::Maximized;
use crate::panel::{AppCtx, Panel, PanelId, Slot};
use crate::state::{AppState, UiState};

/// The pane that the context menu keys (Menu, Shift+F10) are for while no widget has the
/// keyboard focus: the canvas just chosen with F6, else the one under the pointer, else the one
/// that was used last, else the focused pane. A canvas that is not drawn never gets the keys:
/// when the focused pane is such a canvas, they go to the other one. Both canvases ask here, so
/// only one of them opens its menu. `None` while a sheet is open. It copies the hit registry, so
/// ask only when a key was pressed.
pub fn menu_pane(ctx: &egui::Context, ui: &UiState) -> Option<&'static str> {
    if ctx.memory(|m| m.top_modal_layer().is_some()) {
        return None;
    }
    if let Some(chosen) = ui.chosen_canvas() {
        return Some(chosen);
    }
    let under = ctx.pointer_hover_pos().and_then(|p| {
        let reg = HitRegistry::frame(ctx);
        let is_under =
            |n: &&str| ui.canvas_drawn(n) && reg.pane(n).is_some_and(|e| e.rect.contains(p));
        ["viewport", "editor"].into_iter().find(is_under)
    });
    let used = ui.used_canvas.filter(|n| ui.canvas_drawn(n));
    Some(under.or(used).unwrap_or_else(|| match ui.pane_name() {
        "viewport" if !ui.canvas_drawn("viewport") => "editor",
        "editor" if !ui.canvas_drawn("editor") => "viewport",
        name => name,
    }))
}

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
            "file.export_color_image",
            "file.live_link",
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
            "view.graph_panel",
            "view.maximize_viewport",
            "view.maximize_graph",
            "view.minimap",
            "view.reset_layout",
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
            "graph.add_missing",
            "graph.auto_connect",
            "graph.failure",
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
            "tool.places",
            "-",
            "terrain.reference",
            "terrain.variations",
            "terrain.render",
            "-",
            "terrain.map_style_natural",
            "terrain.map_style_old_map",
            "terrain.map_style_inverse_grey",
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
            "help.debug_mode",
            "-",
            "help.welcome",
            "help.check_updates",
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
        "view.graph_panel" => match u.layout.maximized {
            Some(Maximized::Graph) => true,
            Some(Maximized::Viewport) => false,
            None => u.layout.graph_visible,
        },
        "view.maximize_viewport" => u.layout.maximized == Some(Maximized::Viewport),
        "view.maximize_graph" => u.layout.maximized == Some(Maximized::Graph),
        "view.minimap" => u.layout.minimap,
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
        // not the pref: --debug turns it on for one run
        "help.debug_mode" => state.debug.is_some(),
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
        let mut menus_right = ui.max_rect().left();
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
                let r = r.response.hit(ui, menu.title(), HitRole::MenuButton);
                menus_right = r.rect.right();
            }
        });
        document_name(ui, menus_right, cx.app);
        if let Some(a) = chosen {
            cx.app.queue(a);
        }
    }
}

/// The document name centred in the menu bar, with the dot of unsaved changes as in the
/// window title ("\u{2022} alpine-valley"). AccessKit reads "alpine-valley, unsaved changes".
/// It is left out when the window is too narrow for it next to the menus.
fn document_name(ui: &mut Ui, menus_right: f32, state: &AppState) {
    let name = state.doc.project.name.clone();
    let dirty = state.doc.is_dirty();
    let text = if dirty {
        format!("\u{2022} {name}")
    } else {
        name.clone()
    };
    let t = terrane_ui_kit::theme::tokens(ui.ctx());
    let galley = ui
        .painter()
        .layout_no_wrap(text, TextRole::Label.font(), t.text_secondary);
    let bar = ui.max_rect();
    let rect = egui::Rect::from_center_size(bar.center(), galley.size());
    if rect.left() < menus_right + 16.0 {
        return;
    }
    ui.painter().galley(rect.min, galley, t.text_secondary);
    let r = ui.interact(
        rect,
        ui.scope_id().with("document-name"),
        egui::Sense::hover(),
    );
    let spoken = if dirty {
        format!("{name}, unsaved changes")
    } else {
        name
    };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &spoken));
    // egui puts the text of a label in its value; the name makes it the node's label too
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_label(spoken.clone()));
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
    fn the_menu_keys_are_for_the_canvas_in_use() {
        use egui::{Event, RawInput, Rect, pos2, vec2};
        use terrane_ui_kit::hit::HitEntry;
        let ctx = egui::Context::default();
        let mut st = AppState::default();
        let ask = |ui: &UiState, x: f32, sheet: bool| {
            let mut found = None;
            for _ in 0..2 {
                let raw = RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 300.0))),
                    events: vec![Event::PointerMoved(pos2(x, 100.0))],
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |panel| {
                    for (i, name) in ["viewport", "editor", "inspector"].into_iter().enumerate() {
                        let at = pos2(300.0 * i as f32, 0.0);
                        let rect = Rect::from_min_size(at, vec2(300.0, 300.0));
                        let pane = HitEntry::new(name, HitRole::Pane, rect);
                        HitRegistry::register(panel.ctx(), pane.with_pane(name));
                    }
                    if sheet {
                        egui::Modal::new(egui::Id::unique("sheet"))
                            .show(panel.ctx(), |ui| ui.label("Sheet"));
                    }
                    found = menu_pane(panel.ctx(), ui);
                });
                out.textures_delta.clear();
            }
            found
        };
        let (viewport, editor, inspector) = (100.0, 400.0, 700.0);
        // the canvas under the pointer, else the pane of F6
        assert_eq!(ask(&st.ui, inspector, false), Some("viewport"));
        assert_eq!(ask(&st.ui, editor, false), Some("editor"));
        // after a click in the graph
        st.ui.used_canvas = Some("editor");
        assert_eq!(ask(&st.ui, inspector, false), Some("editor"));
        assert_eq!(ask(&st.ui, viewport, false), Some("viewport"));
        // F6 wins over the click
        st.ui.go_to_pane(1);
        assert_eq!(ask(&st.ui, inspector, false), Some("viewport"));
        assert_eq!(ask(&st.ui, editor, true), None, "a sheet is open");
        // F6 also wins over a pointer that rests on the other canvas, until it moves
        assert_eq!(ask(&st.ui, editor, false), Some("viewport"));
        st.ui.go_to_pane(2);
        assert_eq!(ask(&st.ui, viewport, false), Some("editor"));
        st.ui.pane_chosen = false;
        assert_eq!(ask(&st.ui, viewport, false), Some("viewport"));
    }

    /// A canvas that is hidden, maximized away or behind the Stack tab does not take the keys.
    #[test]
    fn the_menu_keys_skip_a_canvas_that_is_not_drawn() {
        let ctx = egui::Context::default();
        let mut st = AppState::default();
        let mut ask = |viewport: bool, graph: bool, tab, used, pane| {
            st.ui.layout.fit.viewport = viewport;
            st.ui.layout.fit.graph = graph.then_some(300.0);
            st.ui.editor_tab = tab;
            st.ui.pane = pane;
            st.ui.used_canvas = Some(used);
            menu_pane(&ctx, &st.ui)
        };
        assert_eq!(ask(true, true, "graph", "editor", 1), Some("editor"));
        assert_eq!(ask(true, false, "graph", "editor", 1), Some("viewport"));
        assert_eq!(ask(true, true, "stack", "editor", 1), Some("viewport"));
        assert_eq!(ask(true, true, "stack", "editor", 2), Some("viewport"));
        assert_eq!(ask(false, true, "graph", "viewport", 1), Some("editor"));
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
        // the panel items of the work layout, with their keys and check marks
        for (id, key, on) in [
            ("view.graph_panel", "Ctrl+Alt+G", true),
            ("view.maximize_viewport", "Ctrl+Alt+V", false),
            ("view.maximize_graph", "Ctrl+Alt+E", false),
            ("view.minimap", "Ctrl+Alt+M", false),
        ] {
            let i = find(&m, id);
            assert_eq!(
                (i.shortcut.as_deref(), i.checked),
                (Some(key), Some(on)),
                "{id}"
            );
        }
        assert_eq!(find(&m, "view.reset_layout").checked, None);
        let mut max = AppState::default();
        max.ui.layout.toggle_maximized(Maximized::Graph);
        max.ui.layout.graph_visible = false;
        let mm = menu_model(&max, &k);
        assert_eq!(find(&mm, "view.maximize_graph").checked, Some(true));
        assert_eq!(find(&mm, "view.graph_panel").checked, Some(true));
        max.ui.layout.toggle_maximized(Maximized::Viewport);
        let mm = menu_model(&max, &k);
        assert_eq!(find(&mm, "view.graph_panel").checked, Some(false));
        assert_eq!(find(&m, "help.graph_hints").checked, Some(true));
        assert_eq!(find(&m, "help.debug_mode").checked, Some(false));
        st.set_debug(true);
        assert_eq!(
            find(&menu_model(&st, &k), "help.debug_mode").checked,
            Some(true)
        );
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
