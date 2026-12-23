//! The input histogram above the range sliders (HL12) with the real node packs: Noise into
//! Remap, Clamp or Band Select. The histogram matches a reference count of the input at the
//! viewed rung, is hidden without preview data, lines up with its slider, and an upstream edit
//! updates it without a frame over budget.

mod common;

use std::time::{Duration, Instant};

use common::*;
use egui::Context;
use serde_json::Value;
use terrane_app_core::action::Action;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::GpuHandles;
use terrane_app_core::edits::{Edit, Transaction};
use terrane_core::eval::request::CancelToken;
use terrane_core::graph::{Edge, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_panel_inspector::input_histogram::histogram_of;

/// A 60 Hz frame in milliseconds (the colours panel's scroll test uses the same budget).
const FRAME_BUDGET_MS: f64 = 1000.0 / 60.0;
/// How long a test waits for a histogram job.
const JOB_TIMEOUT: Duration = Duration::from_secs(60);

fn real_registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

fn insert(ctx: &Context, core: &mut AppCore, type_id: &str) -> NodeId {
    let id = core.app().doc.project.graph.next_id;
    core.app_mut().queue(Action::InsertNode {
        type_id: type_id.into(),
        pos: None,
    });
    settle(ctx, core);
    NodeId(id)
}

fn connect(ctx: &Context, core: &mut AppCore, from: NodeId, to: NodeId) {
    let edge = Edge {
        from: PortRef::new(from, "height"),
        to: PortRef::new(to, "height"),
        slot: 0,
    };
    core.app_mut().queue(Action::Apply(
        Transaction::new("Connect").with(Edit::Connect(edge)),
    ));
    settle(ctx, core);
}

/// View `shown`, select `selected` and let the preview finish.
fn view_and_select(ctx: &Context, core: &mut AppCore, shown: NodeId, selected: NodeId) {
    core.app_mut().queue(Action::ViewNode(shown));
    core.app_mut().queue(Action::Select(vec![selected]));
    settle(ctx, core);
}

/// A Noise node wired into a new node of `type_id`, which is viewed and selected.
fn noise_into(ctx: &Context, core: &mut AppCore, type_id: &str) -> (NodeId, NodeId) {
    settle(ctx, core);
    let noise = insert(ctx, core, "basic.noise");
    let node = insert(ctx, core, type_id);
    connect(ctx, core, noise, node);
    view_and_select(ctx, core, node, node);
    (noise, node)
}

/// Frames until the inspector shows a finished histogram; returns its probe.
fn wait_for_histogram(ctx: &Context, core: &mut AppCore) -> Value {
    let start = Instant::now();
    loop {
        frame(ctx, core, window());
        let h = probe(core)["histogram"].clone();
        if !h.is_null() && h["busy"] == false {
            return h;
        }
        assert!(start.elapsed() < JOB_TIMEOUT, "no histogram: {h}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Counts of the input of `node` made here, independently of the inspector: the source output
/// evaluated at `res` with the preview's options.
fn reference_counts(core: &mut AppCore, source: NodeId, res: u32) -> Vec<u64> {
    let app = core.app_mut();
    let engine = app.bridge.engine().clone();
    let opts = app.bridge.opts(&app.doc);
    let region = app.doc.project.world.grid_region(res);
    let data = engine
        .evaluate(
            &app.doc.snapshot(),
            &PortRef::new(source, "height"),
            region,
            &opts,
            &CancelToken::new(),
        )
        .expect("source evaluates");
    let h = histogram_of(&data).expect("finite values");
    assert_eq!(h.total(), u64::from(res) * u64::from(res));
    h.counts().iter().map(|c| u64::from(*c)).collect()
}

fn counts_of(h: &Value) -> Vec<u64> {
    h["counts"]
        .as_array()
        .expect("counts")
        .iter()
        .filter_map(Value::as_u64)
        .collect()
}

#[test]
fn the_histogram_matches_a_reference_count_of_the_input() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    let (noise, remap) = noise_into(&ctx, &mut c, "basic.remap");
    let h = wait_for_histogram(&ctx, &mut c);
    let res = h["res"].as_u64().expect("res") as u32;
    assert_eq!(res, c.app().bridge.latest().expect("preview").res);
    assert_eq!(h["bins"], 128);
    assert_eq!(counts_of(&h), reference_counts(&mut c, noise, res));
    assert_eq!(h["values"], u64::from(res) * u64::from(res));
    assert_eq!(probe(&mut c)["node"], remap.0);
}

#[test]
fn the_strips_sit_above_the_low_and_high_sliders_only() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    noise_into(&ctx, &mut c, "basic.clamp");
    wait_for_histogram(&ctx, &mut c);
    frame(&ctx, &mut c, window());
    for label in ["Low", "High"] {
        let strip = entry(&ctx, &format!("{label} histogram")).expect("strip");
        let slider = entry(&ctx, label)
            .filter(|e| e.role == terrane_ui_kit::hit::HitRole::Slider)
            .expect("slider");
        let field = entry(&ctx, &format!("{label} value")).expect("value field");
        assert_eq!(
            strip.rect.left(),
            slider.rect.left(),
            "{label}: same left edge"
        );
        assert!(
            strip.rect.bottom() <= slider.rect.top() + 0.5,
            "{label}: above"
        );
        assert!(
            strip.rect.top() > slider.rect.top() - 40.0,
            "{label}: right above its slider"
        );
        assert!(
            field.rect.left() > slider.rect.right(),
            "{label}: field right of track"
        );
    }
    assert!(entry(&ctx, "Smoothness histogram").is_none());
}

#[test]
fn the_histogram_is_hidden_without_preview_data() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    settle(&ctx, &mut c);
    let noise = insert(&ctx, &mut c, "basic.noise");
    let band = insert(&ctx, &mut c, "basic.band_select");
    // nothing wired into the input
    view_and_select(&ctx, &mut c, band, band);
    frame(&ctx, &mut c, window());
    assert!(probe(&mut c)["histogram"].is_null());
    assert!(entry(&ctx, "Low histogram").is_none());
    // wired, but the viewport shows the Noise: no preview passes through Band Select
    connect(&ctx, &mut c, noise, band);
    view_and_select(&ctx, &mut c, noise, band);
    for _ in 0..5 {
        frame(&ctx, &mut c, window());
    }
    assert!(probe(&mut c)["histogram"].is_null());
    assert!(entry(&ctx, "Low histogram").is_none());
    // viewing Band Select brings it
    view_and_select(&ctx, &mut c, band, band);
    let h = wait_for_histogram(&ctx, &mut c);
    assert!(h["values"].as_u64().unwrap_or(0) > 0);
    frame(&ctx, &mut c, window());
    assert!(entry(&ctx, "Low histogram").is_some());
}

/// Change the Noise seed and time every frame of the whole window (all panels, tessellation
/// included) until the histogram shows the new input. The budget holds in the test profile
/// (opt-level 1 with debug assertions), so it holds in a release build too.
#[test]
fn an_upstream_edit_updates_the_histogram_without_a_long_frame() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), real_registry());
    let (noise, _) = noise_into(&ctx, &mut c, "basic.remap");
    let before = counts_of(&wait_for_histogram(&ctx, &mut c));
    c.app_mut().queue(Action::SetParam {
        node: noise,
        param: "seed".into(),
        value: Some(ParamValue::Seed(987_654)),
        drag: None,
    });
    let gpu = GpuHandles::none();
    let mut times = Vec::new();
    let start = Instant::now();
    let after = loop {
        let t0 = Instant::now();
        let mut out = ctx.run_ui(window(), |ui| c.ui(ui, &gpu));
        out.textures_delta.clear();
        let prims = ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
        times.push(t0.elapsed().as_secs_f64() * 1000.0);
        drop(prims);
        let h = probe(&mut c)["histogram"].clone();
        let counts = counts_of(&h);
        if h["busy"] == false && counts != before && c.app().bridge.is_idle() {
            break h;
        }
        assert!(
            start.elapsed() < JOB_TIMEOUT,
            "the histogram did not update"
        );
        std::thread::sleep(Duration::from_millis(4));
    };
    let res = after["res"].as_u64().expect("res") as u32;
    assert_eq!(counts_of(&after), reference_counts(&mut c, noise, res));
    times.sort_by(f64::total_cmp);
    let n = times.len();
    let max = times[n - 1];
    let p95 = times[(n * 95 / 100).min(n - 1)];
    eprintln!("{n} frames while the histogram updated: p95 {p95:.2} ms, max {max:.2} ms");
    assert!(max < FRAME_BUDGET_MS, "max {max:.2} ms");
}
