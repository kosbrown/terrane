//! The Nodes tab (plan 4): search, filters, favourites, recents, the function groups, a help card,
//! and insert by Enter, double-click or drag onto the graph. An insert is one undo step that adds the node
//! right of the selected node and wires it when the kinds fit, then selects it, so pressing
//! Enter three times builds a chain without the pointer. Node presets (a short chain with set
//! parameters, such as the rock presets) are listed under "Presets" and found by the search;
//! they insert the same way, as one undo step.
//!
//! Keyboard (search field focused): typing filters, Up/Down move the highlight, Enter inserts
//! the highlighted node and keeps the focus in the field (the text is cleared), Escape clears,
//! F1 opens the Node guide on the highlighted node. A filter word (`map:3d`) with a space or Enter
//! after it becomes a chip, and Backspace in the empty field takes the last chip away.
//!
//! Workspace layout (spec section 5): the Filter button beside the search field
//! ([`crate::library_filter`]); the pills All, Favourites and Recent under it; 28 pt rows with
//! the pack name at the right, or the tag "In graph" when the document uses that node type; the
//! help card ends with the link "Open in Node Guide" (F1).

use egui::{Color32, CornerRadius, Frame, Key, Margin, Modifiers, Stroke, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::guide::catalog::Catalog;
use terrane_app_core::guide::find::{self, Finder, Fit, Fits, Scene};
use terrane_app_core::guide::pages::guide_label;
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_app_core::wiring::AddRules;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{IconButton, Link};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::search_field::SearchField;

use crate::library::{self, InsertPlan, LibraryEntry, NodePreset, NodePresets};
use crate::library_filter::{Enter, FilterBar, FilterView, UNKNOWN};
use crate::sidebar::SidebarTab;
use crate::util::{RowSpec, caption, note, pill, row};

/// HitRegistry label of the search field.
pub const SEARCH_LABEL: &str = "Find a node";
/// The tag of a row whose node type the document uses.
pub const IN_GRAPH: &str = "In graph";
/// The link of the help card to the Node guide page of the node.
pub const GUIDE_LINK: &str = "Open in Node Guide";
/// Height of a node row in points.
pub const ROW_H: f32 = 28.0;

/// The list is at least this high, in points.
const LIST_MIN: f32 = 60.0;
/// Height of the help card and its hint before the first measurement.
const FOOTER_H: f32 = 150.0;
/// The bottom margin of the panel.
const PANEL_MARGIN: f32 = 10.0;

/// The filter pills over the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    /// Favourites and recents first, then every group and the presets (the list as before).
    #[default]
    All,
    /// The favourite nodes only.
    Favourites,
    /// The recent nodes only.
    Recent,
}

impl Filter {
    /// The pills in their order.
    pub const ALL: [Filter; 3] = [Filter::All, Filter::Favourites, Filter::Recent];

    /// The pill label (the words of the old section captions).
    pub const fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Favourites => "Favourites",
            Filter::Recent => "Recent",
        }
    }

    /// The probe id.
    pub const fn id(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Favourites => "favourites",
            Filter::Recent => "recent",
        }
    }

    /// What the list says when the filter shows nothing and nothing is searched.
    const fn empty_note(self) -> &'static str {
        match self {
            Filter::All => "No node matches. Try another word or clear the search.",
            Filter::Favourites => "No favourites yet. Click the star of a node to add it.",
            Filter::Recent => "No recent nodes yet. Nodes you add appear here.",
        }
    }
}

/// The trailing text of a node row: "In graph" when the document uses the type, else the pack
/// name (the part of the type id before the dot).
pub fn row_trailing(type_id: &str, in_graph: bool) -> &str {
    if in_graph {
        IN_GRAPH
    } else {
        terrane_app_core::guide::pages::pack_of(type_id)
    }
}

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
    insert_fit(app, type_id, pos, None)
}

/// [`insert`] with the wire of the filter After or Before, when the list has one for the type.
/// Before puts the node left of the selected one.
pub fn insert_fit(
    app: &mut AppState,
    type_id: &str,
    pos: Option<[f32; 2]>,
    fit: Option<(Fits, &Fit)>,
) -> bool {
    let reg = app.registry().clone();
    let Some(spec) = reg.spec(type_id) else {
        app.toast(
            Status::Warning,
            format!("The node type `{type_id}` is not installed."),
        );
        return false;
    };
    let plan = plan_with(app, &reg, spec, pos, fit);
    if let Some(text) = plan.message {
        app.toast(Status::Info, text);
    }
    app.history.seal();
    app.queue(Action::Apply(plan.tx));
    app.queue(Action::Select(vec![plan.id]));
    // the new card (tall with its preview) pans into the graph's view
    app.ui.reveal_nodes(plan.id, plan.added);
    let mut prefs = app.prefs.clone();
    prefs.push_recent_node(type_id);
    app.queue(Action::SetPrefs(Box::new(prefs)));
    true
}

fn plan_with(
    app: &AppState,
    reg: &Registry,
    spec: &'static NodeSpec,
    pos: Option<[f32; 2]>,
    fit: Option<(Fits, &Fit)>,
) -> InsertPlan {
    let g = &app.doc.project.graph;
    let selected = app.selection.primary();
    // a lesson shows how to connect the other inputs
    let rules = (!app.ui.lesson_running).then(|| AddRules::of(app));
    let rules = rules.as_ref();
    match (fit, selected) {
        (Some((Fits::After, f)), Some(_)) => {
            let link = Some((f.from, f.to));
            library::plan_after(g, reg, spec, selected, link, pos, rules)
        }
        (Some((Fits::Before, f)), Some(n)) => library::plan_before(g, reg, spec, n, f, pos, rules)
            .unwrap_or_else(|| library::plan_insert(g, reg, spec, None, pos, rules)),
        _ => library::plan_insert(g, reg, spec, selected, pos, rules),
    }
}

/// Insert `preset`'s chain after the selected node (one undo step) and select its last node.
pub fn insert_preset(app: &mut AppState, preset: &NodePreset, pos: Option<[f32; 2]>) -> bool {
    let reg = app.registry().clone();
    let rules = (!app.ui.lesson_running).then(|| AddRules::of(app));
    let plan = match library::plan_preset(
        &app.doc.project.graph,
        &reg,
        preset,
        app.selection.primary(),
        pos,
        rules.as_ref(),
    ) {
        Ok(p) => p,
        Err(e) => {
            app.toast(Status::Warning, e);
            return false;
        }
    };
    if let Some(text) = plan.message {
        app.toast(Status::Info, text);
    }
    app.history.seal();
    app.queue(Action::Apply(plan.tx));
    app.queue(Action::Select(vec![plan.id]));
    // the last node of the chain pans into the graph's view, as a single node does
    app.ui.reveal_nodes(plan.id, plan.added);
    true
}

/// One row of the list: a node type or a preset (index into the presets).
#[derive(Clone, Copy, Debug)]
enum Item {
    Node(LibraryEntry),
    Preset(usize),
}

impl Item {
    /// What the probe reports: the type id, or `preset:<id>`.
    fn key(&self, presets: &[NodePreset]) -> Option<String> {
        match self {
            Item::Node(e) => Some(e.type_id().to_string()),
            Item::Preset(i) => presets.get(*i).map(|p| format!("preset:{}", p.id)),
        }
    }
}

/// The Nodes tab.
pub struct NodesTab {
    query: String,
    cursor: usize,
    focus: bool,
    search_focused: bool,
    dragging: Option<LibraryEntry>,
    /// The type id (or `preset:<id>`) under the cursor last frame (help card).
    current: Option<String>,
    shown: usize,
    /// Height of the help card and hint below the list, measured last frame.
    footer_h: f32,
    /// The chosen pill.
    filter: Filter,
    /// The filters with their button and chips.
    bar: FilterBar,
    /// The nodes that match the filters, last frame.
    matches: usize,
    /// The name of the selected node, last frame.
    selected: Option<String>,
    /// The help card's area last frame (F1 over it opens the Node guide).
    card_rect: Option<egui::Rect>,
    /// The node types of the document, whose rows say "In graph".
    in_graph: Vec<String>,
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
            footer_h: FOOTER_H,
            filter: Filter::All,
            bar: FilterBar::default(),
            matches: 0,
            selected: None,
            card_rect: None,
            in_graph: Vec::new(),
        }
    }

    /// The sections of the list, in drawing order. `finder` has the filters and the text.
    fn visible(
        &self,
        all: &[&'static NodeSpec],
        finder: &Finder<'_>,
        look: &Look<'_>,
        app: &AppState,
        ui: &Ui,
    ) -> Vec<Section> {
        let presets = look.presets;
        let reg = app.registry();
        let entries: Vec<LibraryEntry> = library::entries(reg);
        let as_entries = |v: Vec<&'static NodeSpec>| -> Vec<LibraryEntry> {
            v.into_iter().map(|spec| LibraryEntry { spec }).collect()
        };
        let plain = |title: String, entries: Vec<LibraryEntry>, presets: Vec<usize>| Section {
            title,
            count: entries.len() + presets.len(),
            entries,
            presets,
            group: None,
        };
        // the set of the chosen pill; a search looks inside it
        let set = match self.filter {
            Filter::All => entries.clone(),
            Filter::Favourites => library::pick(&entries, &app.prefs.favourites),
            Filter::Recent => library::pick(&entries, &app.prefs.recent_nodes),
        };
        if !look.text.is_empty() {
            let found = as_entries(finder.search(set.iter().map(|e| e.spec)));
            // the catalog does not describe presets, so a filter leaves them out
            let more = if self.filter == Filter::All && !look.filtered {
                library::search_presets(presets, look.text)
            } else {
                Vec::new()
            };
            let title = format!("{} results", found.len() + more.len());
            return vec![plain(title, found, more)];
        }
        if self.filter != Filter::All {
            // the pill names the list: no caption over it
            let mut set = set;
            set.retain(|e| finder.matches(e.spec));
            return vec![plain(String::new(), set, Vec::new())];
        }
        let mut out = Vec::new();
        if !look.filtered {
            let fav = library::pick(&entries, &app.prefs.favourites);
            if !fav.is_empty() {
                out.push(plain("Favourites".into(), fav, Vec::new()));
            }
            let mut rec = library::pick(&entries, &app.prefs.recent_nodes);
            rec.truncate(5);
            if !rec.is_empty() {
                out.push(plain("Recent".into(), rec, Vec::new()));
            }
        }
        let mut groups = Vec::new();
        for g in finder.groups(all) {
            groups.push((g.title, g.open, as_entries(g.specs), Vec::new()));
        }
        if !presets.is_empty() && !look.filtered {
            let mut idx: Vec<usize> = (0..presets.len()).collect();
            idx.sort_by(|a, b| presets[*a].label.cmp(presets[*b].label));
            groups.push((library::PRESETS_GROUP.into(), false, Vec::new(), idx));
        }
        for (title, open, entries, presets) in groups {
            let group = GroupHead {
                // a new filter makes new groups: each has its own open state
                salt: format!("{}|{title}", look.words),
                open,
            };
            let count = entries.len() + presets.len();
            let shown = group.disclosure(&title, count).is_open(ui);
            out.push(Section {
                title,
                count,
                entries: if shown { entries } else { Vec::new() },
                presets: if shown { presets } else { Vec::new() },
                group: Some(group),
            });
        }
        out
    }

    /// Set the filters from search words, for the action `library.filter`. False when a word is
    /// not a filter; then the filters stay as they are.
    fn set_words(&mut self, reg: &Registry, words: &str) -> bool {
        let q = find::parse(Catalog::builtin(), reg, words);
        if q.open || !q.unknown.is_empty() || !q.text.is_empty() {
            return false;
        }
        self.bar.filter = q.filter;
        self.cursor = 0;
        true
    }
}

/// What the list shows in one frame.
struct Look<'a> {
    presets: &'a [NodePreset],
    /// The search text without the filter words.
    text: &'a str,
    /// A filter is on.
    filtered: bool,
    /// The filters as search words.
    words: &'a str,
}

/// A section with a header that folds it.
struct GroupHead {
    salt: String,
    /// Open until the user folds it.
    open: bool,
}

impl GroupHead {
    fn disclosure(&self, title: &str, count: usize) -> Disclosure {
        Disclosure::new(title)
            .id_salt(("library-group", self.salt.as_str()))
            .default_open(self.open)
            .trailing(count.to_string())
    }
}

struct Section {
    title: String,
    /// The rows of the section, also while it is folded.
    count: usize,
    /// The rows to draw: none while the section is folded.
    entries: Vec<LibraryEntry>,
    /// Presets after the entries (indices into the presets).
    presets: Vec<usize>,
    /// A group with a header (a disclosure) rather than a plain caption.
    group: Option<GroupHead>,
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
    fn set_filter(&mut self, words: &str, app: &mut AppState) {
        let reg = app.registry().clone();
        if !self.set_words(&reg, words) {
            app.toast(Status::Warning, UNKNOWN);
        }
    }
    fn probe(&self) -> serde_json::Value {
        serde_json::json!({
            "filters": self.bar.probe(Catalog::builtin(), self.selected.as_deref(), self.matches),
            "filter": self.filter.id(),
            "in_graph": self.in_graph,
            "query": self.query,
            "cursor": self.cursor,
            "current": self.current,
            "shown": self.shown,
            "search_focused": self.search_focused,
            "dragging": self.dragging.map(|e| e.type_id()),
        })
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let reg = cx.app.registry().clone();
        let catalog = Catalog::builtin();
        let presets = cx
            .ext
            .get::<NodePresets>()
            .map(|p| p.0.clone())
            .unwrap_or_default();
        self.bar.paused = cx.app.ui.lesson_running;
        self.bar.take_keys(ui);
        if self.search_focused && self.query.is_empty() && self.bar.backspace(ui) {
            self.cursor = 0;
        }
        let typed = find::parse(catalog, &reg, &self.query);
        let active = self.bar.active(&typed);
        let graph = &cx.app.doc.project.graph;
        let scene = Scene::new(&reg, graph, cx.app.selection.primary());
        self.selected = scene.selected_name().map(str::to_string);
        let words = active.words(catalog);
        let filtered = !active.is_off();
        let ready = self.bar.ready_types(&scene, active.ready).cloned();
        let finder = Finder::new(scene, active, &typed.text, ready.as_ref());
        let all: Vec<&'static NodeSpec> = reg.iter().map(|n| n.spec()).collect();
        self.matches = all.iter().filter(|s| finder.matches(s)).count();
        let look = Look {
            presets: &presets,
            text: &typed.text,
            filtered,
            words: &words,
        };
        let sections = self.visible(&all, &finder, &look, cx.app, ui);
        let flat: Vec<Item> = sections
            .iter()
            .flat_map(|s| {
                s.entries
                    .iter()
                    .map(|e| Item::Node(*e))
                    .chain(s.presets.iter().map(|i| Item::Preset(*i)))
            })
            .collect();
        self.shown = flat.len();
        let enter = self.search_keys(ui, flat.len());
        // F1 in the search field or over the help card: the Node guide of the highlighted node
        // (after the keymap's own F1, which asked for the selected graph node: this one wins)
        let f1 = ui.input(|i| i.key_pressed(Key::F1));
        let over_card = self.card_rect.is_some_and(|r| ui.rect_contains_pointer(r));
        let mut guide = None;
        if f1
            && (self.search_focused || over_card)
            && let Some(Item::Node(e)) = flat.get(self.cursor)
        {
            guide = Some(e.type_id());
        }
        let mut add = self.top_row(ui, &reg, &flat, &presets, &finder, &all, enter);
        if let Some(text) = self.bar.hint(&typed) {
            ui.add_space(4.0);
            note(ui, text);
        }
        ui.add_space(8.0);
        self.pills_ui(ui);
        ui.add_space(6.0);
        let selected = self.selected.clone();
        if self.bar.chips(ui, catalog, selected.as_deref()) {
            self.cursor = 0;
        }

        // in a low window with many chips there is no room for the help card: the list stays
        let room = ui.available_height();
        let card = room - self.footer_h >= LIST_MIN;
        let list_h = if card {
            room - self.footer_h
        } else {
            (room - PANEL_MARGIN).max(LIST_MIN)
        };
        let favs = cx.app.prefs.favourites.clone();
        let used: std::collections::BTreeSet<&str> = cx
            .app
            .doc
            .project
            .graph
            .nodes
            .values()
            .map(|n| n.type_id.as_str())
            .collect();
        if !self
            .in_graph
            .iter()
            .map(String::as_str)
            .eq(used.iter().copied())
        {
            self.in_graph = used.iter().map(|t| t.to_string()).collect();
        }
        let marks = RowMarks {
            favs: &favs,
            used: &used,
        };
        let picks = self.rows_ui(ui, &sections, &presets, &marks, filtered, list_h);
        if let Some(k) = picks.picked {
            self.cursor = k;
            self.current = flat.get(k).and_then(|e| e.key(&presets));
        }
        if let Some(id) = picks.insert_node {
            add = Some(Item::Node(id));
        }
        if let Some(i) = picks.insert_preset {
            add = Some(Item::Preset(i));
        }
        if let Some(e) = self.drag_row_to_graph(ui, &reg) {
            add = Some(Item::Node(e));
        }
        let fit = match add {
            Some(Item::Node(e)) => finder.fit(e.type_id()).cloned(),
            _ => None,
        };
        let side = finder.side();
        match add {
            Some(Item::Node(e)) => {
                insert_fit(cx.app, e.type_id(), None, fit.as_ref().map(|f| (side, f)));
            }
            Some(Item::Preset(i)) => {
                if let Some(p) = presets.get(i) {
                    insert_preset(cx.app, p, None);
                }
            }
            None => {}
        }
        if let Some(id) = picks.toggle_fav {
            let mut prefs = cx.app.prefs.clone();
            library::toggle_favourite(&mut prefs.favourites, id);
            cx.app.prefs.favourites = prefs.favourites.clone();
            cx.app.queue(Action::SetPrefs(Box::new(prefs)));
        }
        let link = if card {
            self.footer_ui(ui, &flat, &presets, &reg)
        } else {
            self.card_rect = None;
            if picks.picked.is_some() {
                // the card of the new row can be lower
                self.footer_h = FOOTER_H;
            }
            None
        };
        if let Some(type_id) = link.or(guide) {
            cx.app
                .queue(Action::NodeReference(Some(type_id.to_string())));
        }
    }
}

/// What marks a node row: the favourites (a star) and the node types of the document ("In
/// graph").
struct RowMarks<'a> {
    favs: &'a [String],
    used: &'a std::collections::BTreeSet<&'a str>,
}

/// What the rows of the list asked for in one frame.
#[derive(Default)]
struct ListPicks {
    /// A row clicked: its index in the flat list.
    picked: Option<usize>,
    /// A node row double-clicked.
    insert_node: Option<LibraryEntry>,
    /// A preset row double-clicked (an index into the presets).
    insert_preset: Option<usize>,
    /// A star clicked.
    toggle_fav: Option<&'static str>,
}

impl NodesTab {
    /// The keys while the search field has focus, consumed before the field sees them: Up and
    /// Down move the cursor over the `len` rows. Returns whether Enter was pressed.
    fn search_keys(&mut self, ui: &mut Ui, len: usize) -> bool {
        let mut enter = false;
        if self.search_focused {
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    self.cursor = (self.cursor + 1).min(len.saturating_sub(1));
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    self.cursor = self.cursor.saturating_sub(1);
                }
                if i.key_pressed(Key::Enter) {
                    enter = true;
                }
            });
        }
        enter
    }

    /// The search field and the Filter button in one line. Returns the row to insert.
    #[expect(clippy::too_many_arguments, reason = "the parts of one frame")]
    fn top_row(
        &mut self,
        ui: &mut Ui,
        reg: &Registry,
        flat: &[Item],
        presets: &[NodePreset],
        finder: &Finder<'_>,
        all: &[&'static NodeSpec],
        enter: bool,
    ) -> Option<Item> {
        let selected = self.selected.clone();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let width = ui.available_width() - self.bar.button_width(ui) - 8.0;
            let add = self.search_field(ui, reg, flat, presets, enter, width);
            let view = FilterView {
                catalog: Catalog::builtin(),
                finder,
                specs: all,
                selected: selected.as_deref(),
            };
            if self.bar.button(ui, &view) {
                self.cursor = 0;
            }
            add
        })
        .inner
    }

    /// The search field. Enter returns the row under the cursor to insert it, and keeps the focus (a
    /// single-line field gives it up on Enter); after a filter word it adds the filter. Then the
    /// cursor is clamped to the list.
    fn search_field(
        &mut self,
        ui: &mut Ui,
        reg: &Registry,
        flat: &[Item],
        presets: &[NodePreset],
        enter: bool,
        width: f32,
    ) -> Option<Item> {
        let before = self.query.clone();
        let r = ui.add(
            SearchField::new(&mut self.query, SEARCH_LABEL)
                .label(SEARCH_LABEL)
                .width(width),
        );
        if self.query != before {
            self.cursor = 0;
        }
        let enter_here = enter && (r.lost_focus() || r.has_focus());
        let field = &mut self.query;
        let word = self
            .bar
            .take_words(Catalog::builtin(), reg, field, enter_here);
        if self.query != before {
            // the list of this frame does not know the new chip
            ui.ctx().request_repaint();
        }
        if self.focus {
            r.request_focus();
            self.focus = false;
        }
        let mut add = None;
        if enter_here {
            if word == Enter::List {
                add = flat.get(self.cursor.min(flat.len().saturating_sub(1)));
            }
            if add.is_some() {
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
        self.current = flat.get(self.cursor).and_then(|e| e.key(presets));
        add.copied()
    }

    /// The filter pills All, Favourites and Recent. A new pill puts the cursor on the first
    /// row.
    fn pills_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for f in Filter::ALL {
                if pill(ui, f.label(), self.filter == f).clicked() && self.filter != f {
                    self.filter = f;
                    self.cursor = 0;
                }
            }
        });
    }

    /// The scrolling list: each section under a caption or in a disclosure (a group, with its
    /// count), and a note when nothing matches.
    fn rows_ui(
        &mut self,
        ui: &mut Ui,
        sections: &[Section],
        presets: &[NodePreset],
        marks: &RowMarks<'_>,
        filtered: bool,
        list_h: f32,
    ) -> ListPicks {
        let empty = sections.iter().all(|s| s.count == 0);
        let mut picks = ListPicks::default();
        egui::ScrollArea::vertical()
            .id_salt("library-list")
            .max_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let mut k = 0usize;
                for s in sections {
                    if let Some(group) = &s.group {
                        let shown = group.disclosure(&s.title, s.count).show(ui, |ui| {
                            self.section_rows(ui, s, &mut k, presets, marks, &mut picks)
                        });
                        if let Some(help) = group_help(&s.title) {
                            let _ = shown.header.on_hover_text(help);
                        }
                    } else {
                        ui.add_space(4.0);
                        if !s.title.is_empty() {
                            caption(ui, &s.title);
                        }
                        self.section_rows(ui, s, &mut k, presets, marks, &mut picks);
                        ui.add_space(4.0);
                    }
                }
                if empty && filtered {
                    ui.add_space(8.0);
                    if self.bar.no_match(ui) {
                        self.query.clear();
                        self.cursor = 0;
                    }
                } else if empty {
                    let text = if self.query.trim().is_empty() {
                        self.filter.empty_note()
                    } else {
                        Filter::All.empty_note()
                    };
                    ui.add_space(8.0);
                    note(ui, text);
                }
            });
        picks
    }

    /// The rows of one section: its nodes (with a favourite star on hover, selection or when a
    /// favourite) and then its presets. `k` counts the rows of the flat list.
    fn section_rows(
        &mut self,
        ui: &mut Ui,
        s: &Section,
        k: &mut usize,
        presets: &[NodePreset],
        marks: &RowMarks<'_>,
        picks: &mut ListPicks,
    ) {
        let t = tokens(ui.ctx());
        for e in &s.entries {
            let selected = *k == self.cursor;
            let fav = marks.favs.iter().any(|f| f == e.type_id());
            let in_graph = marks.used.contains(e.type_id());
            // the star shows on a favourite, the cursor row and the row under the pointer; the
            // row's tag moves left to make room for it
            let next =
                egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), ROW_H));
            let star = fav || selected || ui.rect_contains_pointer(next);
            let resp = row(
                ui,
                egui::Id::unique(("library-row", s.title.as_str(), e.type_id())),
                &RowSpec {
                    label: e.label(),
                    square: Some(square_color(&t, e.spec.category)),
                    selected,
                    value: Some(e.type_id().to_string()),
                    indent: if s.group.is_some() { 4.0 } else { 0.0 },
                    reserve_right: if star { metrics::MIN_TARGET } else { 0.0 },
                    trailing: Some(row_trailing(e.type_id(), in_graph)),
                    trailing_tag: in_graph,
                    height: ROW_H,
                    ..Default::default()
                },
            );
            if selected && self.search_focused {
                resp.scroll_to_me(None);
            }
            let star_rect = egui::Rect::from_center_size(
                egui::pos2(
                    resp.rect.right() - metrics::MIN_TARGET * 0.5,
                    resp.rect.center().y,
                ),
                egui::vec2(metrics::MIN_TARGET, metrics::MIN_TARGET),
            );
            if star {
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
                    picks.toggle_fav = Some(e.type_id());
                }
            }
            if resp.clicked() {
                picks.picked = Some(*k);
            }
            if resp.double_clicked() {
                picks.insert_node = Some(*e);
            }
            if resp.drag_started() {
                self.dragging = Some(*e);
            }
            let _ = resp.on_hover_text(e.spec.help);
            *k += 1;
        }
        for i in &s.presets {
            let Some(p) = presets.get(*i) else {
                continue;
            };
            let selected = *k == self.cursor;
            let resp = row(
                ui,
                egui::Id::unique(("library-preset", s.title.as_str(), p.id)),
                &RowSpec {
                    label: p.label,
                    square: Some(square_color(&t, p.category)),
                    selected,
                    value: Some(format!("preset:{}", p.id)),
                    indent: if s.group.is_some() { 4.0 } else { 0.0 },
                    trailing: Some("Preset"),
                    height: ROW_H,
                    ..Default::default()
                },
            );
            if selected && self.search_focused {
                resp.scroll_to_me(None);
            }
            if resp.clicked() {
                picks.picked = Some(*k);
            }
            if resp.double_clicked() {
                picks.insert_preset = Some(*i);
            }
            let _ = resp.on_hover_text(p.help);
            *k += 1;
        }
    }

    /// While a node row is dragged: a ghost label at the pointer. Returns the node when it is
    /// released over the graph (the editor pane).
    fn drag_row_to_graph(&mut self, ui: &Ui, reg: &Registry) -> Option<LibraryEntry> {
        let entry = self.dragging?;
        let id = entry.type_id();
        let t = tokens(ui.ctx());
        let ctx = ui.ctx().clone();
        let (released, pos) = ctx.input(|i| (i.pointer.any_released(), i.pointer.interact_pos()));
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
        if !released {
            return None;
        }
        self.dragging = None;
        let over_editor = pos.is_some_and(|p| {
            HitRegistry::frame(&ctx)
                .by_role(HitRole::Pane)
                .into_iter()
                .any(|e| e.pane.as_deref() == Some("editor") && e.rect.contains(p))
        });
        over_editor.then_some(entry)
    }

    /// The footer under the list: the help card of the row under the cursor (or the preset
    /// card) and a hint. Its height is measured for the next frame's list height. Returns the
    /// type id of the node whose link "Open in Node Guide" was clicked.
    fn footer_ui(
        &mut self,
        ui: &mut Ui,
        flat: &[Item],
        presets: &[NodePreset],
        reg: &Registry,
    ) -> Option<&'static str> {
        let t = tokens(ui.ctx());
        let top = ui.cursor().top();
        ui.add_space(6.0);
        let card_top = ui.cursor().top();
        let guide = match flat.get(self.cursor) {
            Some(Item::Preset(i)) if presets.get(*i).is_some() => {
                preset_card(ui, &t, reg, &presets[*i]);
                None
            }
            _ => help_card(ui, &t, self.current.as_deref().and_then(|id| reg.spec(id))),
        };
        self.card_rect = Some(egui::Rect::from_x_y_ranges(
            ui.max_rect().x_range(),
            card_top..=ui.cursor().top(),
        ));
        note(ui, "Drag a node to the graph, or press Enter");
        // the list leaves room for the footer and the panel's bottom margin; measured from the
        // cursor, not `min_rect`: a side panel's ui fills its height, so `min_rect` would count
        // the list's own lost height again and the list would shrink every frame
        let h = ui.cursor().top() - top + PANEL_MARGIN;
        if (h - self.footer_h).abs() > 0.5 {
            self.footer_h = h;
            ui.ctx().request_repaint();
        }
        guide
    }
}

/// The sentence of the catalog for the heading of a function group.
fn group_help(title: &str) -> Option<&'static str> {
    let functions = &Catalog::builtin().functions;
    let found = functions.iter().find(|n| n.label == title)?;
    Some(found.help.as_str())
}

/// The help card of the highlighted node: name, function group, help text, needs, ports and the
/// link "Open in Node Guide" with its key F1. Returns the node's type id when the link was clicked.
fn help_card(ui: &mut Ui, t: &Tokens, spec: Option<&'static NodeSpec>) -> Option<&'static str> {
    let mut guide = None;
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
                        .rich(Catalog::builtin().group_label(s.type_id))
                        .color(t.text_secondary),
                );
            });
            let help = if s.help.is_empty() {
                "No help text yet."
            } else {
                s.help
            };
            ui.add(egui::Label::new(TextRole::Caption.rich(help).color(t.text)).wrap());
            if let Some(needs) = find::needs_line(s) {
                note(ui, &needs);
            }
            note(ui, &ports_line(s));
            ui.horizontal(|ui| {
                let link = ui
                    .add(Link::new(GUIDE_LINK).icon(Icon::Help))
                    .on_hover_text(guide_label(s.label));
                if link.clicked() {
                    guide = Some(s.type_id);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    terrane_ui_kit::theme::controls::key_cap(ui, "F1");
                });
            });
        });
    guide
}

/// The help card of a highlighted preset: name, "Preset", help text and the nodes it adds.
fn preset_card(ui: &mut Ui, t: &Tokens, reg: &Registry, p: &NodePreset) {
    Frame::new()
        .fill(t.card)
        .stroke(Stroke::new(metrics::BORDER, t.separator))
        .corner_radius(CornerRadius::same(metrics::RADIUS_SURFACE))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(92.0);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(
                    egui::vec2(metrics::CATEGORY_SQUARE, metrics::CATEGORY_SQUARE),
                    egui::Sense::hover(),
                );
                ui.painter()
                    .rect_filled(r, CornerRadius::same(2), square_color(t, p.category));
                ui.label(TextRole::Label.rich(p.label).color(t.text));
                ui.label(TextRole::Caption.rich("Preset").color(t.text_secondary));
            });
            ui.add(egui::Label::new(TextRole::Caption.rich(p.help).color(t.text)).wrap());
            note(ui, &preset_line(reg, p));
        });
}

/// "Adds: Rock Layers, Rock Joints".
pub fn preset_line(reg: &Registry, p: &NodePreset) -> String {
    let names: Vec<&str> = p
        .nodes
        .iter()
        .map(|id| reg.spec(id).map_or(*id, |s| s.label))
        .collect();
    format!("Adds: {}", names.join(", "))
}

/// "In: Height · Out: Height, Density".
pub fn ports_line(s: &NodeSpec) -> String {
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
        assert_eq!(n.probe()["filter"], "all");
        assert_eq!(row_trailing("erosion.hydraulic", false), "erosion");
        assert_eq!(row_trailing("erosion.hydraulic", true), IN_GRAPH);
        let labels: Vec<&str> = Filter::ALL.iter().map(|f| f.label()).collect();
        assert_eq!(labels, ["All", "Favourites", "Recent"]);
        assert_eq!(n.id(), "nodes");
        assert_eq!(n.title(), "Nodes");
    }
}
