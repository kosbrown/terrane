//! Unsaved work after a crash: the next start offers it once, with the button Recover.
//! `--offer-work`: a run that a program drives offers nothing by itself.

mod desk;

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use desk::{Desk, Run, WORK, content};
use serde_json::Value;
use terrane_core::graph::NodeDoc;
use terrane_core::project::format::Project;

const FOUND: &str = "Terrane found unsaved work from the last time.";
/// The shortest autosave interval.
const PREFS: &str = r#"{"autosave": {"enabled": true, "interval_s": 10}}"#;

/// Toasts of the offer at a start.
fn offers(r: &Run) -> usize {
    let hit = r.dump()["hit"].as_array().expect("hit");
    hit.iter()
        .filter(|h| h["role"] == "toast" && h["label"] == FOUND)
        .count()
}

/// Start Terrane as a person does, with another project: without one the About window is open, and
/// the offer waits for its end.
fn start_command(d: &Desk) -> Command {
    let mut c = d.command();
    c.arg("--offer-work").arg(d.path("other.terrane"));
    let mut other = Project::new("other");
    other.graph.add_node(NodeDoc::new("none.such"));
    other.save(&d.path("other.terrane")).expect("save");
    c
}

fn start(d: &Desk) -> Run {
    d.run(&mut start_command(d))
}

/// A window with unsaved work that goes on until it is stopped. Nobody touches it.
struct Window {
    child: Child,
    process: u64,
}

impl Window {
    /// Open the work and wait for its autosave.
    fn open(d: &Desk, project: Option<PathBuf>) -> Self {
        std::fs::create_dir_all(d.path("config/terrane")).expect("folder");
        std::fs::write(d.path("config/terrane/prefs.json"), PREFS).expect("prefs");
        let mut c = d.command();
        c.args(["--after-resets", "1", "--reset-unsaved", "--reset-work"])
            .arg(d.path("work.terrane"));
        if let Some(p) = project {
            c.arg("--reset-project").arg(p);
        }
        let child = c.stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        let mut child = child.expect("xvfb-run");
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(r) = record(d) {
                let process = r["process"].as_u64().expect("process");
                return Self { child, process };
            }
            if Instant::now() > end {
                let _ = child.kill();
                let _ = child.wait();
                panic!("no autosave");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// End it as a crash does: no code of the program runs.
    fn kill(mut self) {
        let mut c = Command::new("kill");
        let done = c.args(["-9", &self.process.to_string()]).status();
        assert!(done.expect("kill").success());
        self.child.wait().expect("xvfb-run");
    }
}

fn record(d: &Desk) -> Option<Value> {
    let files = std::fs::read_dir(d.path("state/terrane/autosave/open")).ok()?;
    let mut files = files.flatten().map(|e| e.path());
    let file = files.find(|p| p.extension().is_some_and(|x| x == "json"))?;
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

#[test]
fn work_is_offered_after_a_crash_and_not_beside_a_second_window() {
    let Some(d) = Desk::new() else { return };
    let project = d.path("mine.terrane");
    std::fs::copy(d.path("work.terrane"), &project).unwrap();
    let first = Window::open(&d, Some(project.clone()));
    assert_eq!(offers(&start(&d)), 0, "the first window still has it");
    first.kill();
    let saved = d.autosaves();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(content(&saved[0]), content(&project));
    assert_eq!(offers(&start(&d)), 1, "after the crash");

    // Recover opens it as the document of its project file
    let script = d.path("recover.jsonl");
    let steps = "{\"wait\": {\"frames\": 6}}\n{\"click\": {\"label\": \"Recover\"}}\n\
                 {\"wait\": {\"frames\": 30}}\n";
    std::fs::write(&script, steps).unwrap();
    let mut c = start_command(&d);
    c.args(["--exit-after-script", "--script"]).arg(&script);
    let r = d.run(&mut c);
    assert_eq!(r.title(), WORK, "{}", r.err);
    assert_eq!(offers(&r), 0, "it is open now");
}

#[test]
fn a_normal_start_offers_nothing() {
    let Some(d) = Desk::new() else { return };
    // an autosave of 1.1.6 has no record: nobody knows whether that run has ended
    let old = d.path("state/terrane/autosave");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::copy(d.path("work.terrane"), old.join("old.terrane")).unwrap();
    assert_eq!(offers(&start(&d)), 0);
    assert_eq!(offers(&start(&d)), 0, "after a normal end");
    assert_eq!(d.autosaves().len(), 1);
}
