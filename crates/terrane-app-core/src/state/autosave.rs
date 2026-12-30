//! Autosave every 60 s and recovery (plan 2.8). Owner: A1.
//!
//! [`Autosaver::tick`] runs once per frame on the UI thread with the app clock. When the
//! document has unsaved changes that are not autosaved yet and the interval has passed, it makes
//! the save job (the JSON and a shared clone of the resource store, quick) and hands the writing
//! to an IO thread; it never waits. The result arrives in a later tick. Files go to
//! `$XDG_STATE_HOME/terrane/autosave/<name>.terrane`. After a normal save the autosave file of
//! the document is removed. At start the app lists [`recoverable`] files and offers "Recover".

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use terrane_core::eval::threads::{IoThreads, IoTicket};
use terrane_core::project::format::{
    PROJECT_EXT, Project, ProjectError, SaveReport, autosave_dir, autosave_path,
};

use crate::state::document::Document;

/// What a tick reports.
#[derive(Clone, Debug, PartialEq)]
pub enum AutosaveEvent {
    /// An autosave was written.
    Saved(PathBuf),
    /// An autosave failed (a toast: the next interval tries again).
    Failed(String),
}

/// Autosave timer and the save in flight.
pub struct Autosaver {
    dir: Option<PathBuf>,
    interval_s: f64,
    enabled: bool,
    since: Option<f64>,
    saved_revision: Option<u64>,
    pending: Option<(u64, IoTicket<Result<SaveReport, ProjectError>>)>,
    last: Option<PathBuf>,
}

impl std::fmt::Debug for Autosaver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Autosaver")
            .field("dir", &self.dir)
            .field("interval_s", &self.interval_s)
            .field("enabled", &self.enabled)
            .field("pending", &self.pending.is_some())
            .finish()
    }
}

impl Default for Autosaver {
    fn default() -> Self {
        Self::new(None, 60)
    }
}

impl Autosaver {
    /// An autosaver writing into `dir` (`None` = [`autosave_dir`]) every `interval_s` seconds.
    pub fn new(dir: Option<PathBuf>, interval_s: u64) -> Self {
        Self {
            dir,
            interval_s: interval_s.max(1) as f64,
            enabled: true,
            since: None,
            saved_revision: None,
            pending: None,
            last: None,
        }
    }

    /// Turn autosave on or off and set the interval (from the prefs).
    pub fn configure(&mut self, enabled: bool, interval_s: u64) {
        self.enabled = enabled;
        self.interval_s = interval_s.max(1) as f64;
    }

    /// The folder in use, if any.
    pub fn dir(&self) -> Option<PathBuf> {
        self.dir.clone().or_else(autosave_dir)
    }

    /// The file the document autosaves to.
    pub fn path_for(&self, doc: &Document) -> Option<PathBuf> {
        self.dir().map(|d| autosave_path(&d, doc.name()))
    }

    /// The file of the last successful autosave.
    pub fn last_saved(&self) -> Option<&Path> {
        self.last.as_deref()
    }

    /// True while a save is being written.
    pub fn is_saving(&self) -> bool {
        self.pending.is_some()
    }

    /// One frame: collect a finished save, start a new one when due. `now` is the app clock in
    /// seconds (the virtual clock under automation).
    pub fn tick(&mut self, now: f64, doc: &Document, io: &IoThreads) -> Option<AutosaveEvent> {
        let mut event = None;
        if let Some((rev, t)) = &self.pending
            && let Some(r) = t.try_take()
        {
            let rev = *rev;
            self.pending = None;
            event = Some(match r {
                Ok(Ok(rep)) => {
                    self.saved_revision = Some(rev);
                    self.last = Some(rep.path.clone());
                    AutosaveEvent::Saved(rep.path)
                }
                Ok(Err(e)) => AutosaveEvent::Failed(format!("Autosave failed: {e}")),
                Err(e) => AutosaveEvent::Failed(format!("Autosave failed: {e}")),
            });
        }
        let since = *self.since.get_or_insert(now);
        if self.enabled
            && self.pending.is_none()
            && doc.is_dirty()
            && self.saved_revision != Some(doc.revision())
            && now - since >= self.interval_s
        {
            self.since = Some(now);
            match self.dir() {
                Some(dir) => {
                    let t = doc.project.autosave_on(io, &dir);
                    self.pending = Some((doc.revision(), t));
                }
                None => {
                    event = Some(AutosaveEvent::Failed(
                        "Autosave failed: neither XDG_STATE_HOME nor HOME is set.".into(),
                    ));
                }
            }
        }
        event
    }

    /// Write an autosave now, on the calling thread (after a device loss, before quitting).
    pub fn save_now(&mut self, doc: &Document) -> Result<PathBuf, String> {
        let dir = self.dir().ok_or_else(|| {
            "no autosave folder: neither XDG_STATE_HOME nor HOME is set".to_string()
        })?;
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        let path = autosave_path(&dir, doc.name());
        doc.project
            .save(&path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        self.saved_revision = Some(doc.revision());
        self.last = Some(path.clone());
        Ok(path)
    }

    /// The document was saved normally: its autosave file is no longer needed.
    pub fn discard(&mut self, doc: &Document) {
        if let Some(p) = self.path_for(doc) {
            let _ = std::fs::remove_file(&p);
            let _ = std::fs::remove_dir_all(terrane_core::project::format::assets_dir(&p));
        }
        self.saved_revision = Some(doc.revision());
    }
}

/// Save `doc` into a new folder for temporary files, when the autosave folder cannot be written
/// and this run cannot go on. Only this user can read the folder.
pub fn save_elsewhere(doc: &Document) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("terrane-{}-{now}", std::process::id()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let path = autosave_path(&dir, doc.name());
    let saved = doc.project.save(&path);
    saved.map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(path)
}

/// An autosave file found at start.
#[derive(Clone, Debug, PartialEq)]
pub struct Recoverable {
    pub path: PathBuf,
    /// The file name without extension.
    pub name: String,
    pub modified: Option<SystemTime>,
}

/// Autosave files in `dir`, newest first.
pub fn recoverable(dir: &Path) -> Vec<Recoverable> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<Recoverable> = rd
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let is_project = path.extension().is_some_and(|x| x == PROJECT_EXT) && path.is_file();
            is_project.then(|| Recoverable {
                name: path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                modified: e.metadata().ok().and_then(|m| m.modified().ok()),
                path,
            })
        })
        .collect();
    v.sort_by(|a, b| b.modified.cmp(&a.modified).then(a.name.cmp(&b.name)));
    v
}

/// Open an autosave as an unsaved document (no file path, marked dirty), with the load
/// warnings.
pub fn recover(path: &Path) -> Result<(Document, Vec<String>), String> {
    reopen(path, None, true)
}

/// Open an autosave as the document of `project`, so that Save does not ask for a name;
/// `unsaved`: it had changes that are not in that file.
pub fn reopen(
    path: &Path,
    project: Option<PathBuf>,
    unsaved: bool,
) -> Result<(Document, Vec<String>), String> {
    let loaded =
        Project::load(path).map_err(|e| format!("cannot recover {}: {e}", path.display()))?;
    let mut warnings = loaded.report.warnings.clone();
    warnings.extend(
        loaded
            .report
            .resource_problems
            .iter()
            .map(|p| format!("{p:?}")),
    );
    let mut doc = Document::from_project(loaded.project, project);
    if unsaved {
        doc.mark_dirty();
    }
    Ok((doc, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::graph::NodeDoc;
    use terrane_core::params::ParamValue;

    fn wait(a: &mut Autosaver, now: f64, doc: &Document, io: &IoThreads) -> Option<AutosaveEvent> {
        for _ in 0..500 {
            if let Some(e) = a.tick(now, doc, io) {
                return Some(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        None
    }

    /// Definition of done: autosave is written and recovered.
    #[test]
    fn autosave_is_written_after_the_interval_and_recovered() {
        let dir = tempfile::tempdir().expect("tmp");
        let io = IoThreads::start().expect("io");
        let mut a = Autosaver::new(Some(dir.path().to_path_buf()), 60);
        let mut doc = Document::new("Valley one");
        assert_eq!(a.tick(0.0, &doc, &io), None);
        let mut n = NodeDoc::new("trial.noise");
        n.params.set("scale", ParamValue::Float(321.0));
        doc.project.graph.add_node(n);
        doc.mark_dirty();
        assert_eq!(a.tick(30.0, &doc, &io), None, "interval not over");
        assert!(!a.is_saving());
        assert_eq!(a.tick(170.0, &doc, &io), None, "save started");
        assert!(a.is_saving());
        let ev = wait(&mut a, 171.0, &doc, &io).expect("saved");
        let path = match ev {
            AutosaveEvent::Saved(p) => p,
            e => panic!("{e:?}"),
        };
        assert_eq!(path, dir.path().join("Valley_one.terrane"));
        assert_eq!(a.last_saved(), Some(path.as_path()));
        // the same revision is not written again
        assert_eq!(a.tick(400.0, &doc, &io), None);
        assert!(!a.is_saving());

        let found = recoverable(dir.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Valley_one");
        let (back, warnings) = recover(&found[0].path).expect("recover");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(back.is_dirty() && back.path.is_none());
        assert_eq!(back.fingerprint()["nodes"], doc.fingerprint()["nodes"]);

        a.discard(&doc);
        assert!(recoverable(dir.path()).is_empty());
        assert!(recover(&path).is_err());
    }

    #[test]
    fn save_now_disabled_and_missing_folders() {
        let dir = tempfile::tempdir().expect("tmp");
        let io = IoThreads::start().expect("io");
        let mut a = Autosaver::new(Some(dir.path().join("sub")), 1);
        let mut doc = Document::new("X");
        doc.mark_dirty();
        let p = a.save_now(&doc).expect("save now");
        assert!(p.exists());
        a.configure(false, 1);
        let mut b = Autosaver::new(Some(dir.path().to_path_buf()), 1);
        b.configure(false, 1);
        assert_eq!(b.tick(0.0, &doc, &io), None);
        assert_eq!(b.tick(10.0, &doc, &io), None);
        assert!(!b.is_saving());
        assert!(recoverable(&dir.path().join("none")).is_empty());
        assert!(format!("{:?}", Autosaver::default()).contains("Autosaver"));
        assert_eq!(a.path_for(&doc), Some(dir.path().join("sub/X.terrane")));
    }
}
