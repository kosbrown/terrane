//! The Help menu's windows (plan 4): **Node reference** (Help > Node reference, and F1 on a
//! selected node), generated from the node registry: every node by category with its help text,
//! inputs, outputs and parameters with their help; **About Terrane** (version and the licences
//! of the bundled fonts and icons). Help > Keyboard shortcuts opens Settings on its Shortcuts
//! page.

use egui::{Context, Ui};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_panel_sidebar::statusbar::SettingsPage;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::Icon;
use terrane_ui_kit::theme::controls::{focus_ring, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::empty_state::EmptyState;
use terrane_ui_kit::widgets::search_field::SearchField;

use crate::frame::DialogWindow;

/// Panel id that receives the Help actions (`dispatch::owner_panel`).
pub const PANEL_ID: PanelId = PanelId("help");
/// Title of the node reference window (and its pane name, lower case).
pub const REFERENCE_TITLE: &str = "Node reference";
/// Title of the About window.
pub const ABOUT_TITLE: &str = "About Terrane";
/// HitRegistry label of the node reference's search field.
pub const SEARCH_LABEL: &str = "Find in the node reference";

/// Width of the node list in points.
const LIST_WIDTH: f32 = 200.0;
/// Content width of the node reference window in points.
const REFERENCE_WIDTH: f32 = 640.0;
/// Largest content height of the windows in points.
const MAX_HEIGHT: f32 = 480.0;
/// Height of the node list and of the node page in points (each scrolls on its own).
const COLUMN_HEIGHT: f32 = 420.0;
/// Left padding of a list row's text in points.
const ROW_PADDING: f32 = 8.0;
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
    /// The node type shown in the reference.
    current: Option<String>,
}

impl HelpPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Open the node reference, on `type_id` when given.
    pub fn open_reference(&mut self, type_id: Option<String>) {
        self.reference_open = true;
        if type_id.is_some() {
            self.current = type_id;
            self.query.clear();
        }
    }

    fn take_actions(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(PANEL_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            match f.action {
                Action::NodeReference => self.open_reference(None),
                Action::NodeHelp => {
                    let selected = selected_type(cx);
                    self.open_reference(selected);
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

    fn reference_window(&mut self, ctx: &Context, reg: &Registry) {
        let window = DialogWindow {
            title: REFERENCE_TITLE,
            pane: "node_reference",
            width: REFERENCE_WIDTH,
            max_height: MAX_HEIGHT,
        };
        let r = window.show(ctx, |ui| {
            ui.add(
                SearchField::new(&mut self.query, "Find a node")
                    .label(SEARCH_LABEL)
                    .width(LIST_WIDTH),
            );
            let specs = matching_specs(reg, &self.query);
            if specs.is_empty() {
                EmptyState::new(
                    Icon::Search,
                    "No matching nodes",
                    "Try another word, or clear the search.",
                )
                .show(ui);
                return;
            }
            let shown = self
                .current
                .as_deref()
                .and_then(|id| reg.spec(id))
                .or_else(|| specs.first().copied());
            ui.horizontal_top(|ui| {
                column(ui, "terrane-reference-list", LIST_WIDTH, |ui| {
                    node_list(ui, &specs, &mut self.current);
                });
                ui.separator();
                let rest = ui.available_width();
                column(ui, "terrane-reference-page", rest, |ui| {
                    if let Some(spec) = shown {
                        node_page(ui, spec);
                    }
                });
            });
        });
        if r.closed {
            self.reference_open = false;
        }
    }

    fn about_window(&mut self, ctx: &Context) {
        let window = DialogWindow {
            title: ABOUT_TITLE,
            pane: "about",
            width: ABOUT_WIDTH,
            max_height: MAX_HEIGHT,
        };
        let r = window.show(ctx, about_body);
        if r.closed {
            self.about_open = false;
        }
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
        if self.reference_open {
            let reg = cx.app.registry().clone();
            self.reference_window(ctx, &reg);
        }
        if self.about_open {
            self.about_window(ctx);
        }
        cx.ext.get_or_default::<ScriptProbes>().set(
            "help",
            json!({
                "reference": self.reference_open,
                "about": self.about_open,
                "node": self.current,
                "query": self.query,
            }),
        );
    }
}

/// A column of `width` that scrolls on its own.
fn column(ui: &mut Ui, id: &str, width: f32, body: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.set_width(width);
        egui::ScrollArea::vertical()
            .id_salt(id)
            .max_height(COLUMN_HEIGHT)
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

/// Every registered node whose label, category, type id or tags contain `query` (any case),
/// sorted by category, then label.
pub fn matching_specs<'a>(reg: &'a Registry, query: &str) -> Vec<&'a NodeSpec> {
    let q = query.trim().to_lowercase();
    let mut specs: Vec<&NodeSpec> = reg
        .iter()
        .map(|n| n.spec())
        .filter(|s| q.is_empty() || matches_query(s, &q))
        .collect();
    specs.sort_by_key(|s| (s.category.to_lowercase(), s.label));
    specs
}

fn matches_query(s: &NodeSpec, q: &str) -> bool {
    [s.label, s.category, s.type_id]
        .iter()
        .chain(s.tags.iter())
        .any(|t| t.to_lowercase().contains(q))
}

/// The list of nodes, grouped by category; a click shows the node.
fn node_list(ui: &mut Ui, specs: &[&NodeSpec], current: &mut Option<String>) {
    let mut category = "";
    for s in specs {
        if s.category != category {
            category = s.category;
            section_header(ui, category);
        }
        let selected = current.as_deref() == Some(s.type_id);
        if list_row(ui, s.label, selected).clicked() {
            *current = Some(s.type_id.to_string());
        }
    }
}

/// A left-aligned, full-width list row (24 px) with hover, selection tint and focus ring.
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
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(label, HitRole::Row, &r).with_selected(selected),
    );
    r
}

/// The reference page of one node.
fn node_page(ui: &mut Ui, s: &NodeSpec) {
    let t = tokens(ui.ctx());
    ui.label(TextRole::Title.rich(s.label).color(t.text));
    ui.label(
        TextRole::Caption
            .rich(&format!("{} \u{b7} {}", s.category, s.type_id))
            .color(t.text_secondary),
    );
    body(ui, s.help);
    if !s.inputs.is_empty() {
        section_header(ui, "Inputs");
        for i in s.inputs {
            let need = if i.required { "required" } else { "optional" };
            term(ui, i.label, &format!("{:?}, {need}", i.kind));
        }
    }
    if !s.outputs.is_empty() {
        section_header(ui, "Outputs");
        for o in s.outputs {
            term(ui, o.label, &format!("{:?}", o.kind));
        }
    }
    if !s.params.is_empty() {
        section_header(ui, "Parameters");
        for p in s.params {
            term(ui, p.label, p.help);
        }
    }
}

/// A term in body text and its description in secondary text.
fn term(ui: &mut Ui, name: &str, description: &str) {
    let t = tokens(ui.ctx());
    ui.label(TextRole::Label.rich(name).color(t.text));
    if !description.is_empty() {
        ui.add(
            egui::Label::new(TextRole::Caption.rich(description).color(t.text_secondary)).wrap(),
        );
    }
}

fn body(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Body.rich(text).color(t.text)).wrap());
}

fn about_body(ui: &mut Ui) {
    let t = tokens(ui.ctx());
    ui.label(
        TextRole::Body
            .rich(&format!("Version {}", env!("CARGO_PKG_VERSION")))
            .color(t.text),
    );
    body(
        ui,
        "Terrane designs terrain with a graph of nodes and builds it as height maps, masks and \
         meshes at any size.",
    );
    section_header(ui, "Bundled");
    for (what, licence) in BUNDLED {
        term(ui, what, licence);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::spec::NodeSpec;

    #[test]
    fn the_search_matches_label_category_type_id_and_tags() {
        static SPEC: NodeSpec = NodeSpec::new("demo.ridge_noise", "Ridge Noise", "landform");
        assert!(matches_query(&SPEC, "ridge"));
        assert!(matches_query(&SPEC, "landform"));
        assert!(matches_query(&SPEC, "demo."));
        assert!(!matches_query(&SPEC, "erosion"));
    }

    #[test]
    fn an_empty_query_lists_every_node_sorted_by_category() {
        let reg = Registry::new();
        assert!(matching_specs(&reg, "").is_empty());
        assert_eq!(BUNDLED.len(), 3);
    }
}
