//! Previews on node cards (HL19; own design, review idea L19).
//!
//! A node's card menu has **Card preview**: a check item that shows a small picture of the
//! node's output in the card, and below it the five [`PreviewMode`]s (Grey, Color ramp,
//! Hillshade, Histogram, Slope and elevation; [`render`] has the methods and papers). The modes
//! are a document setting ([`SETTING`], a JSON object from node id to mode id), so they save
//! with the document and undo like frames, and the preview does not run again for them.
//!
//! A card with a preview is [`crate::model::PREVIEW_H`] taller: the picture (156 x 92) sits under the
//! header, the ports below it ([`crate::model::Layout::preview_rect`]). The 128 px thumbnail fills the
//! picture: it is cut at the top and the bottom and never scaled up by more than 1.25. A tag at
//! the bottom right names the mode; a colour output shows its own colours and has no tag. The
//! picture is drawn only from the zoom where titles are drawn ([`crate::view::TEXT_MIN_ZOOM`]).
//! New nodes get a preview when they are added ([`terrane_app_core::new_node_previews`]).
//!
//! **Where the pictures come from.** [`CardPreviews::update`] runs on the UI thread every frame
//! and never evaluates: after an edit it cancels the running job at once, and when the preview
//! is idle (and no gesture runs) it starts one job on a background thread ([`THREAD_NAME`]).
//! The job asks the engine for each previewed output at [`PREVIEW_RES`] px (the first rung of
//! the preview ladder) on one low-priority evaluation thread. A node on the viewed path was just
//! computed at that rung, so its result comes from the engine cache; any other node gets a real
//! 256 px evaluation. The job skips a node whose shown picture is of the same
//! [`PreviewKey`] (what the node computes, the world, the mode), makes each thumbnail of at most
//! [`THUMB_PX`] px and sends it back; the UI thread only uploads the small texture.
//!
//! While a build runs no job runs: the build needs the memory. The shown pictures stay, and the
//! jobs start again when the build ends.
//!
//! **When there is no picture.** A failed node says why in place of its picture. The job keeps the
//! error as it is, and [`terrane_app_core::failure`] makes the text, the same as in the properties.
//! The text goes as soon as the node changes. After each new request of the main preview ("Try
//! again") what failed runs again.

pub mod render;

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Instant, SystemTime};

use egui::epaint::RectShape;
use egui::text::LayoutJob;
use egui::{
    Color32, Context, CornerRadius, FontId, Painter, Rect, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use serde_json::{Map, Value, json};
use terrane_app_core::edits::Edit;
use terrane_app_core::engine_bridge::{node_signature, output_of};
use terrane_app_core::failure::{self, CardRun};
use terrane_app_core::state::AppState;
use terrane_core::data::PortKind;
use terrane_core::eval::backend::JobSize;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::preview::{LADDER, ladder};
use terrane_core::eval::request::{CancelToken, DIRECT_MAX_PX, EvalError, EvalOpts};
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_ui_kit::fonts::{self, Weight};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::press::click_pending;
use terrane_ui_kit::tokens::{Tokens, metrics};

pub use render::{PreviewMode, THUMB_PX, Thumbnail};

use crate::canvas::PANE;

/// The document setting holding the modes.
pub const SETTING: &str = "graph.card_previews";
/// The card menu's check item (docs/names.md, HL19 row).
pub const MENU_ITEM: &str = "Card preview";
/// HitRegistry label of a drawn preview (value: the summary, or the state).
pub const HIT_LABEL: &str = "Node preview";
/// Resolution the previews are evaluated at: the first rung of the preview ladder, so nodes on
/// the viewed path come from the cache.
pub const PREVIEW_RES: u32 = LADDER[0];
/// The largest scale of a thumbnail in the picture (the crop fills the width).
pub const MAX_UPSCALE: f32 = 1.25;
/// Inset of the mode tag from the picture's corner, canvas units.
const TAG_INSET: f32 = 4.0;
/// Opacity of the black plate under the mode tag (white text on it stays readable over a white
/// picture: 5.74:1).
const TAG_PLATE_ALPHA: u8 = 153;
/// Name of the background thread of a preview job (threads.md: every thread is `terrane-`).
pub const THREAD_NAME: &str = "terrane-card-preview";
/// Evaluation threads of a preview job: one, so the job never competes with the viewed preview
/// for more than a core.
const JOB_THREADS: u32 = 1;
/// Width of the hypsometric curve, screen points at 100 % zoom.
const CURVE_WIDTH: f32 = 1.5;
/// Margin of a plot inside its well, canvas units (keeps the curve off the rounded corners).
const PLOT_INSET: f32 = 4.0;
/// The text shown while a card waits for its picture.
const WAITING_TEXT: &str = "Updating\u{2026}";

/// The preview mode of each node (the document setting [`SETTING`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PreviewModes(BTreeMap<NodeId, PreviewMode>);

impl PreviewModes {
    /// The modes of a document; damaged entries and nodes that no longer exist are left out.
    pub fn load(p: &Project) -> Self {
        let Some(Value::Object(map)) = p.settings.get(SETTING) else {
            return Self::default();
        };
        let modes = map
            .iter()
            .filter_map(|(id, mode)| {
                let id = NodeId(id.parse().ok()?);
                let mode = PreviewMode::from_id(mode.as_str()?)?;
                p.graph.nodes.contains_key(&id).then_some((id, mode))
            })
            .collect();
        Self(modes)
    }

    /// The mode of node `id`, `None` when its card has no preview.
    pub fn get(&self, id: NodeId) -> Option<PreviewMode> {
        self.0.get(&id).copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Nodes with a preview and their modes, by id.
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, PreviewMode)> + '_ {
        self.0.iter().map(|(id, m)| (*id, *m))
    }

    /// The modes with `mode` set on `ids` (`None` removes their previews).
    pub fn with(&self, ids: &[NodeId], mode: Option<PreviewMode>) -> Self {
        let mut out = self.clone();
        for id in ids {
            match mode {
                Some(m) => out.0.insert(*id, m),
                None => out.0.remove(id),
            };
        }
        out
    }

    /// The edit that stores these modes (no previews removes the setting).
    pub fn store(&self) -> Edit {
        let map: Map<String, Value> = self
            .iter()
            .map(|(id, m)| (id.0.to_string(), json!(m.id())))
            .collect();
        Edit::SetSetting {
            key: SETTING.to_string(),
            value: (!map.is_empty()).then_some(Value::Object(map)),
        }
    }
}

/// The mode a card preview starts in: Hillshade for a height output, Grey for anything else
/// (new nodes start in the same mode: [`terrane_app_core::new_node_previews::start_mode`]).
pub fn default_mode(g: &GraphDoc, reg: &Registry, id: NodeId) -> PreviewMode {
    let kind = g
        .nodes
        .get(&id)
        .and_then(|n| reg.spec(&n.type_id))
        .and_then(|spec| {
            let port = output_of(g, reg, id)?;
            spec.outputs.iter().find(|o| o.id == port).map(|o| o.kind)
        });
    if kind == Some(PortKind::Height) {
        PreviewMode::Hillshade
    } else {
        PreviewMode::Grey
    }
}

/// What a picture was made from: a hash of what the node computes and of the world, and the
/// mode. Equal keys give the same picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewKey {
    pub signature: u64,
    pub mode: PreviewMode,
}

/// A picture on the GPU with what the card draws around it.
pub struct Picture {
    pub texture: TextureHandle,
    pub plot: bool,
    /// The colours of a colour output (no mode tag).
    pub colour: bool,
    pub curve: Vec<[f32; 2]>,
    pub summary: String,
}

/// The shown preview of a node: a picture or the reason there is none.
pub struct Shown {
    pub key: PreviewKey,
    pub picture: Result<Picture, NoPicture>,
}

/// Why a card has no picture.
#[derive(Clone, Debug)]
pub enum NoPicture {
    /// The node or a node before it failed. The text comes from [`terrane_app_core::failure`].
    Failed { error: EvalError, run: CardRun },
    /// The node has a result that has no picture.
    Text(String),
}

/// One finished node of a job.
struct Finished {
    node: NodeId,
    key: PreviewKey,
    /// The thumbnail and whether it shows the colours of a colour output.
    result: Result<(Thumbnail, bool), JobError>,
}

/// Why a job has no thumbnail.
enum JobError {
    Eval(EvalError),
    Render(String),
}

/// One output a job previews.
#[derive(Clone, Debug)]
struct Item {
    port: PortRef,
    mode: PreviewMode,
    /// The key of the picture on show: the job skips the node when it is still the same.
    shown: Option<PreviewKey>,
}

/// A running job.
struct Job {
    cancel: CancelToken,
    results: Receiver<Finished>,
}

/// The card previews of the graph panel: the modes, the shown pictures and at most one job.
#[derive(Default)]
pub struct CardPreviews {
    modes: PreviewModes,
    /// The document of all below, counted by [`AppState::document_generation`].
    document: u64,
    /// Document revision the modes were read at.
    modes_revision: Option<u64>,
    /// Document revision the failures were compared with.
    failures_revision: Option<u64>,
    shown: BTreeMap<NodeId, Shown>,
    job: Option<Job>,
    /// Document revision of the last job started.
    job_revision: Option<u64>,
    /// The newest request of the main preview when that job started: a later one can be "Try
    /// again" after the user repaired a file, which does not change the document.
    job_generation: u64,
}

impl CardPreviews {
    /// The modes of the current document.
    pub fn modes(&self) -> &PreviewModes {
        &self.modes
    }

    /// The shown preview of node `id`.
    pub fn shown(&self, id: NodeId) -> Option<&Shown> {
        self.shown.get(&id)
    }

    /// Read the modes of the document now. An opened document can have the revision of the
    /// document before it, and then [`Self::update`] reads them only after the first edit.
    pub(crate) fn read_modes(&mut self, app: &AppState) {
        self.modes = PreviewModes::load(&app.doc.project);
        self.modes_revision = Some(app.doc.revision());
    }

    /// Whether a job is running.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Once per frame on the UI thread: read the modes after an edit, take finished pictures,
    /// cancel the job after an edit, and start a job when the preview is idle and no gesture
    /// runs (`gesture`). Never evaluates and never waits.
    pub fn update(&mut self, ctx: &Context, app: &mut AppState, gesture: bool) {
        let revision = app.doc.revision();
        if self.document != app.document_generation() {
            // another document can have the same revision and the same node numbers
            self.cancel();
            *self = Self {
                document: app.document_generation(),
                ..Self::default()
            };
        }
        if self.modes_revision != Some(revision) {
            self.read_modes(app);
        }
        let mut changed = self.collect(ctx, app);
        let modes = &self.modes;
        self.shown.retain(|id, _| modes.get(*id).is_some());
        if self.failures_revision != Some(revision) {
            self.failures_revision = Some(revision);
            self.drop_repaired(app);
            changed = true;
        }
        if changed {
            self.publish_failures(app);
        }
        if self.modes.is_empty() {
            self.cancel();
            self.job_revision = None;
            return;
        }
        // The start of a build has stopped the job.
        if app.bridge.build_running() {
            return;
        }
        let generation = app.bridge.generation_issued();
        let again = self.job_generation != generation && self.failures().next().is_some();
        if self.job_revision == Some(revision) && !again {
            return;
        }
        self.cancel();
        if !gesture && app.bridge.is_idle() && !app.bridge.preview_waits() {
            self.start(ctx, app);
            self.job_revision = Some(revision);
            self.job_generation = generation;
        }
    }

    /// The nodes whose picture failed.
    fn failures(&self) -> impl Iterator<Item = (NodeId, &EvalError, CardRun)> {
        self.shown.iter().filter_map(|(id, s)| match &s.picture {
            Err(NoPicture::Failed { error, run }) => Some((*id, error, *run)),
            _ => None,
        })
    }

    /// Forget a failure of a node that changed since, or of which a node before it changed: it is
    /// not true any more, and the new picture can take a while.
    fn drop_repaired(&mut self, app: &AppState) {
        let p = &app.doc.project;
        if self.failures().next().is_none() {
            return;
        }
        let world = world_hash(&p.world);
        self.shown.retain(|id, s| {
            !matches!(s.picture, Err(NoPicture::Failed { .. }))
                || s.key.signature == combine(node_signature(&p.graph, *id), world)
        });
    }

    /// Give the failures to the app, which explains them ([`AppState::failure_of`]).
    fn publish_failures(&self, app: &mut AppState) {
        let mut out = BTreeMap::new();
        let g = &app.doc.project.graph;
        for (id, error, run) in self.failures() {
            failure::add_card_failure(&mut out, g, app.registry(), id, error, run);
        }
        app.ui.card_failures = out;
    }

    /// The script probe: `{id: {mode, ready, summary}}` and whether a job runs.
    pub fn probe(&self, app: &AppState) -> Value {
        let nodes: Map<String, Value> = self
            .modes
            .iter()
            .map(|(id, mode)| {
                let shown = self.shown.get(&id).filter(|s| s.key.mode == mode);
                let summary = shown.map(|s| match &s.picture {
                    Ok(p) => p.summary.clone(),
                    Err(e) => no_picture_text(app, id, e),
                });
                let ready = shown.is_some_and(|s| s.picture.is_ok());
                let v = json!({"mode": mode.label(), "ready": ready, "summary": summary});
                (id.0.to_string(), v)
            })
            .collect();
        json!({"nodes": nodes, "busy": self.busy()})
    }

    /// Cancel the running job (its thread ends at its next cancel check).
    fn cancel(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.cancel();
        }
    }

    /// Take every finished picture of the running job and upload it; true when one came.
    fn collect(&mut self, ctx: &Context, app: &AppState) -> bool {
        let Some(job) = &self.job else { return false };
        if click_pending(ctx) {
            return false;
        }
        let mut any = false;
        loop {
            match job.results.try_recv() {
                Ok(done) => {
                    any = true;
                    let status = app.bridge.node_status(done.node);
                    let run = CardRun {
                        res: PREVIEW_RES,
                        backend: status.map(|s| s.backend).unwrap_or_default(),
                        at: SystemTime::now(),
                        since: Instant::now(),
                    };
                    let picture = match done.result {
                        Ok((t, c)) => Ok(upload(ctx, done.node, t, c)),
                        Err(JobError::Eval(error)) => Err(NoPicture::Failed { error, run }),
                        Err(JobError::Render(text)) => Err(NoPicture::Text(text)),
                    };
                    let shown = Shown {
                        key: done.key,
                        picture,
                    };
                    self.shown.insert(done.node, shown);
                }
                Err(TryRecvError::Empty) => return any,
                Err(TryRecvError::Disconnected) => {
                    // A build stopped it: the same job starts again later.
                    if job.cancel.is_cancelled() {
                        self.job_revision = None;
                    }
                    self.job = None;
                    return any;
                }
            }
        }
    }

    /// Start a job for every previewed node on a background thread.
    fn start(&mut self, ctx: &Context, app: &mut AppState) {
        let items = self.items(app);
        if items.is_empty() {
            return;
        }
        let cancel = CancelToken::new();
        let work = JobWork {
            engine: app.bridge.engine().clone(),
            snapshot: app.doc.snapshot(),
            region: preview_region(&app.doc.project.world, PREVIEW_RES),
            opts: job_opts(app.bridge.opts(&app.doc), app.prefs.preview.res_cap),
            items,
            _held: app.bridge.lease_work(&cancel),
        };
        let (tx, rx) = channel();
        let token = cancel.clone();
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(move || work.run(&token, &tx, &repaint));
        if spawned.is_ok() {
            self.job = Some(Job {
                cancel,
                results: rx,
            });
        }
    }

    /// The outputs to preview: nodes on the viewed path first (cache hits), then the others,
    /// each group in dependency order so an upstream picture is ready first.
    fn items(&self, app: &AppState) -> Vec<Item> {
        let g = &app.doc.project.graph;
        let reg = app.registry();
        let on_path: BTreeSet<NodeId> = app
            .bridge
            .last_target()
            .filter(|t| g.nodes.contains_key(&t.node))
            .map(|t| {
                let mut up = g.upstream(t.node);
                up.insert(t.node);
                up
            })
            .unwrap_or_default();
        let order = g
            .topo_order()
            .unwrap_or_else(|_| g.nodes.keys().copied().collect());
        let (mut first, mut rest): (Vec<NodeId>, Vec<NodeId>) = order
            .into_iter()
            .filter(|id| self.modes.get(*id).is_some())
            .partition(|id| on_path.contains(id));
        first.append(&mut rest);
        first
            .into_iter()
            .filter_map(|id| {
                Some(Item {
                    port: PortRef::new(id, output_of(g, reg, id)?),
                    mode: self.modes.get(id)?,
                    // what failed runs again: its file can be there now
                    shown: self
                        .shown
                        .get(&id)
                        .filter(|s| !matches!(s.picture, Err(NoPicture::Failed { .. })))
                        .map(|s| s.key),
                })
            })
            .collect()
    }
}

/// Everything a job needs, moved to its thread.
struct JobWork {
    engine: Arc<Engine>,
    snapshot: GraphSnapshot,
    region: Region,
    opts: EvalOpts,
    items: Vec<Item>,
    /// A build waits for this, so it is the last one that drops.
    _held: Arc<()>,
}

impl JobWork {
    /// Evaluate and draw each item; stops at a cancel, sends each picture as it is ready.
    fn run(self, token: &CancelToken, tx: &Sender<Finished>, repaint: &Context) {
        let world = world_hash(&self.opts.world);
        for item in &self.items {
            if token.is_cancelled() {
                return;
            }
            let key = PreviewKey {
                signature: combine(node_signature(self.snapshot.doc(), item.port.node), world),
                mode: item.mode,
            };
            if item.shown == Some(key) {
                continue;
            }
            let result = match self.engine.evaluate(
                &self.snapshot,
                &item.port,
                self.region,
                &self.opts,
                token,
            ) {
                Ok(data) => {
                    let colour = render::is_colour(&data);
                    let drawn = render::render(&data, item.mode);
                    drawn.map(|t| (t, colour)).map_err(JobError::Render)
                }
                Err(e) if e.is_cancelled() => return,
                Err(e) => Err(JobError::Eval(e)),
            };
            let node = item.port.node;
            if tx.send(Finished { node, key, result }).is_err() {
                return;
            }
            repaint.request_repaint();
        }
    }
}

/// The region of a preview of `res` pixels. A very long world has fewer pixels, as in the main
/// preview, because its depth would need the memory of a very large image.
fn preview_region(world: &WorldInfo, res: u32) -> Region {
    world.preview_region(world.preview_res(res))
}

/// The preview's options for a job: one low-priority thread, and the largest job of the
/// preview's ladder, as the preview session sets it (`eval::preview`), so the backend choice
/// and therefore the cache keys are those of the preview's 256 px rung.
fn job_opts(mut opts: EvalOpts, res_cap: u32) -> EvalOpts {
    let top = ladder(res_cap, false)
        .into_iter()
        .filter(|r| *r <= DIRECT_MAX_PX)
        .max();
    if opts.largest_job.is_none()
        && let Some(top) = top
    {
        let r = preview_region(&opts.world, top);
        opts.largest_job = Some(JobSize::new(r.w, r.h));
    }
    opts.threads = Some(JOB_THREADS);
    opts
}

/// A hash of the world settings (size, heights, sea level, seed) a result depends on.
fn world_hash(world: &WorldInfo) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(world)
        .unwrap_or_default()
        .hash(&mut h);
    h.finish()
}

fn combine(a: u64, b: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (a, b).hash(&mut h);
    h.finish()
}

/// Upload a thumbnail as the texture of node `id`'s card.
fn upload(ctx: &Context, id: NodeId, t: Thumbnail, colour: bool) -> Picture {
    let texture = ctx.load_texture(
        format!("terrane-card-preview-{}", id.0),
        t.image,
        TextureOptions::LINEAR,
    );
    Picture {
        texture,
        plot: t.plot,
        colour,
        curve: t.curve,
        summary: t.summary,
    }
}

/// The text in place of a picture. A failure that is not true any more has none: the new picture
/// is on its way.
fn no_picture_text(app: &AppState, id: NodeId, e: &NoPicture) -> String {
    match e {
        NoPicture::Failed { .. } => app
            .failure_of(id)
            .map_or_else(|| WAITING_TEXT.to_string(), |e| e.why),
        NoPicture::Text(t) => t.clone(),
    }
}

/// Draw the preview of node `id` in the picture `area` (screen) of its card at zoom `z`, and
/// register it in the HitRegistry. `shown` is the node's shown preview (`None` while it waits).
#[allow(clippy::too_many_arguments)]
pub fn paint(
    ui: &Ui,
    painter: &Painter,
    tokens: &Tokens,
    app: &AppState,
    area: Rect,
    z: f32,
    id: NodeId,
    shown: Option<&Shown>,
) {
    let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
    painter.rect_filled(area, radius, tokens.field);
    let value = match shown.map(|s| (&s.picture, s.key.mode)) {
        Some((Ok(p), mode)) => {
            paint_picture(painter, tokens, area, z, p);
            if !p.colour {
                paint_tag(painter, area, z, mode.label());
            }
            p.summary.clone()
        }
        Some((Err(e), _)) => {
            let reason = no_picture_text(app, id, e);
            paint_caption(painter, tokens, area, z, &reason);
            reason
        }
        None => {
            paint_caption(painter, tokens, area, z, WAITING_TEXT);
            WAITING_TEXT.to_string()
        }
    };
    painter.rect_stroke(
        area,
        radius,
        Stroke::new(metrics::BORDER, tokens.control_border),
        StrokeKind::Inside,
    );
    let visible = area.intersect(painter.clip_rect());
    if visible.is_positive() {
        HitRegistry::register(
            ui.ctx(),
            HitEntry::new(HIT_LABEL, HitRole::Label, visible)
                .with_node(id.0)
                .with_value(value)
                .with_pane(PANE),
        );
    }
}

/// The part of a `w` x `h` texture that fills `frame`: the texture is scaled to the width of the
/// frame (at most [`MAX_UPSCALE`] times the texture's own size at zoom `z`) and cut at the top
/// and bottom. Returns the screen rect and the texture's uv rect.
pub fn cover(frame: Rect, [w, h]: [usize; 2], z: f32) -> (Rect, Rect) {
    let (w, h) = (w.max(1) as f32, h.max(1) as f32);
    let fill = (frame.width() / w).max(frame.height() / h);
    let scale = fill.min(MAX_UPSCALE * z);
    let size = vec2(w, h) * scale;
    let shown = vec2(size.x.min(frame.width()), size.y.min(frame.height()));
    let rect = Rect::from_center_size(frame.center(), shown);
    let cut = vec2(shown.x / size.x, shown.y / size.y);
    let uv = Rect::from_center_size(pos2(0.5, 0.5), cut);
    (rect, uv)
}

/// The picture filling `area` (cut to fit, [`cover`]); a plot is fitted whole into the inset
/// area, tinted, and gets its curve.
fn paint_picture(painter: &Painter, tokens: &Tokens, area: Rect, z: f32, p: &Picture) {
    let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
    if !p.plot {
        let (rect, uv) = cover(area, p.texture.resolution(), z);
        painter
            .add(RectShape::filled(rect, radius, Color32::WHITE).with_texture(p.texture.id(), uv));
        return;
    }
    let tint = if p.curve.is_empty() {
        tokens.accent
    } else {
        tokens.text
    };
    let frame = area.shrink(PLOT_INSET * z);
    let [w, h] = p.texture.resolution();
    let scale = (frame.width() / w.max(1) as f32).min(frame.height() / h.max(1) as f32);
    let rect = Rect::from_center_size(frame.center(), vec2(w as f32, h as f32) * scale);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.add(RectShape::filled(rect, radius, tint).with_texture(p.texture.id(), uv));
    if p.curve.len() > 1 {
        let to_screen = |[x, y]: &[f32; 2]| {
            pos2(
                rect.left() + x * rect.width(),
                rect.bottom() - y * rect.height(),
            )
        };
        let points = p.curve.iter().map(to_screen).collect();
        painter.add(Shape::line(
            points,
            Stroke::new(CURVE_WIDTH * z, tokens.accent),
        ));
    }
}

/// The mode tag at the bottom right of a picture: white text on a black plate at 60 %.
fn paint_tag(painter: &Painter, area: Rect, z: f32, text: &str) {
    let font = FontId::new(9.0 * z, fonts::family(Weight::SemiBold));
    let galley = painter.layout_no_wrap(text.to_string(), font, Color32::WHITE);
    let pad = vec2(4.0, 1.5) * z;
    let size = galley.size() + pad * 2.0;
    let plate = Rect::from_min_size(
        area.right_bottom() - vec2(TAG_INSET, TAG_INSET) * z - size,
        size,
    );
    painter.rect_filled(
        plate,
        CornerRadius::same(3),
        Color32::from_black_alpha(TAG_PLATE_ALPHA),
    );
    painter.galley(plate.min + pad, galley, Color32::WHITE);
}

/// A short caption in the middle of an empty preview ("Updating...", or why there is none). A
/// text that is too long for the picture ends in an ellipsis: the tooltip has all of it.
fn paint_caption(painter: &Painter, tokens: &Tokens, area: Rect, z: f32, text: &str) {
    let font = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular));
    let room = area.shrink(metrics::RADIUS_SURFACE as f32 * z);
    let row = painter.ctx().fonts_mut(|f| f.row_height(&font)).max(1.0);
    let mut job = LayoutJob::simple(
        text.to_string(),
        font,
        tokens.text_secondary,
        room.width().max(1.0),
    );
    job.wrap.max_rows = ((room.height() / row) as usize).max(1);
    let galley = painter.layout_job(job);
    let at = area.center() - galley.size() * 0.5;
    painter.galley(at, galley, tokens.text_secondary);
}

#[cfg(test)]
mod tests;
