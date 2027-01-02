use std::path::{Path, PathBuf};

use terrane_core::graph::NodeDoc;
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;

use super::*;
use crate::action::Action;
use crate::ctx::HostInfo;
use crate::state::document::Document;

const WAIT: Duration = Duration::from_secs(60);

fn app(dir: &Path) -> AppState {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut s = AppState::new(Arc::new(r));
    s.log_dir = Some(dir.join("logs"));
    s
}

/// An Import node whose file is not there, in a document full of private names.
fn private_document() -> Document {
    let mut project = Project::new("Emmas Reich");
    let mut n = NodeDoc::new("import.import_heightmap");
    n.label = Some("Omas Garten".into());
    n.note = Some("ask Bernd".into());
    let file = "/home/emma/Geheime Karten/burg.png";
    n.params.set("file", ParamValue::FilePath(file.into()));
    project.graph.add_node(n);
    let path = PathBuf::from("/home/emma/Projekte/reich.terrane");
    Document::from_project(project, Some(path))
}

const PRIVATE: [&str; 8] = [
    "emma", "reich", "omas", "garten", "bernd", "geheim", "burg", "projekte",
];

fn frame(s: &mut AppState, toasts: &[Toast]) {
    s.debug_frame(toasts, &GpuHandles::none(), 4.0);
}

fn import_type(s: &AppState) -> String {
    let import = |t: &&str| t.starts_with("import.");
    let all = s.registry().iter().map(|n| n.spec().type_id);
    let takes_file = |t: &str| {
        let spec = s.registry().spec(t);
        spec.is_some_and(|s| s.params.iter().any(|p| p.id == "file"))
    };
    let mut found = all.filter(import).filter(|t| takes_file(t));
    found.next().expect("an Import node").to_string()
}

/// The private document, calculated.
fn failed(dir: &Path) -> AppState {
    let mut s = app(dir);
    s.set_debug(true);
    let mut doc = private_document();
    let t = import_type(&s);
    doc.project
        .graph
        .nodes
        .values_mut()
        .for_each(|n| n.type_id = t.clone());
    let id = *doc.project.graph.nodes.keys().next().expect("a node");
    s.replace_document(doc);
    s.viewed = s.output_port(id);
    assert!(s.run_until_idle(WAIT));
    frame(&mut s, &[]);
    s
}

fn report_of(s: &mut AppState) -> String {
    let window = report::Window::default();
    report::text(s, &GpuHandles::none(), &HostInfo::default(), window)
}

fn assert_clean(text: &str) {
    let low = text.to_lowercase();
    for name in PRIVATE {
        assert!(!low.contains(name), "{name} in\n{text}");
    }
}

#[test]
fn the_report_and_the_log_have_the_cause_and_no_private_name() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = failed(d.path());
    let t = import_type(&s);
    s.queue(Action::Undo);
    s.end_frame();
    let mut toasts = terrane_ui_kit::widgets::toast::Toasts::new();
    toasts.push(
        Status::Error,
        "Cannot save /home/emma/Neue Karte.png: Permission denied",
    );
    toasts.push(Status::Ok, "Saved burg 2.png.");
    frame(&mut s, toasts.items());

    let text = report_of(&mut s);
    assert_clean(&text);
    assert!(text.starts_with(report::READ_FIRST), "{text}");
    assert!(
        !text.contains("isses"),
        "no number that is not true\n{text}"
    );
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
    assert!(text.contains(&format!("{t} (node 0): error")), "{text}");
    assert!(text.contains("Display adapter"), "{text}");
    assert!(
        text.contains("Cannot save <path>.png: Permission denied"),
        "{text}"
    );
    assert!(text.contains("edit.undo ok"), "{text}");
    assert_eq!(
        text.matches("Cannot save <path>").count(),
        2,
        "error and log\n{text}"
    );
    assert!(text.contains("message: Saved <removed>"), "{text}");

    s.set_debug(false);
    let log = std::fs::read_to_string(d.path().join("logs/terrane.log")).expect("the log");
    assert_clean(&log);
    for part in [
        "preview ended without a result",
        &t,
        "Permission denied",
        "action edit.undo",
    ] {
        assert!(log.contains(part), "{part} in\n{log}");
    }
}

#[test]
fn the_log_counts_the_frames_of_a_preview() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = app(d.path());
    s.prefs.preview.res_cap = 256;
    let prefs = s.prefs.clone();
    s.bridge.set_prefs(&prefs.perf, &prefs.preview);
    s.set_debug(true);
    let mut doc = Document::new("t");
    doc.project.graph.add_node(NodeDoc::new("basic.noise"));
    s.replace_document(doc);
    s.end_frame();
    // the frame that asks, two frames that wait, the frame that has the result
    for _ in 0..3 {
        frame(&mut s, &[]);
    }
    assert!(s.bridge.wait_idle(WAIT));
    for _ in 0..2 {
        frame(&mut s, &[]);
    }
    s.set_debug(false);
    let log = std::fs::read_to_string(d.path().join("logs/terrane.log")).expect("the log");
    let ready = log.lines().filter(|l| l.contains("preview ready"));
    let ready: Vec<&str> = ready.collect();
    assert_eq!(ready.len(), 1, "{log}");
    assert!(ready[0].contains("from the cache, 3 frames"), "{log}");
}

#[test]
fn an_error_is_one_entry_and_stays_after_the_repair() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = failed(d.path());
    let errors = |s: &AppState| -> Vec<ErrorEntry> {
        let debug = s.debug.as_ref().expect("on");
        debug.errors().cloned().collect()
    };
    let first = errors(&s);
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].status, Status::Error);
    assert_eq!(first[0].node, Some(NodeId(0)));
    // the window has the names of the user, the text for the log and the report has not
    let shown = &first[0].shown;
    assert!(shown.starts_with("Omas Garten: "), "{shown}");
    assert!(shown.contains("burg.png"), "{shown}");
    assert_clean(&first[0].text);
    // the same failure again
    s.schedule_preview(false);
    assert!(s.run_until_idle(WAIT));
    frame(&mut s, &[]);
    assert_eq!(errors(&s), first);
    // no node, no failure; the entry stays
    s.replace_document(Document::default());
    assert!(s.run_until_idle(WAIT));
    frame(&mut s, &[]);
    assert_eq!(errors(&s), first);
}

#[test]
fn only_the_last_errors_are_kept_newest_first() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = app(d.path());
    s.set_debug(true);
    let mut toasts = terrane_ui_kit::widgets::toast::Toasts::new();
    for i in 0..ERRORS + 5 {
        toasts.push(Status::Warning, format!("warning {i}"));
        // the older toasts are still on the screen
        frame(&mut s, toasts.items());
    }
    let debug = s.debug.as_ref().expect("on");
    let texts: Vec<&str> = debug.errors().map(|e| e.text.as_str()).collect();
    assert_eq!(texts.len(), ERRORS);
    assert_eq!((texts[0], texts[ERRORS - 1]), ("warning 24", "warning 5"));
}

#[test]
fn off_makes_no_folder_and_no_thread() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = app(d.path());
    s.replace_document(private_document());
    for _ in 0..100 {
        s.frame();
        s.end_frame();
        frame(&mut s, &[]);
    }
    assert!(s.debug.is_none());
    assert!(!d.path().join("logs").exists());
}

#[test]
fn a_log_that_cannot_be_written_gives_one_message() {
    let d = tempfile::tempdir().expect("a folder");
    std::fs::write(d.path().join("logs"), "").expect("a file in the way");
    let mut s = app(d.path());
    let mut toasts = terrane_ui_kit::widgets::toast::Toasts::new();
    for _ in 0..2 {
        s.set_debug(true);
        assert!(s.debug.as_ref().is_some_and(|d| !d.has_log_file()));
        frame(&mut s, &[]);
        s.set_debug(false);
        s.drain_toasts_into(&mut toasts);
    }
    assert_eq!(toasts.len(), 1);
    let text = &toasts.items()[0].text;
    assert!(text.starts_with("Cannot write the log file: "), "{text}");
    assert!(!text.contains("os error"), "{text}");
}

#[test]
fn the_slowest_nodes_are_sorted_and_exist() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = app(d.path());
    let a = NodeDoc::new("landform.landform");
    let a = s.doc.project.graph.add_node(a);
    s.viewed = s.output_port(a);
    s.schedule_preview(false);
    assert!(s.run_until_idle(WAIT));
    let slow = slowest(&s);
    assert!(slow.iter().any(|(id, _)| *id == a));
    let times: Vec<f64> = slow.iter().filter_map(|(_, s)| s.time_ms).collect();
    assert!(times.is_sorted_by(|a, b| a >= b));
    s.doc.project.graph = Default::default();
    assert!(slowest(&s).is_empty());
}

#[test]
fn memory_is_read_in_bytes() {
    let m =
        Memory::parse("VmPeak:\t 9 kB\nVmHWM:\t  4096 kB\nVmRSS:\t 2048 kB\nVmSwap:\t 1024 kB\n");
    assert_eq!(
        m,
        Some(Memory {
            now: 2 << 20,
            highest: 4 << 20,
            swapped: 1 << 20,
        })
    );
    assert_eq!(Memory::parse("Name: x\n"), None);
}

/// The time zone belongs to the process, so another process shows it.
#[test]
fn the_clock_is_the_local_one() {
    let at = Duration::from_secs(1_798_534_800);
    if std::env::var_os("TERRANE_TEST_CLOCK").is_some() {
        println!("clock={}", local_clock(SystemTime::UNIX_EPOCH + at));
        return;
    }
    for (zone, want) in [("UTC0", "09:00:00"), ("XYZ-3:30", "12:30:00")] {
        let out = std::process::Command::new(std::env::current_exe().expect("this test"))
            .args([
                "debug::tests::the_clock_is_the_local_one",
                "--exact",
                "--nocapture",
            ])
            .env("TERRANE_TEST_CLOCK", "1")
            .env("TZ", zone)
            .output()
            .expect("it runs");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains(&format!("clock={want}")), "{zone}: {text}");
    }
}

/// Copy details goes into a problem report too; the pop-up on the screen keeps the names.
#[test]
fn copy_details_has_no_personal_data_and_the_screen_has_the_names() {
    let d = tempfile::tempdir().expect("a folder");
    let s = failed(d.path());
    let id = *s.doc.project.graph.nodes.keys().next().expect("a node");
    let failure = s.failure_of(id).expect("a failure");
    let rows = failure.rows();
    let screen: Vec<_> = rows.iter().map(|(l, t)| format!("{l}: {t}")).collect();
    let screen = screen.join("\n");
    assert!(
        screen.contains("Omas Garten") && screen.contains("burg.png"),
        "{screen}"
    );
    let text = s.failure_details(id).expect("details");
    assert_clean(&text);
    for part in [
        "What: ",
        "Why: ",
        "How to fix: ",
        "UTC)",
        "<path>.png",
        "node 0",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    assert!(text.contains(&import_type(&s)), "{text}");
    assert!(text.contains(env!("CARGO_PKG_VERSION")), "{text}");
}

#[test]
fn a_performance_check_is_in_the_report_and_leaves_the_document_alone() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = app(d.path());
    s.set_debug(true);
    let (before, graph) = (s.doc.revision(), s.doc.project.graph.clone());
    let debug = s.debug.as_ref().expect("on");
    let erosion = &terrane_core::perf_check::CHECKS[1];
    assert!(debug.start_check(vec![erosion], &s, &GpuHandles::none()));
    let board = debug.check.clone();
    board.cancel();
    let end = Instant::now() + WAIT;
    while board.is_running() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!board.is_running());
    frame(&mut s, &[]);
    assert_eq!(s.doc.revision(), before);
    assert_eq!(s.doc.project.graph, graph);
    let text = report_of(&mut s);
    assert!(
        text.contains("performance check: Erosion"),
        "the log\n{text}"
    );
    if !board.results().is_empty() {
        assert!(text.contains("\nPerformance check\nErosion\n"), "{text}");
    }
}

#[test]
fn a_known_end_removes_the_state_file_before_the_app_is_gone() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = app(d.path());
    s.set_debug(true);
    let logs = s.log_dir.clone().expect("a log folder");
    let files = || {
        let all = std::fs::read_dir(&logs).into_iter().flatten().flatten();
        all.filter(|e| e.file_name().to_string_lossy().starts_with("running-"))
            .count()
    };
    let end = Instant::now() + WAIT;
    while files() == 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(files(), 1);
    s.debug.as_mut().expect("on").end_clean();
    assert_eq!(files(), 0);
}

#[test]
fn a_build_without_a_result_gives_a_report_and_a_log_line() {
    let d = tempfile::tempdir().expect("a folder");
    let mut s = failed(d.path());
    let debug = s.debug.as_mut().expect("on");
    debug.build_ended(&last_run::BuildEnd {
        signal: Some(9),
        code: None,
        report: "the report of the build".into(),
    });
    let head = debug.take_build_report().expect("a report");
    assert!(debug.take_build_report().is_none(), "one time");
    assert_clean(&head);
    assert!(head.starts_with("the report of the build"), "{head}");
    let text = report_of(&mut s);
    assert!(
        text.contains("error terrane-debug: The build ended without a result."),
        "{text}"
    );
}
