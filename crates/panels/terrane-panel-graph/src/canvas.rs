//! The graph canvas panel (plan 4 "Graph"): node cards with typed ports, Bezier wires, header
//! states, and the gestures: pan, zoom 25-200 %, box select, drag with snap, wire from a port,
//! drop a wire on empty canvas (filtered quick-add), drop a node on a wire, Tab quick-add,
//! double-click to view, Delete with auto-bridge, duplicate/copy/paste (A1's JSON clipboard),
//! tidy layout, frames, context menus, culling and level of detail. The card menu also has
//! Replace with..., Copy parameters, Paste parameters and the node note (HL13, [`crate::replace`]
//! and [`crate::note`]). **Card preview** shows a picture of the node's output in its card
//! (HL19, [`crate::card_preview`]); such a card is taller, everywhere its rectangle is used.
//!
//! The graph hints of Guide 2 ([`crate::hints`]; Help > Graph hints) add a Start here card on an
//! empty graph, "Connect to:" in port tooltips, Add next chips under a selected card (also an
//! Add next submenu of the card menu) and the common chains first in the quick-add list of a
//! dropped wire.
//!
//! Frame all (F, the canvas menu, opening a document) never zooms below the zoom where card
//! titles are drawn (HA2). A graph larger than the view at that zoom is shown around the viewed
//! node (else the selection, else its centre), and the status bar shows a notice (posted as a
//! [`StatusNotices`] message) that Ctrl - (pointer over the graph) zooms out further.
//!
//! The panel never edits the document itself: every change is an `Action` queued on the app
//! state (one undo step each; a drag is one coalesced step).

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use egui::{
    Align2, Color32, CornerRadius, FontId, Key, PointerButton, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::edits::{FrameDoc, Transaction};
use terrane_app_core::engine_bridge::NodeState;
use terrane_app_core::guide::chains::Chains;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot, StatusNotices};
use terrane_app_core::state::AppState;
use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphDoc, NodeId, PortRef, links};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::{self, TextRole, Weight};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::context_menu::{context_menu, keyboard_requested};
use terrane_ui_kit::widgets::popup_menu::MenuItem;

use crate::card_preview::{self, CardPreviews, PreviewMode};
use crate::card_timing::{self, CardTiming};
use crate::frames;
use crate::hints::{self, NextChip, StartPick};
use crate::model::{self, PortShape, Side};
use crate::note::{self, NoteEditor, NoteOutcome};
use crate::ops::{self, Pending};
use crate::perf::FrameTimer;
use crate::quick_add::{self, QuickAdd};
use crate::replace::{self, ParamClipboard};
use crate::tidy;
use crate::view::{self, Framed, View};

/// The id of the graph panel.
pub const PANEL_ID: PanelId = PanelId("graph");
/// The HitRegistry pane of the editor slot.
pub(crate) const PANE: &str = "editor";
/// The notice shown while frame all could not fit the graph at the title zoom (HA2).
pub const LARGER_NOTICE: &str =
    "The graph is larger than the view \u{b7} Ctrl - zooms out (titles hide below 50 %)";
/// Screen distance within which a port takes a press or a dropped wire.
const PORT_HIT: f32 = 12.0;
/// Screen distance within which a wire takes a click or a dropped node.
const WIRE_HIT: f32 = 6.0;
/// The card chrome (category bar, the offset of the status dot, ports) stops shrinking below
/// this zoom (50 %), so it stays visible and hittable.
const MIN_CHROME_ZOOM: f32 = 0.5;
/// Card menu items of HL13 (Replace with is an approved name, docs/names.md).
const REPLACE_ITEM: &str = "Replace with...";
const COPY_PARAMS_ITEM: &str = "Copy parameters";
/// Dash and gap length (screen points) of the line drawn for a hidden Send-Receive link.
const HIDDEN_LINK_DASH: f32 = 6.0;
const HIDDEN_LINK_GAP: f32 = 4.0;

/// Something on the canvas under a point.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Port {
        node: NodeId,
        side: Side,
        port: &'static str,
        kind: PortKind,
    },
    Node(NodeId),
    FrameTitle(u64),
    Wire(Edge),
    Canvas,
}

/// The gesture in progress.
#[derive(Clone, Debug, Default)]
enum Gesture {
    #[default]
    None,
    Pan,
    Box {
        start: Pos2,
        add: bool,
    },
    Move {
        start: BTreeMap<NodeId, [f32; 2]>,
        origin: [f32; 2],
        key: String,
        last: Vec<(NodeId, [f32; 2])>,
    },
    Wire {
        /// The fixed end: an output (`Side::Out`) or an input (`Side::In`).
        anchor: PortRef,
        side: Side,
        kind: PortKind,
        /// A wire picked up from an input: removed if dropped on empty canvas.
        detached: Option<Edge>,
    },
    Frame {
        id: u64,
        rect: [f32; 4],
        nodes: Vec<(NodeId, [f32; 2])>,
        origin: [f32; 2],
        key: String,
    },
}

impl Gesture {
    fn name(&self) -> &'static str {
        match self {
            Gesture::None => "none",
            Gesture::Pan => "pan",
            Gesture::Box { .. } => "box",
            Gesture::Move { .. } => "move",
            Gesture::Wire { .. } => "wire",
            Gesture::Frame { .. } => "frame",
        }
    }
}

/// Per-frame geometry of a node.
struct Card {
    id: NodeId,
    spec: Option<&'static NodeSpec>,
    rect: [f32; 4],
    visible: bool,
}

/// What a frame drew (published to scripts and used by the performance test).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawStats {
    pub nodes: usize,
    pub wires: usize,
    pub ports: usize,
    pub text: bool,
    /// Card titles drawn (inside the canvas).
    pub titles: usize,
}

/// The graph canvas.
pub struct GraphPanel {
    view: View,
    gesture: Gesture,
    quick_add: Option<QuickAdd>,
    /// The document generation seen last (`AppState::document_generation`); a new one frames
    /// all nodes.
    doc_key: Option<u64>,
    frame_all: bool,
    /// The result of the last frame all and the view it set; the notice shows while the view is
    /// unchanged.
    framed: Option<(Framed, View)>,
    menu: Option<Hit>,
    renaming: Option<(u64, String)>,
    /// The values of Copy parameters (HL13).
    params_clip: Option<ParamClipboard>,
    /// The open note field (HL13).
    note_editor: Option<NoteEditor>,
    /// The card previews and their background job (HL19).
    previews: CardPreviews,
    issues: (u64, BTreeMap<NodeId, String>),
    timer: FrameTimer,
    stats: DrawStats,
    message: Option<String>,
    gestures: u64,
    /// What the graph hints showed in the last frame (probe `/panels/graph/hints`).
    hints: HintsShown,
}

/// What the graph hints showed in a frame.
#[derive(Clone, Debug, Default, PartialEq)]
struct HintsShown {
    start_card: bool,
    chips: Vec<&'static str>,
    tooltip: Option<String>,
}

impl Default for GraphPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphPanel {
    pub fn new() -> Self {
        Self {
            view: View::default(),
            gesture: Gesture::None,
            quick_add: None,
            doc_key: None,
            frame_all: true,
            framed: None,
            menu: None,
            renaming: None,
            params_clip: None,
            note_editor: None,
            previews: CardPreviews::default(),
            issues: (u64::MAX, BTreeMap::new()),
            timer: FrameTimer::new(),
            stats: DrawStats::default(),
            message: None,
            gestures: 0,
            hints: HintsShown::default(),
        }
    }

    /// The canvas camera.
    pub fn view(&self) -> View {
        self.view
    }

    /// Set the canvas camera.
    pub fn set_view(&mut self, v: View) {
        self.view = v;
        self.frame_all = false;
    }

    /// UI time of the canvas per frame, milliseconds (last, median of the recent frames).
    pub fn timer(&self) -> &FrameTimer {
        &self.timer
    }

    /// What the last frame drew.
    pub fn stats(&self) -> DrawStats {
        self.stats
    }

    /// The open quick-add pop-up.
    pub fn quick_add(&self) -> Option<&QuickAdd> {
        self.quick_add.as_ref()
    }

    /// The result of the last frame all, while the view it set is unchanged.
    pub fn framed(&self) -> Option<Framed> {
        self.framed.filter(|(_, v)| *v == self.view).map(|(f, _)| f)
    }

    /// The notice of a graph larger than the view after frame all (HA2), while the view is
    /// unchanged.
    pub fn notice(&self) -> Option<&'static str> {
        (self.framed() == Some(Framed::Larger)).then_some(LARGER_NOTICE)
    }

    /// The card previews (HL19).
    pub fn card_previews(&self) -> &CardPreviews {
        &self.previews
    }

    /// The last refusal shown to the user ("This would create a loop" ...).
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Draw the canvas into `ui` (the whole available rectangle) and handle its input.
    pub fn canvas_ui(&mut self, ui: &mut Ui, app: &mut AppState) {
        let t0 = Instant::now();
        let rect = ui.available_rect_before_wrap();
        let resp = ui.allocate_rect(rect, Sense::click_and_drag());
        self.sync_document(app);
        let gesture = !matches!(self.gesture, Gesture::None);
        self.previews.update(ui.ctx(), app, gesture);
        self.take_forwarded(ui, rect, app);
        self.intercept_queue(ui, rect, app);
        if self.frame_all {
            self.frame_all_nodes(rect, app);
        }
        let reg = app.registry().clone();
        if let Some(id) = app.ui.graph_reveal.take() {
            self.reveal_node(rect, app, &reg, id);
        }
        self.refresh_issues(app, &reg);
        self.input(ui, rect, &resp, app, &reg);
        self.paint(ui, rect, app, &reg);
        self.hints_ui(ui, rect, app, &reg);
        self.tooltip(rect, &resp, app);
        self.context_menu(ui, rect, &resp, app, &reg);
        self.quick_add_ui(ui, rect, app, &reg);
        self.rename_ui(ui, rect, app);
        self.note_ui(ui, rect, app, &reg);
        self.timer.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    // ---- document and forwarded actions

    fn sync_document(&mut self, app: &AppState) {
        // a document replaced (open, new, revert, recover; also the same file opened again
        // before this panel drew a frame in between): frame its nodes. Saving under a new path
        // or renaming the document keeps the view.
        let key = app.document_generation();
        let replaced = self.doc_key != Some(key);
        if replaced {
            self.frame_all = true;
            self.gesture = Gesture::None;
            self.quick_add = None;
        }
        self.doc_key = Some(key);
    }

    fn take_forwarded(&mut self, ui: &Ui, rect: Rect, app: &mut AppState) {
        for a in app.take_panel_actions(PANEL_ID) {
            let Ok(f) = a.into_any().downcast::<Forwarded>() else {
                continue;
            };
            match f.action {
                Action::QuickAdd => {
                    let at = ui
                        .ctx()
                        .pointer_hover_pos()
                        .filter(|p| rect.contains(*p))
                        .unwrap_or(rect.center());
                    self.open_quick_add(rect, at, Pending::None);
                }
                Action::Tidy => self.tidy(app, None),
                Action::AddFrame => self.add_frame(app),
                _ => {}
            }
        }
    }

    /// Delete becomes delete with auto-bridge, and F frames the graph when the pointer is over it.
    fn intercept_queue(&mut self, ui: &Ui, rect: Rect, app: &mut AppState) {
        if app.queued() == 0 {
            return;
        }
        let over = ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|p| rect.contains(p));
        let q = app.take_queue();
        for a in q {
            match a {
                Action::Delete if !app.selection.nodes().is_empty() => {
                    let ids = app.selection.nodes().clone();
                    self.delete(app, &ids);
                }
                Action::Delete if !app.selection.edges().is_empty() => {
                    let mut tx = Transaction::new("Delete wire");
                    for e in app.selection.edges() {
                        tx.push(terrane_app_core::edits::Edit::Disconnect(e.clone()));
                    }
                    app.selection.clear();
                    app.history.seal();
                    app.queue(Action::Apply(tx));
                }
                Action::Frame if over => self.frame_all = true,
                // Ctrl + / Ctrl - / Ctrl 0 over the graph zoom the canvas, not the interface
                Action::ZoomIn | Action::ZoomOut | Action::ZoomReset if over => {
                    self.keyboard_zoom(rect, &a)
                }
                a => app.queue(a),
            }
        }
    }

    fn delete(&mut self, app: &mut AppState, ids: &BTreeSet<NodeId>) {
        let reg = app.registry().clone();
        let plan = ops::plan_delete(&app.doc.project.graph, &reg, ids);
        if plan.is_empty() {
            return;
        }
        // frames lose the deleted nodes in the same step
        let mut tx = plan.into_tx();
        let mut fr = frames::load(&app.doc.project);
        let n: usize = fr.iter().map(|f| f.nodes.len()).sum();
        for f in &mut fr {
            f.nodes.retain(|id| !ids.contains(id));
        }
        if fr.iter().map(|f| f.nodes.len()).sum::<usize>() != n {
            tx.push(frames::store(&fr));
        }
        app.history.seal();
        app.queue(Action::Apply(tx));
    }

    /// Keyboard zoom about the canvas centre (one [`view::ZOOM_STEP`]; reset is 100 %).
    fn keyboard_zoom(&mut self, rect: Rect, a: &Action) {
        let factor = match a {
            Action::ZoomIn => view::ZOOM_STEP,
            Action::ZoomOut => 1.0 / view::ZOOM_STEP,
            _ => 1.0 / self.view.zoom,
        };
        self.view.zoom_about(rect, rect.center(), factor);
    }

    fn frame_all_nodes(&mut self, rect: Rect, app: &AppState) {
        if rect.width() < 50.0 || rect.height() < 50.0 {
            return;
        }
        let reg = app.registry();
        let g = &app.doc.project.graph;
        let previews = self.previews.modes();
        let card = |id: &NodeId| {
            g.nodes
                .get(id)
                .map(|n| previews.card_rect(*id, n, reg.spec(&n.type_id)))
        };
        let b = model::bounds(g.nodes.keys().filter_map(card));
        // the focus when the graph is larger than the view: the node the viewport shows (pinned,
        // viewed, else the default output), else the selection
        let focus = app
            .preview_target()
            .and_then(|p| card(&p.node))
            .or_else(|| model::bounds(app.selection.nodes().iter().filter_map(card)));
        match b {
            Some(b) => {
                let f = self.view.frame_readable(rect, b, focus);
                self.framed = Some((f, self.view));
            }
            None => {
                self.view = View::default();
                self.framed = None;
            }
        }
        self.frame_all = false;
    }

    fn tidy(&mut self, app: &mut AppState, only: Option<&BTreeSet<NodeId>>) {
        let reg = app.registry().clone();
        let moves = tidy::tidy(&app.doc.project.graph, &reg, only, self.previews.modes());
        if !moves.is_empty() {
            app.history.seal();
            app.queue(Action::Apply(
                Transaction::new("Tidy layout")
                    .with(terrane_app_core::edits::Edit::MoveNodes(moves)),
            ));
        }
    }

    fn add_frame(&mut self, app: &mut AppState) {
        let reg = app.registry().clone();
        let sel = app.selection.nodes().clone();
        match frames::add_frame(&app.doc.project, &reg, &sel) {
            Some((tx, _)) => {
                app.history.seal();
                app.queue(Action::Apply(tx));
            }
            None => self.refuse(app, "Select the nodes to put in a frame first."),
        }
    }

    fn refuse(&mut self, app: &mut AppState, msg: &str) {
        app.toast(Status::Warning, msg);
        self.message = Some(msg.to_string());
    }

    fn refresh_issues(&mut self, app: &AppState, reg: &Registry) {
        let rev = app.doc.revision();
        if self.issues.0 == rev {
            return;
        }
        let mut m = BTreeMap::new();
        for i in app.doc.project.graph.check(reg) {
            m.entry(i.node).or_insert(i.msg);
        }
        self.issues = (rev, m);
    }

    // ---- geometry

    fn cards(&self, rect: Rect, g: &GraphDoc, reg: &Registry) -> Vec<Card> {
        let vis = self.view.visible(rect);
        g.nodes
            .iter()
            .map(|(id, n)| {
                let spec = reg.spec(&n.type_id);
                let r = self.previews.modes().card_rect(*id, n, spec);
                // ports stick out by half a hit target
                let grown = [r[0] - PORT_HIT, r[1], r[2] + PORT_HIT, r[3]];
                Card {
                    id: *id,
                    spec,
                    rect: r,
                    visible: model::overlaps(grown, vis),
                }
            })
            .collect()
    }

    fn port_screen(
        &self,
        rect: Rect,
        g: &GraphDoc,
        reg: &Registry,
        p: &PortRef,
        side: Side,
    ) -> Option<Pos2> {
        let n = g.nodes.get(&p.node)?;
        let s = reg.spec(&n.type_id)?;
        let c = model::named_port_pos(n, s, side, &p.port)?;
        Some(self.view.to_screen(rect, c))
    }

    /// What is under the screen point `p`.
    pub fn hit(&self, rect: Rect, app: &AppState, p: Pos2) -> Hit {
        let reg = app.registry();
        let g = &app.doc.project.graph;
        let cards = self.cards(rect, g, reg);
        // ports first (they stick out of the cards): the nearest within reach
        let mut best: Option<(f32, Hit)> = None;
        for c in cards.iter().filter(|c| c.visible) {
            let Some(spec) = c.spec else { continue };
            let pos = [c.rect[0], c.rect[1]];
            for side in [Side::In, Side::Out] {
                for (i, pi) in model::ports(spec, side).iter().enumerate() {
                    let d = self
                        .view
                        .to_screen(rect, model::port_pos(pos, side, i))
                        .distance(p);
                    if d <= PORT_HIT && best.as_ref().is_none_or(|(b, _)| d < *b) {
                        best = Some((
                            d,
                            Hit::Port {
                                node: c.id,
                                side,
                                port: pi.id,
                                kind: pi.kind,
                            },
                        ));
                    }
                }
            }
        }
        if let Some((_, h)) = best {
            return h;
        }
        for c in cards.iter().rev().filter(|c| c.visible) {
            if self.view.rect_to_screen(rect, c.rect).contains(p) {
                return Hit::Node(c.id);
            }
        }
        let cp = self.view.to_canvas(rect, p);
        let fr = frames::load(&app.doc.project);
        if let Some(f) = frames::title_hit(&fr, cp) {
            return Hit::FrameTitle(f.id);
        }
        if let Some(e) = self.wire_at(rect, app, p) {
            return Hit::Wire(e);
        }
        Hit::Canvas
    }

    fn wire_at(&self, rect: Rect, app: &AppState, p: Pos2) -> Option<Edge> {
        let reg = app.registry();
        let g = &app.doc.project.graph;
        let mut best: Option<(f32, &Edge)> = None;
        for e in &g.edges {
            let (Some(a), Some(b)) = (
                self.port_screen(rect, g, reg, &e.from, Side::Out),
                self.port_screen(rect, g, reg, &e.to, Side::In),
            ) else {
                continue;
            };
            let bb = Rect::from_two_pos(a, b).expand(WIRE_HIT + (b.x - a.x).abs() * 0.5 + 30.0);
            if !bb.contains(p) {
                continue;
            }
            let d = view::distance_to_polyline(p, &view::wire_points(a, b, 16));
            if d <= WIRE_HIT && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, e));
            }
        }
        best.map(|(_, e)| e.clone())
    }

    // ---- input

    fn input(
        &mut self,
        ui: &Ui,
        rect: Rect,
        resp: &egui::Response,
        app: &mut AppState,
        reg: &Registry,
    ) {
        let (mods, scroll, zoom, space) = ui.input(|i| {
            (
                i.modifiers,
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.key_down(Key::Space),
            )
        });
        // zoom (Ctrl + scroll, pinch) and pan (scroll) while the pointer is over the canvas
        if let Some(hp) = resp.hover_pos() {
            if zoom != 1.0 {
                self.view.zoom_about(rect, hp, zoom);
            } else if scroll != Vec2::ZERO && self.quick_add.is_none() {
                self.view.pan_by(scroll);
            }
        }
        let press = ui
            .input(|i| i.pointer.press_origin())
            .unwrap_or(rect.center());
        // gesture start
        if resp.drag_started_by(PointerButton::Middle)
            || resp.drag_started_by(PointerButton::Secondary)
            || (resp.drag_started_by(PointerButton::Primary) && space)
        {
            self.gesture = Gesture::Pan;
        } else if resp.drag_started_by(PointerButton::Primary) {
            self.start_drag(rect, app, press, mods.shift || mods.command);
        }
        match &self.gesture {
            Gesture::Pan => {
                self.view.pan_by(resp.drag_delta());
                if !resp.dragged() {
                    self.gesture = Gesture::None;
                }
            }
            Gesture::Move { .. } | Gesture::Frame { .. } => self.drag_update(rect, resp, app),
            Gesture::Wire { .. } => self.wire_edge_pan(ui, rect),
            _ => {}
        }
        if resp.drag_stopped() {
            self.end_drag(ui, rect, resp, app, reg);
        }
        // clicks
        if resp.clicked_by(PointerButton::Primary)
            && let Some(p) = resp.interact_pointer_pos()
        {
            match self.hit(rect, app, p) {
                Hit::Node(n) | Hit::Port { node: n, .. } => {
                    if mods.shift {
                        app.selection.add(n);
                    } else if mods.command {
                        app.selection.toggle(n);
                    } else {
                        app.selection.select(n);
                    }
                }
                Hit::Wire(e) => {
                    app.selection.clear();
                    app.selection.select_edge(e);
                }
                Hit::FrameTitle(_) | Hit::Canvas => {
                    if !mods.shift && !mods.command {
                        app.selection.clear();
                    }
                }
            }
        }
        // egui counts a click soon after a double-click as a triple click (a double-click on
        // one card right after one on another, without the clicks being on the same spot):
        // it views the card all the same. A double-click near a port is on its card too.
        if (resp.double_clicked() || resp.triple_clicked())
            && let Some(p) = resp.interact_pointer_pos()
        {
            match self.hit(rect, app, p) {
                Hit::Node(n) | Hit::Port { node: n, .. } => app.queue(Action::ViewNode(n)),
                Hit::FrameTitle(id) => {
                    let title = frames::load(&app.doc.project)
                        .into_iter()
                        .find(|f| f.id == id)
                        .map(|f| f.title)
                        .unwrap_or_default();
                    self.renaming = Some((id, title));
                }
                Hit::Canvas => {
                    self.open_quick_add(rect, p, Pending::None);
                }
                _ => {}
            }
        }
        if resp.secondary_clicked()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let h = self.hit(rect, app, p);
            if let Hit::Node(n) | Hit::Port { node: n, .. } = &h
                && !app.selection.contains(*n)
            {
                app.selection.select(*n);
            }
            self.menu = Some(h);
        }
    }

    /// A wire held near the edge of the graph pans the view, so it can reach a card that is
    /// out of view.
    fn wire_edge_pan(&mut self, ui: &Ui, rect: Rect) {
        let (pointer, dt) = ui.input(|i| (i.pointer.latest_pos(), i.stable_dt.min(0.1)));
        let Some(p) = pointer else { return };
        let delta = view::edge_pan(rect, p, dt);
        if delta != Vec2::ZERO {
            self.view.pan_by(delta);
            ui.ctx().request_repaint();
        }
    }

    fn start_drag(&mut self, rect: Rect, app: &mut AppState, press: Pos2, add: bool) {
        self.gestures += 1;
        let g = &app.doc.project.graph;
        let origin = self.view.to_canvas(rect, press);
        match self.hit(rect, app, press) {
            Hit::Port {
                node,
                side: Side::Out,
                port,
                kind,
            } => {
                self.gesture = Gesture::Wire {
                    anchor: PortRef::new(node, port),
                    side: Side::Out,
                    kind,
                    detached: None,
                };
            }
            Hit::Port {
                node,
                side: Side::In,
                port,
                kind,
            } => {
                let to = PortRef::new(node, port);
                // pick up the wire of a single input that is wired
                let single = app
                    .registry()
                    .spec(g.nodes.get(&node).map_or("", |n| n.type_id.as_str()))
                    .and_then(|s| model::port(s, Side::In, port))
                    .is_some_and(|(_, p)| !p.variadic);
                let existing = g.edges.iter().find(|e| e.to == to).cloned();
                self.gesture = match existing {
                    Some(e) if single => {
                        let k =
                            ops::port_kind(g, app.registry(), &e.from, Side::Out).unwrap_or(kind);
                        Gesture::Wire {
                            anchor: e.from.clone(),
                            side: Side::Out,
                            kind: k,
                            detached: Some(e),
                        }
                    }
                    _ => Gesture::Wire {
                        anchor: to,
                        side: Side::In,
                        kind,
                        detached: None,
                    },
                };
            }
            Hit::Node(n) => {
                if !app.selection.contains(n) {
                    if add {
                        app.selection.add(n);
                    } else {
                        app.selection.select(n);
                    }
                }
                let start: BTreeMap<NodeId, [f32; 2]> = app
                    .selection
                    .nodes()
                    .iter()
                    .filter_map(|id| g.nodes.get(id).map(|n| (*id, n.pos)))
                    .collect();
                app.history.seal();
                self.gesture = Gesture::Move {
                    start,
                    origin,
                    key: format!("graph/move/{}", self.gestures),
                    last: Vec::new(),
                };
            }
            Hit::FrameTitle(id) => {
                if let Some(f) = frames::load(&app.doc.project)
                    .into_iter()
                    .find(|f| f.id == id)
                {
                    let nodes = f
                        .nodes
                        .iter()
                        .filter_map(|n| g.nodes.get(n).map(|d| (*n, d.pos)))
                        .collect();
                    app.history.seal();
                    self.gesture = Gesture::Frame {
                        id,
                        rect: f.rect,
                        nodes,
                        origin,
                        key: format!("graph/frame/{}", self.gestures),
                    };
                }
            }
            Hit::Wire(_) | Hit::Canvas => {
                self.gesture = Gesture::Box { start: press, add };
            }
        }
    }

    fn drag_update(&mut self, rect: Rect, resp: &egui::Response, app: &mut AppState) {
        let Some(p) = resp.interact_pointer_pos() else {
            return;
        };
        let cp = self.view.to_canvas(rect, p);
        match &mut self.gesture {
            Gesture::Move {
                start,
                origin,
                key,
                last,
            } => {
                let d = [cp[0] - origin[0], cp[1] - origin[1]];
                let moves = ops::moved(&app.doc.project.graph, start, d, true);
                if &moves != last && !moves.is_empty() {
                    *last = moves.clone();
                    app.queue(Action::MoveNodes {
                        moves,
                        drag: Some(key.clone()),
                    });
                }
            }
            Gesture::Frame {
                id,
                rect: fr,
                nodes,
                origin,
                key,
            } => {
                let d = [cp[0] - origin[0], cp[1] - origin[1]];
                if let Some(tx) = frames::move_frame(&app.doc.project, *id, *fr, nodes, d) {
                    app.queue(Action::Apply(tx.coalescing(key.clone())));
                }
            }
            _ => {}
        }
    }

    fn end_drag(
        &mut self,
        ui: &Ui,
        rect: Rect,
        resp: &egui::Response,
        app: &mut AppState,
        reg: &Registry,
    ) {
        let end = resp
            .interact_pointer_pos()
            .or_else(|| ui.ctx().pointer_latest_pos())
            .unwrap_or(rect.center());
        match std::mem::take(&mut self.gesture) {
            Gesture::Box { start, add } => {
                let a = self.view.to_canvas(rect, start);
                let b = self.view.to_canvas(rect, end);
                let sel = [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[0].max(b[0]),
                    a[1].max(b[1]),
                ];
                let g = &app.doc.project.graph;
                let ids: Vec<NodeId> = g
                    .nodes
                    .iter()
                    .filter(|(id, n)| {
                        let r = self
                            .previews
                            .modes()
                            .card_rect(**id, n, reg.spec(&n.type_id));
                        model::overlaps(r, sel)
                    })
                    .map(|(id, _)| *id)
                    .collect();
                if add {
                    for id in ids {
                        app.selection.add(id);
                    }
                } else {
                    app.selection.set(ids);
                }
            }
            Gesture::Move {
                start, key, last, ..
            } => {
                // a lone node dropped on a wire goes into it (same undo step as the move)
                if start.len() == 1
                    && let Some((&n, _)) = start.iter().next()
                    && !last.is_empty()
                    && !app
                        .doc
                        .project
                        .graph
                        .edges
                        .iter()
                        .any(|e| e.from.node == n || e.to.node == n)
                    && let Some(w) = self.wire_under_node(rect, app, n, end)
                {
                    match ops::plan_insert_on_wire(&app.doc.project.graph, reg, n, &w) {
                        Ok(plan) => app.queue(Action::Apply(plan.into_tx().coalescing(key))),
                        Err(e) => self.refuse(app, &e),
                    }
                }
                app.queue(Action::EndGesture);
            }
            Gesture::Frame { .. } => app.queue(Action::EndGesture),
            Gesture::Wire {
                anchor,
                side,
                kind: _,
                detached,
            } => self.drop_wire(rect, app, reg, anchor, side, detached, end),
            Gesture::Pan | Gesture::None => {}
        }
    }

    /// The wire under the pointer while one node is dragged (`n` is ignored).
    fn wire_under_node(&self, rect: Rect, app: &AppState, n: NodeId, p: Pos2) -> Option<Edge> {
        self.wire_at(rect, app, p)
            .filter(|e| e.from.node != n && e.to.node != n)
    }

    #[allow(clippy::too_many_arguments)]
    fn drop_wire(
        &mut self,
        rect: Rect,
        app: &mut AppState,
        reg: &Registry,
        anchor: PortRef,
        side: Side,
        detached: Option<Edge>,
        end: Pos2,
    ) {
        let g = app.doc.project.graph.clone();
        let target = self.hit(rect, app, end);
        let result = match (&target, side) {
            (
                Hit::Port {
                    node,
                    side: Side::In,
                    port,
                    ..
                },
                Side::Out,
            ) => {
                let to = PortRef::new(*node, port);
                if detached.as_ref().is_some_and(|d| d.to == to) {
                    return; // put back where it was
                }
                let mut base = g.clone();
                if let Some(d) = &detached {
                    base.disconnect(d);
                }
                ops::plan_connect(&base, reg, &anchor, &to).map(|mut p| {
                    if let Some(d) = detached.clone() {
                        p.ops.insert(0, terrane_core::graph::GraphOp::Disconnect(d));
                    }
                    p
                })
            }
            (
                Hit::Port {
                    node,
                    side: Side::Out,
                    port,
                    ..
                },
                Side::In,
            ) => ops::plan_connect(&g, reg, &PortRef::new(*node, port), &anchor),
            (Hit::Port { .. }, _) => Err("Connect an output to an input.".to_string()),
            (Hit::Node(_), _) => Err("Drop the wire on a port.".to_string()),
            _ => {
                // empty canvas: a picked-up wire is removed, a new one opens quick-add
                match detached {
                    Some(d) => {
                        app.history.seal();
                        app.queue(Action::Disconnect(d));
                    }
                    None => {
                        let pending = match side {
                            Side::Out => Pending::FromOutput(anchor),
                            Side::In => Pending::FromInput(anchor),
                        };
                        let first = if app.prefs.ui.graph_hints {
                            hints::suggested_types(&g, reg, Chains::builtin(), &pending)
                        } else {
                            Vec::new()
                        };
                        self.open_quick_add(rect, end, pending);
                        if let Some(qa) = &mut self.quick_add {
                            qa.first = first;
                        }
                    }
                }
                return;
            }
        };
        match result {
            Ok(plan) => {
                let select = plan.converted;
                app.history.seal();
                app.queue(Action::Apply(plan.into_tx()));
                if let Some(c) = select {
                    self.message = Some(format!("Convert node {} inserted", c.0));
                }
            }
            Err(e) => self.refuse(app, &e),
        }
    }

    fn open_quick_add(&mut self, rect: Rect, at: Pos2, pending: Pending) {
        let pos = self.view.to_canvas(rect, at);
        self.quick_add = Some(QuickAdd::new(pos, at, pending));
    }

    /// The quick-add list; a picked node is added at the place where the list opened, and the
    /// view pans so that the head of its card is in view (a wire dropped near the edge of the
    /// graph puts the card partly outside).
    fn quick_add_ui(&mut self, ui: &mut Ui, rect: Rect, app: &mut AppState, reg: &Registry) {
        let Some(mut qa) = self.quick_add.take() else {
            return;
        };
        match quick_add::show(ui, &mut qa, reg, &app.doc.project.graph) {
            quick_add::Outcome::Open => self.quick_add = Some(qa),
            quick_add::Outcome::Close => {}
            quick_add::Outcome::Pick(type_id) if matches!(qa.pending, Pending::Replace(_)) => {
                if let Pending::Replace(id) = qa.pending {
                    self.replace_node(app, reg, id, type_id);
                }
            }
            quick_add::Outcome::Pick(type_id) => {
                let plan = ops::plan_add(&app.doc.project.graph, reg, type_id, qa.pos, &qa.pending);
                if self.apply_add(app, plan, type_id) {
                    self.reveal_head(rect, reg, type_id, model::snap(qa.pos));
                }
            }
        }
    }

    /// Tooltips: a port says its kind and direction (and, with the graph hints on, the nodes it
    /// usually connects to), a node its status and any problem.
    fn tooltip(&mut self, rect: Rect, resp: &egui::Response, app: &AppState) {
        self.hints.tooltip = None;
        if !matches!(self.gesture, Gesture::None) || self.quick_add.is_some() {
            return;
        }
        let Some(p) = resp.hover_pos() else { return };
        let text = match self.hit(rect, app, p) {
            Hit::Port {
                node,
                side,
                port,
                kind,
            } => {
                let reg = app.registry();
                let tip = ops::spec_of(&app.doc.project.graph, reg, node).and_then(|s| {
                    let on = app.prefs.ui.graph_hints;
                    hints::port_tooltip(reg, Chains::builtin(), s, side, port, on)
                });
                let text = tip.unwrap_or_else(|| format!("{port}: {}", model::kind_word(kind)));
                self.hints.tooltip = Some(text.clone());
                text
            }
            Hit::Node(n) => {
                let status = app.bridge.node_status(n);
                let err = match status.map(|s| &s.state) {
                    Some(NodeState::Error(e)) => Some(e.clone()),
                    _ => None,
                };
                let problem = err.or_else(|| self.issues.1.get(&n).cloned());
                // HL11: the time badge's sentence, which names the preview rung
                let timing = status.and_then(CardTiming::of).map(|t| t.tooltip());
                // HL13: the whole note, which the card may show cut
                let note = app
                    .doc
                    .project
                    .graph
                    .nodes
                    .get(&n)
                    .and_then(|d| d.note.clone());
                // HL19: what the card preview shows
                let preview = self
                    .previews
                    .shown(n)
                    .filter(|_| self.previews.modes().get(n).is_some())
                    .and_then(|s| s.picture.as_ref().ok())
                    .map(|p| p.summary.clone());
                let lines: Vec<String> = [problem, timing, note, preview]
                    .into_iter()
                    .flatten()
                    .collect();
                if lines.is_empty() {
                    return;
                }
                lines.join("\n")
            }
            _ => return,
        };
        let _ = resp.clone().on_hover_text_at_pointer(text);
    }

    // ---- graph hints

    /// The Start here card on an empty graph and the Add next chips under the selected card,
    /// while the graph hints are on and no gesture, pop-up or field is open.
    fn hints_ui(&mut self, ui: &Ui, rect: Rect, app: &mut AppState, reg: &Registry) {
        self.hints.start_card = false;
        self.hints.chips.clear();
        let busy = !matches!(self.gesture, Gesture::None)
            || self.quick_add.is_some()
            || self.note_editor.is_some()
            || self.renaming.is_some();
        if !app.prefs.ui.graph_hints || busy {
            return;
        }
        let g = &app.doc.project.graph;
        if g.nodes.is_empty() {
            self.hints.start_card = true;
            match hints::start_card(ui, rect, reg) {
                Some(StartPick::Add(type_id)) => self.add_first(app, reg, rect, type_id),
                Some(StartPick::Lesson) => app.queue(Action::StartLesson {
                    lesson: hints::START_LESSON.into(),
                    from_start: false,
                }),
                None => {}
            }
            return;
        }
        let sel = app.selection.nodes();
        let (1, Some(&n)) = (sel.len(), sel.iter().next()) else {
            return;
        };
        if !self.view.show_text() {
            return;
        }
        let chips = hints::next_chips(g, reg, Chains::builtin(), n);
        let Some(node) = g.nodes.get(&n).filter(|_| !chips.is_empty()) else {
            return;
        };
        let modes = self.previews.modes();
        let screen = |id: NodeId, node: &terrane_core::graph::NodeDoc| {
            let card = modes.card_rect(id, node, reg.spec(&node.type_id));
            self.view.rect_to_screen(rect, card)
        };
        let others: Vec<Rect> = g
            .nodes
            .iter()
            .filter(|(id, _)| **id != n)
            .map(|(id, other)| screen(*id, other))
            .collect();
        let width = hints::chip_row_width(ui, &chips);
        let Some(at) = hints::chip_anchor(rect, screen(n, node), width, &others) else {
            return;
        };
        self.hints.chips = chips.iter().map(|c| c.type_id).collect();
        if let Some(i) = hints::chip_row(ui, rect, at, &chips) {
            self.add_next(app, reg, rect, n, &chips[i]);
        }
    }

    /// Add the first node of an empty graph in the middle of the view (one undo step).
    fn add_first(&mut self, app: &mut AppState, reg: &Registry, rect: Rect, type_id: &str) {
        let size = model::card_size(reg.spec(type_id));
        let c = self.view.to_canvas(rect, rect.center());
        let pos = [c[0] - size[0] / 2.0, c[1] - size[1] / 2.0];
        let plan = ops::plan_add(&app.doc.project.graph, reg, type_id, pos, &Pending::None);
        self.apply_add(app, plan, type_id);
    }

    /// Add the node of an Add next chip right of `n` and wire it (one undo step); pan the view
    /// so the new card and its own chips are in view.
    fn add_next(
        &mut self,
        app: &mut AppState,
        reg: &Registry,
        rect: Rect,
        n: NodeId,
        chip: &NextChip,
    ) {
        let g = &app.doc.project.graph;
        let pos = hints::next_pos(g, reg, n);
        let plan = ops::plan_add_to(g, reg, chip.type_id, pos, &chip.from, chip.to_port);
        if self.apply_add(app, plan, chip.type_id) {
            self.reveal_card(rect, reg, chip.type_id, pos);
        }
    }

    /// Pan the view so that a new card of `type_id` at `pos` and the row of its own Add next
    /// chips below it are in view.
    fn reveal_card(&mut self, rect: Rect, reg: &Registry, type_id: &str, pos: [f32; 2]) {
        let size = model::card_size(reg.spec(type_id));
        let chips_h = hints::TARGET_H / self.view.zoom;
        let card = [pos[0], pos[1], pos[0] + size[0], pos[1] + size[1] + chips_h];
        self.view.reveal(rect, card);
    }

    /// Pan the view as little as possible so that the card of node `id` is in view (its top
    /// when the card is taller than the view).
    fn reveal_node(&mut self, rect: Rect, app: &AppState, reg: &Registry, id: NodeId) {
        let Some(n) = app.doc.project.graph.nodes.get(&id) else {
            return;
        };
        let card = self.previews.modes().card_rect(id, n, reg.spec(&n.type_id));
        self.view.reveal(rect, card);
    }

    /// Pan the view so that the head of a new card of `type_id` at `pos` is in view: its title
    /// and the first rows of ports, where the main input and output are. Only the head, so a
    /// tall card near the bottom does not push the cards above it out of the view.
    fn reveal_head(&mut self, rect: Rect, reg: &Registry, type_id: &str, pos: [f32; 2]) {
        let size = model::card_size(reg.spec(type_id));
        let head = model::HEADER_H + model::PAD + 2.0 * model::ROW_H;
        let card = [pos[0], pos[1], pos[0] + size[0], pos[1] + size[1].min(head)];
        self.view.reveal(rect, card);
    }

    /// Commit a plan that adds a node, and select the node; false when the plan was refused.
    fn apply_add(
        &mut self,
        app: &mut AppState,
        plan: Result<ops::Plan, String>,
        type_id: &str,
    ) -> bool {
        match plan {
            Ok(plan) => {
                let sel = plan.select.clone();
                app.history.seal();
                app.queue(Action::Apply(plan.into_tx()));
                app.queue(Action::Select(sel));
                app.prefs.push_recent_node(type_id);
                true
            }
            Err(e) => {
                self.refuse(app, &e);
                false
            }
        }
    }

    // ---- context menus

    fn context_menu(
        &mut self,
        ui: &Ui,
        rect: Rect,
        resp: &egui::Response,
        app: &mut AppState,
        reg: &Registry,
    ) {
        // the Menu key or Shift+F10 opens the card menu of the selected node
        if keyboard_requested(ui, resp)
            && let Some(n) = app.selection.primary()
        {
            self.menu = Some(Hit::Node(n));
        }
        let target = self.menu.clone().unwrap_or(Hit::Canvas);
        let state = self.menu_state(&target, app, reg);
        let mut sub = None;
        let clicked = context_menu(ui, resp, |m| fill_menu(m, &target, &state, &mut sub));
        let Some(label) = clicked.or(sub) else {
            return;
        };
        let at = resp
            .interact_pointer_pos()
            .or_else(|| ui.ctx().pointer_latest_pos())
            .unwrap_or(rect.center());
        self.run_menu_item(&label, &target, state.preview_mode, (rect, at), app, reg);
        self.menu = None;
    }

    /// What the context menu of `target` shows enabled or checked.
    fn menu_state(&self, target: &Hit, app: &AppState, reg: &Registry) -> MenuState {
        let node = match target {
            Hit::Node(n) | Hit::Port { node: n, .. } => Some(*n),
            _ => None,
        };
        MenuState {
            has_selection: !app.selection.is_empty(),
            can_paste: app.clipboard.is_some(),
            has_note: node
                .and_then(|n| app.doc.project.graph.nodes.get(&n))
                .is_some_and(|d| d.note.is_some()),
            can_paste_params: self.params_clip.is_some(),
            preview_mode: node.and_then(|n| self.previews.modes().get(n)),
            next: match node {
                Some(n) if app.prefs.ui.graph_hints => {
                    hints::next_chips(&app.doc.project.graph, reg, Chains::builtin(), n)
                }
                _ => Vec::new(),
            },
        }
    }

    /// Runs the context-menu item `label` on `target`; `place` is the canvas rect and the
    /// pointer (where a node added from the menu goes).
    fn run_menu_item(
        &mut self,
        label: &str,
        target: &Hit,
        preview_mode: Option<PreviewMode>,
        place: (Rect, Pos2),
        app: &mut AppState,
        reg: &Registry,
    ) {
        let (rect, at) = place;
        match (label, target) {
            (_, Hit::FrameTitle(id)) => self.run_frame_item(label, *id, app, reg),
            ("View", Hit::Node(n) | Hit::Port { node: n, .. }) => app.queue(Action::ViewNode(*n)),
            ("Pin", _) => app.queue(Action::PinPreview),
            ("Bypass", _) => app.queue(Action::ToggleBypass),
            ("Duplicate", _) => app.queue(Action::Duplicate),
            ("Copy", _) => app.queue(Action::Copy),
            (REPLACE_ITEM, Hit::Node(n) | Hit::Port { node: n, .. }) => {
                self.open_quick_add(rect, at, Pending::Replace(*n));
            }
            (note::ADD_ITEM | note::EDIT_ITEM, Hit::Node(n) | Hit::Port { node: n, .. }) => {
                let current = app
                    .doc
                    .project
                    .graph
                    .nodes
                    .get(n)
                    .and_then(|d| d.note.as_deref());
                self.note_editor = Some(NoteEditor::new(*n, current));
            }
            (COPY_PARAMS_ITEM, Hit::Node(n) | Hit::Port { node: n, .. }) => {
                match replace::copy_params(&app.doc.project.graph, reg, *n) {
                    Ok(clip) => {
                        self.message = Some(format!("Parameters of {} copied", clip.type_label));
                        self.params_clip = Some(clip);
                    }
                    Err(e) => self.refuse(app, &e),
                }
            }
            (replace::PASTE_LABEL, Hit::Node(n) | Hit::Port { node: n, .. }) => {
                self.paste_params(app, reg, *n);
            }
            (card_preview::MENU_ITEM, Hit::Node(n) | Hit::Port { node: n, .. }) => {
                let mode = match preview_mode {
                    Some(_) => None,
                    None => Some(card_preview::default_mode(&app.doc.project.graph, reg, *n)),
                };
                self.set_card_preview(app, *n, mode);
            }
            (l, Hit::Node(n) | Hit::Port { node: n, .. })
                if PreviewMode::from_label(l).is_some() =>
            {
                self.set_card_preview(app, *n, PreviewMode::from_label(l));
            }
            (l, Hit::Node(n) | Hit::Port { node: n, .. }) if l.starts_with(hints::ADD_NEXT) => {
                let g = &app.doc.project.graph;
                if let Some(c) = hints::next_chips(g, reg, Chains::builtin(), *n)
                    .into_iter()
                    .find(|c| c.name() == l)
                {
                    self.add_next(app, reg, rect, *n, &c);
                }
            }
            ("Reset", _) => app.queue(Action::ResetParams),
            ("Help", _) => app.queue(Action::NodeHelp),
            ("Add frame", _) => self.add_frame(app),
            ("Delete", Hit::Wire(e)) => {
                app.history.seal();
                app.queue(Action::Disconnect(e.clone()));
            }
            ("Delete", _) => {
                let ids = app.selection.nodes().clone();
                self.delete(app, &ids);
            }
            ("Insert Node", Hit::Wire(e)) => {
                self.open_quick_add(rect, at, Pending::Wire(e.clone()))
            }
            ("Add Node", _) => self.open_quick_add(rect, at, Pending::None),
            ("Paste", _) => app.queue(Action::Paste),
            ("Tidy", _) => self.tidy(app, None),
            ("Frame All", _) => self.frame_all = true,
            _ => {}
        }
    }

    /// Runs the item `label` of the context menu of frame `id`.
    fn run_frame_item(&mut self, label: &str, id: u64, app: &mut AppState, reg: &Registry) {
        match label {
            "Rename" => {
                let title = frames::load(&app.doc.project)
                    .into_iter()
                    .find(|f| f.id == id)
                    .map(|f| f.title)
                    .unwrap_or_default();
                self.renaming = Some((id, title));
            }
            "Fit to nodes" => {
                let mut fr = frames::load(&app.doc.project);
                if let Some(f) = fr.iter_mut().find(|f| f.id == id)
                    && let Some(r) = frames::fit(&app.doc.project, reg, f)
                {
                    f.rect = r;
                    app.history.seal();
                    app.queue(Action::Apply(
                        Transaction::new("Fit frame").with(frames::store(&fr)),
                    ));
                }
            }
            "Delete frame" => {
                if let Some(tx) = frames::remove_frame(&app.doc.project, id) {
                    app.history.seal();
                    app.queue(Action::Apply(tx));
                }
            }
            _ => {}
        }
    }

    /// Replace node `id` with a node of `type_id`, one undo step (HL13).
    fn replace_node(&mut self, app: &mut AppState, reg: &Registry, id: NodeId, type_id: &str) {
        match replace::plan_replace(&app.doc.project.graph, reg, id, type_id) {
            Ok(rep) => {
                let msg = rep.message();
                let status = if rep.dropped == 0 {
                    Status::Info
                } else {
                    Status::Warning
                };
                app.history.seal();
                app.queue(Action::Apply(rep.plan.into_tx()));
                app.queue(Action::Select(vec![id]));
                app.prefs.push_recent_node(type_id);
                app.toast(status, msg.clone());
                self.message = Some(msg);
            }
            Err(e) => self.refuse(app, &e),
        }
    }

    /// Set the card preview of the right-clicked node, or of the selection when the node is part
    /// of it (HL19): `mode`, or no preview for `None`. One undo step.
    fn set_card_preview(&mut self, app: &mut AppState, clicked: NodeId, mode: Option<PreviewMode>) {
        let targets: Vec<NodeId> = if app.selection.contains(clicked) {
            app.selection.nodes().iter().copied().collect()
        } else {
            vec![clicked]
        };
        let modes = self.previews.modes().with(&targets, mode);
        app.history.seal();
        app.queue(Action::Apply(
            Transaction::new(card_preview::MENU_ITEM).with(modes.store()),
        ));
    }

    /// Paste the copied parameters on the right-clicked node, or on the selection when the node
    /// is part of it (HL13). Another type is refused with a message.
    fn paste_params(&mut self, app: &mut AppState, reg: &Registry, clicked: NodeId) {
        let Some(clip) = &self.params_clip else {
            return;
        };
        let targets: Vec<NodeId> = if app.selection.contains(clicked) {
            app.selection.nodes().iter().copied().collect()
        } else {
            vec![clicked]
        };
        match replace::plan_paste_params(&app.doc.project.graph, reg, clip, &targets) {
            Ok(tx) => {
                app.history.seal();
                app.queue(Action::Apply(tx));
                self.message = Some(format!("Parameters of {} pasted", clip.type_label));
            }
            Err(e) => self.refuse(app, &e),
        }
    }

    /// The open note field under its card (HL13).
    fn note_ui(&mut self, ui: &mut Ui, rect: Rect, app: &mut AppState, reg: &Registry) {
        let Some(mut ed) = self.note_editor.take() else {
            return;
        };
        let g = &app.doc.project.graph;
        let Some(n) = g.nodes.get(&ed.node) else {
            return;
        };
        let spec = reg.spec(&n.type_id);
        let card_rect = self.previews.modes().card_rect(ed.node, n, spec);
        let card = self.view.rect_to_screen(rect, card_rect);
        match ed.show(ui, note::field_pos(card, self.view.zoom)) {
            NoteOutcome::Open => self.note_editor = Some(ed),
            NoteOutcome::Cancel => {}
            NoteOutcome::Done(tx) => {
                if let Some(tx) = tx {
                    app.history.seal();
                    app.queue(Action::Apply(tx));
                }
            }
        }
    }

    fn rename_ui(&mut self, ui: &mut Ui, rect: Rect, app: &mut AppState) {
        let Some((id, mut text)) = self.renaming.take() else {
            return;
        };
        let Some(f) = frames::load(&app.doc.project)
            .into_iter()
            .find(|f| f.id == id)
        else {
            return;
        };
        let r = self.view.rect_to_screen(rect, f.rect);
        let at = r.min + vec2(4.0, 2.0);
        let mut done = false;
        let mut cancel = false;
        egui::Area::new(egui::Id::unique("terrane-graph-frame-rename"))
            .order(egui::Order::Foreground)
            .fixed_pos(at)
            .show(ui.ctx(), |ui| {
                let resp = ui.add(egui::TextEdit::singleline(&mut text).desired_width(200.0));
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response("Frame title", HitRole::TextField, &resp)
                        .with_value(text.clone()),
                );
                if !resp.has_focus() && !resp.lost_focus() {
                    resp.request_focus();
                }
                let (enter, esc) =
                    ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                done = enter || resp.lost_focus();
                cancel = esc;
            });
        if cancel {
            return;
        }
        if done {
            if !text.trim().is_empty()
                && text.trim() != f.title
                && let Some(tx) = frames::rename_frame(&app.doc.project, id, &text)
            {
                app.history.seal();
                app.queue(Action::Apply(tx));
            }
            return;
        }
        self.renaming = Some((id, text));
    }

    // ---- painting

    fn paint(&mut self, ui: &Ui, rect: Rect, app: &AppState, reg: &Registry) {
        let t = tokens(ui.ctx());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, t.canvas);
        self.paint_grid(&painter, rect, &t);
        let g = &app.doc.project.graph;
        let cards = self.cards(rect, g, reg);
        let mut stats = DrawStats {
            text: self.view.show_text(),
            ..DrawStats::default()
        };
        // frames under everything
        for f in frames::load(&app.doc.project) {
            self.paint_frame(ui, &painter, rect, &t, &f);
        }
        // wires
        let hover = ui.ctx().pointer_hover_pos().filter(|p| rect.contains(*p));
        let hover_wire = match (&self.gesture, hover) {
            (Gesture::None, Some(p)) => self.wire_at(rect, app, p),
            (Gesture::Move { start, .. }, Some(p)) if start.len() == 1 => start
                .keys()
                .next()
                .filter(|n| {
                    !g.edges
                        .iter()
                        .any(|e| e.from.node == **n || e.to.node == **n)
                })
                .and_then(|n| self.wire_under_node(rect, app, *n, p)),
            _ => None,
        };
        let segs = self.view.wire_segments();
        let width = (metrics::WIRE * self.view.zoom.max(0.75)).max(1.0);
        for e in &g.edges {
            let (Some(a), Some(b)) = (
                self.port_screen(rect, g, reg, &e.from, Side::Out),
                self.port_screen(rect, g, reg, &e.to, Side::In),
            ) else {
                continue;
            };
            let dx = (b.x - a.x).abs() * 0.5 + 30.0;
            if !Rect::from_two_pos(a, b)
                .expand2(vec2(dx, 0.0))
                .intersects(rect)
            {
                continue;
            }
            let kind = ops::port_kind(g, reg, &e.from, Side::Out).unwrap_or(PortKind::Height);
            let mut col = model::kind_color(&t, kind);
            let sel = app.selection.edges().contains(e)
                || app.selection.contains(e.from.node)
                || app.selection.contains(e.to.node);
            let mut w = width;
            if hover_wire.as_ref() == Some(e) {
                w *= 2.0;
            }
            if sel {
                w += 1.0;
            } else {
                col = col.gamma_multiply(0.85);
            }
            painter.add(Shape::line(
                view::wire_points(a, b, segs),
                Stroke::new(w, col),
            ));
            stats.wires += 1;
        }
        self.paint_hidden_links(&painter, rect, &t, app, reg);
        // cards
        let adapters = ops::adapters(g, reg);
        for c in cards.iter().filter(|c| c.visible) {
            let Some(n) = g.nodes.get(&c.id) else {
                continue;
            };
            let adapter = adapters.contains(&c.id);
            stats.ports += self.paint_card(
                ui,
                &painter,
                rect,
                &t,
                app,
                c,
                n,
                adapter,
                &mut stats.titles,
            );
            stats.nodes += 1;
        }
        // the gesture on top
        match &self.gesture {
            Gesture::Box { start, .. } => {
                if let Some(p) = hover.or_else(|| ui.ctx().pointer_latest_pos()) {
                    let r = Rect::from_two_pos(*start, p);
                    painter.rect_filled(r, 0.0, t.selection_tint());
                    painter.rect_stroke(r, 0.0, Stroke::new(1.0, t.accent), StrokeKind::Inside);
                }
            }
            Gesture::Wire {
                anchor, side, kind, ..
            } => {
                let p = ui.ctx().pointer_latest_pos().unwrap_or(rect.center());
                if let Some(a) = self.port_screen(rect, g, reg, anchor, *side) {
                    let (from, to) = match side {
                        Side::Out => (a, p),
                        Side::In => (p, a),
                    };
                    // feedback on the port under the pointer
                    let target = self.hit(rect, app, p);
                    let (col, msg) = self.wire_feedback(&t, app, reg, anchor, *side, &target);
                    let col = col.unwrap_or(model::kind_color(&t, *kind));
                    painter.add(Shape::line(
                        view::wire_points(from, to, 16),
                        Stroke::new(width + 0.5, col),
                    ));
                    if let Some(m) = msg {
                        painter.text(
                            p + vec2(14.0, -14.0),
                            Align2::LEFT_BOTTOM,
                            m,
                            TextRole::Caption.font(),
                            t.status_text(Status::Error),
                        );
                    }
                }
            }
            _ => {}
        }
        let empty_text = !app.prefs.ui.graph_hints;
        self.paint_overlay(&painter, rect, &t, g.nodes.len(), empty_text);
        self.stats = stats;
    }

    /// The hidden links of Send and Receive nodes (HL14): a dashed line from a Send to each of
    /// its Receive nodes while either end is selected.
    fn paint_hidden_links(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        app: &AppState,
        reg: &Registry,
    ) {
        let g = &app.doc.project.graph;
        for e in links::hidden_edges(g) {
            let shown = app.selection.contains(e.from.node) || app.selection.contains(e.to.node);
            let (Some(a), Some(b)) = (
                self.port_screen(rect, g, reg, &e.from, Side::Out),
                g.nodes.get(&e.to.node).map(|n| {
                    let r = self
                        .previews
                        .modes()
                        .card_rect(e.to.node, n, reg.spec(&n.type_id));
                    self.view.to_screen(rect, [r[0], (r[1] + r[3]) * 0.5])
                }),
            ) else {
                continue;
            };
            if !shown || !Rect::from_two_pos(a, b).intersects(rect) {
                continue;
            }
            let stroke = Stroke::new(metrics::WIRE, model::kind_color(t, PortKind::Height));
            let pts = view::wire_points(a, b, self.view.wire_segments());
            painter.extend(Shape::dashed_line(
                &pts,
                stroke,
                HIDDEN_LINK_DASH,
                HIDDEN_LINK_GAP,
            ));
        }
    }

    /// The colour and message for a wire dragged over `target`.
    fn wire_feedback(
        &self,
        t: &Tokens,
        app: &AppState,
        reg: &Registry,
        anchor: &PortRef,
        side: Side,
        target: &Hit,
    ) -> (Option<Color32>, Option<String>) {
        let g = &app.doc.project.graph;
        let plan = match (target, side) {
            (
                Hit::Port {
                    node,
                    side: Side::In,
                    port,
                    ..
                },
                Side::Out,
            ) => ops::plan_connect(g, reg, anchor, &PortRef::new(*node, port)),
            (
                Hit::Port {
                    node,
                    side: Side::Out,
                    port,
                    ..
                },
                Side::In,
            ) => ops::plan_connect(g, reg, &PortRef::new(*node, port), anchor),
            _ => return (None, None),
        };
        match plan {
            Ok(p) if p.converted.is_some() => (Some(t.warn), Some("Adds a Convert node".into())),
            Ok(_) => (Some(t.ok), None),
            Err(e) if e.starts_with("These ports") => (None, None),
            Err(e) => (Some(t.error), Some(e)),
        }
    }

    fn paint_grid(&self, painter: &egui::Painter, rect: Rect, t: &Tokens) {
        let mut step = metrics::DOT_GRID * self.view.zoom;
        while step < 16.0 {
            step *= 2.0;
        }
        let off_x = (-self.view.pan.x * self.view.zoom).rem_euclid(step);
        let off_y = (-self.view.pan.y * self.view.zoom).rem_euclid(step);
        let mut y = rect.top() + off_y;
        let mut shapes = Vec::new();
        while y < rect.bottom() {
            let mut x = rect.left() + off_x;
            while x < rect.right() {
                shapes.push(Shape::rect_filled(
                    Rect::from_center_size(pos2(x, y), vec2(1.5, 1.5)),
                    0.0,
                    t.dot_grid,
                ));
                x += step;
            }
            y += step;
        }
        painter.extend(shapes);
    }

    fn paint_frame(&self, ui: &Ui, painter: &egui::Painter, rect: Rect, t: &Tokens, f: &FrameDoc) {
        let r = self.view.rect_to_screen(rect, f.rect);
        if !r.intersects(rect) {
            return;
        }
        let z = self.view.zoom;
        let radius = CornerRadius::same(metrics::RADIUS_SURFACE);
        painter.rect_filled(r, radius, t.panel.gamma_multiply(0.5));
        painter.rect_stroke(r, radius, Stroke::new(1.0, t.separator), StrokeKind::Inside);
        let title = Rect::from_min_size(r.min, vec2(r.width(), frames::TITLE_H * z));
        painter.rect_filled(
            title,
            CornerRadius {
                nw: metrics::RADIUS_SURFACE,
                ne: metrics::RADIUS_SURFACE,
                sw: 0,
                se: 0,
            },
            t.panel,
        );
        if self.view.show_text() {
            painter.text(
                title.left_center() + vec2(8.0 * z, 0.0),
                Align2::LEFT_CENTER,
                &f.title,
                FontId::new(metrics::TEXT_LABEL * z, fonts::family(Weight::Medium)),
                t.text_secondary,
            );
        }
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(f.title.clone(), HitRole::Row, title.intersect(rect))
                .with_value(format!("frame {}", f.id))
                .with_pane(PANE),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_card(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        app: &AppState,
        c: &Card,
        n: &terrane_core::graph::NodeDoc,
        adapter: bool,
        titles: &mut usize,
    ) -> usize {
        let z = self.view.zoom;
        let r = self.view.rect_to_screen(rect, c.rect);
        let selected = app.selection.contains(c.id);
        // level of detail: square corners below 50 % (cheaper to tessellate, not visible)
        let rad = if self.view.show_text() {
            metrics::RADIUS_SURFACE
        } else {
            0
        };
        let radius = CornerRadius::same(rad);
        painter.rect_filled(r, radius, t.card);
        let border = if selected {
            Stroke::new(metrics::FOCUS_RING, t.accent)
        } else {
            Stroke::new(metrics::BORDER, t.control_border)
        };
        let cat = c.spec.map_or("", |s| s.category);
        let bar = Rect::from_min_size(
            r.min,
            vec2(r.width(), metrics::CATEGORY_BAR * z.max(MIN_CHROME_ZOOM)),
        );
        painter.rect_filled(
            bar,
            CornerRadius {
                nw: rad,
                ne: rad,
                sw: 0,
                se: 0,
            },
            model::category_color(t, cat),
        );
        if n.bypass {
            painter.rect_filled(r, radius, t.canvas.gamma_multiply(0.45));
        }
        let (word, status) = self.status(app, c, n);
        let title = n
            .label
            .clone()
            .or_else(|| c.spec.map(|s| s.label.to_string()))
            .unwrap_or_else(|| n.type_id.clone());
        let show_text = self.view.show_text();
        if show_text {
            let head = Rect::from_min_size(r.min, vec2(r.width(), model::HEADER_H * z));
            let tf = FontId::new(metrics::TEXT_LABEL * z, fonts::family(Weight::SemiBold));
            let tr = painter.text(
                head.left_center() + vec2(8.0 * z, 1.0 * z),
                Align2::LEFT_CENTER,
                &title,
                tf,
                t.text,
            );
            // the drawn title (HA2: scripts check that titles are readable after frame all);
            // registered before the card so a label target still finds the card
            let tr = tr.intersect(rect);
            if tr.is_positive() {
                *titles += 1;
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::new(title.clone(), HitRole::Label, tr)
                        .with_node(c.id.0)
                        .with_value("title")
                        .with_pane(PANE),
                );
            }
            if let Some(w) = &word {
                let col = status.map_or(t.text_secondary, |s| t.status_text(s));
                painter.text(
                    head.right_center() - vec2(8.0 * z, -z),
                    Align2::RIGHT_CENTER,
                    w,
                    FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Medium)),
                    col,
                );
            }
            // info line: category or adapter mark, resolution chip, time
            let info_y = r.bottom() - (model::INFO_H * 0.5 + 2.0) * z;
            let mut x = r.left() + 8.0 * z;
            let small = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular));
            if adapter {
                let g = painter.layout_no_wrap("Adapter".into(), small.clone(), t.accent_text);
                let chip = Rect::from_min_size(
                    pos2(x, info_y - g.size().y / 2.0 - 1.0),
                    g.size() + vec2(8.0 * z, 2.0),
                );
                painter.rect_stroke(
                    chip,
                    metrics::RADIUS_CONTROL,
                    Stroke::new(1.0, t.accent),
                    StrokeKind::Inside,
                );
                painter.galley(chip.min + vec2(4.0 * z, 1.0), g, t.accent_text);
                x = chip.right() + 6.0 * z;
            } else {
                let g = painter.layout_no_wrap(
                    if cat.is_empty() {
                        "Unknown".into()
                    } else {
                        cat_word(cat)
                    },
                    small.clone(),
                    t.text_secondary,
                );
                let w = g.size().x;
                painter.galley(pos2(x, info_y - g.size().y / 2.0), g, t.text_secondary);
                x += w + 6.0 * z;
            }
            if let Some(ch) = links::channel(n) {
                x = channel_chip(painter, pos2(x, info_y), z, &small, t, ch);
            }
            if let Some(res) = n.override_res {
                let g = painter.layout_no_wrap(res_chip(res), small.clone(), t.text_secondary);
                let chip = Rect::from_min_size(
                    pos2(x, info_y - g.size().y / 2.0 - 1.0),
                    g.size() + vec2(8.0 * z, 2.0),
                );
                painter.rect_stroke(
                    chip,
                    metrics::RADIUS_CONTROL,
                    Stroke::new(1.0, t.control_border),
                    StrokeKind::Inside,
                );
                painter.galley(chip.min + vec2(4.0 * z, 1.0), g, t.text_secondary);
            }
            if let Some(timing) = app.bridge.node_status(c.id).and_then(CardTiming::of) {
                card_timing::paint(
                    ui,
                    painter,
                    pos2(r.right() - 8.0 * z, info_y),
                    z,
                    &timing,
                    c.id,
                );
            }
            let editing = self.note_editor.as_ref().is_some_and(|e| e.node == c.id);
            if let Some(text) = n.note.as_deref().filter(|_| !editing) {
                note::paint(ui, painter, r, z, text, c.id);
            }
            if self.previews.modes().get(c.id).is_some() {
                let area = self
                    .view
                    .rect_to_screen(rect, card_preview::preview_rect(c.rect));
                card_preview::paint(ui, painter, t, area, z, c.id, self.previews.shown(c.id));
            }
        } else if let Some(s) = status {
            // a status dot at low zoom (the word is in the tooltip and the dump)
            painter.circle_filled(
                r.right_top() + vec2(-6.0, 8.0) * z.max(MIN_CHROME_ZOOM),
                3.0,
                t.status_color(s),
            );
        }
        painter.rect_stroke(r, radius, border, StrokeKind::Inside);
        // AccessKit: one node per drawn card (no-op unless AccessKit is on)
        let vr = r.intersect(rect);
        let status_word = word.clone().unwrap_or_else(|| "Idle".into());
        ui.ctx()
            .accesskit_node_builder(egui::Id::unique(("terrane-graph-node", c.id.0)), |b| {
                b.set_role(egui::accesskit::Role::Button);
                b.set_label(format!("{title} node"));
                b.set_value(status_word.clone());
                b.set_selected(selected);
                b.set_bounds(egui::accesskit::Rect {
                    x0: f64::from(vr.min.x),
                    y0: f64::from(vr.min.y),
                    x1: f64::from(vr.max.x),
                    y1: f64::from(vr.max.y),
                });
            });
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(title, HitRole::Node, r.intersect(rect))
                .with_node(c.id.0)
                .with_selected(selected)
                .with_value(word.unwrap_or_else(|| "Idle".into()))
                .with_pane(PANE),
        );
        // ports
        let Some(spec) = c.spec else { return 0 };
        let mut count = 0;
        let pr = (metrics::PORT * 0.5 * z.max(MIN_CHROME_ZOOM)).max(3.0);
        let g = &app.doc.project.graph;
        for side in [Side::In, Side::Out] {
            for (i, p) in model::ports(spec, side).iter().enumerate() {
                let centre = self.view.to_screen(rect, model::port_pos(n.pos, side, i));
                let wired = g.edges.iter().any(|e| match side {
                    Side::In => e.to.node == c.id && e.to.port == p.id,
                    Side::Out => e.from.node == c.id && e.from.port == p.id,
                });
                paint_port(
                    painter,
                    centre,
                    pr,
                    model::kind_color(t, p.kind),
                    model::shape(p.kind),
                    wired,
                    t.card,
                );
                if show_text {
                    let (anchor, off) = match side {
                        Side::In => (Align2::LEFT_CENTER, vec2(10.0 * z, 0.0)),
                        Side::Out => (Align2::RIGHT_CENTER, vec2(-10.0 * z, 0.0)),
                    };
                    let label = if p.required && !wired && side == Side::In {
                        format!("{} *", p.label)
                    } else {
                        p.label.to_string()
                    };
                    painter.text(
                        centre + off,
                        anchor,
                        label,
                        FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular)),
                        t.text_secondary,
                    );
                }
                let hit = Rect::from_center_size(centre, Vec2::splat(metrics::MIN_TARGET));
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::new(p.label, HitRole::Port, hit)
                        .with_node(c.id.0)
                        .with_port(port_target(side, p.id))
                        .with_value(format!(
                            "{} {}",
                            match side {
                                Side::In => "input",
                                Side::Out => "output",
                            },
                            model::kind_word(p.kind)
                        ))
                        .with_pane(PANE),
                );
                count += 1;
            }
        }
        count
    }

    /// The header word of a node and its status colour (plan 4 header states).
    fn status(
        &self,
        app: &AppState,
        c: &Card,
        n: &terrane_core::graph::NodeDoc,
    ) -> (Option<String>, Option<Status>) {
        if c.spec.is_none() {
            return (Some("Unknown".into()), Some(Status::Error));
        }
        let st = app.bridge.node_status(c.id).map(|s| &s.state);
        if let Some(NodeState::Error(_)) = st {
            return (Some("Error".into()), Some(Status::Error));
        }
        if let Some(NodeState::Blocked(_)) = st {
            return (Some("Blocked".into()), Some(Status::Warning));
        }
        if n.bypass {
            return (Some("Bypassed".into()), None);
        }
        if self.issues.1.contains_key(&c.id) {
            return (Some("Needs input".into()), Some(Status::Warning));
        }
        if app.pinned.as_ref().is_some_and(|p| p.node == c.id) {
            return (Some("Pinned".into()), Some(Status::Info));
        }
        match st {
            Some(NodeState::Computing) => (Some("Computing".into()), Some(Status::Info)),
            Some(NodeState::Stale) => (Some("Stale".into()), Some(Status::Warning)),
            Some(NodeState::Cancelled) => (Some("Cancelled".into()), Some(Status::Warning)),
            Some(NodeState::Cached) => (Some("Cached".into()), Some(Status::Ok)),
            Some(NodeState::Done) => {
                let viewed = app.viewed.as_ref().is_some_and(|p| p.node == c.id);
                (
                    Some(if viewed { "Viewed" } else { "OK" }.into()),
                    Some(Status::Ok),
                )
            }
            _ => (None, None),
        }
    }

    /// The node count, the zoom and the port legend; on an empty graph without the Start here
    /// card (`empty_text`), the line that says how to add a node.
    fn paint_overlay(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        nodes: usize,
        empty_text: bool,
    ) {
        // top right: count and zoom (plan 4: "7 nodes · Zoom 100 %")
        let s = format!(
            "{nodes} node{} \u{b7} Zoom {} %",
            if nodes == 1 { "" } else { "s" },
            self.view.percent()
        );
        painter.text(
            rect.right_top() + vec2(-12.0, 10.0),
            Align2::RIGHT_TOP,
            s,
            TextRole::Caption.font(),
            t.text_secondary,
        );
        // bottom left: port legend (colour is never the only signal: the shapes match)
        let mut x = rect.left() + 12.0;
        let y = rect.bottom() - 14.0;
        let g = painter.layout_no_wrap("Ports:".into(), TextRole::Caption.font(), t.text_secondary);
        let w = g.size().x;
        painter.galley(pos2(x, y - g.size().y / 2.0), g, t.text_secondary);
        x += w + 8.0;
        for k in [
            PortKind::Height,
            PortKind::Mask,
            PortKind::Color,
            PortKind::Path,
            PortKind::Points,
        ] {
            paint_port(
                painter,
                pos2(x + 4.0, y),
                4.0,
                model::kind_color(t, k),
                model::shape(k),
                true,
                t.canvas,
            );
            let g = painter.layout_no_wrap(
                model::kind_word(k).to_lowercase(),
                TextRole::Caption.font(),
                t.text_secondary,
            );
            let w = g.size().x;
            painter.galley(pos2(x + 12.0, y - g.size().y / 2.0), g, t.text_secondary);
            x += w + 24.0;
        }
        if empty_text && self.quick_add.is_none() && nodes == 0 {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Press Tab or double-click to add a node",
                TextRole::Body.font(),
                t.text_secondary,
            );
        }
    }

    /// Publish the canvas state for scripts (`/panels/graph/...`).
    fn publish(&self, cx: &mut AppCtx<'_>) {
        let adapters: Vec<u64> = ops::adapters(&cx.app.doc.project.graph, cx.app.registry())
            .into_iter()
            .map(|n| n.0)
            .collect();
        let g = &cx.app.doc.project.graph;
        let notes: serde_json::Map<String, serde_json::Value> = g
            .nodes
            .iter()
            .filter_map(|(id, n)| Some((id.0.to_string(), json!(n.note.as_ref()?))))
            .collect();
        let selected_params = cx
            .app
            .selection
            .primary()
            .and_then(|id| g.nodes.get(&id))
            .map(|n| serde_json::to_value(&n.params).unwrap_or_default());
        let v = json!({
            "zoom": self.view.percent(),
            "pan": [self.view.pan.x, self.view.pan.y],
            "gesture": self.gesture.name(),
            "quick_add": self.quick_add.as_ref().map(|q| q.query.clone()),
            "drawn": {
                "nodes": self.stats.nodes,
                "wires": self.stats.wires,
                "ports": self.stats.ports,
                "text": self.stats.text,
            },
            "frames": frames::load(&cx.app.doc.project).len(),
            "viewed": cx.app.viewed.as_ref().map(|p| p.node.0),
            "pinned": cx.app.pinned.as_ref().map(|p| p.node.0),
            "adapters": adapters,
            "message": self.message,
            "framed": self.framed().map(|f| match f {
                Framed::Fits => "fits",
                Framed::Larger => "larger",
            }),
            "notice": self.notice(),
            "titles": self.stats.titles,
            "param_clipboard": self.params_clip.as_ref().map(|c| c.type_id.clone()),
            "note_editing": self.note_editor.as_ref().map(|e| e.node.0),
            "notes": notes,
            "selected_params": selected_params,
            "card_previews": self.previews.probe(),
            "hints": {
                "on": cx.app.prefs.ui.graph_hints,
                "start_card": self.hints.start_card,
                "chips": self.hints.chips,
                "tooltip": self.hints.tooltip,
            },
            "ui_ms": self.timer.last(),
            "ui_ms_median": self.timer.median(),
        });
        cx.ext.get_or_default::<ScriptProbes>().set("graph", v);
    }
}

impl Panel for GraphPanel {
    fn id(&self) -> PanelId {
        PANEL_ID
    }

    fn title(&self) -> &str {
        "Graph"
    }

    fn slot(&self) -> Slot {
        Slot::Editor
    }

    fn shortcut(&self) -> Option<&str> {
        Some("Ctrl 1")
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        self.canvas_ui(ui, cx.app);
        self.publish(cx);
        // HA2: the status bar says when frame all could not fit the graph at the title zoom
        let pass = ui.ctx().cumulative_pass_nr();
        if cx
            .ext
            .get_or_default::<StatusNotices>()
            .post(PANEL_ID, self.notice(), pass)
        {
            cx.requests.repaint = true;
        }
        if !matches!(self.gesture, Gesture::None) || self.quick_add.is_some() {
            cx.requests.repaint = true;
        }
    }
}

/// What the graph's context menu shows enabled or checked for its target.
struct MenuState {
    has_selection: bool,
    can_paste: bool,
    has_note: bool,
    can_paste_params: bool,
    preview_mode: Option<PreviewMode>,
    /// The Add next entries of the graph hints for the menu's node.
    next: Vec<NextChip>,
}

/// The items of the context menu of `target`; an item of a submenu that is clicked is put in
/// `sub`.
fn fill_menu(
    m: &mut terrane_ui_kit::widgets::context_menu::MenuUi<'_>,
    target: &Hit,
    state: &MenuState,
    sub: &mut Option<String>,
) {
    match target {
        Hit::Node(_) | Hit::Port { .. } => node_menu(m, state, sub),
        Hit::Wire(_) => {
            m.item("Insert Node", None);
            m.destructive("Delete", Some("Delete"));
        }
        Hit::FrameTitle(_) => {
            m.item("Rename", None);
            m.item("Fit to nodes", None);
            m.destructive("Delete frame", None);
        }
        Hit::Canvas => {
            m.item("Add Node", Some("Tab"));
            if state.can_paste {
                m.item("Paste", Some("Ctrl+V"));
            } else {
                m.disabled("Paste", Some("Ctrl+V"));
            }
            m.item("Tidy", Some("Ctrl+L"));
            m.item("Frame All", Some("F"));
            if state.has_selection {
                m.item("Add frame", None);
            }
        }
    }
}

/// The items of a node's context menu; a clicked Add next entry is put in `sub`.
fn node_menu(
    m: &mut terrane_ui_kit::widgets::context_menu::MenuUi<'_>,
    state: &MenuState,
    sub: &mut Option<String>,
) {
    if !state.next.is_empty() {
        let r = m.ui().menu_button(hints::ADD_NEXT_MENU, |ui| {
            for c in &state.next {
                let r = ui.add(MenuItem::new(c.label));
                HitRegistry::register(
                    ui.ctx(),
                    HitEntry::from_response(c.name(), HitRole::MenuItem, &r).with_value(c.type_id),
                );
                if r.clicked() {
                    *sub = Some(c.name());
                    ui.close();
                }
            }
        });
        let ctx = m.ui().ctx().clone();
        HitRegistry::register(
            &ctx,
            HitEntry::from_response(hints::ADD_NEXT_MENU, HitRole::MenuItem, &r.response),
        );
        m.separator();
    }
    m.item("View", Some("Double-click"));
    m.item("Pin", Some("Ctrl+P"));
    m.item("Bypass", Some("Ctrl+E"));
    preview_menu(m, state.preview_mode);
    m.separator();
    m.item("Duplicate", Some("Ctrl+D"));
    m.item("Copy", Some("Ctrl+C"));
    m.item(REPLACE_ITEM, None);
    m.item(note::menu_item(state.has_note), None);
    m.item("Add frame", None);
    m.destructive("Delete", Some("Delete"));
    m.separator();
    m.item(COPY_PARAMS_ITEM, None);
    if state.can_paste_params {
        m.item(replace::PASTE_LABEL, None);
    } else {
        m.disabled(replace::PASTE_LABEL, None);
    }
    m.item("Reset", None);
    m.item("Help", Some("F1"));
}

/// The card menu's Card preview check item and, while it is on, the five modes (HL19).
fn preview_menu(
    m: &mut terrane_ui_kit::widgets::context_menu::MenuUi<'_>,
    mode: Option<PreviewMode>,
) {
    let label = card_preview::MENU_ITEM;
    m.add(MenuItem::new(label).checked(mode.is_some()), label);
    if let Some(mode) = mode {
        for each in PreviewMode::ALL {
            m.add(
                MenuItem::new(each.label()).checked(each == mode),
                each.label(),
            );
        }
    }
}

/// Paint a port marker.
pub fn paint_port(
    painter: &egui::Painter,
    c: Pos2,
    r: f32,
    col: Color32,
    shape: PortShape,
    filled: bool,
    hole: Color32,
) {
    let fill = if filled { col } else { hole };
    let stroke = Stroke::new(1.5, col);
    match shape {
        PortShape::Circle => {
            painter.circle_filled(c, r, fill);
            painter.circle_stroke(c, r, stroke);
        }
        PortShape::Ring => {
            painter.circle_filled(c, r, hole);
            painter.circle_stroke(c, r, stroke);
            if filled {
                painter.circle_filled(c, r * 0.4, col);
            }
        }
        PortShape::DoubleRing => {
            painter.circle_filled(c, r, fill);
            painter.circle_stroke(c, r, stroke);
            painter.circle_stroke(c, r * 0.5, Stroke::new(1.0, hole));
        }
        PortShape::Square => {
            let q = Rect::from_center_size(c, Vec2::splat(r * 1.7));
            painter.rect_filled(q, 1.0, fill);
            painter.rect_stroke(q, 1.0, stroke, StrokeKind::Inside);
        }
        PortShape::Diamond => {
            let pts = vec![
                c + vec2(0.0, -r * 1.2),
                c + vec2(r * 1.2, 0.0),
                c + vec2(0.0, r * 1.2),
                c + vec2(-r * 1.2, 0.0),
            ];
            painter.add(Shape::convex_polygon(pts, fill, stroke));
        }
        PortShape::Triangle => {
            let pts = vec![c + vec2(-r, -r), c + vec2(r, 0.0), c + vec2(-r, r)];
            painter.add(Shape::convex_polygon(pts, fill, stroke));
        }
    }
}

/// The HitRegistry port name of a port: `in:<id>` or `out:<id>` (a node may have an input and
/// an output with the same id). Script target: `{"node": 3, "port": "out:height"}`.
pub fn port_target(side: Side, id: &str) -> String {
    match side {
        Side::In => format!("in:{id}"),
        Side::Out => format!("out:{id}"),
    }
}

/// The word of a pack category ("landform" -> "Landform").
fn cat_word(cat: &str) -> String {
    match model::category(cat) {
        Some(c) => c.label().to_string(),
        None => {
            let mut s = cat.replace('_', " ");
            if let Some(f) = s.get(0..1) {
                let up = f.to_uppercase();
                s.replace_range(0..1, &up);
            }
            s
        }
    }
}

/// Draws the channel name of a Send or Receive node as an outlined chip with its left edge at
/// `at.x`, centred on `at.y`; returns the x after it.
fn channel_chip(
    painter: &egui::Painter,
    at: Pos2,
    z: f32,
    font: &FontId,
    t: &Tokens,
    channel: &str,
) -> f32 {
    let g = painter.layout_no_wrap(channel.to_string(), font.clone(), t.text);
    let chip = Rect::from_min_size(
        pos2(at.x, at.y - g.size().y / 2.0 - 1.0),
        g.size() + vec2(8.0 * z, 2.0),
    );
    painter.rect_stroke(
        chip,
        metrics::RADIUS_CONTROL,
        Stroke::new(1.0, model::kind_color(t, PortKind::Height)),
        StrokeKind::Inside,
    );
    painter.galley(chip.min + vec2(4.0 * z, 1.0), g, t.text);
    chip.right() + 6.0 * z
}

/// The resolution chip of an override ("1K", "512").
pub fn res_chip(res: u32) -> String {
    if res >= 1024 && res.is_multiple_of(1024) {
        format!("{}K", res / 1024)
    } else {
        res.to_string()
    }
}

/// A node time for the info line.
pub fn format_ms(ms: f64) -> String {
    if ms >= 1000.0 {
        format!("{:.1} s", ms / 1000.0)
    } else {
        format!("{:.0} ms", ms.max(0.0))
    }
}

#[cfg(test)]
mod tests;
