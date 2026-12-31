//! Which run of the app has which autosave. Owner: A1.
//!
//! A file in the autosave folder does not prove a crash: another window of Terrane uses the same
//! folder. So each run with an autosave has two small files in `<autosave folder>/open/`: the
//! [`Record`] and a lock file. The run holds the lock; the system takes it away when the process
//! ends in any way, so a process number that is in use again proves nothing and is not looked at.
//! A run that ends normally removes both. Where the folder has no locks, nothing is offered.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use terrane_core::project::format::assets_dir;
use terrane_core::project::resources::write_atomic;

/// Longest time from the last save of a run to its next start after a graphics reset.
const RESTART: Duration = Duration::from_secs(60);

const DIR: &str = "open";
const RECORD: &str = "json";
const LOCK: &str = "lock";

/// The autosave of one run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// Process number and start time (Unix seconds), for a person who reads the file.
    pub process: u32,
    pub started: u64,
    pub autosave: PathBuf,
    /// The project file of the document.
    pub project: Option<PathBuf>,
    /// The autosave has changes that are not in the project file.
    pub unsaved: bool,
}

/// The files of one run, locked by this process.
#[derive(Debug)]
pub(super) struct Claim {
    record: PathBuf,
    lock: PathBuf,
    /// The autosave that goes away with the record.
    autosave: Option<PathBuf>,
    _held: File,
}

impl Claim {
    /// The files of this run, named `id`, for the autosave folder `dir`.
    pub fn create(dir: &Path, id: &str) -> io::Result<Self> {
        let dir = dir.join(DIR);
        std::fs::create_dir_all(&dir)?;
        let lock = dir.join(format!("{id}.{LOCK}"));
        Ok(Self {
            record: dir.join(format!("{id}.{RECORD}")),
            autosave: None,
            _held: hold(&lock)?,
            lock,
        })
    }

    /// Take over the files of a run that is gone. An error when the run still goes on.
    fn take(record: &Path) -> io::Result<(Self, Record)> {
        let lock = record.with_extension(LOCK);
        let held = hold(&lock)?;
        // read it under the lock: the run can have ended normally just now
        let r = std::fs::read(record)
            .and_then(|b| serde_json::from_slice::<Record>(&b).map_err(io::Error::from))
            .and_then(|r| {
                // the autosave goes away with its record: only a file of this folder
                let folder = record.parent().and_then(Path::parent);
                let ours = r.autosave.parent() == folder;
                ours.then_some(r).ok_or(io::ErrorKind::InvalidData.into())
            });
        let claim = |autosave| Self {
            record: record.to_path_buf(),
            lock,
            autosave,
            _held: held,
        };
        match r {
            Ok(r) => Ok((claim(Some(r.autosave.clone())), r)),
            Err(e) => {
                claim(None).remove();
                Err(e)
            }
        }
    }

    pub fn write(&mut self, r: &Record) -> io::Result<()> {
        write_atomic(&self.record, &serde_json::to_vec_pretty(r)?)?;
        self.autosave = Some(r.autosave.clone());
        Ok(())
    }

    /// Remove the record and its autosave.
    pub fn remove(self) {
        if let Some(p) = &self.autosave {
            remove_autosave(p);
        }
        self.remove_record();
    }

    /// Remove the record; the autosave stays in the folder.
    pub fn remove_record(self) {
        let _ = std::fs::remove_file(&self.record);
        let _ = std::fs::remove_file(&self.lock);
    }
}

fn hold(lock: &Path) -> io::Result<File> {
    let mut options = File::options();
    let file = options
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(io::ErrorKind::ResourceBusy.into()),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

pub(super) fn remove_autosave(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(assets_dir(path));
}

/// The record files in the autosave folder `dir`.
fn records(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir.join(DIR)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == RECORD))
        .collect()
}

/// The newest unsaved work in `dir` of a run that is gone. Old records without unsaved work are
/// removed.
pub fn left_over(dir: &Path) -> Option<Record> {
    let mut newest = None;
    for file in records(dir) {
        let Ok((claim, r)) = Claim::take(&file) else {
            continue;
        };
        let written = std::fs::metadata(&r.autosave).and_then(|m| m.modified());
        match written {
            Ok(t) if r.unsaved => {
                if newest.as_ref().is_none_or(|(n, _)| t > *n) {
                    newest = Some((t, r));
                }
            }
            // a run that starts again after a graphics reset takes it over in a moment
            Ok(t) if t.elapsed().is_ok_and(|age| age < RESTART) => {}
            _ => claim.remove(),
        }
    }
    newest.map(|(_, r)| r)
}

/// Take over the autosave `path` of a run that is gone; `None`: it has no record.
pub(super) fn take(dir: &Path, path: &Path) -> io::Result<Option<(Claim, Record)>> {
    for file in records(dir) {
        let is_it = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Record>(&b).ok())
            .is_some_and(|r| r.autosave == path);
        if is_it {
            return Claim::take(&file).map(Some);
        }
    }
    Ok(None)
}

/// Do not offer the autosave `path` again. The file stays.
pub fn stop_offering(dir: &Path, path: &Path) {
    if let Ok(Some((claim, _))) = take(dir, path) {
        claim.remove_record();
    }
}
