//! Debug mode: what a user needs to find a problem in the app and to report it.
//!
//! - [`private`]: takes personal data out of every text that leaves the app state.
//! - [`log`]: the log file, while debug mode is on.
//! - [`crash`]: the crash file, always.
//! - [`last_run`]: the state file while debug mode is on, and the report about a run that ended
//!   without a clean end.
//! - [`DebugState`]: what the Debug window shows; it is there while debug mode is on.
//! - [`build_report`]: the report of each build, also with debug mode off.
//! - [`report`]: the text of Copy report and Save report.
//!
//! Nothing is sent anywhere. The user reads the report and decides.
//!
//! The state looks at the app after each frame and compares it with the frame before. So no
//! other code must tell it what happened, and with debug mode off nothing of this runs.

pub mod build_report;
pub mod crash;
pub mod last_run;
pub mod log;
pub mod private;
pub mod report;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use terrane_core::error::NodeError;
use terrane_core::graph::NodeId;
use terrane_core::perf_check::{Board, Check, Config, SIZES};
use terrane_ui_kit::perf::FrameTimer;
use terrane_ui_kit::tokens::Status;
use terrane_ui_kit::widgets::toast::Toast;

use crate::ctx::GpuHandles;
use crate::engine_bridge::NodeStatusInfo;
use crate::failure::{self, FailureInfo};
use crate::state::AppState;
use last_run::{BuildEnd, BuildNow, Live, PreviewNow, Watch};
use log::{Level, LogGuard};
use report::mb;

/// Warnings and errors that are kept.
pub const ERRORS: usize = 20;
/// Nodes in the list of the slowest.
pub const SLOWEST: usize = 10;
/// A frame that takes longer goes to the log, milliseconds.
const SLOW_FRAME_MS: f64 = 100.0;
/// How long a reading of the memory is good.
const MEMORY_AGE: Duration = Duration::from_secs(1);
const TARGET: &str = "terrane-debug";

/// A warning or an error of this session. It stays after the repair.
#[derive(Clone, Debug, PartialEq)]
pub struct ErrorEntry {
    pub at: SystemTime,
    /// The node, for a failure of one.
    pub node: Option<NodeId>,
    pub status: Status,
    /// For the window only: the text with the names of the user. The log and the report never have
    /// it.
    pub shown: String,
    /// For the log and the report: no personal data, the type of the node in place of its name.
    pub text: String,
    /// The message as it came from the node.
    pub raw: Option<String>,
}

/// Memory of this process in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Memory {
    pub now: u64,
    pub highest: u64,
    /// The part that the system moved to the disk.
    pub swapped: u64,
}

impl Memory {
    /// `None` on a system without `/proc`.
    fn read() -> Option<Self> {
        Self::of("self")
    }

    /// The memory of a process: its number or "self".
    pub(crate) fn of(pid: &str) -> Option<Self> {
        Self::parse(&std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?)
    }

    fn parse(status: &str) -> Option<Self> {
        let field = |name: &str| {
            let line = status.lines().find_map(|l| l.strip_prefix(name))?;
            let kib: u64 = line.split_whitespace().next()?.parse().ok()?;
            kib.checked_mul(1024)
        };
        Some(Self {
            now: field("VmRSS:")?,
            highest: field("VmHWM:")?,
            swapped: field("VmSwap:").unwrap_or(0),
        })
    }
}

/// What the frame before had.
#[derive(Default)]
struct Seen {
    started: bool,
    action: u64,
    toast: u64,
    failures: BTreeMap<NodeId, NodeError>,
    warnings: Vec<(Option<NodeId>, String)>,
    runs: BTreeMap<NodeId, u32>,
    generation: u64,
    /// Frames since the frame that asked for the last preview.
    frames: u32,
    /// The last preview whose end is in the log.
    ready: u64,
    device_lost: bool,
    device_losses: u32,
}

/// Debug mode while it is on.
pub struct DebugState {
    guard: LogGuard,
    pub window_open: bool,
    /// Time of [`crate::core::AppCore::ui`].
    pub frames: FrameTimer,
    errors: VecDeque<ErrorEntry>,
    memory: Option<(Instant, Option<Memory>)>,
    seen: Seen,
    /// The performance check: its results, and the run that goes on.
    pub check: Arc<Board>,
    live: Arc<Mutex<Live>>,
    /// When the facts of `live` were made.
    facts: Option<Instant>,
    watch: Option<Watch>,
    /// The start of the report about a build without a result, until the Debug window takes it.
    build_report: Option<String>,
}

impl Drop for DebugState {
    fn drop(&mut self) {
        self.check.cancel();
    }
}

impl DebugState {
    /// Start the log. With an error there is no file, and debug mode works without it.
    pub(crate) fn start(app: &AppState) -> (Self, Option<std::io::Error>) {
        let (guard, error) =
            LogGuard::start(app.log_dir.as_deref(), log::MAX_BYTES, app.private.clone());
        // The state of the app that this process is, not one of a test: lines of the host and
        // of the panic hook go to its log too.
        let real = Arc::ptr_eq(&app.private, private::process());
        if real && let Some(l) = guard.log() {
            log::install(l.clone());
        }
        let (live, check) = (Arc::default(), Arc::<Board>::default());
        let watch = app.log_dir.as_deref().and_then(|dir| {
            let (private, live) = (app.private.clone(), Arc::clone(&live));
            Watch::start(dir, private, live, check.clone(), real)
        });
        let debug = Self {
            guard,
            window_open: false,
            frames: FrameTimer::new(),
            errors: VecDeque::new(),
            memory: None,
            seen: Seen::default(),
            check,
            live,
            facts: None,
            watch,
            build_report: None,
        };
        (debug, error)
    }

    /// There is a log file.
    pub fn has_log_file(&self) -> bool {
        self.guard.has_file()
    }

    /// The last [`ERRORS`] warnings and errors, newest first.
    pub fn errors(&self) -> impl ExactSizeIterator<Item = &ErrorEntry> {
        self.errors.iter().rev()
    }

    /// The memory of the process; read again after a second.
    pub fn memory(&mut self) -> Option<Memory> {
        if self.memory.is_none_or(|(at, _)| at.elapsed() > MEMORY_AGE) {
            self.memory = Some((Instant::now(), Memory::read()));
        }
        self.memory.and_then(|(_, m)| m)
    }

    /// The app ends as it should, also when it does so during a panic: no report at the next start.
    /// The state file goes now, because a lost display device can stop the end of the app.
    pub fn end_clean(&mut self) {
        if let Some(mut w) = self.watch.take() {
            w.end_clean();
        }
    }

    /// Start the performance check of `checks` with an engine of its own. False when one runs.
    pub fn start_check(
        &self,
        checks: Vec<&'static Check>,
        app: &AppState,
        gpu: &GpuHandles,
    ) -> bool {
        let compute = gpu.compute.as_ref().filter(|c| c.usable());
        let cfg = Config {
            reg: app.registry().clone(),
            threads: app.bridge.configured_threads(),
            compute: compute.map(|c| c.setup(app.prefs.perf.compute)),
            sizes: SIZES.to_vec(),
        };
        let names: Vec<_> = checks.iter().map(|c| c.name).collect();
        self.line(
            Level::Info,
            &format!("performance check: {}", names.join(", ")),
        );
        self.check.start(checks, cfg)
    }

    /// What the build does now; `None`: no build runs.
    pub fn build_now(&self, now: Option<BuildNow>) {
        self.live().build = now;
    }

    /// The build process ended without a result: log it, and make a report.
    pub fn build_ended(&mut self, end: &BuildEnd) {
        self.line(Level::Error, &last_run::build_line(end));
        // the facts of the app follow
        self.build_report = Some(format!("{}\n\nThe app\n", end.report));
    }

    /// The start of a report about a build that nobody has written yet.
    pub fn take_build_report(&mut self) -> Option<String> {
        self.build_report.take()
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Put the state of the app where the thread of the state file reads it.
    fn publish(&mut self, app: &AppState, gpu: &GpuHandles) {
        let running = app.bridge.running_step();
        let mut live = self.live();
        let same = match (&running, &live.preview) {
            (Some((_, p)), Some(old)) => Arc::ptr_eq(p, &old.progress),
            (None, None) => true,
            _ => false,
        };
        if !same {
            live.preview = running.map(|(res, progress)| PreviewNow {
                res,
                nodes: Arc::new(
                    (progress.states())
                        .map(|(id, _)| (id, node_word(app, id)))
                        .collect(),
                ),
                progress: progress.clone(),
            });
        }
        drop(live);
        if self.facts.is_none_or(|t| t.elapsed() > last_run::PERIOD) {
            self.facts = Some(Instant::now());
            let mut facts = report::program_facts();
            // the version has its own line
            facts.remove(0);
            facts.push(report::thread_fact(app));
            facts.extend(report::gpu_facts(gpu));
            facts.push(format!(
                "Limit for nodes: {}",
                report::mb(app.bridge.memory_limit())
            ));
            facts.push(report::graph_fact(app));
            self.live().facts = facts;
        }
        // the build needs the memory and the processor
        if app.bridge.build_running() {
            self.check.cancel();
        }
    }

    fn line(&self, level: Level, text: &str) {
        if let Some(l) = self.guard.log() {
            l.line(level, TARGET, text);
        }
    }

    fn error(&mut self, entry: ErrorEntry) {
        let level = match entry.status {
            Status::Error => Level::Error,
            _ => Level::Warn,
        };
        self.line(level, &entry_text(&entry));
        if self.errors.len() == ERRORS {
            self.errors.pop_front();
        }
        self.errors.push_back(entry);
    }

    /// Compare the app with the frame before.
    pub(crate) fn after_frame(
        &mut self,
        app: &AppState,
        toasts: &[Toast],
        gpu: &GpuHandles,
        ms: f64,
    ) {
        self.frames.push(ms);
        if !std::mem::replace(&mut self.seen.started, true) {
            for fact in report::program_facts() {
                self.line(Level::Info, &fact);
            }
            for fact in report::gpu_facts(gpu) {
                self.line(Level::Info, &fact);
            }
        }
        if ms > SLOW_FRAME_MS {
            self.line(Level::Warn, &format!("frame {ms:.0} ms"));
        }
        self.actions(app);
        self.preview(app);
        self.failures(app);
        let issues = self.warnings(app);
        self.toasts(toasts, &issues);
        self.device(gpu);
        self.publish(app, gpu);
    }

    fn actions(&mut self, app: &AppState) {
        for r in app
            .action_log
            .records()
            .filter(|r| r.seq > self.seen.action)
        {
            let word = if r.ok { "ok" } else { "not done" };
            self.line(Level::Debug, &format!("action {} {word}", r.id));
        }
        self.seen.action = app.action_log.records().last().map_or(0, |r| r.seq);
    }

    fn preview(&mut self, app: &AppState) {
        let b = &app.bridge;
        self.seen.frames = self.seen.frames.saturating_add(1);
        if b.generation_issued() != self.seen.generation {
            self.seen.generation = b.generation_issued();
            self.seen.frames = 0;
            let res = app.doc.project.world.preview_res(app.prefs.preview.res_cap);
            self.line(Level::Debug, &format!("preview asked, up to {res} px"));
        }
        for (id, s) in b.statuses() {
            let before = self.seen.runs.insert(*id, s.runs).unwrap_or(0);
            if s.runs > before {
                let text = format!("node {} ran: {}", node_word(app, *id), run_text(s));
                self.line(Level::Debug, &text);
            }
        }
        let runs = |id: &NodeId, _: &mut u32| b.statuses().contains_key(id);
        self.seen.runs.retain(runs);
        if b.is_idle() && self.seen.ready != self.seen.generation {
            self.seen.ready = self.seen.generation;
            use crate::engine_bridge::NodeState::Cached;
            let cached = b.statuses().values().filter(|s| s.state == Cached).count();
            // the time is of the last picture, which can be of an earlier preview
            let done = b.latest().filter(|l| l.generation == self.seen.ready);
            let text = match (done, b.preview_ms()) {
                (Some(l), Some(ms)) => format!(
                    "preview ready: {} px, {ms:.0} ms, {cached} nodes from the cache, \
                     {} frames",
                    l.res, self.seen.frames
                ),
                _ => "preview ended without a result".into(),
            };
            self.line(Level::Debug, &text);
        }
    }

    /// Failures of nodes. A node that fails again with the same error is not a new entry: a drag
    /// calculates in each frame.
    fn failures(&mut self, app: &AppState) {
        let mut now = BTreeMap::new();
        for id in app.doc.project.graph.nodes.keys() {
            let Some(f) = failure_of(app, *id) else {
                continue;
            };
            if self.seen.failures.get(id) != Some(&f.error) {
                let clean = |t: &str| private::clean_with(&app.private, t);
                let why = app.failure_of(*id).map_or_else(String::new, |e| e.why);
                self.error(ErrorEntry {
                    at: f.at,
                    node: Some(*id),
                    status: Status::Error,
                    shown: format!("{}: {why}", user_name(app, *id)),
                    text: format!("{}: {}", node_word(app, *id), clean(&why)),
                    raw: Some(clean(&f.error.to_string())),
                });
            }
            now.insert(*id, f.error.clone());
        }
        self.seen.failures = now;
    }

    /// Warnings of the preview. Returns the texts of all issues.
    fn warnings(&mut self, app: &AppState) -> Vec<String> {
        let issues = app.bridge.issues();
        let mut now = Vec::new();
        for i in issues.iter().filter(|i| i.status != Status::Error) {
            let key = (i.node, i.text.clone());
            if !self.seen.warnings.contains(&key) {
                let text = failure::issue_text(&app.doc.project.graph, app.registry(), i);
                self.error(ErrorEntry {
                    at: SystemTime::now(),
                    node: i.node,
                    status: i.status,
                    shown: match i.node {
                        Some(id) => format!("{}: {text}", user_name(app, id)),
                        None => text,
                    },
                    text: issue_line(app, i),
                    raw: None,
                });
            }
            now.push(key);
        }
        self.seen.warnings = now;
        issues.into_iter().map(|i| i.text).collect()
    }

    fn toasts(&mut self, toasts: &[Toast], issues: &[String]) {
        let seen = self.seen.toast;
        for t in toasts.iter().filter(|t| t.id > seen) {
            let bad = matches!(t.status, Status::Warning | Status::Error);
            // a GPU fallback is a toast and an issue: one entry
            if !bad || issues.contains(&t.text) {
                self.line(Level::Info, &format!("message: {}", t.text));
                continue;
            }
            let Some(l) = self.guard.log() else { continue };
            let text = l.clean(&t.text);
            self.error(ErrorEntry {
                at: SystemTime::now(),
                node: None,
                status: t.status,
                shown: t.text.clone(),
                text,
                raw: None,
            });
        }
        let last = toasts.iter().map(|t| t.id).max().unwrap_or(0);
        self.seen.toast = self.seen.toast.max(last);
    }

    fn device(&mut self, gpu: &GpuHandles) {
        if let Some(m) = &gpu.device_lost
            && !std::mem::replace(&mut self.seen.device_lost, true)
        {
            self.line(Level::Error, &format!("display device lost: {m}"));
        }
        let losses = gpu.compute.as_ref();
        let losses = losses.map_or(0, |c| c.executor.status().device_losses);
        if losses > self.seen.device_losses {
            self.line(Level::Error, "compute device lost");
        }
        self.seen.device_losses = losses;
    }
}

/// Changes when the computer starts again.
fn boot_id() -> String {
    let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    id.trim().to_string()
}

fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
}

/// The computer had almost no free memory.
fn is_short(free: u64, total: u64) -> bool {
    free < (total / 20).max(512 << 20)
}

/// The free and the whole memory of the computer.
fn free_memory() -> Option<(u64, u64)> {
    let m = terrane_core::eval::memory::Memory::read()?;
    Some((m.available, m.total))
}

/// The failure that node `id` has now, of the preview or of its card.
fn failure_of(app: &AppState, id: NodeId) -> Option<&FailureInfo> {
    app.failure_source(id)?.get(&id)?.failure.as_ref()
}

/// The time of day where the user is, "10:11:12"; the clock of the desktop says the same. The
/// report has UTC, because another person reads it.
pub fn local_clock(t: SystemTime) -> String {
    let since = t.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let secs = libc::time_t::try_from(since.as_secs()).unwrap_or_default();
    match local_time(secs) {
        Some(tm) => format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec),
        // no known time zone: the full text, which says that it is UTC
        None => failure::utc(t),
    }
}

/// The day and the time where the user is, "1 Jan 23:57".
pub fn local_day(unix: f64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let tm = local_time(unix.clamp(0.0, 1e11) as libc::time_t);
    let text = tm.and_then(|tm| {
        let month = MONTHS.get(usize::try_from(tm.tm_mon).ok()?)?;
        let (day, hour, min) = (tm.tm_mday, tm.tm_hour, tm.tm_min);
        Some(format!("{day} {month} {hour:02}:{min:02}"))
    });
    text.unwrap_or_default()
}

/// Show `dir` with `opener` (`xdg-open`). A thread of its own waits for the opener: it can run as
/// long as the file manager, and on an IO thread of the app that would hold up saving and Quit.
pub fn show_folder(opener: &std::path::Path, dir: &std::path::Path) {
    use std::process::{Command, Stdio};
    let mut command = Command::new(opener);
    command
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let _ = std::thread::Builder::new()
        .name("terrane-open-folder".into())
        .spawn(move || command.status());
}

#[allow(unsafe_code)]
fn local_time(secs: libc::time_t) -> Option<libc::tm> {
    let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are valid for the call, and `localtime_r` is the version for many
    // threads. It writes the whole `tm` when it does not return null, and only then is it read.
    unsafe {
        let done = libc::localtime_r(&raw const secs, tm.as_mut_ptr());
        (!done.is_null()).then(|| tm.assume_init())
    }
}

/// The slowest nodes of the document, slowest first: the time of their last run.
pub fn slowest(app: &AppState) -> Vec<(NodeId, &NodeStatusInfo)> {
    let nodes = &app.doc.project.graph.nodes;
    let ran = |(id, s): &(&NodeId, &NodeStatusInfo)| s.time_ms.is_some() && nodes.contains_key(id);
    let all = app.bridge.statuses().iter().filter(ran);
    let mut v: Vec<_> = all.map(|(id, s)| (*id, s)).collect();
    v.sort_by(|a, b| f64::total_cmp(&b.1.time_ms.unwrap_or(0.0), &a.1.time_ms.unwrap_or(0.0)));
    v.truncate(SLOWEST);
    v
}

/// The type of a node and its number. The user can have given the node a private name, so that
/// name is not here; an unknown type comes from a file and can be any text.
fn node_word(app: &AppState, id: NodeId) -> String {
    let node = app.doc.project.graph.nodes.get(&id);
    let known = node.and_then(|n| app.registry().spec(&n.type_id));
    format!(
        "{} (node {})",
        known.map_or("unknown type", |s| s.type_id),
        id.0
    )
}

/// The number, the type and the name of the type of each node of the document. The user can have
/// given a node a private name: it is not here.
pub fn node_types(app: &AppState) -> Vec<(u64, String, String)> {
    let nodes = app.doc.project.graph.nodes.iter();
    let of = |n: &terrane_core::graph::NodeDoc| match app.registry().spec(&n.type_id) {
        Some(s) => (s.type_id.to_string(), s.label.to_string()),
        None => ("unknown type".into(), "Node".into()),
    };
    nodes
        .map(|(id, n)| {
            let (kind, name) = of(n);
            (id.0, kind, name)
        })
        .collect()
}

/// The program, the computer and the graphics cards, one fact in a line.
pub fn system_facts(gpu: &GpuHandles) -> Vec<String> {
    let mut all = report::program_facts();
    all.extend(report::gpu_facts(gpu));
    all
}

/// The name of a node on the screen.
fn user_name(app: &AppState, id: NodeId) -> String {
    failure::node_name(&app.doc.project.graph, app.registry(), id)
}

/// "42 ms, 1024 px, CPU".
fn run_text(s: &NodeStatusInfo) -> String {
    match (s.time_ms, s.time_res) {
        (Some(ms), Some(res)) => format!("{ms:.1} ms, {res} px, {}", s.backend.label()),
        _ => s.backend.label().to_string(),
    }
}

/// An issue in the words of the Issues list, without personal data.
fn issue_line(app: &AppState, i: &crate::engine_bridge::Issue) -> String {
    let text = failure::issue_text(&app.doc.project.graph, app.registry(), i);
    let text = private::clean_with(&app.private, &text);
    match i.node {
        Some(id) => format!("{}: {text}", node_word(app, id)),
        None => text,
    }
}

/// The entry with the message of the node.
fn entry_text(e: &ErrorEntry) -> String {
    match &e.raw {
        Some(raw) => format!("{} [{raw}]", e.text),
        None => e.text.clone(),
    }
}

#[cfg(test)]
#[path = "state_tests.rs"]
mod tests;
