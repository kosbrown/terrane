//! The filters of a node list: the **Filter** button with its popover, and the chips of the
//! filters that are on. The Nodes tab and the Node guide both show them ([`FilterBar`]); the rules
//! are in `terrane_app_core::guide::find`.
//!
//! Keyboard: Enter or Space on the button opens the popover with the focus on its first menu.
//! Escape closes the open menu, then the popover, and gives the focus back to the control that
//! opened it. In the search field, a filter word that is followed by a space or by Enter becomes a
//! chip, and Backspace in the empty field takes the last chip away.
//!
//! egui keeps only one pop-up open in its memory. The popover holds menus, so both keep their own
//! open state here.

use std::collections::BTreeSet;
use std::sync::Arc;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, CornerRadius, Frame, Galley, Key, Margin, Modifiers, Popup, PopupCloseBehavior, Rect,
    RectAlign, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
};
use terrane_app_core::guide::catalog::Catalog;
use terrane_app_core::guide::find::{self, Field, Finder, Fits, NodeFilter, Query, READY, Scene};
use terrane_core::graph::{GraphDoc, NodeId};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::controls::{
    Button, ButtonKind, checkbox, focus_ring, separator, text_width,
};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::popup_menu::MenuItem;
use terrane_ui_kit::widgets::segmented::Segmented;

use crate::util::note;

/// The button and its popover.
pub const FILTER: &str = "Filter";
/// The button that takes all filters away.
pub const CLEAR_FILTERS: &str = "Clear filters";
/// The first entry of each menu.
pub const ANY: &str = "Any";
/// The folded part of the popover.
pub const PORTS: &str = "Inputs and outputs";
/// The part with After and Before.
pub const FITS: &str = "Fits the selected node";
/// The line of that part when no node is selected.
pub const SELECT_FIRST: &str = "Select a node in the graph first.";
/// What the ready filter means.
pub const READY_NOTE: &str = "Each required input has a source in your graph.";
/// Title of an empty filtered list.
pub const NO_MATCH: &str = "No node matches";
/// Text of an empty filtered list.
pub const NO_MATCH_NOTE: &str = "Remove a filter to see more nodes.";
/// Under the search field while it holds a filter word.
pub const ENTER_ADDS: &str = "Enter adds the filter";
/// Under the search field, and the message of `library.filter`, for a wrong filter word.
pub const UNKNOWN: &str = "No filter has this name.";

/// Content width of the popover in points.
const WIDTH: f32 = 350.0;
/// Width of the labels before the menus.
const LABEL_WIDTH: f32 = 88.0;
/// Space between the button and the popover.
const GAP: f32 = 12.0;
/// Space that stays free between a pop-up and the edges of the window.
const EDGE: f32 = 12.0;
/// Inner margin of the popover.
const MARGIN: f32 = 9.0;
/// Space around the controls inside the scrolling part, for the focus ring.
const RING: f32 = 3.0;

/// A graph, its selected node and the nodes that are ready there.
type Ready = (GraphDoc, Option<NodeId>, BTreeSet<&'static str>);

/// What the bar shows at the moment.
pub struct FilterView<'a> {
    pub catalog: &'a Catalog,
    /// The finder of the list, with [`FilterBar::active`] as its filter.
    pub finder: &'a Finder<'a>,
    /// The nodes that the filters choose from.
    pub specs: &'a [&'static NodeSpec],
    /// The name of the selected node of the graph.
    pub selected: Option<&'a str>,
}

/// What Enter in the search field must do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    /// The field has no filter word: Enter is for the list.
    List,
    /// Enter was for a filter word.
    Taken,
}

/// The filters of one node list with the state of the button, the popover and the chips. They
/// stay while the app is open and are not saved.
#[derive(Debug, Default)]
pub struct FilterBar {
    pub filter: NodeFilter,
    /// A lesson runs: the list shows all its nodes, and the filters wait.
    pub paused: bool,
    open: bool,
    /// The open menu of the popover.
    menu: Option<Field>,
    /// The popover opened: put the focus on its first control.
    start: bool,
    /// The menu opened: put the focus on its current entry.
    menu_start: bool,
    /// Give the focus to the Filter button.
    to_button: bool,
    /// Give the focus to the button of this menu.
    to_menu: Option<Field>,
    /// The nodes that are ready in the graph, kept while the graph and the selected node stay.
    ready: Option<Ready>,
}

impl FilterBar {
    /// The filter that the list uses now, with the filter words that are still in the field.
    pub fn active(&self, typed: &Query) -> NodeFilter {
        let mut f = if self.paused {
            NodeFilter::default()
        } else {
            self.filter.clone()
        };
        f.add(&typed.filter);
        f
    }

    /// The nodes that are ready in the graph, or `None` while that filter is off.
    pub fn ready_types(&mut self, scene: &Scene<'_>, on: bool) -> Option<&BTreeSet<&'static str>> {
        if !on {
            self.ready = None;
            return None;
        }
        if self
            .ready
            .as_ref()
            .is_none_or(|(g, n, _)| (g, *n) != (scene.graph, scene.selected))
        {
            self.ready = Some((
                scene.graph.clone(),
                scene.selected,
                find::ready_types(scene),
            ));
        }
        self.ready.as_ref().map(|(_, _, r)| r)
    }

    /// Whether the popover is open.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Take the keys of the pop-ups. Call it before anything else in the panel reads Escape: a
    /// pop-up closes first, one level for each press.
    pub fn take_keys(&mut self, ui: &mut Ui) {
        if !self.open || !terrane_ui_kit::escape::closes(ui.ctx()) {
            return;
        }
        ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        match self.menu.take() {
            Some(f) => self.to_menu = Some(f),
            None => {
                self.open = false;
                self.to_button = true;
            }
        }
    }

    /// Close the pop-ups, for a panel that goes away.
    pub fn close(&mut self) {
        self.open = false;
        self.menu = None;
    }

    /// The keys of the focused, empty search field: Backspace takes the last chip away. A held
    /// key does not: it ends when the text is gone. Returns true when the filter changed.
    pub fn backspace(&mut self, ui: &Ui) -> bool {
        if self.paused {
            return false;
        }
        let pressed = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key {
                        key: Key::Backspace,
                        pressed: true,
                        repeat: false,
                        ..
                    }
                )
            })
        });
        match self.filter.parts().pop().filter(|_| pressed) {
            Some(part) => {
                self.filter.clear(part);
                true
            }
            None => false,
        }
    }

    /// Turn the finished filter words of a search field into chips. During a lesson the words
    /// stay in the field.
    pub fn take_words(
        &mut self,
        catalog: &Catalog,
        reg: &Registry,
        field: &mut String,
        enter: bool,
    ) -> Enter {
        if self.paused {
            return Enter::List;
        }
        if let Some(f) = find::take_words(catalog, reg, field, enter) {
            self.filter.add(&f);
            return Enter::Taken;
        }
        let q = find::parse(catalog, reg, field);
        if q.open || !q.unknown.is_empty() {
            // a wrong or half filter word finds nothing, so Enter must not insert the first node
            return Enter::Taken;
        }
        Enter::List
    }

    /// The line under the search field while it holds a filter word.
    pub fn hint(&self, typed: &Query) -> Option<&'static str> {
        if !typed.unknown.is_empty() {
            Some(UNKNOWN)
        } else if !self.paused && !typed.filter.is_off() {
            Some(ENTER_ADDS)
        } else {
            None
        }
    }

    /// The width that [`FilterBar::button`] takes.
    pub fn button_width(&self, ui: &Ui) -> f32 {
        text_width(ui, &self.button_text(), TextRole::Button) + 20.0
    }

    fn button_text(&self) -> String {
        match self.filter.count() {
            0 => FILTER.to_string(),
            n => format!("{FILTER} {n}"),
        }
    }

    /// The Filter button with the number of filters, and its popover. Returns true when the
    /// filter changed.
    pub fn button(&mut self, ui: &mut Ui, view: &FilterView<'_>) -> bool {
        let old = self.filter.clone();
        if self.paused {
            self.close();
        }
        let text = self.button_text();
        let r = ui
            .add_enabled_ui(!self.paused, |ui| {
                let size = egui::vec2(self.button_width(ui), metrics::CONTROL_HEIGHT);
                menu_button(ui, FILTER, &text, size, self.open, !self.filter.is_off())
            })
            .inner;
        if std::mem::take(&mut self.to_button) {
            r.request_focus();
        }
        if r.clicked() {
            self.open = !self.open;
            self.menu = None;
            self.start = self.open;
        }
        if self.open {
            self.popover(&r, view);
        }
        let changed = self.filter != old;
        if changed {
            // the list is made before this button is drawn
            ui.ctx().request_repaint();
        }
        changed
    }

    fn popover(&mut self, anchor: &Response, view: &FilterView<'_>) {
        let ctx = anchor.ctx.clone();
        let t = tokens(&ctx);
        let screen = ctx.content_rect().size();
        let width = WIDTH.min(screen.x - 2.0 * (EDGE + MARGIN));
        let height = screen.y - 2.0 * (EDGE + MARGIN);
        let frame = Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(metrics::BORDER, t.control_border))
            .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
            .inner_margin(Margin::same(MARGIN as i8))
            .shadow(ctx.style_of(ctx.theme()).visuals.popup_shadow);
        // a click outside an open menu closes only this menu
        let close = if self.menu.is_some() {
            PopupCloseBehavior::IgnoreClicks
        } else {
            PopupCloseBehavior::CloseOnClickOutside
        };
        let mut open = self.open;
        let shown = Popup::from_response(anchor)
            .open_bool(&mut open)
            .close_behavior(close)
            .align(RectAlign::RIGHT_START)
            .frame(frame)
            .gap(GAP)
            .width(width)
            .show(|ui| {
                ui.set_width(width);
                // an area starts with 400 points; this one can use the window
                ui.set_max_height(height);
                self.keep_focus(ui);
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        Frame::new()
                            .inner_margin(Margin::same(RING as i8))
                            .show(ui, |ui| self.body(ui, view));
                    });
            });
        self.open = open;
        if let Some(r) = shown {
            HitRegistry::register(
                &ctx,
                HitEntry::new(FILTER, HitRole::Popover, r.response.rect),
            );
        }
    }

    /// While no control has the focus, the popover has it: Escape then closes the popover and
    /// does not go to the graph, where it takes the selection away. It is no stop for Tab.
    fn keep_focus(&self, ui: &Ui) {
        let id = ui.scope_id().with("surface");
        let focused = ui.memory(|m| m.focused());
        if focused.is_none_or(|f| f == id) {
            let rect = Rect::from_min_size(ui.max_rect().min, Vec2::splat(1.0));
            ui.interact(rect, id, Sense::focusable_noninteractive())
                .request_focus();
        }
    }

    fn body(&mut self, ui: &mut Ui, view: &FilterView<'_>) {
        let t = tokens(ui.ctx());
        ui.spacing_mut().item_spacing.y = 8.0;
        for f in [Field::Graph, Field::Function, Field::Use] {
            self.menu_row(ui, f, view);
        }
        separator(ui);
        let ports = [Field::Input, Field::Output, Field::Needs];
        let used = ports.iter().any(|f| self.filter.get(*f).is_some());
        Disclosure::new(PORTS)
            .id_salt((ui.scope_id(), "filter-ports"))
            .default_open(used)
            .show(ui, |ui| {
                for f in ports {
                    self.menu_row(ui, f, view);
                }
            });
        separator(ui);
        ui.label(TextRole::Label.rich(FITS).color(t.text));
        note(ui, view.selected.unwrap_or(SELECT_FIRST));
        let mut at = Fits::ALL
            .iter()
            .position(|f| *f == self.filter.fits)
            .unwrap_or(0);
        // it stays on when the selection goes, and must then be possible to turn off
        let can = view.selected.is_some() || self.filter.fits != Fits::Off;
        ui.add_enabled_ui(can, |ui| {
            ui.add(Segmented::new(FITS, &mut at, &Fits::ALL.map(Fits::label)));
        });
        self.filter.fits = Fits::ALL[at.min(Fits::ALL.len() - 1)];
        checkbox(ui, &mut self.filter.ready, READY);
        note(ui, READY_NOTE);
        separator(ui);
        let n = view.specs.iter().filter(|s| view.finder.matches(s)).count();
        ui.horizontal(|ui| {
            ui.label(TextRole::Label.rich(&nodes_text(n)).color(t.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let clear = Button::new(CLEAR_FILTERS).kind(ButtonKind::Plain);
                if ui.add_enabled(!self.filter.is_off(), clear).clicked() {
                    self.filter = NodeFilter::default();
                }
            });
        });
    }

    /// A label and the menu of one filter.
    fn menu_row(&mut self, ui: &mut Ui, field: Field, view: &FilterView<'_>) {
        let t = tokens(ui.ctx());
        let options = field.options(view.catalog);
        let now = self.filter.get(field);
        let current = now.and_then(|i| options.get(i).copied()).unwrap_or(ANY);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(LABEL_WIDTH, metrics::CONTROL_HEIGHT),
                Sense::hover(),
            );
            let text = elided(
                ui,
                field.label(),
                TextRole::Body,
                t.text_secondary,
                LABEL_WIDTH,
            );
            let at = egui::pos2(rect.left(), rect.center().y - text.size().y * 0.5);
            ui.painter().galley(at, text, t.text_secondary);
            let size = egui::vec2(ui.available_width(), metrics::CONTROL_HEIGHT);
            let open = self.menu == Some(field);
            let mut r = menu_button(ui, field.label(), current, size, open, now.is_some());
            if let Some(help) = field_help(field) {
                r = r.on_hover_text(help);
            }
            let start = field == Field::Graph && std::mem::take(&mut self.start);
            let back = self.to_menu == Some(field);
            if back {
                self.to_menu = None;
            }
            if start || back {
                r.request_focus();
            }
            if r.clicked() {
                self.menu = (!open).then_some(field);
                self.menu_start = !open;
            }
            if self.menu == Some(field) {
                self.menu_list(&r, field, &options, view);
            }
        });
    }

    /// The open menu: "Any" and each entry with the number of nodes that it leaves.
    fn menu_list(
        &mut self,
        anchor: &Response,
        field: Field,
        options: &[&str],
        view: &FilterView<'_>,
    ) {
        let counts = view.finder.counts(field, view.specs);
        let now = self.filter.get(field);
        let height = anchor.ctx.content_rect().height() - 2.0 * EDGE - MARGIN;
        let width = anchor.rect.width();
        let mut open = true;
        let mut picked = None;
        let focus = std::mem::take(&mut self.menu_start);
        let _ = Popup::menu(anchor)
            .open_bool(&mut open)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .width(width)
            .show(|ui| {
                ui.set_min_width(width);
                ui.set_max_height(height);
                // the popover has more space between its controls than a menu
                ui.spacing_mut().item_spacing.y = 1.0;
                let entries = std::iter::once((None, ANY)).chain(
                    options
                        .iter()
                        .enumerate()
                        .map(|(i, label)| (Some(i), *label)),
                );
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        for ((option, label), count) in entries.zip(&counts) {
                            let item = MenuItem::new(label)
                                .checked(option == now)
                                .shortcut(count.to_string());
                            let mut r = ui.add(item);
                            if let Some(i) = option {
                                r = r.on_hover_text(option_help(view.catalog, field, i));
                            }
                            if focus && option == now {
                                r.request_focus();
                            }
                            if r.clicked() {
                                picked = Some(option);
                            }
                        }
                    });
            });
        if let Some(option) = picked {
            self.filter.set(field, option);
            anchor.request_focus();
            open = false;
        }
        if !open {
            self.menu = None;
        }
    }

    /// The chips of the filters that are on; a click takes one away. Nothing is drawn, and no
    /// space is taken, without a filter or during a lesson. Returns true when the filter changed.
    pub fn chips(&mut self, ui: &mut Ui, catalog: &Catalog, selected: Option<&str>) -> bool {
        let parts = self.filter.parts();
        if self.paused || parts.is_empty() {
            return false;
        }
        let mut removed = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            for part in parts {
                let r = chip(ui, &self.filter.chip(catalog, part, selected));
                if r.clicked() {
                    removed = Some((part, r.has_focus()));
                }
            }
        });
        let Some((part, focused)) = removed else {
            return false;
        };
        self.filter.clear(part);
        // the chip is gone: a keyboard user goes on at the button
        self.to_button |= focused;
        ui.ctx().request_repaint();
        true
    }

    /// The title, the text and the button of a list that the filters leave empty. Returns true
    /// when the button took all filters away.
    pub fn no_match(&mut self, ui: &mut Ui) -> bool {
        let t = tokens(ui.ctx());
        ui.label(TextRole::Label.rich(NO_MATCH).color(t.text));
        note(ui, NO_MATCH_NOTE);
        ui.add_space(8.0);
        let r = ui.add(Button::new(CLEAR_FILTERS));
        if r.clicked() {
            self.filter = NodeFilter::default();
            self.to_button |= r.has_focus();
            ui.ctx().request_repaint();
        }
        r.clicked()
    }

    /// The state for UI scripts. `active` is the filter that the list uses.
    pub fn probe(
        &self,
        catalog: &Catalog,
        selected: Option<&str>,
        matches: usize,
    ) -> serde_json::Value {
        let parts = self.filter.parts();
        let chips: Vec<String> = parts
            .iter()
            .map(|p| self.filter.chip(catalog, *p, selected))
            .collect();
        serde_json::json!({
            "words": self.filter.words(catalog),
            "count": parts.len(),
            "chips": chips,
            "matches": matches,
            "open": self.open,
            "menu": self.menu.map(Field::label),
            "paused": self.paused,
        })
    }
}

/// "103 nodes"; one node is "1 node".
pub fn nodes_text(n: usize) -> String {
    if n == 1 {
        "1 node".to_string()
    } else {
        format!("{n} nodes")
    }
}

/// The hover text of the menus whose label can mean two things.
fn field_help(field: Field) -> Option<&'static str> {
    match field {
        Field::Input => Some("Nodes with this input"),
        Field::Output => Some("Nodes with this output"),
        _ => None,
    }
}

/// The hover text of a menu entry: its sentence of the catalog and its search word.
fn option_help(catalog: &Catalog, field: Field, option: usize) -> String {
    let list = match field {
        Field::Graph => catalog.graphs.as_slice(),
        Field::Function => catalog.functions.as_slice(),
        Field::Use => catalog.uses.as_slice(),
        Field::Input | Field::Output | Field::Needs => &[],
    };
    let word = format!("Search word: {}", find::option_word(catalog, field, option));
    match list.get(option).filter(|n| !n.help.is_empty()) {
        Some(n) => format!("{}\n{word}", n.help),
        None => word,
    }
}

/// One line of text that ends with an ellipsis when it is wider than `width`.
fn elided(ui: &Ui, text: &str, role: TextRole, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), role.font(), color);
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    ui.painter().layout_job(job)
}

/// A button that opens a pop-up: its text and, when there is space for it, a chevron. The border
/// has the accent color while the pop-up is open or the control has a value.
fn menu_button(ui: &mut Ui, label: &str, text: &str, size: Vec2, open: bool, on: bool) -> Response {
    let t = tokens(ui.ctx());
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::ComboBox, ui.is_enabled(), label);
        info.current_text_value = Some(text.to_owned());
        info
    });
    // the Filter button is as wide as its text; a menu fills its row
    let chevron = label != FILTER;
    if ui.is_rect_visible(rect) {
        let (fill, border) = if open || on {
            (t.tint_over(t.card), t.accent)
        } else if r.hovered() || r.has_focus() {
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
        let mut inner = rect.shrink2(egui::vec2(8.0, 0.0));
        if chevron {
            let icon = Rect::from_center_size(
                egui::pos2(inner.right() - metrics::ICON_SMALL * 0.5, rect.center().y),
                Vec2::splat(metrics::ICON_SMALL),
            );
            icons::paint(
                ui,
                icon,
                Icon::ChevronDown,
                metrics::ICON_SMALL,
                t.text_secondary,
            );
            inner.max.x = icon.left() - 6.0;
        }
        let g = elided(ui, text, TextRole::Button, t.text, inner.width());
        let x = if chevron {
            inner.left()
        } else {
            inner.center().x - g.size().x * 0.5
        };
        let at = egui::pos2(x, rect.center().y - g.size().y * 0.5);
        ui.painter().galley(at, g, t.text);
        focus_ring(ui, rect, &r);
    }
    if r.gained_focus() {
        // in a low window the panel or the popover scrolls
        r.scroll_to_me(None);
    }
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::MenuButton, &r)
            .with_value(text)
            .with_selected(open),
    );
    r
}

/// A chip: the name of a filter with a cross. A name that is too long for the line is cut.
fn chip(ui: &mut Ui, name: &str) -> Response {
    let t = tokens(ui.ctx());
    let label = format!("Remove filter {name}");
    let (pad, gap, icon) = (8.0, 4.0, metrics::ICON_SMALL);
    let most = ui.max_rect().width() - 2.0 * pad - gap - icon;
    let g = elided(ui, name, TextRole::Caption, t.text, most);
    let size = egui::vec2(g.size().x + 2.0 * pad + gap + icon, metrics::MIN_TARGET);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), &label));
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same((metrics::MIN_TARGET * 0.5) as u8);
        let fill = if r.hovered() || r.has_focus() {
            t.row_hover
        } else {
            t.tint_over(t.panel)
        };
        let border = Stroke::new(metrics::BORDER, t.accent);
        ui.painter()
            .rect(rect, radius, fill, border, StrokeKind::Inside);
        let at = egui::pos2(rect.left() + pad, rect.center().y - g.size().y * 0.5);
        ui.painter().galley(at, g, t.text);
        let cross = Rect::from_center_size(
            egui::pos2(rect.right() - pad - icon * 0.5, rect.center().y),
            Vec2::splat(icon),
        );
        icons::paint(ui, cross, Icon::Close, icon, t.text_secondary);
        if r.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                radius,
                Stroke::new(metrics::FOCUS_RING, t.focus),
                StrokeKind::Outside,
            );
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::from_response(label.as_str(), HitRole::Button, &r).with_value(name),
        );
    }
    r.on_hover_text(label)
}
