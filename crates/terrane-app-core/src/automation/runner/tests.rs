//! Runner tests on a headless egui context with the real `AppCore` (no wgpu): the tier-A path
//! of panel crates (plan 9).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, ColorImage, Context, Event, Modifiers, RawInput, Rect, pos2, vec2};
use serde_json::{Value, json};
use terrane_core::registry::Registry;

use super::*;
use crate::automation::script::{Vars, parse_script};
use crate::ctx::{GpuHandles, HostInfo};
use crate::state::AppState;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

fn core(autosave: &Path) -> AppCore {
    let mut r = Registry::new();
    terrane_pack_trial::register(&mut r);
    let state = AppState::new(Arc::new(r)).with_autosave_dir(autosave.to_path_buf());
    AppCore::shell(HostInfo::default()).with_state(state)
}

fn runner(text: &str, out: &Path) -> ScriptRunner {
    let mut vars = Vars::new();
    vars.set("fixtures", fixtures().display().to_string());
    let steps = parse_script(text, &vars).expect("script parses");
    ScriptRunner::new(
        steps,
        RunnerOptions {
            name: "test".into(),
            out_dir: out.to_path_buf(),
            dt: 0.02,
            show_pointer: true,
        },
    )
}

/// What a fake host did.
#[derive(Debug, Default)]
struct HostLog {
    captures: Vec<Option<PathBuf>>,
    dumps: Vec<(PathBuf, Value)>,
    log: Vec<String>,
    frames: u32,
}

/// Drive `r` like a host does, with captures answered by an image of `fill`.
fn drive(
    ctx: &Context,
    core: &mut AppCore,
    r: &mut ScriptRunner,
    fill: Color32,
    max_frames: u32,
) -> (i32, HostLog) {
    let gpu = GpuHandles::none();
    let mut h = HostLog::default();
    r.attach(core);
    for _ in 0..max_frames {
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            ..Default::default()
        };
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
                    HostCommand::Capture { save } => {
                        h.captures.push(save);
                        r.on_capture(Ok(ColorImage::new([1600, 1000], vec![fill; 1_600_000])));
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
    panic!("script did not finish in {max_frames} frames: {:?}", h.log);
}

#[test]
fn a_script_on_a_fixture_passes_in_the_headless_tier() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path());
    let script = r##"
{"caption": "Open the landscape fixture"}
{"action": "file.open_path", "args": {"path": "${fixtures}/trial-landscape.terrane"}}
{"wait": {"until": {"state": "/doc/nodes", "eq": 10}}, "timeout": 30}
{"wait": {"idle": true}, "timeout": 60}
{"assert": {"state": "/title", "eq": "Trial landscape - Terrane"}}
{"assert": {"label": "viewport"}}
{"key": "Ctrl+A"}
{"assert": {"state": "/selection/nodes", "contains": 1}}
{"click": {"label": "Edit", "role": "menu_button"}}
{"wait": {"until": {"label": "Delete", "role": "menu_item"}}, "timeout": 5}
{"click": {"label": "Delete", "role": "menu_item"}}
{"assert": {"state": "/doc/nodes", "eq": 0}}
{"assert": {"state": "/doc/dirty", "eq": true}}
{"key": "Ctrl+Z"}
{"assert": {"all": [{"state": "/doc/nodes", "eq": 10}, {"state": "/history/can_redo", "eq": true}]}}
{"click": {"label": "Stack", "role": "button"}}
{"assert": {"state": "/tabs/editor", "eq": "stack"}}
{"wait": {"seconds": 0.1}}
{"screenshot": "shot.png"}
{"dump_ui": "ui.json"}
{"assert": {"pixel": {"pane": "viewport"}, "eq": "#102030"}}
"##;
    let mut r = runner(script, d.path());
    let (code, h) = drive(
        &ctx,
        &mut c,
        &mut r,
        Color32::from_rgb(0x10, 0x20, 0x30),
        5000,
    );
    assert_eq!(code, 0, "{:#?}", h.log);
    assert!(r.failure().is_none());
    assert!(
        h.log.iter().any(|l| l.contains("steps passed")),
        "{:?}",
        h.log
    );
    assert!(
        h.log
            .iter()
            .any(|l| l == "caption: Open the landscape fixture")
    );
    assert_eq!(h.captures[0], Some(d.path().join("shot.png")));
    assert_eq!(h.captures.len(), 2, "screenshot + pixel check");
    let (p, dump) = &h.dumps[0];
    assert_eq!(p, &d.path().join("ui.json"));
    assert!(dump["hit"].as_array().is_some_and(|a| !a.is_empty()));
    assert_eq!(dump["script"]["state"]["doc"]["nodes"], 10);
    // the virtual clock: the last frame ran at (frames - 1) x dt, whatever the wall clock did
    let frames = r.clock().frame();
    assert_eq!(frames, u64::from(h.frames));
    assert!((c.app().clock() - (frames - 1) as f64 * 0.02).abs() < 1e-9);
}

#[test]
fn a_failing_assert_ends_with_code_1_failure_png_and_the_ui_dump() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path());
    let script = r##"{"wait": {"frames": 2}}
{"assert": {"state": "/doc/nodes", "eq": 99}}
{"wait": {"frames": 2}}
"##;
    let mut r = runner(script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, Color32::BLACK, 100);
    assert_eq!(code, 1);
    let f = r.failure().expect("failure").clone();
    assert_eq!(f.line, 2);
    assert_eq!(f.step, "assert");
    assert!(
        f.message.contains("state /doc/nodes is 0, expected = 99"),
        "{}",
        f.message
    );
    assert_eq!(h.captures, vec![Some(d.path().join("failure.png"))]);
    let (p, dump) = &h.dumps[0];
    assert_eq!(p, &d.path().join("failure.json"));
    assert_eq!(dump["script"]["failure"]["line"], 2);
    assert!(dump["hit"].as_array().is_some_and(|a| !a.is_empty()));
    assert!(dump["script"]["state"]["doc"].is_object());
    assert!(h.log.iter().any(|l| l.contains("FAILED")));
    assert_eq!(r.finished(), Some(1));
}

#[test]
fn missing_and_disabled_targets_fail_after_retrying() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path());
    let mut r = runner(r##"{"click": {"label": "No such button"}}"##, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, Color32::BLACK, 200);
    assert_eq!(code, 1);
    assert!(
        h.frames > TARGET_RETRY_FRAMES,
        "retried for {} frames",
        h.frames
    );
    assert!(
        r.failure()
            .unwrap()
            .message
            .contains("no entry labelled \"No such button\"")
    );

    // "Select all" is greyed out in an empty document
    let mut c = core(d.path());
    let script = r##"{"click": {"label": "Edit", "role": "menu_button"}}
{"wait": {"until": {"label": "Select all"}}, "timeout": 5}
{"assert": {"target": {"label": "Select all"}, "enabled": false}}
{"click": {"label": "Select all"}}"##;
    let mut r = runner(script, d.path());
    let (code, _) = drive(&ctx, &mut c, &mut r, Color32::BLACK, 200);
    assert_eq!(code, 1);
    let f = r.failure().unwrap();
    assert_eq!(f.line, 4);
    assert!(f.message.contains("disabled"), "{}", f.message);
}

#[test]
fn a_click_waits_for_a_new_dialog_to_be_enabled() {
    // The file dialog's first frame is egui's invisible sizing pass, where its buttons register
    // as disabled; a click right after the dialog appeared must wait for the real frame.
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path());
    let script = r##"{"key": "Ctrl+O"}
{"wait": {"until": {"label": "Cancel", "role": "button"}}, "timeout": 5}
{"click": {"label": "Cancel", "role": "button"}}
{"wait": {"frames": 2}}
{"assert": {"not": {"label": "Parent folder"}}}"##;
    let mut r = runner(script, d.path());
    let (code, h) = drive(&ctx, &mut c, &mut r, Color32::BLACK, 200);
    assert_eq!(code, 0, "{:?} {:?}", r.failure(), h.log);
}

#[test]
fn waits_time_out_on_the_wall_clock_and_actions_report_refusals() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path());
    let mut r = runner(
        r##"{"wait": {"until": {"state": "/doc/nodes", "gt": 5}}, "timeout": 0.2}"##,
        d.path(),
    );
    let (code, _) = drive(&ctx, &mut c, &mut r, Color32::BLACK, 100_000);
    assert_eq!(code, 1);
    assert!(r.failure().unwrap().message.starts_with("timed out"));

    for (script, word) in [
        (r##"{"action": "no.such_action"}"##, "no.such_action"),
        (r##"{"action": "graph.view_node"}"##, "needs the argument"),
        (r##"{"action": "edit.settings"}"##, "Not available yet"),
        (
            r##"{"assert": {"pixel": {"pos": [1, 1]}, "ne": "#000000"}}"##,
            "expected anything but #000000",
        ),
        (
            r##"{"assert": {"pixel": {"pos": [5000, 1]}, "eq": "#000000"}}"##,
            "outside",
        ),
        (r##"{"assert": {"not": {"label": "viewport"}}}"##, "negated"),
        (
            r##"{"assert": {"any": [{"state": "/doc/nodes", "eq": 1}, {"label": "Nope"}]}}"##,
            "none holds",
        ),
        (
            r##"{"assert": {"target": {"label": "viewport"}, "exists": false}}"##,
            "exists",
        ),
        (
            r##"{"assert": {"target": {"label": "viewport"}, "value": "x"}}"##,
            "value",
        ),
    ] {
        let mut c = core(d.path());
        let mut r = runner(script, d.path());
        let (code, _) = drive(&ctx, &mut c, &mut r, Color32::BLACK, 200);
        assert_eq!(code, 1, "{script}");
        let m = &r.failure().unwrap().message;
        assert!(m.contains(word), "{script}: {m}");
    }
}

#[test]
fn injected_events_follow_the_step_kinds() {
    let d = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut c = core(d.path());
    let gpu = GpuHandles::none();
    let frame = |c: &mut AppCore, raw: RawInput| {
        let mut out = ctx.run_ui(raw, |ui| c.ui(ui, &gpu));
        out.textures_delta.clear();
    };
    let script = r##"{"drag": {"from": {"pos": [10, 10]}, "to": {"pos": [50, 10]}, "steps": 4, "modifiers": ["shift"]}}
{"scroll": {"at": {"pos": [20, 30]}, "delta": [0, -120]}}
{"type": "abc"}
{"key": "Ctrl+C"}
{"key": "Ctrl+Shift+Z"}
{"click": {"pos": [5, 6]}, "count": 2, "button": "secondary", "modifiers": ["alt"]}"##;
    let mut r = runner(script, d.path());
    r.attach(&mut c);
    r.set_time_origin(f64::NAN);
    r.set_time_origin(1.5);
    let mut all: Vec<Vec<Event>> = Vec::new();
    for _ in 0..60 {
        let mut raw = RawInput::default();
        r.before_frame(&mut raw);
        assert_eq!(raw.time, Some(1.5 + r.clock().now()));
        assert!(raw.focused);
        all.push(raw.events.clone());
        frame(&mut c, raw);
        r.after_frame(&ctx, &mut c);
        let _ = r.take_commands();
        if r.finished().is_some() {
            break;
        }
    }
    assert_eq!(r.finished(), Some(0), "{:?}", r.take_log());
    let flat: Vec<Event> = all.into_iter().flatten().collect();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    let presses: Vec<_> = flat
        .iter()
        .filter_map(|e| match e {
            Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            } => Some((*pos, *button, *pressed, *modifiers)),
            _ => None,
        })
        .collect();
    assert_eq!(
        presses[0],
        (pos2(10.0, 10.0), egui::PointerButton::Primary, true, shift)
    );
    assert_eq!(
        presses[1],
        (pos2(50.0, 10.0), egui::PointerButton::Primary, false, shift)
    );
    let moves: Vec<_> = flat
        .iter()
        .filter_map(|e| match e {
            Event::PointerMoved(p) => Some(*p),
            _ => None,
        })
        .collect();
    assert_eq!(
        &moves[..5],
        &[
            pos2(10.0, 10.0),
            pos2(20.0, 10.0),
            pos2(30.0, 10.0),
            pos2(40.0, 10.0),
            pos2(50.0, 10.0)
        ]
    );
    assert!(
        flat.iter()
            .any(|e| matches!(e, Event::MouseWheel { delta, .. } if *delta == vec2(0.0, -120.0)))
    );
    assert!(flat.contains(&Event::Text("abc".into())));
    assert!(flat.contains(&Event::Copy), "Ctrl+C is a copy event");
    assert!(flat.iter().any(|e| matches!(e, Event::Key { key: egui::Key::Z, pressed: true, modifiers, .. } if modifiers.ctrl && modifiers.shift)));
    // the double right click: two presses and two releases with Alt
    let right: Vec<_> = presses
        .iter()
        .filter(|p| p.1 == egui::PointerButton::Secondary)
        .collect();
    assert_eq!(right.len(), 4);
    assert!(right.iter().all(|p| p.0 == pos2(5.0, 6.0) && p.3.alt));
}

#[test]
fn state_json_has_the_documented_keys_and_panel_probes() {
    let d = tempfile::tempdir().unwrap();
    let mut c = core(d.path());
    c.extensions()
        .get_or_default::<ScriptProbes>()
        .set("graph", json!({"zoom": 2}));
    let s = state_json(&mut c, true);
    for p in [
        "/title",
        "/frames",
        "/clock",
        "/idle",
        "/doc/nodes",
        "/doc/dirty",
        "/selection/nodes",
        "/history/can_undo",
        "/ui/editor_tab",
        "/ui/tool",
        "/tabs/editor",
        "/toasts",
        "/preview/idle",
        "/panels/graph/zoom",
    ] {
        assert!(s.pointer(p).is_some(), "{p} in {s:#}");
    }
    assert_eq!(s["ui"]["tool"], "navigate");
    assert!(is_idle(c.app()));
    assert!(json_eq(&json!(10), &json!(10.0)));
    assert!(compare_value("/x", Some(&json!({"a": 1})), &Compare::Contains(json!("a"))).is_ok());
    assert!(compare_value("/x", None, &Compare::Exists(false)).is_ok());
    assert!(compare_value("/x", Some(&json!(3)), &Compare::Le(3.0)).is_ok());
    assert!(compare_value("/x", Some(&json!(3)), &Compare::Lt(3.0)).is_err());
    assert!(compare_value("/x", Some(&json!("ab")), &Compare::Ne(json!("ab"))).is_err());
}

#[test]
fn host_errors_fail_the_script_and_debug_and_options_are_readable() {
    let d = tempfile::tempdir().unwrap();
    let mut r = runner(r##"{"wait": {"frames": 1}}"##, d.path());
    assert!(format!("{r:?}").contains("ScriptRunner"));
    assert_eq!(r.options().name, "test");
    assert_eq!(r.step_index(), 0);
    assert!(!r.is_waiting());
    r.host_error("cannot write x");
    assert_eq!(r.failure().unwrap().message, "cannot write x");
    assert_eq!(
        r.take_commands(),
        vec![HostCommand::Capture {
            save: Some(d.path().join("failure.png"))
        }]
    );
    r.on_capture(Err("no renderer".into()));
    let cmds = r.take_commands();
    assert!(matches!(&cmds[0], HostCommand::DumpUi { path, .. } if path.ends_with("failure.json")));
    assert_eq!(cmds[1], HostCommand::Finished { code: 1 });
    assert!(
        r.take_log()
            .iter()
            .any(|l| l.contains("failure.png not written"))
    );
    // a second error after the end is only logged
    r.host_error("late");
    assert_eq!(r.take_log(), vec!["late".to_string()]);
    assert_eq!(
        RunnerOptions::default().dt,
        crate::automation::clock::DEFAULT_DT
    );
}

#[test]
fn golden_conditions_compare_the_pane_with_a_png() {
    use crate::automation::golden::{BLESS_ENV, bless_requested, read_png, write_png};
    use crate::automation::script::parse_condition;
    if bless_requested() {
        eprintln!("{BLESS_ENV} is set: the comparison is not tested");
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("out");
    let ctx = Context::default();
    let fill = Color32::from_rgb(0x30, 0x60, 0x90);
    let golden = d.path().join("golden/view.png");
    let script = |g: &Path, extra: &str| {
        format!(
            r#"{{"assert": {{"golden": "{}", "pane": "viewport"{extra}}}}}"#,
            g.display()
        )
    };
    let run = |text: &str| {
        let home = tempfile::tempdir().unwrap();
        let mut c = core(home.path());
        let text = format!("{{\"wait\": {{\"frames\": 3}}}}\n{text}");
        let mut r = runner(&text, &out);
        let (code, h) = drive(&ctx, &mut c, &mut r, fill, 400);
        (code, r.failure().map(|f| f.message.clone()), h)
    };
    // no golden yet: fails, says how to write it, keeps the pane's image
    let (code, msg, h) = run(&script(&golden, ""));
    assert_eq!(code, 1);
    assert!(msg.as_deref().unwrap_or("").contains(BLESS_ENV), "{msg:?}");
    assert_eq!(h.captures.len(), 2, "the comparison and failure.png");
    let actual = read_png(&out.join("view.actual.png")).unwrap();
    let [w, h] = actual.resolution();
    assert!(
        w > 100 && h > 100 && w < 1600 && h < 1000,
        "the viewport pane: {w} x {h}"
    );
    assert!(actual.pixels().iter().all(|p| *p == fill));
    // the pane's image as the golden: passes (also as a wait condition)
    std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
    std::fs::copy(out.join("view.actual.png"), &golden).unwrap();
    let (code, msg, _) = run(&script(&golden, ""));
    assert_eq!(code, 0, "{msg:?}");
    let wait = format!(
        r#"{{"wait": {{"until": {{"golden": "{}", "pane": "viewport"}}}}, "timeout": 5}}"#,
        golden.display()
    );
    let (code, msg, _) = run(&wait);
    assert_eq!(code, 0, "{msg:?}");
    // another colour: fails with the count; within a wide tolerance it passes
    let other = d.path().join("golden/other.png");
    let shifted = Color32::from_rgb(0x30, 0x60, 0xa0);
    write_png(&other, &ColorImage::new([w, h], vec![shifted; w * h])).unwrap();
    let (code, msg, _) = run(&script(&other, ""));
    assert_eq!(code, 1);
    assert!(
        msg.as_deref().unwrap_or("").contains("pixels differ"),
        "{msg:?}"
    );
    assert!(out.join("other.actual.png").is_file());
    let (code, msg, _) = run(&script(&other, r#", "tolerance": 16"#));
    assert_eq!(code, 0, "{msg:?}");
    // without a pane: the whole frame
    let whole = d.path().join("golden/whole.png");
    write_png(
        &whole,
        &ColorImage::new([1600, 1000], vec![fill; 1_600_000]),
    )
    .unwrap();
    let (code, msg, _) = run(&format!(
        r#"{{"assert": {{"golden": "{}"}}}}"#,
        whole.display()
    ));
    assert_eq!(code, 0, "{msg:?}");
    // a pane that is not on screen
    let (code, msg, _) = run(&format!(
        r#"{{"assert": {{"golden": "{}", "pane": "nowhere"}}}}"#,
        whole.display()
    ));
    assert_eq!(code, 1);
    assert!(msg.as_deref().unwrap_or("").contains("no pane"), "{msg:?}");
    // parsing
    let c = parse_condition(&json!({"golden": "a.png", "pane": "viewport", "max_differ": 0.02}));
    assert!(matches!(
        c,
        Ok(Condition::Golden { tolerance: 12, max_differ, pane: Some(_), .. }) if max_differ == 0.02
    ));
    for bad in [
        json!({"golden": ""}),
        json!({"golden": 3}),
        json!({"golden": "a.png", "pane": 1}),
        json!({"golden": "a.png", "tolerance": 300}),
        json!({"golden": "a.png", "max_differ": 2.0}),
        json!({"golden": "a.png", "eq": "#000000"}),
    ] {
        assert!(parse_condition(&bad).is_err(), "{bad}");
    }
}
