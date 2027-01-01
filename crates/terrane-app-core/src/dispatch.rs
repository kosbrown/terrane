//! The action dispatcher (plan 2.8). Owner: A1.
//!
//! [`dispatch`] runs one [`Action`] against the [`AppState`]. Document changes go through
//! transactions (one undo step each); file reads and writes go to the IO threads; node actions run
//! on a worker. Actions whose feature belongs to a panel that is not registered yet answer
//! [`Outcome::NotAvailable`] ("<label>: Not available yet."); when that panel is registered they
//! are delivered to its inbox as a [`Forwarded`] panel action. [`run_queue`] runs the queued
//! actions of a frame and turns refusals and failures into toasts.

use std::any::Any;
use std::path::PathBuf;

use serde_json::{Value, json};
use terrane_core::data::Connect;
use terrane_core::graph::{Edge, GraphOp, GraphPatch, NodeDoc, NodeId, PortRef, fresh_params};
use terrane_core::project::format::{Loaded, Project};
use terrane_ui_kit::tokens::Status;

use crate::action::{Action, PanelAction, Tool, TypePort};
use crate::core::NOT_AVAILABLE;
use crate::edits::{Edit, Transaction};
use crate::layout::Maximized;
use crate::new_node_previews;
use crate::node_actions::{self, ActionRequest, Applied};
use crate::panel::PanelId;
use crate::state::document::Document;
use crate::state::prefs::{MissingNodes, PREVIEW_RES_RANGE, UI_SCALE_STEP, clamp_scale};
use crate::state::{
    AppState, Combined, Confirm, ConfirmThen, FileRequest, IoJob, PANES, WireReport,
};
use crate::wiring::{self, AddRules, Choice, Wiring};

/// Clipboard format id of copied nodes.
pub const CLIPBOARD_FORMAT: &str = "terrane.nodes";
/// Offset of pasted and duplicated nodes (canvas units).
pub const PASTE_OFFSET: [f32; 2] = [24.0, 24.0];

/// What an action did.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// Done (or nothing to do).
    Done,
    /// Started in the background (file, node action); the result comes as a toast or a change.
    Started,
    /// The feature has not landed: "<label>: Not available yet."
    NotAvailable(String),
    /// Not allowed now, with the reason ("This would create a loop").
    Refused(String),
    /// Something went wrong.
    Failed(String),
}

impl Outcome {
    /// The toast of this outcome, if any.
    pub fn toast(&self) -> Option<(Status, String)> {
        match self {
            Outcome::Done | Outcome::Started => None,
            Outcome::NotAvailable(label) => {
                Some((Status::Info, format!("{label}: {NOT_AVAILABLE}")))
            }
            Outcome::Refused(m) => Some((Status::Warning, m.clone())),
            Outcome::Failed(m) => Some((Status::Error, m.clone())),
        }
    }
}

/// An action forwarded to the panel that implements it (for example "Tidy layout" to the graph
/// panel). The panel takes it from its inbox and matches `action`.
#[derive(Debug)]
pub struct Forwarded {
    pub action: Action,
}

impl PanelAction for Forwarded {
    fn label(&self) -> String {
        self.action.label()
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

/// The panel that implements an action of the enum, for actions A1 does not implement itself.
pub fn owner_panel(a: &Action) -> Option<PanelId> {
    use Action::*;
    Some(PanelId(match a {
        QuickAdd | Tidy | AddFrame | WhyFailed => "graph",
        Frame | TopView | ToggleProjection | ToggleGlobe | CameraPreset(_) | ToggleLayer(_)
        | ReferenceOverlay | Variations => "viewport",
        Render => "render",
        AddNodeDialog | LibrarySearch | LibraryFilter(_) => "sidebar",
        Build | CancelBuild | BuildPlan | OpenBuildFolder => "build",
        Settings => "settings",
        NodeHelp | NodeReference(_) | Shortcuts | About => "help",
        Welcome => "welcome",
        CheckUpdates => "update",
        Tutorials | StartLesson { .. } | Tour(_) | TutorialStep(_) => "tutorial",
        Import | ImportPath { .. } => "import",
        Generate | GenerateHeightmap(_) | SaveHeightmap | SaveHeightmapTo(_) => "generate",
        Export | ExportColorImage | ExportColorImageTo(_) => {
            crate::map_style::export::EXPORT_PANEL.0
        }
        LiveLink => "live_link",
        Tool(t) if *t != self::Tool::Navigate => "viewport",
        MoveMode(_) => "viewport",
        _ => return None,
    }))
}

/// Run the queued actions; toasts for refusals and failures. Returns the outcomes.
pub fn run_queue(state: &mut AppState) -> Vec<(&'static str, Outcome)> {
    let mut out = Vec::new();
    // Actions can queue further actions (a confirmation); run until the queue is empty, at most
    // a few rounds.
    for _ in 0..4 {
        let q = state.take_queue();
        if q.is_empty() {
            break;
        }
        for a in q {
            let id = a.id();
            let o = dispatch(state, a);
            if let Some((s, t)) = o.toast() {
                state.toast(s, t);
            }
            out.push((id, o));
        }
    }
    out
}

/// True if the action id can run now (menu items are greyed out otherwise).
pub fn is_enabled(state: &AppState, id: &str) -> bool {
    let has_sel = !state.selection.nodes().is_empty();
    match id {
        "edit.undo" => state.history.can_undo(),
        "edit.redo" => state.history.can_redo(),
        "edit.cut" | "edit.copy" | "edit.duplicate" | "edit.delete" | "graph.bypass"
        | "graph.reset" => has_sel,
        "edit.paste" => state.clipboard.is_some(),
        "edit.select_all" | "graph.auto_connect" => !state.doc.project.graph.nodes.is_empty(),
        "graph.pin" => has_sel || state.pinned.is_some(),
        "graph.add_missing" => state.selection.primary().is_some_and(|n| {
            let w = Wiring::new(&state.doc.project.graph, state.registry());
            !w.needs(n).is_empty()
        }),
        "graph.failure" => {
            let node = state.selection.primary();
            node.is_some_and(|n| state.failure_of(n).is_some())
        }
        "file.revert" => state.doc.path.is_some() && state.doc.is_dirty(),
        "build.cancel" => state.bridge.build_running(),
        // The Globe view does not wrap the Flat 2D map (the viewport says why).
        "view.globe" => {
            crate::menus::stored_view(state, "mode").and_then(serde_json::Value::as_str)
                != Some("flat2d")
        }
        // Only Navigate works on the globe (the tools edit in flat world metres).
        "tool.move" | "tool.rotate" | "tool.scale" | "tool.path" | "tool.paint" | "tool.region"
        | "tool.places" => !crate::menus::globe_shown(state),
        "file.export" | "file.export_color_image" => {
            crate::map_style::export::colour_source(&state.doc.project.graph, None).is_some()
        }
        id if crate::map_style::MapStyleKind::of_action(id).is_some() => {
            crate::map_style::can_apply(&state.doc.project)
        }
        _ => true,
    }
}

fn tx_outcome(state: &mut AppState, tx: Transaction) -> Outcome {
    commit_with_previews(state, tx)
}

/// Commit `tx`; new nodes that it adds get their card preview in the same undo step
/// ([`crate::new_node_previews`]). Above the node limit the graph shows its notice.
fn commit_with_previews(state: &mut AppState, mut tx: Transaction) -> Outcome {
    let reg = state.registry().clone();
    let added = new_node_previews::add_previews(&state.doc.project, &reg, &mut tx);
    match state.commit(tx) {
        Ok(()) => {
            state.ui.preview_limit =
                (added == new_node_previews::Added::Limited).then(|| state.doc.revision());
            Outcome::Done
        }
        Err(e) => Outcome::Refused(e.to_string()),
    }
}

/// Ask before throwing away unsaved changes: returns `true` when the action may run now.
fn may_discard(state: &mut AppState, then: ConfirmThen) -> bool {
    if !state.doc.is_dirty() || std::mem::take(&mut state.discard_ok) {
        return true;
    }
    state.ui.confirm = Some(Confirm {
        title: format!("Discard changes to {}?", state.doc.name()),
        message: "Your changes will be lost if you do not save them.".into(),
        confirm: "Discard changes".into(),
        then,
    });
    false
}

/// The user answered a confirmation sheet: run its action (`true`) or drop it.
pub fn answer_confirm(state: &mut AppState, confirmed: bool) {
    let Some(c) = state.ui.confirm.take() else {
        return;
    };
    if !confirmed {
        return;
    }
    state.discard_ok = true;
    let a = match c.then {
        ConfirmThen::New => Action::New,
        ConfirmThen::Open(p) => Action::Open(p),
        ConfirmThen::OpenDialog => Action::OpenDialog,
        ConfirmThen::Revert => Action::Revert,
        ConfirmThen::Recover(p) => Action::Recover(p),
        ConfirmThen::Quit => Action::Quit,
    };
    state.queue(a);
}

/// Run one action.
pub fn dispatch(state: &mut AppState, mut action: Action) -> Outcome {
    if let Some(p) = owner_panel(&action) {
        let label = action.label();
        return if state.has_panel(p) {
            state.post_to_panel(p, Box::new(Forwarded { action }));
            Outcome::Done
        } else {
            Outcome::NotAvailable(label)
        };
    }
    for route in ROUTES {
        match route(state, action) {
            Routed::Handled(outcome) => return outcome,
            Routed::NotMine(not_mine) => action = not_mine,
        }
    }
    // No group handles it; the panel-owned actions were forwarded above.
    Outcome::NotAvailable(action.label())
}

/// What a group function returns: the outcome, or the action back when it is not in its group.
enum Routed {
    Handled(Outcome),
    NotMine(Action),
}

/// The group functions [`dispatch`] tries in turn. The groups do not overlap.
const ROUTES: [fn(&mut AppState, Action) -> Routed; 6] = [
    file_action,
    edit_action,
    view_action,
    graph_action,
    terrain_action,
    window_action,
];

/// The File actions: new, open, save, revert, recover, close and quit.
fn file_action(state: &mut AppState, action: Action) -> Routed {
    use Action::*;
    Routed::Handled(match action {
        New => {
            if may_discard(state, ConfirmThen::New) {
                state.replace_document(Document::new("Untitled"));
            }
            Outcome::Done
        }
        NewWindow => spawn_new_window(),
        OpenDialog => {
            if may_discard(state, ConfirmThen::OpenDialog) {
                state.ui.file_request = Some(FileRequest::Open);
            }
            Outcome::Done
        }
        Open(path) => {
            if !may_discard(state, ConfirmThen::Open(path.clone())) {
                return Routed::Handled(Outcome::Done);
            }
            let Some(io) = state.io() else {
                return Routed::Handled(Outcome::Failed("File threads are not running.".into()));
            };
            let ticket = Project::load_on(io, path.clone());
            // The last Open asked for wins: an earlier one still reading is dropped.
            state.io_jobs.retain(|j| !matches!(j, IoJob::Open { .. }));
            let document = state.document_generation();
            state.io_jobs.push(IoJob::Open {
                path,
                document,
                ticket,
            });
            Outcome::Started
        }
        OpenRecent(i) => match state.prefs.recents.get(i).cloned() {
            Some(p) => dispatch(state, Open(p)),
            None => Outcome::Refused("There is no such recent file.".into()),
        },
        Save => match state.doc.path.clone() {
            Some(p) => save_to(state, p),
            None => {
                state.ui.file_request = Some(FileRequest::SaveAs);
                Outcome::Done
            }
        },
        SaveAsDialog => {
            state.ui.file_request = Some(FileRequest::SaveAs);
            Outcome::Done
        }
        SaveTo(p) => save_to(state, p),
        Revert => match state.doc.path.clone() {
            Some(p) => {
                if may_discard(state, ConfirmThen::Revert) {
                    state.discard_ok = true;
                    dispatch(state, Open(p))
                } else {
                    Outcome::Done
                }
            }
            None => Outcome::Refused("The document has not been saved yet.".into()),
        },
        Recover(p) => recover_from(state, p),
        Close | Quit => {
            if may_discard(state, ConfirmThen::Quit) {
                state.ui.quit = true;
            }
            Outcome::Done
        }
        not_mine => return Routed::NotMine(not_mine),
    })
}

/// Start a second instance of the app in its own process (one document per window).
fn spawn_new_window() -> Outcome {
    match std::env::current_exe() {
        Ok(exe) => spawn_window(&exe),
        Err(e) => Outcome::Failed(format!("A new window could not start: {e}")),
    }
}

/// Start `exe` as an independent process; a thread waits for it so that it does not stay a
/// zombie when it closes before this window does.
fn spawn_window(exe: &std::path::Path) -> Outcome {
    match std::process::Command::new(exe).spawn() {
        Ok(mut child) => {
            let _ = std::thread::Builder::new()
                .name("new-window-reaper".into())
                .spawn(move || child.wait());
            Outcome::Done
        }
        Err(e) => Outcome::Failed(format!("A new window could not start: {e}")),
    }
}

/// Replace the document with the one recovered from the autosave file `p` (after asking to
/// discard unsaved changes); the recovery warnings become toasts.
fn recover_from(state: &mut AppState, p: PathBuf) -> Outcome {
    if !may_discard(state, ConfirmThen::Recover(p.clone())) {
        return Outcome::Done;
    }
    match crate::state::autosave::recover_into(state, &p) {
        Ok(warnings) => {
            for w in warnings {
                state.toast(Status::Warning, w);
            }
            Outcome::Done
        }
        Err(e) => Outcome::Failed(e),
    }
}

/// The Edit actions: undo and redo, the clipboard, delete, select all, Escape, preferences and
/// transactions.
fn edit_action(state: &mut AppState, action: Action) -> Routed {
    use Action::*;
    Routed::Handled(match action {
        Undo => match state.history.undo(&mut state.doc) {
            Ok(Some(_)) => after_history(state),
            Ok(None) => Outcome::Done,
            Err(e) => Outcome::Failed(format!("Undo failed: {e}")),
        },
        Redo => match state.history.redo(&mut state.doc) {
            Ok(Some(_)) => after_history(state),
            Ok(None) => Outcome::Done,
            Err(e) => Outcome::Failed(format!("Redo failed: {e}")),
        },
        Copy => copy(state),
        Cut => match copy(state) {
            Outcome::Done => delete_nodes(state, selected(state), "Cut"),
            o => o,
        },
        Paste => paste(state),
        Duplicate => match copy_text(state) {
            Some(t) => paste_text(state, &t, "Duplicate"),
            None => Outcome::Done,
        },
        Delete => delete_nodes(state, selected(state), "Delete"),
        SelectAll => {
            state.selection.select_all(&state.doc.project.graph);
            Outcome::Done
        }
        Escape => {
            if state.ui.palette_open {
                state.ui.palette_open = false;
            } else if state.ui.confirm.is_some() {
                state.ui.confirm = None;
            } else {
                state.selection.clear();
            }
            Outcome::Done
        }
        SetPrefs(p) => {
            state.set_prefs_inner(*p);
            save_prefs(state);
            Outcome::Done
        }
        Apply(tx) => tx_outcome(state, tx),
        not_mine => return Routed::NotMine(not_mine),
    })
}

/// The View actions: panel visibility, the editor tab, UI zoom, theme and pane focus.
fn view_action(state: &mut AppState, action: Action) -> Routed {
    use Action::*;
    match action {
        ToggleSidebar => {
            let l = &mut state.ui.layout;
            if l.fit.library_forced {
                // the window is too narrow for the library: it opens as a sheet
                l.library_sheet = !l.library_sheet;
                state.ui.sidebar_visible |= l.library_sheet;
            } else {
                l.library_sheet = false;
                state.ui.sidebar_visible = !state.ui.sidebar_visible;
            }
            save_prefs(state);
        }
        ToggleInspector => {
            state.ui.inspector_visible = !state.ui.inspector_visible;
            save_prefs(state);
        }
        ToggleGraphPanel => {
            state.ui.layout.toggle_graph();
            save_prefs(state);
        }
        MaximizeViewport | MaximizeGraph => {
            state
                .ui
                .layout
                .toggle_maximized(if matches!(action, MaximizeGraph) {
                    Maximized::Graph
                } else {
                    Maximized::Viewport
                });
            save_prefs(state);
        }
        ToggleMinimap => {
            state.ui.layout.minimap = !state.ui.layout.minimap;
            save_prefs(state);
        }
        ResetLayout => {
            state.ui.layout.reset();
            state.ui.sidebar_visible = true;
            state.ui.inspector_visible = true;
            save_prefs(state);
        }
        ShowGraph => state.ui.editor_tab = "graph",
        ShowStack => state.ui.editor_tab = "stack",
        ZoomIn | ZoomOut | ZoomReset => {
            let s = state.prefs.ui.scale;
            state.prefs.ui.scale = match action {
                ZoomIn => clamp_scale(s + UI_SCALE_STEP),
                ZoomOut => clamp_scale(s - UI_SCALE_STEP),
                _ => 1.0,
            };
            save_prefs(state);
        }
        ToggleTheme => {
            state.prefs.ui.theme = if state.prefs.ui.theme == "light" {
                "dark".into()
            } else {
                "light".into()
            };
            save_prefs(state);
        }
        GraphHints => {
            state.prefs.ui.graph_hints = !state.prefs.ui.graph_hints;
            save_prefs(state);
        }
        DebugMode => {
            let on = state.debug.is_none();
            state.set_debug(on);
            if let Some(d) = &mut state.debug {
                d.window_open = true;
            }
            state.prefs.ui.debug_mode = on;
            save_prefs(state);
        }
        NextPane => state.ui.go_to_pane(next_pane(&state.ui, 1)),
        PrevPane => state.ui.go_to_pane(next_pane(&state.ui, PANES.len() - 1)),
        not_mine => return Routed::NotMine(not_mine),
    }
    Routed::Handled(Outcome::Done)
}

/// The Graph actions: node edits, selection, gestures, connections and node actions.
fn graph_action(state: &mut AppState, action: Action) -> Routed {
    use Action::*;
    Routed::Handled(match action {
        InsertNode { type_id, pos } => insert_node(state, &type_id, pos, false),
        InsertComplete { type_id, pos } => insert_node(state, &type_id, pos, true),
        ConnectTypes { from, to, add_to } => connect_types(state, &from, &to, add_to),
        AddMissing => add_missing(state),
        AutoConnect => auto_connect(state),
        ToggleBypass => edit_selected_nodes(state, "Bypass", |id, n| {
            vec![Edit::SetBypass {
                node: id,
                bypass: !n.bypass,
            }]
        }),
        PinPreview => {
            state.pinned = match (state.pinned.take(), state.selection.primary()) {
                (Some(p), Some(n)) if p.node == n => None,
                (_, Some(n)) => state.output_port(n),
                (_, None) => None,
            };
            state.schedule_preview(false);
            Outcome::Done
        }
        ViewNode(n) => match state.output_port(n) {
            Some(p) => {
                state.viewed = Some(p);
                state.schedule_preview(false);
                Outcome::Done
            }
            None => Outcome::Refused("This node has no output to view.".into()),
        },
        ResetParams => {
            let reg = state.registry().clone();
            edit_selected_nodes(state, "Reset parameters", |id, n| {
                // The values of a new node; every other stored value goes (then it is the default).
                let new = reg.spec(&n.type_id).map(fresh_params).unwrap_or_default();
                let old = n.params.iter().filter(|(k, _)| new.get(k).is_none());
                old.map(|(k, _)| (k.to_string(), None))
                    .chain(new.iter().map(|(k, v)| (k.to_string(), Some(v.clone()))))
                    .map(|(param, value)| Edit::SetParam {
                        node: id,
                        param,
                        value,
                    })
                    .collect()
            })
        }
        Select(ids) => {
            let g = &state.doc.project.graph;
            let ids: Vec<NodeId> = ids
                .into_iter()
                .filter(|i| g.nodes.contains_key(i))
                .collect();
            state.selection.set(ids);
            Outcome::Done
        }
        SetParam {
            node,
            param,
            value,
            drag,
        } => gesture_tx(
            state,
            Transaction::single(Edit::SetParam { node, param, value }),
            drag,
        ),
        EndGesture => {
            state.history.seal();
            if std::mem::take(&mut state.dragging) {
                // the release refines the drag preview (plan 2.4)
                state.schedule_preview(false);
            }
            Outcome::Done
        }
        Connect(e) => connect(state, e),
        Combine {
            from,
            to,
            moved,
            choice,
        } => combine(state, from, to, moved, choice),
        Disconnect(e) => {
            let label = Edit::Disconnect(e.clone()).label();
            let mut ops = vec![GraphOp::Disconnect(e)];
            wiring::clean_up(&state.doc.project.graph, state.registry(), &mut ops);
            tx_outcome(state, graph_tx(label, ops))
        }
        MoveNodes { moves, drag } => {
            gesture_tx(state, Transaction::single(Edit::MoveNodes(moves)), drag)
        }
        DeleteNodes(ids) => delete_nodes(state, ids, "Delete"),
        SetResolution { node, res } => tx_outcome(
            state,
            Transaction::single(Edit::SetOverrideRes { node, res }),
        ),
        RunNodeAction {
            node,
            action,
            out_dir,
        } => run_node_action(state, node, action, out_dir),
        not_mine => return Routed::NotMine(not_mine),
    })
}

/// The Terrain actions handled here: the tool and the preview resolution.
fn terrain_action(state: &mut AppState, action: Action) -> Routed {
    use Action::*;
    Routed::Handled(match action {
        Action::Tool(_) => {
            // Navigate (the others are forwarded to the viewport in `dispatch`)
            state.ui.tool = crate::action::Tool::Navigate;
            Outcome::Done
        }
        PreviewRes(r) => set_preview_res(state, r),
        ApplyMapStyle(kind) => crate::map_style::apply(state, kind),
        not_mine => return Routed::NotMine(not_mine),
    })
}

/// The Window actions: the command palette, the sidebar and inspector tabs and panel actions.
fn window_action(state: &mut AppState, action: Action) -> Routed {
    use Action::*;
    Routed::Handled(match action {
        CommandPalette => {
            state.ui.palette_open = !state.ui.palette_open;
            Outcome::Done
        }
        SidebarTab(t) => {
            state.ui.sidebar_tab = t;
            state.ui.sidebar_visible = true;
            if state.ui.layout.fit.library_forced {
                state.ui.layout.library_sheet = true;
            }
            Outcome::Done
        }
        InspectorTab(t) => {
            state.ui.inspector_tab = t;
            state.ui.inspector_visible = true;
            Outcome::Done
        }
        Panel(id, pa) => match pa.apply(state) {
            Some(o) => o,
            None => {
                if state.has_panel(id) {
                    state.post_to_panel(id, pa);
                    Outcome::Done
                } else {
                    Outcome::NotAvailable(pa.label())
                }
            }
        },
        not_mine => return Routed::NotMine(not_mine),
    })
}

/// Set the preview resolution cap (clamped to [`PREVIEW_RES_RANGE`]), pass it to the engine
/// bridge, schedule a new preview and save the preferences.
fn set_preview_res(state: &mut AppState, r: u32) -> Outcome {
    state.prefs.preview.res_cap = r.clamp(PREVIEW_RES_RANGE.0, PREVIEW_RES_RANGE.1);
    let (perf, prev) = (state.prefs.perf.clone(), state.prefs.preview.clone());
    state.bridge.set_prefs(&perf, &prev);
    state.schedule_preview(false);
    save_prefs(state);
    Outcome::Done
}

/// Commit the transaction of one step of a gesture: with a `drag` key, the steps of one drag
/// coalesce into one undo step; without one, the transaction is an undo step of its own.
fn gesture_tx(state: &mut AppState, tx: Transaction, drag: Option<String>) -> Outcome {
    let tx = match drag {
        Some(d) => tx.coalescing(d),
        None => {
            state.history.seal();
            tx
        }
    };
    tx_outcome(state, tx)
}

/// Commit one transaction named `label` with the edits `edits` gives for each selected node.
fn edit_selected_nodes(
    state: &mut AppState,
    label: &str,
    edits: impl Fn(NodeId, &NodeDoc) -> Vec<Edit>,
) -> Outcome {
    let mut tx = Transaction::new(label);
    for id in selected(state) {
        if let Some(n) = state.doc.project.graph.nodes.get(&id) {
            for e in edits(id, n) {
                tx.push(e);
            }
        }
    }
    tx_outcome(state, tx)
}

fn after_history(state: &mut AppState) -> Outcome {
    state.selection.retain_existing(&state.doc.project.graph);
    state.schedule_preview(false);
    Outcome::Done
}

fn selected(state: &AppState) -> Vec<NodeId> {
    state.selection.nodes().iter().copied().collect()
}

/// The document name a save to `path` gives: the file's stem, else the current name.
fn name_for_path(path: &std::path::Path, current: &str) -> String {
    match path.file_stem().map(|s| s.to_string_lossy().into_owned()) {
        Some(n) if !n.is_empty() => n,
        _ => current.to_string(),
    }
}

fn save_to(state: &mut AppState, path: PathBuf) -> Outcome {
    // The document takes the file's name (one name everywhere: title bar, autosave). The file
    // is written with that name; the open document takes it only once the save succeeded, so a
    // failed Save As leaves the name as it was.
    let doc_name = name_for_path(&path, state.doc.name());
    let old_name = std::mem::replace(&mut state.doc.project.name, doc_name);
    let job = state.doc.project.save_job(path.clone());
    state.doc.project.name = old_name;
    let revision = state.doc.revision();
    let document = state.document_generation();
    let Some(io) = state.io() else {
        return Outcome::Failed("File threads are not running.".into());
    };
    match job {
        Ok(j) => {
            let ticket = io.submit(move || j.run());
            state.io_jobs.push(IoJob::Save {
                path,
                revision,
                document,
                ticket,
            });
            Outcome::Started
        }
        Err(e) => Outcome::Failed(format!("The document could not be saved: {e}")),
    }
}

/// The pane `step` places after the focused one in [`PANES`] (1 forward, `len - 1` back),
/// skipping panes that do not show (a hidden or maximized-away pane).
fn next_pane(ui: &crate::state::UiState, step: usize) -> usize {
    let n = PANES.len();
    let mut i = ui.pane % n;
    for _ in 0..n {
        i = (i + step) % n;
        if ui.pane_shown(PANES[i]) {
            return i;
        }
    }
    (ui.pane + step) % n
}

/// Write the prefs on the IO thread, with the live layout (`ui.layout`).
pub(crate) fn save_prefs(state: &mut AppState) {
    state.prefs.ui.layout = state.ui.layout_prefs();
    // one write at a time, so an older copy never lands after a newer one
    if state.prefs_writing || state.io_jobs.iter().any(|j| matches!(j, IoJob::Prefs(_))) {
        state.prefs_resave = true;
        return;
    }
    let Some(dir) = state.config_dir.clone() else {
        return;
    };
    let prefs = state.prefs_to_store();
    if let Some(io) = state.io() {
        let t = io.submit(move || prefs.save(&dir));
        state.io_jobs.push(IoJob::Prefs(t));
    }
}

/// Poll finished node actions and file jobs (called by `AppState::frame_at`).
pub fn poll_jobs(state: &mut AppState) {
    // node actions
    let mut i = 0;
    while i < state.jobs.len() {
        let Some(r) = state.jobs[i].poll() else {
            i += 1;
            continue;
        };
        let job = state.jobs.remove(i);
        match r {
            Ok(result) => {
                apply_action_result(state, job.node, &job.label, result);
                state.action_log.record_finished(job.action);
            }
            Err(e) => state.toast(Status::Error, format!("{}: {e}", job.label)),
        }
    }
    // file jobs
    let jobs = std::mem::take(&mut state.io_jobs);
    // a prefs write still running when this poll began (a new one waits for it)
    state.prefs_writing = jobs.iter().any(|j| matches!(j, IoJob::Prefs(_)));
    for j in jobs {
        match j {
            IoJob::Open {
                path,
                document,
                ticket,
            } => match ticket.try_take() {
                None => state.io_jobs.push(IoJob::Open {
                    path,
                    document,
                    ticket,
                }),
                // Another document was opened or made while the file was read: it stays.
                Some(_) if document != state.document_generation() => {}
                Some(Ok(Ok(loaded))) => open_loaded(state, path, loaded),
                Some(Ok(Err(e))) => state.toast(Status::Error, format!("Cannot open: {e}")),
                Some(Err(e)) => state.toast(Status::Error, format!("Cannot open: {e}")),
            },
            IoJob::Save {
                path,
                revision,
                document,
                ticket,
            } => match ticket.try_take() {
                None => state.io_jobs.push(IoJob::Save {
                    path,
                    revision,
                    document,
                    ticket,
                }),
                Some(Ok(Ok(_))) => saved(state, path, revision, document),
                Some(Ok(Err(e))) => state.toast(Status::Error, format!("Cannot save: {e}")),
                Some(Err(e)) => state.toast(Status::Error, format!("Cannot save: {e}")),
            },
            IoJob::Prefs(t) => match t.try_take() {
                None => state.io_jobs.push(IoJob::Prefs(t)),
                Some(Ok(Ok(_))) => {}
                Some(Ok(Err(e))) => {
                    state.toast(Status::Warning, format!("Settings were not saved: {e}"));
                }
                Some(Err(e)) => {
                    state.toast(Status::Warning, format!("Settings were not saved: {e}"));
                }
            },
        }
    }
    state.prefs_writing = state.io_jobs.iter().any(|j| matches!(j, IoJob::Prefs(_)));
    if state.prefs_resave && !state.prefs_writing {
        state.prefs_resave = false;
        save_prefs(state);
    }
}

/// A file was read: it becomes the document (its warnings become toasts).
fn open_loaded(state: &mut AppState, path: PathBuf, loaded: Loaded) {
    for w in &loaded.report.warnings {
        state.toast(Status::Warning, w.clone());
    }
    if !loaded.report.resource_problems.is_empty() {
        state.toast(
            Status::Warning,
            format!(
                "{} resource file(s) are missing or damaged.",
                loaded.report.resource_problems.len()
            ),
        );
    }
    let placeholders = loaded.project.placeholders(state.registry());
    if !placeholders.is_empty() {
        state.toast(
            Status::Warning,
            format!(
                "{} node(s) of unknown types are kept as placeholders.",
                placeholders.len()
            ),
        );
    }
    state.prefs.push_recent(&path);
    save_prefs(state);
    let mut project = loaded.project;
    if let Some(dir) = path.parent() {
        // Files kept next to the project, whatever the working folder.
        project.resolve_files_next_to(dir);
    }
    state.replace_document(Document::from_project(project, Some(path)));
}

/// Revision `revision` of the document of generation `document` was written to `path`. The
/// file goes to the recent files in all cases; the open document takes the file's name and path
/// only when it is still that document (another one opened since keeps its own name, path and
/// unsaved changes, so a later Save cannot write it over this file).
fn saved(state: &mut AppState, path: PathBuf, revision: u64, document: u64) {
    if document == state.document_generation() {
        let name = name_for_path(&path, state.doc.name());
        if name != state.doc.project.name {
            state.doc.project.name = name;
        }
        if state.doc.revision() == revision {
            state.doc.mark_saved(Some(&path));
        } else {
            state.doc.path = Some(path.clone());
        }
        state.autosave.saved(&state.doc, revision);
    }
    state.prefs.push_recent(&path);
    save_prefs(state);
}

/// Apply a node action result as one undo step (or keep the file or image).
pub fn apply_action_result(
    state: &mut AppState,
    node: NodeId,
    label: &str,
    result: terrane_core::node::ActionResult,
) {
    let applied = node_actions::apply_result(&state.doc, state.registry(), node, label, result);
    match applied {
        Ok(Applied::Edits { tx, select }) => {
            state.history.seal();
            match state.commit(tx) {
                Ok(()) => {
                    if !select.is_empty() {
                        state.selection.set(select);
                    }
                }
                Err(e) => state.toast(Status::Warning, format!("{label}: {e}")),
            }
        }
        Ok(Applied::File(p)) => {
            state.toast(Status::Ok, format!("{label}: wrote {}", p.display()));
            state.last_written = Some(p);
        }
        Ok(Applied::Image(f)) => state.action_image = Some((node, f)),
        Err(e) => state.toast(Status::Warning, format!("{label}: {e}")),
    }
}

fn run_node_action(
    state: &mut AppState,
    node: NodeId,
    action: String,
    out_dir: Option<PathBuf>,
) -> Outcome {
    let opts = state.bridge.opts(&state.doc);
    let engine = state.bridge.engine().clone();
    let reg = state.registry().clone();
    let req = ActionRequest {
        node,
        action,
        out_dir,
        view: terrane_core::ctx::ViewInfo::default(),
    };
    match node_actions::start(&state.doc, &reg, &engine, opts, req) {
        Ok(job) => {
            state.jobs.push(job);
            Outcome::Started
        }
        Err(e) => Outcome::Refused(e),
    }
}

fn graph_tx(label: impl Into<String>, ops: Vec<GraphOp>) -> Transaction {
    Transaction::new(label).with(Edit::Graph(GraphPatch { ops }))
}

/// `graph.combine`: a wire onto an input as a drop on the graph makes it ([`wiring::move_plan`]),
/// in one undo step. After a drop on a wired input the user can take the other choice: the same
/// action again, before any other edit, takes the place of the first one, so that Undo still
/// gives the graph before the drop.
fn combine(
    state: &mut AppState,
    from: PortRef,
    to: PortRef,
    moved: Option<Edge>,
    choice: Choice,
) -> Outcome {
    let revision = state.doc.revision();
    let last = state.ui.combined.take();
    let last = last.filter(|c| c.revision == revision && c.from == from && c.to == to);
    if let Some(last) = &last {
        if choice != Choice::Auto && last.replaced == (choice == Choice::Replace) {
            state.ui.combined = Some(last.clone());
            return Outcome::Done;
        }
        if let Err(e) = state.history.undo(&mut state.doc) {
            return Outcome::Failed(format!("Undo failed: {e}"));
        }
    }
    let swap = last.is_some();
    let moved = last.map_or(moved, |c| c.moved);
    let lesson = choice == Choice::Auto && state.ui.lesson_waits_for(&to);
    let choice = if lesson { Choice::Replace } else { choice };
    let g = &state.doc.project.graph;
    let plan = wiring::move_plan(g, state.registry(), &from, &to, moved.as_ref(), choice);
    let mut plan = match plan {
        Ok(p) => p,
        Err(e) => {
            if swap {
                // the first choice stays
                let _ = state.history.redo(&mut state.doc);
            }
            return Outcome::Refused(e);
        }
    };
    state.history.seal();
    let tx = graph_tx(plan.label(), std::mem::take(&mut plan.ops));
    let outcome = tx_outcome(state, tx);
    if outcome == Outcome::Done && plan.outcome != wiring::Outcome::Free {
        state.selection.select(plan.node);
        // the card and the choice under it come into view
        let new = plan.converted.into_iter().collect();
        state.ui.reveal_nodes(plan.node, new);
        state.ui.combined = plan.other.then(|| Combined {
            from,
            to,
            moved,
            replaced: plan.outcome == wiring::Outcome::Replaced,
            node: plan.node,
            revision: state.doc.revision(),
        });
    }
    outcome
}

fn connect(state: &mut AppState, e: Edge) -> Outcome {
    let g = &state.doc.project.graph;
    if g.would_create_cycle(e.from.node, e.to.node) {
        return Outcome::Refused("This would create a loop".into());
    }
    let mut tx = Transaction::new("Connect");
    // A single input takes one wire: the new wire replaces the old one (one undo step).
    let single = g
        .nodes
        .get(&e.to.node)
        .and_then(|n| state.registry().spec(&n.type_id))
        .and_then(|s| s.input(&e.to.port))
        .is_some_and(|i| !i.variadic);
    if single {
        for old in g.edges.iter().filter(|x| x.to == e.to) {
            tx.push(Edit::Disconnect(old.clone()));
        }
    }
    tx.push(Edit::Connect(e));
    tx_outcome(state, tx)
}

/// `graph.insert`: add a node without a wire. With `complete` the nodes that it needs come in the
/// same undo step, as with [`MissingNodes::Always`].
fn insert_node(
    state: &mut AppState,
    type_id: &str,
    pos: Option<[f32; 2]>,
    complete: bool,
) -> Outcome {
    let Some(spec) = state.registry().spec(type_id) else {
        return Outcome::Refused(format!("The node type `{type_id}` is not installed."));
    };
    let g = &state.doc.project.graph;
    let pos = pos.unwrap_or_else(|| {
        let base = state
            .selection
            .primary()
            .and_then(|p| g.nodes.get(&p))
            .map(|n| [n.pos[0] + 240.0, n.pos[1]])
            .unwrap_or([0.0, 0.0]);
        // do not stack nodes exactly on top of each other
        let mut p = base;
        while g.nodes.values().any(|n| n.pos == p) {
            p = [p[0] + PASTE_OFFSET[0], p[1] + PASTE_OFFSET[1]];
        }
        p
    });
    let id = NodeId(g.next_id);
    let mut node = NodeDoc::fresh(spec);
    node.pos = pos;
    let more = if complete {
        let rules = AddRules {
            mode: MissingNodes::Always,
            ..AddRules::of(state)
        };
        let reg = state.registry();
        let patch = wiring::add_patch(id, node.clone(), None);
        wiring::complete(g, reg, &patch, id, &[], &rules)
    } else {
        wiring::Completion::default()
    };
    let label = wiring::add_label(spec.label, &more.added());
    let mut tx = Transaction::new(label).with(Edit::AddNode { id, node });
    let ops: Vec<GraphOp> = more.ops().collect();
    if !ops.is_empty() {
        tx.push(Edit::Graph(GraphPatch { ops }));
    }
    let outcome = commit_with_previews(state, tx);
    if outcome == Outcome::Done {
        if let Some(text) = more.message.clone() {
            state.toast(Status::Info, text);
        }
        state.selection.select(id);
        state.prefs.push_recent_node(spec.type_id);
        // a card with its preview is tall: pan the graph so the new card is in view
        state.ui.reveal_nodes(id, more.added());
    }
    outcome
}

/// Where `graph.connect_types` puts a node that it adds: this far right of the `from` node, and
/// one step further down while another card starts closer than this.
const ADD_TO_GAP: [f32; 2] = [240.0, 160.0];

/// `graph.connect_types` (the tutorial's "Do it for me" on a wire step): wire the first node of
/// one type to the first node of another, in one undo step. With `add_to` and no node of the
/// `to` type, a new one is added right of the `from` node (below any card already there) and
/// selected; its other inputs are connected by the rules of [`wiring`], unless a lesson runs. A single input that has a wire gets the new wire in its place, as with
/// `graph.connect`.
fn connect_types(state: &mut AppState, from: &TypePort, to: &TypePort, add_to: bool) -> Outcome {
    let reg = state.registry().clone();
    let (Some(from_spec), Some(to_spec)) = (reg.spec(&from.type_id), reg.spec(&to.type_id)) else {
        return Outcome::Refused("The node type is not installed.".into());
    };
    let (Some(out), Some(input)) = (from_spec.output(&from.port), to_spec.input(&to.port)) else {
        return Outcome::Refused("The node type has no such port.".into());
    };
    if out.kind.connect_to(input.kind) == Connect::NeedsConvert {
        return Outcome::Refused("These ports need a Convert node.".into());
    }
    let g = &state.doc.project.graph;
    let first = |t: &str| g.nodes.iter().find(|(_, n)| n.type_id == t);
    let Some((&from_id, from_node)) = first(&from.type_id) else {
        return Outcome::Refused(format!("There is no {} node.", from_spec.label));
    };
    let mut tx = Transaction::new("Connect");
    // the node to add, if the graph has none of the type
    let mut added: Option<NodeDoc> = None;
    let to_id = match first(&to.type_id) {
        Some((&id, _)) => {
            if g.would_create_cycle(from_id, id) {
                return Outcome::Refused("This wire makes a loop.".into());
            }
            if !input.variadic {
                for old in g
                    .edges
                    .iter()
                    .filter(|e| e.to.node == id && e.to.port == to.port)
                {
                    tx.push(Edit::Disconnect(old.clone()));
                }
            }
            id
        }
        None if add_to => {
            let id = NodeId(g.next_id);
            let mut node = NodeDoc::fresh(to_spec);
            node.pos = [from_node.pos[0] + ADD_TO_GAP[0], from_node.pos[1]];
            let taken = |p: [f32; 2], n: &NodeDoc| {
                (n.pos[0] - p[0]).abs() < ADD_TO_GAP[0] && (n.pos[1] - p[1]).abs() < ADD_TO_GAP[1]
            };
            while g.nodes.values().any(|n| taken(node.pos, n)) {
                node.pos[1] += ADD_TO_GAP[1];
            }
            added = Some(node);
            id
        }
        None => return Outcome::Refused(format!("There is no {} node.", to_spec.label)),
    };
    // A variadic input gets the new wire in the slot after its last one, as a drag on the graph.
    let slot = g
        .edges
        .iter()
        .filter(|e| input.variadic && e.to.node == to_id && e.to.port == to.port)
        .map(|e| e.slot + 1)
        .max()
        .unwrap_or(0);
    let wire = Edge {
        from: PortRef::new(from_id, &from.port),
        to: PortRef::new(to_id, &to.port),
        slot,
    };
    let is_new = added.is_some();
    if let Some(node) = &mut added {
        wiring::start_values(node, &wire);
        tx = Transaction::new(format!("Add {}", to_spec.label)).with(Edit::AddNode {
            id: to_id,
            node: node.clone(),
        });
    }
    tx.push(Edit::Connect(wire.clone()));
    let mut message = None;
    if let Some(node) = added.filter(|_| !state.ui.lesson_running) {
        let patch = wiring::add_patch(to_id, node, Some(&wire));
        // a script names each node, so no other node comes with it
        let rules = AddRules::wires_only(state.doc.project.world.rect);
        let more = wiring::complete(g, &reg, &patch, to_id, &[from_id], &rules);
        let ops: Vec<GraphOp> = more.ops().collect();
        if !ops.is_empty() {
            tx.push(Edit::Graph(GraphPatch { ops }));
        }
        message = more.message;
    }
    let outcome = tx_outcome(state, tx);
    if is_new && outcome == Outcome::Done {
        state.selection.select(to_id);
        if let Some(text) = message {
            state.toast(Status::Info, text);
        }
    }
    outcome
}

/// `graph.add_missing`: the nodes and wires of [`Wiring::missing_plan`] for the selected node, in
/// one undo step. The node stays selected.
fn add_missing(state: &mut AppState) -> Outcome {
    let reg = state.registry().clone();
    let Some(node) = state.selection.primary() else {
        return Outcome::Refused("Select a node in the graph first.".into());
    };
    let g = &state.doc.project.graph;
    let world = state.doc.project.world.rect;
    let Some(plan) = Wiring::new(g, &reg).missing_plan(node, &[], world) else {
        return Outcome::Done;
    };
    if plan.is_empty() && plan.unclear.is_empty() {
        return Outcome::Refused("No node can supply this input. Connect it yourself.".into());
    }
    let nodes = wiring::placed_nodes(g, &reg, node, &plan);
    let added: Vec<NodeId> = nodes.iter().map(|(id, _)| *id).collect();
    let mut tx = Transaction::new("Add missing nodes");
    let mut after = g.clone();
    for (id, doc) in nodes {
        after.nodes.insert(id, doc.clone());
        tx.push(Edit::AddNode { id, node: doc });
    }
    for e in &plan.wires {
        after.edges.push(e.clone());
        tx.push(Edit::Connect(e.clone()));
    }
    // nothing to add or to connect: the user asked, so the message is the answer
    let line = AddRules::of(state).line && !tx.is_empty();
    let message = wiring::missing_message(&after, &reg, node, &plan, line);
    let outcome = if tx.is_empty() {
        Outcome::Done
    } else {
        state.history.seal();
        tx_outcome(state, tx)
    };
    if outcome == Outcome::Done {
        if !added.is_empty() {
            state.ui.reveal_nodes(node, added);
        }
        if let Some(text) = message {
            state.toast(Status::Info, text);
        }
    }
    outcome
}

/// `graph.auto_connect`: [`Wiring::auto_connect`] for the selected nodes, or for all nodes, in one
/// undo step. The graph shows what changed and why; without a graph on the screen a toast has
/// the numbers.
fn auto_connect(state: &mut AppState) -> Outcome {
    let reg = state.registry().clone();
    let g = &state.doc.project.graph;
    let wiring = Wiring::new(g, &reg);
    let found = wiring.auto_connect(state.selection.nodes());
    let changes = found.changes.iter().map(|c| wiring.change_text(c));
    let lines: Vec<String> = changes.chain(found.notices.iter().cloned()).collect();
    let title = found.summary();
    if !found.changes.is_empty() {
        state.history.seal();
        let tx = graph_tx(wiring::AUTO_CONNECT, found.patch().ops);
        let outcome = tx_outcome(state, tx);
        if outcome != Outcome::Done {
            return outcome;
        }
    }
    if lines.is_empty() || !state.ui.canvas_drawn("editor") {
        state.toast(Status::Info, title.clone());
    }
    if lines.is_empty() {
        state.ui.wire_report = None;
        return Outcome::Done;
    }
    // without the graph on the screen, the reasons wait there for the user
    state.ui.wire_report = Some(WireReport {
        title,
        lines,
        revision: state.doc.revision(),
    });
    Outcome::Done
}

fn delete_nodes(state: &mut AppState, ids: Vec<NodeId>, label: &str) -> Outcome {
    let there = ids.into_iter().filter(|id| state.doc.has_node(*id));
    let mut ops: Vec<GraphOp> = there.map(|id| GraphOp::RemoveNode { id }).collect();
    if ops.is_empty() {
        return Outcome::Done;
    }
    wiring::clean_up(&state.doc.project.graph, state.registry(), &mut ops);
    state.history.seal();
    tx_outcome(state, graph_tx(label, ops))
}

/// The selected nodes and the wires between them as clipboard JSON.
fn copy_text(state: &AppState) -> Option<String> {
    let g = &state.doc.project.graph;
    let sel = state.selection.nodes();
    if sel.is_empty() {
        return None;
    }
    let nodes: Vec<Value> = sel
        .iter()
        .filter_map(|id| g.nodes.get(id).map(|n| json!([id.0, n])))
        .collect();
    let edges: Vec<&Edge> = g
        .edges
        .iter()
        .filter(|e| sel.contains(&e.from.node) && sel.contains(&e.to.node))
        .collect();
    Some(
        json!({
            "format": CLIPBOARD_FORMAT,
            "version": 1,
            "nodes": nodes,
            "edges": edges,
        })
        .to_string(),
    )
}

fn copy(state: &mut AppState) -> Outcome {
    if let Some(t) = copy_text(state) {
        state.clipboard = Some(t);
    }
    Outcome::Done
}

fn paste(state: &mut AppState) -> Outcome {
    match state.clipboard.clone() {
        Some(t) => paste_text(state, &t, "Paste"),
        None => Outcome::Done,
    }
}

/// Paste clipboard JSON: new ids, offset positions, the pasted nodes become the selection.
pub fn paste_text(state: &mut AppState, text: &str, label: &str) -> Outcome {
    let parsed: Result<Value, _> = serde_json::from_str(text);
    let Ok(v) = parsed else {
        return Outcome::Refused("The clipboard holds no nodes.".into());
    };
    if v.get("format").and_then(Value::as_str) != Some(CLIPBOARD_FORMAT) {
        return Outcome::Refused("The clipboard holds no nodes.".into());
    }
    let nodes: Vec<(u64, NodeDoc)> =
        match serde_json::from_value(v.get("nodes").cloned().unwrap_or(Value::Null)) {
            Ok(n) => n,
            Err(e) => return Outcome::Refused(format!("The clipboard is damaged: {e}")),
        };
    let edges: Vec<Edge> =
        serde_json::from_value(v.get("edges").cloned().unwrap_or(Value::Array(Vec::new())))
            .unwrap_or_default();
    // Always fresh ids: map every pasted id to a new one.
    let g = &state.doc.project.graph;
    let mut next = g.next_id;
    let mut map = std::collections::BTreeMap::new();
    let mut ops = Vec::new();
    for (old, mut n) in nodes {
        while g.nodes.contains_key(&NodeId(next)) {
            next += 1;
        }
        let id = NodeId(next);
        next += 1;
        map.insert(old, id);
        n.pos = [n.pos[0] + PASTE_OFFSET[0], n.pos[1] + PASTE_OFFSET[1]];
        ops.push(GraphOp::AddNode { id, node: n });
    }
    for mut e in edges {
        match (map.get(&e.from.node.0), map.get(&e.to.node.0)) {
            (Some(a), Some(b)) => {
                e.from.node = *a;
                e.to.node = *b;
                ops.push(GraphOp::Connect(e));
            }
            _ => continue,
        }
    }
    let new_ids: Vec<NodeId> = map.values().copied().collect();
    state.history.seal();
    let tx = Transaction::new(label).with(Edit::Graph(GraphPatch { ops }));
    match state.commit(tx) {
        Ok(()) => {
            state.selection.set(new_ids);
            Outcome::Done
        }
        Err(e) => Outcome::Refused(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;
    use terrane_core::data::ResourceId;
    use terrane_core::paint::PaintLayer;
    use terrane_core::params::{ParamValue, Params};
    use terrane_core::registry::Registry;

    const WAIT: Duration = Duration::from_secs(120);

    fn state(dir: &std::path::Path) -> AppState {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        let mut s = AppState::new(Arc::new(r))
            .with_config_dir(Some(dir.join("config")))
            .with_autosave_dir(dir.join("autosave"));
        s.bridge
            .set_overrides(crate::engine_bridge::ThreadOverrides::default());
        s.prefs.preview.res_cap = 64;
        s.prefs.preview.sim_res = Some(64);
        let (perf, prev) = (s.prefs.perf.clone(), s.prefs.preview.clone());
        s.bridge.set_prefs(&perf, &prev);
        s
    }

    fn insert(s: &mut AppState, type_id: &str) -> NodeId {
        let id = NodeId(s.doc.project.graph.next_id);
        assert_eq!(
            dispatch(
                s,
                Action::InsertNode {
                    type_id: type_id.into(),
                    pos: None
                }
            ),
            Outcome::Done
        );
        id
    }

    fn wire(from: NodeId, to: NodeId) -> Edge {
        Edge {
            from: PortRef::new(from, "height"),
            to: PortRef::new(to, "height"),
            slot: 0,
        }
    }

    /// A new node starts with the values for new nodes. A node of an older project has no such
    /// value and keeps the default, also through a copy, until the user resets it.
    #[test]
    fn a_new_node_starts_with_other_values_than_an_old_one() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        let river = Params::new()
            .with("meander_steps", ParamValue::Int(400))
            .with("belt", ParamValue::Float(500.0))
            .with("max_cut", ParamValue::Float(30.0));
        let rills = Params::new().with("depth", ParamValue::Enum("metres".into()));
        let tint = Params::new()
            .with("river", ParamValue::Enum("bright_lake".into()))
            .with("lake", ParamValue::Enum("bright_lake".into()))
            .with("depth_shading", ParamValue::Float(1.0));
        for (type_id, want) in [
            ("color.water_tint", tint),
            ("water.river_channel", river),
            ("erosion.rill_lines", rills),
        ] {
            let id = insert(&mut s, type_id);
            let params = |s: &AppState, id: NodeId| s.doc.project.graph.nodes[&id].params.clone();
            assert_eq!(params(&s, id), want, "{type_id}");
            // an old node: nothing is stored
            let old = NodeId(s.doc.project.graph.next_id);
            let node = NodeDoc::new(type_id);
            let tx = Transaction::new("Old").with(Edit::AddNode { id: old, node });
            dispatch(&mut s, Action::Apply(tx));
            dispatch(&mut s, Action::Select(vec![old]));
            dispatch(&mut s, Action::Copy);
            dispatch(&mut s, Action::Paste);
            let copy = s.selection.primary().expect("the copy");
            assert_ne!(copy, old);
            assert_eq!(params(&s, copy), Params::new(), "{type_id}");
            // Reset makes it a new one, and drops a value that is not of a new node
            let set = Edit::SetParam {
                node: copy,
                param: "seed".into(),
                value: Some(ParamValue::Seed(7)),
            };
            dispatch(&mut s, Action::Apply(Transaction::single(set)));
            dispatch(&mut s, Action::ResetParams);
            assert_eq!(params(&s, copy), want, "{type_id}");
        }
    }

    /// A second color on an input keeps both; the other choice takes the place of the first one
    /// in the same undo step.
    #[test]
    fn combine_swaps_in_one_undo_step() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        let [a, b, out] =
            ["color.palette_map", "color.palette_map", "basic.output"].map(|t| insert(&mut s, t));
        let first = wire_ports(a, "color", out, "color");
        assert_eq!(dispatch(&mut s, Action::Connect(first)), Outcome::Done);
        let graph = |s: &AppState| {
            (
                s.doc.project.graph.nodes.clone(),
                s.doc.project.graph.edges.clone(),
            )
        };
        let (before, steps) = (graph(&s), s.history.len());
        let combine = |s: &mut AppState, choice: &str| {
            let args = json!({"from": {"node": b.0, "port": "color"},
                "to": {"node": out.0, "port": "color"}, "choice": choice});
            dispatch(s, Action::from_id("graph.combine", &args).expect("parses"))
        };
        assert_eq!(combine(&mut s, "auto"), Outcome::Done);
        assert_eq!(s.doc.project.graph.nodes.len(), 4);
        let new = s.selection.primary().expect("the new node is selected");
        let last = s.ui.combined.clone().expect("the bar");
        assert_eq!((last.node, last.replaced), (new, false));
        assert_eq!(s.ui.graph_reveal, Some(new));
        assert_eq!(s.history.undo_label(), Some("Combine"));

        // what is there already changes nothing
        let there = graph(&s);
        assert_eq!(combine(&mut s, "combine"), Outcome::Done);
        assert_eq!((graph(&s), s.history.len()), (there, steps + 1));
        // the swap, and back
        for (choice, nodes, replaced) in [
            ("replace", 3, true),
            ("combine", 4, false),
            ("replace", 3, true),
        ] {
            assert_eq!(combine(&mut s, choice), Outcome::Done);
            assert_eq!(s.doc.project.graph.nodes.len(), nodes);
            assert_eq!(s.history.len(), steps + 1);
            assert_eq!(s.ui.combined.as_ref().map(|c| c.replaced), Some(replaced));
        }
        assert_eq!(s.selection.primary(), Some(out));
        assert_eq!(
            s.doc.project.graph.edges,
            [wire_ports(b, "color", out, "color")]
        );
        assert_eq!(s.history.undo_label(), Some("Replace"));
        dispatch(&mut s, Action::Undo);
        assert_eq!(graph(&s), before);

        // after another edit the same drop is a new step
        combine(&mut s, "auto");
        dispatch(&mut s, Action::ToggleBypass);
        assert!(
            s.ui.combined
                .is_some_and(|c| c.revision != s.doc.revision())
        );
    }

    #[test]
    fn a_drop_replaces_when_the_lesson_waits_for_it() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        let [a, b, out] =
            ["basic.noise", "landform.landform", "basic.output"].map(|t| insert(&mut s, t));
        dispatch(&mut s, Action::Connect(wire(a, out)));
        s.ui.lesson_running = true;
        let drop = |s: &mut AppState| {
            let combine = Action::Combine {
                from: PortRef::new(b, "height"),
                to: PortRef::new(out, "height"),
                moved: None,
                choice: Choice::Auto,
            };
            assert_eq!(dispatch(s, combine), Outcome::Done);
            s.doc.project.graph.nodes.len()
        };
        assert_eq!(drop(&mut s), 4, "the step waits for something else");
        dispatch(&mut s, Action::Undo);
        s.ui.graph_ports = vec![(out, "in:height".into())];
        assert_eq!(drop(&mut s), 3);
        assert_eq!(s.doc.project.graph.edges, [wire(b, out)]);
    }

    /// A deleted source takes the node between it and the input with it, in one undo step.
    #[test]
    fn delete_and_disconnect_clean_up() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        let [a, b, out] =
            ["basic.noise", "landform.landform", "basic.output"].map(|t| insert(&mut s, t));
        dispatch(&mut s, Action::Connect(wire(a, out)));
        let combine = Action::Combine {
            from: PortRef::new(b, "height"),
            to: PortRef::new(out, "height"),
            moved: None,
            choice: Choice::Auto,
        };
        dispatch(&mut s, combine);
        let stack = s.selection.primary().expect("the new node");
        let there = s.doc.project.graph.edges.clone();
        for action in [
            Action::DeleteNodes(vec![b]),
            Action::Disconnect(wire_ports(b, "height", stack, "layers")),
        ] {
            assert_eq!(dispatch(&mut s, action), Outcome::Done);
            assert_eq!(s.doc.project.graph.edges, [wire(a, out)]);
            assert!(!s.doc.has_node(stack));
            dispatch(&mut s, Action::Undo);
            let mut edges = s.doc.project.graph.edges.clone();
            let mut want = there.clone();
            for v in [&mut edges, &mut want] {
                v.sort_by_key(|e| (e.to.clone(), e.slot));
            }
            assert_eq!(edges, want);
        }
    }

    #[test]
    fn connect_types_wires_the_first_nodes_and_can_add_the_target() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        let tp = |t: &str, p: &str| TypePort {
            type_id: t.into(),
            port: p.into(),
        };
        let connect = |s: &mut AppState, from: TypePort, to: TypePort, add_to: bool| {
            let args = json!({"from": {"type": from.type_id, "port": from.port},
                "to": {"type": to.type_id, "port": to.port}, "add_to": add_to});
            let a = Action::from_id("graph.connect_types", &args).expect("parses");
            dispatch(s, a)
        };
        let landform = insert(&mut s, "landform.landform");
        let noise = insert(&mut s, "basic.noise");
        let (lh, fa) = (
            tp("landform.landform", "height"),
            tp("basic.field_math", "a"),
        );
        assert_eq!(
            connect(&mut s, lh.clone(), fa.clone(), false),
            Outcome::Refused("There is no Field Math node.".into())
        );
        assert_eq!(connect(&mut s, lh.clone(), fa.clone(), true), Outcome::Done);
        let math = NodeId(2);
        assert_eq!(
            s.selection.primary(),
            Some(math),
            "the new node is selected"
        );
        assert_eq!(s.history.undo_label(), Some("Add Field Math"));
        assert_eq!(
            s.doc.project.graph.edges,
            [wire_ports(landform, "height", math, "a")]
        );
        // a second wire into the single input A replaces the first one
        assert_eq!(
            connect(&mut s, tp("basic.noise", "height"), fa, false),
            Outcome::Done
        );
        assert_eq!(
            s.doc.project.graph.edges,
            [wire_ports(noise, "height", math, "a")]
        );
        assert_eq!(
            connect(
                &mut s,
                tp("basic.field_math", "height"),
                tp("basic.noise", "height"),
                false
            ),
            Outcome::Refused("The node type has no such port.".into())
        );
        assert_eq!(
            connect(
                &mut s,
                tp("color.palette_map", "color"),
                tp("basic.field_math", "a"),
                true
            ),
            Outcome::Refused("These ports need a Convert node.".into())
        );
        assert_eq!(
            connect(
                &mut s,
                tp("basic.field_math", "height"),
                tp("landform.landform", "base"),
                false
            ),
            Outcome::Done
        );
        assert_eq!(
            connect(
                &mut s,
                tp("landform.landform", "height"),
                tp("basic.field_math", "b"),
                false
            ),
            Outcome::Refused("This wire makes a loop.".into())
        );
        // one undo step removes the added node and its wire together
        assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
        assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
        assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
        assert!(!s.doc.has_node(math) && s.doc.project.graph.edges.is_empty());
        // a second added node goes below the first one, not on top of it
        let fa = tp("basic.field_math", "a");
        assert_eq!(connect(&mut s, lh.clone(), fa, true), Outcome::Done);
        assert_eq!(
            connect(&mut s, lh, tp("basic.blur", "height"), true),
            Outcome::Done
        );
        let g = &s.doc.project.graph;
        let pos = |t: &str| g.nodes.values().find(|n| n.type_id == t).expect(t).pos;
        let (from, blur) = (pos("landform.landform"), pos("basic.blur"));
        assert_eq!(blur[0], from[0] + 240.0);
        for added in ["basic.field_math", "basic.blur"] {
            let p = pos(added);
            let near = g
                .nodes
                .values()
                .filter(|n| (n.pos[0] - p[0]).abs() < 240.0 && (n.pos[1] - p[1]).abs() < 160.0);
            assert_eq!(
                near.count(),
                1,
                "{added} at {p:?} is clear of the other cards"
            );
        }
    }

    #[test]
    fn add_missing_makes_the_selected_node_complete_in_one_undo_step() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        assert!(!is_enabled(&s, "graph.add_missing"), "no node");
        let tint = insert(&mut s, "color.water_tint");
        assert!(is_enabled(&s, "graph.add_missing"));
        let before = s.doc.project.clone();

        assert_eq!(dispatch(&mut s, Action::AddMissing), Outcome::Done);
        let g = &s.doc.project.graph;
        let types: Vec<&str> = g.nodes.values().map(|n| n.type_id.as_str()).collect();
        for t in [
            "color.palette_map",
            "water.water_bodies",
            "landform.landform",
        ] {
            assert!(types.contains(&t), "{types:?}");
        }
        assert_eq!(g.check(s.registry()), [], "a complete graph");
        assert_eq!(s.selection.primary(), Some(tint));
        assert!(!is_enabled(&s, "graph.add_missing"), "it needs nothing");
        let toast = s.pending_toasts().last().expect("a message").1.clone();
        assert!(toast.starts_with("Added: Landform"), "{toast}");

        assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
        assert_eq!(s.doc.project.graph.nodes, before.graph.nodes);
        assert_eq!(s.doc.project.graph.edges, before.graph.edges);
    }

    #[test]
    fn auto_connect_is_one_undo_step_and_a_second_one_changes_nothing() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        assert!(!is_enabled(&s, "graph.auto_connect"), "an empty graph");
        for (i, t) in ["landform.landform", "water.water_bodies"]
            .iter()
            .enumerate()
        {
            let mut n = NodeDoc::new(t);
            n.pos = [240.0 * i as f32, 0.0];
            let id = NodeId(i as u64);
            let add = Transaction::new("Add").with(Edit::AddNode { id, node: n });
            s.commit(add).expect("a node");
        }
        s.selection.clear();
        assert!(is_enabled(&s, "graph.auto_connect"));
        let before = s.doc.project.graph.edges.clone();
        assert_eq!(dispatch(&mut s, Action::AutoConnect), Outcome::Done);
        assert_eq!(s.doc.project.graph.edges.len(), before.len() + 1);
        let report = s.ui.wire_report.clone().expect("a report");
        assert_eq!(report.title, "Connected 1 wire.");
        assert_eq!(
            report.lines[0],
            "Connected Height of Landform to Height of Water Bodies. This is the last ground \
             before the node."
        );

        let revision = s.doc.revision();
        assert_eq!(dispatch(&mut s, Action::AutoConnect), Outcome::Done);
        assert_eq!(s.doc.revision(), revision);
        let toast = s.pending_toasts().last().expect("a message").1.clone();
        assert_eq!(toast, "No wires changed.");
        assert_eq!(s.ui.wire_report, None);

        assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
        assert_eq!(s.doc.project.graph.edges, before);

        // the Stack has no card: a message, and the reasons are there when the graph shows again
        s.ui.editor_tab = "stack";
        assert_eq!(dispatch(&mut s, Action::AutoConnect), Outcome::Done);
        let toast = s.pending_toasts().last().expect("a message").1.clone();
        assert_eq!(toast, "Connected 1 wire.");
        assert!(s.ui.wire_report.is_some());
        // another project has the same numbers of edits, but not the same wires
        s.replace_document(Document::default());
        assert_eq!(s.ui.wire_report, None);
    }

    #[test]
    fn add_missing_says_which_input_the_user_must_connect() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        assert_eq!(
            dispatch(&mut s, Action::AddMissing),
            Outcome::Refused("Select a node in the graph first.".into())
        );
        insert(&mut s, "path.path");
        insert(&mut s, "path.path");
        insert(&mut s, "path.region_mask");
        let (undo, revision) = (s.history.can_undo(), s.doc.revision());
        assert_eq!(dispatch(&mut s, Action::AddMissing), Outcome::Done);
        assert_eq!((s.history.can_undo(), s.doc.revision()), (undo, revision));
        let toast = s.pending_toasts().last().expect("a message").1.clone();
        assert_eq!(toast, "Not connected: Path. Connect Path of Path to Path.");
    }

    /// Lesson 4 wires Landform and Noise into the one Layers input of Layer Stack.
    #[test]
    fn connect_types_adds_a_slot_to_a_variadic_input() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut r = Registry::new();
        terrane_nodes::register_all(&mut r);
        let mut s = AppState::new(Arc::new(r)).with_config_dir(Some(dir.path().join("config")));
        let connect = |s: &mut AppState, from: &str| {
            let args = json!({"from": {"type": from, "port": "height"},
                "to": {"type": "compose.layer_stack", "port": "layers"}});
            dispatch(
                s,
                Action::from_id("graph.connect_types", &args).expect("parses"),
            )
        };
        let landform = insert(&mut s, "landform.landform");
        let noise = insert(&mut s, "basic.noise");
        let stack = insert(&mut s, "compose.layer_stack");
        let into_layers = |from: NodeId, slot: u32| Edge {
            slot,
            ..wire_ports(from, "height", stack, "layers")
        };
        assert_eq!(connect(&mut s, "landform.landform"), Outcome::Done);
        assert_eq!(connect(&mut s, "basic.noise"), Outcome::Done);
        assert_eq!(
            s.doc.project.graph.edges,
            [into_layers(landform, 0), into_layers(noise, 1)],
            "the second wire is one more layer; the first one stays"
        );
        // a gap in the slots: the new wire goes after the last one, not into a used slot
        let first = into_layers(landform, 0);
        let tx = Transaction::new("Disconnect").with(Edit::Disconnect(first));
        s.commit(tx).expect("disconnect");
        assert_eq!(connect(&mut s, "basic.noise"), Outcome::Done);
        assert_eq!(
            s.doc.project.graph.edges,
            [into_layers(noise, 1), into_layers(noise, 2)]
        );
    }

    fn wire_ports(from: NodeId, out: &str, to: NodeId, input: &str) -> Edge {
        Edge {
            from: PortRef::new(from, out),
            to: PortRef::new(to, input),
            slot: 0,
        }
    }

    #[test]
    fn graph_hints_toggle_the_pref_and_save_it() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        assert!(s.prefs.ui.graph_hints);
        let a = Action::from_id("help.graph_hints", &serde_json::Value::Null).expect("known id");
        assert_eq!(a.id(), "help.graph_hints");
        assert_eq!(dispatch(&mut s, a), Outcome::Done);
        assert!(!s.prefs.ui.graph_hints);
        assert_eq!(dispatch(&mut s, Action::GraphHints), Outcome::Done);
        assert!(s.prefs.ui.graph_hints);
    }

    #[test]
    fn debug_mode_is_a_saved_switch_with_a_check_mark() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        s.log_dir = Some(dir.path().join("logs"));
        let file = dir.path().join("logs/terrane.log");
        assert!(s.debug.is_none() && !s.prefs.ui.debug_mode);
        let a = Action::from_id("help.debug_mode", &serde_json::Value::Null).expect("known id");
        assert_eq!(a.id(), "help.debug_mode");
        assert_eq!(dispatch(&mut s, a), Outcome::Done);
        assert!(s.debug.as_ref().is_some_and(|d| d.window_open) && s.prefs.ui.debug_mode);
        assert!(file.exists());
        assert_eq!(dispatch(&mut s, Action::DebugMode), Outcome::Done);
        assert!(s.debug.is_none() && !s.prefs.ui.debug_mode);
    }

    #[test]
    fn a_param_change_through_an_action_produces_a_preview_result() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        let n = insert(&mut s, "trial.noise");
        assert!(s.run_until_idle(WAIT));
        let first = s.bridge.latest().expect("first preview").generation;
        s.queue(Action::SetParam {
            node: n,
            param: "amplitude".into(),
            value: Some(ParamValue::Float(321.0)),
            drag: None,
        });
        assert!(s.run_until_idle(WAIT));
        let r = s.bridge.latest().expect("preview");
        assert!(r.generation > first);
        assert_eq!(r.revision, s.doc.revision());
        assert_eq!(r.target, PortRef::new(n, "height"));
        let st = s.bridge.node_status(n).expect("status");
        assert!(matches!(
            st.state,
            crate::engine_bridge::NodeState::Done | crate::engine_bridge::NodeState::Cached
        ));
        assert_eq!(st.backend, crate::engine_bridge::Backend::Cpu);
        assert!(st.cpu_reason.is_some(), "no GPU: the reason is given");
        assert_eq!(s.history.len(), 2);
    }

    #[test]
    fn a_drag_is_one_undo_step_and_previews_in_drag_mode() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        let n = insert(&mut s, "trial.noise");
        let before = s.doc.fingerprint();
        for i in 0..20 {
            s.queue(Action::SetParam {
                node: n,
                param: "amplitude".into(),
                value: Some(ParamValue::Float(100.0 + i as f64)),
                drag: Some("amp".into()),
            });
            s.frame();
            s.end_frame();
        }
        s.queue(Action::EndGesture);
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.history.len(), 2);
        assert!(s.bridge.latest().is_some());
        dispatch(&mut s, Action::Undo);
        assert_eq!(s.doc.fingerprint(), before);
    }

    #[test]
    fn every_action_result_kind_applies_and_undoes() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        let src = insert(&mut s, "trial.noise");
        let a = insert(&mut s, "trial.actions");
        assert_eq!(
            dispatch(&mut s, Action::Connect(wire(src, a))),
            Outcome::Done
        );
        // a paint layer for `stamp`
        let rid = ResourceId(1);
        let layer = PaintLayer::new().to_resource().expect("layer");
        s.commit(
            Transaction::new("Strokes")
                .with(Edit::SetResource {
                    id: rid,
                    value: Some(("strokes".into(), layer)),
                })
                .with(Edit::SetParam {
                    node: a,
                    param: "strokes".into(),
                    value: Some(ParamValue::Paint(Some(rid))),
                }),
        )
        .expect("strokes");
        assert!(s.run_until_idle(WAIT));
        let empty_hash = s
            .doc
            .project
            .resources
            .meta(rid)
            .expect("meta")
            .hash
            .clone();

        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).expect("out dir");
        for action in [
            "measure",
            "add_source",
            "trace",
            "palette",
            "stamp",
            "export_stats",
            "shade",
        ] {
            let before = s.doc.fingerprint();
            let steps = s.history.len();
            let nodes = s.doc.project.graph.nodes.len();
            let out_dir = (action == "export_stats").then(|| out.clone());
            s.queue(Action::RunNodeAction {
                node: a,
                action: action.into(),
                out_dir,
            });
            assert!(s.run_until_idle(WAIT), "{action} finished");
            for (st, t) in s.pending_toasts() {
                assert!(*st != Status::Error, "{action}: {t}");
            }
            match action {
                "export_stats" => {
                    let p = s.last_written.clone().expect("file");
                    assert!(p.is_file());
                    assert_eq!(s.doc.fingerprint(), before, "a file is not an edit");
                    continue;
                }
                "shade" => {
                    let (n, f) = s.action_image.as_ref().expect("image");
                    assert_eq!(*n, a);
                    assert!(f.region.w > 0);
                    assert_eq!(s.doc.fingerprint(), before, "an image is not an edit");
                    continue;
                }
                "add_source" | "trace" => {
                    assert_eq!(s.doc.project.graph.nodes.len(), nodes + 1, "{action}");
                    let added = s.selection.primary().expect("selected");
                    assert!(s.doc.has_node(added));
                }
                "palette" => assert!(s.doc.palettes.get("user.trial-actions").is_some()),
                "stamp" => {
                    let m = s.doc.project.resources.meta(rid).expect("meta");
                    assert_ne!(m.hash, empty_hash, "a dab was added");
                }
                _ => {}
            }
            assert_ne!(s.doc.fingerprint(), before, "{action} changed the document");
            assert_eq!(s.history.len(), steps + 1, "{action} is one undo step");
            assert_eq!(dispatch(&mut s, Action::Undo), Outcome::Done);
            assert_eq!(s.doc.fingerprint(), before, "{action} undone");
            assert_eq!(dispatch(&mut s, Action::Redo), Outcome::Done);
            assert_ne!(s.doc.fingerprint(), before, "{action} redone");
            dispatch(&mut s, Action::Undo);
        }
        // a failing action becomes a toast, not a change
        let before = s.doc.fingerprint();
        s.queue(Action::RunNodeAction {
            node: a,
            action: "export_stats".into(),
            out_dir: None,
        });
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.doc.fingerprint(), before);
        assert!(
            s.pending_toasts()
                .iter()
                .any(|(st, t)| *st != Status::Ok && t.contains("Export statistics")),
            "{:?}",
            s.pending_toasts()
        );
        assert!(matches!(
            dispatch(
                &mut s,
                Action::RunNodeAction {
                    node: NodeId(999),
                    action: "measure".into(),
                    out_dir: None
                }
            ),
            Outcome::Refused(_)
        ));
    }

    #[test]
    fn a_thread_setting_takes_effect_at_the_next_request() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        s.bridge.set_cores(4);
        let mut p = s.prefs.clone();
        p.perf.threads = terrane_core::eval::threads::ThreadSetting::Count(2);
        assert_eq!(
            dispatch(&mut s, Action::SetPrefs(Box::new(p))),
            Outcome::Done
        );
        let n = insert(&mut s, "trial.noise");
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.bridge.engine_threads(), 2);
        let builds = s.bridge.engine_builds();
        // a new setting: nothing is rebuilt until the next edit or preview request
        let mut p = s.prefs.clone();
        p.perf.threads = terrane_core::eval::threads::ThreadSetting::Count(3);
        dispatch(&mut s, Action::SetPrefs(Box::new(p)));
        assert_eq!(s.bridge.engine_builds(), builds);
        s.queue(Action::SetParam {
            node: n,
            param: "amplitude".into(),
            value: Some(ParamValue::Float(50.0)),
            drag: None,
        });
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.bridge.engine_threads(), 3);
        assert_eq!(s.bridge.engine_builds(), builds + 1);
        assert!(s.bridge.latest().is_some());
        // the setting was saved
        assert!(dir.path().join("config").join("prefs.json").is_file() || s.io().is_some());
    }

    #[test]
    fn copy_paste_delete_connect_and_forwarding() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        let a = insert(&mut s, "trial.noise");
        let b = insert(&mut s, "trial.blur");
        assert_eq!(dispatch(&mut s, Action::Connect(wire(a, b))), Outcome::Done);
        // a loop is refused
        let back = Edge {
            from: PortRef::new(b, "height"),
            to: PortRef::new(a, "height"),
            slot: 0,
        };
        assert!(matches!(
            dispatch(&mut s, Action::Connect(back)),
            Outcome::Refused(_)
        ));
        dispatch(&mut s, Action::Select(vec![a, b]));
        assert_eq!(dispatch(&mut s, Action::Copy), Outcome::Done);
        assert!(s.clipboard.is_some());
        assert_eq!(dispatch(&mut s, Action::Paste), Outcome::Done);
        assert_eq!(s.doc.project.graph.nodes.len(), 4);
        assert_eq!(
            s.doc.project.graph.edges.len(),
            2,
            "the inner wire is pasted"
        );
        assert_eq!(s.selection.len(), 2);
        let steps = s.history.len();
        assert_eq!(dispatch(&mut s, Action::Delete), Outcome::Done);
        assert_eq!(s.doc.project.graph.nodes.len(), 2);
        assert_eq!(s.history.len(), steps + 1);
        dispatch(&mut s, Action::Undo);
        assert_eq!(s.doc.project.graph.nodes.len(), 4);
        // no graph panel registered: forwarded actions answer "not available"
        assert!(matches!(
            dispatch(&mut s, Action::Tidy),
            Outcome::NotAvailable(_)
        ));
        s.set_panels([PanelId("graph")]);
        assert_eq!(dispatch(&mut s, Action::Tidy), Outcome::Done);
        assert_eq!(s.take_panel_actions(PanelId("graph")).len(), 1);
    }

    #[test]
    fn save_and_open_through_the_io_threads() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        insert(&mut s, "trial.noise");
        assert!(s.doc.is_dirty());
        let path = dir.path().join("valley.terrane");
        s.queue(Action::SaveTo(path.clone()));
        assert!(s.run_until_idle(WAIT));
        assert!(path.is_file());
        assert!(!s.doc.is_dirty());
        assert_eq!(s.doc.path.as_deref(), Some(path.as_path()));
        let fp = s.doc.fingerprint();
        s.replace_document(Document::new("Other"));
        s.queue(Action::Open(path.clone()));
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.doc.fingerprint(), fp);
        assert_eq!(s.prefs.recents.first(), Some(&path));
    }

    /// A fixture file at `path` with one noise node, named after the file.
    fn fixture(path: &std::path::Path) {
        let mut project = Project::new("fixture");
        project.graph.add_node(NodeDoc::new("trial.noise"));
        project.save(path).expect("save");
    }

    #[test]
    fn a_save_that_finishes_after_an_open_leaves_the_opened_document_alone() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        let other = dir.path().join("other.terrane");
        fixture(&other);
        // a fresh, not dirty document: its revision is the one a fresh opened file has too
        let saved_path = dir.path().join("saved.terrane");
        assert_eq!(
            dispatch(&mut s, Action::SaveTo(saved_path.clone())),
            Outcome::Started
        );
        // the Open of another file finishes first (the IO threads give no order)
        let loaded = Project::load(&other).expect("load");
        s.replace_document(Document::from_project(loaded.project, Some(other.clone())));
        assert!(s.run_until_idle(WAIT));
        assert!(saved_path.is_file(), "the save itself is done");
        assert_eq!(s.doc.path.as_deref(), Some(other.as_path()));
        assert_eq!(s.doc.name(), "fixture");
        assert!(!s.doc.is_dirty());
        assert!(s.prefs.recents.contains(&saved_path));
        // Save writes the opened document to its own file, not over the saved one
        let before = std::fs::read_to_string(&saved_path).expect("saved");
        s.queue(Action::Save);
        assert!(s.run_until_idle(WAIT));
        assert_eq!(std::fs::read_to_string(&saved_path).expect("saved"), before);
    }

    #[test]
    fn a_save_that_finishes_after_new_keeps_the_new_document_untitled_and_dirty() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        insert(&mut s, "trial.noise");
        let path = dir.path().join("valley.terrane");
        assert_eq!(
            dispatch(&mut s, Action::SaveTo(path.clone())),
            Outcome::Started
        );
        // the user discards the changes and makes a new document, then edits it
        s.discard_ok = true;
        assert_eq!(dispatch(&mut s, Action::New), Outcome::Done);
        insert(&mut s, "trial.noise");
        assert!(s.run_until_idle(WAIT));
        assert!(path.is_file());
        assert_eq!(s.doc.name(), "Untitled");
        assert_eq!(s.doc.path, None);
        assert!(s.doc.is_dirty());
        assert_eq!(s.prefs.recents.first(), Some(&path));
    }

    #[test]
    fn a_save_of_the_open_document_marks_it_saved() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        insert(&mut s, "trial.noise");
        let path = dir.path().join("ridge.terrane");
        assert_eq!(
            dispatch(&mut s, Action::SaveTo(path.clone())),
            Outcome::Started
        );
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.doc.name(), "ridge");
        assert_eq!(s.doc.path.as_deref(), Some(path.as_path()));
        assert!(!s.doc.is_dirty());
    }

    #[test]
    fn the_last_open_wins_and_new_after_open_stays() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        let (a, b) = (dir.path().join("a.terrane"), dir.path().join("b.terrane"));
        fixture(&a);
        fixture(&b);
        assert_eq!(dispatch(&mut s, Action::Open(a.clone())), Outcome::Started);
        assert_eq!(dispatch(&mut s, Action::Open(b.clone())), Outcome::Started);
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.doc.path.as_deref(), Some(b.as_path()));
        // an Open still reading when New makes another document does not replace it
        assert_eq!(dispatch(&mut s, Action::Open(a.clone())), Outcome::Started);
        assert_eq!(dispatch(&mut s, Action::New), Outcome::Done);
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.doc.path, None);
        assert_eq!(s.doc.name(), "Untitled");
    }

    #[test]
    fn open_finds_files_kept_next_to_the_project() {
        use terrane_core::graph::NodeDoc;
        use terrane_core::params::ParamValue;
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::create_dir(dir.path().join("t.files")).expect("dir");
        std::fs::write(dir.path().join("t.files/h.png"), b"png").expect("file");
        let mut project = terrane_core::project::format::Project::new("t");
        let mut n = NodeDoc::new("import.import");
        n.params
            .set("file", ParamValue::FilePath("t.files/h.png".into()));
        let id = project.graph.add_node(n);
        let path = dir.path().join("t.terrane");
        project.save(&path).expect("save");
        let mut s = state(dir.path());
        s.queue(Action::Open(path));
        assert!(s.run_until_idle(WAIT));
        let want = dir.path().join("t.files/h.png");
        assert_eq!(
            s.doc.project.graph.nodes[&id].params.get("file"),
            Some(&ParamValue::FilePath(want.to_string_lossy().into_owned()))
        );
    }

    #[test]
    fn a_failed_save_as_keeps_the_name_and_path() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        insert(&mut s, "trial.noise");
        let before = s.doc.name().to_string();
        let bad = dir.path().join("no-such-folder").join("x.terrane");
        s.queue(Action::SaveTo(bad.clone()));
        assert!(s.run_until_idle(WAIT));
        assert!(!bad.exists());
        assert_eq!(s.doc.name(), before);
        assert_eq!(s.doc.path, None);
        assert!(s.doc.is_dirty());
        // a save that works takes the file's name
        let good = dir.path().join("valley.terrane");
        s.queue(Action::SaveTo(good.clone()));
        assert!(s.run_until_idle(WAIT));
        assert_eq!(s.doc.name(), "valley");
        assert!(!s.doc.is_dirty());
        let text = std::fs::read_to_string(&good).expect("saved");
        assert!(text.contains("\"valley\""), "{text}");
    }

    #[test]
    fn new_window_starts_a_second_process_and_reports_a_failure() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().expect("tmp");
        let marker = d.path().join("started");
        let exe = d.path().join("fake-terrane-app");
        let script = format!("#!/bin/sh\necho $$ > '{}'\n", marker.display());
        std::fs::write(&exe, script).expect("script");
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        // a fork in another test thread can hold the script's write handle for a moment
        // ("Text file busy"): try again shortly
        let mut started = spawn_window(&exe);
        for _ in 0..50 {
            match &started {
                Outcome::Failed(m) if m.contains("busy") => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    started = spawn_window(&exe);
                }
                _ => break,
            }
        }
        assert!(matches!(started, Outcome::Done));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !marker.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let pid = std::fs::read_to_string(&marker).expect("the second process ran");
        let pid: u32 = pid.trim().parse().expect("pid");
        assert_ne!(pid, std::process::id(), "a separate process");
        let missing = d.path().join("no-such-app");
        match spawn_window(&missing) {
            Outcome::Failed(msg) => assert!(msg.starts_with("A new window could not start")),
            _ => panic!("a missing program fails"),
        }
    }
}
