//! Headless tier-A driver for the colour library's tests (plan 9): the real `AppCore` with the A0
//! shell panels, A6's toolbar, sidebar (with this crate's Colors tab) and status bar, and the
//! graph panel (A3) in the editor slot, on an `egui::Context` without wgpu, driven by A2's
//! `ScriptRunner` like a host does. (Adapted from the sidebar's driver.)

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, ColorImage, Context, RawInput, Rect, pos2, vec2};
use serde_json::Value;
use terrane_app_core::automation::script::{Vars, load_script, parse_script};
use terrane_app_core::automation::{HostCommand, RunnerOptions, ScriptRunner};
use terrane_app_core::core::{AppCore, shell_panels};
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::panel::{Panel, PanelId};
use terrane_app_core::state::AppState;
use terrane_core::registry::Registry;
use terrane_panel_graph::GraphPanel;

/// The workspace's `tests/` folder.
pub fn repo_tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests")
}

/// The shell panels with the sidebar (Colors tab with its palettes in `dir`) and the graph panel
/// in place of the look-alikes.
pub fn panels(dir: &Path) -> Vec<Box<dyn Panel>> {
    let mut v: Vec<Box<dyn Panel>> = Vec::new();
    let tab = terrane_panel_colors::ColorsTab::with_store_dir(Some(palette_dir(dir)));
    let shell = terrane_panel_sidebar::with_shell(shell_panels());
    for p in terrane_panel_colors::with_colors_tab(shell, tab) {
        if p.id() == PanelId("graph") {
            v.push(Box::new(GraphPanel::new()));
        } else {
            v.push(p);
        }
    }
    v
}

/// A registry with the trial pack.
pub fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_pack_trial::register(&mut r);
    r
}

/// The user palette folder of a test folder.
pub fn palette_dir(dir: &Path) -> PathBuf {
    dir.join("data/terrane/palettes")
}

/// A core with the graph panel; prefs, autosave and user palettes in `dir`; no Welcome sheet.
pub fn core(dir: &Path, reg: Registry) -> AppCore {
    let mut state = AppState::new(Arc::new(reg))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    state.prefs.extra.insert(
        terrane_panel_sidebar::about_start::PREF_AT_START.into(),
        serde_json::Value::Bool(false),
    );
    AppCore::new(panels(dir), HostInfo::default()).with_state(state)
}

/// Script variables: `fixtures` and `out`.
pub fn vars(out: &Path) -> Vars {
    let mut v = Vars::new();
    v.set(
        "fixtures",
        repo_tests().join("fixtures").display().to_string(),
    );
    v.set("out", out.display().to_string());
    v
}

fn options(out: &Path) -> RunnerOptions {
    RunnerOptions {
        name: "colors".into(),
        out_dir: out.to_path_buf(),
        dt: 1.0 / 60.0,
        show_pointer: false,
    }
}

/// A runner for script text.
pub fn runner(text: &str, out: &Path) -> ScriptRunner {
    let steps = parse_script(text, &vars(out)).expect("script parses");
    ScriptRunner::new(steps, options(out))
}

/// A runner for a script file.
pub fn runner_file(path: &Path, out: &Path) -> ScriptRunner {
    let mut v = Vars::for_script(path, out);
    v.set(
        "fixtures",
        repo_tests().join("fixtures").display().to_string(),
    );
    let steps = load_script(path, &v).expect("script loads");
    ScriptRunner::new(steps, options(out))
}

/// What the fake host did.
#[derive(Debug, Default)]
pub struct HostLog {
    pub captures: usize,
    pub dumps: Vec<(PathBuf, Value)>,
    pub log: Vec<String>,
    pub frames: u32,
}

/// One frame of the core without a script.
pub fn frame(ctx: &Context, core: &mut AppCore, raw: RawInput) {
    let gpu = GpuHandles::none();
    let mut out = ctx.run_ui(raw, |ui| core.ui(ui, &gpu));
    out.textures_delta.clear();
}

/// The window input of a 1600 x 1000 window.
pub fn window() -> RawInput {
    window_of(1600.0, 1000.0)
}

/// The window input of a `w` x `h` window.
pub fn window_of(w: f32, h: f32) -> RawInput {
    RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))),
        ..Default::default()
    }
}

/// Drive `r` like a host; captures are answered by a grey image. Returns the exit code.
pub fn drive(
    ctx: &Context,
    core: &mut AppCore,
    r: &mut ScriptRunner,
    max_frames: u32,
) -> (i32, HostLog) {
    drive_at(ctx, core, r, max_frames, (1600.0, 1000.0))
}

/// [`drive`] in a `w` x `h` window.
pub fn drive_at(
    ctx: &Context,
    core: &mut AppCore,
    r: &mut ScriptRunner,
    max_frames: u32,
    (w, hgt): (f32, f32),
) -> (i32, HostLog) {
    let gpu = GpuHandles::none();
    let mut h = HostLog::default();
    // a later script on the same context continues the time (egui's time never goes back)
    r.set_time_origin(ctx.input(|i| i.time) + 1.0);
    r.attach(core);
    for _ in 0..max_frames {
        let mut raw = window_of(w, hgt);
        r.before_frame(&mut raw);
        let mut out = ctx.run_ui(raw, |ui| {
            core.ui(ui, &gpu);
            r.paint(ui.ctx());
        });
        out.textures_delta.clear();
        h.frames += 1;
        r.after_frame(ctx, core);
        loop {
            let cmds = r.take_commands();
            if cmds.is_empty() {
                break;
            }
            for c in cmds {
                match c {
                    HostCommand::Capture { .. } => {
                        h.captures += 1;
                        r.on_capture(Ok(ColorImage::new(
                            [w as usize, hgt as usize],
                            vec![Color32::from_gray(0x12); (w * hgt) as usize],
                        )));
                    }
                    HostCommand::DumpUi { path, extra } => {
                        let mut v = core.dump_ui(ctx, &gpu);
                        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
                            o.extend(e.clone());
                        }
                        h.dumps.push((path, v));
                    }
                    HostCommand::Finished { code } => {
                        h.log.extend(r.take_log());
                        return (code, h);
                    }
                }
            }
        }
        h.log.extend(r.take_log());
        if r.is_waiting() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    panic!("script did not finish in {max_frames} frames: {:#?}", h.log);
}
