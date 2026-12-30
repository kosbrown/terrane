//! A graphics reset in a real window (Xvfb, lavapipe): the work is saved, and Terrane starts
//! again with it. `--simulate-device-loss` destroys the device of the window, so egui panics when
//! it draws with it, as after a real reset. Without `xvfb-run` the tests are skipped.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};

use serde_json::Value;
use terrane_core::graph::NodeDoc;
use terrane_core::project::format::Project;

const ONCE: &str = "The graphics card was reset. Terrane started again with your work.";
const AGAIN: &str = "The graphics card was reset again. Terrane now calculates on the CPU.";
/// The title of the unsaved document.
const WORK: &str = "\u{2022} work - Terrane";
const LOST: &str = "display device lost";

/// One window at a time: the frames are slow on a software device.
static WINDOW: Mutex<()> = Mutex::new(());

struct Desk {
    dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

/// How a run ended.
struct Run {
    out: Output,
    err: String,
    dump: Option<Value>,
}

impl Run {
    /// Losses seen; each but the last one is followed by a restart.
    fn losses(&self) -> usize {
        self.err.lines().filter(|l| l.contains(LOST)).count()
    }

    fn dump(&self) -> &Value {
        assert!(self.out.status.success(), "{}", self.err);
        self.dump.as_ref().expect("UI dump of the last start")
    }

    fn title(&self) -> &str {
        self.dump()["title"].as_str().unwrap_or_default()
    }

    fn shows(&self, label: &str) -> bool {
        let hit = self.dump()["hit"].as_array().expect("hit");
        hit.iter().any(|h| h["label"] == label)
    }
}

impl Desk {
    fn new() -> Option<Self> {
        if Command::new("xvfb-run").arg("--help").output().is_err() {
            eprintln!("no xvfb-run: skipped");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("tmp")).unwrap();
        // A document with nothing to see: the software driver needs half a minute for the first
        // 3D view of a terrain.
        let mut work = Project::new("work");
        work.graph.add_node(NodeDoc::new("none.such"));
        work.save(&dir.path().join("work.terrane")).unwrap();
        Some(Self {
            dir,
            _one: WINDOW.lock().unwrap_or_else(|p| p.into_inner()),
        })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn command(&self) -> Command {
        let mut c = Command::new("xvfb-run");
        c.args(["-a", "-s", "-screen 0 1280x800x24", "env"]);
        for (name, folder) in [
            ("HOME", "home"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
            ("TMPDIR", "tmp"),
        ] {
            c.arg(format!("{name}={}", self.path(folder).display()));
        }
        c.arg(env!("CARGO_BIN_EXE_terrane-app"))
            .args(["--window-size", "1100x700"]);
        c
    }

    fn run(&self, c: &mut Command) -> Run {
        let dump = self.path("dump.json");
        // the dump comes after the losses
        c.args(["--frames", "20"]);
        let out = c.arg("--dump-ui").arg(&dump).output().expect("xvfb-run");
        Run {
            // xvfb-run puts both streams of the program into stdout
            err: String::from_utf8_lossy(&out.stdout).into_owned(),
            out,
            dump: std::fs::read(&dump)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok()),
        }
    }

    /// A start with unsaved work. `project`: its file; without one the document has no name yet.
    fn with_work(&self, project: Option<&Path>, losses: &str) -> Command {
        let mut c = self.command();
        c.args(["--after-resets", "1", "--reset-unsaved", "--reset-work"])
            .arg(self.path("work.terrane"))
            .arg(format!("--simulate-device-loss={losses}"));
        if let Some(p) = project {
            c.arg("--reset-project").arg(p);
        }
        c
    }

    fn autosaves(&self) -> Vec<PathBuf> {
        documents(&self.path("state/terrane/autosave"))
    }

    fn crash_file(&self) -> PathBuf {
        self.path("state/terrane/logs/crash.log")
    }
}

fn documents(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let all = entries.flatten().map(|e| e.path());
    all.filter(|p| p.extension().is_some_and(|x| x == "terrane"))
        .collect()
}

fn landscape() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/trial-landscape.terrane")
}

/// The document without the view, which is no content.
fn content(file: &Path) -> Value {
    let loaded = Project::load(file).expect("load");
    let doc = terrane_app_core::state::document::Document::from_project(loaded.project, None);
    doc.content_fingerprint()
}

#[test]
fn the_work_comes_back_after_a_loss_at_any_place_of_the_frame() {
    let Some(d) = Desk::new() else { return };
    let project = d.path("mine.terrane");
    std::fs::copy(d.path("work.terrane"), &project).unwrap();
    for place in ["4", "4:panels", "4:paint"] {
        let r = d.run(&mut d.with_work(Some(&project), place));
        assert_eq!(r.losses(), 1, "{place}: one restart: {}", r.err);
        assert_eq!(r.title(), WORK, "{place}");
        assert!(r.shows(ONCE), "{place}");
        let saved = d.autosaves();
        assert_eq!(saved.len(), 1, "{place}: {saved:?}");
        assert_eq!(content(&saved[0]), content(&project), "{place}");
        assert!(!d.crash_file().exists(), "{place}: no crash");
        std::fs::remove_dir_all(d.path("state")).unwrap();
    }
}

/// With a terrain in the 3D view.
#[test]
fn a_landscape_comes_back() {
    let Some(d) = Desk::new() else { return };
    // with its folder of painted strokes
    let loaded = Project::load(&landscape()).expect("load");
    loaded.project.save(&d.path("work.terrane")).unwrap();
    let r = d.run(&mut d.with_work(None, "4:paint"));
    assert_eq!(r.losses(), 1, "{}", r.err);
    assert_eq!(r.title(), "\u{2022} Trial landscape - Terrane");
    assert_eq!(content(&d.autosaves()[0]), content(&landscape()));
    let resources = content(&landscape())["resources"].as_array().map(Vec::len);
    assert_eq!(resources, Some(1), "the fixture has painted strokes");
}

/// A document that was never saved keeps its name and its unsaved mark, a new one stays clean.
#[test]
fn a_document_without_a_file_comes_back() {
    let Some(d) = Desk::new() else { return };
    let r = d.run(&mut d.with_work(None, "4:panels"));
    assert_eq!(r.losses(), 1, "{}", r.err);
    assert_eq!(r.title(), WORK);
    let mut c = d.command();
    let r = d.run(c.arg("--simulate-device-loss=4"));
    assert_eq!(r.losses(), 1, "{}", r.err);
    assert_eq!(r.title(), "Untitled - Terrane");
    assert!(!r.shows("Check for updates"), "no About window");
}

/// The project file is still being read when the device is lost.
#[test]
fn a_file_that_is_being_read_is_opened_after_the_restart() {
    let Some(d) = Desk::new() else { return };
    let mut c = d.command();
    let r = d.run(
        c.arg(d.path("work.terrane"))
            .arg("--simulate-device-loss=0"),
    );
    assert_eq!(r.losses(), 1, "{}", r.err);
    assert_eq!(r.title(), "work - Terrane");
}

#[test]
fn the_second_loss_gives_the_cpu_and_the_third_ends() {
    let Some(d) = Desk::new() else { return };
    let r = d.run(&mut d.with_work(None, "4,4:paint"));
    assert_eq!(r.losses(), 2, "{}", r.err);
    assert!(r.shows(AGAIN) && !r.shows(ONCE));
    assert_eq!(r.dump()["host"]["compute"], "cpu");
    assert_eq!(r.dump()["compute"], "CPU");
    let prefs = std::fs::read_to_string(d.path("config/terrane/prefs.json")).unwrap_or_default();
    assert!(!prefs.contains("CpuOnly"), "only for this run: {prefs}");

    std::fs::remove_file(d.path("dump.json")).unwrap();
    let r = d.run(&mut d.with_work(None, "4,4,4"));
    assert_eq!(r.losses(), 3, "{}", r.err);
    assert_eq!(r.out.status.code(), Some(1));
    assert!(r.dump.is_none(), "no fourth start");
    let said = "The graphics card was reset three times. Your work is in ";
    let line = r.err.lines().find_map(|l| l.split_once(said));
    let path = line.expect("the path of the work").1.trim_end_matches('.');
    assert_eq!(content(Path::new(path)), content(&d.path("work.terrane")));
}

#[test]
fn a_failed_autosave_loses_no_work() {
    let Some(d) = Desk::new() else { return };
    // a file in the place of the folder
    std::fs::write(d.path("state"), "x").unwrap();
    let r = d.run(&mut d.with_work(None, "4"));
    assert_eq!(r.losses(), 1, "{}", r.err);
    assert_eq!(r.title(), WORK, "from TMPDIR");

    // no place at all: Terrane does not start again without the work
    std::fs::remove_file(d.path("dump.json")).unwrap();
    std::fs::remove_dir_all(d.path("tmp")).unwrap();
    let r = d.run(&mut d.with_work(None, "4"));
    assert_eq!(r.out.status.code(), Some(1), "{}", r.err);
    assert!(r.err.contains("The autosave failed: "), "{}", r.err);
    assert!(r.dump.is_none());

    // a project without changes comes from its file
    let mut c = d.command();
    c.arg(d.path("work.terrane"))
        .arg("--simulate-device-loss=12");
    let r = d.run(&mut c);
    assert_eq!(r.losses(), 1, "{}", r.err);
    assert_eq!(r.title(), "work - Terrane");
}

/// The child of a running build gets the normal cancel, so its finished tiles stay.
#[test]
fn a_running_build_is_cancelled() {
    let Some(d) = Desk::new() else { return };
    let cli = d.path("terrane");
    let body = "#!/bin/sh\ncd \"$(dirname \"$0\")\"\necho $1 >> calls\n[ $1 = build ] || exit 1\n\
                trap 'echo stopped >> calls; exit 130' INT\n\
                touch started\ni=0\nwhile [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done\n";
    std::fs::write(&cli, body).unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&cli, mode).unwrap();
    let script = d.path("build.jsonl");
    let steps = "{\"action\": \"build.build\"}\n\
                 {\"wait\": {\"until\": {\"state\": \"/panels/build/state\", \"eq\": \"running\"}}}\n\
                 {\"wait\": {\"seconds\": 2}}\n";
    std::fs::write(&script, steps).unwrap();
    let mut work = Project::new("work");
    work.graph.add_node(NodeDoc::new("basic.output"));
    work.save(&d.path("work.terrane")).unwrap();
    let mut c = d.with_work(None, "2");
    c.arg("--script").arg(&script).env("TERRANE_CLI", &cli);
    let r = d.run(&mut c);
    assert_eq!(r.losses(), 1, "{}", r.err);
    assert_eq!(r.title(), WORK);
    assert!(d.path("started").exists(), "the build ran: {}", r.err);
    let calls = std::fs::read_to_string(d.path("calls")).unwrap();
    assert!(calls.contains("stopped"), "{calls}");
}

/// Any other panic is a crash as before: it has its crash file, and nothing starts again.
#[test]
fn a_panic_without_a_loss_stays_a_crash() {
    let Some(d) = Desk::new() else { return };
    let mut c = d.command();
    let r = d.run(c.arg("--simulate-crash=4"));
    assert_eq!(r.out.status.code(), Some(101), "{}", r.err);
    assert_eq!(r.losses(), 0);
    let text = std::fs::read_to_string(d.crash_file()).unwrap();
    assert!(text.contains("Simulated crash"), "{text}");
    assert!(r.dump.is_none(), "no restart");
}
