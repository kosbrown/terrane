//! AppState (A1 owns state/**, including this module list).
//!
//! [`AppState`] is everything the app knows besides panel-private state: the document with its
//! undo history, the selection, the prefs, the engine bridge, the autosave timer, UI flags that
//! actions change, the action queue and the toasts and inbox of panels. Panels get it through
//! `AppCtx::app` and change the document only through actions ([`AppState::queue`]), which the
//! dispatcher (`dispatch.rs`) runs after the panels of a frame.

pub mod autosave;
pub mod document;
pub mod history;
pub mod prefs;
pub mod selection;

use std::collections::BTreeMap;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use terrane_core::eval::threads::{IoThreads, IoTicket};
use terrane_core::field::Field;
use terrane_core::gpu::types::ComputePolicy;
use terrane_core::graph::{Edge, NodeId, PortRef};
use terrane_core::project::format::{Loaded, ProjectError, SaveReport};
use terrane_core::registry::Registry;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::toast::{Toast, Toasts};

use crate::action::{Action, MoveMode, PanelAction, Tool};
use crate::ctx::GpuHandles;
use crate::debug::DebugState;
use crate::debug::last_run::Search;
use crate::debug::private::{self, SharedPrivate};
use crate::dispatch::Outcome;
use crate::edits::{Edit, EditError, Transaction};
use crate::engine_bridge::{
    EngineBridge, NodeState, NodeStatusInfo, PreviewResult, default_target, output_of,
};
use crate::failure::{self, Explanation, FixAction};
use crate::guide::tour::Closer;
use crate::layout::{LayoutPrefs, PanelLayout};
use crate::node_actions::NodeActionJob;
use crate::panel::PanelId;

use autosave::{AutosaveEvent, Autosaver};
use document::Document;
use history::History;
use prefs::Prefs;
use selection::Selection;

/// How many dispatched actions [`ActionLog`] keeps.
pub const ACTION_LOG_LEN: usize = 64;

/// The id of the action that runs an action of a node.
pub const RUN_ACTION: &str = "graph.run_action";

/// One dispatched action in the [`ActionLog`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionRecord {
    /// Grows by one per action, from 1.
    pub seq: u64,
    pub id: &'static str,
    /// The outcome was Done or Started (not refused, failed or not available).
    pub ok: bool,
    /// The action of a node that finished without an error ("render"). Such an action has two
    /// records: one when it starts, without this, and one when its result is there.
    pub finished: Option<String>,
}

/// The last [`ACTION_LOG_LEN`] dispatched actions, oldest first (the guided tutorial's "an
/// action ran" conditions read it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionLog {
    records: VecDeque<ActionRecord>,
    last_seq: u64,
}

impl ActionLog {
    /// Add the outcomes of one run of the queue.
    pub fn record(&mut self, ran: &[(&'static str, Outcome)]) {
        for (id, outcome) in ran {
            self.record_one(id, outcome);
        }
    }

    /// Record one action that ran (the script runner dispatches its actions itself).
    pub fn record_one(&mut self, id: &'static str, outcome: &Outcome) {
        self.push(
            id,
            matches!(outcome, Outcome::Done | Outcome::Started),
            None,
        );
    }

    /// Record that the action `action` of a node finished without an error.
    pub fn record_finished(&mut self, action: String) {
        self.push(RUN_ACTION, true, Some(action));
    }

    fn push(&mut self, id: &'static str, ok: bool, finished: Option<String>) {
        self.last_seq += 1;
        if self.records.len() == ACTION_LOG_LEN {
            self.records.pop_front();
        }
        self.records.push_back(ActionRecord {
            seq: self.last_seq,
            id,
            ok,
            finished,
        });
    }

    /// The kept records, oldest first.
    pub fn records(&self) -> impl Iterator<Item = &ActionRecord> {
        self.records.iter()
    }
}

/// Panes for F6 / Shift+F6, in order.
pub const PANES: [&str; 4] = ["sidebar", "viewport", "editor", "inspector"];

/// UI flags that actions change and the core and panels read.
#[derive(Clone, Debug, PartialEq)]
pub struct UiState {
    pub sidebar_visible: bool,
    pub inspector_visible: bool,
    /// `"graph"` or `"stack"`.
    pub editor_tab: &'static str,
    /// `"nodes"`, `"templates"`, `"colors"` or `"outline"`.
    pub sidebar_tab: &'static str,
    /// `"node"`, `"build"` or `"view"`.
    pub inspector_tab: &'static str,
    pub tool: Tool,
    pub move_mode: MoveMode,
    /// The command palette is open.
    pub palette_open: bool,
    /// Index into [`PANES`] of the focused pane.
    pub pane: usize,
    /// The canvas ([`PANES`] name) of the last press or the last added node, until F6: the
    /// context menu keys go there ([`crate::menus::menu_pane`]). It is not `pane`, because that
    /// one also takes the camera keys, which work after a click in the graph too.
    pub used_canvas: Option<&'static str>,
    /// `pane` was chosen with F6 and the pointer has rested since then. A resting pointer says
    /// nothing about what the user wants, so the menu keys follow F6 until it moves
    /// ([`UiState::chosen_canvas`]).
    pub pane_chosen: bool,
    /// The window should close (Quit, Close).
    pub quit: bool,
    /// A question that blocks an action ("Discard unsaved changes?").
    pub confirm: Option<Confirm>,
    /// A file dialog the core should open.
    pub file_request: Option<FileRequest>,
    /// The graph should pan so that this node is in view; the graph panel takes it. The
    /// tutorial asks for it when the node of a step is not on screen; `graph.insert` asks for
    /// it for the node it adds.
    pub graph_reveal: Option<NodeId>,
    /// The 3D view should go to this place near the ground; the viewport takes it. "Go closer"
    /// of the tour asks for it.
    pub view_close: Option<Closer>,
    /// The view shows this height without a color, although the Color layer is on. The tour
    /// asks for it: in a large graph nearly each height has some color or mask after it, and
    /// that color would hide what the node does. Another viewed output has its color again.
    pub plain_height: Option<PortRef>,
    /// The inspector should scroll so that this rectangle (screen points of the last frame) is in
    /// view; the open tab takes it. The tutorial asks one time for the control of a step.
    pub inspector_reveal: Option<egui::Rect>,
    /// Nodes that were added together with [`UiState::graph_reveal`]: they come into view too
    /// when there is room for all of them ([`UiState::reveal_nodes`]).
    pub graph_reveal_with: Vec<NodeId>,
    /// The work layout: sizes, the library rail, the graph, maximize, mini map. With
    /// `sidebar_visible` and `inspector_visible` it is saved as `ui.layout` in the prefs.
    pub layout: PanelLayout,
    /// The document revision of an add whose new nodes started without a card preview (more
    /// than 40 nodes); the graph shows its notice while the revision is the same.
    pub preview_limit: Option<u64>,
    /// Ports that the graph must show although their cards are folded: the tutorial asks for
    /// the ports of its step, its target and the ends of the wires it waits for (node and
    /// `in:<id>` / `out:<id>`).
    pub graph_ports: Vec<(NodeId, String)>,
    /// The word above the card of a node while a map lesson runs: Optional or Other choice.
    pub node_captions: BTreeMap<NodeId, &'static str>,
    /// Failures of the small pictures on the cards ([`failure::add_card_failure`]), written by
    /// the graph panel: also of nodes that the main preview does not calculate.
    pub card_failures: BTreeMap<NodeId, NodeStatusInfo>,
    /// A lesson of the tutorial is running: a new node then gets only its first wire, because
    /// the lesson shows how to connect the others.
    pub lesson_running: bool,
    /// What the last Auto connect did; the graph shows it until the user closes it.
    pub wire_report: Option<WireReport>,
    /// The last drop on a wired input, while the user can still change his mind.
    pub combined: Option<Combined>,
}

/// The result of Auto connect as texts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireReport {
    /// "Connected 4 wires, changed 2."
    pub title: String,
    /// Each change with its reason, then what only the user can decide.
    pub lines: Vec<String>,
    /// The document revision after the command: another edit closes the report.
    pub revision: u64,
}

/// A drop on an input that had a wire: what it did, and what the other choice needs to know
/// (the bar "Combine | Replace" of the graph).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combined {
    pub from: PortRef,
    pub to: PortRef,
    /// The wire whose end the user moved here.
    pub moved: Option<Edge>,
    /// The new wire is in the place of the old one.
    pub replaced: bool,
    /// The node that the bar is under.
    pub node: NodeId,
    /// The document revision after the drop: any other edit ends the choice.
    pub revision: u64,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            sidebar_visible: true,
            inspector_visible: true,
            editor_tab: "graph",
            sidebar_tab: "nodes",
            inspector_tab: "node",
            tool: Tool::Navigate,
            move_mode: MoveMode::Translate,
            palette_open: false,
            pane: 1,
            used_canvas: None,
            pane_chosen: false,
            quit: false,
            confirm: None,
            file_request: None,
            graph_reveal: None,
            view_close: None,
            plain_height: None,
            inspector_reveal: None,
            graph_reveal_with: Vec::new(),
            layout: PanelLayout::default(),
            preview_limit: None,
            graph_ports: Vec::new(),
            node_captions: BTreeMap::new(),
            card_failures: BTreeMap::new(),
            lesson_running: false,
            wire_report: None,
            combined: None,
        }
    }
}

impl UiState {
    /// Ask the graph to show `node`, and the nodes `with` that came with it.
    pub fn reveal_nodes(&mut self, node: NodeId, with: Vec<NodeId>) {
        self.graph_reveal = Some(node);
        self.graph_reveal_with = with;
    }

    /// The current step of a lesson waits for a wire into this input: a drop there then replaces
    /// the wire that is there, as the lesson says.
    pub fn lesson_waits_for(&self, to: &PortRef) -> bool {
        let port = format!("in:{}", to.port);
        self.lesson_running && self.graph_ports.contains(&(to.node, port))
    }

    /// The focused pane's name.
    pub fn pane_name(&self) -> &'static str {
        PANES[self.pane % PANES.len()]
    }

    /// Move the focus to pane `pane` (an index into [`PANES`]).
    pub fn go_to_pane(&mut self, pane: usize) {
        self.pane = pane;
        self.used_canvas = None;
        self.pane_chosen = true;
    }

    /// The canvas that F6 chose, until the pointer moves; `None` also when it is not drawn.
    pub fn chosen_canvas(&self) -> Option<&'static str> {
        let name = self.pane_name();
        (self.pane_chosen && self.canvas_drawn(name)).then_some(name)
    }

    /// Whether `name` is a canvas (the 3D view or the graph) that is drawn: not hidden, not
    /// maximized away, and for the graph not behind the Stack tab. Before the first layout plan
    /// nothing is known, and both count as drawn.
    pub fn canvas_drawn(&self, name: &str) -> bool {
        let fit = &self.layout.fit;
        let planned = fit.viewport || fit.graph.is_some();
        match name {
            "viewport" => fit.viewport || !planned,
            "editor" => (fit.graph.is_some() || !planned) && self.editor_tab == "graph",
            _ => false,
        }
    }

    /// Whether a pane of [`PANES`] shows this frame (F6 skips the others): the library open
    /// (as a panel or a sheet), the viewport and the graph unless hidden or maximized away,
    /// the properties panel.
    pub fn pane_shown(&self, pane: &str) -> bool {
        let fit = &self.layout.fit;
        match pane {
            "sidebar" => {
                matches!(fit.library, crate::layout::LibraryShown::Open(_)) || fit.sheet.is_some()
            }
            "viewport" => fit.viewport,
            "editor" => fit.graph.is_some(),
            "inspector" => fit.properties.is_some(),
            _ => false,
        }
    }

    /// The layout as it is saved (`ui.layout`).
    pub fn layout_prefs(&self) -> LayoutPrefs {
        LayoutPrefs::from_live(&self.layout, self.sidebar_visible, self.inspector_visible)
    }

    /// Take a saved layout (at start-up).
    pub fn apply_layout_prefs(&mut self, p: &LayoutPrefs) {
        let (layout, library_open, properties_visible) = p.to_live();
        self.layout = layout;
        self.sidebar_visible = library_open;
        self.inspector_visible = properties_visible;
    }
}

/// A file dialog asked for by an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRequest {
    Open,
    SaveAs,
}

/// A blocking question (a sheet with a destructive button that is never the default).
#[derive(Clone, Debug, PartialEq)]
pub struct Confirm {
    pub title: String,
    pub message: String,
    /// Label of the destructive button.
    pub confirm: String,
    /// The action id that runs when confirmed (it runs without asking again).
    pub then: ConfirmThen,
}

/// What runs after a confirmation.
#[derive(Clone, Debug, PartialEq)]
pub enum ConfirmThen {
    New,
    Open(PathBuf),
    OpenDialog,
    Revert,
    Recover(PathBuf),
    Quit,
}

/// A file read or write in flight on the IO threads.
///
/// `document` is the [`AppState::document_generation`] when the job started. A job that reads
/// or writes the document applies its result only while that document is still the open one:
/// another document can replace it before the job finishes.
pub(crate) enum IoJob {
    Open {
        path: PathBuf,
        document: u64,
        ticket: IoTicket<Result<Loaded, ProjectError>>,
    },
    Save {
        path: PathBuf,
        /// The document revision that was written.
        revision: u64,
        document: u64,
        ticket: IoTicket<Result<SaveReport, ProjectError>>,
    },
    Prefs(IoTicket<std::io::Result<PathBuf>>),
}

/// The app state (plan 2.8).
pub struct AppState {
    pub doc: Document,
    pub history: History,
    pub selection: Selection,
    pub prefs: Prefs,
    /// Where prefs are read and written (`--config-dir`, else `$XDG_CONFIG_HOME/terrane`).
    pub config_dir: Option<PathBuf>,
    pub bridge: EngineBridge,
    pub autosave: Autosaver,
    pub ui: UiState,
    /// "Lock preview to node" (Ctrl+P).
    pub pinned: Option<PortRef>,
    /// The output shown in the viewport (double-click a node).
    pub viewed: Option<PortRef>,
    /// The in-app clipboard of nodes (JSON); the core mirrors it to the system clipboard.
    pub clipboard: Option<String>,
    /// The latest image of a node action (`ActionResult::Image`).
    pub action_image: Option<(NodeId, Field)>,
    /// The latest file a node action wrote.
    pub last_written: Option<PathBuf>,
    /// The recently dispatched actions.
    pub action_log: ActionLog,
    /// What must not be in the log file, the crash file or the report. The host sets the list of
    /// the process ([`crate::debug::private::process`]).
    pub private: SharedPrivate,
    /// Debug mode, while it is on.
    pub debug: Option<Box<DebugState>>,
    /// The folder for the log file; the host sets it. `None`: debug mode writes no file.
    pub log_dir: Option<PathBuf>,
    /// The search for a run that did not end as it should ([`AppState::look_for_last_run`]).
    pub last_run: Option<Search>,
    /// The user knows that the log file cannot be written.
    log_error_told: bool,
    /// The compute choice of the prefs file while this run is on the CPU by itself
    /// ([`AppState::cpu_for_this_run`]).
    compute_to_store: Option<ComputePolicy>,
    /// The document revision whose names are in `private`.
    private_revision: u64,
    registry: Arc<Registry>,
    queue: Vec<Action>,
    toasts: Vec<(Status, String)>,
    inbox: HashMap<PanelId, Vec<Box<dyn PanelAction>>>,
    panels: BTreeSet<PanelId>,
    pub(crate) jobs: Vec<NodeActionJob>,
    pub(crate) io_jobs: Vec<IoJob>,
    io: Option<IoThreads>,
    preview_pending: Option<bool>,
    /// A prefs write runs on the IO thread (`dispatch::save_prefs` waits for it).
    pub(crate) prefs_writing: bool,
    /// The prefs changed while a write ran: write them again when it ends.
    pub(crate) prefs_resave: bool,
    pub(crate) dragging: bool,
    pub(crate) discard_ok: bool,
    clock: f64,
    epoch: Instant,
    /// How often the document was replaced (open, new, revert, recover).
    documents_replaced: u64,
    /// The newest preview generation when the document was replaced: results up to it show the
    /// document before.
    foreign_previews: u64,
}

impl std::fmt::Debug for AppState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppState")
            .field("doc", &self.doc.name())
            .field("revision", &self.doc.revision())
            .field("undo", &self.history.len())
            .field("selection", &self.selection.len())
            .field("queue", &self.queue.len())
            .finish()
    }
}

impl Default for AppState {
    /// A state with an empty registry and default prefs (no file is read).
    fn default() -> Self {
        Self::new(Arc::new(Registry::new()))
    }
}

impl AppState {
    /// A state for `registry` with default prefs and an empty document. No thread starts until
    /// the first preview, file operation or node action.
    pub fn new(registry: Arc<Registry>) -> Self {
        let prefs = Prefs::default();
        let mut bridge = EngineBridge::new(registry.clone());
        bridge.set_prefs(&prefs.perf, &prefs.preview);
        let autosave = Autosaver::new(None, prefs.autosave.interval_s);
        Self {
            doc: Document::default(),
            history: History::new(),
            selection: Selection::new(),
            prefs,
            config_dir: None,
            bridge,
            autosave,
            ui: UiState::default(),
            pinned: None,
            viewed: None,
            clipboard: None,
            action_image: None,
            last_written: None,
            action_log: ActionLog::default(),
            private: SharedPrivate::default(),
            debug: None,
            log_dir: None,
            last_run: None,
            log_error_told: false,
            compute_to_store: None,
            private_revision: 0,
            registry,
            queue: Vec::new(),
            toasts: Vec::new(),
            inbox: HashMap::new(),
            panels: BTreeSet::new(),
            jobs: Vec::new(),
            io_jobs: Vec::new(),
            io: None,
            preview_pending: None,
            prefs_writing: false,
            prefs_resave: false,
            dragging: false,
            discard_ok: false,
            clock: 0.0,
            epoch: Instant::now(),
            documents_replaced: 0,
            foreign_previews: 0,
        }
    }

    /// Load prefs from `dir` (`None` = [`prefs::config_dir`]); a warning becomes a toast.
    pub fn with_config_dir(mut self, dir: Option<PathBuf>) -> Self {
        let dir = dir.or_else(prefs::config_dir);
        if let Some(d) = &dir {
            let (p, warning) = Prefs::load(d);
            if let Some(w) = warning {
                self.toast(Status::Warning, w);
            }
            self.ui.apply_layout_prefs(&p.ui.layout);
            self.set_prefs_inner(p);
        }
        self.config_dir = dir;
        self
    }

    /// Use this autosave folder instead of `$XDG_STATE_HOME/terrane/autosave`.
    pub fn with_autosave_dir(mut self, dir: PathBuf) -> Self {
        let i = self.prefs.autosave.interval_s;
        self.autosave = Autosaver::new(Some(dir), i);
        self.autosave
            .configure(self.prefs.autosave.enabled, self.prefs.autosave.interval_s);
        self
    }

    /// Open `doc` as the document (clears undo and selection).
    pub fn with_document(mut self, doc: Document) -> Self {
        self.replace_document(doc);
        self
    }

    pub(crate) fn set_prefs_inner(&mut self, mut p: Prefs) {
        p.clamp();
        self.bridge.set_prefs(&p.perf, &p.preview);
        self.autosave
            .configure(p.autosave.enabled, p.autosave.interval_s);
        if p.perf.compute != ComputePolicy::CpuOnly {
            // the user chose another one
            self.compute_to_store = None;
        }
        self.prefs = p;
    }

    /// The node registry.
    pub fn registry(&self) -> &Arc<Registry> {
        &self.registry
    }

    /// Queue an action; it runs after the panels of this frame.
    pub fn queue(&mut self, a: Action) {
        self.queue.push(a);
    }

    /// Queue an action by id (no arguments); unknown ids give a toast.
    pub fn queue_id(&mut self, id: &str) {
        match Action::from_id(id, &serde_json::Value::Null) {
            Ok(a) => self.queue(a),
            Err(e) => self.toast(Status::Error, e),
        }
    }

    /// Take the queued actions.
    pub fn take_queue(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.queue)
    }

    /// Queued actions.
    pub fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Show a toast.
    pub fn toast(&mut self, status: Status, text: impl Into<String>) {
        self.toasts.push((status, text.into()));
    }

    /// Toasts waiting to be shown.
    pub fn pending_toasts(&self) -> &[(Status, String)] {
        &self.toasts
    }

    /// Move waiting toasts (and the bridge's) into the window's toast queue.
    pub fn drain_toasts_into(&mut self, t: &mut Toasts) {
        let mut all = std::mem::take(&mut self.toasts);
        all.extend(self.bridge.take_toasts());
        for (s, text) in all {
            t.push(s, text);
        }
    }

    /// The core tells which panels exist (actions for missing panels answer "not available").
    pub fn set_panels(&mut self, ids: impl IntoIterator<Item = PanelId>) {
        self.panels = ids.into_iter().collect();
    }

    /// True if a panel with this id is registered.
    pub fn has_panel(&self, id: PanelId) -> bool {
        self.panels.contains(&id)
    }

    /// Deliver a panel action to the panel's inbox.
    pub fn post_to_panel(&mut self, id: PanelId, a: Box<dyn PanelAction>) {
        self.inbox.entry(id).or_default().push(a);
    }

    /// Whether actions wait for panel `id`.
    pub fn has_panel_actions(&self, id: PanelId) -> bool {
        self.inbox.get(&id).is_some_and(|v| !v.is_empty())
    }

    /// The panel's actions since its last frame.
    pub fn take_panel_actions(&mut self, id: PanelId) -> Vec<Box<dyn PanelAction>> {
        self.inbox.remove(&id).unwrap_or_default()
    }

    /// The IO threads (started on first use).
    pub fn io(&mut self) -> Option<&IoThreads> {
        if self.io.is_none() {
            match IoThreads::start() {
                Ok(io) => self.io = Some(io),
                Err(e) => {
                    self.toast(Status::Error, format!("File threads could not start: {e}"));
                    return None;
                }
            }
        }
        self.io.as_ref()
    }

    /// Commit a transaction as one undo step and schedule a preview when it changes the graph.
    pub fn commit(&mut self, tx: Transaction) -> Result<(), EditError> {
        let preview = tx.affects_preview();
        let drag = tx.coalesce.is_some();
        self.history.commit(&mut self.doc, tx)?;
        self.selection.retain_existing(&self.doc.project.graph);
        if preview {
            self.dragging = drag;
            self.schedule_preview(drag);
        }
        Ok(())
    }

    /// Ask for a preview at the end of this frame.
    pub fn schedule_preview(&mut self, dragging: bool) {
        self.preview_pending = Some(self.preview_pending.unwrap_or(false) || dragging);
    }

    /// Where the failure of node `id` is, if it has one now: in the main preview, else in the
    /// picture of its card. A node with a result has none.
    pub(crate) fn failure_source(&self, id: NodeId) -> Option<&BTreeMap<NodeId, NodeStatusInfo>> {
        let main = self.bridge.statuses();
        match main.get(&id) {
            Some(s)
                if s.failure.is_some()
                    || matches!(s.state, NodeState::Error(_) | NodeState::Blocked(_)) =>
            {
                Some(main)
            }
            Some(s) if matches!(s.state, NodeState::Done | NodeState::Cached) => None,
            _ => Some(&self.ui.card_failures).filter(|c| c.contains_key(&id)),
        }
    }

    /// Why node `id` has no result, for its card and for everything that opens from it.
    pub fn failure_of(&self, id: NodeId) -> Option<Explanation> {
        let from = self.failure_source(id)?;
        failure::explain(&self.doc.project.graph, &self.registry, from, id)
    }

    /// The text of "Copy details" for [`Self::failure_of`], without private names: it goes into a
    /// problem report. The screen shows the names.
    pub fn failure_details(&self, id: NodeId) -> Option<String> {
        let from = self.failure_source(id)?;
        let clean = |text: &str| private::clean_with(&self.private, text);
        failure::details(&self.doc.project.graph, &self.registry, from, id, clean)
    }

    /// Do what the fix button of a failure of node `id` says.
    pub fn run_fix(&mut self, id: NodeId, fix: FixAction) {
        match fix {
            FixAction::ResetParams => {
                self.queue(Action::Select(vec![id]));
                self.queue(Action::ResetParams);
            }
            FixAction::Select(n) => self.queue(Action::Select(vec![n])),
            FixAction::Retry => self.schedule_preview(false),
            FixAction::FitInside => {
                let fit = Edit::SetParam {
                    node: id,
                    param: "fit".into(),
                    value: Some(terrane_core::params::ParamValue::Enum("contain".into())),
                };
                self.history.seal();
                self.queue(Action::Apply(Transaction::single(fit)));
            }
        }
    }

    /// The picture does not show the open document yet, or a node action runs.
    pub fn is_calculating(&self) -> bool {
        self.preview_pending.is_some()
            || self.bridge.preview_waits()
            || !self.bridge.is_idle()
            || !self.jobs.is_empty()
    }

    /// A preview, a node action or a file job runs: its result is taken in a later frame.
    pub(crate) fn waits_for_work(&self) -> bool {
        !self.bridge.is_idle() || !self.jobs.is_empty() || !self.io_jobs.is_empty()
    }

    /// An action of a node runs (a render, an export).
    pub fn runs_node_action(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// The output the preview shows: pinned, else viewed, else the default sink.
    pub fn preview_target(&self) -> Option<PortRef> {
        let g = &self.doc.project.graph;
        let alive = |p: &&PortRef| g.nodes.contains_key(&p.node);
        self.pinned
            .as_ref()
            .filter(alive)
            .or(self.viewed.as_ref().filter(alive))
            .cloned()
            .or_else(|| default_target(g, &self.registry))
    }

    /// The output port shown for a node.
    pub fn output_port(&self, node: NodeId) -> Option<PortRef> {
        output_of(&self.doc.project.graph, &self.registry, node).map(|o| PortRef::new(node, o))
    }

    /// A document is being read (File > Open).
    pub fn is_opening(&self) -> bool {
        let open = |j: &IoJob| matches!(j, IoJob::Open { .. });
        self.io_jobs.iter().any(open)
    }

    /// The project file that is being read, or whose turn comes at the end of this frame.
    pub fn opening(&self) -> Option<PathBuf> {
        let read = self.io_jobs.iter().rev().find_map(|j| match j {
            IoJob::Open { path, .. } => Some(path),
            _ => None,
        });
        let queued = self.queue.iter().rev().find_map(|a| match a {
            Action::Open(path) => Some(path),
            _ => None,
        });
        queued.or(read).cloned()
    }

    /// Calculate on the CPU in this run; the user's choice stays in the prefs file.
    pub fn cpu_for_this_run(&mut self) {
        let mut p = self.prefs.clone();
        let chosen = std::mem::replace(&mut p.perf.compute, ComputePolicy::CpuOnly);
        self.set_prefs_inner(p);
        self.compute_to_store = Some(chosen);
    }

    /// The prefs as they go to the file.
    pub(crate) fn prefs_to_store(&self) -> Prefs {
        let mut p = self.prefs.clone();
        if let Some(chosen) = self.compute_to_store {
            p.perf.compute = chosen;
        }
        p
    }

    /// Replace the document: clears undo, selection, pin and view; schedules a preview. The autosave
    /// of the document before goes away, because the user has agreed to discard it.
    pub fn replace_document(&mut self, doc: Document) {
        self.autosave.discard();
        self.doc = doc;
        self.note_private();
        self.documents_replaced += 1;
        self.foreign_previews = self.bridge.generation_issued();
        self.history.clear();
        self.selection.clear();
        self.ui.wire_report = None;
        self.pinned = None;
        self.viewed = None;
        self.action_image = None;
        self.schedule_preview(false);
    }

    /// Turn debug mode on or off. Off closes the log file.
    pub fn set_debug(&mut self, on: bool) {
        if on == self.debug.is_some() {
            return;
        }
        self.debug = None;
        if !on {
            return;
        }
        let (debug, error) = DebugState::start(self);
        self.debug = Some(Box::new(debug));
        if let Some(e) = error
            && !std::mem::replace(&mut self.log_error_told, true)
        {
            let e = e.to_string();
            let reason = e.split(" (os error").next().unwrap_or(&e);
            self.toast(
                Status::Error,
                format!("Cannot write the log file: {reason}"),
            );
        }
    }

    /// Look for a run that ended without a clean end, and write a report about it. This runs also
    /// with debug mode off: the run before could have it on.
    pub fn look_for_last_run(&mut self) {
        let dir = self.log_dir.clone();
        self.last_run = dir.and_then(|d| Search::start(d, self.private.clone()));
    }

    /// The end of a frame of `ms` milliseconds, for debug mode.
    pub fn debug_frame(&mut self, toasts: &[Toast], gpu: &GpuHandles, ms: f64) {
        if let Some(mut d) = self.debug.take() {
            d.after_frame(self, toasts, gpu, ms);
            self.debug = Some(d);
        }
    }

    /// Remember the names in the document as private. This runs also with debug mode off, after
    /// each edit and not at the crash: then the document can be half changed, it can be gone
    /// already, and a name that was changed since is not in it. It takes about 0.3 ms with 1000
    /// nodes.
    pub fn note_private(&mut self) {
        self.private_revision = self.doc.revision();
        private::with(&self.private, |p| {
            p.document(&self.doc, &self.registry);
            self.prefs.recents.iter().for_each(|r| p.path(r));
        });
    }

    /// The latest preview result while it shows the open document: `None` after another document
    /// was opened until its first rung, and when the document has nothing to preview. The
    /// bridge's own `latest` keeps the last picture in both cases.
    pub fn document_preview(&self) -> Option<&PreviewResult> {
        self.preview_target()?;
        self.bridge.latest().filter(|l| {
            self.is_document_preview(l.generation)
                && self.doc.project.graph.nodes.contains_key(&l.target.node)
        })
    }

    /// Whether the preview of this generation was asked for the open document.
    pub fn is_document_preview(&self, generation: u64) -> bool {
        generation > self.foreign_previews
    }

    /// Changes whenever [`AppState::replace_document`] puts another document in place, also one
    /// from the same file with the same name (panels that keep per-document view state watch it;
    /// file jobs apply their result only to the document they started for).
    pub fn document_generation(&self) -> u64 {
        self.documents_replaced
    }

    /// The app clock in seconds (wall clock, or the virtual clock set by [`AppState::frame_at`]).
    pub fn clock(&self) -> f64 {
        self.clock
    }

    /// Seconds since the app started.
    pub(crate) fn wall_clock(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }

    /// Once per frame with the wall clock: see [`AppState::frame_at`].
    pub fn frame(&mut self) {
        self.frame_at(self.wall_clock());
    }

    /// Once per frame, before the panels: preview events, finished node actions and file jobs,
    /// the autosave timer. `now` is the app clock in seconds (the automation's virtual clock).
    pub fn frame_at(&mut self, now: f64) {
        self.frame_with(now, true);
    }

    /// [`AppState::frame_at`]; without `take_results` the finished work waits for a later frame
    /// ([`terrane_ui_kit::press`]).
    pub(crate) fn frame_with(&mut self, now: f64, take_results: bool) {
        self.clock = now;
        if take_results {
            self.bridge.poll();
            crate::dispatch::poll_jobs(self);
        }
        if self.io.is_some() || self.doc.is_dirty() {
            let ev = match self.io() {
                Some(_) => {
                    let io = self.io.take();
                    let ev = io
                        .as_ref()
                        .and_then(|io| self.autosave.tick(now, &self.doc, io));
                    self.io = io;
                    ev
                }
                None => None,
            };
            if let Some(AutosaveEvent::Failed(m)) = ev {
                self.toast(Status::Warning, m);
            }
        }
    }

    /// The time until the autosave needs a frame.
    pub(crate) fn next_autosave_look(&self) -> Option<Duration> {
        self.autosave.next_look(self.clock, &self.doc)
    }

    /// After the panels: run the queued actions, then send a pending preview request.
    pub fn end_frame(&mut self) {
        let ran = crate::dispatch::run_queue(self);
        self.action_log.record(&ran);
        if self.doc.revision() != self.private_revision {
            self.note_private();
        }
        if self.bridge.build_running() {
            // The build needs the memory: the preview comes after it, and not as a drag.
            if self.preview_pending.take().is_some() {
                self.bridge.hold_preview();
            }
            return;
        }
        let waited = self.bridge.take_waiting_preview().then_some(false);
        if let Some(dragging) = self.preview_pending.take().or(waited) {
            let target = self.preview_target();
            self.bridge.request_preview(&self.doc, target, dragging);
        }
    }

    /// Run frames until no preview, node action or file job is running, or `timeout` passed
    /// (tests and the automation outside the UI thread). Returns true when idle.
    pub fn run_until_idle(&mut self, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        loop {
            self.frame();
            self.end_frame();
            let idle = self.bridge.is_idle()
                && self.jobs.is_empty()
                && self.io_jobs.is_empty()
                && self.queue.is_empty()
                && self.preview_pending.is_none();
            if idle {
                return true;
            }
            if Instant::now() >= end {
                return false;
            }
            if !self.bridge.is_idle() {
                self.bridge.wait_idle(Duration::from_millis(20));
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edits::Edit;
    use terrane_core::graph::NodeDoc;

    #[test]
    fn the_action_log_keeps_the_last_actions_with_their_outcome() {
        let mut s = AppState::default();
        s.queue(Action::Undo);
        s.queue(Action::NodeHelp);
        s.end_frame();
        let log: Vec<_> = s.action_log.records().cloned().collect();
        assert_eq!(
            log,
            [
                ActionRecord {
                    seq: 1,
                    id: "edit.undo",
                    ok: true,
                    finished: None,
                },
                ActionRecord {
                    seq: 2,
                    id: "graph.help",
                    ok: false,
                    finished: None,
                },
            ],
            "no help panel: not available"
        );
        for _ in 0..ACTION_LOG_LEN {
            s.queue(Action::Redo);
        }
        s.end_frame();
        let seqs: Vec<u64> = s.action_log.records().map(|r| r.seq).collect();
        assert_eq!(seqs.len(), ACTION_LOG_LEN);
        assert_eq!(seqs.first(), Some(&3));
        assert_eq!(seqs.last(), Some(&(2 + ACTION_LOG_LEN as u64)));
    }

    #[test]
    fn queue_toasts_inbox_and_panes() {
        let mut s = AppState::default();
        s.queue_id("edit.undo");
        s.queue_id("nope");
        assert_eq!(s.queued(), 1);
        assert_eq!(s.take_queue().len(), 1);
        assert_eq!(s.pending_toasts().len(), 1);
        let mut t = Toasts::new();
        s.drain_toasts_into(&mut t);
        assert_eq!(t.len(), 1);
        assert!(s.pending_toasts().is_empty());
        s.set_panels([PanelId("graph")]);
        assert!(s.has_panel(PanelId("graph")) && !s.has_panel(PanelId("x")));
        assert!(s.take_panel_actions(PanelId("graph")).is_empty());
        assert_eq!(s.ui.pane_name(), "viewport");
        assert!(format!("{s:?}").contains("AppState"));
        assert!(s.io().is_some());
        assert_eq!(s.clock(), 0.0);
    }

    #[test]
    fn commit_marks_preview_and_replace_document_clears() {
        let mut s = AppState::default();
        let id = NodeId(s.doc.project.graph.next_id);
        s.commit(Transaction::single(Edit::AddNode {
            id,
            node: NodeDoc::new("x"),
        }))
        .expect("commit");
        assert!(s.preview_pending.is_some());
        s.selection.select(id);
        s.pinned = Some(PortRef::new(id, "o"));
        // the pin of an existing node is the target
        assert_eq!(s.preview_target(), Some(PortRef::new(id, "o")));
        assert_eq!(s.output_port(id), None, "unknown type has no outputs");
        let generation = s.document_generation();
        s.replace_document(Document::new("B"));
        assert!(s.selection.is_empty() && s.pinned.is_none() && !s.history.can_undo());
        assert_eq!(s.document_generation(), generation + 1);
        assert_eq!(s.preview_target(), None);
        let s2 = AppState::default().with_document(Document::new("C"));
        assert_eq!(s2.doc.name(), "C");
    }

    #[test]
    fn prefs_from_a_config_dir() {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(
            dir.path().join(prefs::PREFS_FILE),
            r#"{"perf":{"threads":"2"}}"#,
        )
        .expect("write");
        let s = AppState::default().with_config_dir(Some(dir.path().to_path_buf()));
        assert_eq!(
            s.prefs.perf.threads,
            terrane_core::eval::threads::ThreadSetting::Count(2)
        );
        assert_eq!(s.config_dir.as_deref(), Some(dir.path()));
        let s = AppState::default().with_autosave_dir(dir.path().to_path_buf());
        assert_eq!(s.autosave.dir().as_deref(), Some(dir.path()));
    }
}
