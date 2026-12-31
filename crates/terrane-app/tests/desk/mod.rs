//! `terrane-app` in a real window (Xvfb, lavapipe), with folders of its own.

// each test file uses a part of it
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Mutex, MutexGuard};

use serde_json::Value;
use terrane_core::graph::NodeDoc;
use terrane_core::project::format::Project;

const LOST: &str = "display device lost";
/// The title of the unsaved document.
pub const WORK: &str = "\u{2022} work - Terrane";
/// One window at a time: the frames are slow on a software device.
static WINDOW: Mutex<()> = Mutex::new(());

pub struct Desk {
    pub dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

/// How a run ended.
pub struct Run {
    pub out: Output,
    pub err: String,
    pub dump: Option<Value>,
}

impl Run {
    /// Losses seen; each but the last one is followed by a restart.
    pub fn losses(&self) -> usize {
        self.err.lines().filter(|l| l.contains(LOST)).count()
    }

    pub fn dump(&self) -> &Value {
        assert!(self.out.status.success(), "{}", self.err);
        self.dump.as_ref().expect("UI dump of the last start")
    }

    pub fn title(&self) -> &str {
        self.dump()["title"].as_str().unwrap_or_default()
    }

    pub fn shows(&self, label: &str) -> bool {
        let hit = self.dump()["hit"].as_array().expect("hit");
        hit.iter().any(|h| h["label"] == label)
    }
}

impl Desk {
    pub fn new() -> Option<Self> {
        if Command::new("xvfb-run").arg("--help").output().is_err() {
            eprintln!("no xvfb-run: skipped");
            return None;
        }
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::create_dir(dir.path().join("tmp")).expect("folder");
        // A document with nothing to see: the software driver needs half a minute for the first
        // 3D view of a terrain.
        let mut work = Project::new("work");
        work.graph.add_node(NodeDoc::new("none.such"));
        work.save(&dir.path().join("work.terrane")).expect("save");
        Some(Self {
            dir,
            _one: WINDOW.lock().unwrap_or_else(|p| p.into_inner()),
        })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn command(&self) -> Command {
        let mut c = Command::new("xvfb-run");
        // Without -noreset Xvfb starts again when the window closes, and signals xvfb-run. When that
        // comes while xvfb-run cleans up, it ends with 5 in place of the code of the program.
        c.args(["-a", "-s", "-screen 0 1280x800x24 -noreset", "env"]);
        for (name, folder) in [
            ("HOME", "home"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_CACHE_HOME", "cache"),
            ("TMPDIR", "tmp"),
        ] {
            c.arg(format!("{name}={}", self.path(folder).display()));
        }
        // a failed test leaves no window behind
        c.args(["timeout", "120", env!("CARGO_BIN_EXE_terrane-app")])
            .args(["--window-size", "1100x700"]);
        c
    }

    pub fn run(&self, c: &mut Command) -> Run {
        let dump = self.path("dump.json");
        let _ = std::fs::remove_file(&dump);
        // the dump comes after the losses
        c.args(["--frames", "20"]);
        let out = c.arg("--dump-ui").arg(&dump).output().expect("xvfb-run");
        Run {
            // xvfb-run puts both streams of the program into stdout; its own errors are in stderr
            err: [&out.stdout, &out.stderr]
                .map(|s| String::from_utf8_lossy(s))
                .concat(),
            out,
            dump: std::fs::read(&dump)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok()),
        }
    }

    /// A start with unsaved work. `project`: its file; without one the document has no name yet.
    pub fn with_work(&self, project: Option<&Path>, losses: &str) -> Command {
        let mut c = self.command();
        c.args(["--after-resets", "1", "--reset-unsaved", "--reset-work"])
            .arg(self.path("work.terrane"))
            .arg(format!("--simulate-device-loss={losses}"));
        if let Some(p) = project {
            c.arg("--reset-project").arg(p);
        }
        c
    }

    pub fn autosaves(&self) -> Vec<PathBuf> {
        documents(&self.path("state/terrane/autosave"))
    }

    pub fn crash_file(&self) -> PathBuf {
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

/// The document without the view, which is no content.
pub fn content(file: &Path) -> Value {
    let loaded = Project::load(file).expect("load");
    let doc = terrane_app_core::state::document::Document::from_project(loaded.project, None);
    doc.content_fingerprint()
}
