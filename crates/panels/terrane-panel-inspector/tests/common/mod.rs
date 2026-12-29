//! Headless tier-A driver for the inspector's tests (plan 9): the real `AppCore` with the A0
//! shell panels and the inspector in the inspector slot, on an `egui::Context` without wgpu,
//! driven by A2's `ScriptRunner` like a host does (a copy of the graph panel's driver), plus
//! pointer helpers that click hit-registry entries by label.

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
use terrane_panel_inspector::InspectorPanel;
use terrane_ui_kit::hit::{HitEntry, HitRegistry, HitRole};

/// The workspace's `tests/` folder.
pub fn repo_tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests")
}

/// The shell panels with the inspector in place of the shell's inspector.
pub fn panels() -> Vec<Box<dyn Panel>> {
    let mut v: Vec<Box<dyn Panel>> = Vec::new();
    for p in shell_panels() {
        if p.id() == PanelId("inspector") {
            v.push(Box::new(InspectorPanel::new()));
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

/// A core with the inspector; prefs and autosave in `dir`.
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
        name: "inspector".into(),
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

/// Frames until the app is idle (no preview, action or file job) and two more.
pub fn settle(ctx: &Context, core: &mut AppCore) {
    for _ in 0..3 {
        frame(ctx, core, window());
        assert!(
            core.app_mut()
                .run_until_idle(std::time::Duration::from_secs(30)),
            "the app went idle"
        );
    }
    frame(ctx, core, window());
    frame(ctx, core, window());
}

/// The inspector's probe of the last frame.
pub fn probe(core: &mut AppCore) -> Value {
    core.extensions()
        .get::<terrane_app_core::automation::probes::ScriptProbes>()
        .and_then(|p| p.get("inspector").cloned())
        .unwrap_or(Value::Null)
}

/// The hit entries of the last frame inside the inspector pane.
pub fn inspector_entries(ctx: &Context) -> Vec<HitEntry> {
    let reg = HitRegistry::frame(ctx);
    let Some(pane) = reg.pane("inspector").map(|p| p.rect) else {
        return Vec::new();
    };
    reg.entries()
        .iter()
        .filter(|e| pane.intersects(e.rect) && e.role != HitRole::Pane)
        .cloned()
        .collect()
}

/// The entry labelled `label` (the last registered, like scripts).
pub fn entry(ctx: &Context, label: &str) -> Option<HitEntry> {
    HitRegistry::frame(ctx)
        .entries()
        .iter()
        .rev()
        .find(|e| e.label == label)
        .cloned()
}

/// Click the entry labelled `label`; panics when there is none.
pub fn click(ctx: &Context, core: &mut AppCore, label: &str) {
    let Some(e) = entry(ctx, label) else {
        let all: Vec<String> = HitRegistry::frame(ctx)
            .entries()
            .iter()
            .map(|e| e.label.clone())
            .collect();
        panic!("no entry `{label}` in {all:?}");
    };
    click_at(ctx, core, e.center());
}

/// Click at a screen position.
pub fn click_at(ctx: &Context, core: &mut AppCore, at: egui::Pos2) {
    press_at(ctx, core, at, egui::PointerButton::Primary);
}

/// Right-click the entry labelled `label` with the role `role`.
pub fn right_click(ctx: &Context, core: &mut AppCore, label: &str, role: HitRole) {
    let e = HitRegistry::frame(ctx)
        .entries()
        .iter()
        .rev()
        .find(|e| e.label == label && e.role == role)
        .cloned()
        .unwrap_or_else(|| panic!("no {role:?} entry `{label}`"));
    press_at(ctx, core, e.center(), egui::PointerButton::Secondary);
}

/// Type `text` into the focused widget, then press Enter.
pub fn type_text(ctx: &Context, core: &mut AppCore, text: &str) {
    use egui::{Event, Key, Modifiers};
    for events in [
        vec![Event::Text(text.into())],
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        }],
        vec![Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::default(),
        }],
        vec![],
    ] {
        let mut raw = window();
        raw.events = events;
        frame(ctx, core, raw);
    }
}

/// Move the pointer to a screen position, then press and release `button`.
pub fn press_at(ctx: &Context, core: &mut AppCore, at: egui::Pos2, button: egui::PointerButton) {
    let mut raw = window();
    raw.events = vec![egui::Event::PointerMoved(at)];
    frame(ctx, core, raw);
    press_here(ctx, core, at, button);
}

/// Press and release `button` at `at`, where the pointer is.
pub fn press_here(ctx: &Context, core: &mut AppCore, at: egui::Pos2, button: egui::PointerButton) {
    use egui::{Event, Modifiers};
    let ev = |pressed| Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: Modifiers::default(),
    };
    for events in [vec![ev(true)], vec![ev(false)], vec![]] {
        let mut raw = window();
        raw.events = events;
        frame(ctx, core, raw);
    }
}
