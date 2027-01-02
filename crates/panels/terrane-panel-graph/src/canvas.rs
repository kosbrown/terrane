//! The graph canvas panel (plan 4 "Graph"): node cards with typed ports, Bezier wires, header
//! states, and the gestures: pan, zoom 25-200 %, box select, drag with snap, wire from a port,
//! drop a wire on empty canvas (filtered quick-add), drop a node on a wire, Tab quick-add,
//! double-click to view, Delete with auto-bridge, duplicate/copy/paste (A1's JSON clipboard),
//! tidy layout, frames, context menus, culling and level of detail. The card menu also has
//! Replace with..., Copy parameters, Paste parameters and the node note (HL13, [`crate::replace`]
//! and [`crate::note`]). **Card preview** shows a picture of the node's output in its card
//! (HL19, [`crate::card_preview`]); such a card is taller, everywhere its rectangle is used.
//!
//! Cards (workspace layout L5): the preview picture under the header, the port rows, the
//! folded row "+3 inputs, +2 outputs" that opens the ports a folded card does not show (a wire
//! held over a card opens it too), and the footer with the category and the time
//! ([`model::Layout`]). The header row above the canvas has the legend, the count and four
//! buttons ([`crate::header`]); the mini map is at the bottom right when it is on
//! ([`crate::minimap`]).
//!
//! The graph hints of Guide 2 ([`crate::hints`]; Help > Graph hints) add a Start here card on an
//! empty graph, "Connect to:" in port tooltips and the common chains first in the quick-add list
//! of a dropped wire. The [`suggest`] submodule adds the suggestions of a selected node: chips
//! under its card ([`crate::suggest_area`]), the same entries in the card menu, and ghost wires
//! to the ports that it can connect to. While a wire is dragged, the [`fit`] submodule marks the
//! ports that take it. A failed node says why on its card; the [`why`] submodule has that line and
//! the pop-up with all answers.
//!
//! Frame all (F, the canvas menu, opening a document) never zooms below the zoom where card
//! titles are drawn (HA2). A graph larger than the view at that zoom is shown around the viewed
//! node (else the selection, else its centre), and the status bar shows a notice (posted as a
//! [`StatusNotices`] message) that Ctrl - (pointer over the graph) zooms out further.
//!
//! The panel never edits the document itself: every change is an `Action` queued on the app
//! state (one undo step each; a drag is one coalesced step).

mod combine;
mod fit;
mod missing;
mod report;
mod suggest;
mod why;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::time::Instant;

use egui::{
    Align2, Color32, CornerRadius, FontId, Key, PointerButton, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use serde_json::json;
use terrane_app_core::action::Action;
use terrane_app_core::automation::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::edits::{Edit, FrameDoc, Transaction};
use terrane_app_core::engine_bridge::{Issue, NodeState};
use terrane_app_core::failure;
use terrane_app_core::guide::chains::Chains;
use terrane_app_core::layout::Maximized;
use terrane_app_core::menus::menu_pane;
use terrane_app_core::new_node_previews;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot, StatusNotices};
use terrane_app_core::state::AppState;
use terrane_app_core::wiring::{AUTO_CONNECT, AddRules, Group, GroupKind, Suggestion, Wiring};
use terrane_core::data::PortKind;
use terrane_core::graph::{Edge, GraphOp, NodeId, PortRef, links};
use terrane_core::params::Params;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::{self, TextRole, Weight};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::theme::graph_tokens;
use terrane_ui_kit::tokens::{Status, Tokens, metrics};
use terrane_ui_kit::widgets::context_menu::{
    self, context_menu_at, keyboard_requested, menu_chord_pressed,
};
use terrane_ui_kit::widgets::popup_menu::MenuItem;

use crate::card_preview::{self, CardPreviews, PreviewMode};
use crate::card_timing::{self, CardTiming};
use crate::frames;
use crate::header::{self, HeaderState, Pressed};
use crate::hints;
use crate::minimap::{self, MapCard};
use crate::model::{self, Geometry, Layout, PortShape, Side};
use crate::names;
use crate::no_output::{self, NoOutput};
use crate::note::{self, NoteEditor, NoteOutcome};
use crate::ops::{self, Pending};
use crate::perf::FrameTimer;
use crate::quick_add::{self, QuickAdd};
use crate::replace::{self, ParamClipboard};
use crate::route::{Route, Routes};
use crate::suggest_area::{self, LineAct};
use crate::tidy;
use crate::tint::Looks;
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
/// The card menu item of `graph.add_missing`.
const MISSING_ITEM: &str = "Add missing nodes";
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
    /// The folded row of a card ("+3 inputs, +2 outputs").
    Fold(NodeId),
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
    /// A press or drag in the mini map moves the view.
    Minimap,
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
            Gesture::Minimap => "minimap",
        }
    }
}

/// Per-frame geometry of a node.
struct Card {
    id: NodeId,
    spec: Option<&'static NodeSpec>,
    rect: [f32; 4],
    /// The layout of a visible card; an empty one for a card out of view (its `rect` is then a
    /// bound, not the card).
    layout: Rc<Layout>,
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

/// The problems of the nodes and what they were found in.
#[derive(Default)]
struct Issues {
    revision: Option<u64>,
    nodes: Vec<(NodeId, String, Params)>,
    edges: Vec<Edge>,
    found: BTreeMap<NodeId, Issue>,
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
    /// Whether the menu says "Why it failed" for its node. It stays as it was when the menu
    /// opened: a result that comes later must not move the items under the pointer.
    menu_failed: Option<bool>,
    /// The canvas took the keyboard focus for the menu, and gives it back when the menu closes.
    menu_focus: bool,
    renaming: Option<(u64, String)>,
    /// The values of Copy parameters (HL13).
    params_clip: Option<ParamClipboard>,
    /// The open note field (HL13).
    note_editor: Option<NoteEditor>,
    /// The card previews and their background job (HL19).
    previews: CardPreviews,
    issues: Issues,
    /// The colors of the cards.
    looks: RefCell<Looks>,
    /// The marks of the nodes that no Output uses.
    no_output: NoOutput,
    timer: FrameTimer,
    stats: DrawStats,
    message: Option<String>,
    gestures: u64,
    /// What the graph hints showed in the last frame (probe `/panels/graph/hints`).
    hints: HintsShown,
    /// Cards whose folded row the user opened.
    open: BTreeSet<NodeId>,
    /// The card under a held wire: it shows every port while the wire is over it.
    wire_hover: Option<NodeId>,
    /// Width of the canvas in the last frame (the header is as wide).
    canvas_w: f32,
    /// The legend is in the header (else at the bottom left of the canvas).
    legend_in_header: bool,
    /// The mini map in the last frame.
    map_shown: bool,
    /// The paths of the wires, for painting, clicks and dropped nodes.
    routes: Routes,
    /// The suggestions of the selected node and of the port under the pointer.
    suggest: suggest::Suggest,
    /// A new node whose "Missing:" line has no place: it gets a message with the buttons.
    no_place: Option<NodeId>,
    /// A wire on an input that has one already.
    combine: combine::CombineUi,
    /// The wire that the user drags, and where it fits.
    held: Option<fit::Held>,
    /// The open pop-up "Why it failed".
    why: Option<why::Why>,
    /// Where the drawn cards open it.
    why_targets: RefCell<why::Targets>,
    /// That message, its node and what its buttons do.
    message_of: Option<(u64, NodeId, Vec<LineAct>)>,
    /// "Choose file..." was pressed for this setting of a node, and the file browser is open for
    /// it.
    missing_file: Option<(NodeId, String)>,
    waiting_file: Option<(NodeId, String)>,
}

/// What the graph hints showed in a frame.
#[derive(Clone, Debug, Default, PartialEq)]
struct HintsShown {
    start_card: bool,
    /// The types of the Add next chips.
    chips: Vec<&'static str>,
    /// The form of the area under the card: "row" or "column".
    place: Option<&'static str>,
    /// The wires that are suggested for the selected node, also those without a chip.
    connect: Vec<String>,
    /// The Connect to and Connect from chips.
    connect_chips: Vec<String>,
    /// The wires that are drawn as ghosts.
    ghosts: Vec<String>,
    /// The line about what the selected node still needs.
    missing: Option<suggest_area::Line>,
    tooltip: Option<String>,
}

impl Default for GraphPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// The settings of a node for scripts. Of a long list only its length: this runs in every frame.
fn params_probe(p: &terrane_core::params::Params) -> serde_json::Value {
    use terrane_core::params::ParamValue;
    const MOST_ITEMS: usize = 100;
    let of = |v: &ParamValue| match v {
        ParamValue::List(items) if items.len() > MOST_ITEMS => json!({"items": items.len()}),
        _ => serde_json::to_value(v).unwrap_or_default(),
    };
    p.iter().map(|(id, v)| (id.to_string(), of(v))).collect()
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
            menu_failed: None,
            menu_focus: false,
            renaming: None,
            params_clip: None,
            note_editor: None,
            previews: CardPreviews::default(),
            issues: Issues::default(),
            looks: RefCell::default(),
            no_output: NoOutput::default(),
            timer: FrameTimer::new(),
            stats: DrawStats::default(),
            message: None,
            gestures: 0,
            hints: HintsShown::default(),
            open: BTreeSet::new(),
            wire_hover: None,
            canvas_w: 0.0,
            legend_in_header: false,
            map_shown: false,
            routes: Routes::default(),
            suggest: suggest::Suggest::default(),
            no_place: None,
            combine: combine::CombineUi::default(),
            held: None,
            why: None,
            why_targets: RefCell::default(),
            message_of: None,
            missing_file: None,
            waiting_file: None,
        }
    }

    /// The card geometry of the document: previews, wires, open cards, the card under a held
    /// wire and the tutorial's port.
    fn geo<'a>(&'a self, app: &'a AppState) -> Geometry<'a> {
        let modes = self.previews.modes();
        let geo = Geometry::new(&app.doc.project.graph, app.registry(), modes)
            .with_open(&self.open, self.wire_hover)
            .with_wanted(&app.ui.graph_ports);
        let Some(layouts) = self.routes.layouts(app, &self.open, modes) else {
            return geo;
        };
        let mut layouts = layouts.clone();
        // the card under a held wire is open here only
        if let Some(n) = self.wire_hover {
            layouts.remove(&n);
        }
        geo.with_layouts(layouts)
    }

    /// The cards whose folded row is open (probe `/panels/graph/open`).
    pub fn open_cards(&self) -> &BTreeSet<NodeId> {
        &self.open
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

    /// The paths of the wires of the last frame.
    pub fn routes(&self) -> &Routes {
        &self.routes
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
        self.canvas_w = rect.width();
        self.legend_in_header = rect.width() >= header::LEGEND_MIN_W;
        self.sync_document(app);
        let gesture = !matches!(self.gesture, Gesture::None);
        self.previews.update(ui.ctx(), app, gesture);
        self.take_forwarded(ui, rect, app);
        self.intercept_queue(ui, rect, app);
        self.update_routes(app);
        self.update_suggestions(app);
        if self.frame_all {
            self.frame_all_nodes(rect, app);
        }
        let reg = app.registry().clone();
        // a reveal of a node that is still being added waits for it
        if let Some(id) = app.ui.graph_reveal
            && app.doc.project.graph.nodes.contains_key(&id)
        {
            app.ui.graph_reveal = None;
            let with = std::mem::take(&mut app.ui.graph_reveal_with);
            if app.selection.contains(id) {
                // a node was added, maybe from another pane: the menu keys are for its card
                app.ui.used_canvas = Some("editor");
            }
            self.reveal_new(ui, rect, app, &reg, id, &with);
        }
        self.refresh_issues(app, &reg);
        self.refresh_no_output(ui, app, &reg);
        self.input(ui, rect, &resp, app, &reg);
        self.paint(ui, rect, app, &reg);
        self.end_choice(app);
        self.hints_ui(ui, rect, app, &reg);
        self.tooltip(ui, rect, &resp, app);
        self.context_menu(ui, rect, &resp, app, &reg);
        self.why_ui(ui, rect, app);
        report::ui(ui, rect, app);
        self.quick_add_ui(ui, rect, app, &reg);
        self.rename_ui(ui, rect, app);
        self.note_ui(ui, rect, app);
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
            self.why = None;
            self.open.clear();
        }
        let g = &app.doc.project.graph;
        self.open.retain(|id| g.nodes.contains_key(id));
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
                    let pending = Self::after_selection(app);
                    self.open_quick_add(rect, at, pending);
                }
                Action::Tidy => self.tidy(app, None),
                Action::AddFrame => self.add_frame(app),
                Action::WhyFailed => {
                    let node = app.selection.primary();
                    if let Some(n) = node.filter(|n| app.failure_of(*n).is_some()) {
                        self.reveal_node(rect, app, n);
                        self.open_why(n);
                    }
                }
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
                    let wires = app.selection.edges().iter().cloned();
                    let mut ops: Vec<GraphOp> = wires.map(GraphOp::Disconnect).collect();
                    terrane_app_core::wiring::clean_up(
                        &app.doc.project.graph,
                        app.registry(),
                        &mut ops,
                    );
                    let patch = terrane_core::graph::GraphPatch { ops };
                    let tx = Transaction::new("Delete wire").with(Edit::Graph(patch));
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
        let g = &app.doc.project.graph;
        let geo = self.geo(app);
        let card = |id: &NodeId| geo.rect_of(*id);
        // the frames too: their title bars sit above the cards
        let frames = frames::load(&app.doc.project);
        let b = model::bounds(
            g.nodes
                .keys()
                .filter_map(card)
                .chain(frames.iter().map(|f| f.rect))
                // a wire can pass above or below every card
                .chain(self.routes.lane_bounds()),
        );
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
        // the cards must have the heights that they have after this edit
        self.previews.read_modes(app);
        let frames = frames::load(&app.doc.project);
        let new = tidy::tidy_framed(&self.geo(app), only, &frames);
        let mut tx = Transaction::new("Tidy layout");
        if !new.moves.is_empty() {
            tx.push(Edit::MoveNodes(new.moves));
        }
        // the frames go with their nodes in the same step
        if let Some(f) = new.frames {
            tx.push(frames::store(&f));
        }
        if !tx.edits.is_empty() {
            app.history.seal();
            app.queue(Action::Apply(tx));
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
        if self.issues.revision == Some(rev) {
            return;
        }
        self.issues.revision = Some(rev);
        // while a card moves there is nothing new to check
        let g = &app.doc.project.graph;
        let nodes = g.nodes.iter().map(|(id, n)| (id, &n.type_id, &n.params));
        let checked = self.issues.nodes.iter();
        if self.issues.edges == g.edges && nodes.clone().eq(checked.map(|(i, t, p)| (i, t, p))) {
            return;
        }
        self.issues.edges.clone_from(&g.edges);
        self.issues.nodes = nodes
            .map(|(id, t, p)| (*id, t.clone(), p.clone()))
            .collect();
        self.issues.found.clear();
        for i in g.check(reg) {
            self.issues.found.entry(i.node).or_insert(Issue {
                node: Some(i.node),
                status: Status::Warning,
                text: i.msg,
                cause: i.cause,
            });
        }
    }

    /// Find the nodes that no Output uses, and draw again when a new mark has waited enough.
    fn refresh_no_output(&mut self, ui: &Ui, app: &AppState, reg: &Registry) {
        let now = ui.input(|i| i.time);
        let (document, revision) = (app.document_generation(), app.doc.revision());
        let g = &app.doc.project.graph;
        self.no_output.update(g, reg, document, revision, now);
        if let Some(s) = self.no_output.next(now) {
            let wait = std::time::Duration::from_secs_f64(s);
            ui.ctx().request_repaint_after(wait);
        }
    }

    // ---- geometry

    fn cards(&self, rect: Rect, geo: &Geometry<'_>, reg: &Registry) -> Vec<Card> {
        let vis = self.view.visible(rect);
        let out_of_view = Rc::new(Layout::default());
        // ports stick out by half a hit target
        let grown = |r: [f32; 4]| [r[0] - PORT_HIT, r[1], r[2] + PORT_HIT, r[3]];
        geo.graph()
            .nodes
            .iter()
            .map(|(id, n)| {
                let spec = reg.spec(&n.type_id);
                // a cheap bound first: most cards of a large graph are out of view
                let preview = self.previews.modes().get(*id).is_some();
                let tallest = model::max_height(spec, preview);
                let bound = [
                    n.pos[0],
                    n.pos[1],
                    n.pos[0] + model::CARD_W,
                    n.pos[1] + tallest,
                ];
                if !model::overlaps(grown(bound), vis) {
                    // for the small map
                    let usual = n.pos[1] + model::open_height(spec, preview);
                    return Card {
                        id: *id,
                        spec,
                        rect: [bound[0], bound[1], bound[2], usual],
                        layout: out_of_view.clone(),
                        visible: false,
                    };
                }
                let layout = geo.shared(*id, spec);
                let r = layout.rect(n.pos);
                Card {
                    id: *id,
                    spec,
                    rect: r,
                    layout,
                    visible: model::overlaps(grown(r), vis),
                }
            })
            .collect()
    }

    fn port_screen(&self, rect: Rect, geo: &Geometry<'_>, p: &PortRef, side: Side) -> Option<Pos2> {
        geo.port_pos(p, side).map(|c| self.view.to_screen(rect, c))
    }

    /// What is under the screen point `p`.
    pub fn hit(&self, rect: Rect, app: &AppState, p: Pos2) -> Hit {
        let reg = app.registry();
        let geo = self.geo(app);
        let cards = self.cards(rect, &geo, reg);
        // ports first (they stick out of the cards): the nearest within reach
        let mut best: Option<(f32, Hit)> = None;
        for c in cards.iter().filter(|c| c.visible) {
            let pos = [c.rect[0], c.rect[1]];
            for pl in &c.layout.ports {
                let side = pl.port.side;
                let d = self
                    .view
                    .to_screen(rect, c.layout.row_pos(pos, side, pl.row))
                    .distance(p);
                if d <= PORT_HIT && best.as_ref().is_none_or(|(b, _)| d < *b) {
                    best = Some((
                        d,
                        Hit::Port {
                            node: c.id,
                            side,
                            port: pl.port.id,
                            kind: pl.port.kind,
                        },
                    ));
                }
            }
        }
        if let Some((_, h)) = best {
            return h;
        }
        for c in cards.iter().rev().filter(|c| c.visible) {
            if self.view.rect_to_screen(rect, c.rect).contains(p) {
                let fold = c
                    .layout
                    .fold_rect([c.rect[0], c.rect[1]])
                    .map(|f| self.fold_target(rect, f));
                if fold.is_some_and(|f| f.contains(p)) {
                    return Hit::Fold(c.id);
                }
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

    /// Make the paths of the wires again if the cards or the wires changed. A lone card without
    /// wires that is being dragged is not in the way of any wire, so it can be dropped on one.
    fn update_routes(&mut self, app: &AppState) {
        let loose = match &self.gesture {
            Gesture::Move { start, .. } if start.len() == 1 => {
                start.keys().next().copied().filter(|n| !is_wired(app, *n))
            }
            _ => None,
        };
        self.routes
            .update(app, &self.open, self.previews.modes(), loose);
    }

    /// The screen points of the wire `r`.
    fn route_screen(&self, rect: Rect, r: &Route) -> Vec<Pos2> {
        r.polyline(self.view.wire_segments())
            .into_iter()
            .map(|p| self.view.to_screen(rect, p))
            .collect()
    }

    fn wire_at(&self, rect: Rect, app: &AppState, p: Pos2) -> Option<Edge> {
        let mut best: Option<(f32, &Edge)> = None;
        let [x, y] = self.view.to_canvas(rect, p);
        let reach = WIRE_HIT / self.view.zoom;
        for (e, r) in self.routes.wires_of(&app.doc.project.graph.edges) {
            let near = r.lines_near([x, y], reach).map(|line| {
                let line: Vec<Pos2> = line.into_iter().map(Pos2::from).collect();
                view::distance_to_polyline(pos2(x, y), &line)
            });
            let d = near.fold(f32::INFINITY, f32::min);
            if d <= reach && best.is_none_or(|(bd, _)| d < bd) {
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
        // or over the suggestions, which stand on it
        let over_area = self.over_suggestions(ui, rect);
        if let Some(hp) = resp.hover_pos().or(over_area) {
            if zoom != 1.0 {
                self.view.zoom_about(rect, hp, zoom);
            } else if scroll != Vec2::ZERO && self.quick_add.is_none() {
                self.view.pan_by(scroll);
            }
        }
        let pressed = |b| ui.input(|i| i.pointer.button_pressed(b));
        let pan_press = pressed(PointerButton::Middle)
            || pressed(PointerButton::Secondary)
            || (pressed(PointerButton::Primary) && space);
        if resp.is_pointer_button_down_on()
            || (over_area.is_some() && ui.input(|i| i.pointer.any_pressed()))
        {
            app.ui.used_canvas = Some("editor");
        }
        let press = ui
            .input(|i| i.pointer.press_origin())
            .unwrap_or(rect.center());
        // the card under a held wire opens, so every port of it can take the wire
        self.wire_hover = match &self.gesture {
            Gesture::Wire { anchor, .. } => ui
                .ctx()
                .pointer_latest_pos()
                .and_then(|p| self.open_card_at(rect, app, p, anchor.node)),
            _ => None,
        };
        // the mini map takes the presses and drags inside it
        let map = self.map_rect(app, rect);
        let in_map = |p: Pos2| map.is_some_and(|m| m.contains(p));
        // gesture start
        if resp.drag_started_by(PointerButton::Primary) && in_map(press) {
            self.gesture = Gesture::Minimap;
        } else if resp.drag_started_by(PointerButton::Middle)
            || resp.drag_started_by(PointerButton::Secondary)
            || (resp.drag_started_by(PointerButton::Primary) && space)
            || (over_area.is_some() && pan_press && matches!(self.gesture, Gesture::None))
        {
            self.gesture = Gesture::Pan;
        } else if resp.drag_started_by(PointerButton::Primary) {
            self.start_drag(rect, app, press, mods.shift || mods.command);
        }
        match &self.gesture {
            Gesture::Pan => {
                // from the pointer, not from `resp`: a pan can start on the suggestions
                let (delta, down) = ui.input(|i| (i.pointer.delta(), i.pointer.any_down()));
                self.view.pan_by(delta);
                if !down {
                    self.gesture = Gesture::None;
                }
            }
            Gesture::Move { .. } | Gesture::Frame { .. } => self.drag_update(rect, resp, app),
            Gesture::Wire { .. } => self.wire_edge_pan(ui, rect),
            Gesture::Minimap => {
                if let Some(p) = resp.interact_pointer_pos() {
                    self.map_move(rect, app, p);
                }
            }
            _ => {}
        }
        if resp.drag_stopped() {
            self.end_drag(ui, rect, resp, app, reg);
            self.wire_hover = None;
        }
        // a click in the mini map moves the view there, and nothing else
        let pointer = resp.interact_pointer_pos();
        if pointer.is_some_and(in_map) && (resp.clicked() || resp.secondary_clicked()) {
            if let Some(p) = pointer.filter(|_| resp.clicked()) {
                self.map_move(rect, app, p);
            }
            return;
        }
        // clicks
        if resp.clicked_by(PointerButton::Primary)
            && let Some(p) = resp.interact_pointer_pos()
        {
            let hit = self.hit(rect, app, p);
            let why = self.why_at(p, &hit);
            match hit {
                _ if let Some(n) = why.filter(|_| !mods.shift && !mods.command) => {
                    self.toggle_why(app, n);
                }
                Hit::Fold(n) => {
                    if !self.open.remove(&n) {
                        self.open.insert(n);
                    }
                    app.selection.select(n);
                }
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
            if let Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. } = &h
                && !app.selection.contains(*n)
            {
                app.selection.select(*n);
            }
            self.menu = Some(h);
            self.menu_failed = None;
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
            Hit::Node(n) | Hit::Fold(n) => {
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
                let geo = self.geo(app);
                let ids: Vec<NodeId> = g
                    .nodes
                    .iter()
                    .filter(|(id, n)| model::overlaps(geo.card_rect(**id, n), sel))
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
                    && !is_wired(app, n)
                    && let Some(w) = self.wire_under_node(rect, app, n, end)
                {
                    match ops::plan_insert_on_wire(&app.doc.project.graph, reg, n, &w) {
                        Ok(mut plan) => {
                            let g = &app.doc.project.graph;
                            ops::connect_masks(g, reg, &mut plan, n);
                            app.queue(Action::Apply(plan.into_tx().coalescing(key)));
                        }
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
            } => self.drop_wire(ui, rect, app, reg, anchor, side, detached, end),
            Gesture::Pan | Gesture::Minimap | Gesture::None => {}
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
        ui: &Ui,
        rect: Rect,
        app: &mut AppState,
        reg: &Registry,
        anchor: PortRef,
        side: Side,
        detached: Option<Edge>,
        end: Pos2,
    ) {
        let message = match (self.hit(rect, app, end), side) {
            (
                Hit::Port {
                    node,
                    side: Side::In,
                    port,
                    ..
                },
                Side::Out,
            ) => {
                let to = PortRef::new(node, port);
                return self.drop_on_input(ui, app, reg, anchor, to, detached);
            }
            (
                Hit::Port {
                    node,
                    side: Side::Out,
                    port,
                    ..
                },
                Side::In,
            ) => {
                let from = PortRef::new(node, port);
                return self.drop_on_input(ui, app, reg, from, anchor, None);
            }
            (Hit::Port { .. }, _) => "Connect an output to an input.",
            (Hit::Node(_) | Hit::Fold(_), _) => "Drop the wire on a port.",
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
                            let g = &app.doc.project.graph;
                            hints::suggested_types(g, reg, Chains::builtin(), &pending)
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
        self.refuse(app, message);
    }

    /// What a node added with Tab or Add Node connects to: the selected node. Without a
    /// selection it stays loose. While a lesson runs it is always loose: the lesson shows how to
    /// connect it.
    fn after_selection(app: &AppState) -> Pending {
        match app.selection.primary() {
            Some(n) if !app.ui.lesson_running => Pending::Node(n),
            _ => Pending::None,
        }
    }

    fn open_quick_add(&mut self, rect: Rect, at: Pos2, pending: Pending) {
        let pos = self.view.to_canvas(rect, at);
        self.quick_add = Some(QuickAdd::new(pos, at, pending));
    }

    /// The quick-add list; a picked node is added at the place where the list opened, and the
    /// view pans so that its card and the suggestions under it are in view (a wire dropped near the
    /// edge of the graph puts the card partly outside).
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
                let size = new_card_size(app, reg, type_id);
                let g = &app.doc.project.graph;
                let pos = self.add_pos(app, reg, &qa, size);
                let plan = ops::plan_add(g, reg, type_id, pos, &qa.pending);
                let start = ops::start_nodes(g, &qa.pending);
                if self.apply_add(app, reg, plan, type_id, start) {
                    self.reveal_added(app, rect, type_id, pos, true);
                }
            }
        }
    }

    /// Where a node from quick-add goes: the place where the list opened. A node after the
    /// selected one goes to the right of it when its card would cover another card there (Tab
    /// with the pointer still on the selected card).
    fn add_pos(&self, app: &AppState, reg: &Registry, qa: &QuickAdd, size: [f32; 2]) -> [f32; 2] {
        let Pending::Node(n) = qa.pending else {
            return qa.pos;
        };
        let g = &app.doc.project.graph;
        let geo = self.geo(app);
        let p = model::snap(qa.pos);
        let card = [p[0], p[1], p[0] + size[0], p[1] + size[1]];
        let covers = |(id, o): (&NodeId, &terrane_core::graph::NodeDoc)| {
            model::overlaps(geo.card_rect(*id, o), card)
        };
        if g.nodes.iter().any(covers) {
            hints::next_pos(g, reg, self.previews.modes(), n)
        } else {
            qa.pos
        }
    }

    /// Tooltips: a port says its kind and direction (and, with the graph hints on, the nodes it
    /// usually connects to), a node its status and any problem.
    fn tooltip(&mut self, ui: &Ui, rect: Rect, resp: &egui::Response, app: &AppState) {
        self.hints.tooltip = None;
        let idle = matches!(self.gesture, Gesture::None) && self.quick_add.is_none();
        let at = resp.hover_pos().filter(|_| idle);
        let hit = at.map(|p| self.hit(rect, app, p));
        self.hover_port(
            ui,
            match &hit {
                Some(Hit::Port {
                    node, side, port, ..
                }) => Some((*side, PortRef::new(*node, port))),
                _ => None,
            },
        );
        let Some(hit) = hit else { return };
        let text = match hit {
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
            // the pop-up has the same and more
            Hit::Node(_) if self.why.is_some() => return,
            Hit::Node(n) => {
                let status = app.bridge.node_status(n);
                let why = app.failure_of(n).map(|e| why::tooltip(&e));
                let problem = why.or_else(|| {
                    let issue = self.issues.found.get(&n)?;
                    let g = &app.doc.project.graph;
                    Some(failure::issue_text(g, app.registry(), issue))
                });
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
                let now = ui.input(|i| i.time);
                let no_output = self.no_output.shows(n, now);
                let no_output = no_output.then(|| no_output::HELP.to_string());
                let lines: Vec<String> = [problem, no_output, timing, note, preview]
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

    // ---- the view after an add

    /// Pan the view as little as possible so that the card of node `id` is in view (its top
    /// when the card is taller than the view).
    fn reveal_node(&mut self, rect: Rect, app: &AppState, id: NodeId) {
        if let Some(card) = self.geo(app).rect_of(id) {
            self.view.reveal(rect, card);
        }
    }

    /// Pan the view so that the head of a new card at `pos` (of `size`) is in view: its title,
    /// its picture and the first rows of ports, where the main input and output are. Only the
    /// head, so a tall card near the bottom does not push the cards above it out of the view.
    fn reveal_head(&mut self, rect: Rect, size: [f32; 2], pos: [f32; 2]) {
        let picture = size[1] - model::new_card_size(None, false)[1];
        let head = model::HEADER_H + picture.max(0.0) + model::PAD + 2.0 * model::ROW_H;
        let card = [pos[0], pos[1], pos[0] + size[0], pos[1] + size[1].min(head)];
        self.view.reveal(rect, card);
    }

    /// Commit a plan that adds a node, and select the node; false when the plan was refused.
    /// `start` are the nodes that its other inputs start to look from (`None`: a loose node).
    /// While a lesson runs, the node gets only its first wire.
    fn apply_add(
        &mut self,
        app: &mut AppState,
        reg: &Registry,
        plan: Result<ops::Plan, String>,
        type_id: &str,
        start: Option<Vec<NodeId>>,
    ) -> bool {
        match plan {
            Ok(mut plan) => {
                let rules = AddRules::of(app);
                let start = rules.start(&app.doc.project.graph, start);
                if let Some(start) = start.filter(|_| !app.ui.lesson_running) {
                    let g = &app.doc.project.graph;
                    let (added, text) = ops::connect_inputs(g, reg, &mut plan, &start, &rules);
                    app.ui.graph_reveal_with = added;
                    if let Some(text) = &text {
                        app.toast(Status::Info, text.clone());
                    }
                    self.message = text;
                }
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
        // the Menu key or Shift+F10 opens the card menu of the selected node. The canvas has no
        // Tab stop, so it takes the keys when no widget has the focus and the keys are for this
        // pane
        let has_keys = || {
            menu_pane(ui.ctx(), &app.ui) == Some("editor")
                || (resp.hovered() && app.ui.chosen_canvas().is_none())
        };
        if menu_chord_pressed(ui) && ui.memory(|m| m.focused().is_none()) && has_keys() {
            resp.request_focus();
            self.menu_focus = true;
        }
        if keyboard_requested(ui, resp) {
            self.menu = Some(app.selection.primary().map_or(Hit::Canvas, Hit::Node));
            self.menu_failed = None;
        }
        let target = self.menu.clone().unwrap_or(Hit::Canvas);
        let state = self.menu_state(&target, app, reg);
        let mut suggested = None;
        let mut combine = None;
        // from the keyboard the menu opens at the card
        let place = match &target {
            Hit::Node(n) => self.geo(app).rect_of(*n),
            _ => None,
        };
        let place = place
            .map(|r| self.view.rect_to_screen(rect, r).intersect(rect))
            .filter(Rect::is_positive)
            .unwrap_or(rect);
        let clicked = context_menu_at(ui, resp, place, |m| {
            fill_menu(m, &target, &state, &mut suggested, &mut combine);
        });
        if let Some(a) = combine {
            self.combine.focus = self.menu_focus;
            app.history.seal();
            app.queue(a);
            self.menu = None;
        }
        if !context_menu::is_open(ui, resp) {
            // a closed menu has no target: it would ask for suggestions after each change
            self.menu = None;
            // without the menu the focus would keep the plain keys (Tab, Delete) from the graph
            if self.menu_focus && resp.has_focus() {
                resp.surrender_focus();
                self.menu_focus = false;
            }
        }
        if let Some(s) = suggested
            && let Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. } = target
        {
            self.take_suggestion(app, reg, rect, n, &s);
            self.menu = None;
            return;
        }
        let Some(label) = clicked else {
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
    fn menu_state(&mut self, target: &Hit, app: &AppState, reg: &Registry) -> MenuState {
        let node = match target {
            Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. } => Some(*n),
            _ => None,
        };
        let failed = match self.menu_failed {
            Some(failed) => failed,
            None => node.is_some_and(|n| app.failure_of(n).is_some()),
        };
        // the target is there only from the click that opens the menu until it closes
        self.menu_failed = node.map(|_| failed);
        MenuState {
            has_selection: !app.selection.is_empty(),
            can_paste: app.clipboard.is_some(),
            has_note: node
                .and_then(|n| app.doc.project.graph.nodes.get(&n))
                .is_some_and(|d| d.note.is_some()),
            can_paste_params: self.params_clip.is_some(),
            preview_mode: node.and_then(|n| self.previews.modes().get(n)),
            suggested: node.map(|n| self.area_suggestions(app, reg, n)),
            needs_nodes: node
                .is_some_and(|n| !Wiring::new(&app.doc.project.graph, reg).needs(n).is_empty()),
            failed,
            combine: node.map_or_else(Rc::default, |n| {
                self.suggest.combine_of(&app.doc.project.graph, reg, n)
            }),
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
            ("View", Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. }) => {
                app.queue(Action::ViewNode(*n))
            }
            (failure::TITLE, Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. }) => {
                self.open_why(*n);
            }
            (AUTO_CONNECT, Hit::Canvas) => {
                app.queue(Action::Select(Vec::new()));
                app.queue(Action::AutoConnect);
            }
            (AUTO_CONNECT, _) => app.queue(Action::AutoConnect),
            (MISSING_ITEM, Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. }) => {
                app.queue(Action::Select(vec![*n]));
                app.queue(Action::AddMissing);
            }
            ("Pin", _) => app.queue(Action::PinPreview),
            ("Bypass", _) => app.queue(Action::ToggleBypass),
            ("Duplicate", _) => app.queue(Action::Duplicate),
            ("Copy", _) => app.queue(Action::Copy),
            (REPLACE_ITEM, Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. }) => {
                self.open_quick_add(rect, at, Pending::Replace(*n));
            }
            (
                note::ADD_ITEM | note::EDIT_ITEM,
                Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. },
            ) => {
                let current = app
                    .doc
                    .project
                    .graph
                    .nodes
                    .get(n)
                    .and_then(|d| d.note.as_deref());
                self.note_editor = Some(NoteEditor::new(*n, current));
            }
            (COPY_PARAMS_ITEM, Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. }) => {
                match replace::copy_params(&app.doc.project.graph, reg, *n) {
                    Ok(clip) => {
                        self.message = Some(format!("Parameters of {} copied", clip.type_label));
                        self.params_clip = Some(clip);
                    }
                    Err(e) => self.refuse(app, &e),
                }
            }
            (replace::PASTE_LABEL, Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. }) => {
                self.paste_params(app, reg, *n);
            }
            (card_preview::MENU_ITEM, Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. }) => {
                let mode = match preview_mode {
                    Some(_) => None,
                    None => Some(card_preview::default_mode(&app.doc.project.graph, reg, *n)),
                };
                self.set_card_preview(app, *n, mode);
            }
            (l, Hit::Node(n) | Hit::Fold(n) | Hit::Port { node: n, .. })
                if PreviewMode::from_label(l).is_some() =>
            {
                self.set_card_preview(app, *n, PreviewMode::from_label(l));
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
            ("Add Node", _) => {
                let pending = Self::after_selection(app);
                self.open_quick_add(rect, at, pending);
            }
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
    fn note_ui(&mut self, ui: &mut Ui, rect: Rect, app: &mut AppState) {
        let Some(mut ed) = self.note_editor.take() else {
            return;
        };
        let g = &app.doc.project.graph;
        let Some(n) = g.nodes.get(&ed.node) else {
            return;
        };
        let card_rect = self.geo(app).card_rect(ed.node, n);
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
        let t = graph_tokens(ui.ctx());
        let painter = ui.painter_at(rect);
        self.why_targets.get_mut().clear();
        painter.rect_filled(rect, 0.0, t.canvas);
        self.paint_grid(&painter, rect, &t);
        let g = &app.doc.project.graph;
        // on the button for the missing nodes only their cards and wires show
        let missing = self.missing_preview(app, reg);
        let suggested = match missing {
            Some(_) => None,
            None => self.ghost_source(app, reg),
        };
        self.update_held(app, reg);
        let feedback = self.wire_feedback(ui, rect, &t, app, reg);
        let geo = self.geo(app);
        let ghosts = match &missing {
            Some(m) => m.ghosts(),
            None => suggested.as_ref().map_or(&[][..], |s| s.ghosts(&geo, reg)),
        };
        let cards = self.cards(rect, &geo, reg);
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
                .filter(|n| !is_wired(app, **n))
                .and_then(|n| self.wire_under_node(rect, app, *n, p)),
            _ => None,
        };
        let wire = t.graph.wire;
        let scale = self.view.zoom.max(0.75);
        let width = (wire.width * scale).max(1.0);
        // level of detail: no soft line in a small graph
        let halo = wire.halo_w > 0.0 && self.view.show_text();
        let vis = self.view.visible(rect);
        for (e, route) in self.routes.wires_of(&g.edges) {
            if !in_view(route, vis) {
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
                col = col.gamma_multiply(wire.rest);
            }
            let points = self.route_screen(rect, route);
            stats.wires += 1;
            if feedback.gone.contains(e) {
                // the drop would take this wire away: broken, not only weaker
                let stroke = Stroke::new(w, col.gamma_multiply(0.6));
                painter.extend(Shape::dashed_line(&points, stroke, 6.0, 6.0));
                continue;
            }
            if halo {
                let soft = Stroke::new(wire.halo_w * scale, col.gamma_multiply(wire.halo));
                painter.add(Shape::line(points.clone(), soft));
            }
            paint_wire(&painter, points, w, col, kind, t.canvas);
        }
        self.paint_hidden_links(&painter, rect, &t, app);
        self.paint_ghosts(&painter, rect, &t, ghosts, width);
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
                &geo,
                c,
                n,
                adapter,
                &mut stats.titles,
            );
            stats.nodes += 1;
        }
        match &missing {
            Some(m) => self.paint_missing(&painter, rect, &t, reg, m),
            None => self.paint_ghost_marks(&painter, rect, &t, &geo, ghosts),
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
                if let Some(a) = self.port_screen(rect, &geo, anchor, *side) {
                    let (from, to) = match side {
                        Side::Out => (a, p),
                        Side::In => (p, a),
                    };
                    let col = feedback.color.unwrap_or(model::kind_color(&t, *kind));
                    let points = view::wire_points(from, to, 16);
                    paint_wire(&painter, points, width + 0.5, col, *kind, t.canvas);
                    Self::paint_drop_text(&painter, rect, &t, p, &feedback);
                }
            }
            _ => {}
        }
        let empty_text = !app.prefs.ui.graph_hints;
        self.paint_overlay(&painter, rect, &t, g.nodes.len(), empty_text);
        // the mini map on top of the cards
        let map = self.map_rect(app, rect);
        if let Some(m) = map {
            let cards = self.map_cards(&t, app, &geo, &cards);
            minimap::paint(ui, &painter, &t, m, &cards, self.view.visible(rect));
        }
        let keys = Self::ghost_keys(ghosts);
        self.hints.ghosts = keys;
        self.map_shown = map.is_some();
        self.stats = stats;
    }

    /// The mini map rect, when it is on and the canvas has room for it.
    fn map_rect(&self, app: &AppState, rect: Rect) -> Option<Rect> {
        app.ui.layout.minimap.then(|| minimap::rect(rect)).flatten()
    }

    /// The cards as the mini map draws them.
    fn map_cards(
        &self,
        t: &Tokens,
        app: &AppState,
        geo: &Geometry<'_>,
        cards: &[Card],
    ) -> Vec<MapCard> {
        cards
            .iter()
            .map(|c| MapCard {
                rect: geo.rect_of(c.id).unwrap_or(c.rect),
                color: model::category_color(t, c.spec.map_or("", |s| s.category)),
                selected: app.selection.contains(c.id),
            })
            .collect()
    }

    /// Move the view so that the canvas point under `p` in the mini map is in the middle.
    fn map_move(&mut self, rect: Rect, app: &AppState, p: Pos2) {
        let Some(m) = self.map_rect(app, rect) else {
            return;
        };
        let geo = self.geo(app);
        let cards = self.cards(rect, &geo, app.registry());
        // the colours do not matter here: only the rects place the point
        let t = Tokens::dark();
        let cards = self.map_cards(&t, app, &geo, &cards);
        let c = minimap::canvas_at(m, &cards, self.view.visible(rect), p);
        self.view.pan = minimap::pan_to(rect, self.view.zoom, c);
        self.frame_all = false;
    }

    /// The card that opens under a wire held at `p`: a card whose open form (ports included)
    /// covers `p`; never the card the wire comes from (its ports would move under it).
    fn open_card_at(&self, rect: Rect, app: &AppState, p: Pos2, anchor: NodeId) -> Option<NodeId> {
        let cp = self.view.to_canvas(rect, p);
        let grow = PORT_HIT / self.view.zoom;
        let geo = self.geo(app);
        let reg = app.registry();
        app.doc
            .project
            .graph
            .nodes
            .iter()
            .filter(|(id, _)| **id != anchor)
            .filter(|(id, n)| {
                let r = geo.layout_as(**id, reg.spec(&n.type_id), true).rect(n.pos);
                let r = [r[0] - grow, r[1], r[2] + grow, r[3]];
                cp[0] >= r[0] && cp[0] <= r[2] && cp[1] >= r[1] && cp[1] <= r[3]
            })
            .map(|(id, _)| *id)
            .next_back()
    }

    /// The hidden links of Send and Receive nodes (HL14): a dashed line from a Send to each of
    /// its Receive nodes while either end is selected.
    fn paint_hidden_links(&self, painter: &egui::Painter, rect: Rect, t: &Tokens, app: &AppState) {
        let vis = self.view.visible(rect);
        for (e, route) in self.routes.links() {
            let shown = app.selection.contains(e.from.node) || app.selection.contains(e.to.node);
            if !shown || !in_view(route, vis) {
                continue;
            }
            let stroke = Stroke::new(metrics::WIRE, model::kind_color(t, PortKind::Height));
            let pts = self.route_screen(rect, route);
            painter.extend(Shape::dashed_line(
                &pts,
                stroke,
                HIDDEN_LINK_DASH,
                HIDDEN_LINK_GAP,
            ));
        }
    }

    /// What a wire that the user holds would do where the pointer is.
    fn wire_feedback(
        &mut self,
        ui: &Ui,
        rect: Rect,
        t: &Tokens,
        app: &AppState,
        reg: &Registry,
    ) -> WireFeedback {
        let mut out = WireFeedback::default();
        if let Gesture::Wire {
            anchor,
            side,
            detached,
            ..
        } = &self.gesture
        {
            let (anchor, side, moved) = (anchor.clone(), *side, detached.clone());
            let p = ui.ctx().pointer_latest_pos().unwrap_or(rect.center());
            let ends = match (self.hit(rect, app, p), side) {
                (
                    Hit::Port {
                        node,
                        side: Side::In,
                        port,
                        ..
                    },
                    Side::Out,
                ) => Some((anchor, PortRef::new(node, port), moved)),
                (
                    Hit::Port {
                        node,
                        side: Side::Out,
                        port,
                        ..
                    },
                    Side::In,
                ) => Some((PortRef::new(node, port), anchor, None)),
                _ => None,
            };
            // over the input that it comes from the wire only goes back
            let ends = ends.filter(|(_, to, m)| m.as_ref().is_none_or(|m| m.to != *to));
            if let Some((from, to, moved)) = ends {
                match self.drop_plan(ui, app, reg, from, to, moved) {
                    Ok(plan) => {
                        let g = &app.doc.project.graph;
                        out.gone = plan.gone.clone();
                        out.color = Some(t.ok);
                        out.text = terrane_app_core::wiring::combine_text(g, reg, plan);
                        if plan.converted.is_some() {
                            out.color = Some(t.warn);
                            if out.text.is_empty() {
                                out.text.push("Adds a Convert node".into());
                            }
                        }
                    }
                    Err(e) if e.starts_with("These ports") => {}
                    Err(e) => {
                        out.error = true;
                        out.color = Some(t.error);
                        out.text.push(e.clone());
                    }
                }
            }
        }
        self.drop_text(out.text.clone());
        out
    }

    /// The text of the drop above the pointer, or below it at the top of the graph, on a panel so
    /// that it can be read over cards and wires.
    fn paint_drop_text(
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        at: Pos2,
        f: &WireFeedback,
    ) {
        if f.text.is_empty() {
            return;
        }
        let color = if f.error {
            t.status_text(Status::Error)
        } else {
            t.text
        };
        let mut job = egui::text::LayoutJob::default();
        for (i, line) in f.text.iter().enumerate() {
            let (role, color) = match i {
                0 => (TextRole::Label, color),
                _ => (TextRole::Caption, t.text_secondary),
            };
            let line = if i == 0 {
                line.clone()
            } else {
                format!("\n{line}")
            };
            job.append(&line, 0.0, egui::TextFormat::simple(role.font(), color));
        }
        let galley = painter.layout_job(job);
        let size = galley.size() + vec2(16.0, 12.0);
        let mut min = at + vec2(14.0, -14.0 - size.y);
        if min.y < rect.top() {
            min.y = at.y + 20.0;
        }
        min.x = min.x.min(rect.right() - size.x).max(rect.left());
        let r = Rect::from_min_size(min, size);
        painter.rect(
            r,
            CornerRadius::same(metrics::RADIUS_CONTROL),
            t.panel,
            Stroke::new(metrics::BORDER, t.separator),
            StrokeKind::Inside,
        );
        painter.galley(r.min + vec2(8.0, 6.0), galley, t.text);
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
        geo: &Geometry<'_>,
        c: &Card,
        n: &terrane_core::graph::NodeDoc,
        adapter: bool,
        titles: &mut usize,
    ) -> usize {
        let z = self.view.zoom;
        let r = self.view.rect_to_screen(rect, c.rect);
        let pos = [c.rect[0], c.rect[1]];
        let selected = app.selection.contains(c.id);
        // level of detail: square corners below 50 % (cheaper to tessellate, not visible)
        let rad = if self.view.show_text() {
            metrics::RADIUS_SURFACE
        } else {
            0
        };
        let radius = CornerRadius::same(rad);
        let cat = model::category_color(t, c.spec.map_or("", |s| s.category));
        let look = self.looks.borrow_mut().of(t, cat, n.bypass);
        let plain_card = t.card;
        let t = &look.tokens;
        painter.rect_filled(r, radius, t.card);
        // around the card, so that it also shows beside a header of a like color
        let (border, kind) = if selected {
            let ring = Stroke::new(metrics::FOCUS_RING, t.accent);
            (ring, StrokeKind::Outside)
        } else {
            (Stroke::new(look.border_w, look.border), StrokeKind::Inside)
        };
        let chrome = z.max(MIN_CHROME_ZOOM);
        let top = Rect::from_min_size(r.min, vec2(r.width(), look.top_h * chrome));
        painter.rect_filled(
            top,
            CornerRadius {
                nw: rad,
                ne: rad,
                sw: 0,
                se: 0,
            },
            look.top,
        );
        if n.bypass {
            painter.rect_filled(r, radius, t.canvas.gamma_multiply(0.45));
        }
        let why = app.failure_of(c.id);
        let (word, status) = self.status(app, c, n, why.as_ref());
        let mut word_rect = None;
        let title = n
            .label
            .clone()
            .or_else(|| c.spec.map(|s| s.label.to_string()))
            .unwrap_or_else(|| n.type_id.clone());
        let show_text = self.view.show_text();
        if show_text {
            let bar_h = metrics::CATEGORY_BAR * z;
            let head = Rect::from_min_max(
                r.min + vec2(0.0, bar_h),
                pos2(r.right(), r.top() + model::HEADER_H * z),
            );
            // the status at the right: a dot and the word
            let mut right = head.right() - 8.0 * z;
            if let Some(w) = &word {
                let col = status.map_or(t.text_secondary, |s| t.status_text(s));
                let font = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Medium));
                let g = painter.layout_no_wrap(w.clone(), font, col);
                let at = pos2(right - g.size().x, head.center().y - g.size().y / 2.0);
                if look.plate {
                    let dot = if status.is_some() { 9.0 * z } else { 0.0 };
                    let word = Rect::from_min_size(at, g.size());
                    let plate = Rect::from_min_max(
                        word.min - vec2(4.0 * z + dot, 1.0 * z),
                        word.max + vec2(4.0 * z, 1.0 * z),
                    );
                    painter.rect_filled(plate, metrics::RADIUS_CONTROL as f32 * z, plain_card);
                }
                painter.galley(at, g, col);
                right = at.x - 4.0 * z;
                if let Some(st) = status {
                    let d = 2.5 * z;
                    painter.circle_filled(pos2(right - d, head.center().y), d, t.status_color(st));
                    right -= 2.0 * d + 2.0 * z;
                }
                word_rect = Some(Rect::from_min_max(
                    pos2(right, head.top()),
                    head.right_bottom(),
                ));
            }
            // the title, then " · " and the main choice in secondary text when it fits
            let left = head.left() + 8.0 * z;
            let room =
                Rect::from_min_max(pos2(left, head.top()), pos2(right - 6.0 * z, head.bottom()));
            let clip = painter.with_clip_rect(room.intersect(painter.clip_rect()));
            let tf = FontId::new(metrics::TEXT_LABEL * z, fonts::family(Weight::SemiBold));
            // a long title ends in an ellipsis (the AccessKit name has the full title)
            let mut job = egui::text::LayoutJob::simple_singleline(title.clone(), tf, look.title);
            job.wrap = egui::text::TextWrapping {
                max_width: room.width().max(1.0),
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('\u{2026}'),
            };
            let tg = painter.layout_job(job);
            let tr =
                Rect::from_min_size(pos2(left, head.center().y - tg.size().y / 2.0), tg.size());
            clip.galley(tr.min, tg, look.title);
            if let Some(choice) = c.spec.and_then(|s| model::main_choice(s, n)) {
                let cf = FontId::new(metrics::TEXT_LABEL * z, fonts::family(Weight::Regular));
                let cg = painter.layout_no_wrap(format!(" \u{b7} {choice}"), cf, look.choice);
                if tr.right() + cg.size().x <= room.right() {
                    let at = pos2(tr.right(), head.center().y - cg.size().y / 2.0);
                    clip.galley(at, cg, look.choice);
                }
            }
            // the drawn title (HA2: scripts check that titles are readable after frame all);
            // registered before the card so a label target still finds the card
            let tr = tr.intersect(room).intersect(rect);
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
            // the preview picture under the header
            if let Some(pr) = c.layout.preview_rect(pos) {
                let area = self.view.rect_to_screen(rect, pr);
                let shown = self.previews.shown(c.id);
                card_preview::paint(ui, painter, t, app, area, z, c.id, shown);
            }
            // the folded row
            if let (Some(fold), Some(fr)) = (c.layout.fold, c.layout.fold_rect(pos)) {
                self.paint_fold(ui, painter, rect, t, c.id, fold, fr);
            }
            // footer: category or adapter mark, channel and resolution chips, time
            let top = self
                .view
                .to_screen(rect, [pos[0], c.layout.footer_top(pos)])
                .y;
            painter.hline(
                (r.left() + 1.0)..=(r.right() - 1.0),
                top,
                Stroke::new(metrics::BORDER, t.separator),
            );
            match &why {
                Some(e) => {
                    // the colour of the header word, but not that of "Computing": what
                    // the line says is still true then
                    let bad = |s: &Status| matches!(s, Status::Error | Status::Warning);
                    let status = status.filter(bad).unwrap_or(e.status);
                    self.paint_reason(ui, painter, rect, t, c, e, status, word_rect);
                }
                None => self.paint_info(ui, painter, r, top, t, app, c, n, adapter),
            }
            if let Some(word) = app.ui.node_captions.get(&c.id) {
                note::paint_caption(ui, painter, r, z, word, c.id);
            }
            let editing = self.note_editor.as_ref().is_some_and(|e| e.node == c.id);
            if let Some(text) = n.note.as_deref().filter(|_| !editing) {
                note::paint(ui, painter, r, z, text, c.id);
            }
        } else if let Some(s) = status {
            // a status dot at low zoom (the word is in the tooltip and the dump), left of the ports
            let at = r.right_top() + vec2(-10.0, 6.0);
            if look.plate {
                // a green dot does not show on a green header
                painter.circle_filled(at, 5.0, plain_card);
            }
            painter.circle_filled(at, 3.0, t.status_color(s));
        }
        let gap = t.graph.card.ring_gap;
        if selected && gap > 0.0 {
            let own = Stroke::new(look.border_w, look.border);
            painter.rect_stroke(r, radius, own, StrokeKind::Inside);
            let ring = CornerRadius::same(rad + gap as u8);
            painter.rect_stroke(r.expand(gap), ring, border, kind);
        } else {
            painter.rect_stroke(r, radius, border, kind);
        }
        let no_output = self.no_output.shows(c.id, ui.input(|i| i.time));
        let under = n.note.is_some() || app.ui.node_captions.contains_key(&c.id);
        if no_output && let Some(at) = no_output::paint(painter, t, r, z, show_text, under) {
            HitRegistry::register(
                ui.ctx(),
                HitEntry::new(no_output::LABEL, HitRole::Label, at.intersect(rect))
                    .with_node(c.id.0)
                    .with_pane(PANE),
            );
        }
        self.paint_veil(painter, r, t, c.id, rad);
        // AccessKit: one node per drawn card (no-op unless AccessKit is on)
        let vr = r.intersect(rect);
        let status_word = match (word, &why) {
            (Some(w), Some(e)) => format!("{w}: {}", e.short),
            (w, _) => w.unwrap_or_else(|| "Idle".into()),
        };
        ui.ctx()
            .accesskit_node_builder(egui::Id::unique(("terrane-graph-node", c.id.0)), |b| {
                b.set_role(egui::accesskit::Role::Button);
                b.set_label(format!("{title} node"));
                b.set_value(status_word.clone());
                if let Some(word) = app.ui.node_captions.get(&c.id) {
                    b.set_description(*word);
                } else if no_output {
                    b.set_description(no_output::HELP);
                }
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
                .with_value(status_word)
                .with_pane(PANE),
        );
        // ports: the shown ones, an input left and an output right on each row
        let mut count = 0;
        let pr = (metrics::PORT * 0.5 * z.max(MIN_CHROME_ZOOM)).max(3.0);
        for pl in &c.layout.ports {
            let p = &pl.port;
            let side = p.side;
            let centre = self
                .view
                .to_screen(rect, c.layout.row_pos(pos, side, pl.row));
            let wired = geo.wired(c.id, side, p.id);
            let held = self.held.as_ref();
            let strength = held.map_or(1.0, |h| h.strength(c.id, side, p.id));
            paint_port(
                painter,
                centre,
                pr,
                model::kind_color(t, p.kind).gamma_multiply(strength),
                model::shape(p.kind),
                wired,
                t.card,
            );
            if show_text {
                let (anchor, off) = match side {
                    Side::In => (Align2::LEFT_CENTER, vec2(names::INSET * z, 0.0)),
                    Side::Out => (Align2::RIGHT_CENTER, vec2(-names::INSET * z, 0.0)),
                };
                painter.text(
                    centre + off,
                    anchor,
                    names::drawn(p, wired),
                    FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular)),
                    look.ports.gamma_multiply(strength),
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
        self.paint_fit_rings(painter, rect, t, c);
        count
    }

    /// The info line of a card, from `top` down: the category or the adapter mark, the channel and
    /// resolution chips, and the time.
    #[allow(clippy::too_many_arguments)]
    fn paint_info(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        r: Rect,
        top: f32,
        t: &Tokens,
        app: &AppState,
        c: &Card,
        n: &terrane_core::graph::NodeDoc,
        adapter: bool,
    ) {
        let z = self.view.zoom;
        let cat = c.spec.map_or("", |s| s.category);
        let info_y = top + model::INFO_H * z * 0.5;
        let mut x = r.left() + 8.0 * z;
        let small = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular));
        // the time at the right first: the category word ends before it
        let mut words_end = r.right() - 8.0 * z;
        if let Some(timing) = app.bridge.node_status(c.id).and_then(CardTiming::of) {
            let drawn = card_timing::paint(
                ui,
                painter,
                pos2(r.right() - 8.0 * z, info_y),
                z,
                &timing,
                c.id,
            );
            words_end = drawn.left() - 6.0 * z;
        }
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
            let word = if cat.is_empty() {
                "Unknown".into()
            } else {
                cat_word(cat)
            };
            let mut job =
                egui::text::LayoutJob::simple_singleline(word, small.clone(), t.text_secondary);
            job.wrap = egui::text::TextWrapping {
                max_width: (words_end - x).max(1.0),
                max_rows: 1,
                break_anywhere: true,
                overflow_character: Some('\u{2026}'),
            };
            let g = painter.layout_job(job);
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
    }

    /// The target of a folded row on the screen: the row, at least [`metrics::MIN_TARGET`]
    /// high at any zoom (the ports near it win, see [`Self::hit`]).
    fn fold_target(&self, rect: Rect, fr: [f32; 4]) -> Rect {
        let r = self.view.rect_to_screen(rect, fr);
        Rect::from_center_size(
            r.center(),
            vec2(r.width(), r.height().max(metrics::MIN_TARGET)),
        )
    }

    /// The folded row of a card: a chevron (right when folded, down when open) and
    /// "+3 inputs, +2 outputs". A click opens or folds it; it is a disclosure for scripts and
    /// AccessKit.
    #[allow(clippy::too_many_arguments)]
    fn paint_fold(
        &self,
        ui: &Ui,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        id: NodeId,
        fold: model::Fold,
        fr: [f32; 4],
    ) {
        let z = self.view.zoom;
        let row = self
            .view
            .rect_to_screen(rect, fr)
            .shrink2(vec2(4.0 * z, 0.0));
        let target = self.fold_target(rect, fr);
        let hovered = matches!(self.gesture, Gesture::None)
            && ui
                .ctx()
                .pointer_hover_pos()
                .is_some_and(|p| target.contains(p));
        if hovered {
            painter.rect_filled(
                row,
                CornerRadius::same(metrics::RADIUS_CONTROL),
                t.row_hover,
            );
        }
        let label = fold.label();
        let icon = if fold.open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let size = 12.0 * z;
        let icon_rect = Rect::from_center_size(
            row.left_center() + vec2(4.0 * z + size / 2.0, 0.0),
            Vec2::splat(size),
        );
        icons::paint(ui, icon_rect, icon, size, t.text_secondary);
        painter.text(
            pos2(icon_rect.right() + 4.0 * z, row.center().y),
            Align2::LEFT_CENTER,
            &label,
            FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular)),
            t.text_secondary,
        );
        let visible = target.intersect(rect);
        if !visible.is_positive() {
            return;
        }
        ui.ctx()
            .accesskit_node_builder(egui::Id::unique(("terrane-graph-fold", id.0)), |b| {
                b.set_role(egui::accesskit::Role::Button);
                b.set_label(label.clone());
                b.set_expanded(fold.open);
                b.set_bounds(egui::accesskit::Rect {
                    x0: f64::from(visible.min.x),
                    y0: f64::from(visible.min.y),
                    x1: f64::from(visible.max.x),
                    y1: f64::from(visible.max.y),
                });
            });
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(label, HitRole::Disclosure, target)
                .with_node(id.0)
                .with_selected(fold.open)
                .with_value(if fold.open { "open" } else { "folded" })
                .with_pane(PANE),
        );
    }

    /// The header word of a node and its status colour (plan 4 header states).
    fn status(
        &self,
        app: &AppState,
        c: &Card,
        n: &terrane_core::graph::NodeDoc,
        why: Option<&failure::Explanation>,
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
        if self.issues.found.contains_key(&c.id) {
            return (Some("Needs input".into()), Some(Status::Warning));
        }
        // the picture of the card failed: the main preview does not calculate this node
        match why.map(|e| e.status) {
            Some(Status::Error) => return (Some("Error".into()), Some(Status::Error)),
            Some(s) => return (Some("Blocked".into()), Some(s)),
            None => {}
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
                    Some(if viewed { "Viewed" } else { "Done" }.into()),
                    Some(Status::Ok),
                )
            }
            _ => (None, None),
        }
    }

    /// The port legend at the bottom left while the header is too narrow for it (the count and
    /// the zoom are in the header); on an empty graph without the Start here card
    /// (`empty_text`), the line that says how to add a node.
    fn paint_overlay(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        t: &Tokens,
        nodes: usize,
        empty_text: bool,
    ) {
        if !self.legend_in_header {
            // on a plate of the canvas colour, so cards under it do not cut the words
            let at = header::canvas_legend_anchor(rect);
            let w = header::legend_width(painter, t);
            let plate = Rect::from_min_size(pos2(at.x - 6.0, at.y - 10.0), vec2(w + 12.0, 20.0));
            painter.rect_filled(
                plate,
                CornerRadius::same(metrics::RADIUS_CONTROL),
                t.canvas.gamma_multiply(0.92),
            );
            header::paint_legend(painter, t, at, t.canvas);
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
    fn publish(&self, cx: &mut AppCtx<'_>, now: f64) {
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
            .map(|n| params_probe(&n.params));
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
                "wires_under_cards": self.routes.wires_under_cards(),
            },
            "frames": frames::load(&cx.app.doc.project).len(),
            "viewed": cx.app.viewed.as_ref().map(|p| p.node.0),
            "pinned": cx.app.pinned.as_ref().map(|p| p.node.0),
            "adapters": adapters,
            "no_output": self.no_output.shown(now).map(|n| n.0).collect::<Vec<u64>>(),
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
            "card_previews": self.previews.probe(cx.app),
            "open": self.open.iter().map(|n| n.0).collect::<Vec<u64>>(),
            "minimap": self.map_shown,
            "legend": if self.legend_in_header { "header" } else { "canvas" },
            "hints": {
                "on": cx.app.prefs.ui.graph_hints,
                "start_card": self.hints.start_card,
                "chips": self.hints.chips,
                "chips_place": self.hints.place,
                "connect": self.hints.connect,
                "connect_chips": self.hints.connect_chips,
                "ghosts": self.hints.ghosts,
                "missing": self.hints.missing.as_ref().map(|l| &l.text),
                "missing_buttons": self.hints.missing.as_ref().map(|l| {
                    l.buttons.iter().map(|b| b.label.clone()).collect::<Vec<_>>()
                }),
                "tooltip": self.hints.tooltip,
            },
            "combine": self.combine_probe(cx.app),
            "wire_fit": self.held_probe(),
            "failure": self.why_probe(cx.app),
            "wire_report": cx.app.ui.wire_report.as_ref().map(|r| {
                json!({"title": &r.title, "lines": &r.lines})
            }),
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

    fn header_ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        let state = HeaderState {
            nodes: cx.app.doc.project.graph.nodes.len(),
            zoom_percent: self.view.percent(),
            legend: self.canvas_w >= header::LEGEND_MIN_W,
            minimap: cx.app.ui.layout.minimap,
            maximized: cx.app.ui.layout.maximized == Some(Maximized::Graph),
        };
        match header::show(ui, &state) {
            Some(Pressed::Tidy) => self.tidy(cx.app, None),
            Some(Pressed::FrameAll) => self.frame_all = true,
            Some(Pressed::Minimap) => cx.app.queue(Action::ToggleMinimap),
            Some(Pressed::Maximize) => cx.app.queue(Action::MaximizeGraph),
            None => {}
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCtx<'_>) {
        self.canvas_ui(ui, cx.app);
        self.missing_file_ui(cx);
        self.missing_toast(ui, cx);
        self.publish(cx, ui.input(|i| i.time));
        // the status bar says when new nodes started without a preview (more than 40 nodes),
        // else (HA2) when frame all could not fit the graph at the title zoom
        let pass = ui.ctx().cumulative_pass_nr();
        let limited = cx.app.ui.preview_limit == Some(cx.app.doc.revision());
        let notice = if limited {
            Some(new_node_previews::LIMIT_NOTICE)
        } else {
            self.notice()
        };
        if cx
            .ext
            .get_or_default::<StatusNotices>()
            .post(PANEL_ID, notice, pass)
        {
            ui.ctx().request_repaint();
        }
    }
}

/// Whether node `n` has a wire.
fn is_wired(app: &AppState, n: NodeId) -> bool {
    let edges = &app.doc.project.graph.edges;
    edges.iter().any(|e| e.from.node == n || e.to.node == n)
}

/// Whether the wire `r` can be seen in the canvas rectangle `vis`.
fn in_view(r: &Route, vis: [f32; 4]) -> bool {
    let b = r.bounds();
    // a level wire has no height
    b[0] <= vis[2] && vis[0] <= b[2] && b[1] <= vis[3] && vis[1] <= b[3]
}

/// What a wire that the user holds would do ([`GraphPanel::wire_feedback`]).
#[derive(Default)]
struct WireFeedback {
    color: Option<Color32>,
    /// One line for each entry.
    text: Vec<String>,
    error: bool,
    /// The wires that the drop takes away.
    gone: Vec<Edge>,
}

/// What the graph's context menu shows enabled or checked for its target.
struct MenuState {
    has_selection: bool,
    can_paste: bool,
    has_note: bool,
    can_paste_params: bool,
    preview_mode: Option<PreviewMode>,
    /// The suggestions of the graph hints for the menu's node.
    suggested: Option<Rc<suggest::Shown>>,
    /// The node has an open input that "Add missing nodes" can fill.
    needs_nodes: bool,
    /// The node has no result.
    failed: bool,
    /// The wired inputs that can take one more source.
    combine: Rc<Vec<combine::CombineInput>>,
}

/// The items of the context menu of `target`; a suggestion that is clicked is put in
/// `suggested`.
fn fill_menu(
    m: &mut terrane_ui_kit::widgets::context_menu::MenuUi<'_>,
    target: &Hit,
    state: &MenuState,
    suggested: &mut Option<Suggestion>,
    combine: &mut Option<Action>,
) {
    match target {
        Hit::Node(_) | Hit::Fold(_) | Hit::Port { .. } => {
            node_menu(m, state, suggested, combine);
        }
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
            m.item(AUTO_CONNECT, Some("Ctrl+Shift+L"));
            m.item("Tidy", Some("Ctrl+L"));
            m.item("Frame All", Some("F"));
            if state.has_selection {
                m.item("Add frame", None);
            }
        }
    }
}

/// The suggestions of a node in its context menu: a submenu for each caption, with the entries
/// of the chips, the wires first; a clicked one is put in `picked`. This is the sure way to them
/// from the keyboard, because Tab opens the node list when the graph has the focus.
fn suggestion_menus(
    m: &mut terrane_ui_kit::widgets::context_menu::MenuUi<'_>,
    groups: &[Group],
    picked: &mut Option<Suggestion>,
) {
    let chosen = |r: &egui::Response, s: &Suggestion, picked: &mut Option<Suggestion>| {
        HitRegistry::register(
            &r.ctx,
            HitEntry::from_response(s.name(), HitRole::MenuItem, r)
                .with_value(crate::suggest_area::value(s)),
        );
        if r.clicked() {
            *picked = Some(s.clone());
        }
    };
    let order = [
        GroupKind::ConnectTo,
        GroupKind::ConnectFrom,
        GroupKind::AddNext,
        GroupKind::OpenBuild,
    ];
    for g in order
        .iter()
        .filter_map(|k| groups.iter().find(|g| g.kind == *k))
    {
        let Some(caption) = g.kind.caption() else {
            for s in &g.entries {
                let r = m.add(MenuItem::new(&s.text), &s.text);
                chosen(&r, s, picked);
            }
            continue;
        };
        let title = caption.trim_end_matches(':');
        let r = m.submenu(title, |ui| {
            for s in &g.entries {
                let r = ui.add(MenuItem::new(&s.text));
                chosen(&r, s, picked);
                if r.clicked() {
                    ui.close();
                }
            }
        });
        let ctx = m.ui().ctx().clone();
        HitRegistry::register(&ctx, HitEntry::from_response(title, HitRole::MenuItem, &r));
    }
}

/// The items of a node's context menu; a clicked suggestion is put in `suggested`.
fn node_menu(
    m: &mut terrane_ui_kit::widgets::context_menu::MenuUi<'_>,
    state: &MenuState,
    suggested: &mut Option<Suggestion>,
    combine: &mut Option<Action>,
) {
    m.ui().set_max_width(context_menu::MENU_MAX_WIDTH);
    if let Some(s) = state.suggested.as_ref().filter(|s| !s.groups.is_empty()) {
        suggestion_menus(m, &s.groups, suggested);
        m.separator();
    }
    // below the suggestions, because a wire is often the repair
    if state.failed {
        m.item(failure::TITLE, None);
    }
    if state.needs_nodes {
        m.item(MISSING_ITEM, None);
    } else {
        m.disabled(MISSING_ITEM, None);
    }
    m.item(AUTO_CONNECT, Some("Ctrl+Shift+L"));
    combine::menu(m, &state.combine, combine);
    m.separator();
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

/// Paint a wire: one line, or two lines side by side for a set of masks. `hole` is the color
/// between the two.
fn paint_wire(
    painter: &egui::Painter,
    points: Vec<Pos2>,
    w: f32,
    col: Color32,
    kind: PortKind,
    hole: Color32,
) {
    if kind == PortKind::Masks {
        painter.add(Shape::line(points.clone(), Stroke::new(w * 3.0, col)));
        painter.add(Shape::line(points, Stroke::new(w, hole)));
    } else {
        painter.add(Shape::line(points, Stroke::new(w, col)));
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
        // three sheets, one behind the other: a set of masks
        PortShape::Stack => {
            for (k, x) in [0.8, 0.0, -0.8].into_iter().enumerate() {
                let sheet = Rect::from_center_size(c + vec2(x * r, 0.0), vec2(r * 1.1, r * 2.6));
                let fill = if k == 2 { fill } else { hole };
                painter.rect_filled(sheet, 1.0, fill);
                painter.rect_stroke(sheet, 1.0, stroke, StrokeKind::Inside);
            }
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

/// The size of a new card of `type_id`: folded, with a picture when the add step turns its
/// preview on ([`new_node_previews`]).
fn new_card_size(app: &AppState, reg: &Registry, type_id: &str) -> [f32; 2] {
    let spec = reg.spec(type_id);
    let preview = spec.and_then(new_node_previews::start_mode).is_some()
        && app.doc.project.graph.nodes.len() < new_node_previews::LIMIT;
    model::new_card_size(spec, preview)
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
