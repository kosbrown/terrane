//! While the colour library waits for a file, the window is drawn at the rate of a wait
//! (`pace::WORK_FRAME`) and not at the rate of the monitor; the pass that sees the end asks for
//! one more pass at once.

mod common;

use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use common::*;
use egui::{Context, RawInput, ViewportId};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::GpuHandles;
use terrane_core::eval::threads::IO_THREADS;
use terrane_ui_kit::pace::WORK_FRAME;

/// Frames for a sheet to finish its motion.
const SETTLE_FRAMES: usize = 30;

/// One frame; the delay until the next one that egui reports.
fn step(ctx: &Context, c: &mut AppCore, mut raw: RawInput) -> Duration {
    raw.time = Some(ctx.input(|i| i.time) + 1.0 / 30.0);
    let gpu = GpuHandles::none();
    let mut out = ctx.run_ui(raw, |ui| c.ui(ui, &gpu));
    out.textures_delta.clear();
    out.viewport_output[&ViewportId::ROOT].repaint_delay
}

fn colors(c: &mut AppCore) -> serde_json::Value {
    c.extensions()
        .get::<ScriptProbes>()
        .and_then(|p| p.get("sidebar").cloned())
        .map(|v| v["colors"].clone())
        .unwrap_or(serde_json::Value::Null)
}

/// Hold each I/O thread until the returned senders are dropped.
fn hold_io(c: &mut AppCore) -> Vec<Sender<()>> {
    (0..IO_THREADS)
        .map(|_| {
            let (tx, rx) = channel::<()>();
            drop(c.app_mut().io().expect("io").submit(move || {
                let _ = rx.recv();
            }));
            tx
        })
        .collect()
}

/// The wait has the rate [`WORK_FRAME`]; when `held` is dropped, the frame in which `waits` is
/// no longer true asks for one more.
fn check_wait(
    ctx: &Context,
    c: &mut AppCore,
    held: Vec<Sender<()>>,
    waits: impl Fn(&mut AppCore) -> bool,
) {
    for _ in 0..SETTLE_FRAMES {
        step(ctx, c, window());
    }
    assert!(waits(c), "the job is held");
    assert_eq!(step(ctx, c, window()), WORK_FRAME, "the rate of the wait");
    drop(held);
    let start = Instant::now();
    loop {
        let delay = step(ctx, c, window());
        if !waits(c) {
            assert_eq!(delay, Duration::ZERO, "one more frame after the wait");
            return;
        }
        assert!(start.elapsed().as_secs() < 60, "the wait ends");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_library_and_a_picture_wait_slowly() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = core(d.path(), registry());
    c.app_mut().ui.sidebar_tab = "colors";
    // the palettes are loaded
    let held = hold_io(&mut c);
    check_wait(&ctx, &mut c, held, |c| colors(c)["loaded"] != true);
    // a picture is read
    let picture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/bands.png");
    let script = format!(
        r#"{{"wait": {{"until": {{"label": "New from image...", "role": "button"}}}}, "timeout": 5}}
{{"click": {{"label": "New from image...", "role": "button"}}}}
{{"wait": {{"until": {{"label": "New from Image", "role": "sheet"}}}}, "timeout": 5}}
{{"click": {{"label": "Image file", "role": "text_field"}}}}
{{"type": "{}"}}
{{"wait": {{"frames": 10}}}}"#,
        picture.display()
    );
    let mut r = runner(&script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 40_000);
    assert_eq!(code, 0, "{:#?}", h.log);
    let held = hold_io(&mut c);
    let press = r#"{"click": {"label": "Preview", "role": "button"}}
{"wait": {"frames": 3}}"#;
    let mut r = runner(press, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, 40_000);
    assert_eq!(code, 0, "{:#?}", h.log);
    check_wait(&ctx, &mut c, held, |c| colors(c)["image_busy"] == true);
}
