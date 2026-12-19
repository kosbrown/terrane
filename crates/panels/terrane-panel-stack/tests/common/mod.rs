//! Headless tier-A driver for the stack panel's tests (plan 9): the real `AppCore` with the A0
//! shell panels and the stack panel in the editor slot, on an `egui::Context` without wgpu,
//! driven by A2's `ScriptRunner` like a host does.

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
use terrane_panel_stack::StackPanel;

#[path = "../../src/test_nodes.rs"]
pub mod test_nodes;

/// The workspace's `tests/` folder.
pub fn repo_tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests")
}

/// The shell panels with the graph and stack panels in place of their placeholders.
pub fn panels() -> Vec<Box<dyn Panel>> {
    let mut v: Vec<Box<dyn Panel>> = Vec::new();
    for p in shell_panels() {
        if p.id() == PanelId("graph") {
            v.push(Box::new(GraphPanel::new()));
        } else if p.id() == PanelId("stack") {
            v.push(Box::new(StackPanel::new()));
        } else {
            v.push(p);
        }
    }
    v
}

/// A registry with the trial pack (and the test nodes when `test_nodes`).
pub fn registry(test_nodes: bool) -> Registry {
    let mut r = if test_nodes {
        test_nodes::registry()
    } else {
        Registry::new()
    };
    terrane_pack_trial::register(&mut r);
    r
}

/// A core with the stack panel; prefs and autosave in `dir`.
pub fn core(dir: &Path, reg: Registry) -> AppCore {
    let state = AppState::new(Arc::new(reg))
        .with_config_dir(Some(dir.join("config")))
        .with_autosave_dir(dir.join("autosave"));
    AppCore::new(panels(), HostInfo::default()).with_state(state)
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
        name: "stack".into(),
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
    let steps = load_script(path, &vars(out)).expect("script loads");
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
    RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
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
    let gpu = GpuHandles::none();
    let mut h = HostLog::default();
    // a later script on the same context continues the time (egui's time never goes back)
    r.set_time_origin(ctx.input(|i| i.time) + 1.0);
    r.attach(core);
    for _ in 0..max_frames {
        let mut raw = window();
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
                            [1600, 1000],
                            vec![Color32::from_gray(0x12); 1_600_000],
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
