//! The line "Missing: Color, Water Depth." under the selected card, its button that adds and
//! connects the missing nodes, the outlines of these nodes while the pointer is on the button,
//! and the message when there is no place for the line.
//!
//! The rules are in [`terrane_app_core::wiring`] ([`Wiring::missing_plan`]). The button queues
//! `graph.add_missing`, so the command and the button do the same. The line belongs to Settings >
//! Appearance > Add missing nodes, not to the graph hints: with the hints off it still shows.

use std::cell::OnceCell;
use std::rc::Rc;

use egui::{Align2, CornerRadius, Rect, Stroke, StrokeKind, Ui, vec2};
use terrane_app_core::action::{Action, Tool};
use terrane_app_core::file_browser::FileBrowser;
use terrane_app_core::layout::Maximized;
use terrane_app_core::new_node_previews;
use terrane_app_core::panel::{AppCtx, ToastEvents};
use terrane_app_core::state::AppState;
use terrane_app_core::state::prefs::MissingNodes;
use terrane_app_core::wiring::{self, Group, GroupKind, MissingPlan, Wiring};
use terrane_core::graph::{Edge, GraphDoc, NodeId};
use terrane_core::params::{ParamKind, ParamValue};
use terrane_core::registry::Registry;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::toast::{DEFAULT_SECONDS, ToastEvent};

use super::GraphPanel;
use super::suggest::{Ghost, Shown, ghosts_of};
use crate::card_preview::PreviewMode;
use crate::model::{self, Geometry};
use crate::suggest_area::{Line, LineAct, LineButton};

/// The file browser tag of "Choose file..." under a card.
const FILE_TAG: &str = "graph.missing_file";
/// Shown after the missing inputs when no node of the program can supply one.
const NO_SOURCE: &str = "No node can supply this input. Connect it yourself.";

/// What a node still needs, and how to give it.
pub(super) struct Missing {
    pub(super) line: Line,
    /// An input is open, not only a setting.
    wires: bool,
    plan: MissingPlan,
    /// The suggestions of the node with the choice for each unclear input in place of the other
    /// sources. `None`: the user has nothing to choose.
    pub(super) shown: Option<Rc<Shown>>,
    preview: OnceCell<Preview>,
}

/// The new cards and wires while the pointer is on the button: outline and dots only.
pub(super) struct Preview {
    /// The graph with the plan in it, and the previews that the new cards will have.
    after: GraphDoc,
    modes: crate::card_preview::PreviewModes,
    cards: Vec<([f32; 4], &'static str)>,
    pub(super) ghosts: Vec<Ghost>,
}

/// What a [`Missing`] was made for. The values of the settings are not in the check of the other
/// suggestions, but what is missing can depend on them: Write of an Output, the file of an Import.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct MissingKey {
    node: NodeId,
    needs: Vec<&'static str>,
    content: Option<String>,
    /// The hints were on: their suggestions are in [`Missing::shown`].
    hints: bool,
}

/// The button that gives what only the user has: its label and what it does.
fn content_button(kind: &ParamKind, param: &str) -> Option<LineButton> {
    let (label, act) = match kind {
        ParamKind::FilePath { .. } => ("Choose file...", LineAct::ChooseFile(param.to_string())),
        ParamKind::Paths { .. } => ("Edit in viewport", LineAct::Tool(Tool::Path)),
        ParamKind::Paint { .. } => ("Edit in viewport", LineAct::Tool(Tool::Paint)),
        _ => return None,
    };
    Some(LineButton {
        label: label.into(),
        tip: None,
        chosen: None,
        act,
    })
}

/// The button for `plan`; `None` when the plan adds and connects nothing.
fn plan_button(
    plan: &MissingPlan,
    node: NodeId,
    reg: &Registry,
    g: &GraphDoc,
) -> Option<LineButton> {
    let new = plan.labels(reg);
    let (label, tip) = match new[..] {
        [] if plan.wires.is_empty() => return None,
        [] => {
            let spec = g.nodes.get(&node).and_then(|n| reg.spec(&n.type_id))?;
            let wires = plan.wires.iter().filter(|e| e.to.node == node);
            let text = |e: &Edge| {
                let from = reg.spec(&g.nodes.get(&e.from.node)?.type_id)?;
                let (out, input) = (from.output(&e.from.port)?, spec.input(&e.to.port)?);
                Some(format!(
                    "Connects {} of {} to {}.",
                    out.label, from.label, input.label
                ))
            };
            let wires: Vec<String> = wires.filter_map(text).collect();
            ("Connect".to_string(), wires.join("\n"))
        }
        [one] => (
            format!("Add {one}"),
            format!("Adds {one}, and connects it."),
        ),
        _ => (
            format!("Add {} missing nodes", new.len()),
            format!("Adds {}, and connects them.", new.join(", ")),
        ),
    };
    Some(LineButton {
        label,
        tip: Some(tip),
        chosen: None,
        act: LineAct::AddMissing,
    })
}

impl Missing {
    fn new(app: &AppState, reg: &Registry, key: &MissingKey, shown: &Shown) -> Self {
        let project = &app.doc.project;
        let (g, node) = (&project.graph, key.node);
        let w = Wiring::new(g, reg);
        let plan = w.missing_plan(node, &[], project.world.rect);
        let plan = plan.unwrap_or_default();
        let spec = w.graph.nodes.get(&node).and_then(|n| reg.spec(&n.type_id));
        let label = |id: &&str| spec.and_then(|s| s.input(id)).map(|i| i.label);
        let mut words: Vec<&str> = key.needs.iter().filter_map(label).collect();
        words.extend(key.content.as_deref());
        let mut text = format!("Missing: {}.", words.join(", "));
        if !key.needs.is_empty() && plan.is_empty() && plan.unclear.is_empty() {
            text.push(' ');
            text.push_str(NO_SOURCE);
        }
        let content = w.missing_content(node).and_then(|c| {
            let param = spec?.params.iter().find(|p| p.id == c.param)?;
            content_button(&param.kind, &c.param)
        });
        let choices = w.choices(node, &plan.unclear);
        let buttons = plan_button(&plan, node, reg, g).into_iter().chain(content);
        Self {
            line: Line {
                text,
                buttons: buttons.collect(),
            },
            wires: !key.needs.is_empty(),
            shown: choices.map(|c| {
                let others = shown.groups.iter();
                let others = others.filter(|o: &&Group| o.kind != GroupKind::ConnectFrom);
                Shown::of(std::iter::once(c).chain(others.cloned()).collect())
            }),
            plan,
            preview: OnceCell::new(),
        }
    }

    /// The wires of the plan, once [`GraphPanel::missing_preview`] made them.
    pub(super) fn ghosts(&self) -> &[Ghost] {
        self.preview.get().map_or(&[], |p| &p.ghosts)
    }

    fn preview(
        &self,
        app: &AppState,
        reg: &Registry,
        node: NodeId,
        panel: &GraphPanel,
    ) -> &Preview {
        self.preview.get_or_init(|| {
            let mut after = app.doc.project.graph.clone();
            let nodes = wiring::placed_nodes(&after, reg, node, &self.plan);
            let mut modes = panel.previews.modes().clone();
            let few = after.nodes.len() + nodes.len() <= new_node_previews::LIMIT;
            for (id, n) in &nodes {
                let start = reg.spec(&n.type_id).and_then(new_node_previews::start_mode);
                let mode = start.filter(|_| few).and_then(PreviewMode::from_id);
                modes = modes.with(&[*id], mode);
            }
            let ids: Vec<NodeId> = nodes.iter().map(|(id, _)| *id).collect();
            after.nodes.extend(nodes);
            after.edges.extend(self.plan.wires.iter().cloned());
            let (cards, ghosts) = {
                let geo = Geometry::new(&after, reg, &modes).with_open(&panel.open, None);
                let label = |id: NodeId| Some(reg.spec(&after.nodes.get(&id)?.type_id)?.label);
                let card = |id: &NodeId| Some((geo.rect_of(*id)?, label(*id)?));
                let named = |e: &Edge| (format!("missing:{}", e.to.port), e.clone());
                let wires = self.plan.wires.iter().map(named).collect();
                (
                    ids.iter().filter_map(card).collect(),
                    ghosts_of(wires, &geo, reg),
                )
            };
            Preview {
                after,
                modes,
                cards,
                ghosts,
            }
        })
    }
}

impl GraphPanel {
    /// What node `n` still needs, for the line under its card. `None` when it needs nothing, with
    /// the setting Never, and while a lesson runs: the lesson says what to do.
    pub(super) fn missing_of(
        &mut self,
        app: &AppState,
        reg: &Registry,
        n: NodeId,
    ) -> Option<Rc<Missing>> {
        if app.ui.lesson_running || app.prefs.ui.add_missing == MissingNodes::Never {
            return None;
        }
        let w = Wiring::new(&app.doc.project.graph, reg);
        let key = MissingKey {
            node: n,
            needs: w.needs(n).iter().map(|i| i.id).collect(),
            content: w.missing_content(n).map(|c| c.label.clone()),
            hints: app.prefs.ui.graph_hints,
        };
        if key.needs.is_empty() && key.content.is_none() {
            return None;
        }
        // the plan walks the whole graph, so it is kept until the graph changes
        if let Some((k, m)) = &self.suggest.missing
            && *k == key
        {
            return Some(m.clone());
        }
        let shown = self.node_suggestions(app, reg, n);
        let made = Rc::new(Missing::new(app, reg, &key, &shown));
        self.suggest.missing = Some((key, made.clone()));
        Some(made)
    }

    /// The outlines and wires to draw in this frame: those of the button under the pointer.
    pub(super) fn missing_preview(
        &mut self,
        app: &AppState,
        reg: &Registry,
    ) -> Option<Rc<Missing>> {
        let n = Self::sole_selected(app).filter(|_| self.suggest.on_button)?;
        let missing = self.missing_of(app, reg, n)?;
        missing.preview(app, reg, n, self);
        Some(missing)
    }

    /// The new cards as outlines with their names, over the other cards.
    pub(super) fn paint_missing(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        reg: &Registry,
        missing: &Missing,
    ) {
        let Some(p) = missing.preview.get() else {
            return;
        };
        let radius = CornerRadius::same(metrics::RADIUS_SURFACE);
        for (card, name) in &p.cards {
            let r = self.view.rect_to_screen(rect, *card);
            let fill = t.canvas.gamma_multiply(0.85);
            painter.rect(
                r,
                radius,
                fill,
                Stroke::new(2.0, t.accent),
                StrokeKind::Inside,
            );
            let title = r.min + vec2(12.0, model::HEADER_H * 0.5 * self.view.zoom);
            painter.text(
                title,
                Align2::LEFT_CENTER,
                name,
                TextRole::Label.font(),
                t.text,
            );
        }
        let geo = Geometry::new(&p.after, reg, &p.modes).with_open(&self.open, None);
        self.paint_ghost_marks(painter, rect, t, &geo, &p.ghosts);
    }

    /// Do what a button of the line under node `n` says.
    pub(super) fn take_line(&mut self, app: &mut AppState, n: NodeId, act: LineAct) {
        match act {
            LineAct::AddMissing => app.queue(Action::AddMissing),
            LineAct::Choose { replace } => self.take_choice(app, replace),
            LineAct::ChooseFile(param) => self.missing_file = Some((n, param)),
            LineAct::Tool(t) => {
                // the tool works in the 3D view, which a maximized graph hides
                if app.ui.layout.maximized == Some(Maximized::Graph) {
                    app.queue(Action::MaximizeGraph);
                }
                app.queue(Action::Tool(t));
            }
        }
    }

    /// Open the file browser for "Choose file...", and set the file that the user chose.
    pub(super) fn missing_file_ui(&mut self, cx: &mut AppCtx<'_>) {
        if let Some((n, param)) = self.missing_file.take() {
            let node = cx.app.doc.project.graph.nodes.get(&n);
            let spec = node.and_then(|n| cx.app.registry().spec(&n.type_id));
            let kind = spec.and_then(|s| s.params.iter().find(|p| p.id == param));
            if let Some(ParamKind::FilePath { filters }) = kind.map(|p| &p.kind) {
                let filters: Vec<String> = filters.iter().map(|f| (*f).to_string()).collect();
                let document = cx.app.doc.path.as_deref();
                let browser = FileBrowser::for_setting(&filters, "", document);
                cx.open_file_browser(FILE_TAG, browser);
                self.waiting_file = Some((n, param));
            }
        }
        if let Some(choice) = cx.take_file_choice(FILE_TAG)
            && let Some((node, param)) = self.waiting_file.take()
            && let Some(c) = choice
        {
            cx.app.queue(Action::SetParam {
                node,
                param,
                value: Some(ParamValue::FilePath(c.path.display().to_string())),
                drag: None,
            });
        }
    }

    /// The message with the buttons for a new node whose line has no place in the view, and the
    /// click on one of them.
    pub(super) fn missing_toast(&mut self, ui: &Ui, cx: &mut AppCtx<'_>) {
        if let Some(n) = self.no_place.take() {
            let reg = cx.app.registry().clone();
            if let Some(m) = self.missing_of(cx.app, &reg, n) {
                // a file is not connected
                let text = match m.wires {
                    true => m.line.text.replacen("Missing:", "Not connected:", 1),
                    false => m.line.text.clone(),
                };
                let buttons = m.line.buttons.iter();
                let (actions, acts) = buttons.map(|b| (b.label.clone(), b.act.clone())).unzip();
                let seconds = Some(DEFAULT_SECONDS);
                let id = cx.toasts.push_actions(Status::Info, text, actions, seconds);
                self.message_of = Some((id, n, acts));
                ui.ctx().request_repaint();
            }
        }
        let Some((id, n, acts)) = self.message_of.clone() else {
            return;
        };
        let events = cx.ext.get::<ToastEvents>();
        for e in events.map(|e| e.0.clone()).unwrap_or_default() {
            match e {
                ToastEvent::Action(i, index) if i == id => {
                    self.message_of = None;
                    if let Some(act) = acts.get(index)
                        && cx.app.doc.project.graph.nodes.contains_key(&n)
                    {
                        // the buttons work on the selected node
                        cx.app.queue(Action::Select(vec![n]));
                        self.take_line(cx.app, n, act.clone());
                        ui.ctx().request_repaint();
                    }
                }
                ToastEvent::Closed(i) | ToastEvent::Expired(i) if i == id => {
                    self.message_of = None;
                }
                _ => {}
            }
        }
    }
}
