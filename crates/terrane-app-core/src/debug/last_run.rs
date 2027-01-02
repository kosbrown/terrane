//! What the app did when it ended without a word: an abort, a signal, a stop by the system because
//! of too little memory, or a restart of the computer leave no crash file.
//!
//! While debug mode is on, a thread writes a small state file `running-*.json` into the log
//! folder every [`PERIOD`]: what runs now, the memory of the process and the free memory. A clean
//! end removes it. The next start finds the file of a process that is gone and writes
//! `terrane-crash-report-*.txt` next to the log. Nothing is sent anywhere.
//!
//! The process holds a lock on its file, and the system takes the lock away with the process,
//! however it ends. So two windows cannot mix up their files, and a new process with an old
//! number is no problem. Where files cannot be locked there is no state file.
//!
//! The UI thread only puts its state into [`Live`]; it never touches the disk here.

use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use terrane_core::eval::progress::{NodeProgress, NodeRun};
use terrane_core::graph::NodeId;
use terrane_core::perf_check::Board;

use super::build_report::store::{self, Lost};
use super::private::{self, SharedPrivate};
use super::{Memory, boot_id, crash, free_memory, gb, is_short, log, report};
use crate::failure::utc;

/// Time between two states in the file.
pub const PERIOD: Duration = Duration::from_secs(2);
/// How soon the thread sees a signal that ends the app.
const LOOK: Duration = Duration::from_millis(200);
const PREFIX: &str = "running-";
/// Start of the name of a report; the time and the number of the process follow.
pub const REPORT_PREFIX: &str = "terrane-crash-report-";
/// Reports that stay in the folder.
const KEEP: usize = 10;
/// Log lines of the lost run in its report.
const LOG_LINES: usize = 100;
/// How much of the end of a log file is read.
const LOG_BYTES: u64 = 512 << 10;
/// An empty file that is younger belongs to an app that starts just now.
const FRESH: Duration = Duration::from_secs(10);

/// The build that runs in its own process.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuildNow {
    pub pid: Option<u32>,
    pub res: u32,
    pub phase: String,
    pub done: u64,
    pub total: u64,
}

/// The running step of the preview.
#[derive(Clone)]
pub(super) struct PreviewNow {
    pub res: u32,
    pub progress: Arc<NodeProgress>,
    /// The words for the nodes, without private names.
    pub nodes: Arc<BTreeMap<NodeId, String>>,
}

/// What the app does now. The UI thread writes it, the thread of the state file reads it.
#[derive(Clone, Default)]
pub(super) struct Live {
    pub facts: Vec<String>,
    pub preview: Option<PreviewNow>,
    pub build: Option<BuildNow>,
    /// The lowest free memory since the present work began.
    pub lowest: Option<u64>,
}

impl Live {
    /// "Preview 1024 px, 5 of 12 nodes, now erosion.hydraulic_erosion (node 4)".
    fn work(&self, check: &Board) -> String {
        let mut all = Vec::new();
        if let Some(b) = &self.build {
            all.push(format!(
                "Build {} px, {}, {} of {} steps",
                b.res, b.phase, b.done, b.total
            ));
        }
        let with = |mut text: String, now: Vec<String>| {
            if !now.is_empty() {
                text += &format!(", now {}", now.join(" and "));
            }
            text
        };
        if let Some(c) = check.now() {
            let (done, of) = c.count();
            let text = format!(
                "Performance check {} {} px, {done} of {of} nodes",
                c.name, c.res
            );
            all.push(with(text, c.running()));
        }
        if let Some(p) = &self.preview {
            let (done, of) = (p.progress.done(), p.progress.len());
            let running = (p.progress.states())
                .filter(|(_, s)| *s == NodeRun::Running)
                .map(|(id, _)| p.nodes.get(&id).cloned().unwrap_or_default());
            let text = format!("Preview {} px, {done} of {of} nodes", p.res);
            all.push(with(text, running.collect()));
        }
        all.join("; ")
    }
}

/// The text of the state file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct State {
    version: String,
    pid: u32,
    /// Changes when the computer starts again.
    boot: String,
    started: f64,
    at: f64,
    /// Memory of the process, bytes.
    memory: u64,
    highest: u64,
    /// Memory of the build process.
    build: Option<u64>,
    free: Option<u64>,
    lowest: Option<u64>,
    total: Option<u64>,
    /// What runs; empty: nothing.
    work: String,
    facts: Vec<String>,
}

/// How the thread ends.
enum Stop {
    /// The app ends as it should: the file goes.
    Clean,
    /// The app panics: the file stays for the next start.
    Keep,
}

/// Writes the state file until it drops.
pub(super) struct Watch {
    stop: Sender<Stop>,
    thread: Option<JoinHandle<()>>,
    clean: bool,
}

impl Watch {
    /// `signals`: also look for the signals that ask the app to end (only the real app, not one
    /// of a test).
    pub fn start(
        dir: &Path,
        private: SharedPrivate,
        live: Arc<Mutex<Live>>,
        check: Arc<Board>,
        signals: bool,
    ) -> Option<Self> {
        let (stop, rx) = channel();
        let dir = dir.to_path_buf();
        let run = move || {
            let Some(file) = StateFile::create(&dir) else {
                return;
            };
            let writer = Writer {
                file,
                private,
                live,
                check,
                started: log::now(),
                boot: boot_id(),
            };
            let signals = signals.then(Signals::take).flatten();
            writer.run(&rx, signals.as_ref());
        };
        let thread = std::thread::Builder::new()
            .name("terrane-state".into())
            .spawn(run)
            .ok()?;
        Some(Self {
            stop,
            thread: Some(thread),
            clean: false,
        })
    }

    /// This end is a clean one, also when it comes during a panic.
    pub fn end_clean(&mut self) {
        self.clean = true;
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let keep = std::thread::panicking() && !self.clean;
        // without the thread nobody takes it
        let _ = self.stop.send(if keep { Stop::Keep } else { Stop::Clean });
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct StateFile {
    path: PathBuf,
    /// Holds the lock.
    file: File,
}

impl StateFile {
    fn create(dir: &Path) -> Option<Self> {
        log::make_dir(dir).ok()?;
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        let name = format!("{PREFIX}{}-{}.json", std::process::id(), nanos.as_nanos());
        let path = dir.join(name);
        let file = log::private_file().write(true).open(&path).ok()?;
        // it waits only for the search of another start, which looks at the new file for a moment
        if file.lock().is_err() {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        Some(Self { path, file })
    }

    /// Write over the old state. What is left of a longer one is cut after it: a reader takes the
    /// first JSON value.
    fn write(&mut self, state: &State) -> std::io::Result<()> {
        let text = serde_json::to_string(state)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(text.as_bytes())?;
        self.file.set_len(text.len() as u64)
    }
}

struct Writer {
    file: StateFile,
    private: SharedPrivate,
    live: Arc<Mutex<Live>>,
    check: Arc<Board>,
    started: f64,
    boot: String,
}

impl Writer {
    fn run(mut self, rx: &Receiver<Stop>, signals: Option<&Signals>) {
        let mut next = Instant::now();
        let mut first = true;
        loop {
            if Instant::now() >= next {
                // a full disk must not stop the app, and nobody can be told here
                let _ = self.beat();
                if std::mem::take(&mut first) {
                    // without this a hard restart soon after the start leaves an empty file
                    let _ = self.file.file.sync_all();
                }
                next = Instant::now() + PERIOD;
            }
            match rx.recv_timeout(LOOK) {
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(signal) = signals.and_then(Signals::asked) {
                        // the user or the desktop ends the app: this is no crash
                        let _ = std::fs::remove_file(&self.file.path);
                        let _ = signal_hook::low_level::emulate_default_handler(signal);
                    }
                }
                Ok(Stop::Keep) => {
                    let _ = self.beat();
                    return;
                }
                Ok(Stop::Clean) | Err(RecvTimeoutError::Disconnected) => {
                    let _ = std::fs::remove_file(&self.file.path);
                    return;
                }
            }
        }
    }

    fn beat(&mut self) -> std::io::Result<()> {
        let memory = Memory::of("self");
        let (free, total) = free_memory().unzip();
        let live = {
            let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
            let works = live.build.is_some() || live.preview.is_some() || self.check.is_running();
            live.lowest = match (live.lowest.filter(|_| works), free) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            live.clone()
        };
        let clean = |t: &String| private::clean_with(&self.private, t);
        let build = live.build.as_ref().and_then(|b| b.pid);
        let state = State {
            version: env!("CARGO_PKG_VERSION").into(),
            pid: std::process::id(),
            boot: self.boot.clone(),
            started: self.started,
            at: log::now(),
            memory: memory.map_or(0, |m| m.now),
            highest: memory.map_or(0, |m| m.highest),
            build: build.and_then(|p| Some(Memory::of(&p.to_string())?.now)),
            free,
            lowest: live.lowest,
            total,
            work: clean(&live.work(&self.check)),
            facts: live.facts.iter().map(clean).collect(),
        };
        self.file.write(&state)
    }
}

/// The signals that ask the app to end: SIGTERM, SIGINT and SIGHUP. The desktop sends them when
/// the user logs out. They still end the app, a moment later.
struct Signals {
    asked: Arc<AtomicUsize>,
    /// The signals do what they do without this code.
    usual: Arc<AtomicBool>,
}

/// Whether the text of `/proc/self/status` says that the process ignores `signal`.
fn ignored(status: &str, signal: i32) -> bool {
    let mask = status.lines().find_map(|l| l.strip_prefix("SigIgn:"));
    let mask = mask.and_then(|m| u64::from_str_radix(m.trim(), 16).ok());
    mask.is_some_and(|m| (m >> (signal - 1)) & 1 == 1)
}

impl Signals {
    fn take() -> Option<Self> {
        static ALL: OnceLock<Option<(Arc<AtomicUsize>, Arc<AtomicBool>)>> = OnceLock::new();
        let all = ALL.get_or_init(|| {
            use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};
            use signal_hook::flag;
            let (asked, usual) = (Arc::default(), Arc::new(AtomicBool::new(true)));
            let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
            for s in [SIGTERM, SIGINT, SIGHUP] {
                // `nohup` and some scripts start the app so that it goes on after this signal
                if ignored(&status, s) {
                    continue;
                }
                // in this order: the second signal ends the app at once
                flag::register_conditional_default(s, Arc::clone(&usual)).ok()?;
                flag::register_usize(s, Arc::clone(&asked), s.unsigned_abs() as usize).ok()?;
                flag::register(s, Arc::clone(&usual)).ok()?;
            }
            Some((asked, usual))
        });
        let (asked, usual) = all.clone()?;
        usual.store(false, Ordering::SeqCst);
        Some(Self { asked, usual })
    }

    fn asked(&self) -> Option<i32> {
        match self.asked.load(Ordering::SeqCst) {
            0 => None,
            s => i32::try_from(s).ok(),
        }
    }
}

impl Drop for Signals {
    fn drop(&mut self) {
        self.usual.store(true, Ordering::SeqCst);
    }
}

/// The new reports of a [`Search`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Runs of the app.
    pub runs: usize,
    /// Builds that are in no report about a run of the app.
    pub builds: usize,
}

/// The search for runs that did not end as they should, on a thread of its own.
pub struct Search(Receiver<Found>);

impl Search {
    pub fn start(dir: PathBuf, private: SharedPrivate) -> Option<Self> {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("terrane-last-run".into())
            .spawn(move || tx.send(find_all(&dir, &private)))
            .ok()?;
        Some(Self(rx))
    }

    /// The number of new reports, when the search is at its end.
    pub fn poll(&self) -> Option<Found> {
        match self.0.try_recv() {
            Ok(n) => Some(n),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Found::default()),
        }
    }
}

/// The builds and the runs that lost their app. The report about a run has the one about its build
/// in it, so the user has one file to send.
fn find_all(dir: &Path, private: &SharedPrivate) -> Found {
    let builds = store::dir_of(dir);
    let mut lost = builds.map_or_else(Vec::new, |d| store::recover(&d, private));
    let runs = find(dir, private, &mut lost).len();
    // with debug mode off the run has no report: the crash goes to the one of the build
    for b in &lost {
        if let Some(crash) = crash_of(dir, b.app, b.at) {
            let crash = report::known(private, &crash);
            let _ = store::write_report(&b.path, &format!("{}\nCrash\n{crash}", b.text));
        }
    }
    let builds = lost.len();
    Found { runs, builds }
}

/// Write a report for each run in `dir` that ended without a clean end. Returns their files. The
/// builds of these runs go from `lost` into their reports.
pub fn find(dir: &Path, private: &SharedPrivate, lost: &mut Vec<Lost>) -> Vec<PathBuf> {
    let Ok(all) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut reports = Vec::new();
    for path in all.flatten().map(|e| e.path()) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if !name.starts_with(PREFIX) {
            continue;
        }
        // the lock is free: no process writes this file any more
        let Ok(mut file) = File::options().read(true).write(true).open(&path) else {
            continue;
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock | TryLockError::Error(_)) => continue,
        }
        if is_gone(&file) {
            continue;
        }
        let mut text = String::new();
        // a text that cannot be read is no state; the report says so
        let _ = file.read_to_string(&mut text);
        if text.is_empty() {
            let age = file.metadata().and_then(|m| m.modified());
            let age = age.ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > FRESH) {
                let _ = std::fs::remove_file(&path);
            }
            continue;
        }
        let state = serde_json::Deserializer::from_str(&text).into_iter::<State>();
        let state = state.flatten().next().unwrap_or_default();
        // a process number comes again, so the time counts too
        let of_run = |b: &Lost| b.app == state.pid && b.at >= state.started - 5.0;
        let build = lost.iter().rposition(of_run).map(|i| lost.remove(i));
        let build = build.map(|b| b.text);
        let report = lost_run(dir, &state, build.as_deref(), private);
        match write_report(dir, &report, state.pid) {
            Ok(file) => {
                reports.push(file);
                let _ = std::fs::remove_file(&path);
            }
            // the next start tries it again
            Err(_) => continue,
        }
    }
    reports
}

/// Another start has removed the file while this one waited for it.
fn is_gone(file: &File) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        file.metadata().map_or(true, |m| m.nlink() == 0)
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        false
    }
}

/// Write a report next to the log; the oldest ones go.
pub fn write_report(dir: &Path, text: &str, pid: u32) -> std::io::Result<PathBuf> {
    log::make_dir(dir)?;
    let time: String = utc(SystemTime::now())
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    let path = dir.join(format!("{REPORT_PREFIX}{time}-{pid}.txt"));
    let mut options = log::private_file();
    let mut file = options.write(true).truncate(true).open(&path)?;
    file.write_all(text.as_bytes())?;
    let mut old: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(REPORT_PREFIX))
        .map(|e| e.path())
        .collect();
    old.sort();
    for p in old.iter().rev().skip(KEEP) {
        let _ = std::fs::remove_file(p);
    }
    Ok(path)
}

/// The likely cause, when the facts show one.
fn cause(state: &State, crash: bool) -> String {
    let free = state.free.min(state.lowest.or(state.free));
    if crash {
        return "an error in Terrane. See \"Crash\" below.".into();
    }
    let mut all = Vec::new();
    if let (Some(free), Some(total)) = (free, state.total)
        && is_short(free, total)
    {
        all.push(format!(
            "too little memory. Only {} of {} was free.",
            gb(free),
            gb(total)
        ));
    }
    let now = boot_id();
    if !state.boot.is_empty() && !now.is_empty() && state.boot != now {
        all.push("the computer stopped or started again while Terrane ran.".into());
    }
    if all.is_empty() {
        return "not known. The system, a driver or another program can stop an app without a \
                message."
            .into();
    }
    all.join(" Also possible: ")
}

fn lost_run(dir: &Path, state: &State, build: Option<&str>, private: &SharedPrivate) -> String {
    let time = |t: f64| utc(UNIX_EPOCH + Duration::from_secs_f64(t.clamp(0.0, 1e11)));
    let crash = crash_of(dir, state.pid, state.started);
    let mut out = String::new();
    let mut add = |line: &str| {
        out += line;
        out.push('\n');
    };
    add("The last run ended without a clean end.");
    add(report::STAYS_HERE);
    add(report::READ_FIRST);
    add("");
    add(&format!("Likely cause: {}", cause(state, crash.is_some())));
    if state.version.is_empty() {
        add("The last state cannot be read.");
    } else {
        add(&format!("Terrane {}", state.version));
        add(&format!("Started: {}", time(state.started)));
        add(&format!("Last state: {}", time(state.at)));
        let work = if state.work.is_empty() {
            "nothing"
        } else {
            &state.work
        };
        add(&format!("What ran: {work}"));
        add(&format!(
            "Memory of Terrane: {} now, {} highest",
            gb(state.memory),
            gb(state.highest)
        ));
        if let Some(b) = state.build {
            add(&format!("Memory of the build: {}", gb(b)));
        }
        if let (Some(free), Some(total)) = (state.free, state.total) {
            let lowest = gb(state.lowest.unwrap_or(free));
            add(&format!(
                "Free memory of the computer: {} of {}, lowest {lowest}",
                gb(free),
                gb(total)
            ));
        }
        for fact in &state.facts {
            add(fact);
        }
        add(&format!("\nLog (last {LOG_LINES} lines)"));
        for line in log_of(dir, state) {
            add(&line);
        }
    }
    if let Some(crash) = crash {
        add("\nCrash");
        add(&crash);
    }
    if let Some(build) = build {
        add("\nThe build that ran");
        add(build);
    }
    // all is clean already; a name can be known only since then
    report::known(private, &out)
}

/// The crash file, when it is of this run.
fn crash_of(dir: &Path, pid: u32, started: f64) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(crash::CRASH_FILE)).ok()?;
    let mine = format!("{}{}", crash::PROCESS, pid);
    let when = std::fs::metadata(dir.join(crash::CRASH_FILE)).and_then(|m| m.modified());
    let when = when.ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs_f64();
    (text.lines().any(|l| l == mine) && when >= started).then_some(text)
}

/// The last log lines of this run. Two windows write to the same file.
fn log_of(dir: &Path, state: &State) -> Vec<String> {
    let mut all = Vec::new();
    for name in [log::OLD_LOG_FILE, log::LOG_FILE] {
        let text = tail(&dir.join(name)).unwrap_or_default();
        all.extend(text.lines().filter_map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).ok()?;
            let (at, pid) = (v["ts"].as_f64()?, v["pid"].as_u64()?);
            // the log can start a moment before the state file
            (pid == u64::from(state.pid) && at >= state.started - 5.0).then(|| {
                let at = UNIX_EPOCH + Duration::from_secs_f64(at.clamp(0.0, 1e11));
                let word = |k: &str| v[k].as_str().unwrap_or_default().replace('\n', " ");
                let (level, target, msg) = (word("level"), word("target"), word("msg"));
                format!("{} {level} {target}: {msg}", utc(at))
            })
        }));
    }
    let skip = all.len().saturating_sub(LOG_LINES);
    all.split_off(skip)
}

/// The end of a file.
fn tail(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(LOG_BYTES)))?;
    let mut bytes = Vec::new();
    file.take(LOG_BYTES).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The build process ended without a result.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildEnd {
    pub signal: Option<i32>,
    pub code: Option<i32>,
    /// The report of the build ([`super::build_report`]).
    pub report: String,
}

/// "SIGKILL, 9".
pub fn signal_word(s: i32) -> String {
    let name = signal_hook::low_level::signal_name(s).unwrap_or("signal");
    format!("{name}, {s}")
}

/// The line in the log about a build without a result.
pub(super) fn build_line(end: &BuildEnd) -> String {
    let how = match (end.signal, end.code) {
        (Some(s), _) => format!(
            "The system or another program stopped it ({}).",
            signal_word(s)
        ),
        (None, Some(c)) => format!("Exit code {c}."),
        (None, None) => "No exit code.".into(),
    };
    format!("The build ended without a result. {how}")
}

#[cfg(test)]
#[path = "last_run_tests.rs"]
mod tests;
