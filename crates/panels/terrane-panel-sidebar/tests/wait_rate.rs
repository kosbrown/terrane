//! While a flow of the sidebar only waits for a job, the window is drawn at the rate of a wait
//! (`pace::WORK_FRAME`) and not at the rate of the monitor; the pass that sees the end asks for
//! one more pass at once.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use common::*;
use egui::{Context, Event, Key, Modifiers, RawInput, ViewportId};
use serde_json::Value;
use terrane_app_core::action::{Action, ExportArgs};
use terrane_app_core::automation::probes::ScriptProbes;
use terrane_app_core::core::AppCore;
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::generate::{GenKind, GenSettings, starter};
use terrane_app_core::import::ImportInto;
use terrane_app_core::map_style::export::ExportSettings;
use terrane_app_core::state::AppState;
use terrane_app_core::state::document::Document;
use terrane_core::eval::threads::IO_THREADS;
use terrane_core::registry::Registry;
use terrane_ui_kit::pace::WORK_FRAME;

/// The time between two frames of the test: sheets move on the clock of the input.
const FRAME_SECONDS: f64 = 1.0 / 30.0;
/// Frames for a sheet to finish its motion.
const SETTLE_FRAMES: usize = 30;

/// One frame; the delay until the next one that egui reports.
fn step(ctx: &Context, c: &mut AppCore, mut raw: RawInput) -> Duration {
    raw.time = Some(ctx.input(|i| i.time) + FRAME_SECONDS);
    let gpu = GpuHandles::none();
    let mut out = ctx.run_ui(raw, |ui| c.ui(ui, &gpu));
    out.textures_delta.clear();
    out.viewport_output[&ViewportId::ROOT].repaint_delay
}

fn escape(ctx: &Context, c: &mut AppCore) {
    let mut raw = window();
    raw.events = vec![Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::default(),
    }];
    step(ctx, c, raw);
    step(ctx, c, window());
}

/// A core with an island document (computed) and no sheet.
fn island(dir: &Path, ctx: &Context) -> AppCore {
    let mut reg = Registry::new();
    terrane_nodes::register_all(&mut reg);
    let s = GenSettings {
        kind: GenKind::Island,
        ..GenSettings::default()
    };
    let (project, _) = starter(&s, &reg).expect("starter");
    let state = AppState::new(Arc::new(reg))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    let mut c = AppCore::new(panels(), HostInfo::default()).with_state(state);
    c.app_mut()
        .replace_document(Document::from_project(project, None));
    rest(ctx, &mut c);
    for _ in 0..3 {
        escape(ctx, &mut c);
    }
    rest(ctx, &mut c);
    c
}

/// Frames until nothing moves.
fn rest(ctx: &Context, c: &mut AppCore) {
    for _ in 0..SETTLE_FRAMES {
        step(ctx, c, window());
    }
}

fn probe(c: &mut AppCore, name: &str) -> Value {
    c.extensions()
        .get::<ScriptProbes>()
        .and_then(|p| p.get(name).cloned())
        .unwrap_or(Value::Null)
}

/// Hold each I/O thread until the returned senders are dropped.
fn hold_io(c: &mut AppCore) -> Vec<Sender<()>> {
    (0..IO_THREADS)
        .map(|_| {
            let (tx, rx) = channel::<()>();
            // the ticket is not needed: the job runs without it
            drop(c.app_mut().io().expect("io").submit(move || {
                let _ = rx.recv();
            }));
            tx
        })
        .collect()
}

/// Draw until `waits` is no longer true. The rate of the wait must be [`WORK_FRAME`] (motion of
/// a sheet can ask for more in some frames), and the last frame of the wait asks for one more.
fn check_wait(
    ctx: &Context,
    c: &mut AppCore,
    mut held: Vec<Sender<()>>,
    waits: impl Fn(&mut AppCore) -> bool,
) {
    let start = Instant::now();
    while !waits(c) {
        assert!(start.elapsed().as_secs() < 60, "the wait starts");
        step(ctx, c, window());
    }
    let mut slowest = Duration::ZERO;
    let mut frames = 0;
    loop {
        let delay = step(ctx, c, window());
        frames += 1;
        if !waits(c) {
            assert_eq!(slowest, WORK_FRAME, "the rate of the wait, {frames} frames");
            assert_eq!(delay, Duration::ZERO, "one more frame after the wait");
            return;
        }
        assert!(delay <= WORK_FRAME, "a wait never stops the frames");
        slowest = slowest.max(delay);
        if frames == SETTLE_FRAMES {
            held.clear();
        }
        assert!(start.elapsed().as_secs() < 600, "the wait ends");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_read_of_an_import_waits_slowly() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island(d.path(), &ctx);
    let held = hold_io(&mut c);
    c.app_mut().queue(Action::ImportPath {
        path: repo_tests().join("fixtures/m4/import/terraces8.png"),
        into: ImportInto::Ask,
    });
    check_wait(&ctx, &mut c, held, |c| probe(c, "import")["busy"] == true);
}

#[derive(Debug)]
struct Dropped(std::path::PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn a_dropped_palette_waits_slowly() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island(d.path(), &ctx);
    let held = hold_io(&mut c);
    let file = d.path().join("one.tpal.json");
    std::fs::write(&file, "{}").expect("write");
    let mut raw = window();
    raw.dropped_files.push(Arc::new(Dropped(file)));
    step(&ctx, &mut c, raw);
    rest(&ctx, &mut c);
    assert_eq!(step(&ctx, &mut c, window()), WORK_FRAME, "the file is read");
    drop(held);
    let start = Instant::now();
    loop {
        let delay = step(&ctx, &mut c, window());
        if delay != WORK_FRAME {
            assert_eq!(delay, Duration::ZERO, "one more frame after the wait");
            break;
        }
        assert!(start.elapsed().as_secs() < 60, "the read ends");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn an_export_waits_slowly() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island(d.path(), &ctx);
    c.app_mut().queue(Action::ExportColorImageTo(ExportArgs {
        path: d.path().join("island"),
        settings: ExportSettings {
            size_px: 256,
            ..ExportSettings::default()
        },
    }));
    check_wait(&ctx, &mut c, Vec::new(), |c| {
        probe(c, "export_color")["busy"] == true
    });
}

#[test]
fn the_pictures_of_the_generate_sheet_wait_slowly() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island(d.path(), &ctx);
    c.app_mut().queue(Action::Generate);
    step(&ctx, &mut c, window());
    step(&ctx, &mut c, window());
    check_wait(&ctx, &mut c, Vec::new(), |c| {
        let p = probe(c, "generate");
        p["sheet"] == true && (p["thumb"] == "busy" || p["tiles"] != GenKind::ALL.len())
    });
}

/// The tour shows the ground first; the lines come when the ground is on the screen.
#[test]
fn the_lines_of_the_tour_wait_slowly() {
    let d = tempfile::tempdir().expect("tmp");
    let ctx = Context::default();
    let mut c = island(d.path(), &ctx);
    // the outline of a new step pulses at the full rate: that is motion, not a wait
    c.app_mut().prefs.ui.reduce_motion = true;
    let mut r = runner(
        r#"{"action": "help.tour", "args": {"type_id": "path.path"}}
{"wait": {"until": {"state": "/panels/tutorial/step_id", "eq": "path.path"}}, "timeout": 30}"#,
        d.path(),
    );
    let (code, h) = drive(&ctx, &mut c, &mut r, 60_000);
    assert_eq!(code, 0, "{:#?}", h.log);
    check_wait(&ctx, &mut c, Vec::new(), |c| {
        let app = c.app();
        app.viewed.is_some() && app.viewed == app.ui.plain_height
    });
}
