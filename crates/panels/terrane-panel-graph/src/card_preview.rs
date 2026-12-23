//! Previews on node cards (HL19; own design, review idea L19).
//!
//! A node's card menu has **Card preview**: a check item that shows a small picture of the
//! node's output in the card, and below it the five [`PreviewMode`]s (Grey, Color ramp,
//! Hillshade, Histogram, Slope and elevation; [`render`] has the methods and papers). The modes
//! are a document setting ([`SETTING`], a JSON object from node id to mode id), so they save
//! with the document and undo like frames, and the preview does not run again for them.
//!
//! A card with a preview is [`PREVIEW_SIDE`] + [`PREVIEW_GAP`] taller ([`PreviewModes::card_rect`]):
//! the picture sits between the port rows and the info line, so ports keep their places. It is
//! drawn only from the zoom where titles are drawn ([`crate::view::TEXT_MIN_ZOOM`]).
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

pub mod render;

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use egui::epaint::RectShape;
use egui::{
    Color32, Context, CornerRadius, FontId, Painter, Rect, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, pos2, vec2,
};
use serde_json::{Map, Value, json};
use terrane_app_core::edits::Edit;
use terrane_app_core::engine_bridge::{node_signature, output_of};
use terrane_app_core::state::AppState;
use terrane_core::data::PortKind;
use terrane_core::eval::backend::JobSize;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::preview::{LADDER, ladder};
use terrane_core::eval::request::{CancelToken, DIRECT_MAX_PX, EvalOpts};
use terrane_core::graph::{GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::fonts::{self, Weight};
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};
use terrane_ui_kit::tokens::{Tokens, metrics};

pub use render::{PreviewMode, THUMB_PX, Thumbnail};

use crate::canvas::PANE;
use crate::model;

/// The document setting holding the modes.
pub const SETTING: &str = "graph.card_previews";
/// The card menu's check item (docs/names.md, HL19 row).
pub const MENU_ITEM: &str = "Card preview";
/// HitRegistry label of a drawn preview (value: the summary, or the state).
pub const HIT_LABEL: &str = "Node preview";
/// Resolution the previews are evaluated at: the first rung of the preview ladder, so nodes on
/// the viewed path come from the cache.
pub const PREVIEW_RES: u32 = LADDER[0];
/// Side of the picture on the card, canvas units (1:1 with [`THUMB_PX`] at 100 % zoom).
pub const PREVIEW_SIDE: f32 = THUMB_PX as f32;
/// Space between the picture and the info line, canvas units.
pub const PREVIEW_GAP: f32 = 6.0;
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

    /// The extra height of node `id`'s card, canvas units.
    pub fn extra_height(&self, id: NodeId) -> f32 {
        if self.0.contains_key(&id) {
            PREVIEW_SIDE + PREVIEW_GAP
        } else {
            0.0
        }
    }

    /// The card rectangle of node `id` with room for its preview ([`model::card_rect`] else).
    pub fn card_rect(&self, id: NodeId, n: &NodeDoc, spec: Option<&NodeSpec>) -> [f32; 4] {
        let mut r = model::card_rect(n, spec);
        r[3] += self.extra_height(id);
        r
    }
}

/// Where the picture of a card with a preview goes, canvas units: centred, between the port rows
/// and the info line.
pub fn preview_rect(card: [f32; 4]) -> [f32; 4] {
    let bottom = card[3] - model::INFO_H - PREVIEW_GAP;
    let left = (card[0] + card[2] - PREVIEW_SIDE) * 0.5;
    [left, bottom - PREVIEW_SIDE, left + PREVIEW_SIDE, bottom]
}

/// The mode a card preview starts in: Hillshade for a height output, Grey for anything else.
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
    pub curve: Vec<[f32; 2]>,
    pub summary: String,
}

/// The shown preview of a node: a picture or the reason there is none.
pub struct Shown {
    pub key: PreviewKey,
    pub picture: Result<Picture, String>,
}

/// One finished node of a job.
struct Finished {
    node: NodeId,
    key: PreviewKey,
    result: Result<Thumbnail, String>,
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
    /// Document revision the modes were read at.
    modes_revision: Option<u64>,
    shown: BTreeMap<NodeId, Shown>,
    job: Option<Job>,
    /// Document revision of the last job started.
    job_revision: Option<u64>,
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

    /// Whether a job is running.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Once per frame on the UI thread: read the modes after an edit, take finished pictures,
    /// cancel the job after an edit, and start a job when the preview is idle and no gesture
    /// runs (`gesture`). Never evaluates and never waits.
    pub fn update(&mut self, ctx: &Context, app: &mut AppState, gesture: bool) {
        let revision = app.doc.revision();
        if self.modes_revision != Some(revision) {
            self.modes = PreviewModes::load(&app.doc.project);
            self.modes_revision = Some(revision);
        }
        self.collect(ctx);
        let modes = &self.modes;
        self.shown.retain(|id, _| modes.get(*id).is_some());
        if self.modes.is_empty() {
            self.cancel();
            self.job_revision = None;
            return;
        }
        if self.job_revision == Some(revision) {
            return;
        }
        self.cancel();
        if !gesture && app.bridge.is_idle() {
            self.start(ctx, app);
            self.job_revision = Some(revision);
        }
    }

    /// The script probe: `{id: {mode, ready, summary}}` and whether a job runs.
    pub fn probe(&self) -> Value {
        let nodes: Map<String, Value> = self
            .modes
            .iter()
            .map(|(id, mode)| {
                let shown = self.shown.get(&id).filter(|s| s.key.mode == mode);
                let summary = shown.map(|s| match &s.picture {
                    Ok(p) => p.summary.clone(),
                    Err(e) => e.clone(),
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

    /// Take every finished picture of the running job and upload it.
    fn collect(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        loop {
            match job.results.try_recv() {
                Ok(done) => {
                    let picture = done.result.map(|t| upload(ctx, done.node, t));
                    let shown = Shown {
                        key: done.key,
                        picture,
                    };
                    self.shown.insert(done.node, shown);
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.job = None;
                    return;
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
        let work = JobWork {
            engine: app.bridge.engine().clone(),
            snapshot: app.doc.snapshot(),
            region: app.doc.project.world.grid_region(PREVIEW_RES),
            opts: job_opts(app.bridge.opts(&app.doc), app.prefs.preview.res_cap),
            items,
        };
        let (tx, rx) = channel();
        let cancel = CancelToken::new();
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
                    shown: self.shown.get(&id).map(|s| s.key),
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
}

impl JobWork {
    /// Evaluate and draw each item; stops at a cancel, sends each picture as it is ready.
    fn run(self, token: &CancelToken, tx: &Sender<Finished>, repaint: &Context) {
        let world = world_hash(&self.opts);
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
                Ok(data) => render::render(&data, item.mode),
                Err(e) if e.is_cancelled() => return,
                Err(e) => Err(e.to_string()),
            };
            let node = item.port.node;
            if tx.send(Finished { node, key, result }).is_err() {
                return;
            }
            repaint.request_repaint();
        }
    }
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
        let r = opts.world.grid_region(top);
        opts.largest_job = Some(JobSize::new(r.w, r.h));
    }
    opts.threads = Some(JOB_THREADS);
    opts
}

/// A hash of the world settings (size, heights, sea level, seed) a result depends on.
fn world_hash(opts: &EvalOpts) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(&opts.world)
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
fn upload(ctx: &Context, id: NodeId, t: Thumbnail) -> Picture {
    let texture = ctx.load_texture(
        format!("terrane-card-preview-{}", id.0),
        t.image,
        TextureOptions::LINEAR,
    );
    Picture {
        texture,
        plot: t.plot,
        curve: t.curve,
        summary: t.summary,
    }
}

/// Draw the preview of node `id` in the square `area` (screen) of its card at zoom `z`, and
/// register it in the HitRegistry. `shown` is the node's shown preview (`None` while it waits).
pub fn paint(
    ui: &Ui,
    painter: &Painter,
    tokens: &Tokens,
    area: Rect,
    z: f32,
    id: NodeId,
    shown: Option<&Shown>,
) {
    let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
    painter.rect_filled(area, radius, tokens.field);
    let value = match shown.map(|s| &s.picture) {
        Some(Ok(p)) => {
            paint_picture(painter, tokens, area, z, p);
            p.summary.clone()
        }
        Some(Err(reason)) => {
            paint_caption(painter, tokens, area, z, reason);
            reason.clone()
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

/// The picture fitted into `area` with its aspect kept and the well's rounded corners; a plot
/// is tinted, inset by [`PLOT_INSET`] and gets its curve.
fn paint_picture(painter: &Painter, tokens: &Tokens, area: Rect, z: f32, p: &Picture) {
    let (frame, tint) = if p.plot {
        let tint = if p.curve.is_empty() {
            tokens.accent
        } else {
            tokens.text
        };
        (area.shrink(PLOT_INSET * z), tint)
    } else {
        (area, Color32::WHITE)
    };
    let [w, h] = p.texture.resolution();
    let scale = frame.width() / w.max(h).max(1) as f32;
    let rect = Rect::from_center_size(frame.center(), vec2(w as f32, h as f32) * scale);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let radius = CornerRadius::same(metrics::RADIUS_CONTROL);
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

/// A short caption in the middle of an empty preview ("Updating...", or why there is none).
fn paint_caption(painter: &Painter, tokens: &Tokens, area: Rect, z: f32, text: &str) {
    let font = FontId::new(metrics::TEXT_CAPTION * z, fonts::family(Weight::Regular));
    let galley = painter.layout(
        text.to_string(),
        font,
        tokens.text_secondary,
        area.width() - 2.0 * metrics::RADIUS_SURFACE as f32 * z,
    );
    let at = area.center() - galley.size() * 0.5;
    painter.galley(at, galley, tokens.text_secondary);
}

#[cfg(test)]
mod tests;
