//! Panel `generate`: "Generate heightmap" for a user who has no height image (M4 guide, user
//! request "if heightmap not imported, have a button to generate one"). The Welcome sheet, the
//! Import heightmap file browser, File > Generate heightmap... and the inspector of an Import
//! node without a file open its sheet:
//!
//! ```text
//! +- Generate heightmap -----------------------------------------------+
//! | Make a terrain without a height image.                             |
//! | Kind                                                               |
//! | [Hills ] [Mountains] [Ridged range] [Dunes      ]                  |
//! | [Island] [Uniform  ] [Continent   ] [Archipelago]                  |
//! | [Atoll ] [World map] [Equirectangular]                             |
//! | Rolling hills over all of the world.                               |
//! | +-----------+  Width  [-] 8192 m [+]                               |
//! | | thumbnail |  Depth  [-] 8192 m [+]                               |
//! | |  (relief) |  High   [-]  800 m [+]                               |
//! | +-----------+  Seed   [-]    1 [+]  [New seed]                     |
//! | (Equirectangular, world not 2:1) ! Use a world twice as wide ...   |
//! |                                            [Cancel]  [Generate]    |
//! +--------------------------------------------------------------------+
//! ```
//!
//! The Kind grid has one tile per [`GenKind`] (a kit `Thumbnail`: Tab reaches it, Space or a
//! click picks it). A tile's picture shows the kind, not the current seed: the kind's chain on
//! the default world at [`TILE_PX`] pixels, made once per app session on a worker thread, one
//! job at a time after the big preview. Picking World map or Equirectangular makes the world
//! twice as wide as it is deep once (the user can change it again); Equirectangular on another
//! shape shows [`ASPECT_NOTE`] under the fields.
//!
//! Generate runs the action `file.generate_heightmap` with the sheet's values (so scripts and
//! the tutorial see it), which makes a new document with the chain ([`starter`]), or puts the
//! chain in the place of an Import node without a file ([`replace_plan`], one undo step,
//! applied at once; a toast names the Mask and Color wires that had to go). The view then
//! shows the height Output in coloured 3D, framed, with the chain's last node selected (and the
//! Water layer on for a kind with a sea). The thumbnail is the chain's height at [`THUMB_PX`]
//! pixels, evaluated on a worker thread with relief shading, the sea in blue-grey.
//!
//! "Save as heightmap..." (`file.save_heightmap`, from the inspector) writes the generated
//! height (of the selected generated chain, else the newest) as a 16-bit PNG and its sidecar
//! ([`save_heightmap`]) that File > Import heightmap reads back.
//!
//! Scripts read `/panels/generate`: `sheet`, `target` (`new` or the Import node id), `kind`,
//! `seed`, `size`, `high`, `thumb` (`none`, `busy`, `ready`, `failed`), `tiles` (kind pictures
//! ready, 0 to 11), `aspect_note` (the Equirectangular note shows), `discarding`,
//! `saving`, `last` (`outcome`: new, replaced, cancelled or failed; `kind`, `seed`, `nodes`,
//! `message`) and `saved` (`path`, `size_px`, `pixel_m`, `range`).

use std::path::{Path, PathBuf};

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use serde_json::{Value, json};
use terrane_app_core::action::{Action, GenerateArgs, ViewLayer};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::engine_bridge::NodeState;
use terrane_app_core::file_browser::{FileBrowser, FileFilter};
use terrane_app_core::generate::{
    FIRST_SEED, GENERATE_PANEL, GenKind, GenSettings, GenTarget, GenerateRequest, Generated,
    HIGH_RANGE_M, HeightJob, Saved, WORLD_EDGE_RANGE_M, generated_for_selection, next_seed,
    preview_graph, replace_plan, save_heightmap, save_name, save_target, shaded_thumbnail_rgb,
    starter,
};
use terrane_app_core::import::probe_file;
use terrane_app_core::menus::checked;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::document::Document;
use terrane_core::graph::{Edge, GraphSnapshot, NodeId};
use terrane_core::params::ParamValue;
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::icons::{self, Icon};
use terrane_ui_kit::pace;
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::{Status, metrics};
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};
use terrane_ui_kit::widgets::stepper_field::StepperField;
use terrane_ui_kit::widgets::thumbnail::Thumbnail;

use crate::import_flow::{DIALOG_TAG as IMPORT_DIALOG_TAG, discard_sheet, start_dir};

/// Panel id of the controller (A1 forwards the `file.generate*` and `file.save_heightmap*`
/// actions to it).
pub const GENERATE_ID: PanelId = GENERATE_PANEL;
/// Title of the sheet (its HitRegistry label) and the label of every button that opens it.
pub const TITLE: &str = terrane_app_core::generate::TITLE;
/// The sheet's confirm button.
pub const GENERATE_BUTTON: &str = "Generate";
/// The button that picks the next seed.
pub const NEW_SEED: &str = terrane_app_core::generate::RESEED_LABEL;
/// The line under the title.
pub const INTRO: &str = "Make a terrain without a height image.";
/// The label of the kind picker.
pub const KIND_LABEL: &str = "Kind";
/// The field labels: the world fields reuse the approved Width and Depth, and the top height
/// is High, as in Import settings (the node a generated chain replaces).
pub const WIDTH_LABEL: &str = "Width";
pub const DEPTH_LABEL: &str = "Depth";
pub const HIGH_LABEL: &str = "High";
pub const SEED_LABEL: &str = "Seed";
/// The unit after the world fields' numbers.
const METRES_SUFFIX: &str = " m";
/// The thumbnail while it is computed, and when it cannot be.
pub const PREVIEW_BUSY: &str = "Making preview...";
pub const PREVIEW_FAILED: &str = "No preview";
/// The accessible name of the thumbnail.
pub const PREVIEW_LABEL: &str = "Preview of the heightmap";
/// Title and confirm button of the save browser.
pub const SAVE_TITLE: &str = "Save as heightmap";
pub const SAVE_CONFIRM: &str = "Save";
/// Tag of the save browser.
pub const SAVE_TAG: &str = "generate-save";
/// The note under the fields while Equirectangular's world is not twice as wide as it is deep
/// (the wording of the Sphere Noise help).
pub const ASPECT_NOTE: &str = "Use a world twice as wide as it is deep for true shapes.";
/// Pixels per edge of the sheet's thumbnail.
pub const THUMB_PX: u32 = 96;
/// Pixels across a kind tile's picture before it is cut to the tile's shape.
pub const TILE_PX: u32 = 64;
/// Size of a kind tile's picture, in points: wide, as the two map kinds are.
const TILE_SIZE: egui::Vec2 = egui::vec2(104.0, 64.0);
/// Kind tiles per row: 4 x 104 points and 3 gaps fit the sheet's 560 points.
const TILE_COLUMNS: usize = 4;
/// Gap between kind tiles, in points.
const TILE_GAP: f32 = 8.0;
/// How far the world's width over depth may be from 2 before the aspect note shows.
const ASPECT_TOLERANCE: f64 = 0.01;
/// Size of the thumbnail on screen, in points.
const THUMB_SIZE: f32 = 144.0;
/// Steps of the fields: a world edge moves by a quarter kilometre, the height by 50 m.
const EDGE_STEP_M: f64 = 256.0;
const HEIGHT_STEP_M: f64 = 50.0;

fn target_json(target: GenTarget) -> Value {
    match target {
        GenTarget::NewDocument => json!("new"),
        GenTarget::ReplaceImport(n) => json!(n.0),
    }
}

/// The open sheet.
struct SheetState {
    target: GenTarget,
    settings: GenSettings,
    thumb: Thumb,
}

/// The thumbnail of the sheet: the settings it shows and its texture or job.
#[derive(Default)]
struct Thumb {
    of: Option<GenSettings>,
    job: Option<HeightJob<ColorImage>>,
    texture: Option<TextureHandle>,
    failed: bool,
}

impl Thumb {
    fn state(&self) -> &'static str {
        match (&self.job, &self.texture, self.failed) {
            (Some(_), _, _) => "busy",
            (None, _, true) => "failed",
            (None, Some(_), false) => "ready",
            (None, None, false) => "none",
        }
    }
}

/// What the last generation did, for scripts.
#[derive(Clone, Debug, PartialEq)]
struct Last {
    outcome: &'static str,
    kind: GenKind,
    seed: u64,
    nodes: Vec<NodeId>,
    message: Option<String>,
}

/// The controller of Generate heightmap and Save as heightmap.
#[derive(Default)]
pub struct GenerateFlowPanel {
    sheet: Option<SheetState>,
    /// "Discard changes?" before a generated document replaces an edited one.
    discarding: Option<GenSettings>,
    /// The save browser is open.
    save_dialog: bool,
    save_job: Option<HeightJob<Saved>>,
    saved: Option<Saved>,
    last: Option<Last>,
    /// The pictures of the kind tiles, kept for the app session.
    tiles: KindTiles,
}

/// The pictures of the kind tiles: made one at a time, each once.
#[derive(Default)]
struct KindTiles {
    textures: Vec<(GenKind, TextureHandle)>,
    job: Option<(GenKind, HeightJob<ColorImage>)>,
    /// Kinds whose picture could not be made (they keep the placeholder).
    failed: Vec<GenKind>,
}

impl KindTiles {
    /// The number of pictures ready.
    fn ready(&self) -> usize {
        self.textures.len()
    }

    fn texture(&self, kind: GenKind) -> Option<egui::TextureId> {
        self.textures
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, t)| t.id())
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Take a finished picture, then start the next missing one unless `wait` (the big preview
    /// goes first).
    fn update(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>, wait: bool) {
        if let Some((kind, job)) = &self.job
            && let Some(result) = job.poll()
        {
            let kind = *kind;
            self.job = None;
            match result {
                Ok(image) => {
                    let name = format!("generate-tile-{}", kind.id());
                    let texture = ctx.load_texture(name, image, TextureOptions::LINEAR);
                    self.textures.push((kind, texture));
                }
                Err(_) => self.failed.push(kind),
            }
        }
        if wait || self.job.is_some() {
            return;
        }
        let missing = GenKind::ALL
            .into_iter()
            .find(|k| self.texture(*k).is_none() && !self.failed.contains(k));
        if let Some(kind) = missing {
            match start_picture(cx, &tile_settings(kind), TILE_PX, Some(TILE_SIZE)) {
                Some(job) => self.job = Some((kind, job)),
                None => self.failed.push(kind),
            }
        }
    }
}

/// The settings a kind tile's picture shows: the kind on its default world, seed 1.
fn tile_settings(kind: GenKind) -> GenSettings {
    GenSettings::for_kind(kind)
}
impl GenerateFlowPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take the actions forwarded to the panel.
    fn inbox(&mut self, cx: &mut AppCtx<'_>) {
        for a in cx.app.take_panel_actions(GENERATE_ID) {
            let a = a.into_any();
            let a = match a.downcast::<GenerateRequest>() {
                Ok(r) => {
                    self.open_sheet(cx, r.target);
                    continue;
                }
                Err(a) => a,
            };
            let Ok(f) = a.downcast::<Forwarded>() else {
                continue;
            };
            match f.action {
                Action::Generate => self.open_sheet(cx, GenTarget::NewDocument),
                Action::GenerateHeightmap(args) => self.generate_from_args(cx, &args),
                Action::SaveHeightmap => self.open_save_dialog(cx),
                Action::SaveHeightmapTo(path) => self.start_save(cx, path),
                _ => {}
            }
        }
    }

    fn open_sheet(&mut self, cx: &mut AppCtx<'_>, target: GenTarget) {
        let settings = match target {
            // into an open document the world is shared: start from it
            GenTarget::ReplaceImport(_) => {
                GenSettings::for_world(GenKind::Hills, &cx.app.doc.project.world, FIRST_SEED)
            }
            GenTarget::NewDocument => GenSettings::default(),
        };
        self.sheet = Some(SheetState {
            target,
            settings,
            thumb: Thumb::default(),
        });
    }

    /// `file.generate_heightmap`: generate at once, without the sheet.
    fn generate_from_args(&mut self, cx: &mut AppCtx<'_>, args: &GenerateArgs) {
        let target = match args.node {
            Some(n) => GenTarget::ReplaceImport(n),
            None => GenTarget::NewDocument,
        };
        let mut s = match target {
            GenTarget::ReplaceImport(_) => {
                GenSettings::for_world(args.kind, &cx.app.doc.project.world, FIRST_SEED)
            }
            GenTarget::NewDocument => GenSettings::for_kind(args.kind),
        };
        if let Some(seed) = args.seed {
            s.seed = seed;
        }
        if let Some(size) = args.size_m {
            s.size_m = size;
        }
        if let Some(high) = args.high_m {
            s.high_m = high;
        }
        if let GenTarget::ReplaceImport(node) = target
            && has_usable_file(cx, node)
        {
            self.failed(cx, s, REPLACE_REFUSED.to_string());
            return;
        }
        self.generate(cx, target, s.clamped(), false);
    }

    /// Make the generated terrain (`discard_ok`: the user said yes to "Discard changes?").
    fn generate(
        &mut self,
        cx: &mut AppCtx<'_>,
        target: GenTarget,
        s: GenSettings,
        discard_ok: bool,
    ) {
        let reg = cx.app.registry().clone();
        let result = match target {
            GenTarget::NewDocument => {
                if cx.app.doc.is_dirty() && !discard_ok {
                    self.discarding = Some(s);
                    return;
                }
                starter(&s, &reg).map(|(project, ids)| {
                    cx.app
                        .replace_document(Document::from_project(project, None));
                    cx.app.queue(Action::ViewNode(ids.height_out));
                    ("new", ids.chain)
                })
            }
            GenTarget::ReplaceImport(import) => replace_plan(&cx.app.doc.project, &reg, import, &s)
                .and_then(|plan| {
                    // applied now, not queued: the plan's node ids follow the graph of this moment
                    cx.app.commit(plan.tx).map_err(|e| e.to_string())?;
                    if let Some(note) = dropped_note(&plan.dropped) {
                        cx.app.toast(Status::Warning, note);
                    }
                    Ok(("replaced", plan.chain))
                }),
        };
        if let Ok((_, chain)) = &result {
            show_result(cx, chain, s.kind, target == GenTarget::NewDocument);
        }
        self.last = Some(match result {
            Ok((outcome, nodes)) => Last {
                outcome,
                kind: s.kind,
                seed: s.seed,
                nodes,
                message: None,
            },
            Err(e) => return self.failed(cx, s, e),
        });
    }

    /// A generation that could not run: a toast and the probe's `last`.
    fn failed(&mut self, cx: &mut AppCtx<'_>, s: GenSettings, reason: String) {
        cx.app
            .toast(Status::Error, format!("Cannot generate: {reason}"));
        self.last = Some(Last {
            outcome: "failed",
            kind: s.kind,
            seed: s.seed,
            nodes: Vec::new(),
            message: Some(reason),
        });
    }

    fn cancelled(&mut self, s: GenSettings) {
        self.last = Some(Last {
            outcome: "cancelled",
            kind: s.kind,
            seed: s.seed,
            nodes: Vec::new(),
            message: None,
        });
    }

    fn open_save_dialog(&mut self, cx: &mut AppCtx<'_>) {
        let selection = selected_nodes(cx);
        let Some(record) = generated_for_selection(&cx.app.doc.project, &selection) else {
            cx.app
                .toast(Status::Warning, "There is no generated heightmap to save.");
            return;
        };
        let browser = FileBrowser::save_file(start_dir(cx.app), save_name(&record))
            .with_title(SAVE_TITLE)
            .with_confirm(SAVE_CONFIRM)
            .with_filter(FileFilter::new("PNG images", &["png"]));
        cx.open_file_browser(SAVE_TAG, browser);
        self.save_dialog = true;
    }

    fn save_dialog_result(&mut self, cx: &mut AppCtx<'_>) {
        if !self.save_dialog {
            return;
        }
        match cx.take_file_choice(SAVE_TAG) {
            Some(Some(c)) => {
                self.save_dialog = false;
                cx.app.queue(Action::SaveHeightmapTo(c.path));
            }
            Some(None) => self.save_dialog = false,
            None if !cx.files.is_open() => self.save_dialog = false,
            None => {}
        }
    }

    /// Write the generated height to `path` on a worker thread.
    fn start_save(&mut self, cx: &mut AppCtx<'_>, path: PathBuf) {
        let reg = cx.app.registry().clone();
        let selection = selected_nodes(cx);
        let project = &cx.app.doc.project;
        let Some(target) = generated_for_selection(project, &selection)
            .and_then(|record: Generated| save_target(&project.graph, &reg, &record))
        else {
            cx.app
                .toast(Status::Warning, "There is no generated heightmap to save.");
            return;
        };
        let opts = cx.app.bridge.opts(&cx.app.doc);
        let engine = cx.app.bridge.engine().clone();
        match save_heightmap(&engine, cx.app.doc.snapshot(), target, opts, &path) {
            Ok(job) => self.save_job = Some(job),
            Err(e) => cx
                .app
                .toast(Status::Error, format!("Cannot save the heightmap: {e}")),
        }
    }

    /// A picture of the sheet or a file is being made.
    fn waits(&self) -> bool {
        let thumb = self.sheet.as_ref().is_some_and(|s| s.thumb.job.is_some());
        thumb || self.tiles.busy() || self.save_job.is_some()
    }

    fn poll_save(&mut self, cx: &mut AppCtx<'_>) {
        let Some(result) = self.save_job.as_ref().and_then(HeightJob::poll) else {
            return;
        };
        self.save_job = None;
        match result {
            Ok(saved) => {
                cx.app
                    .toast(Status::Ok, format!("Saved {}.", saved.path.display()));
                self.saved = Some(saved);
            }
            Err(e) => cx
                .app
                .toast(Status::Error, format!("Cannot save the heightmap: {e}")),
        }
    }

    /// The sheet and the "Discard changes?" sheet.
    fn sheets(&mut self, ctx: &egui::Context, cx: &mut AppCtx<'_>) {
        if let Some(s) = self.discarding {
            match discard_sheet(ctx, cx.app) {
                Some(true) => {
                    self.discarding = None;
                    self.generate(cx, GenTarget::NewDocument, s, true);
                }
                Some(false) => {
                    self.discarding = None;
                    self.cancelled(s);
                }
                None => {}
            }
            return;
        }
        let Some(mut state) = self.sheet.take() else {
            return;
        };
        update_thumb(ctx, cx, &mut state);
        self.tiles.update(ctx, cx, state.thumb.job.is_some());
        let installed = installed_kinds(cx);
        match generate_sheet(ctx, &mut state, &self.tiles, installed) {
            SheetAnswer::Waiting => self.sheet = Some(state),
            SheetAnswer::Cancel => self.cancelled(state.settings),
            SheetAnswer::Generate => cx.app.queue(Action::GenerateHeightmap(args_of(&state))),
        }
    }

    fn probe(&self, cx: &mut AppCtx<'_>) {
        let sheet = self.sheet.as_ref();
        let s = sheet.map(|st| st.settings);
        let last = self.last.as_ref().map(|l| {
            json!({
                "outcome": l.outcome,
                "kind": l.kind.id(),
                "seed": l.seed,
                "nodes": l.nodes.iter().map(|n| n.0).collect::<Vec<_>>(),
                "message": l.message,
            })
        });
        let saved = self.saved.as_ref().map(|s| {
            json!({
                "path": s.path.display().to_string(),
                "size_px": s.size_px,
                "pixel_m": s.pixel_m,
                "range": s.range_m,
            })
        });
        cx.ext.get_or_default::<ScriptProbes>().set(
            GENERATE_ID.as_str(),
            json!({
                "sheet": sheet.is_some(),
                "target": sheet.map(|st| target_json(st.target)),
                "kind": s.map(|s| s.kind.id()),
                "seed": s.map(|s| s.seed),
                "size": s.map(|s| s.size_m),
                "high": s.map(|s| s.high_m),
                "thumb": sheet.map_or("none", |st| st.thumb.state()),
                "tiles": self.tiles.ready(),
                "aspect_note": s.is_some_and(|s| aspect_note(&s)),
                "discarding": self.discarding.is_some(),
                "saving": self.save_job.is_some(),
                "last": last.unwrap_or(Value::Null),
                "saved": saved.unwrap_or(Value::Null),
            }),
        );
    }
}

impl Panel for GenerateFlowPanel {
    fn id(&self) -> PanelId {
        GENERATE_ID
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
        if cx.take_alternative(IMPORT_DIALOG_TAG) {
            self.open_sheet(cx, GenTarget::NewDocument);
        }
        self.save_dialog_result(cx);
        self.poll_save(cx);
        self.sheets(ctx, cx);
        if self.waits() {
            pace::wait_frame(ctx);
        } else if waited {
            pace::settle(ctx);
        }
        self.probe(cx);
    }
}

/// After a generation: select the chain's last node (its inspector offers a new seed, Refine
/// and Save as heightmap) and frame the view; the Shape and Color layers (and Water for a
/// kind with a sea, whose sea is the point) are on. Public actions only.
fn show_result(cx: &mut AppCtx<'_>, chain: &[NodeId], kind: GenKind, fresh: bool) {
    if let Some(end) = chain.last() {
        cx.app.queue(Action::Select(vec![*end]));
    }
    cx.app.queue(Action::InspectorTab("node"));
    let mut layers = vec![ViewLayer::Shape, ViewLayer::Color];
    if kind.has_sea() {
        layers.push(ViewLayer::Water);
    }
    for layer in layers {
        // a new view has Shape and Color on (ViewLayer::on_by_default)
        let on = if fresh {
            layer.on_by_default()
        } else {
            checked(cx.app, layer.action_id()) != Some(false)
        };
        if !on {
            cx.app.queue(Action::ToggleLayer(layer));
        }
    }
    cx.app.queue(Action::Frame);
}

fn selected_nodes(cx: &AppCtx<'_>) -> Vec<NodeId> {
    cx.app.selection.nodes().iter().copied().collect()
}

/// The script action the sheet's Generate runs: every value of the sheet.
fn args_of(state: &SheetState) -> GenerateArgs {
    let s = state.settings.clamped();
    GenerateArgs {
        kind: s.kind,
        seed: Some(s.seed),
        size_m: Some(s.size_m),
        high_m: Some(s.high_m),
        node: match state.target {
            GenTarget::ReplaceImport(n) => Some(n),
            GenTarget::NewDocument => None,
        },
    }
}

/// Why a generation into an Import node with a usable file is refused.
const REPLACE_REFUSED: &str =
    "the Import node has a height image. Generate heightmap replaces an Import node without one.";

/// True when the Import node `node` has a file it can use: the inspector offers Generate
/// heightmap only for an Import node without a file or whose file cannot be read, and the
/// script action keeps to the same rule.
fn has_usable_file(cx: &AppCtx<'_>, node: NodeId) -> bool {
    let file = match cx.app.doc.project.graph.nodes.get(&node) {
        Some(n) => match n.params.get("file") {
            Some(ParamValue::FilePath(f)) if !f.trim().is_empty() => f.trim().to_string(),
            _ => return false,
        },
        None => return false,
    };
    let readable = probe_file(Path::new(&file)).is_ok();
    let failed = cx
        .app
        .bridge
        .node_status(node)
        .is_some_and(|s| matches!(s.state, NodeState::Error(_)));
    readable || !failed
}

/// The toast after a replace that dropped wires of the Import node's Mask or Color.
fn dropped_note(dropped: &[Edge]) -> Option<String> {
    if dropped.is_empty() {
        return None;
    }
    let mut ports: Vec<&str> = dropped
        .iter()
        .map(|e| match e.from.port.as_str() {
            "mask" => "Mask",
            "color" => "Color",
            other => other,
        })
        .collect();
    ports.sort_unstable();
    ports.dedup();
    let wires = if dropped.len() == 1 { "wire" } else { "wires" };
    Some(format!(
        "{} {wires} from the Import node's {} were removed: the generated heightmap has no such output.",
        dropped.len(),
        ports.join(" and ")
    ))
}

/// Start a thumbnail job when the settings changed, and take a finished one.
fn update_thumb(ctx: &egui::Context, cx: &mut AppCtx<'_>, state: &mut SheetState) {
    let s = state.settings.clamped();
    let thumb = &mut state.thumb;
    if thumb.of != Some(s) {
        thumb.of = Some(s);
        thumb.failed = false;
        // dropping the old job cancels it
        thumb.job = start_picture(cx, &s, THUMB_PX, None);
        thumb.failed = thumb.job.is_none();
    }
    let Some(result) = thumb.job.as_ref().and_then(HeightJob::poll) else {
        return;
    };
    thumb.job = None;
    match result {
        Ok(image) => {
            thumb.texture = Some(ctx.load_texture("generate-thumb", image, TextureOptions::LINEAR));
        }
        Err(_) => thumb.failed = true,
    }
}

/// The relief picture of `s` at `px` pixels across on a worker thread, cut to the shape of
/// `cut` (width over height) when given.
fn start_picture(
    cx: &mut AppCtx<'_>,
    s: &GenSettings,
    px: u32,
    cut: Option<egui::Vec2>,
) -> Option<HeightJob<ColorImage>> {
    let reg = cx.app.registry().clone();
    let (project, target) = preview_graph(s, &reg).ok()?;
    let doc = Document::from_project(project, None);
    let opts = cx.app.bridge.opts(&doc);
    let engine = cx.app.bridge.engine().clone();
    let world = &doc.project.world;
    let (range, sea_level) = (world.height_range, world.sea_level);
    let snap: GraphSnapshot = doc.snapshot();
    terrane_app_core::generate::evaluate_height(&engine, snap, target, px, opts, move |f| {
        let rgb = shaded_thumbnail_rgb(f, range, sea_level);
        let image = ColorImage::from_rgb([f.w() as usize, f.h() as usize], &rgb);
        Ok(match cut {
            Some(shape) => cut_to_shape(&image, shape.x / shape.y),
            None => image,
        })
    })
    .ok()
}

/// The middle of `image` with `aspect` (width over height), as large as fits.
fn cut_to_shape(image: &ColorImage, aspect: f32) -> ColorImage {
    let [w, h] = image.resolution();
    let (cw, ch) = if (w as f32) / (h as f32) > aspect {
        (((h as f32) * aspect).round() as usize, h)
    } else {
        (w, ((w as f32) / aspect).round() as usize)
    };
    let (cw, ch) = (cw.clamp(1, w), ch.clamp(1, h));
    image.region_by_pixels([(w - cw) / 2, (h - ch) / 2], [cw, ch])
}

/// True while the Equirectangular note shows: the world is not twice as wide as it is deep.
fn aspect_note(s: &GenSettings) -> bool {
    s.kind == GenKind::Equirectangular
        && s.kind
            .preferred_aspect()
            .is_some_and(|a| (s.size_m[0] / s.size_m[1] - a).abs() > ASPECT_TOLERANCE)
}

/// Make the world `aspect` times as wide as it is deep, keeping the width (or widening it to
/// the smallest world that has that shape).
fn apply_aspect(s: &mut GenSettings, aspect: f64) {
    let smallest = WORLD_EDGE_RANGE_M.0;
    if s.size_m[0] / aspect < smallest {
        s.size_m[0] = smallest * aspect;
    }
    s.size_m[1] = s.size_m[0] / aspect;
}

/// The answer of the sheet this pass.
enum SheetAnswer {
    Waiting,
    Cancel,
    Generate,
}

/// For each kind of [`GenKind::ALL`], true when all its nodes are installed.
fn installed_kinds(cx: &AppCtx<'_>) -> [bool; GenKind::ALL.len()] {
    let reg = cx.app.registry();
    GenKind::ALL.map(|k| k.available(reg))
}

fn generate_sheet(
    ctx: &egui::Context,
    state: &mut SheetState,
    tiles: &KindTiles,
    installed: [bool; GenKind::ALL.len()],
) -> SheetAnswer {
    let r = Sheet::new("generate-heightmap", TITLE)
        .width(560.0)
        .message(INTRO)
        .focus_default()
        .button("Cancel", SheetButtonRole::Cancel)
        .button(GENERATE_BUTTON, SheetButtonRole::Default)
        .show(ctx, |ui| sheet_body(ui, state, tiles, installed));
    if r.cancelled {
        SheetAnswer::Cancel
    } else if r.pressed == Some(1) {
        SheetAnswer::Generate
    } else {
        SheetAnswer::Waiting
    }
}

fn sheet_body(
    ui: &mut Ui,
    state: &mut SheetState,
    tiles: &KindTiles,
    installed: [bool; GenKind::ALL.len()],
) {
    let t = tokens(ui.ctx());
    let s = &mut state.settings;
    ui.label(TextRole::Label.rich(KIND_LABEL).color(t.text_secondary));
    if let Some(kind) = kind_grid(ui, s.kind, tiles, installed)
        && kind != s.kind
    {
        s.kind = kind;
        if let Some(aspect) = kind.preferred_aspect() {
            apply_aspect(s, aspect);
        }
    }
    ui.add(
        egui::Label::new(
            TextRole::Caption
                .rich(s.kind.description())
                .color(t.text_secondary),
        )
        .wrap(),
    );
    ui.horizontal_top(|ui| {
        thumbnail(ui, &state.thumb);
        ui.add_space(12.0);
        ui.vertical(|ui| fields(ui, &mut state.settings));
    });
    if aspect_note(&state.settings) {
        note(ui, ASPECT_NOTE);
    }
}

/// The grid of kind tiles in [`GenKind::ALL`] order; the kind picked this frame, if any. A
/// kind whose nodes are not all installed shows greyed and cannot be picked.
fn kind_grid(
    ui: &mut Ui,
    current: GenKind,
    tiles: &KindTiles,
    installed: [bool; GenKind::ALL.len()],
) -> Option<GenKind> {
    let mut picked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(TILE_GAP, TILE_GAP);
        for (r, row) in GenKind::ALL.chunks(TILE_COLUMNS).enumerate() {
            ui.horizontal_top(|ui| {
                for (c, kind) in row.iter().enumerate() {
                    let enabled = installed[r * TILE_COLUMNS + c];
                    let tile = Thumbnail::new(tiles.texture(*kind), kind.label())
                        .size(TILE_SIZE)
                        .selected(*kind == current);
                    let response = ui.add_enabled(enabled, tile);
                    if response.on_hover_text(kind.description()).clicked() {
                        picked = Some(*kind);
                    }
                }
            });
        }
    });
    picked
}

/// A caption in the secondary text colour after the warning icon (not a blocking alert).
fn note(ui: &mut Ui, text: &str) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        let (rect, _) =
            ui.allocate_exact_size(egui::Vec2::splat(metrics::ICON), egui::Sense::hover());
        icons::paint(
            ui,
            rect,
            Icon::Warning,
            metrics::ICON,
            t.status_color(Status::Warning),
        );
        ui.add(egui::Label::new(TextRole::Caption.rich(text).color(t.text_secondary)).wrap())
            .hit(ui, text, HitRole::Label);
    });
}

fn thumbnail(ui: &mut Ui, thumb: &Thumb) {
    let t = tokens(ui.ctx());
    let size = egui::vec2(THUMB_SIZE, THUMB_SIZE);
    let (rect, r) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, t.field);
    match &thumb.texture {
        Some(tex) => {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            // the world's shape: a 2:1 map is not squeezed into the square
            let [w, h] = tex.resolution().map(|v| v.max(1) as f32);
            let fit = (rect.width() / w).min(rect.height() / h);
            let image = egui::Rect::from_center_size(rect.center(), egui::vec2(w, h) * fit);
            painter.image(tex.id(), image, uv, egui::Color32::WHITE);
        }
        None => {
            let text = if thumb.failed {
                PREVIEW_FAILED
            } else {
                PREVIEW_BUSY
            };
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                TextRole::Caption.font(),
                t.text_secondary,
            );
        }
    }
    let state = thumb.state();
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, PREVIEW_LABEL));
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response(PREVIEW_LABEL, HitRole::Label, &r).with_value(state),
    );
}

fn fields(ui: &mut Ui, s: &mut GenSettings) {
    let edge = WORLD_EDGE_RANGE_M.0..=WORLD_EDGE_RANGE_M.1;
    let metres = |ui: &mut Ui, label: &str, v: &mut f64, range, step| {
        ui.add(
            StepperField::new(label, v, range)
                .step(step)
                .suffix(METRES_SUFFIX)
                .width(96.0)
                .show_label(true),
        );
    };
    metres(ui, WIDTH_LABEL, &mut s.size_m[0], edge.clone(), EDGE_STEP_M);
    metres(ui, DEPTH_LABEL, &mut s.size_m[1], edge, EDGE_STEP_M);
    let high = HIGH_RANGE_M.0..=HIGH_RANGE_M.1;
    metres(ui, HIGH_LABEL, &mut s.high_m, high, HEIGHT_STEP_M);
    ui.horizontal(|ui| {
        let mut seed = s.seed as f64;
        let limit = (terrane_app_core::generate::SEED_LIMIT - 1) as f64;
        ui.add(
            StepperField::new(SEED_LABEL, &mut seed, 0.0..=limit)
                .width(96.0)
                .show_label(true),
        );
        s.seed = seed.round().max(0.0) as u64;
        if ui
            .add(Button::new(NEW_SEED).dense(true))
            .on_hover_text("Pick another seed for another terrain of the same kind.")
            .hit(ui, NEW_SEED, HitRole::Button)
            .clicked()
        {
            s.seed = next_seed(s.seed);
        }
    });
}
