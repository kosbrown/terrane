//! Frame recording and the script glue of both hosts (A2; plan 4 "Automation").
//!
//! - [`FrameRecorder`]: `--record-frames <dir|pipe>` writes every frame as PNG, to
//!   `frame_000001.png ...` plus `recording.json` (fps, size, count) in a folder, or as a PNG
//!   stream to a FIFO or `-` (stdout) for `ffmpeg -f image2pipe -c:v png -i -`.
//! - [`ScriptSession`]: `--script`, `--fixed-dt`, `--record-frames`, `--exit-after-script` for a
//!   host: loads the script, owns the [`ScriptRunner`] and the recorder, and carries out the
//!   runner's [`HostCommand`]s.
//! - [`prepare_core`]: the node registry (every pack, the trial pack with `trial-nodes`) and the
//!   `FILE` argument, for both hosts.
//! - [`run_kittest`]: the frame loop of `--offscreen` with a script (tier A).
//!
//! The window host drives the same session from `eframe::App::raw_input_hook` and `ui`, with
//! screenshots through `Context::request_screenshot` ([`WindowShots`]).

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::ColorImage;
use serde_json::{Value, json};
use terrane_app_core::automation::{
    HostCommand, RunnerOptions, ScriptRunner, Vars, clock::DEFAULT_DT, load_script,
};
use terrane_app_core::core::AppCore;
use terrane_app_core::engine_bridge::ThreadOverrides;
use terrane_app_core::state::AppState;
use terrane_core::registry::Registry;

use crate::cli::Args;

/// Where recorded frames go.
enum Sink {
    Dir(PathBuf),
    Pipe(BufWriter<Box<dyn Write + Send>>),
}

impl std::fmt::Debug for Sink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Sink::Dir(d) => write!(f, "Dir({})", d.display()),
            Sink::Pipe(_) => f.write_str("Pipe"),
        }
    }
}

/// Writes frames as PNG to a folder or a pipe.
#[derive(Debug)]
pub struct FrameRecorder {
    sink: Sink,
    frames: u64,
    size: Option<[usize; 2]>,
    fps: f64,
}

impl FrameRecorder {
    /// `-` is stdout, an existing FIFO is a pipe, anything else is a folder (created).
    pub fn open(target: &Path, fps: f64) -> Result<Self, String> {
        let sink = if target.as_os_str() == "-" {
            Sink::Pipe(BufWriter::new(Box::new(std::io::stdout())))
        } else if is_fifo(target) {
            let f = File::options()
                .write(true)
                .open(target)
                .map_err(|e| format!("cannot open the pipe {}: {e}", target.display()))?;
            Sink::Pipe(BufWriter::new(Box::new(f)))
        } else {
            std::fs::create_dir_all(target)
                .map_err(|e| format!("cannot create {}: {e}", target.display()))?;
            Sink::Dir(target.to_path_buf())
        };
        Ok(Self {
            sink,
            frames: 0,
            size: None,
            fps,
        })
    }

    /// Frames written.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Write one frame. Frames of another size than the first are refused (encoders need one
    /// size).
    pub fn write(&mut self, img: &ColorImage) -> Result<(), String> {
        let size = img.resolution();
        match self.size {
            None => self.size = Some(size),
            Some(s) if s != size => {
                return Err(format!(
                    "frame {} is {} x {}, the recording is {} x {}",
                    self.frames + 1,
                    size[0],
                    size[1],
                    s[0],
                    s[1]
                ));
            }
            Some(_) => {}
        }
        let png = encode_png(img)?;
        self.frames += 1;
        match &mut self.sink {
            Sink::Dir(d) => {
                let p = d.join(format!("frame_{:06}.png", self.frames));
                std::fs::write(&p, png).map_err(|e| format!("cannot write {}: {e}", p.display()))
            }
            Sink::Pipe(w) => w
                .write_all(&png)
                .map_err(|e| format!("cannot write to the frame pipe: {e}")),
        }
    }

    /// Flush the pipe, or write `recording.json` into the folder.
    pub fn finish(&mut self) -> Result<(), String> {
        match &mut self.sink {
            Sink::Pipe(w) => w.flush().map_err(|e| format!("frame pipe: {e}")),
            Sink::Dir(d) => {
                let meta = json!({
                    "frames": self.frames,
                    "fps": self.fps,
                    "size": self.size,
                    "pattern": "frame_%06d.png",
                });
                let p = d.join("recording.json");
                std::fs::write(&p, serde_json::to_string_pretty(&meta).unwrap_or_default())
                    .map_err(|e| format!("cannot write {}: {e}", p.display()))
            }
        }
    }
}

fn is_fifo(p: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    std::fs::metadata(p).is_ok_and(|m| m.file_type().is_fifo())
}

/// PNG bytes of an image.
pub fn encode_png(img: &ColorImage) -> Result<Vec<u8>, String> {
    let [w, h] = img.resolution();
    let raw: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, raw)
        .ok_or_else(|| "image: wrong buffer size".to_string())?;
    let mut out = std::io::Cursor::new(Vec::new());
    buf.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("PNG: {e}"))?;
    Ok(out.into_inner())
}

/// An egui image from an `image` buffer (kittest renders).
pub fn color_image(img: &image::RgbaImage) -> ColorImage {
    ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw())
}

/// The folder for relative screenshots, dumps and failure artefacts: `TERRANE_SCRIPT_OUT`, else
/// `<temp>/terrane-scripts/<script name>`.
pub fn script_out_dir(script: &Path) -> PathBuf {
    if let Some(d) = std::env::var_os("TERRANE_SCRIPT_OUT") {
        return PathBuf::from(d);
    }
    let stem = script
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "script".into());
    std::env::temp_dir().join("terrane-scripts").join(stem)
}

/// The app state of a host: the registry of every pack (and the trial pack with `trial-nodes`),
/// the inspector's View tab, and the start-up choices of the command line (`crate::startup`:
/// the `FILE`, opened on the IO threads, `--template`, `--fixtures`, the splash). `main` checked
/// the choices before; an error here (tests) is logged and the choices are dropped.
pub fn prepare_core(core: AppCore, args: &Args) -> AppCore {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let st = crate::startup::plan(args).unwrap_or_else(|e| {
        crate::log::error(&e);
        crate::startup::Startup {
            splash_min_s: crate::startup::splash_min_s(args),
            ..Default::default()
        }
    });
    if let Some(w) = crate::startup::trial_warning(&st, &r) {
        crate::log::warn(&w);
    }
    let mut core = core.with_state(app_state(Arc::new(r), args));
    crate::panels::install_tabs(core.extensions());
    if crate::update::may_check_at_start(args, std::env::var("CI").ok().as_deref()) {
        core.extensions().insert(crate::update::AtStart);
    }
    let mut core = crate::startup::apply(core, &st);
    crate::recover::resume(&mut core, args);
    core
}

/// The app state for the command line (M1 verify threads-gpu): `--threads` and
/// `TERRANE_THREADS` are the engine bridge's overrides (they win over the setting, plan 2.9), and
/// `--compute` is the compute setting of this run. Without this the preview ignored both and ran
/// on the default Auto threads and backend while the status bar showed the flag's values.
///
/// The prefs are read from `--config-dir`, else `$XDG_CONFIG_HOME/terrane` (A1's
/// `with_config_dir`; before M1 gaps r1 b2 the app never read or wrote them), and
/// `--preview-res` is the preview resolution cap of this run. `--theme` and `--ui-scale` are the
/// appearance prefs of this run (as `--compute`, they are written back if the prefs are saved).
pub fn app_state(registry: Arc<Registry>, args: &Args) -> AppState {
    let mut state = AppState::new(registry).with_config_dir(args.config_dir.clone());
    state.private = terrane_app_core::debug::private::process().clone();
    state.note_private();
    state.log_dir = terrane_app_core::debug::log::default_dir();
    if !crate::startup::is_automation(args) {
        state.look_for_last_run();
    }
    let run = args.debug || debug_env(std::env::var("TERRANE_DEBUG").ok().as_deref());
    if run || state.prefs.ui.debug_mode {
        state.set_debug(true);
    }
    if let Some(d) = &mut state.debug {
        // someone who asks for it for one run wants to see it
        d.window_open = run;
    }
    state
        .bridge
        .set_overrides(ThreadOverrides::from_process(args.threads));
    if let Some(c) = args.compute {
        state.prefs.perf.compute = c;
    }
    if let Some(r) = args.preview_res {
        state.prefs.preview.res_cap = r.clamp(256, 8192);
    }
    // `--theme` and `--ui-scale` are the appearance of this run: in the prefs, so the core shows
    // them and Ctrl+Shift+D / Ctrl+= step from them (the prefs' Reduce motion and Increase
    // contrast stay; `--no-animations` forces Reduce motion through the host info)
    if let Some(m) = args.theme {
        state.prefs.ui.set_theme_mode(m);
    }
    if let Some(u) = args.ui_scale {
        state.prefs.ui.scale = terrane_app_core::state::prefs::clamp_scale(u);
    }
    if args.compute.is_some() || args.preview_res.is_some() {
        state
            .bridge
            .set_prefs(&state.prefs.perf, &state.prefs.preview);
    }
    if crate::recover::on_cpu(args) {
        state.cpu_for_this_run();
    }
    state
}

/// Whether the value of `TERRANE_DEBUG` turns debug mode on.
fn debug_env(value: Option<&str>) -> bool {
    matches!(value.map(str::trim), Some("1" | "true"))
}

/// The script and recording of one host run.
#[derive(Debug)]
pub struct ScriptSession {
    pub runner: Option<ScriptRunner>,
    pub recorder: Option<FrameRecorder>,
    pub exit_after_script: bool,
    /// The exit code once the script ended.
    pub code: Option<i32>,
    errors: u32,
}

impl ScriptSession {
    /// A session of these parts (tests and tools that build the runner themselves).
    pub fn with_parts(
        runner: Option<ScriptRunner>,
        recorder: Option<FrameRecorder>,
        exit_after_script: bool,
    ) -> Self {
        Self {
            runner,
            recorder,
            exit_after_script,
            code: None,
            errors: 0,
        }
    }

    /// The session for the command line (`None` without `--script` and `--record-frames`).
    pub fn from_args(args: &Args) -> Result<Option<Self>, String> {
        if args.script.is_none() && args.record_frames.is_none() {
            return Ok(None);
        }
        let dt = args.fixed_dt.map_or(DEFAULT_DT, f64::from);
        let runner = match &args.script {
            Some(path) => {
                let out = script_out_dir(path);
                std::fs::create_dir_all(&out)
                    .map_err(|e| format!("cannot create {}: {e}", out.display()))?;
                let steps = load_script(path, &Vars::for_script(path, &out))
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                crate::log::info(&format!(
                    "script {} ({} steps), artefacts in {}",
                    path.display(),
                    steps.len(),
                    out.display()
                ));
                Some(ScriptRunner::new(
                    steps,
                    RunnerOptions {
                        name: path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "script".into()),
                        out_dir: out,
                        dt,
                        show_pointer: args.record_frames.is_some(),
                    },
                ))
            }
            None => None,
        };
        let recorder = match &args.record_frames {
            Some(t) => Some(FrameRecorder::open(t, 1.0 / dt)?),
            None => None,
        };
        Ok(Some(Self::with_parts(
            runner,
            recorder,
            args.exit_after_script,
        )))
    }

    /// Print the runner's log lines.
    pub fn print_log(&mut self) {
        if let Some(r) = &mut self.runner {
            for l in r.take_log() {
                crate::log::info(&format!("script: {l}"));
            }
        }
    }

    /// Record a frame (errors are printed once per kind and stop the recording).
    pub fn record(&mut self, img: &ColorImage) {
        if let Some(rec) = &mut self.recorder
            && let Err(e) = rec.write(img)
        {
            crate::log::error(&format!("--record-frames: {e}; recording stopped"));
            self.errors += 1;
            self.recorder = None;
        }
    }

    /// Finish the recording.
    pub fn finish(&mut self) {
        if let Some(rec) = &mut self.recorder {
            match rec.finish() {
                Ok(()) => crate::log::info(&format!("recorded {} frames", rec.frames())),
                Err(e) => crate::log::error(&format!("--record-frames: {e}")),
            }
        }
        self.recorder = None;
    }

    /// The script ended and the host should quit (always after a failure).
    pub fn should_quit(&self) -> bool {
        match self.code {
            Some(0) => self.exit_after_script,
            Some(_) => true,
            None => false,
        }
    }
}

/// Write a host's UI dump with the runner's extra keys.
pub fn write_dump(path: &Path, mut dump: Value, extra: &Value) -> Result<(), String> {
    if let (Some(o), Some(e)) = (dump.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            o.insert(k.clone(), v.clone());
        }
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
    }
    std::fs::write(
        path,
        serde_json::to_string_pretty(&dump).unwrap_or_default(),
    )
    .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Save an image for a capture command.
pub fn save_capture(img: &ColorImage, save: Option<&Path>) -> Result<(), String> {
    let Some(p) = save else { return Ok(()) };
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("cannot create {}: {e}", d.display()))?;
    }
    std::fs::write(p, encode_png(img)?).map_err(|e| format!("cannot write {}: {e}", p.display()))
}

/// `--offscreen` with a script or a recording: run frames until the script ends (or, without a
/// script, record `frames_without_script` frames). Returns the exit code.
pub fn run_kittest(
    h: &mut crate::kittest_host::KittestHost,
    mut s: ScriptSession,
    frames_without_script: u32,
) -> i32 {
    let ctx = h.ctx().clone();
    if let Some(r) = &mut s.runner {
        r.set_time_origin(ctx.input(|i| i.time));
        r.attach(&mut h.state_mut().core);
    }
    h.state_mut().script = s.runner.take();
    let max_without_script = h.state().script.is_none().then_some(frames_without_script);
    let mut frames = 0u32;
    let code = loop {
        if let Some(r) = h.state_mut().script.take() {
            let mut r = r;
            r.before_frame(h.input_mut());
            h.state_mut().script = Some(r);
        }
        h.step(1);
        frames += 1;
        if s.recorder.is_some() {
            match h.render() {
                Ok(img) => s.record(&color_image(&img)),
                Err(e) => {
                    crate::log::error(&format!("--record-frames: render: {e}"));
                    s.recorder = None;
                }
            }
        }
        let Some(mut r) = h.state_mut().script.take() else {
            if max_without_script.is_some_and(|m| frames >= m) {
                break 0;
            }
            continue;
        };
        r.after_frame(&ctx, &mut h.state_mut().core);
        let mut done = None;
        loop {
            let cmds = r.take_commands();
            if cmds.is_empty() {
                break;
            }
            for c in cmds {
                match c {
                    HostCommand::Capture { save } => {
                        let img = h
                            .render()
                            .map(|i| color_image(&i))
                            .and_then(|i| save_capture(&i, save.as_deref()).map(|()| i));
                        r.on_capture(img);
                    }
                    HostCommand::DumpUi { path, extra } => {
                        if let Err(e) = write_dump(&path, h.dump_ui(), &extra) {
                            r.host_error(e);
                        }
                    }
                    HostCommand::Finished { code } => done = Some(code),
                }
            }
        }
        let waiting = r.is_waiting();
        s.runner = Some(r);
        s.print_log();
        h.state_mut().script = s.runner.take();
        if let Some(c) = done {
            break c;
        }
        if waiting {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };
    s.code = Some(code);
    s.finish();
    code
}

/// Screenshots of the window host: one request per frame at most, answered through a channel
/// (the callback runs on the render path), for the recorder and the runner's captures.
pub struct WindowShots {
    tx: Sender<(ShotUse, Arc<ColorImage>)>,
    rx: Receiver<(ShotUse, Arc<ColorImage>)>,
    capture_in_flight: Option<Option<PathBuf>>,
}

/// What a window screenshot is for.
#[derive(Clone, Debug, Default)]
pub struct ShotUse {
    pub record: bool,
    pub capture: Option<Option<PathBuf>>,
}

impl Default for WindowShots {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            tx,
            rx,
            capture_in_flight: None,
        }
    }
}

impl WindowShots {
    /// Ask for a screenshot of this frame (`record` and/or a capture for the runner).
    pub fn request(&mut self, ctx: &egui::Context, record: bool, capture: Option<Option<PathBuf>>) {
        if !record && capture.is_none() {
            return;
        }
        if capture.is_some() {
            self.capture_in_flight = capture.clone();
        }
        let tx = self.tx.clone();
        let c2 = ctx.clone();
        let use_ = ShotUse { record, capture };
        ctx.request_screenshot(move |img| {
            let _ = tx.send((use_, img));
            c2.request_repaint();
        });
    }

    /// Screenshots that arrived since the last call.
    pub fn arrived(&mut self) -> Vec<(ShotUse, Arc<ColorImage>)> {
        let v: Vec<_> = self.rx.try_iter().collect();
        if v.iter().any(|(u, _)| u.capture.is_some()) {
            self.capture_in_flight = None;
        }
        v
    }

    /// A runner capture is on its way.
    pub fn capture_pending(&self) -> bool {
        self.capture_in_flight.is_some()
    }
}

/// One frame of the window host's script and recording, after `AppCore::ui` (and the
/// runner's paint) in the same pass. Returns the exit code when the window should close.
pub fn window_after_frame(
    s: &mut ScriptSession,
    shots: &mut WindowShots,
    ctx: &egui::Context,
    core: &mut AppCore,
    dump: impl Fn(&AppCore) -> Value,
) -> Option<i32> {
    // images of earlier frames
    for (u, img) in shots.arrived() {
        if u.record {
            s.record(&img);
        }
        if let Some(save) = u.capture
            && let Some(r) = &mut s.runner
        {
            let res = save_capture(&img, save.as_deref()).map(|()| (*img).clone());
            r.on_capture(res);
        }
    }
    let mut capture = None;
    if let Some(r) = &mut s.runner {
        r.after_frame(ctx, core);
        loop {
            let cmds = r.take_commands();
            if cmds.is_empty() {
                break;
            }
            for c in cmds {
                match c {
                    HostCommand::Capture { save } => capture = Some(save),
                    HostCommand::DumpUi { path, extra } => {
                        if let Err(e) = write_dump(&path, dump(core), &extra) {
                            r.host_error(e);
                        }
                    }
                    HostCommand::Finished { code } => s.code = Some(code),
                }
            }
        }
    }
    s.print_log();
    shots.request(ctx, s.recorder.is_some(), capture);
    let busy = shots.capture_pending() || s.runner.as_ref().is_some_and(|r| r.finished().is_none());
    if busy || s.recorder.is_some() {
        ctx.request_repaint();
    }
    if s.should_quit() && !shots.capture_pending() {
        s.finish();
        return s.code;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn img(w: usize, h: usize, c: egui::Color32) -> ColorImage {
        ColorImage::new([w, h], vec![c; w * h])
    }

    /// M1 verify threads-gpu: `--threads` and `--compute` reach the engine bridge.
    #[test]
    fn the_command_line_threads_and_compute_reach_the_engine_bridge() {
        use terrane_core::gpu::types::ComputePolicy;
        let reg = Arc::new(Registry::new());
        // prefs from an empty folder, not the user's
        let cfg = tempfile::tempdir().unwrap();
        let cfg_s = cfg.path().to_string_lossy().into_owned();
        let a = Args::parse_from([
            "terrane-app",
            "--threads",
            "1",
            "--compute",
            "cpu",
            "--config-dir",
            &cfg_s,
        ]);
        let mut s = app_state(reg.clone(), &a);
        s.bridge.set_cores(4);
        assert_eq!(s.bridge.configured_threads(), 1);
        assert_eq!(s.prefs.perf.compute, ComputePolicy::CpuOnly);
        assert_eq!(s.bridge.perf().compute, ComputePolicy::CpuOnly);
        let pool = s.bridge.eval_pool().expect("pool");
        assert_eq!(pool.threads(), 1);
        // the flag wins over the setting
        let mut perf = s.prefs.perf.clone();
        perf.threads = "3".parse().unwrap();
        s.bridge.set_prefs(&perf, &s.prefs.preview);
        assert_eq!(s.bridge.configured_threads(), 1);
        // without flags: the setting (Auto = cores - 1, unless TERRANE_THREADS is set)
        let mut s = app_state(
            reg,
            &Args::parse_from(["terrane-app", "--config-dir", &cfg_s]),
        );
        s.bridge.set_cores(4);
        if std::env::var(terrane_core::eval::threads::ENV_THREADS).is_err() {
            assert_eq!(s.bridge.configured_threads(), 3);
        }
        assert_eq!(s.prefs.perf.compute, ComputePolicy::Auto);
    }

    /// M1 gaps r1 b2: `--config-dir` is where the prefs are read (and later written), and
    /// `--preview-res` is the preview resolution cap of the run (over the prefs).
    #[test]
    fn config_dir_and_preview_res_reach_the_state() {
        let reg = Arc::new(Registry::new());
        let cfg = tempfile::tempdir().unwrap();
        let mut p = terrane_app_core::state::prefs::Prefs::default();
        p.preview.res_cap = 2048;
        p.recents.push(PathBuf::from("/x/remembered.terrane"));
        p.save(cfg.path()).unwrap();
        let cfg_s = cfg.path().to_string_lossy().into_owned();
        let s = app_state(
            reg.clone(),
            &Args::parse_from(["terrane-app", "--config-dir", &cfg_s]),
        );
        assert_eq!(s.config_dir.as_deref(), Some(cfg.path()));
        assert_eq!(s.prefs.preview.res_cap, 2048);
        assert_eq!(s.prefs.recents, [PathBuf::from("/x/remembered.terrane")]);
        let s = app_state(
            reg,
            &Args::parse_from([
                "terrane-app",
                "--config-dir",
                &cfg_s,
                "--preview-res",
                "512",
            ]),
        );
        assert_eq!(s.prefs.preview.res_cap, 512);
    }

    /// M1 gaps r2 b2: the saved appearance prefs reach the state, `--theme` and `--ui-scale` go
    /// over them for this run, and the core shows the result from the first frame.
    #[test]
    fn appearance_prefs_and_flags_reach_the_core() {
        use terrane_app_core::core::AppCore;
        use terrane_app_core::ctx::{GpuHandles, HostInfo};
        use terrane_ui_kit::theme::ThemeMode;
        let reg = Arc::new(Registry::new());
        let cfg = tempfile::tempdir().unwrap();
        let mut p = terrane_app_core::state::prefs::Prefs::default();
        p.ui.theme = "light".into();
        p.ui.scale = 1.1;
        p.ui.reduce_motion = true;
        p.ui.increase_contrast = true;
        p.save(cfg.path()).unwrap();
        let cfg_s = cfg.path().to_string_lossy().into_owned();
        let run = |args: &Args| {
            let mut core = AppCore::new(Vec::new(), HostInfo::default());
            core.set_theme(crate::eframe_host::theme_settings(args));
            let mut core = core.with_state(app_state(reg.clone(), args));
            let ctx = egui::Context::default();
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                core.ui(ui, &GpuHandles::none())
            });
            out.textures_delta.clear();
            core
        };
        let core = run(&Args::parse_from(["terrane-app", "--config-dir", &cfg_s]));
        let t = core.theme();
        assert_eq!((t.mode, t.ui_scale), (ThemeMode::Light, 1.1));
        assert!(t.reduce_motion && t.increase_contrast);
        let core = run(&Args::parse_from([
            "terrane-app",
            "--config-dir",
            &cfg_s,
            "--theme",
            "dark",
            "--ui-scale",
            "1.5",
        ]));
        let t = core.theme();
        assert_eq!((t.mode, t.ui_scale), (ThemeMode::Dark, 1.5));
        assert!(t.reduce_motion && t.increase_contrast);
        assert_eq!(core.app().prefs.ui.theme, "dark");
        assert_eq!(core.app().prefs.ui.scale, 1.5);
    }

    /// Tier A: the sample scripts of `tests/ui/_harness` on the kittest host (own lavapipe
    /// device), with the frames recorded and, when ffmpeg is installed, encoded.
    #[test]
    fn sample_scripts_run_on_the_kittest_host() {
        use crate::kittest_host::KittestHost;
        use terrane_app_core::ctx::{HostInfo, HostKind};
        let harness = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ui/_harness");
        for (name, want) in [("sample_open_fixture", 0), ("sample_failing", 1)] {
            let d = tempfile::tempdir().unwrap();
            let script = harness.join(format!("{name}.jsonl"));
            let steps = load_script(&script, &Vars::for_script(&script, d.path())).unwrap();
            let runner = ScriptRunner::new(
                steps,
                RunnerOptions {
                    name: name.into(),
                    out_dir: d.path().to_path_buf(),
                    dt: 1.0 / 30.0,
                    show_pointer: true,
                },
            );
            let args = Args::parse_from(["terrane-app", "--offscreen", "--threads", "2"]);
            let host = HostInfo {
                kind: HostKind::Kittest,
                ..HostInfo::default()
            };
            let mut h = match KittestHost::for_args(&args, host, |_| None) {
                Ok(h) => h,
                Err(e) => {
                    eprintln!("{e}: skipped");
                    return;
                }
            };
            let rec = FrameRecorder::open(&d.path().join("frames"), 30.0).unwrap();
            let session = ScriptSession::with_parts(Some(runner), Some(rec), true);
            let code = run_kittest(&mut h, session, 5);
            assert_eq!(code, want, "{name}");
            let frames = d.path().join("frames");
            assert!(frames.join("recording.json").exists());
            assert!(frames.join("frame_000002.png").exists());
            if want == 0 {
                let shot = image::open(d.path().join("sample_open_fixture.png"))
                    .unwrap()
                    .to_rgba8();
                assert_eq!(shot.dimensions(), (1600, 1000));
                let dump: Value = serde_json::from_str(
                    &std::fs::read_to_string(d.path().join("sample_open_fixture.json")).unwrap(),
                )
                .unwrap();
                assert_eq!(dump["script"]["state"]["doc"]["nodes"], 10);
                assert!(dump["viewport"]["checksum"].is_string());
                let ff = std::process::Command::new("ffmpeg")
                    .args([
                        "-hide_banner",
                        "-loglevel",
                        "error",
                        "-y",
                        "-framerate",
                        "30",
                        "-i",
                    ])
                    .arg(frames.join("frame_%06d.png"))
                    .args(["-c:v", "libx264", "-pix_fmt", "yuv420p"])
                    .arg(d.path().join("v.mp4"))
                    .status();
                match ff {
                    Ok(st) => {
                        assert!(st.success(), "ffmpeg encodes the frames");
                        assert!(std::fs::metadata(d.path().join("v.mp4")).unwrap().len() > 1000);
                    }
                    Err(_) => eprintln!("ffmpeg not installed: encoding not checked"),
                }
            } else {
                let png = image::open(d.path().join("failure.png")).unwrap();
                assert_eq!(png.width(), 1600);
                let dump: Value = serde_json::from_str(
                    &std::fs::read_to_string(d.path().join("failure.json")).unwrap(),
                )
                .unwrap();
                assert_eq!(dump["script"]["failure"]["line"], 6);
                assert!(dump["hit"].as_array().is_some_and(|a| !a.is_empty()));
                assert!(dump["accesskit"].is_array());
            }
        }
    }

    #[test]
    fn frames_go_to_a_folder_with_a_manifest() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("frames");
        let mut r = FrameRecorder::open(&dir, 30.0).unwrap();
        r.write(&img(4, 3, egui::Color32::RED)).unwrap();
        r.write(&img(4, 3, egui::Color32::BLUE)).unwrap();
        assert!(
            r.write(&img(5, 3, egui::Color32::BLUE)).is_err(),
            "one size"
        );
        r.finish().unwrap();
        assert_eq!(r.frames(), 2);
        let back = image::open(dir.join("frame_000002.png"))
            .unwrap()
            .to_rgba8();
        assert_eq!(back.get_pixel(1, 1).0, [0, 0, 255, 255]);
        let meta: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("recording.json")).unwrap())
                .unwrap();
        assert_eq!(meta["frames"], 2);
        assert_eq!(meta["fps"], 30.0);
        assert_eq!(meta["size"], json!([4, 3]));
        assert!(FrameRecorder::open(Path::new("/proc/no-such/dir"), 30.0).is_err());
    }

    #[test]
    fn frames_go_to_a_fifo_as_a_png_stream() {
        let d = tempfile::tempdir().unwrap();
        let fifo = d.path().join("pipe");
        let ok = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            eprintln!("mkfifo not available: skipped");
            return;
        }
        let f2 = fifo.clone();
        let reader = std::thread::spawn(move || std::fs::read(f2).unwrap());
        let mut r = FrameRecorder::open(&fifo, 60.0).unwrap();
        r.write(&img(2, 2, egui::Color32::GREEN)).unwrap();
        r.write(&img(2, 2, egui::Color32::GREEN)).unwrap();
        r.finish().unwrap();
        drop(r);
        let bytes = reader.join().unwrap();
        let sig = [0x89, b'P', b'N', b'G'];
        let n = bytes.windows(4).filter(|w| *w == sig).count();
        assert_eq!(n, 2, "two PNGs in the stream");
    }

    #[test]
    fn png_round_trip_and_capture_files() {
        let d = tempfile::tempdir().unwrap();
        let i = img(3, 2, egui::Color32::from_rgb(1, 2, 3));
        let p = d.path().join("sub/c.png");
        save_capture(&i, Some(&p)).unwrap();
        save_capture(&i, None).unwrap();
        let back = image::open(&p).unwrap().to_rgba8();
        assert_eq!(back.get_pixel(2, 1).0, [1, 2, 3, 255]);
        assert_eq!(color_image(&back), i);
        assert!(save_capture(&i, Some(Path::new("/proc/no-such/x.png"))).is_err());
        let dp = d.path().join("dump.json");
        write_dump(&dp, json!({"a": 1}), &json!({"b": 2})).unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&dp).unwrap()).unwrap();
        assert_eq!(v, json!({"a": 1, "b": 2}));
        assert!(write_dump(Path::new("/proc/no-such/d.json"), json!({}), &json!({})).is_err());
    }

    #[test]
    fn sessions_follow_the_command_line() {
        let d = tempfile::tempdir().unwrap();
        assert!(
            ScriptSession::from_args(&Args::default())
                .unwrap()
                .is_none()
        );
        let script = d.path().join("s.jsonl");
        std::fs::write(&script, "{\"wait\": {\"frames\": 1}}\n").unwrap();
        let a = Args::parse_from([
            "terrane-app",
            "--script",
            script.to_str().unwrap(),
            "--fixed-dt",
            "0.05",
            "--exit-after-script",
            "--record-frames",
            d.path().join("rec").to_str().unwrap(),
        ]);
        let mut s = ScriptSession::from_args(&a).unwrap().unwrap();
        let r = s.runner.as_ref().unwrap();
        assert_eq!(r.clock().dt(), 0.05_f32 as f64);
        assert!(r.options().show_pointer);
        assert_eq!(r.options().name, "s.jsonl");
        assert!(s.recorder.is_some());
        assert!(!s.should_quit());
        s.code = Some(0);
        assert!(s.should_quit());
        s.exit_after_script = false;
        assert!(!s.should_quit());
        s.code = Some(1);
        assert!(s.should_quit(), "a failure always quits");
        s.finish();
        assert!(d.path().join("rec/recording.json").exists());
        let bad = Args::parse_from(["terrane-app", "--script", "/no/such/script.jsonl"]);
        assert!(
            ScriptSession::from_args(&bad)
                .unwrap_err()
                .contains("cannot read")
        );
        let dir = script_out_dir(Path::new("/x/open_fixture.jsonl"));
        if std::env::var_os("TERRANE_SCRIPT_OUT").is_none() {
            assert!(
                dir.ends_with("terrane-scripts/open_fixture"),
                "{}",
                dir.display()
            );
        }
    }
}
