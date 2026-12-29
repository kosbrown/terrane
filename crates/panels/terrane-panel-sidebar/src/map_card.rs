//! What a map lesson says about the nodes of its graph (plan 5.5; the data and the edits come
//! from `terrane_app_core::guide::maps`):
//!
//! - in the lesson card, two closed parts: **Nodes in this graph** with the part of each node,
//!   and **Not in this graph** with the nodes that the map does not need. "Try without it" takes
//!   a node out of the map and "Use it again" brings it back; "Replace with" puts another node in
//!   its place. Each click is one undo step. The name of a node selects it in the graph;
//! - above the cards of the graph, the word Optional or Other choice ([`captions`]);
//! - in the Node guide, the block **In map types** ([`in_map_types`]).
//!
//! The parts are there only while the open document is the graph of the lesson.

use std::collections::BTreeMap;

use egui::{Response, Ui};
use terrane_app_core::action::Action;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_app_core::guide::maps::{Choice, ChoiceUse, MapGraph, MapNode, MapType, Maps};
use terrane_app_core::state::AppState;
use terrane_core::graph::{GraphPatch, NodeId};
use terrane_core::params::ParamKind;
use terrane_core::registry::Registry;
use terrane_panel_graph::replace::{Replacement, plan_replace};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::{Button, ButtonKind, section_header};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::metrics;
use terrane_ui_kit::widgets::disclosure::Disclosure;

use crate::tutorial_card::PANE;

/// Heading of the nodes that the map does not need.
pub const NOT_IN_GRAPH: &str = "Not in this graph";
/// The buttons of an optional node.
pub const TRY_WITHOUT: &str = "Try without it";
pub const USE_AGAIN: &str = "Use it again";
/// The block of the Node guide.
pub const IN_MAP_TYPES: &str = "In map types";
/// A row is at least this high (Human Interface Guidelines: 44 pt).
pub const ROW_HEIGHT: f32 = 44.0;
/// Space between two rows.
const ROW_GAP: f32 = 8.0;
/// The parts have at least this height, also in a low window.
const MIN_HEIGHT: f32 = 120.0;

/// Heading of the nodes of the map.
pub fn nodes_title(n: usize) -> String {
    format!("Nodes in this graph ({n})")
}

/// The map of the lesson and the open document as its graph; `None` for another lesson, or when
/// the document is not the graph of this map.
fn open_map<'a>(app: &'a AppState, lesson: &str) -> Option<MapGraph<'a>> {
    let map = Maps::builtin().of_lesson(lesson)?;
    let project = &app.doc.project;
    MapGraph::open(map, &project.graph, &project.settings)
}

/// The words above the cards of the graph while the lesson `lesson` runs.
pub fn captions(app: &AppState, lesson: Option<&str>) -> BTreeMap<NodeId, &'static str> {
    let Some(g) = lesson.and_then(|l| open_map(app, l)) else {
        return BTreeMap::new();
    };
    let nodes = g.map.nodes.iter();
    nodes
        .filter_map(|n| Some((g.node(&n.key)?, n.caption()?)))
        .collect()
}

/// The replacement of a node by the node of `choice`: only when it keeps every wire and needs
/// no file. `None` too when the node has that type already.
pub fn replacement(
    app: &AppState,
    reg: &Registry,
    id: NodeId,
    choice: &Choice,
) -> Option<Replacement> {
    let ChoiceUse::Node { type_id } = &choice.what else {
        return None;
    };
    let needs_file = |k: &ParamKind| matches!(k, ParamKind::FilePath { .. });
    if reg
        .spec(type_id)?
        .params
        .iter()
        .any(|p| needs_file(&p.kind))
    {
        return None;
    }
    let plan = plan_replace(&app.doc.project.graph, reg, id, type_id).ok()?;
    (plan.dropped == 0).then_some(plan)
}

/// What a click asks for.
enum Ask {
    Select(NodeId),
    Apply(Transaction),
}

/// The two parts of the lesson card.
#[derive(Debug, Default)]
pub struct MapParts {
    /// The height that the parts had in the last frame.
    height: f32,
}

impl MapParts {
    /// Draw the parts for the lesson `lesson`. `room` is the height that the card can have, and
    /// `card` the height that it had. Returns whether a control of the parts has the focus.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        app: &mut AppState,
        lesson: &str,
        room: f32,
        card: f32,
    ) -> bool {
        let Some(g) = open_map(app, lesson) else {
            self.height = 0.0;
            return false;
        };
        let mut rows = Rows {
            app,
            g: &g,
            focus: false,
            ask: None,
        };
        let max = (room - (card - self.height)).max(MIN_HEIGHT);
        let shown = egui::ScrollArea::vertical()
            .id_salt(("map-parts", lesson))
            .max_height(max)
            .show(ui, |ui| {
                rows.part(ui, &nodes_title(g.map.nodes.len()), Rows::nodes);
                rows.part(ui, NOT_IN_GRAPH, Rows::left_out);
            });
        self.height = shown.inner_rect.height();
        let (focus, ask) = (rows.focus, rows.ask);
        match ask {
            Some(Ask::Select(id)) => {
                app.queue(Action::Select(vec![id]));
                app.ui.graph_reveal = Some(id);
            }
            Some(Ask::Apply(tx)) => {
                app.history.seal();
                app.queue(Action::Apply(tx));
            }
            None => {}
        }
        focus
    }
}

/// The rows of the parts, and what the user did with them.
struct Rows<'a> {
    app: &'a AppState,
    g: &'a MapGraph<'a>,
    focus: bool,
    ask: Option<Ask>,
}

impl<'a> Rows<'a> {
    fn part(&mut self, ui: &mut Ui, title: &str, body: impl FnOnce(&mut Self, &mut Ui)) {
        let map = &self.g.map.id;
        let r = Disclosure::new(title)
            .id_salt(("map-part", title, map))
            .default_open(false)
            .show(ui, |ui| body(self, ui));
        self.note_focus(&r.header);
        if r.header.clicked() && r.open {
            // the nodes of the part are below its header, often out of sight
            r.header.scroll_to_me(Some(egui::Align::TOP));
        }
    }

    fn nodes(&mut self, ui: &mut Ui) {
        let map: &MapType = self.g.map;
        for frame in &map.frames {
            section_header(ui, &frame.title);
            for key in &frame.nodes {
                if let Some(n) = map.nodes.iter().find(|n| &n.key == key) {
                    ui.push_id(key, |ui| self.node(ui, n));
                }
            }
        }
    }

    /// One node: its name, its part in the map, the reason, and its buttons.
    fn node(&mut self, ui: &mut Ui, n: &MapNode) {
        let id = self.g.node(&n.key);
        row(ui, |ui| {
            let name = ui.horizontal(|ui| {
                let name = self.name(ui, id, &n.type_id, self.place(n));
                let right = egui::Layout::right_to_left(egui::Align::Center);
                ui.with_layout(right, |ui| caption(ui, n.role.word()));
                name
            });
            caption(ui, &n.why);
            for c in &n.choices {
                // the button goes away when it did its work: the keyboard goes on at the name
                if self.choice(ui, id, c)
                    && let Some(name) = name.inner
                {
                    ui.memory_mut(|m| m.request_focus(name));
                }
            }
            // nothing to change: the node has no switch, or the user deleted a part of the graph
            let Some(ops) = self.g.toggle(n) else {
                return;
            };
            let word = if self.g.is_out(n) {
                USE_AGAIN
            } else {
                TRY_WITHOUT
            };
            if self.button(ui, word, &n.type_id, self.place(n)).clicked() {
                let tx = Transaction::new(word).with(Edit::Graph(GraphPatch { ops }));
                self.ask = Some(Ask::Apply(tx));
            }
        });
    }

    /// Another way to do the work of the node `id`. True when the user put it in the graph.
    fn choice(&mut self, ui: &mut Ui, id: Option<NodeId>, c: &Choice) -> bool {
        // the node of the choice: a new type, or the node of the graph with the setting
        let (type_id, node) = match &c.what {
            ChoiceUse::Node { type_id } => (type_id.clone(), None),
            ChoiceUse::Setting { key, .. } | ChoiceUse::Output { key, .. } => {
                let nodes = &self.app.doc.project.graph.nodes;
                let id = self.g.node(key);
                let Some(node) = id.and_then(|id| nodes.get(&id)) else {
                    return false;
                };
                (node.type_id.clone(), id)
            }
        };
        ui.horizontal(|ui| {
            caption(ui, "Other choice:");
            if node.is_some() {
                self.name(ui, node, &type_id, None);
            } else {
                caption(ui, &self.label(&type_id));
            }
        });
        caption(ui, &c.text);
        let Some(id) = id else { return false };
        let reg = self.app.registry().clone();
        let Some(plan) = replacement(self.app, &reg, id, c) else {
            return false;
        };
        let word = format!("Replace with {}", plan.to);
        let clicked = self.button(ui, &word, &type_id, None).clicked();
        if clicked {
            self.ask = Some(Ask::Apply(plan.plan.into_tx()));
        }
        clicked
    }

    fn left_out(&mut self, ui: &mut Ui) {
        for l in &self.g.map.left_out {
            row(ui, |ui| {
                let t = tokens(ui.ctx());
                let label = self.label(&l.type_id);
                ui.label(TextRole::Label.rich(&label).color(t.text));
                caption(ui, &l.why);
            });
        }
    }

    /// The title of the frame of a node, when another frame has a node of the same type: a screen
    /// reader says it, because the two rows have the same name.
    fn place(&self, n: &MapNode) -> Option<&'a str> {
        let map: &'a MapType = self.g.map;
        let mut frames = map.frames.iter().filter(|f| {
            let same = |k: &String| {
                map.nodes
                    .iter()
                    .any(|o| &o.key == k && o.type_id == n.type_id)
            };
            f.nodes.iter().any(same)
        });
        let two = frames.clone().count() > 1;
        frames
            .find(|f| f.nodes.contains(&n.key))
            .filter(|_| two)
            .map(|f| f.title.as_str())
    }

    fn label(&self, type_id: &str) -> String {
        let spec = self.app.registry().spec(type_id);
        spec.map_or(type_id, |s| s.label).to_string()
    }

    /// The name of a node: a button that selects it, or plain text when the graph has it no
    /// more. Returns the id of the button.
    fn name(
        &mut self,
        ui: &mut Ui,
        id: Option<NodeId>,
        type_id: &str,
        place: Option<&str>,
    ) -> Option<egui::Id> {
        let Some(id) = id else {
            caption(ui, &self.label(type_id));
            return None;
        };
        // the user can have replaced the node
        let node = self.app.doc.project.graph.nodes.get(&id);
        let label = self.label(node.map_or(type_id, |n| &n.type_id));
        let r = ui.add(Button::new(&label).kind(ButtonKind::Plain).dense(true));
        if let Some(place) = place {
            let name = format!("{label}, {place}");
            ui.ctx().accesskit_node_builder(r.id, |b| b.set_label(name));
        }
        self.note_focus(&r);
        if r.clicked() {
            self.ask = Some(Ask::Select(id));
        }
        Some(r.id)
    }

    /// A button of a row. A screen reader says the node too: many rows have the same button.
    fn button(&mut self, ui: &mut Ui, word: &str, type_id: &str, place: Option<&str>) -> Response {
        let r = ui.add(Button::new(word).dense(true));
        let label = self.label(type_id);
        let name = format!("{label}: {word}");
        let spoken = place.map_or(name.clone(), |p| format!("{label}, {p}: {word}"));
        ui.ctx()
            .accesskit_node_builder(r.id, |b| b.set_label(spoken));
        if r.interact_rect.is_positive() {
            let entry = HitEntry {
                rect: r.interact_rect,
                ..HitEntry::from_response(&name, HitRole::Button, &r)
            };
            HitRegistry::register(ui.ctx(), entry.with_pane(PANE));
        }
        self.note_focus(&r);
        r
    }

    fn note_focus(&mut self, r: &Response) {
        self.focus |= r.has_focus();
        if r.gained_focus() {
            r.scroll_to_me(None);
        }
    }
}

/// A row of a part, at least [`ROW_HEIGHT`] high.
fn row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.set_min_height(ROW_HEIGHT);
        ui.spacing_mut().item_spacing.y = 2.0;
        add(ui);
    });
    ui.add_space(ROW_GAP);
}

fn caption(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap());
}

/// The block of the Node guide: what each type of map says about the node. Nothing for a node
/// that no map names.
pub fn in_map_types(ui: &mut Ui, type_id: &str) {
    let about = Maps::builtin().about(type_id);
    if about.is_empty() {
        return;
    }
    let t = tokens(ui.ctx());
    ui.add_space(metrics::GRID);
    section_header(ui, IN_MAP_TYPES);
    for (map, says) in about {
        let head = format!("{}: {}", map.label, says.word());
        let r = ui.label(TextRole::Label.rich(&head).color(t.text));
        HitRegistry::register(ui.ctx(), HitEntry::from_response(&head, HitRole::Label, &r));
        caption(ui, says.why());
    }
}

#[cfg(test)]
mod tests;
