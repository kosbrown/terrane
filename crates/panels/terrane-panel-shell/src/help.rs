//! The Help menu's windows (plan 4): the **Node guide** (Help > Node guide, F1 on a selected
//! node, and the links "Open in Node Guide" of the inspector and the Nodes tab) and **About
//! Terrane** (version, **Check for updates**, and the licences of the bundled fonts and icons). Help > Keyboard shortcuts
//! opens Settings on its Shortcuts page.
//!
//! The Node guide (Guide 2, design `docs/dev/guide2/design.md` part D) has a searchable list of
//! every registered node under the function groups of the Nodes tab, with the same search, search
//! words and Filter button, and one page per node: what it does, the nodes it usually
//! comes after and goes before, the tips of its docs page, its inputs and outputs with their
//! kinds, its main settings, and a button that opens its example project. The page content comes
//! from `terrane_app_core::guide::pages`; this module only draws it.

use egui::{Context, Ui};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::guide::catalog::Catalog;
use terrane_app_core::guide::chains::Chains;
use terrane_app_core::guide::find::{self, Finder, Scene};
use terrane_app_core::guide::pages::{self, ChainStep, GuidePage, NodeDocs, PortLine, SettingLine};
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_core::spec::NodeSpec;
use terrane_panel_graph::canvas::paint_port;
use terrane_panel_graph::model::{kind_color, shape};
use terrane_panel_sidebar::library_filter::{FilterBar, FilterView};
use terrane_panel_sidebar::map_card::in_map_types;
use terrane_panel_sidebar::statusbar::SettingsPage;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{Button, focus_ring, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::disclosure::Disclosure;
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::search_field::SearchField;

use crate::frame::DialogWindow;

/// Panel id that receives the Help actions (`dispatch::owner_panel`).
pub const PANEL_ID: PanelId = PanelId("help");
/// Title of the Node guide window. Its pane name stays `node_reference`.
pub const REFERENCE_TITLE: &str = "Node guide";
/// Title of the About window.
pub const ABOUT_TITLE: &str = "About Terrane";
/// Button of the About window; the same words and action as the item of the Help menu.
pub const CHECK_UPDATES: &str = "Check for updates";
/// HitRegistry label of the Node guide's search field.
pub const SEARCH_LABEL: &str = "Find in the node guide";
/// Label of the button that opens the example project of the shown node.
pub const OPEN_EXAMPLE: &str = "Open example";
/// Disclosure of the settings that are not main settings.
pub const ALL_SETTINGS: &str = "All settings";
/// The line of a node that is in no common chain.
pub const NO_CHAIN: &str = "No common chain.";

/// Width of the node list in points.
const LIST_WIDTH: f32 = 200.0;
/// Content width of the Node guide window in points.
const REFERENCE_WIDTH: f32 = 720.0;
/// Largest content height of the windows in points.
const MAX_HEIGHT: f32 = 560.0;
/// Height of the node list and of the node page in points (each scrolls on its own).
const COLUMN_HEIGHT: f32 = 496.0;
/// Left padding of a list row's text in points.
const ROW_PADDING: f32 = 8.0;
/// Radius of a port marker on a page, in points.
const MARKER_RADIUS: f32 = 5.0;
/// Width of the marker column of a port row, in points.
const MARKER_WIDTH: f32 = 16.0;
/// Space between the blocks of a page, in points (8 pt grid).
const GAP: f32 = 8.0;
/// Content width of the About window in points.
const ABOUT_WIDTH: f32 = 420.0;

/// Licences of what the app bundles (plan 4 "Theme": fonts bundled with licences).
const BUNDLED: [(&str, &str); 3] = [
    ("Inter (interface text)", "SIL Open Font License 1.1"),
    (
        "JetBrains Mono (values and key caps)",
        "SIL Open Font License 1.1",
    ),
    ("Lucide icons", "ISC License"),
];

/// The Help windows.
#[derive(Default)]
pub struct HelpPanel {
    reference_open: bool,
    about_open: bool,
    query: String,
    /// The filters with their button and chips.
    bar: FilterBar,
    /// The nodes that match the filters, last frame.
    matches: usize,
    /// The search field had the focus last frame.
    search_focused: bool,
    /// The node type shown in the guide.
    current: Option<String>,
    /// The node type whose list row was last scrolled into view.
    revealed: Option<String>,
}

impl HelpPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open the Node guide, on `type_id` when given. The search is cleared then, so that the list
    /// has the row of the node. The filters are cleared only when they leave this node out.
    pub fn open_reference(&mut self, type_id: Option<String>, app: &AppState) {
        self.reference_open = true;
        if let Some(id) = type_id {
            self.show_node(id, app);
        }
    }

    fn show_node(&mut self, type_id: String, app: &AppState) {
        self.query.clear();
        let scene = scene_of(app);
        let finder = Finder::new(scene, self.bar.filter.clone(), "", None);
        let listed = app.registry().spec(&type_id).map(|s| finder.matches(s));
        if listed == Some(false) {
            self.bar.filter = find::NodeFilter::default();
        }
        self.current = Some(type_id);
    }

    fn take_actions(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(PANEL_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            match f.action {
                Action::NodeReference(type_id) => self.open_reference(type_id, cx.app),
                Action::NodeHelp => {
                    let selected = selected_type(cx);
                    self.open_reference(selected, cx.app);
                }
                Action::About => self.about_open = true,
                Action::Shortcuts => {
                    cx.ext.insert(SettingsPage(Some("shortcuts".into())));
                    cx.app.queue(Action::Settings);
                }
                _ => {}
            }
        }
    }

    /// The Node guide window; returns an action that a page asked for (Open example).
    fn reference_window(&mut self, ctx: &Context, app: &AppState) -> Option<Action> {
        let window = DialogWindow {
            title: REFERENCE_TITLE,
            pane: "node_reference",
            width: REFERENCE_WIDTH,
            max_height: MAX_HEIGHT,
        };
        let mut ask = None;
        let r = window.show(ctx, |ui| ask = self.reference_body(ui, app));
        if r.closed {
            self.reference_open = false;
            self.bar.close();
        }
        match ask? {
            PageAsk::Open(type_id) => {
                self.show_node(type_id, app);
                None
            }
            PageAsk::Example(path) => Some(Action::Open(path)),
        }
    }

    fn reference_body(&mut self, ui: &mut Ui, app: &AppState) -> Option<PageAsk> {
        let reg = app.registry();
        let catalog = Catalog::builtin();
        // before the window reads Escape: the popover closes first
        self.bar.take_keys(ui);
        if self.search_focused && self.query.is_empty() {
            self.bar.backspace(ui);
        }
        let scene = scene_of(app);
        let selected = scene.selected_name();
        let typed = find::parse(catalog, reg, &self.query);
        let active = self.bar.active(&typed);
        let filtered = !active.is_off();
        let ready = self.bar.ready_types(&scene, active.ready).cloned();
        let finder = Finder::new(scene, active, &typed.text, ready.as_ref());
        let all: Vec<&'static NodeSpec> = reg.iter().map(|n| n.spec()).collect();
        self.matches = all.iter().filter(|s| finder.matches(s)).count();

        let top = ui.cursor().top();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            let r = ui.add(
                SearchField::new(&mut self.query, "Find a node")
                    .label(SEARCH_LABEL)
                    .width(LIST_WIDTH),
            );
            // a single-line field gives the focus up on Enter
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            self.bar.take_words(catalog, reg, &mut self.query, enter);
            if enter {
                r.request_focus();
            }
            self.search_focused = r.has_focus() || enter;
            let view = FilterView {
                catalog,
                finder: &finder,
                specs: &all,
                selected,
            };
            self.bar.button(ui, &view);
        });
        if let Some(text) = self.bar.hint(&typed) {
            caption_text(ui, text);
        }
        self.bar.chips(ui, catalog, selected);

        let groups = list_groups(&finder, &all, &typed.text);
        let Some(first) = groups.first().and_then(|(_, specs)| specs.first()) else {
            if filtered {
                if self.bar.no_match(ui) {
                    self.query.clear();
                }
            } else {
                EmptyState::new(
                    Icon::Search,
                    "No matching nodes",
                    "Try another word, or clear the search.",
                )
                .show(ui);
            }
            return None;
        };
        let shown = self
            .current
            .as_deref()
            .and_then(|id| reg.spec(id))
            .unwrap_or(first);
        let page = pages::page(shown, reg, Chains::builtin(), NodeDocs::builtin());
        let reveal = self.revealed.as_deref() != Some(shown.type_id);
        // the chips take their height from the columns: the window keeps its size
        let used = ui.cursor().top() - top;
        let height = COLUMN_HEIGHT.min(MAX_HEIGHT - used - GAP).max(120.0);
        let mut ask = None;
        ui.horizontal_top(|ui| {
            column(ui, "terrane-reference-list", LIST_WIDTH, height, |ui| {
                if node_list(ui, &groups, shown.type_id, reveal, &mut self.current) {
                    self.revealed = Some(shown.type_id.to_string());
                }
            });
            ui.separator();
            let rest = ui.available_width();
            // one scroll position per page: a new page starts at its top
            let page_id = ("terrane-reference-page", shown.type_id);
            column(ui, page_id, rest, height, |ui| ask = node_page(ui, &page));
        });
        ask
    }

    /// The About window; true when its Check for updates button was pressed.
    fn about_window(&mut self, ctx: &Context) -> bool {
        let window = DialogWindow {
            title: ABOUT_TITLE,
            pane: "about",
            width: ABOUT_WIDTH,
            max_height: MAX_HEIGHT,
        };
        let mut check = false;
        let r = window.show(ctx, |ui| check = about_body(ui));
        if r.closed {
            self.about_open = false;
        }
        check
    }
}

impl Panel for HelpPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }
    fn title(&self) -> &str {
        "Help"
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    /// Drawn from [`Panel::tick`]: the windows float over every slot.
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &Context, cx: &mut AppCtx<'_>) {
        self.take_actions(cx);
        if self.reference_open
            && let Some(a) = self.reference_window(ctx, cx.app)
        {
            cx.app.queue(a);
        }
        if self.about_open && self.about_window(ctx) {
            cx.app.queue(Action::CheckUpdates);
        }
        let example = self
            .current
            .as_deref()
            .is_some_and(|id| pages::example_path(id).is_some());
        let scene = scene_of(cx.app);
        let filters = self
            .bar
            .probe(Catalog::builtin(), scene.selected_name(), self.matches);
        cx.ext.get_or_default::<ScriptProbes>().set(
            "help",
            json!({
                "reference": self.reference_open,
                "about": self.about_open,
                "node": self.current,
                "query": self.query,
                "filters": filters,
                "example": example,
            }),
        );
    }
}

/// What a click on a page asked for.
#[derive(Clone, Debug, PartialEq)]
enum PageAsk {
    /// Show the page of this node type (a chain link).
    Open(String),
    /// Open this example project.
    Example(std::path::PathBuf),
}

/// A column of `width` and `height` that scrolls on its own.
fn column(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    height: f32,
    body: impl FnOnce(&mut Ui),
) {
    ui.vertical(|ui| {
        ui.set_width(width);
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, body);
    });
}

/// The type of the selected node, if one is selected.
fn selected_type(cx: &AppCtx<'_>) -> Option<String> {
    let id = cx.app.selection.primary()?;
    cx.app
        .doc
        .project
        .graph
        .nodes
        .get(&id)
        .map(|n| n.type_id.clone())
}

/// The graph of the document with its selected node.
fn scene_of(app: &AppState) -> Scene<'_> {
    let graph = &app.doc.project.graph;
    Scene::new(app.registry(), graph, app.selection.primary())
}

/// The found nodes with their headings, the same as in the Nodes tab: the function groups, or
/// one list with the best node first when the user typed a text.
fn list_groups(
    finder: &Finder<'_>,
    all: &[&'static NodeSpec],
    text: &str,
) -> Vec<(String, Vec<&'static NodeSpec>)> {
    if text.is_empty() {
        let groups = finder.groups(all).into_iter();
        return groups.map(|g| (g.title, g.specs)).collect();
    }
    let found = finder.search(all.iter().copied());
    if found.is_empty() {
        return Vec::new();
    }
    vec![(format!("{} results", found.len()), found)]
}

/// The list of nodes, grouped as in the Nodes tab; a click shows the node. With `reveal`, the row of the
/// shown node is scrolled into view (the guide opened on a node, or a chain link was followed).
/// Returns true when the row of the shown node is in view, so the scrolling can stop: a
/// window's first frame only measures its size and does not scroll.
fn node_list(
    ui: &mut Ui,
    groups: &[(String, Vec<&'static NodeSpec>)],
    shown: &str,
    reveal: bool,
    current: &mut Option<String>,
) -> bool {
    let mut in_view = false;
    for (heading, specs) in groups {
        section_header(ui, heading);
        for s in specs {
            let is_shown = s.type_id == shown;
            let r = list_row(ui, s.label, is_shown);
            if is_shown {
                in_view = ui.clip_rect().contains_rect(r.rect);
                if reveal && !in_view {
                    // a jump, not an animation: the call repeats until the row is in view
                    r.scroll_to_me_animation(
                        Some(egui::Align::Center),
                        egui::style::ScrollAnimation::none(),
                    );
                }
            }
            if r.clicked() {
                *current = Some(s.type_id.to_string());
            }
        }
    }
    in_view
}

/// A left-aligned, full-width list row with hover, selection tint and focus ring.
fn list_row(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let t = tokens(ui.ctx());
    let size = egui::vec2(ui.available_width(), metrics::MIN_TARGET);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, label));
    let radius = egui::CornerRadius::same(metrics::RADIUS_CONTROL);
    if selected {
        ui.painter().rect_filled(rect, radius, t.tint_over(t.panel));
    } else if r.hovered() {
        ui.painter().rect_filled(rect, radius, t.row_hover);
    }
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), TextRole::Body.font(), t.text);
    let at = egui::pos2(
        rect.left() + ROW_PADDING,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(at, galley, t.text);
    focus_ring(ui, rect, &r);
    register_visible(
        ui,
        HitEntry::from_response(label, HitRole::Row, &r).with_selected(selected),
        &r,
    );
    r
}

/// Register the part of a row that its scroll column shows, so that scripts and tests click
/// only what is on the screen. A row that is scrolled out of view, or that shows only a strip at
/// the edge of the column, is not registered.
fn register_visible(ui: &Ui, entry: HitEntry, r: &egui::Response) {
    if r.interact_rect.is_positive() && r.interact_rect.height() >= metrics::MIN_TARGET - 0.5 {
        HitRegistry::register(
            ui.ctx(),
            HitEntry {
                rect: r.interact_rect,
                ..entry
            },
        );
    }
}

/// The guide page of one node; returns what a click asked for. The chain and the tips come
/// before the ports and the settings: how to connect the node is what most readers look for.
fn node_page(ui: &mut Ui, p: &GuidePage) -> Option<PageAsk> {
    let t = tokens(ui.ctx());
    let mut ask = None;
    ui.label(TextRole::Title.rich(p.label).color(t.text));
    ui.label(
        TextRole::Caption
            .rich(&format!(
                "{} \u{b7} {}",
                Catalog::builtin().group_label(p.type_id),
                p.type_id
            ))
            .color(t.text_secondary),
    );
    if let Some(path) = pages::example_path(p.type_id) {
        ui.add_space(GAP);
        let r = ui
            .add(Button::new(OPEN_EXAMPLE).icon(Icon::FolderOpen))
            .on_hover_text("Open a small project that uses this node.");
        if r.clicked() {
            ask = Some(PageAsk::Example(path));
        }
        if let Some(caption) = &p.example {
            caption_text(ui, caption);
        }
    }
    block(ui, "What it does");
    body(ui, p.what);
    block(ui, "In a chain");
    if p.after.is_empty() && p.before.is_empty() {
        caption_text(ui, NO_CHAIN);
    }
    for (title, steps) in [("Comes after:", &p.after), ("Goes before:", &p.before)] {
        if steps.is_empty() {
            continue;
        }
        ui.label(TextRole::Label.rich(title).color(t.text));
        for step in steps {
            if chain_row(ui, step).clicked() {
                ask = Some(PageAsk::Open(step.type_id.clone()));
            }
        }
    }
    in_map_types(ui, p.type_id);
    if !p.tips.is_empty() {
        block(ui, "Tips");
        for tip in &p.tips {
            body(ui, &format!("\u{2022} {tip}"));
        }
    }
    if !p.inputs.is_empty() {
        block(ui, "Inputs");
        for port in &p.inputs {
            port_row(ui, port, true);
        }
    }
    if !p.outputs.is_empty() {
        block(ui, "Outputs");
        for port in &p.outputs {
            port_row(ui, port, false);
        }
    }
    if !p.main_settings.is_empty() {
        block(ui, "Main settings");
        settings(ui, &p.main_settings);
    }
    if !p.more_settings.is_empty() {
        ui.add_space(GAP);
        Disclosure::new(ALL_SETTINGS)
            .id_salt(("node-guide-settings", p.type_id))
            .default_open(false)
            .show(ui, |ui| settings(ui, &p.more_settings));
    }
    ask
}

/// A section header with the page gap above it.
fn block(ui: &mut Ui, title: &str) {
    ui.add_space(GAP);
    section_header(ui, title);
}

/// One port: its marker (the shape and colour of the graph), label and summary, then the
/// sentence of its kind.
fn port_row(ui: &mut Ui, port: &PortLine, input: bool) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(MARKER_WIDTH, MARKER_WIDTH), egui::Sense::hover());
        paint_port(
            ui.painter(),
            rect.center(),
            MARKER_RADIUS,
            kind_color(&t, port.kind),
            shape(port.kind),
            true,
            t.card,
        );
        ui.label(TextRole::Label.rich(port.label).color(t.text));
        ui.label(
            TextRole::Caption
                .rich(&port.summary(input))
                .color(t.text_secondary),
        );
    });
    ui.horizontal(|ui| {
        ui.add_space(MARKER_WIDTH + ui.spacing().item_spacing.x);
        caption_text(ui, &port.detail(input));
    });
}

fn settings(ui: &mut Ui, lines: &[SettingLine]) {
    for s in lines {
        term(ui, s.label, s.help);
    }
}

/// A link to the page of another node in a chain: a full-width row with the node's label and
/// the two ports, and the reason under it.
fn chain_row(ui: &mut Ui, step: &ChainStep) -> egui::Response {
    let t = tokens(ui.ctx());
    let ports = format!("{} to {}", step.from_port, step.to_port);
    let size = egui::vec2(ui.available_width(), metrics::MIN_TARGET);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = format!("{}: {ports}", step.label);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &name));
    let radius = egui::CornerRadius::same(metrics::RADIUS_CONTROL);
    if r.hovered() {
        ui.painter().rect_filled(rect, radius, t.row_hover);
    }
    let label = ui
        .painter()
        .layout_no_wrap(step.label.clone(), TextRole::Label.font(), t.accent);
    let y = rect.center().y - label.size().y * 0.5;
    let left = rect.left() + ROW_PADDING;
    let label_w = label.size().x;
    ui.painter().galley(egui::pos2(left, y), label, t.accent);
    let detail = ui
        .painter()
        .layout_no_wrap(ports, TextRole::Caption.font(), t.text_secondary);
    let dy = rect.center().y - detail.size().y * 0.5;
    ui.painter().galley(
        egui::pos2(left + label_w + GAP, dy),
        detail,
        t.text_secondary,
    );
    focus_ring(ui, rect, &r);
    register_visible(ui, HitEntry::from_response(&name, HitRole::Button, &r), &r);
    ui.horizontal(|ui| {
        ui.add_space(ROW_PADDING);
        caption_text(ui, &step.why);
    });
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A term in body text and its description in secondary text.
fn term(ui: &mut Ui, name: &str, description: &str) {
    let t = tokens(ui.ctx());
    ui.label(TextRole::Label.rich(name).color(t.text));
    if !description.is_empty() {
        caption_text(ui, description);
    }
}

fn caption_text(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap());
}

fn body(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Body.rich(text).color(t.text)).wrap());
}

/// The body of the About window; true when Check for updates was pressed.
fn about_body(ui: &mut Ui) -> bool {
    let t = tokens(ui.ctx());
    ui.label(
        TextRole::Body
            .rich(&format!("Version {}", env!("CARGO_PKG_VERSION")))
            .color(t.text),
    );
    let check = ui.add(Button::new(CHECK_UPDATES)).clicked();
    body(
        ui,
        "Terrane designs terrain with a graph of nodes and builds it as height maps, masks and \
         meshes at any size.",
    );
    section_header(ui, "Bundled");
    for (what, licence) in BUNDLED {
        term(ui, what, licence);
    }
    check
}

#[cfg(test)]
mod tests {
    use terrane_core::registry::Registry;

    use super::*;

    fn app() -> AppState {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        AppState::new(std::sync::Arc::new(reg))
    }

    fn specs(app: &AppState) -> Vec<&'static NodeSpec> {
        app.registry().iter().map(|n| n.spec()).collect()
    }

    #[test]
    fn an_empty_registry_has_no_groups_and_the_licences_are_listed() {
        let app = AppState::new(std::sync::Arc::new(Registry::new()));
        let finder = Finder::of_field(scene_of(&app), "");
        assert!(list_groups(&finder, &specs(&app), "").is_empty());
        assert_eq!(BUNDLED.len(), 3);
    }

    #[test]
    fn open_reference_shows_the_given_type_and_clears_the_search() {
        let app = app();
        let mut h = HelpPanel::new();
        h.query = "rock".into();
        h.open_reference(None, &app);
        assert!(h.reference_open);
        assert_eq!(h.query, "rock");
        h.open_reference(Some("basic.noise".into()), &app);
        assert_eq!(h.current.as_deref(), Some("basic.noise"));
        assert!(h.query.is_empty());
    }

    #[test]
    fn open_reference_keeps_the_filters_that_list_the_node() {
        let app = app();
        let filter = |words: &str| find::parse(Catalog::builtin(), app.registry(), words).filter;
        let mut h = HelpPanel::new();
        h.bar.filter = filter("fn:erosion");
        h.open_reference(Some("erosion.hydraulic_erosion".into()), &app);
        assert_eq!(h.bar.filter, filter("fn:erosion"));
        h.open_reference(Some("basic.noise".into()), &app);
        assert!(h.bar.filter.is_off(), "Noise is not an erosion node");
    }

    #[test]
    fn the_list_uses_the_headings_of_the_nodes_tab() {
        let app = app();
        let all = specs(&app);
        let finder = Finder::of_field(scene_of(&app), "");
        let groups = list_groups(&finder, &all, "");
        let heading_of = |type_id: &str| {
            groups
                .iter()
                .find(|(_, v)| v.iter().any(|s| s.type_id == type_id))
                .map(|(h, _)| h.as_str())
        };
        let nature = Some("Water, weather and life");
        assert_eq!(heading_of("aeolian.wind_sand"), nature);
        assert_eq!(heading_of("ice.ice_flow"), nature);
        assert_eq!(heading_of("landform.landform"), Some("Make ground"));
        let headings: Vec<&str> = groups.iter().map(|(h, _)| h.as_str()).collect();
        assert_eq!(headings[0], "Make ground", "in the order of the Nodes tab");
        assert_eq!(headings.len(), 8, "{headings:?}");
        assert!(!headings.contains(&"aeolian"), "no pack ids: {headings:?}");
        let total: usize = groups.iter().map(|(_, v)| v.len()).sum();
        assert_eq!(total, all.len(), "every node once");
    }

    #[test]
    fn a_typed_text_gives_one_list_in_the_order_of_the_nodes_tab() {
        let app = app();
        let all = specs(&app);
        let finder = Finder::of_field(scene_of(&app), "erosion");
        let groups = list_groups(&finder, &all, "erosion");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, format!("{} results", groups[0].1.len()));
        let found = finder.search(all.iter().copied());
        let ids = |v: &[&NodeSpec]| v.iter().map(|s| s.type_id).collect::<Vec<_>>();
        assert_eq!(ids(&groups[0].1), ids(&found));
    }
}
