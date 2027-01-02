//! The Debug window in an app core without a GPU: Save report and Copy report give the same clean
//! text, through the file dialog of the desktop; an error gives the reason.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use egui::{Context, Event, PointerButton, RawInput, Rect, pos2, vec2};
use terrane_app_core::action::Action;
use terrane_app_core::core::{AppCore, shell_panels};
use terrane_app_core::ctx::{GpuHandles, HostInfo};
use terrane_app_core::native_dialog::NativeAnswer;
use terrane_app_core::state::AppState;
use terrane_core::graph::NodeDoc;
use terrane_core::registry::Registry;
use terrane_panel_shell::debug::{
    BUILD_LOST, CANCEL, COPY, DebugPanel, FOLDER, LAST_RUN, PANE, RUN_ALL, SAVE,
};
use terrane_ui_kit::hit::HitRegistry;

struct Harness {
    core: AppCore,
    ctx: Context,
    time: f64,
}

impl Harness {
    /// Debug mode is on, in a document of Emma.
    fn new(dir: &Path) -> Self {
        let mut reg = Registry::new();
        terrane_nodes::register_all(&mut reg);
        let mut state = AppState::new(Arc::new(reg))
            .with_config_dir(Some(dir.join("config")))
            .with_autosave_dir(dir.join("autosave"));
        state.log_dir = Some(dir.join("logs"));
        state.doc.project.name = "Emmas Reich".into();
        let mut n = NodeDoc::new("landform.landform");
        n.label = Some("Burg".into());
        state.doc.project.graph.add_node(n);
        state.queue(Action::DebugMode);
        let host = HostInfo {
            native_dialogs: true,
            ..HostInfo::default()
        };
        let mut panels = terrane_panel_sidebar::with_shell(shell_panels());
        panels.extend(terrane_panel_shell::panels());
        panels.retain(|p| p.id().as_str() != PANE);
        panels.push(Box::new(DebugPanel::with_opener(opener(dir))));
        let mut core = AppCore::new(panels, host).with_state(state);
        core.app_mut().prefs.extra.insert(
            terrane_panel_sidebar::about_start::PREF_AT_START.into(),
            serde_json::Value::Bool(false),
        );
        let mut h = Self {
            core,
            ctx: Context::default(),
            time: 0.0,
        };
        (0..4).for_each(|_| drop(h.frame(Vec::new())));
        h
    }

    /// One frame; returns the text that was copied.
    fn frame(&mut self, events: Vec<Event>) -> Option<String> {
        self.time += 0.1;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            events,
            time: Some(self.time),
            ..RawInput::default()
        };
        let core = &mut self.core;
        let mut out = self.ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
        out.textures_delta.clear();
        out.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(t) => Some(t.clone()),
            _ => None,
        })
    }

    /// The texts of a frame, with their places. The part outside the clip area is not seen.
    fn texts(&mut self) -> Vec<(String, Rect, Rect)> {
        self.time += 0.1;
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            time: Some(self.time),
            ..RawInput::default()
        };
        let core = &mut self.core;
        let mut out = self.ctx.run_ui(raw, |ui| core.ui(ui, &GpuHandles::none()));
        out.textures_delta.clear();
        let text = |s: egui::epaint::ClippedShape| match s.shape {
            egui::Shape::Text(t) => Some((
                t.galley.text().to_string(),
                t.visual_bounding_rect(),
                s.clip_rect,
            )),
            _ => None,
        };
        out.shapes.into_iter().filter_map(text).collect()
    }

    fn click(&mut self, label: &str) -> Option<String> {
        let reg = HitRegistry::frame(&self.ctx);
        let entries = reg.all_by_label(label);
        let in_window = entries.iter().find(|e| e.pane.as_deref() == Some(PANE));
        let pos = in_window.or(entries.first()).expect(label).rect.center();
        self.frame(vec![Event::PointerMoved(pos)]);
        let mut copied = None;
        for pressed in [true, false] {
            let event = Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            copied = self.frame(vec![event]).or(copied);
        }
        copied
    }

    /// Turn the wheel over the window.
    fn scroll(&mut self, points: f32) {
        let reg = HitRegistry::frame(&self.ctx);
        let window = reg.all_by_label(PANE)[0].rect.center();
        self.frame(vec![Event::PointerMoved(window)]);
        self.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            source: egui::MouseWheelSource::Unknown,
            delta: vec2(0.0, -points),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
        }]);
        (0..20).for_each(|_| drop(self.frame(Vec::new())));
    }

    /// Save the report to `path`; returns the message.
    fn save(&mut self, path: PathBuf) -> String {
        self.click(SAVE);
        self.frame(Vec::new());
        let request = self.core.take_requests().file_dialog.expect("a dialog");
        assert_eq!(request.title, "Save report");
        assert_eq!(request.name, "terrane-debug-report.txt");
        self.core
            .file_dialog_answer(request.id, NativeAnswer::Chosen(path));
        for _ in 0..200 {
            self.frame(Vec::new());
            if let Some(t) = self.core.toasts().items().last() {
                return t.text.clone();
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("no message");
    }
}

/// A program in place of the file manager: it writes down the folder that it gets.
fn opener(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.join("opener");
    let script = format!("#!/bin/sh\necho \"$@\" >> '{}/opened'\n", dir.display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, PermissionsExt::from_mode(0o700)).unwrap();
    program
}

#[test]
fn show_log_folder_opens_the_folder_of_the_log() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    h.click(FOLDER);
    let mut opened = String::new();
    for _ in 0..500 {
        opened = std::fs::read_to_string(d.path().join("opened")).unwrap_or_default();
        if opened.ends_with('\n') {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let logs = d.path().join("logs");
    assert_eq!(opened, format!("{}\n", logs.display()), "once");
    assert!(logs.join("terrane.log").exists());
}

fn assert_report(text: &str) {
    assert!(text.contains("landform.landform (node 0)"), "{text}");
    for name in ["Emma", "Reich", "Burg"] {
        assert!(!text.contains(name), "{name} in {text}");
    }
}

#[test]
fn the_report_goes_to_the_file_that_the_user_chose() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    // without an extension: the file type adds it
    assert_eq!(
        h.save(d.path().join("for the team")),
        "Saved for the team.txt."
    );
    assert_report(&std::fs::read_to_string(d.path().join("for the team.txt")).unwrap());
}

#[test]
fn the_report_goes_to_the_clipboard() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    assert_report(&h.click(COPY).expect("a text"));
    h.frame(Vec::new());
    assert_eq!(h.core.toasts().items()[0].text, "Report copied.");
}

#[test]
fn a_folder_that_is_not_there_gives_the_reason() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    let message = h.save(d.path().join("no folder/a.txt"));
    assert!(message.starts_with("Cannot save the report: "), "{message}");
    assert!(!message.contains("os error"), "{message}");
}

fn wait(h: &mut Harness, mut done: impl FnMut(&mut Harness) -> bool) {
    for _ in 0..3000 {
        h.frame(Vec::new());
        if done(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("too slow");
}

fn reports(dir: &Path) -> Vec<String> {
    let all = std::fs::read_dir(dir.join("logs")).unwrap().flatten();
    all.filter(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("terrane-crash-report-")
    })
    .map(|e| std::fs::read_to_string(e.path()).unwrap())
    .collect()
}

#[test]
fn a_lost_run_gives_one_message_whose_button_opens_the_folder() {
    let d = tempfile::tempdir().unwrap();
    let logs = d.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(
        logs.join("running-7-7.json"),
        r#"{"version":"1.2.8","pid":7}"#,
    )
    .unwrap();
    let mut h = Harness::new(d.path());
    h.core.app_mut().look_for_last_run();
    wait(&mut h, |h| !h.core.toasts().items().is_empty());
    assert_eq!(h.core.toasts().items()[0].text, LAST_RUN);
    assert_eq!(reports(d.path()).len(), 1);
    let toast = h.core.toasts().items()[0].id;
    // the message gets its place in its first frames
    (0..5).for_each(|_| drop(h.frame(Vec::new())));
    // the button of the message, not the one of the window
    let reg = HitRegistry::frame(&h.ctx);
    let all = reg.all_by_label(FOLDER);
    let x = |r: egui::Rect| r.center().x;
    let button = all.iter().max_by(|a, b| x(a.rect).total_cmp(&x(b.rect)));
    let pos = button.expect("a button").rect.center();
    for pressed in [true, false] {
        h.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }
    let opened = d.path().join("opened");
    wait(&mut h, |_| opened.exists());
    assert!(h.core.toasts().items().iter().all(|t| t.id != toast));
}

#[test]
fn a_lost_build_gives_a_report_of_the_whole_app() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    let debug = h.core.app_mut().debug.as_mut().unwrap();
    debug.build_ended(&terrane_app_core::debug::last_run::BuildEnd {
        signal: Some(9),
        code: None,
        report: "Terrane build report".into(),
    });
    wait(&mut h, |h| !h.core.toasts().items().is_empty());
    assert_eq!(h.core.toasts().items()[0].text, BUILD_LOST);
    let all = reports(d.path());
    assert_eq!(all.len(), 1);
    assert!(all[0].starts_with("Terrane build report\n\nThe app\n"));
    assert_report(&all[0]);
}

#[test]
fn a_check_starts_and_stops_with_the_buttons() {
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    let board = h.core.app().debug.as_ref().unwrap().check.clone();
    let shown = |h: &Harness, label: &str| {
        let reg = HitRegistry::frame(&h.ctx);
        !reg.all_by_label(label).is_empty()
    };
    h.scroll(5000.0);
    assert!(shown(&h, RUN_ALL) && shown(&h, "Everything"));
    h.click("Everything");
    wait(&mut h, |h| {
        h.scroll(5000.0);
        board.now().is_some() && shown(h, CANCEL)
    });
    h.click(CANCEL);
    wait(&mut h, |_| !board.is_running());
    wait(&mut h, |h| shown(h, RUN_ALL));
}

#[test]
fn a_table_with_three_sizes_fits_into_the_window() {
    use terrane_core::perf_check::{CheckResult, End, NodeTime, SizeRun};
    let d = tempfile::tempdir().unwrap();
    let mut h = Harness::new(d.path());
    let node = |id, label: &str| NodeTime {
        id: terrane_core::graph::NodeId(id),
        label: label.into(),
        ms: 123_400.0,
        gpu: false,
    };
    let run = |res| SizeRun {
        res,
        end: End::Done,
        total_ms: 1_234_000.0,
        highest: 11_500 << 20,
        nodes: vec![node(1, "Hydraulic Erosion"), node(2, "Mineral Deposits")],
    };
    let board = h.core.app().debug.as_ref().unwrap().check.clone();
    board.results().push(CheckResult {
        name: "Everything",
        runs: [512, 1024, 2048].map(run).to_vec(),
    });
    h.scroll(5000.0);
    let texts = h.texts();
    let cpu: Vec<_> = texts.iter().filter(|(t, ..)| t == "CPU").collect();
    assert_eq!(cpu.len(), 2, "{texts:?}");
    for (_, text, seen) in cpu {
        assert!(text.max.x <= seen.max.x, "{text:?} in {seen:?}");
    }
}
