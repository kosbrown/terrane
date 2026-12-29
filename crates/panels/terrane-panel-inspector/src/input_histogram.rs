//! Input histograms of the range nodes (HL12): Remap, Clamp and Band Select show the histogram
//! of their input heights above their Low and High sliders.
//!
//! The histogram is made from the preview: when the shown output is the node or lies downstream
//! of it, the node's input is evaluated on a background thread at the rung the viewport shows
//! (at most [`DIRECT_MAX_PX`], the largest rung computed in one piece). The preview has just
//! computed the same steps, so they come from the engine's cache; only a fused chain of
//! pointwise nodes right above the input (whose intermediates are never stored, plan 2.4) runs
//! again. The UI thread never waits: it starts a job when the preview is idle and the input
//! changed, keeps drawing the last histogram of the same node meanwhile, and hides the strip when
//! no preview data exists for the input (nothing connected, or the shown output does not depend
//! on the node).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::Context;
use serde_json::{Value, json};
use terrane_app_core::engine_bridge::node_signature;
use terrane_app_core::panel::AppCtx;
use terrane_app_core::state::AppState;
use terrane_core::data::Data;
use terrane_core::eval::backend::JobSize;
use terrane_core::eval::preview::ladder;
use terrane_core::eval::request::{CancelToken, DIRECT_MAX_PX, EvalOpts};
use terrane_core::graph::{GraphDoc, NodeId, PortRef};
use terrane_core::params::{ParamValue, Params};
use terrane_core::spec::NodeSpec;
use terrane_ui_kit::press::click_pending;
use terrane_ui_kit::widgets::range_histogram::{Band, DEFAULT_BINS, Histogram};

use crate::panel::InspectorPanel;
use crate::param_ui::HistogramStrip;

/// Name of the background thread of a histogram job (threads.md: every thread is `terrane-`).
const THREAD_NAME: &str = "terrane-histogram";

/// A node type whose range sliders get the histogram of an input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeNode {
    pub type_id: &'static str,
    /// The input whose values are counted.
    pub input: &'static str,
    /// The Float parameters of the low and the high end of the range.
    pub low: &'static str,
    pub high: &'static str,
    /// A Bool parameter that selects the values outside the range instead.
    pub invert: Option<&'static str>,
}

/// The range nodes (plan HL12). Band Select's slope sliders are not listed: they are degrees,
/// not heights, and stay plain.
pub const RANGE_NODES: &[RangeNode] = &[
    RangeNode {
        type_id: "basic.remap",
        input: "height",
        low: "in_min",
        high: "in_max",
        invert: None,
    },
    RangeNode {
        type_id: "basic.clamp",
        input: "height",
        low: "low",
        high: "high",
        invert: None,
    },
    RangeNode {
        type_id: "basic.band_select",
        input: "height",
        low: "low",
        high: "high",
        invert: Some("invert"),
    },
];

/// The range entry of a node type, if it has one.
pub fn range_node(type_id: &str) -> Option<&'static RangeNode> {
    RANGE_NODES.iter().find(|r| r.type_id == type_id)
}

impl RangeNode {
    /// Whether `param` is one of the two range sliders.
    pub fn is_range_param(&self, param: &str) -> bool {
        param == self.low || param == self.high
    }

    /// The chosen band from the node's effective parameters (`None` when a value is missing).
    pub fn band(&self, params: &Params) -> Option<Band> {
        let float = |id: &str| match params.get(id) {
            Some(ParamValue::Float(v)) => Some(*v),
            _ => None,
        };
        let invert = self
            .invert
            .and_then(|id| match params.get(id) {
                Some(ParamValue::Bool(b)) => Some(*b),
                _ => None,
            })
            .unwrap_or(false);
        Some(Band::new(float(self.low)?, float(self.high)?).inverted(invert))
    }
}

/// What a histogram is made from: the node, the output wired into its input, everything
/// upstream of that output, and the rung.
#[derive(Clone, Debug, PartialEq)]
pub struct HistogramKey {
    pub node: NodeId,
    pub source: PortRef,
    /// [`node_signature`] of the source node (its parameters and everything upstream).
    pub signature: u64,
    /// The rung in pixels.
    pub res: u32,
}

/// A histogram and what it was made from.
#[derive(Clone, Debug)]
pub struct ShownHistogram {
    pub key: HistogramKey,
    pub histogram: Arc<Histogram>,
}

/// A running job.
struct Job {
    key: HistogramKey,
    result: Receiver<Option<Histogram>>,
    cancel: CancelToken,
}

/// The histogram of the selected range node: one shown histogram and at most one job.
#[derive(Default)]
pub struct InputHistograms {
    shown: Option<ShownHistogram>,
    job: Option<Job>,
    /// The key wanted for (node, document revision, preview generation): worked out again only
    /// when one of them changes, so an idle frame costs a comparison.
    wanted: Option<((NodeId, u64, u64), Option<HistogramKey>)>,
}

impl InputHistograms {
    /// The histogram to draw for node `id` this frame (`None` hides the strip). Collects a
    /// finished job and starts a new one when the input changed and the preview is idle.
    pub fn update(
        &mut self,
        ctx: &Context,
        app: &mut AppState,
        id: NodeId,
        range: &RangeNode,
    ) -> Option<Arc<Histogram>> {
        self.collect(ctx);
        let Some(key) = self.wanted_key(app, id, range) else {
            self.clear();
            return None;
        };
        let current = self.shown.as_ref().is_some_and(|s| s.key == key);
        let running = self.job.as_ref().is_some_and(|j| j.key == key);
        if !current && !running && app.bridge.is_idle() {
            self.start(ctx, app, key.clone());
        }
        self.shown
            .as_ref()
            .filter(|s| s.key.node == key.node && s.key.source == key.source)
            .map(|s| s.histogram.clone())
    }

    /// The histogram on show and what it was made from.
    pub fn shown(&self) -> Option<&ShownHistogram> {
        self.shown.as_ref()
    }

    /// Whether a job is running.
    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    /// Forget the shown histogram and cancel the job (no range node selected).
    pub fn clear(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel.cancel();
        }
        self.shown = None;
    }

    /// Take the result of a finished job.
    fn collect(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        if click_pending(ctx) {
            return;
        }
        match job.result.try_recv() {
            Ok(result) => {
                let key = job.key.clone();
                self.job = None;
                self.shown = result.map(|h| ShownHistogram {
                    key,
                    histogram: Arc::new(h),
                });
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.job = None,
        }
    }

    /// The key of the histogram node `id` should show now, cached per document revision and
    /// preview generation.
    fn wanted_key(
        &mut self,
        app: &AppState,
        id: NodeId,
        range: &RangeNode,
    ) -> Option<HistogramKey> {
        let generation = app.bridge.latest().map_or(0, |l| l.generation);
        let stamp = (id, app.doc.revision(), generation);
        if let Some((s, key)) = &self.wanted
            && *s == stamp
        {
            return key.clone();
        }
        let key = histogram_key(app, id, range);
        self.wanted = Some((stamp, key.clone()));
        key
    }

    /// Start a job for `key` on a background thread (the old job is cancelled).
    fn start(&mut self, ctx: &Context, app: &mut AppState, key: HistogramKey) {
        if let Some(old) = self.job.take() {
            old.cancel.cancel();
        }
        let engine = app.bridge.engine().clone();
        let opts = rung_opts(app.bridge.opts(&app.doc), app.prefs.preview.res_cap);
        let snapshot = app.doc.snapshot();
        let world = &app.doc.project.world;
        let region = world.preview_region(world.preview_res(key.res));
        let source = key.source.clone();
        let (tx, rx) = channel();
        let cancel = CancelToken::new();
        let token = cancel.clone();
        let repaint = ctx.clone();
        let work = move || {
            let histogram = engine
                .evaluate(&snapshot, &source, region, &opts, &token)
                .ok()
                .and_then(|data| histogram_of(&data));
            if !token.is_cancelled() && tx.send(histogram).is_ok() {
                repaint.request_repaint();
            }
        };
        if std::thread::Builder::new()
            .name(THREAD_NAME.into())
            .spawn(work)
            .is_ok()
        {
            self.job = Some(Job {
                key,
                result: rx,
                cancel,
            });
        }
    }
}

impl InspectorPanel {
    /// The histogram strip of the Node tab's rows: only for one selected range node with
    /// preview data (`eff` are its effective parameters); otherwise the histogram is cleared.
    pub(crate) fn histogram_strip(
        &mut self,
        ctx: &Context,
        cx: &mut AppCtx<'_>,
        spec: &NodeSpec,
        ids: &[NodeId],
        eff: &Params,
    ) -> Option<HistogramStrip> {
        let (Some(range), [id]) = (range_node(spec.type_id), ids) else {
            self.histograms.clear();
            return None;
        };
        let histogram = self.histograms.update(ctx, cx.app, *id, range)?;
        Some(HistogramStrip {
            histogram,
            range,
            band: range.band(eff)?,
        })
    }

    /// What the strip shows, for the script probes (`null` when hidden).
    pub(crate) fn histogram_probe(&self) -> Value {
        let busy = self.histograms.busy();
        match self.histograms.shown() {
            Some(s) => json!({
                "bins": s.histogram.counts().len(),
                "counts": s.histogram.counts(),
                "values": s.histogram.total(),
                "min": s.histogram.min(),
                "max": s.histogram.max(),
                "res": s.key.res,
                "busy": busy,
            }),
            None => Value::Null,
        }
    }
}

/// The histogram of a field's first channel, `None` for other data or a field without finite
/// values.
pub fn histogram_of(data: &Data) -> Option<Histogram> {
    match data {
        Data::Field(f) => Histogram::from_values(f.data(), usize::from(f.channels), DEFAULT_BINS),
        _ => None,
    }
}

/// The key for node `id`: `None` when its input is not connected, nothing was previewed yet, or
/// the shown output does not depend on the node (no preview data exists for the input).
pub fn histogram_key(app: &AppState, id: NodeId, range: &RangeNode) -> Option<HistogramKey> {
    let g = &app.doc.project.graph;
    let source = input_source(g, id, range.input)?;
    let latest = app.bridge.latest()?;
    let shown = latest.target.node;
    if shown != id && !g.upstream(shown).contains(&id) {
        return None;
    }
    Some(HistogramKey {
        node: id,
        signature: node_signature(g, source.node),
        source,
        res: latest.res.min(DIRECT_MAX_PX),
    })
}

/// The output wired into `input` of node `id` (through links too), or `None`.
fn input_source(g: &GraphDoc, id: NodeId, input: &str) -> Option<PortRef> {
    g.edges_with_links()
        .into_iter()
        .find(|e| e.to.node == id && e.to.port == input)
        .map(|e| e.from)
}

/// The options of a preview rung: the preview's options with the largest job of its ladder, as
/// the preview session sets them (`eval::preview`), so the backend choice and therefore the
/// cache keys are the same.
fn rung_opts(mut opts: EvalOpts, res_cap: u32) -> EvalOpts {
    let top = ladder(res_cap, false)
        .into_iter()
        .filter(|r| *r <= DIRECT_MAX_PX)
        .max();
    if opts.largest_job.is_none()
        && let Some(top) = top
    {
        let r = opts.world.preview_region(opts.world.preview_res(top));
        opts.largest_job = Some(JobSize::new(r.w, r.h));
    }
    opts
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::region::Region;

    #[test]
    fn the_three_range_nodes_are_listed() {
        assert_eq!(range_node("basic.remap").map(|r| r.low), Some("in_min"));
        assert_eq!(range_node("basic.clamp").map(|r| r.high), Some("high"));
        assert!(range_node("basic.band_select").is_some_and(|r| r.is_range_param("low")));
        assert!(range_node("basic.blur").is_none());
    }

    #[test]
    fn the_band_follows_the_parameters_and_invert() {
        let band_select = range_node("basic.band_select").expect("listed");
        let mut p = Params::default();
        p.set("low", ParamValue::Float(900.0));
        p.set("high", ParamValue::Float(300.0));
        p.set("invert", ParamValue::Bool(true));
        let band = band_select.band(&p).expect("band");
        assert_eq!((band.low, band.high, band.inside), (300.0, 900.0, false));
        assert!(band_select.band(&Params::default()).is_none());
    }

    #[test]
    fn a_field_gives_the_histogram_of_its_first_channel() {
        let region = Region::on_grid(1.0, 0, 0, 4, 4);
        let f = Field::from_fn(FieldKind::Height, region, |x, _, _| x as f32);
        let h = histogram_of(&Data::Field(Arc::new(f))).expect("histogram");
        assert_eq!((h.min(), h.max(), h.total()), (0.0, 3.0, 16));
        assert_eq!(h.counts()[0], 4);
    }
}
