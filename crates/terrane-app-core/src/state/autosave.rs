//! Autosave every 60 s and recovery (plan 2.8). Owner: A1.
//!
//! [`Autosaver::tick`] runs once per frame on the UI thread with the app clock. When the
//! document has unsaved changes that are not autosaved yet and the interval has passed, it makes
//! the save job (the JSON and a shared clone of the resource store, quick) and hands the writing
//! to an IO thread; it never waits. The result arrives in a later tick. Files go to
//! `$XDG_STATE_HOME/terrane/autosave/<name>-<run>.terrane`: each run of the app has its own
//! files, so two windows never write over each other. After a normal save, and when the user
//! discards the document, its autosave is removed.
//!
//! [`record`] says which run a file belongs to. At start the app offers [`record::left_over`]:
//! the unsaved work of a run that ended without its normal end.

pub mod record;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use terrane_core::eval::threads::{IoThreads, IoTicket};
use terrane_core::project::format::{
    PROJECT_EXT, Project, ProjectError, SaveJob, SaveReport, autosave_dir,
};

use crate::state::document::Document;
use record::{Claim, Record};

/// Characters of the document's name in the file name.
const NAME_CHARS: usize = 60;
/// Longest wait for a save in flight before the last save of a run.
const LAST_WAIT: Duration = Duration::from_secs(5);

/// Time between two looks at a save in flight.
const PENDING_LOOK: Duration = Duration::from_millis(250);

/// What a tick reports.
#[derive(Clone, Debug, PartialEq)]
pub enum AutosaveEvent {
    /// An autosave was written.
    Saved(PathBuf),
    /// An autosave failed (a toast: the next interval tries again).
    Failed(String),
}

/// This run in the file names and the records.
#[derive(Clone, Debug)]
struct Run {
    process: u32,
    started: u64,
    id: String,
}

impl Run {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let process = std::process::id();
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        Self {
            process,
            started,
            id: format!("{process}-{started}-{n}"),
        }
    }
}

/// The files that this run has written or taken over. The IO thread uses them too.
#[derive(Debug, Default)]
struct Files {
    /// Goes up when the autosaves so far have no more use; a save in flight then removes what it
    /// writes.
    generation: u32,
    current: Option<PathBuf>,
    record: Option<Claim>,
    /// Recovered autosaves of other runs. They stay until this run has its own.
    recovered: Vec<Claim>,
}

impl Files {
    fn discard(&mut self) {
        self.generation += 1;
        if let Some(p) = self.current.take() {
            record::remove_autosave(&p);
        }
        for claim in self.recovered.drain(..).chain(self.record.take()) {
            claim.remove();
        }
    }
}

/// One autosave on its way to the disk.
struct Write {
    job: Result<SaveJob, ProjectError>,
    dir: PathBuf,
    generation: u32,
    run: Run,
    project: Option<PathBuf>,
    unsaved: bool,
}

impl Write {
    fn run(self, files: &Mutex<Files>) -> Result<SaveReport, ProjectError> {
        std::fs::create_dir_all(&self.dir).map_err(|e| ProjectError::Io {
            path: self.dir.display().to_string(),
            msg: e.to_string(),
        })?;
        let report = self.job?.run()?;
        let mut files = lock(files);
        if files.generation != self.generation {
            record::remove_autosave(&report.path);
            return Ok(report);
        }
        let before = files.current.replace(report.path.clone());
        let entry = Record {
            process: self.run.process,
            started: self.run.started,
            autosave: report.path.clone(),
            project: self.project,
            unsaved: self.unsaved,
        };
        let written = match files.record.take() {
            Some(claim) => Ok(claim),
            None => Claim::create(&self.dir, &self.run.id),
        }
        .and_then(|mut claim| {
            let r = claim.write(&entry);
            files.record = Some(claim);
            r
        });
        if let Err(e) = written {
            // the work is safe; only the offer after a crash is missing
            crate::debug::log::line(crate::debug::log::Level::Warn, "autosave", || {
                format!("no record: {e}")
            });
            return Ok(report);
        }
        if let Some(p) = before.filter(|p| *p != report.path) {
            record::remove_autosave(&p);
        }
        for claim in files.recovered.drain(..) {
            claim.remove();
        }
        Ok(report)
    }
}

fn lock(files: &Mutex<Files>) -> MutexGuard<'_, Files> {
    files.lock().unwrap_or_else(|p| p.into_inner())
}

/// A save in flight: its generation and the revision of the document.
struct Pending {
    generation: u32,
    revision: u64,
    ticket: IoTicket<Result<SaveReport, ProjectError>>,
}

/// Autosave timer and the save in flight.
pub struct Autosaver {
    dir: Option<PathBuf>,
    interval_s: f64,
    enabled: bool,
    since: Option<f64>,
    saved_revision: Option<u64>,
    pending: Option<Pending>,
    last: Option<PathBuf>,
    run: Run,
    files: Arc<Mutex<Files>>,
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
            run: Run::new(),
            files: Arc::default(),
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

    /// The file of the last successful autosave.
    pub fn last_saved(&self) -> Option<&Path> {
        self.last.as_deref()
    }

    /// True while a save is being written.
    pub fn is_saving(&self) -> bool {
        self.pending.is_some()
    }

    /// The save of `doc` as it is now.
    fn write_of(&self, dir: PathBuf, doc: &Document) -> Write {
        let generation = lock(&self.files).generation;
        let name = file_name(doc.name());
        let file = format!("{name}-{}-{generation}.{PROJECT_EXT}", self.run.id);
        Write {
            job: doc.project.save_job(dir.join(file)),
            dir,
            generation,
            run: self.run.clone(),
            // the next start can be in another folder
            project: doc.path.as_ref().and_then(|p| std::path::absolute(p).ok()),
            unsaved: doc.is_dirty(),
        }
    }

    fn collect(&mut self) -> Option<AutosaveEvent> {
        let r = self.pending.as_ref()?.ticket.try_take()?;
        let p = self.pending.take()?;
        if p.generation != lock(&self.files).generation {
            return None;
        }
        Some(match r {
            Ok(Ok(rep)) => {
                self.saved_revision = Some(p.revision);
                self.last = Some(rep.path.clone());
                AutosaveEvent::Saved(rep.path)
            }
            Ok(Err(e)) => AutosaveEvent::Failed(format!("Autosave failed: {e}")),
            Err(e) => AutosaveEvent::Failed(format!("Autosave failed: {e}")),
        })
    }

    /// One frame: collect a finished save, start a new one when due. `now` is the app clock in
    /// seconds (the virtual clock under automation).
    pub fn tick(&mut self, now: f64, doc: &Document, io: &IoThreads) -> Option<AutosaveEvent> {
        let mut event = self.collect();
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
                    let write = self.write_of(dir, doc);
                    let files = self.files.clone();
                    self.pending = Some(Pending {
                        generation: write.generation,
                        revision: doc.revision(),
                        ticket: io.submit(move || write.run(&files)),
                    });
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

    /// The time until [`Autosaver::tick`] has something to do; `None`: not before the next edit.
    pub fn next_look(&self, now: f64, doc: &Document) -> Option<Duration> {
        if self.pending.is_some() {
            return Some(PENDING_LOOK);
        }
        let due = self.enabled && doc.is_dirty() && self.saved_revision != Some(doc.revision());
        let left = self.interval_s - (now - self.since.unwrap_or(now));
        // not less: a virtual clock can stand still
        due.then(|| Duration::from_secs_f64(left.clamp(0.1, self.interval_s)))
    }

    /// Write an autosave now, on the calling thread (after a device loss, before quitting).
    pub fn save_now(&mut self, doc: &Document) -> Result<PathBuf, String> {
        // an older save that lands after this one would win
        let end = Instant::now() + LAST_WAIT;
        while self.pending.is_some() && Instant::now() < end {
            let _ = self.collect();
            std::thread::sleep(Duration::from_millis(5));
        }
        let dir = self.dir().ok_or_else(|| {
            "no autosave folder: neither XDG_STATE_HOME nor HOME is set".to_string()
        })?;
        let report = self
            .write_of(dir.clone(), doc)
            .run(&self.files)
            .map_err(|e| format!("cannot write into {}: {e}", dir.display()))?;
        self.saved_revision = Some(doc.revision());
        self.last = Some(report.path.clone());
        Ok(report.path)
    }

    /// Revision `revision` of the document was saved normally: an autosave that has no newer
    /// changes is no longer needed.
    pub fn saved(&mut self, doc: &Document, revision: u64) {
        if doc.is_dirty() && self.saved_revision.is_some_and(|r| r > revision) {
            return;
        }
        self.discard();
        self.saved_revision = (!doc.is_dirty()).then(|| doc.revision());
    }

    /// The document is gone, saved or discarded: remove its autosave.
    pub fn discard(&mut self) {
        lock(&self.files).discard();
        self.saved_revision = None;
    }

    /// Take the autosave `path` of a run that is gone, and keep it until this run has saved the
    /// document itself. `None`: it has no record.
    fn take(&self, path: &Path) -> std::io::Result<Option<(Claim, Record)>> {
        match self.dir() {
            Some(dir) => record::take(&dir, path),
            None => Ok(None),
        }
    }

    fn keep(&self, claim: Claim) {
        lock(&self.files).recovered.push(claim);
    }
}

/// Recover the autosave `path` as the document of `state`, with the load warnings. The work of a
/// run that still goes on is not taken.
pub(crate) fn recover_into(
    state: &mut super::AppState,
    path: &Path,
) -> Result<Vec<String>, String> {
    let taken = state
        .autosave
        .take(path)
        .map_err(|e| format!("cannot recover {}: {e}", path.display()))?;
    let project = taken.as_ref().and_then(|(_, r)| r.project.clone());
    // Save must not write old work over a project file that has changed since
    let project = project.filter(|p| !is_newer(p, path));
    let (doc, warnings) = reopen(path, project, true)?;
    state.replace_document(doc);
    if let Some((claim, _)) = taken {
        state.autosave.keep(claim);
    }
    Ok(warnings)
}

/// Open the work `path` that this program saved before it started again after a graphics reset.
/// `project`: its file; `unsaved`: it has changes that are not in that file.
pub fn recover_after_restart(
    state: &mut super::AppState,
    path: &Path,
    project: Option<PathBuf>,
    unsaved: bool,
) -> Result<Vec<String>, String> {
    let (doc, warnings) = reopen(path, project, unsaved)?;
    state.replace_document(doc);
    // another window that starts now can hold the lock for a moment, to look
    for _ in 0..20 {
        match state.autosave.take(path) {
            Ok(Some((claim, _))) if unsaved => state.autosave.keep(claim),
            Ok(Some((claim, _))) => claim.remove(),
            Ok(None) => {}
            Err(_) => {
                std::thread::sleep(Duration::from_millis(10));
                continue;
            }
        }
        break;
    }
    Ok(warnings)
}

/// The document's name with only letters, digits, `-` and `_`.
fn file_name(name: &str) -> String {
    let letter = |c: char| c.is_alphanumeric() || c == '-';
    let clean = |c| if letter(c) { c } else { '_' };
    let name: String = name.chars().map(clean).take(NAME_CHARS).collect();
    if name.is_empty() {
        "untitled".into()
    } else {
        name
    }
}

fn is_newer(a: &Path, b: &Path) -> bool {
    let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    matches!((time(a), time(b)), (Some(a), Some(b)) if a > b)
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
    let path = dir.join(format!("{}.{PROJECT_EXT}", file_name(doc.name())));
    let saved = doc.project.save(&path);
    saved.map_err(|e| std::io::Error::other(e.to_string()))?;
    Ok(path)
}

/// Open an autosave as the document of `project`, so that Save does not ask for a name;
/// `unsaved`: it had changes that are not in that file.
fn reopen(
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
    use crate::state::AppState;
    use record::left_over;
    use terrane_core::graph::NodeDoc;
    use terrane_core::params::ParamValue;

    fn wait(a: &mut Autosaver, now: f64, doc: &Document, io: &IoThreads) -> Option<AutosaveEvent> {
        for _ in 0..500 {
            if let Some(e) = a.tick(now, doc, io) {
                return Some(e);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }

    fn valley() -> Document {
        let mut doc = Document::new("Valley one");
        let mut n = NodeDoc::new("trial.noise");
        n.params.set("scale", ParamValue::Float(321.0));
        doc.project.graph.add_node(n);
        doc.mark_dirty();
        doc
    }

    fn state(dir: &Path) -> AppState {
        AppState::default().with_autosave_dir(dir.to_path_buf())
    }

    /// The names in `dir`, without the folder of the records.
    fn files(dir: &Path) -> Vec<String> {
        let all = std::fs::read_dir(dir).expect("dir").flatten();
        let names = all.map(|e| e.file_name().to_string_lossy().into_owned());
        names.filter(|n| n != "open").collect()
    }

    fn records(dir: &Path) -> usize {
        std::fs::read_dir(dir.join("open")).map_or(0, |d| d.count())
    }

    /// Definition of done: autosave is written and recovered.
    #[test]
    fn autosave_is_written_after_the_interval_and_recovered_after_a_crash() {
        let dir = tempfile::tempdir().expect("tmp");
        let io = IoThreads::start().expect("io");
        let mut a = Autosaver::new(Some(dir.path().to_path_buf()), 60);
        let mut doc = valley();
        doc.path = Some(dir.path().join("mine/v.terrane"));
        assert_eq!(a.tick(0.0, &doc, &io), None);
        assert_eq!(a.tick(30.0, &doc, &io), None, "interval not over");
        let left = a.next_look(30.0, &doc).expect("a frame is needed");
        assert!((left.as_secs_f64() - 30.0).abs() < 0.01, "{left:?}");
        assert!(!a.is_saving());
        assert_eq!(a.tick(170.0, &doc, &io), None, "save started");
        assert!(a.is_saving());
        let ev = wait(&mut a, 171.0, &doc, &io).expect("saved");
        let AutosaveEvent::Saved(path) = ev else {
            panic!("{ev:?}");
        };
        let name = path.file_name().expect("name").to_string_lossy();
        assert!(name.starts_with("Valley_one-"), "{name}");
        assert_eq!(a.last_saved(), Some(path.as_path()));
        // the same revision is not written again
        assert_eq!(a.tick(400.0, &doc, &io), None);
        assert!(!a.is_saving());
        assert_eq!(a.next_look(400.0, &doc), None, "an idle window sleeps");

        // another window does not offer the work of a run that goes on, and cannot take it
        assert_eq!(left_over(dir.path()), None);
        let mut other = state(dir.path());
        assert!(recover_into(&mut other, &path).is_err());
        assert!(path.exists());

        // the process is gone (the system drops the lock); its number may be in use again
        drop(a);
        let r = left_over(dir.path()).expect("offered");
        assert_eq!((r.process, &r.autosave), (std::process::id(), &path));
        let warnings = recover_into(&mut other, &r.autosave).expect("recover");
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(other.doc.is_dirty());
        assert_eq!(other.doc.path, doc.path, "Save does not ask for a name");
        assert_eq!(other.doc.fingerprint()["nodes"], doc.fingerprint()["nodes"]);

        // one window has it now; the file stays until that window has its own
        assert_eq!(left_over(dir.path()), None);
        assert!(path.exists());
        let own = other.autosave.save_now(&other.doc).expect("save");
        assert_eq!(
            files(dir.path()),
            [own.file_name().expect("name").to_string_lossy()]
        );
        drop(other);
        assert_eq!(left_over(dir.path()).expect("offered").autosave, own);
        record::stop_offering(dir.path(), &own);
        assert_eq!(left_over(dir.path()), None);
        assert!(own.exists() && records(dir.path()) == 0);
    }

    #[test]
    fn a_normal_end_leaves_nothing() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        s.doc = valley();
        s.autosave.save_now(&s.doc).expect("save");
        assert_eq!((files(dir.path()).len(), records(dir.path())), (1, 2));
        // New, Open, Quit without saving
        s.replace_document(Document::default());
        assert_eq!((files(dir.path()).len(), records(dir.path())), (0, 0));

        // saved normally, with and without a later edit in the autosave
        s.doc = valley();
        s.autosave.save_now(&s.doc).expect("save");
        let revision = s.doc.revision();
        s.autosave.saved(&s.doc, revision - 1);
        assert_eq!(files(dir.path()).len(), 1, "it has a newer change");
        s.doc.mark_saved(None);
        s.autosave.saved(&s.doc, revision);
        assert_eq!((files(dir.path()).len(), records(dir.path())), (0, 0));
    }

    /// The user discards the document while its autosave is written.
    #[test]
    fn a_save_in_flight_leaves_nothing_after_a_discard() {
        let dir = tempfile::tempdir().expect("tmp");
        let a = Autosaver::new(Some(dir.path().to_path_buf()), 60);
        let write = a.write_of(dir.path().to_path_buf(), &valley());
        lock(&a.files).discard();
        write.run(&a.files).expect("written");
        assert_eq!((files(dir.path()).len(), records(dir.path())), (0, 0));
    }

    #[test]
    fn two_windows_with_the_same_name_do_not_share_a_file() {
        let dir = tempfile::tempdir().expect("tmp");
        let (mut a, mut b) = (state(dir.path()), state(dir.path()));
        (a.doc, b.doc) = (valley(), valley());
        let (p, q) = (
            a.autosave.save_now(&a.doc).expect("a"),
            b.autosave.save_now(&b.doc).expect("b"),
        );
        assert_ne!(p, q);
        b.replace_document(Document::default());
        assert!(p.exists() && !q.exists());
    }

    #[test]
    fn work_that_must_not_be_offered() {
        let dir = tempfile::tempdir().expect("tmp");
        // of 1.1.6 and older: a file without a record
        let old = dir.path().join("Old.terrane");
        valley().project.save(&old).expect("old");
        assert_eq!(left_over(dir.path()), None);
        assert!(old.exists());
        // without changes (saved for the start after a graphics reset)
        let mut s = state(dir.path());
        let path = s.autosave.save_now(&s.doc).expect("save");
        drop(s);
        assert_eq!(left_over(dir.path()), None);
        assert!(path.exists(), "that start needs it");
        let old = SystemTime::now() - Duration::from_secs(100);
        let file = std::fs::File::options().write(true).open(&path);
        file.expect("open").set_modified(old).expect("time");
        assert_eq!(left_over(dir.path()), None);
        assert_eq!((files(dir.path()).len(), records(dir.path())), (1, 0));
        // a record that names a file of another folder removes no such file
        let outside = tempfile::tempdir().expect("tmp");
        let file = outside.path().join("x.terrane");
        valley().project.save(&file).expect("x");
        let entry = Record {
            process: 1,
            started: 1,
            autosave: file.clone(),
            project: None,
            unsaved: false,
        };
        let mut claim = Claim::create(dir.path(), "x").expect("claim");
        claim.write(&entry).expect("write");
        drop(claim);
        assert_eq!(left_over(dir.path()), None);
        assert!(file.exists());
    }

    /// `terrane v.terrane`, and the next start is in another folder.
    #[test]
    fn a_record_names_the_whole_path_of_the_project() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut s = state(dir.path());
        s.doc = valley();
        s.doc.path = Some("v.terrane".into());
        s.autosave.save_now(&s.doc).expect("save");
        drop(s);
        let project = left_over(dir.path()).expect("offered").project;
        let here = std::env::current_dir().expect("folder");
        assert_eq!(project, Some(here.join("v.terrane")));
    }

    /// The project was saved after the autosave: Save must ask before it writes old work there.
    #[test]
    fn recovered_work_does_not_go_over_a_newer_project() {
        let dir = tempfile::tempdir().expect("tmp");
        let project = dir.path().join("v.project");
        let mut s = state(dir.path());
        s.doc = valley();
        s.doc.path = Some(project.clone());
        let path = s.autosave.save_now(&s.doc).expect("save");
        drop(s);
        let later = SystemTime::now() + Duration::from_secs(60);
        let file = std::fs::File::create(&project).expect("project");
        file.set_modified(later).expect("time");
        let mut s = state(dir.path());
        recover_into(&mut s, &path).expect("recover");
        assert_eq!(s.doc.path, None);
    }

    #[test]
    fn after_a_restart_the_document_is_as_it_was() {
        let dir = tempfile::tempdir().expect("tmp");
        for unsaved in [true, false] {
            let mut s = state(dir.path());
            s.doc = valley();
            let path = s.autosave.save_now(&s.doc).expect("save");
            let id = s.doc.fingerprint();
            drop(s);
            let mut s = state(dir.path());
            let project = Some(dir.path().join("v.project"));
            recover_after_restart(&mut s, &path, project.clone(), unsaved).expect("reopen");
            assert_eq!((s.doc.is_dirty(), &s.doc.path), (unsaved, &project));
            assert_eq!(s.doc.fingerprint(), id);
            assert_eq!(path.exists(), unsaved, "kept while it is the only copy");
            assert_eq!(left_over(dir.path()), None);
            s.replace_document(Document::default());
            assert_eq!((files(dir.path()).len(), records(dir.path())), (0, 0));
        }
    }

    #[test]
    fn save_now_disabled_and_missing_folders() {
        let dir = tempfile::tempdir().expect("tmp");
        let io = IoThreads::start().expect("io");
        let mut a = Autosaver::new(Some(dir.path().join("sub")), 1);
        let doc = valley();
        assert!(a.save_now(&doc).expect("save now").exists());
        let mut b = Autosaver::new(Some(dir.path().to_path_buf()), 1);
        b.configure(false, 1);
        assert_eq!(b.tick(0.0, &doc, &io), None);
        assert_eq!(b.tick(10.0, &doc, &io), None);
        assert!(!b.is_saving());
        assert_eq!(left_over(&dir.path().join("none")), None);
        assert!(format!("{:?}", Autosaver::default()).contains("Autosaver"));
        let mut c = Autosaver::new(Some("/proc/none".into()), 1);
        assert!(c.save_now(&doc).is_err());
    }
}
