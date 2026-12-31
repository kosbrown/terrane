//! Panel `import`: the "Import heightmap" command (M4 guide design, part A). File > Import
//! heightmap..., Ctrl+Shift+I, the command palette and the Welcome sheet's "Import heightmap"
//! button open the in-app file browser; the chosen path, or the path of the script action
//! `file.import_path {path, into}`, is read on an IO thread for its facts, then becomes a new
//! starter document or an Import node in the open document (asking with a sheet when the
//! document is not empty). Afterwards the Import node is selected, its "Import settings" are
//! outlined, and the viewport shows the height Output with the Color layer on, framed.
//!
//! One import at a time: a request (the command, a drop, the script action) that comes while the
//! browser, a sheet or a read is in progress is refused with a message, so it never removes an
//! open sheet or leaves the browser without its controller. An import added to the open
//! document plans its node ids against the graph; when other actions are queued before it, the
//! plan waits for the next frame, so no other edit takes those ids first.
//!
//! The controller draws nothing in a slot: its sheets are drawn over the window from
//! [`Panel::tick`]. Scripts read `/panels/import`: `dialog`, `asking`, `discarding`, `busy`,
//! `last` (`path`, `into`, `outcome`: new, added, cancelled or failed; `node`, `message`),
//! `facts` (`size_px`, `bits`, `kind`) and `highlight`.

use std::any::Any;
use std::path::{Path, PathBuf};

use egui::Ui;
use serde_json::{Value, json};
use terrane_app_core::action::{Action, PanelAction, ViewLayer};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::file_browser::{FileBrowser, FileFilter, home_dir};
use terrane_app_core::import::{
    FactsCache, FileFacts, FileKind, IMAGE_EXTENSIONS, ImportHighlight, ImportInto,
    MESH_EXTENSIONS, add_plan, probe_file, starter,
};
use terrane_app_core::menus::checked;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::eval::threads::IoTicket;
use terrane_core::graph::NodeId;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::pace;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};

/// Panel id of the import controller (A1 forwards `file.import` and `file.import_path` to it).
pub const IMPORT_ID: PanelId = PanelId("import");
/// Tag of the file browser the controller opens.
pub const DIALOG_TAG: &str = "import";
/// Title of the file browser and of the ask sheet (their HitRegistry label).
pub const TITLE: &str = "Import heightmap";
/// The file browser's confirm button.
pub const CONFIRM: &str = "Import";
/// The ask sheet's buttons.
pub const ADD_BUTTON: &str = "Add to this document";
pub const NEW_BUTTON: &str = "New document";
/// The file browser's filters.
pub const IMAGES_FILTER: &str = "Height images";
pub const MESHES_FILTER: &str = "Meshes";
/// Prefs key (`prefs.extra`) of the folder the browser starts in.
pub const PREF_IMPORT_DIR: &str = "import_dir";
/// The message when an import request comes while another one is in progress.
pub const BUSY_MESSAGE: &str = "Finish the open import first.";
/// Frames an add waits for the action queue to be empty before it is planned all the same.
const ADD_WAIT_FRAMES: u32 = 30;

/// "Import heightmap" with a hint where it goes (the Welcome sheet's button: a new document).
#[derive(Debug)]
pub struct ImportRequest {
    pub into: ImportInto,
}

impl PanelAction for ImportRequest {
    fn label(&self) -> String {
        TITLE.to_string()
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

/// What the last import did, for scripts.
#[derive(Clone, Debug, Default, PartialEq)]
struct Last {
    path: String,
    into: &'static str,
    outcome: &'static str,
    node: Option<NodeId>,
    message: Option<String>,
}

/// Where the controller is.
enum Stage {
    Idle,
    /// The file browser is open.
    Dialog {
        into: ImportInto,
    },
    /// The file's facts are being read.
    Reading {
        path: PathBuf,
        into: ImportInto,
        /// The document generation (`AppState::document_generation`) when the read started.
        document: u64,
        ticket: IoTicket<Result<FileFacts, String>>,
    },
    /// The sheet asks: new document or add to this one.
    Asking {
        path: PathBuf,
        facts: FileFacts,
    },
    /// "Discard changes?" before a new document replaces an edited one.
    Discarding {
        path: PathBuf,
        facts: FileFacts,
    },
    /// The import goes into the open document once no other action is queued before it.
    Adding {
        path: PathBuf,
        facts: FileFacts,
        waited: u32,
    },
}

/// The import controller.
pub struct ImportFlowPanel {
    stage: Stage,
    last: Option<Last>,
    facts: Option<FileFacts>,
}

impl Default for ImportFlowPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportFlowPanel {
    pub fn new() -> Self {
        Self {
            stage: Stage::Idle,
            last: None,
            facts: None,
        }
    }

    /// Take the actions forwarded to the panel.
    fn inbox(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(IMPORT_ID) {
            let a = a.into_any();
            let a = match a.downcast::<ImportRequest>() {
                Ok(r) => {
                    if self.idle_or_refuse(cx.app) {
                        self.open_dialog(cx, r.into);
                    }
                    continue;
                }
                Err(a) => a,
            };
            if let Ok(f) = a.downcast::<Forwarded>() {
                match f.action {
                    Action::Import if self.idle_or_refuse(cx.app) => {
                        self.open_dialog(cx, ImportInto::Ask)
                    }
                    Action::ImportPath { path, into } if self.idle_or_refuse(cx.app) => {
                        self.read(cx.app, path, into)
                    }
                    _ => {}
                }
            }
        }
    }

    /// True when no import is in progress; else tell the user and refuse the new request.
    fn idle_or_refuse(&self, app: &mut AppState) -> bool {
        let idle = matches!(self.stage, Stage::Idle);
        if !idle {
            app.toast(Status::Info, BUSY_MESSAGE);
        }
        idle
    }

    fn open_dialog(&mut self, cx: &mut AppCtx<'_>, into: ImportInto) {
        let browser = FileBrowser::open_file(start_dir(cx.app))
            .with_title(TITLE)
            .with_confirm(CONFIRM)
            .with_filter(FileFilter::new(IMAGES_FILTER, IMAGE_EXTENSIONS))
            .with_filter(FileFilter::new(MESHES_FILTER, MESH_EXTENSIONS))
            // no height image: the generate controller takes over (it reads the alternative)
            .with_alternative(crate::generate_flow::TITLE);
        cx.open_file_browser(DIALOG_TAG, browser);
        self.stage = Stage::Dialog { into };
    }

    /// The browser closed: queue the import of the chosen file, or note the cancel.
    fn dialog_result(&mut self, cx: &mut AppCtx<'_>) {
        let Stage::Dialog { into } = self.stage else {
            return;
        };
        let Some(choice) = cx.take_file_choice(DIALOG_TAG) else {
            if !cx.files.is_open() {
                // the browser was replaced by another one
                self.stage = Stage::Idle;
            }
            return;
        };
        self.stage = Stage::Idle;
        match choice {
            Some(c) => cx.app.queue(Action::ImportPath { path: c.path, into }),
            None => self.finish(String::new(), into, "cancelled", None, None),
        }
    }

    /// Start reading the facts of `path` on an IO thread.
    fn read(&mut self, app: &mut AppState, path: PathBuf, into: ImportInto) {
        let Some(io) = app.io() else {
            self.fail(app, &path, into, "the file threads are not running".into());
            return;
        };
        let owned = path.clone();
        let ticket = io.submit(move || probe_file(&owned));
        let document = app.document_generation();
        self.stage = Stage::Reading {
            path,
            into,
            document,
            ticket,
        };
    }

    /// The file is read, or its nodes wait for the document.
    fn waits(&self) -> bool {
        matches!(self.stage, Stage::Reading { .. } | Stage::Adding { .. })
    }

    /// The facts arrived: decide where the import goes.
    fn poll_read(&mut self, cx: &mut AppCtx<'_>) {
        let Stage::Reading { ticket, .. } = &self.stage else {
            return;
        };
        let Some(result) = ticket.try_take() else {
            return;
        };
        let Stage::Reading {
            path,
            into,
            document,
            ..
        } = std::mem::replace(&mut self.stage, Stage::Idle)
        else {
            return;
        };
        // "Add to this document" was for the document open then: when another one was opened
        // while the file was read, ask again instead of adding to it.
        let into = if into == ImportInto::Add && document != cx.app.document_generation() {
            ImportInto::Ask
        } else {
            into
        };
        let facts = match result {
            Ok(Ok(f)) => f,
            Ok(Err(e)) => return self.fail(cx.app, &path, into, e),
            Err(e) => return self.fail(cx.app, &path, into, e.to_string()),
        };
        cx.ext
            .get_or_default::<FactsCache>()
            .put(&path, facts.clone());
        self.facts = Some(facts.clone());
        match into {
            ImportInto::Add => self.add(cx, &path, &facts),
            ImportInto::New => self.new_document(cx, path, facts, into, false),
            ImportInto::Ask if is_empty(cx.app) => self.new_document(cx, path, facts, into, false),
            ImportInto::Ask => self.stage = Stage::Asking { path, facts },
        }
    }

    /// Replace the document by a starter document; asks first when the document has unsaved
    /// changes (`discard_ok`: the user said yes already).
    fn new_document(
        &mut self,
        cx: &mut AppCtx<'_>,
        path: PathBuf,
        facts: FileFacts,
        into: ImportInto,
        discard_ok: bool,
    ) {
        if cx.app.doc.is_dirty() && !discard_ok {
            self.stage = Stage::Discarding { path, facts };
            return;
        }
        let reg = cx.app.registry().clone();
        let (project, ids) = starter(&path, &facts, &reg);
        cx.app
            .replace_document(Document::from_project(project, None));
        show_result(cx, ids.import, ids.height_out, true);
        remember_folder(cx.app, &path);
        self.finish(display(&path), into, "new", Some(ids.import), None);
    }

    /// Add the import to the open document: now when no action is queued before it, else in a
    /// later frame (see [`Stage::Adding`]).
    fn add(&mut self, cx: &mut AppCtx<'_>, path: &Path, facts: &FileFacts) {
        self.stage = Stage::Adding {
            path: path.to_path_buf(),
            facts: facts.clone(),
            waited: 0,
        };
        self.poll_add(cx);
    }

    fn poll_add(&mut self, cx: &mut AppCtx<'_>) {
        let Stage::Adding { waited, .. } = &mut self.stage else {
            return;
        };
        if cx.app.queued() > 0 && *waited < ADD_WAIT_FRAMES {
            *waited += 1;
            return;
        }
        let Stage::Adding { path, facts, .. } = std::mem::replace(&mut self.stage, Stage::Idle)
        else {
            return;
        };
        self.add_now(cx, &path, &facts);
    }

    fn add_now(&mut self, cx: &mut AppCtx<'_>, path: &Path, facts: &FileFacts) {
        let plan = add_plan(
            &cx.app.doc.project.graph,
            &cx.app.doc.project.world,
            path,
            facts,
        );
        cx.app.queue(Action::Apply(plan.tx));
        show_result(cx, plan.import, plan.output, false);
        remember_folder(cx.app, path);
        self.finish(
            display(path),
            ImportInto::Add,
            "added",
            Some(plan.import),
            None,
        );
    }

    fn fail(&mut self, app: &mut AppState, path: &Path, into: ImportInto, reason: String) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| display(path));
        let message = format!("Cannot read {name}: {reason}");
        app.toast(Status::Error, message.clone());
        self.stage = Stage::Idle;
        self.finish(display(path), into, "failed", None, Some(message));
    }

    fn finish(
        &mut self,
        path: String,
        into: ImportInto,
        outcome: &'static str,
        node: Option<NodeId>,
        message: Option<String>,
    ) {
        self.last = Some(Last {
            path,
            into: into.id(),
            outcome,
            node,
            message,
        });
    }

    /// The ask sheet and the "Discard changes?" sheet.
    fn sheets(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        match std::mem::replace(&mut self.stage, Stage::Idle) {
            Stage::Asking { path, facts } => match ask_sheet(ctx, &path) {
                Answer::Waiting => self.stage = Stage::Asking { path, facts },
                Answer::Cancel => {
                    self.finish(display(&path), ImportInto::Ask, "cancelled", None, None)
                }
                Answer::Add => self.add(cx, &path, &facts),
                Answer::New => self.new_document(cx, path, facts, ImportInto::Ask, false),
            },
            Stage::Discarding { path, facts } => match discard_sheet(ctx, cx.app) {
                Some(true) => self.new_document(cx, path, facts, ImportInto::New, true),
                Some(false) => {
                    self.finish(display(&path), ImportInto::New, "cancelled", None, None);
                }
                None => self.stage = Stage::Discarding { path, facts },
            },
            other => self.stage = other,
        }
    }

    fn probe(&self, cx: &mut AppCtx<'_>) {
        let last = self.last.as_ref().map(|l| {
            json!({
                "path": l.path,
                "into": l.into,
                "outcome": l.outcome,
                "node": l.node.map(|n| n.0),
                "message": l.message,
            })
        });
        let facts = self.facts.as_ref().map(|f| {
            json!({
                "size_px": f.size_px,
                "bits": f.bits,
                "kind": match f.kind {
                    FileKind::Image => "image",
                    FileKind::Svg => "svg",
                    FileKind::Mesh => "mesh",
                },
            })
        });
        let highlight = cx
            .ext
            .get::<ImportHighlight>()
            .and_then(ImportHighlight::node)
            .is_some();
        cx.ext.get_or_default::<ScriptProbes>().set(
            "import",
            json!({
                "dialog": matches!(self.stage, Stage::Dialog { .. }),
                "asking": matches!(self.stage, Stage::Asking { .. }),
                "discarding": matches!(self.stage, Stage::Discarding { .. }),
                "busy": matches!(self.stage, Stage::Reading { .. } | Stage::Adding { .. }),
                "last": last.unwrap_or(Value::Null),
                "facts": facts.unwrap_or(Value::Null),
                "highlight": highlight,
            }),
        );
    }
}

impl Panel for ImportFlowPanel {
    fn id(&self) -> PanelId {
        IMPORT_ID
    }
    fn title(&self) -> &str {
        TITLE
    }
    fn slot(&self) -> Slot {
        Slot::StatusBar
    }
    fn ui(&mut self, _ui: &mut Ui, _cx: &mut AppCtx<'_>) {}

    fn tick(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        let waited = self.waits();
        self.inbox(cx);
        self.dialog_result(cx);
        self.poll_read(cx);
        self.sheets(ctx, cx);
        self.poll_add(cx);
        if self.waits() {
            pace::wait_frame(ctx);
        } else if waited {
            pace::settle(ctx);
        }
        self.probe(cx);
    }
}

/// True when the open document is empty: no nodes, no changes, never saved.
pub fn is_empty(app: &AppState) -> bool {
    app.doc.project.graph.nodes.is_empty() && !app.doc.is_dirty() && app.doc.path.is_none()
}

/// The folder the browser starts in: the last import's folder, else the document's, else home.
pub fn start_dir(app: &AppState) -> PathBuf {
    app.prefs
        .extra
        .get(PREF_IMPORT_DIR)
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .or_else(|| {
            app.doc
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .map(Path::to_path_buf)
        })
        .or_else(home_dir)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Remember the folder of an imported file for the next browser (saved with the prefs).
fn remember_folder(app: &mut AppState, path: &Path) {
    let Some(dir) = path.parent().map(|d| d.display().to_string()) else {
        return;
    };
    if app.prefs.extra.get(PREF_IMPORT_DIR).and_then(Value::as_str) == Some(dir.as_str()) {
        return;
    }
    let mut prefs = app.prefs.clone();
    prefs
        .extra
        .insert(PREF_IMPORT_DIR.into(), Value::String(dir));
    app.queue(Action::SetPrefs(Box::new(prefs)));
}

/// After an import: select the Import node, show the Node tab with Import settings outlined,
/// view the height Output with the Color and Shape layers on, and frame the view. Public
/// actions only; a new document (`fresh`) has every layer at its default (on).
fn show_result(cx: &mut AppCtx<'_>, import: NodeId, viewed: NodeId, fresh: bool) {
    cx.app.queue(Action::Select(vec![import]));
    cx.app.queue(Action::InspectorTab("node"));
    cx.app.queue(Action::ViewNode(viewed));
    if !fresh {
        for layer in [ViewLayer::Shape, ViewLayer::Color] {
            if checked(cx.app, layer.action_id()) == Some(false) {
                cx.app.queue(Action::ToggleLayer(layer));
            }
        }
    }
    cx.app.queue(Action::Frame);
    cx.ext.insert(ImportHighlight::on(import));
}

fn display(path: &Path) -> String {
    path.display().to_string()
}

/// The answer of the ask sheet this pass.
enum Answer {
    Waiting,
    Cancel,
    Add,
    New,
}

/// The ask sheet: "New document" is the default button (the primary style); as in every sheet
/// the focus starts on Cancel, so Enter right away cancels and Escape cancels; Tab reaches the
/// other buttons and Enter presses the focused one.
fn ask_sheet(ctx: &egui::Context, path: &Path) -> Answer {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| display(path));
    let r = Sheet::new("import-ask", TITLE)
        .width(480.0)
        .button("Cancel", SheetButtonRole::Cancel)
        .button(ADD_BUTTON, SheetButtonRole::Other)
        .button(NEW_BUTTON, SheetButtonRole::Default)
        .show(ctx, |ui| {
            let t = tokens(ui.ctx());
            ui.label(TextRole::Body.rich(&name).strong().color(t.text));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    TextRole::Body
                        .rich(
                            "Make a new document from this file, or add it to the open document \
                             as an Import node.",
                        )
                        .color(t.text_secondary),
                )
                .wrap(),
            );
        });
    if r.cancelled {
        return Answer::Cancel;
    }
    match r.pressed {
        Some(1) => Answer::Add,
        Some(2) => Answer::New,
        _ => Answer::Waiting,
    }
}

/// "Discard changes?" before a new document; `Some(discard)` once answered (Generate heightmap
/// asks the same).
pub(crate) fn discard_sheet(ctx: &egui::Context, app: &AppState) -> Option<bool> {
    let r = Sheet::new(
        "import-discard",
        format!("Discard changes to {}?", app.doc.name()),
    )
    .message(
        "A new document replaces the open one. Your changes will be lost if you do not save them.",
    )
    .button("Cancel", SheetButtonRole::Cancel)
    .button("Discard changes", SheetButtonRole::Destructive)
    .show(ctx, |_| {});
    if r.cancelled {
        Some(false)
    } else if r.pressed == Some(1) {
        Some(true)
    } else {
        None
    }
}
