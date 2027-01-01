//! The log file of debug mode: `$XDG_STATE_HOME/terrane/logs/terrane.log`.
//!
//! Each line is one JSON object, as the app writes them with `--log-json`: `{"ts": <unix
//! seconds>, "level": "debug"|"info"|"warn"|"error", "target": "...", "msg": "..."}`, and the number of the process
//! in `pid`, because two windows write to the same file. Personal
//! data is taken out before a line leaves the caller ([`super::private`]), so the file and the
//! report hold the same clean text.
//!
//! A [`Log`] has one writer thread and a queue with a limit. When the disk is slow and the queue
//! is full, lines are dropped and counted; the UI never waits. The file has a limit too: at
//! [`MAX_BYTES`] it becomes `terrane.1.log`, and the one before it goes.
//!
//! The log that is on now is also known to the whole process ([`line`]), because the host and
//! the panic hook have no app state. With debug mode off this costs one atomic read.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use super::private::{self, SharedPrivate};

/// The log file in the log folder.
pub const LOG_FILE: &str = "terrane.log";
/// The log file before it.
pub const OLD_LOG_FILE: &str = "terrane.1.log";
/// Largest size of one log file.
pub const MAX_BYTES: u64 = 2 << 20;
/// Lines that wait for the disk at most.
const QUEUE: usize = 1024;
/// Lines that the report takes.
pub const RECENT: usize = 200;
/// Longest message: a message that holds a whole document would fill the file.
const MAX_CHARS: usize = 2000;

/// Severity of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    /// The JSON name.
    pub const fn name(self) -> &'static str {
        match self {
            Level::Debug => "debug",
            Level::Info => "info",
            Level::Warn => "warn",
            Level::Error => "error",
        }
    }
}

/// One JSON line without its line end.
pub fn json_line(level: Level, target: &str, msg: &str, ts: f64) -> String {
    serde_json::json!({
        "ts": ts,
        "level": level.name(),
        "target": target,
        "msg": msg,
    })
    .to_string()
}

/// A line for the file: [`json_line`] and the number of this process.
fn file_line(level: Level, target: &str, msg: &str, ts: f64) -> String {
    let mut line = json_line(level, target, msg, ts);
    line.pop();
    line + &format!(",\"pid\":{}}}", std::process::id())
}

/// Now, in Unix seconds.
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// The log folder: `$XDG_STATE_HOME/terrane/logs`, else `$HOME/.local/state/terrane/logs`; it is
/// next to the autosaves.
pub fn default_dir() -> Option<PathBuf> {
    let autosave = terrane_core::project::format::autosave_dir()?;
    Some(autosave.parent()?.join("logs"))
}

/// Make the log folder; only the user can read what is in it.
pub(super) fn make_dir(dir: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(dir)
}

/// Options for a file that only the user can read.
pub(super) fn private_file() -> std::fs::OpenOptions {
    let mut o = File::options();
    o.create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o
}

/// A line that was written, without personal data.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: f64,
    pub level: Level,
    pub target: String,
    pub text: String,
}

/// A log that is on.
pub struct Log {
    private: SharedPrivate,
    /// `None` when there is no file: the lines are then only for the report.
    queue: Option<SyncSender<String>>,
    dropped: Arc<AtomicU64>,
    recent: Mutex<VecDeque<Line>>,
}

/// Owns the writer thread: dropping it writes the lines that wait, and closes the file.
pub struct LogGuard {
    log: Option<Arc<Log>>,
    writer: Option<JoinHandle<()>>,
}

impl LogGuard {
    /// Start a log in `dir`, with files of at most `max` bytes. With an error there is still a
    /// log, without a file.
    pub fn start(
        dir: Option<&Path>,
        max: u64,
        private: SharedPrivate,
    ) -> (Self, Option<std::io::Error>) {
        let dropped = Arc::new(AtomicU64::new(0));
        let file = dir.map(|d| Writer::open(d, max, dropped.clone()));
        let started = match file {
            None => Ok(None),
            Some(Err(e)) => Err(e),
            Some(Ok(w)) => {
                let (tx, rx) = sync_channel(QUEUE);
                std::thread::Builder::new()
                    .name("terrane-log".into())
                    .spawn(move || w.run(&rx))
                    .map(|t| Some((tx, t)))
            }
        };
        let (parts, error) = match started {
            Ok(p) => (p, None),
            Err(e) => (None, Some(e)),
        };
        let (queue, writer) = parts.unzip();
        let log = Log {
            private,
            queue,
            dropped,
            recent: Mutex::default(),
        };
        let guard = Self {
            log: Some(Arc::new(log)),
            writer,
        };
        (guard, error)
    }

    pub fn log(&self) -> Option<&Arc<Log>> {
        self.log.as_ref()
    }

    /// Lines go to a file.
    pub fn has_file(&self) -> bool {
        self.writer.is_some()
    }
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        // The writer ends when the last sender goes: that of this log, if no other thread writes
        // a line just now.
        if let Some(log) = self.log.take() {
            uninstall(&log);
            drop(log);
        }
        if let Some(t) = self.writer.take() {
            // a writer that panicked has nothing more to write
            let _ = t.join();
        }
    }
}

impl Log {
    /// Write a line. Never waits.
    pub fn line(&self, level: Level, target: &str, msg: &str) {
        let mut msg = self.clean(msg);
        if let Some((at, _)) = msg.char_indices().nth(MAX_CHARS) {
            msg.truncate(at);
            msg.push_str("...");
        }
        let at = now();
        if let Some(q) = &self.queue
            && let Err(TrySendError::Full(_)) = q.try_send(file_line(level, target, &msg, at))
        {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        if recent.len() == RECENT {
            recent.pop_front();
        }
        recent.push_back(Line {
            at,
            level,
            target: target.into(),
            text: msg,
        });
    }

    /// `text` without personal data.
    pub fn clean(&self, text: &str) -> String {
        private::clean_with(&self.private, text)
    }

    /// The last [`RECENT`] lines, oldest first.
    pub fn recent(&self) -> Vec<Line> {
        let recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        recent.iter().cloned().collect()
    }
}

/// The file end of a log.
struct Writer {
    dir: PathBuf,
    out: BufWriter<File>,
    size: u64,
    max: u64,
    dropped: Arc<AtomicU64>,
}

impl Writer {
    fn open(dir: &Path, max: u64, dropped: Arc<AtomicU64>) -> std::io::Result<Self> {
        make_dir(dir)?;
        let file = private_file().append(true).open(dir.join(LOG_FILE))?;
        let size = file.metadata()?.len();
        Ok(Self {
            dir: dir.to_path_buf(),
            out: BufWriter::new(file),
            size,
            max,
            dropped,
        })
    }

    fn run(mut self, rx: &Receiver<String>) {
        loop {
            // write to the disk when nothing waits: after a crash the last lines are there
            let line = match rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    let _ = self.out.flush();
                    rx.recv().ok()
                }
                line => line.ok(),
            };
            let Some(line) = line else { break };
            // Nobody can be told about an error here. A full disk must not stop the app.
            let _ = self.write(&line);
            let lost = self.dropped.swap(0, Ordering::Relaxed);
            if lost > 0 {
                let text = format!("{lost} lines were dropped");
                let _ = self.write(&file_line(Level::Warn, "terrane-log", &text, now()));
            }
        }
        let _ = self.out.flush();
    }

    fn write(&mut self, line: &str) -> std::io::Result<()> {
        let bytes = line.len() as u64 + 1;
        if self.size > 0 && self.size + bytes > self.max {
            self.out.flush()?;
            let path = self.dir.join(LOG_FILE);
            std::fs::rename(&path, self.dir.join(OLD_LOG_FILE))?;
            self.out = BufWriter::new(private_file().append(true).open(path)?);
            self.size = 0;
        }
        self.size += bytes;
        writeln!(self.out, "{line}")
    }
}

/// Whether [`CURRENT`] is set, without a lock.
static ON: AtomicBool = AtomicBool::new(false);
static CURRENT: RwLock<Option<Arc<Log>>> = RwLock::new(None);

/// Make `log` the one that [`line`] writes to.
pub fn install(log: Arc<Log>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(log);
    ON.store(true, Ordering::Release);
}

fn uninstall(log: &Arc<Log>) {
    let mut now = CURRENT.write().unwrap_or_else(|e| e.into_inner());
    if now.as_ref().is_some_and(|l| Arc::ptr_eq(l, log)) {
        ON.store(false, Ordering::Release);
        *now = None;
    }
}

/// Write a line to the log of debug mode, from any place in the process. `msg` runs only when
/// debug mode is on.
pub fn line(level: Level, target: &str, msg: impl FnOnce() -> String) {
    if !ON.load(Ordering::Acquire) {
        return;
    }
    // try: the panic hook can run while this thread holds the lock
    if let Ok(now) = CURRENT.try_read()
        && let Some(log) = now.as_ref()
    {
        log.line(level, target, &msg());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: &str = "test";

    fn start(dir: &Path, max: u64) -> LogGuard {
        let (guard, error) = LogGuard::start(Some(dir), max, SharedPrivate::default());
        assert!(error.is_none(), "{error:?}");
        guard
    }

    fn read(path: PathBuf) -> Vec<serde_json::Value> {
        let text = std::fs::read_to_string(path).expect("the file");
        let lines = text.lines().map(serde_json::from_str);
        lines.collect::<Result<_, _>>().expect("JSON lines")
    }

    #[test]
    fn lines_are_clean_json_in_a_file_of_the_user() {
        let d = tempfile::tempdir().expect("a folder");
        let dir = d.path().join("state/logs");
        let guard = start(&dir, MAX_BYTES);
        let log = guard.log().expect("on").clone();
        private::with(&log.private, |p| p.word("Emma"));
        log.line(Level::Warn, TARGET, "a \"b\"\nof Emma in /home/x y/z.png");
        log.line(Level::Debug, TARGET, &"ä".repeat(5000));
        let recent = log.recent();
        drop(log);
        assert!(guard.has_file());
        drop(guard);
        let lines = read(dir.join(LOG_FILE));
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["level"], "warn");
        assert_eq!(lines[0]["target"], TARGET);
        assert_eq!(lines[0]["msg"], "a \"b\"\nof <removed> in <path>.png");
        assert_eq!(lines[0]["pid"], std::process::id());
        assert!(lines[0]["ts"].as_f64().expect("a time") > 1e9);
        let long = lines[1]["msg"].as_str().expect("a text");
        assert_eq!(long.chars().count(), MAX_CHARS + 3);
        assert_eq!(recent.len(), 2);
        assert!(recent[0].text.contains("<removed>"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| p.metadata().expect("it is there").permissions().mode() & 0o777;
            assert_eq!(mode(&dir.join(LOG_FILE)), 0o600);
            assert_eq!(mode(&dir), 0o700);
        }
    }

    #[test]
    fn a_full_file_becomes_the_old_one() {
        let d = tempfile::tempdir().expect("a folder");
        for i in 0..3 {
            // a restart continues the same file
            let guard = start(d.path(), 1000);
            for k in 0..10 {
                let log = guard.log().expect("on");
                log.line(Level::Info, TARGET, &format!("line {}", i * 10 + k));
            }
        }
        let mut names: Vec<_> = std::fs::read_dir(d.path())
            .expect("the folder")
            .map(|e| e.expect("an entry").file_name())
            .collect();
        names.sort();
        assert_eq!(names, [OLD_LOG_FILE, LOG_FILE]);
        let mut all = read(d.path().join(OLD_LOG_FILE));
        all.extend(read(d.path().join(LOG_FILE)));
        for f in [LOG_FILE, OLD_LOG_FILE] {
            assert!(d.path().join(f).metadata().expect("it").len() <= 1000);
        }
        // the newest lines, without a gap
        for (i, line) in all.iter().rev().enumerate() {
            assert_eq!(line["msg"], format!("line {}", 29 - i));
        }
    }

    #[test]
    fn a_full_queue_drops_lines_and_counts_them() {
        let (tx, rx) = sync_channel(2);
        let dropped = Arc::new(AtomicU64::new(0));
        let log = Log {
            private: SharedPrivate::default(),
            queue: Some(tx),
            dropped: dropped.clone(),
            recent: Mutex::default(),
        };
        // nobody takes the lines: this would hang if a line waited
        (0..RECENT + 5).for_each(|i| log.line(Level::Info, TARGET, &format!("{i}")));
        assert_eq!(dropped.load(Ordering::Relaxed), RECENT as u64 + 3);
        assert_eq!(log.recent().len(), RECENT);
        drop(log);
        let d = tempfile::tempdir().expect("a folder");
        let w = Writer::open(d.path(), MAX_BYTES, dropped).expect("a file");
        w.run(&rx);
        let lines = read(d.path().join(LOG_FILE));
        assert_eq!(lines[1]["msg"], "203 lines were dropped");
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn a_folder_that_cannot_be_made_gives_an_error_and_a_log_without_a_file() {
        let d = tempfile::tempdir().expect("a folder");
        let file = d.path().join("file");
        std::fs::write(&file, "").expect("a file");
        let dir = Some(file.join("logs"));
        let (guard, error) = LogGuard::start(dir.as_deref(), MAX_BYTES, SharedPrivate::default());
        assert!(error.is_some() && !guard.has_file());
        let log = guard.log().expect("on");
        log.line(Level::Info, TARGET, "still here");
        assert_eq!(log.recent().len(), 1);
    }

    #[test]
    fn the_process_log_formats_only_while_it_is_on() {
        line(Level::Info, TARGET, || panic!("formatted while off"));
        let (guard, _) = LogGuard::start(None, MAX_BYTES, SharedPrivate::default());
        let log = guard.log().expect("on").clone();
        install(log.clone());
        line(Level::Info, TARGET, || "one".into());
        drop(guard);
        line(Level::Info, TARGET, || panic!("formatted after the end"));
        assert_eq!(log.recent().len(), 1);
    }
}
