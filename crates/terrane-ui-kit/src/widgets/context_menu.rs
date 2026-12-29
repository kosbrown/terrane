//! Context menu helper (K1; HIG checklist "context menus").
//!
//! [`context_menu`] opens on a secondary click at the pointer, and from the keyboard (Menu key
//! or Shift+F10 on the focused widget) below the widget with focus on the first item. Items are
//! [`MenuItem`] rows; Escape closes.

use egui::{Event, Id, Key, Popup, PopupKind, Rect, Response, SetOpenCommand, Ui};

use crate::widgets::popup_menu::MenuItem;

/// The width for a menu with short items. Without a limit a [`MenuItem`] fills the default width
/// of an egui area (600), and a submenu then covers the panel beside it.
pub const MENU_MAX_WIDTH: f32 = 280.0;

/// The content builder passed to [`context_menu`].
pub struct MenuUi<'a> {
    ui: &'a mut Ui,
    focus_first: bool,
    clicked: Option<String>,
}

impl MenuUi<'_> {
    /// An item; returns its response (clicked closes the menu).
    pub fn item(&mut self, label: &str, shortcut: Option<&str>) -> Response {
        self.add(MenuItem::new(label).shortcut_opt(shortcut), label)
    }

    /// A destructive item (error colour).
    pub fn destructive(&mut self, label: &str, shortcut: Option<&str>) -> Response {
        self.add(
            MenuItem::new(label)
                .shortcut_opt(shortcut)
                .destructive(true),
            label,
        )
    }

    /// A check-mark item that toggles `value`.
    pub fn toggle(&mut self, label: &str, value: &mut bool) -> Response {
        let r = self.add(MenuItem::new(label).checked(*value), label);
        if r.clicked() {
            *value = !*value;
        }
        r
    }

    /// An item that is shown but cannot be used (45 % opacity).
    pub fn disabled(&mut self, label: &str, shortcut: Option<&str>) -> Response {
        self.ui
            .add_enabled(false, MenuItem::new(label).shortcut_opt(shortcut))
    }

    /// Any menu item.
    pub fn add(&mut self, item: MenuItem, label: &str) -> Response {
        let r = self.ui.add(item);
        if self.focus_first {
            r.request_focus();
            self.focus_first = false;
        }
        if r.clicked() {
            self.clicked = Some(label.to_owned());
        }
        r
    }

    /// An item that opens a submenu with the content `add`; returns the response of the item.
    pub fn submenu(&mut self, label: &str, add: impl FnOnce(&mut Ui)) -> Response {
        let r = submenu(self.ui, label, add);
        if self.focus_first {
            r.request_focus();
            self.focus_first = false;
        }
        r
    }

    /// A separator line.
    pub fn separator(&mut self) {
        crate::theme::controls::separator(self.ui);
    }

    /// The underlying `Ui`.
    pub fn ui(&mut self) -> &mut Ui {
        self.ui
    }
}

/// An item of a menu that opens a submenu with the content `add` ([`MenuUi::submenu`], also inside
/// another submenu); returns the response of the item.
pub fn submenu(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) -> Response {
    ui.scope(|ui| {
        // it looks as a `MenuItem`: the text starts at the same place, no frame at rest
        ui.spacing_mut().button_padding.x = 8.0;
        let rest = &mut ui.visuals_mut().widgets.inactive;
        rest.weak_bg_fill = egui::Color32::TRANSPARENT;
        rest.bg_stroke = egui::Stroke::NONE;
        let content = |ui: &mut Ui| {
            ui.set_max_width(MENU_MAX_WIDTH);
            add(ui);
        };
        ui.menu_button(label, content).response
    })
    .inner
}

/// Whether the context-menu chord (Menu key or Shift+F10) was pressed this pass. The Shift of the
/// key event counts, not the one at the end of the pass: a quick press can end in the same pass.
pub fn menu_chord_pressed(ui: &Ui) -> bool {
    ui.input(|i| {
        i.events.iter().any(|e| match e {
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => *key == Key::Menu || (*key == Key::F10 && modifiers.shift),
            _ => false,
        })
    })
}

/// Whether `response` should open its context menu from the keyboard this pass.
pub fn keyboard_requested(ui: &Ui, response: &Response) -> bool {
    response.has_focus() && menu_chord_pressed(ui)
}

/// Attach a context menu to `response`. Returns the label of the item clicked this pass.
pub fn context_menu(
    ui: &Ui,
    response: &Response,
    add: impl FnOnce(&mut MenuUi<'_>),
) -> Option<String> {
    context_menu_at(ui, response, response.rect, add)
}

/// As [`context_menu`], but the menu from the keyboard opens at `place`: the part of the widget
/// that the menu is for (a card on a canvas).
pub fn context_menu_at(
    ui: &Ui,
    response: &Response,
    place: Rect,
    add: impl FnOnce(&mut MenuUi<'_>),
) -> Option<String> {
    let mut add = Some(add);
    let mut clicked = None;
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    // Pointer: egui's context menu at the pointer, under its own id (see `pointer_menu_id`).
    let pointer_id = pointer_menu_id(response);
    let pointer_popup = Popup::context_menu(response).id(pointer_id);
    let pointer_shown = pointer_popup.show(|ui| {
        if let Some(f) = add.take() {
            let mut m = MenuUi {
                ui,
                focus_first: false,
                clicked: None,
            };
            f(&mut m);
            clicked = m.clicked;
        }
    });
    if pointer_shown.is_some() && escape {
        Popup::close_id(ui.ctx(), pointer_id);
    }
    // Keyboard: a menu below the widget.
    let kb_id = Id::unique(("terrane-ui-kit::kb-context-menu", response.id));
    let open_kb = keyboard_requested(ui, response);
    let focus_key = kb_id.with("focus");
    if open_kb {
        Popup::close_id(ui.ctx(), pointer_id);
        ui.data_mut(|d| d.insert_temp(focus_key, true));
    }
    let kb_popup = Popup::from_response(response)
        .id(kb_id)
        .kind(PopupKind::Menu)
        .anchor(place)
        .layout(egui::Layout::top_down_justified(egui::Align::Min))
        .open_memory(open_kb.then_some(SetOpenCommand::Bool(true)));
    let kb_shown = kb_popup.show(|ui| {
        if let Some(f) = add.take() {
            let focus_first = ui
                .data_mut(|d| d.remove_temp::<bool>(focus_key))
                .unwrap_or(false);
            let mut m = MenuUi {
                ui,
                focus_first,
                clicked: None,
            };
            f(&mut m);
            clicked = m.clicked;
        }
    });
    if kb_shown.is_some() && (escape || clicked.is_some()) {
        Popup::close_id(ui.ctx(), kb_id);
        response.request_focus();
    }
    clicked
}

/// Whether a context menu of `response` is open (pointer or keyboard).
pub fn is_open(ui: &Ui, response: &Response) -> bool {
    let kb_id = Id::unique(("terrane-ui-kit::kb-context-menu", response.id));
    Popup::is_id_open(ui.ctx(), pointer_menu_id(response)) || Popup::is_id_open(ui.ctx(), kb_id)
}

/// The id of the pointer context menu of `response`.
///
/// egui's `Popup::context_menu` uses the widget's default popup id, the same id as the widget's
/// own menu or popover (`Popup::menu`, [`crate::widgets::popup_menu::PopupMenu`],
/// [`crate::widgets::popover`]), and closes that id on every primary click. A dropdown with a
/// context menu (every inspector parameter row) then never opened: the click opened the list
/// and the context menu closed it again in the same pass. Its own id keeps the two apart.
fn pointer_menu_id(response: &Response) -> Id {
    response.id.with("terrane-ui-kit::context-menu")
}
