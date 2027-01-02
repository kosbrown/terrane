//! The folder of the build reports: `builds`, next to the log folder.
//!
//! Each build has a file with its facts (`terrane-build-<time>-<process>.jsonl`), and after its
//! end a report with the same name (`.txt`). The app holds a lock on the facts while it writes
//! them, and the system takes the lock away with the process. So facts without a lock and without
//! a report are of a build that lost its app.

use std::fs::{File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::super::{boot_id, log, private::SharedPrivate};
use super::{End, Ending, Fact, Facts, What, text};
use crate::failure::utc;

/// Start of the name of each file.
pub const PREFIX: &str = "terrane-build-";
/// Builds that stay in the folder.
pub const KEEP: usize = 20;
/// An empty file that is younger belongs to a build that starts just now.
const FRESH: Duration = Duration::from_secs(10);

/// So many bytes go from the end of the facts when the disk is full.
const END_ROOM: u64 = 8192;

/// The folder for the builds of an app that has its log in `log_dir`.
pub fn dir_of(log_dir: &Path) -> Option<PathBuf> {
    Some(log_dir.parent()?.join("builds"))
}

/// The facts of a build that runs: the file, and its lock.
pub(super) struct Out {
    pub path: PathBuf,
    file: File,
    /// The last line can be there only in part.
    broken: bool,
}

impl Out {
    pub fn create(dir: &Path) -> std::io::Result<Self> {
        log::make_dir(dir)?;
        let time = time_now();
        let pid = std::process::id();
        for n in 1..1000 {
            // two builds in one second
            let more = if n == 1 {
                String::new()
            } else {
                format!("-{n}")
            };
            let path = dir.join(format!("{PREFIX}{time}-{pid}{more}.jsonl"));
            match log::private_file()
                .create_new(true)
                .append(true)
                .open(&path)
            {
                Ok(file) => {
                    // a file system without locks: the facts are more important
                    let _ = file.try_lock();
                    return Ok(Self {
                        path,
                        file,
                        broken: false,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    }

    /// Write one line. It is with the system then: a stop of the app does not take it away.
    pub fn write(&mut self, fact: &Fact) -> std::io::Result<()> {
        let mut line = serde_json::to_string(fact)?;
        line.push('\n');
        if self.broken {
            line.insert(0, '\n');
        }
        let done = self.file.write_all(line.as_bytes());
        self.broken = done.is_err();
        done
    }

    /// Write the last line. On a full disk it takes the place of the lines before: a build without
    /// an end looks like a build that lost its app.
    pub fn write_end(&mut self, fact: &Fact) -> std::io::Result<()> {
        self.write(fact).or_else(|_| {
            let size = self.file.metadata()?.len();
            self.file.set_len(size.saturating_sub(END_ROOM))?;
            self.write(fact)
        })
    }

    /// A second handle, to send the lines to the disk while others write.
    pub fn handle(&self) -> Option<File> {
        self.file.try_clone().ok()
    }
}

/// Write the report next to the facts: the whole report or none.
pub(in crate::debug) fn write_report(facts: &Path, report: &str) -> std::io::Result<PathBuf> {
    let (path, new) = (facts.with_extension("txt"), facts.with_extension("new"));
    let mut options = log::private_file();
    let done = options
        .write(true)
        .truncate(true)
        .open(&new)
        .and_then(|mut f| {
            f.write_all(report.as_bytes())?;
            f.sync_data()
        })
        .and_then(|()| std::fs::rename(&new, &path));
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done.map(|()| path)
}

fn has_report(facts: &Path) -> bool {
    std::fs::metadata(facts.with_extension("txt")).is_ok_and(|m| m.len() > 0)
}

/// The time in the name of a file with facts, "20270101235748"; `None`: a file of somebody else.
fn time_of(name: &str) -> Option<&str> {
    let id = name.strip_prefix(PREFIX)?.strip_suffix(".jsonl")?;
    let mut parts = id.split('-');
    let time = parts.next().filter(|t| t.len() == 14)?;
    let all = || id.split('-');
    let digits = all().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    (digits && matches!(all().count(), 2 | 3)).then_some(time)
}

/// The time now as in the name of a file.
fn time_now() -> String {
    let time = utc(SystemTime::now());
    time.chars().filter(char::is_ascii_digit).collect()
}

/// The facts in `dir`, the newest first.
fn all(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let now = time_now();
    let key = |p: PathBuf| {
        let name = p.file_name()?.to_str()?;
        // after the clock was set back, a name from later is an old build
        let old = time_of(name)? <= now.as_str();
        Some((old, p))
    };
    let mut all: Vec<_> = files.filter_map(|e| key(e.path())).collect();
    all.sort();
    all.into_iter().rev().map(|(_, p)| p).collect()
}

/// Remove the oldest builds. A build that another window makes now stays.
pub(super) fn prune(dir: &Path) {
    for path in all(dir).into_iter().skip(KEEP) {
        let free =
            File::open(&path).is_ok_and(|f| !matches!(f.try_lock(), Err(TryLockError::WouldBlock)));
        if free {
            let _ = std::fs::remove_file(path.with_extension("txt"));
            let _ = std::fs::remove_file(path.with_extension("new"));
            let _ = std::fs::remove_file(path);
        }
    }
}

/// A build that lost its app.
#[derive(Clone, Debug)]
pub struct Lost {
    /// The process of the app.
    pub app: u32,
    /// When the build started, Unix seconds.
    pub at: f64,
    pub path: PathBuf,
    pub text: String,
}

/// Write a report for each build in `dir` that has none. Returns those that have no end.
pub fn recover(dir: &Path, private: &SharedPrivate) -> Vec<Lost> {
    let mut lost = Vec::new();
    for path in all(dir) {
        if has_report(&path) {
            continue;
        }
        let Ok(file) = File::options().append(true).read(true).open(&path) else {
            continue;
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock | TryLockError::Error(_)) => continue,
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if bytes.is_empty() {
            let age = file.metadata().and_then(|m| m.modified());
            let age = age.ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > FRESH) {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        let mut facts = Facts::read(&String::from_utf8_lossy(&bytes));
        if facts.end.is_none() {
            let now = boot_id();
            let new_boot = !facts.start.boot.is_empty() && facts.start.boot != now;
            let fact = Fact {
                t: facts.last,
                what: What::End(End {
                    lost: true,
                    new_boot,
                    ..End::default()
                }),
            };
            let mut out = Out {
                path: path.clone(),
                file,
                broken: true,
            };
            let _ = out.write(&fact);
            facts.add(fact);
        }
        let text = text::report(&facts.without_names(private));
        // without room on the disk the next start tries it again
        let written = write_report(&path, &text);
        // a build with an end had only no room for its report
        let no_end = facts.end.as_ref().is_some_and(|e| e.lost);
        if let Ok(path) = written
            && no_end
        {
            lost.push(Lost {
                app: facts.start.app,
                at: facts.start.at,
                path,
                text,
            });
        }
    }
    lost
}

/// A build in the list of the earlier builds.
#[derive(Clone, Debug, PartialEq)]
pub struct Earlier {
    /// Unix seconds.
    pub at: f64,
    pub size: [u32; 2],
    pub ending: Ending,
    pub seconds: f64,
    /// The highest memory of the build process.
    pub memory: u64,
}

/// The builds in `dir` that ended, the newest first.
pub fn earlier(dir: &Path) -> Vec<Earlier> {
    let read = |path: PathBuf| {
        let f = Facts::read(&String::from_utf8_lossy(&std::fs::read(path).ok()?));
        f.end.as_ref()?;
        Some(Earlier {
            at: f.start.at,
            size: f.start.size,
            ending: f.ending(),
            seconds: f.last,
            memory: f.peaks().build,
        })
    };
    all(dir).into_iter().take(KEEP).filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_terrane_count_and_a_name_from_later_is_old() {
        assert!(time_of("terrane-build-20270101235748-304152.jsonl").is_some());
        assert!(time_of("terrane-build-20270101235748-304152-2.jsonl").is_some());
        for no in [
            "terrane-build-mine.jsonl",
            "terrane-build-20270101235748-304152 (copy).jsonl",
            "terrane-build-20270101235748.jsonl",
            "terrane-build-20270101235748-.jsonl",
        ] {
            assert!(time_of(no).is_none(), "{no}");
        }
        let d = tempfile::tempdir().expect("a folder");
        for time in ["20990101000000", "20250101000000", "20250201000000"] {
            let name = format!("{PREFIX}{time}-1.jsonl");
            std::fs::write(d.path().join(name), "").expect("a file");
        }
        let all = all(d.path());
        let name = |i: usize| all[i].to_string_lossy().into_owned();
        assert!(name(0).contains("20250201") && name(2).contains("20990101"));
    }
}
