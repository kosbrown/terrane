//! The Nodes tab (plan 4): search, favourites, recents, category groups, a help card, and insert
//! by Enter, double-click or drag onto the graph. An insert is one undo step that adds the node
//! right of the selected node and wires it when the kinds fit, then selects it, so pressing
//! Enter three times builds a chain without the pointer.
//!
//! Keyboard (search field focused): typing filters, Up/Down move the highlight, Enter inserts
//! the highlighted node and keeps the focus in the field (the text is cleared), Escape clears.

use egui::{Color32, CornerRadius, Frame, Key, Margin, Modifiers, Stroke, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_core::registry::Registry;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::IconButton;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::search_field::SearchField;

use crate::library::{self, LibraryEntry};
use crate::sidebar::SidebarTab;
use crate::util::{RowSpec, caption, note, row};

/// HitRegistry label of the search field.
pub const SEARCH_LABEL: &str = "Find a node";

/// The colour of an entry's category square.
pub fn square_color(t: &Tokens, cat: &str) -> Color32 {
    match library::category(cat) {
        Some(c) => t.category_color(c),
        None => t.text_secondary,
    }
}

/// Insert `type_id` after the selected node (one undo step), select it and remember it in the
/// recents. `pos` is a canvas position (`None`: right of the selection).
pub fn insert(app: &mut AppState, type_id: &str, pos: Option<[f32; 2]>) -> bool {
    let reg = app.registry().clone();
    let Some(spec) = reg.spec(type_id) else {
        app.toast(
            Status::Warning,
            format!("The node type `{type_id}` is not installed."),
        );
        return false;
    };
    let plan = library::plan_insert(
        &app.doc.project.graph,
        &reg,
        spec,
        app.selection.primary(),
        pos,
    );
    app.history.seal();
    app.queue(Action::Apply(plan.tx));
    app.queue(Action::Select(vec![plan.id]));
    let mut prefs = app.prefs.clone();
    prefs.push_recent_node(type_id);
    app.queue(Action::SetPrefs(Box::new(prefs)));
    true
}

/// The Nodes tab.
pub struct NodesTab {
    query: String,
    cursor: usize,
    focus: bool,
    search_focused: bool,
    dragging: Option<&'static str>,
    /// The type id under the cursor last frame (help card).
    current: Option<&'static str>,
    shown: usize,
    /// Height of the help card and hint below the list, measured last frame.
    footer_h: f32,
}

impl Default for NodesTab {
    fn default() -> Self {
        Self::new()
    }
}

impl NodesTab {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            cursor: 0,
            focus: false,
            search_focused: false,
            dragging: None,
            current: None,
            shown: 0,
            footer_h: 150.0,
        }
    }

    /// The flat list the keyboard cursor walks, in drawing order.
    fn visible(&self, reg: &Registry, app: &AppState, ui: &Ui) -> Vec<Section> {
        let all = library::entries(reg);
        if !self.query.trim().is_empty() {
            return vec![Section {
                title: format!("{} results", library::search(&all, &self.query).len()),
                entries: library::search(&all, &self.query),
                group: false,
            }];
        }
        let mut out = Vec::new();
        let fav = library::pick(&all, &app.prefs.favourites);
        if !fav.is_empty() {
            out.push(Section {
                title: "Favourites".into(),
                entries: fav,
                group: false,
            });
        }
        let rec: Vec<LibraryEntry> = library::pick(&all, &app.prefs.recent_nodes)
            .into_iter()
            .take(5)
            .collect();
        if !rec.is_empty() {
            out.push(Section {
                title: "Recent".into(),
                entries: rec,
                group: false,
            });
        }
        for (h, v) in library::groups(&all) {
            let open = Disclosure::new(h.as_str())
                .id_salt(("library-group", h.as_str()))
                .default_open(true)
                .is_open(ui);
            out.push(Section {
                title: h,
                entries: if open { v } else { Vec::new() },
                group: true,
            });
        }
        out
    }
}

struct Section {
    title: String,
    entries: Vec<LibraryEntry>,
    /// A category group (a disclosure) rather than a plain caption.
    group: bool,
}

impl SidebarTab for NodesTab {
    fn id(&self) -> &'static str {
        "nodes"
    }
    fn title(&self) -> &str {
        "Nodes"
    }
    fn activated(&mut self) {
        self.focus = true;
    }
    fn focus_search(&mut self) -> bool {
        self.focus = true;
        true
    }
    fn probe(&self) -> serde_json::Value {
        serde_json::json!({
            "query": self.query,
            "cursor": self.cursor,
            "current": self.current,
            "shown": self.shown,
            "search_focused": self.search_focused,
            "dragging": self.dragging,
        })
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let t = tokens(ui.ctx());
        let reg = cx.app.registry().clone();
        let sections = self.visible(&reg, cx.app, ui);
        let flat: Vec<LibraryEntry> = sections
            .iter()
            .flat_map(|s| s.entries.iter().copied())
            .collect();
        self.shown = flat.len();
        // keys while the search field has focus (consumed before the field sees them)
        let mut enter = false;
        if self.search_focused {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    self.cursor = (self.cursor + 1).min(flat.len().saturating_sub(1));
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    self.cursor = self.cursor.saturating_sub(1);
                }
                if i.key_pressed(Key::Enter) {
                    enter = true;
                }
            });
        }
        caption(ui, "Search");
        let before = self.query.clone();
        let r = ui.add(SearchField::new(&mut self.query, SEARCH_LABEL).label(SEARCH_LABEL));
        if self.query != before {
            self.cursor = 0;
        }
        if self.focus {
            r.request_focus();
            self.focus = false;
        }
        // a single-line field gives up focus on Enter: insert and take the focus back
        if enter && (r.lost_focus() || r.has_focus()) {
            if let Some(e) = flat.get(self.cursor.min(flat.len().saturating_sub(1))) {
                insert(cx.app, e.type_id(), None);
                self.query.clear();
                self.cursor = 0;
            }
            r.request_focus();
        }
        self.search_focused = r.has_focus() || (enter && r.lost_focus());
        if flat.is_empty() {
            self.cursor = 0;
        } else {
            self.cursor = self.cursor.min(flat.len() - 1);
        }
        self.current = flat.get(self.cursor).map(|e| e.type_id());
        ui.add_space(6.0);

        let list_h = (ui.available_height() - self.footer_h).max(60.0);
        let favs = cx.app.prefs.favourites.clone();
        let mut picked: Option<usize> = None;
        let mut insert_now: Option<&'static str> = None;
        let mut toggle_fav: Option<&'static str> = None;
        egui::ScrollArea::vertical()
            .id_salt("library-list")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut k = 0usize;
                for s in &sections {
                    let mut draw = |ui: &mut Ui, entries: &[LibraryEntry], k: &mut usize| {
                        for e in entries {
                            let selected = *k == self.cursor;
                            let fav = favs.iter().any(|f| f == e.type_id());
                            let resp = row(
                                ui,
                                egui::Id::unique(("library-row", s.title.as_str(), e.type_id())),
                                &RowSpec {
                                    label: e.label(),
                                    square: Some(square_color(&t, e.spec.category)),
                                    selected,
                                    value: Some(e.type_id().to_string()),
                                    indent: if s.group { 4.0 } else { 0.0 },
                                    reserve_right: metrics::MIN_TARGET,
                                    ..Default::default()
                                },
                            );
                            if selected && self.search_focused {
                                resp.scroll_to_me(None);
                            }
                            let star_rect = egui::Rect::from_min_size(
                                egui::pos2(
                                    resp.rect.right() - metrics::MIN_TARGET,
                                    resp.rect.top(),
                                ),
                                egui::vec2(metrics::MIN_TARGET, metrics::MIN_TARGET),
                            );
                            if fav || resp.hovered() || selected {
                                let label = if fav {
                                    "Remove from favourites"
                                } else {
                                    "Add to favourites"
                                };
                                let star = ui.put(
                                    star_rect,
                                    IconButton::new(Icon::Star, label)
                                        .size(metrics::MIN_TARGET)
                                        .selected(fav),
                                );
                                if star.clicked() {
                                    toggle_fav = Some(e.type_id());
                                }
                            }
                            if resp.clicked() {
                                picked = Some(*k);
                            }
                            if resp.double_clicked() {
                                insert_now = Some(e.type_id());
                            }
                            if resp.drag_started() {
                                self.dragging = Some(e.type_id());
                            }
                            let resp = resp.on_hover_text(e.spec.help);
                            let _ = resp;
                            *k += 1;
                        }
                    };
                    if s.group {
                        let title = s.title.clone();
                        let _ = Disclosure::new(title.as_str())
                            .id_salt(("library-group", title.as_str()))
                            .default_open(true)
                            .trailing(format!(
                                "{}",
                                reg.iter()
                                    .filter(|n| library::group_label(n.spec().category) == title)
                                    .count()
                            ))
                            .show(ui, |ui| draw(ui, &s.entries, &mut k));
                    } else {
                        ui.add_space(4.0);
                        caption(ui, &s.title);
                        draw(ui, &s.entries, &mut k);
                        ui.add_space(4.0);
                    }
                }
                if flat.is_empty() && !self.query.trim().is_empty() {
                    ui.add_space(8.0);
                    note(ui, "No node matches. Try another word or clear the search.");
                }
            });
        if let Some(k) = picked {
            self.cursor = k;
            self.current = flat.get(k).map(|e| e.type_id());
        }
        if let Some(id) = toggle_fav {
            let mut prefs = cx.app.prefs.clone();
            library::toggle_favourite(&mut prefs.favourites, id);
            cx.app.prefs.favourites = prefs.favourites.clone();
            cx.app.queue(Action::SetPrefs(Box::new(prefs)));
        }
        if let Some(id) = insert_now {
            insert(cx.app, id, None);
        }
        // drag a row onto the graph (the editor pane)
        if let Some(id) = self.dragging {
            let ctx = ui.ctx().clone();
            let (released, pos) =
                ctx.input(|i| (i.pointer.any_released(), i.pointer.interact_pos()));
            if let Some(p) = pos {
                let label = reg.spec(id).map_or(id, |s| s.label);
                egui::Area::new(egui::Id::unique("library-drag-ghost"))
                    .order(egui::Order::Tooltip)
                    .fixed_pos(p + egui::vec2(12.0, 8.0))
                    .interactable(false)
                    .show(&ctx, |ui| {
                        Frame::new()
                            .fill(t.card)
                            .stroke(Stroke::new(metrics::BORDER, t.accent))
                            .corner_radius(CornerRadius::same(metrics::RADIUS_CONTROL))
                            .inner_margin(Margin::symmetric(8, 4))
                            .show(ui, |ui| {
                                ui.label(TextRole::Body.rich(label).color(t.text));
                            });
                    });
            }
            if released {
                let over_editor = pos.is_some_and(|p| {
                    HitRegistry::frame(&ctx)
                        .by_role(HitRole::Pane)
                        .into_iter()
                        .any(|e| e.pane.as_deref() == Some("editor") && e.rect.contains(p))
                });
                if over_editor {
                    insert(cx.app, id, None);
                }
                self.dragging = None;
            }
        }
        let top = ui.cursor().top();
        ui.add_space(6.0);
        help_card(ui, &t, self.current.and_then(|id| reg.spec(id)));
        note(ui, "Drag a node to the graph, or press Enter");
        // the list leaves room for the footer and the panel's bottom margin; measured from the
        // cursor, not `min_rect`: a side panel's ui fills its height, so `min_rect` would count
        // the list's own lost height again and the list would shrink every frame
        let h = ui.cursor().top() - top + 10.0;
        if (h - self.footer_h).abs() > 0.5 {
            self.footer_h = h;
            ui.ctx().request_repaint();
        }
    }
}

/// The help card of the highlighted node: name, group, help text and ports.
fn help_card(ui: &mut Ui, t: &Tokens, spec: Option<&'static terrane_core::spec::NodeSpec>) {
    Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(metrics::BORDER, t.separator))
        .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(92.0);
            let Some(s) = spec else {
                note(ui, "Pick a node to read what it does.");
                return;
            };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(
                    egui::vec2(metrics::CATEGORY_SQUARE, metrics::CATEGORY_SQUARE),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(r, CornerRadius::same(2), square_color(t, s.category));
                ui.label(TextRole::Label.rich(s.label).color(t.text));
                ui.label(
                    TextRole::Caption
                        .rich(&library::group_label(s.category))
                        .color(t.text_secondary),
                );
            });
            let help = if s.help.is_empty() {
                "No help text yet."
            } else {
                s.help
            };
            ui.add(egui::Label::new(TextRole::Caption.rich(help).color(t.text)).wrap());
            note(ui, &ports_line(s));
        });
}

/// "In: Height · Out: Height, Density".
pub fn ports_line(s: &terrane_core::spec::NodeSpec) -> String {
    let ins: Vec<&str> = s.inputs.iter().map(|i| i.label).collect();
    let outs: Vec<&str> = s.outputs.iter().map(|o| o.label).collect();
    let part = |v: &[&str]| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.join(", ")
        }
    };
    format!("In: {} \u{b7} Out: {}", part(&ins), part(&outs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn insert_queues_one_step_a_selection_and_the_recents() {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        let mut app = AppState::new(Arc::new(r));
        assert!(insert(&mut app, "trial.noise", None));
        assert_eq!(app.queued(), 3);
        terrane_app_core::dispatch::run_queue(&mut app);
        assert_eq!(app.doc.project.graph.nodes.len(), 1);
        let first = app.selection.primary().expect("selected");
        assert!(insert(&mut app, "trial.blur", None));
        terrane_app_core::dispatch::run_queue(&mut app);
        assert_eq!(app.doc.project.graph.edges.len(), 1);
        assert_ne!(app.selection.primary(), Some(first));
        assert_eq!(app.prefs.recent_nodes[0], "trial.blur");
        assert_eq!(app.history.len(), 2);
        assert_eq!(app.history.undo_label(), Some("Add Trial Blur"));
        assert!(!insert(&mut app, "no.such", None));
        assert_eq!(app.pending_toasts().len(), 1);
    }

    #[test]
    fn ports_line_and_colours() {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        assert_eq!(
            ports_line(r.spec("trial.points").unwrap()),
            "In: Height \u{b7} Out: Points, Density"
        );
        assert_eq!(
            ports_line(r.spec("trial.noise").unwrap()),
            "In: none \u{b7} Out: Height"
        );
        let t = Tokens::dark();
        assert_eq!(square_color(&t, "trial"), t.text_secondary);
        assert_eq!(
            square_color(&t, "erosion"),
            t.category_color(terrane_ui_kit::tokens::Category::Erosion)
        );
        let mut n = NodesTab::default();
        assert!(n.focus_search());
        n.activated();
        assert_eq!(n.probe()["query"], "");
        assert_eq!(n.id(), "nodes");
        assert_eq!(n.title(), "Nodes");
    }
}
