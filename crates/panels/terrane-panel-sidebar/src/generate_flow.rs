//! Panel `generate`: "Generate heightmap" for a user who has no height image (M4 guide, user
//! request "if heightmap not imported, have a button to generate one"). The Welcome sheet, the
//! Import heightmap file browser, File > Generate heightmap... and the inspector of an Import
//! node without a file open its sheet:
//!
//! ```text
//! +- Generate heightmap ---------------------------------------------+
//! | Make a terrain without a height image.                           |
//! | Kind [ Hills | Mountains | Ridged range | Dunes | Island ]       |
//! | Rolling hills over all of the world.                             |
//! | +-----------+  Width  [-] 8192 [+] m                             |
//! | | thumbnail |  Depth  [-] 8192 [+] m                             |
//! | |  (relief) |  Height [-]  800 [+] m                             |
//! | +-----------+  Seed   [-]    1 [+]  [New seed]                   |
//! |                                          [Cancel]  [Generate]    |
//! +------------------------------------------------------------------+
//! ```
//!
//! Generate makes a new document with the chain ([`starter`]), or puts the chain in the place
//! of an Import node without a file ([`replace_plan`], one undo step). The view then shows the
//! height Output in coloured 3D, framed, with the chain's last node selected. The thumbnail is
//! the chain's height at [`THUMB_PX`] pixels, evaluated on a worker thread with relief shading.
//!
//! "Save as heightmap..." (`file.save_heightmap`, from the inspector) writes the generated
//! height as a 16-bit PNG ([`save_heightmap`]) that File > Import heightmap reads back.
//!
//! Scripts read `/panels/generate`: `sheet`, `target` (`new` or the Import node id), `kind`,
//! `seed`, `size`, `high`, `thumb` (`none`, `busy`, `ready`, `failed`), `discarding`,
//! `saving`, `last` (`outcome`: new, replaced, cancelled or failed; `kind`, `seed`, `nodes`,
//! `message`) and `saved` (`path`, `size_px`, `range`).

use std::path::PathBuf;

use egui::{ColorImage, TextureHandle, TextureOptions, Ui};
use serde_json::{Value, json};
use terrane_app_core::action::{Action, GenerateArgs, ViewLayer};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::dispatch::Forwarded;
use terrane_app_core::file_browser::{FileBrowser, FileFilter};
use terrane_app_core::generate::{
    FIRST_SEED, GENERATE_PANEL, GenKind, GenSettings, GenTarget, GenerateRequest, Generated,
    HIGH_RANGE_M, HeightJob, Saved, WORLD_EDGE_RANGE_M, generated, next_seed, preview_graph,
    replace_plan, save_heightmap, save_name, save_target, shaded_thumbnail, starter,
};
use terrane_app_core::menus::checked;
use terrane_app_core::panel::{AppCtx, Panel, PanelId, Slot};
use terrane_app_core::state::document::Document;
use terrane_core::graph::{GraphSnapshot, NodeId};
use terrane_ui_kit::fonts::TextRole;
use terrane_ui_kit::hit::{HitEntry, HitExt, HitRegistry, HitRole};
use terrane_ui_kit::theme::controls::Button;
use terrane_ui_kit::theme::tokens;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::segmented::Segmented;
use terrane_ui_kit::widgets::sheet::{Sheet, SheetButtonRole};
use terrane_ui_kit::widgets::stepper_field::StepperField;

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
/// The field labels (the world fields reuse the approved Width and Depth).
pub const WIDTH_LABEL: &str = "Width";
pub const DEPTH_LABEL: &str = "Depth";
pub const HEIGHT_LABEL: &str = "Height";
pub const SEED_LABEL: &str = "Seed";
/// Title and confirm button of the save browser.
pub const SAVE_TITLE: &str = "Save as heightmap";
pub const SAVE_CONFIRM: &str = "Save";
/// Tag of the save browser.
pub const SAVE_TAG: &str = "generate-save";
/// Pixels per edge of the sheet's thumbnail.
pub const THUMB_PX: u32 = 96;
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
            GenTarget::NewDocument => GenSettings {
                kind: args.kind,
                ..GenSettings::default()
            },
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
                    show_result(cx, &ids.chain, Some(ids.height_out), true);
                    ("new", ids.chain)
                })
            }
            GenTarget::ReplaceImport(import) => replace_plan(&cx.app.doc.project, &reg, import, &s)
                .map(|plan| {
                    cx.app.queue(Action::Apply(plan.tx));
                    show_result(cx, &plan.chain, None, false);
                    ("replaced", plan.chain)
                }),
        };
        self.last = Some(match result {
            Ok((outcome, nodes)) => Last {
                outcome,
                kind: s.kind,
                seed: s.seed,
                nodes,
                message: None,
            },
            Err(e) => {
                cx.app.toast(Status::Error, format!("Cannot generate: {e}"));
                Last {
                    outcome: "failed",
                    kind: s.kind,
                    seed: s.seed,
                    nodes: Vec::new(),
                    message: Some(e),
                }
            }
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
        let Some(record) = generated(&cx.app.doc.project) else {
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
        let Some(target) = generated(&cx.app.doc.project)
            .and_then(|record: Generated| save_target(&cx.app.doc.project.graph, &reg, &record))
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
        match generate_sheet(ctx, &mut state) {
            SheetAnswer::Waiting => self.sheet = Some(state),
            SheetAnswer::Cancel => self.cancelled(state.settings),
            SheetAnswer::Generate => {
                self.generate(cx, state.target, state.settings.clamped(), false)
            }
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
        self.inbox(cx);
        if cx.take_alternative(IMPORT_DIALOG_TAG) {
            self.open_sheet(cx, GenTarget::NewDocument);
        }
        self.save_dialog_result(cx);
        self.poll_save(cx);
        self.sheets(ctx, cx);
        let thumb_busy = self.sheet.as_ref().is_some_and(|s| s.thumb.job.is_some());
        if thumb_busy || self.save_job.is_some() {
            ctx.request_repaint();
        }
        self.probe(cx);
    }
}

/// After a generation: select the chain's last node (its inspector offers a new seed, Refine
/// and Save as heightmap), view the height Output (a new document) with the Shape and Color
/// layers on, and frame the view. Public actions only.
fn show_result(cx: &mut AppCtx<'_>, chain: &[NodeId], viewed: Option<NodeId>, fresh: bool) {
    if let Some(end) = chain.last() {
        cx.app.queue(Action::Select(vec![*end]));
    }
    cx.app.queue(Action::InspectorTab("node"));
    if let Some(v) = viewed {
        cx.app.queue(Action::ViewNode(v));
    }
    if !fresh {
        for layer in [ViewLayer::Shape, ViewLayer::Color] {
            if checked(cx.app, layer.action_id()) == Some(false) {
                cx.app.queue(Action::ToggleLayer(layer));
            }
        }
    }
    cx.app.queue(Action::Frame);
}

/// Start a thumbnail job when the settings changed, and take a finished one.
fn update_thumb(ctx: &egui::Context, cx: &mut AppCtx<'_>, state: &mut SheetState) {
    let s = state.settings.clamped();
    let thumb = &mut state.thumb;
    if thumb.of != Some(s) {
        thumb.of = Some(s);
        thumb.failed = false;
        // dropping the old job cancels it
        thumb.job = start_thumb(cx, &s);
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

fn start_thumb(cx: &mut AppCtx<'_>, s: &GenSettings) -> Option<HeightJob<ColorImage>> {
    let reg = cx.app.registry().clone();
    let (project, target) = preview_graph(s, &reg).ok()?;
    let doc = Document::from_project(project, None);
    let opts = cx.app.bridge.opts(&doc);
    let engine = cx.app.bridge.engine().clone();
    let range = doc.project.world.height_range;
    let snap: GraphSnapshot = doc.snapshot();
    terrane_app_core::generate::evaluate_height(&engine, snap, target, THUMB_PX, opts, move |f| {
        let grey = shaded_thumbnail(f, range);
        Ok(ColorImage::from_gray(
            [f.w() as usize, f.h() as usize],
            &grey,
        ))
    })
    .ok()
}

/// The answer of the sheet this pass.
enum SheetAnswer {
    Waiting,
    Cancel,
    Generate,
}

fn generate_sheet(ctx: &egui::Context, state: &mut SheetState) -> SheetAnswer {
    let r = Sheet::new("generate-heightmap", TITLE)
        .width(560.0)
        .message(INTRO)
        .button("Cancel", SheetButtonRole::Cancel)
        .button(GENERATE_BUTTON, SheetButtonRole::Default)
        .show(ctx, |ui| sheet_body(ui, state));
    if r.cancelled {
        SheetAnswer::Cancel
    } else if r.pressed == Some(1) {
        SheetAnswer::Generate
    } else {
        SheetAnswer::Waiting
    }
}

fn sheet_body(ui: &mut Ui, state: &mut SheetState) {
    let t = tokens(ui.ctx());
    let s = &mut state.settings;
    let labels: Vec<&str> = GenKind::ALL.iter().map(|k| k.label()).collect();
    let mut index = GenKind::ALL.iter().position(|k| *k == s.kind).unwrap_or(0);
    ui.horizontal(|ui| {
        ui.label(TextRole::Label.rich(KIND_LABEL).color(t.text_secondary));
        ui.add(Segmented::new(KIND_LABEL, &mut index, &labels));
    });
    s.kind = GenKind::ALL[index];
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
            painter.image(tex.id(), rect, uv, egui::Color32::WHITE);
        }
        None => {
            let text = if thumb.failed {
                "No preview"
            } else {
                "Preview"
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
    r.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Image, true, "Preview of the heightmap")
    });
    HitRegistry::register(
        ui.ctx(),
        HitEntry::from_response("Preview of the heightmap", HitRole::Label, &r).with_value(state),
    );
}

fn fields(ui: &mut Ui, s: &mut GenSettings) {
    let edge = WORLD_EDGE_RANGE_M.0..=WORLD_EDGE_RANGE_M.1;
    let field = |ui: &mut Ui, label: &str, v: &mut f64, range, step| {
        ui.add(
            StepperField::new(label, v, range)
                .step(step)
                .width(80.0)
                .show_label(true),
        );
    };
    labelled_metres(ui, |ui| {
        field(ui, WIDTH_LABEL, &mut s.size_m[0], edge.clone(), EDGE_STEP_M)
    });
    labelled_metres(ui, |ui| {
        field(ui, DEPTH_LABEL, &mut s.size_m[1], edge.clone(), EDGE_STEP_M)
    });
    labelled_metres(ui, |ui| {
        field(
            ui,
            HEIGHT_LABEL,
            &mut s.high_m,
            HIGH_RANGE_M.0..=HIGH_RANGE_M.1,
            HEIGHT_STEP_M,
        )
    });
    ui.horizontal(|ui| {
        let mut seed = s.seed as f64;
        let limit = (terrane_app_core::generate::SEED_LIMIT - 1) as f64;
        ui.add(
            StepperField::new(SEED_LABEL, &mut seed, 0.0..=limit)
                .width(80.0)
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

/// A field row with the unit after it.
fn labelled_metres(ui: &mut Ui, field: impl FnOnce(&mut Ui)) {
    let t = tokens(ui.ctx());
    ui.horizontal(|ui| {
        field(ui);
        ui.label(TextRole::Caption.rich("m").color(t.text_secondary));
    });
}
