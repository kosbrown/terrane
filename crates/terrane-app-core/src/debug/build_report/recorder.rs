//! Collects the facts of a build while it runs.
//!
//! The thread that reads the output of the build process gives each line to the [`Recorder`], and
//! a thread of the recorder reads the memory each second. So the report has the right times also
//! when the window is hidden and draws no frame, and a frame never waits for the disk.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use terrane_core::eval::progress::NodeRun;

use super::super::log::{self, Level};
use super::super::private::{self, SharedPrivate};
use super::super::{Memory, mb};
use super::store::{self, Out};
use super::{End, Fact, Facts, LOG_LINES, Sample, Start, View, What, facts_of, text};

/// Time between two readings of the memory.
const PERIOD: Duration = Duration::from_secs(1);
/// So often the lines go to the disk itself: after a power cut this much is missing at most.
const SYNC: Duration = Duration::from_secs(5);
/// The size of the temporary files is read at most this often.
const DISK: Duration = Duration::from_secs(10);
/// A debug log has the memory at least this often, seconds.
const LOG_S: f64 = 10.0;
/// The first runs of each node have lines of their own; of the later ones only the long runs.
const OWN_LINES: u32 = 20;
/// A longer line of the build process is cut.
const MAX_CHARS: usize = 500;
/// Text of the build process in the file, bytes. After that only its newest lines go there, at the
/// end: a driver that repeats a warning must not fill the disk.
const MAX_TEXT: usize = 4 << 20;
/// So many changes of the nodes that work have a line with the memory; of the later ones only
/// those with a new highest value.
const CHANGES: u32 = 20_000;
/// The clock of the computer and the time of the build differ by more when the computer slept.
const SLEPT: Duration = Duration::from_secs(5);
/// The name of the thread (at most 15 bytes).
pub const THREAD: &str = "terrane-build-m";

/// A node that runs now.
struct Run {
    began: f64,
    /// Its line is written.
    told: bool,
}

/// What the lines about nodes and tiles said until now.
#[derive(Default)]
struct Counts {
    nodes: Vec<(u64, NodeRun, u8)>,
    running: BTreeMap<u64, Run>,
    short: BTreeMap<u64, (u32, f64)>,
    lines: BTreeMap<u64, u32>,
    /// Done, in all, ready before.
    tiles: (u64, u64, u64),
    told_tiles: (u64, u64, u64),
    told_run: Vec<(u64, u8)>,
    highest: u64,
    disk: Option<u64>,
    /// The nodes of which a step runs at this moment. `None`: the build process does not tell.
    busy: Option<Vec<u64>>,
    /// Their time is counted until then.
    counted: f64,
    /// Time that no line has yet.
    work: BTreeMap<u64, f64>,
    /// The nodes that worked since the last sample.
    worked: BTreeSet<u64>,
    kills: u64,
    /// Changes of `busy` that have a line with the memory.
    changes: u32,
}

struct Inner {
    counts: Counts,
    out: Option<Out>,
    /// When the log of debug mode had the memory last.
    logged: f64,
    /// Bytes of text in the file.
    text: usize,
    /// The newest lines after [`MAX_TEXT`].
    late: VecDeque<Fact>,
    /// The last line of the build process, and how often it came again.
    line: (String, u64),
}

/// The report of one build. All parts of the app share it.
pub struct Recorder {
    began: Instant,
    dir: Option<PathBuf>,
    /// The output folder of the build, for the size of its temporary files.
    out_dir: PathBuf,
    /// The folder of the variant that runs, in `out_dir`.
    variant: Mutex<String>,
    private: SharedPrivate,
    start: Start,
    /// How many programs the system had stopped before to get memory.
    kills: Option<u64>,
    inner: Mutex<Inner>,
    facts: Mutex<Facts>,
    view: Mutex<Option<Arc<View>>>,
    cancel: AtomicBool,
    /// Ends the thread when it goes.
    stop: Mutex<Option<Sender<()>>>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Recorder {
    /// A report with a file in `dir`; without a folder it is only in the memory. Nothing is
    /// written before [`Self::begin`].
    pub fn new(
        dir: Option<PathBuf>,
        out_dir: &Path,
        private: SharedPrivate,
        mut start: Start,
    ) -> Arc<Self> {
        start.version = env!("CARGO_PKG_VERSION").into();
        start.app = std::process::id();
        start.at = log::now();
        let clean = |t: &mut String| *t = private::clean_with(&private, t);
        start.system.iter_mut().for_each(clean);
        start.settings.iter_mut().for_each(|(_, v)| clean(v));
        Arc::new(Self {
            began: Instant::now(),
            dir,
            out_dir: out_dir.into(),
            variant: Mutex::default(),
            private,
            start,
            kills: kills(),
            inner: Mutex::new(Inner {
                counts: Counts::default(),
                out: None,
                logged: f64::NEG_INFINITY,
                text: 0,
                late: VecDeque::new(),
                line: Default::default(),
            }),
            facts: Mutex::default(),
            view: Mutex::default(),
            cancel: AtomicBool::new(false),
            stop: Mutex::default(),
        })
    }

    /// Make the file and start to read the memory. Not on the thread of the window.
    pub fn begin(self: &Arc<Self>) {
        let mut inner = lock(&self.inner);
        // the app closed before this thread ran
        if lock(&self.facts).end.is_some() {
            return;
        }
        // without a file the report is still in the app
        inner.out = self.dir.as_deref().and_then(|d| Out::create(d).ok());
        let mut start = self.start.clone();
        start.boot = super::super::boot_id();
        self.put(&mut inner, What::Start(Box::new(start)));
        let handle = inner.out.as_ref().and_then(Out::handle);
        let (stop, gone) = channel();
        *lock(&self.stop) = Some(stop);
        drop(inner);
        self.tick(None);
        let me = Arc::clone(self);
        let run = move || me.watch(handle, &gone);
        // without the thread the report has no memory over time
        let _ = std::thread::Builder::new().name(THREAD.into()).spawn(run);
        if let Some(dir) = &self.dir {
            store::prune(dir);
        }
    }

    fn watch(&self, file: Option<File>, gone: &std::sync::mpsc::Receiver<()>) {
        let (mut synced, mut next_disk) = (Instant::now(), Instant::now());
        let mut clocks = (Instant::now(), SystemTime::now());
        while let Err(RecvTimeoutError::Timeout) = gone.recv_timeout(PERIOD) {
            let now = (Instant::now(), SystemTime::now());
            // the time of the build stops while the computer sleeps
            let clock = now.1.duration_since(clocks.1).unwrap_or_default();
            let slept = clock.saturating_sub(now.0 - clocks.0);
            clocks = now;
            if slept > SLEPT {
                let text = format!(
                    "The computer slept, or its clock changed: {}.",
                    text::time(slept.as_secs_f64())
                );
                self.put(&mut lock(&self.inner), What::Note { text });
            }
            let mut disk = None;
            if Instant::now() >= next_disk {
                let at = Instant::now();
                let out_dir = self.out_dir.join(&*lock(&self.variant));
                let scratch = terrane_core::build::driver::scratch_dir(&out_dir);
                disk = Some(folder_size(&scratch));
                // a folder with many files must not take the time of the build
                next_disk = Instant::now() + DISK.max(at.elapsed() * 200);
            }
            self.tick(disk);
            if synced.elapsed() >= SYNC
                && let Some(f) = &file
            {
                let _ = f.sync_data();
                synced = Instant::now();
            }
        }
    }

    fn t(&self) -> f64 {
        (self.began.elapsed().as_secs_f64() * 1000.0).round() / 1000.0
    }

    fn put(&self, inner: &mut Inner, what: What) {
        self.put_at(inner, self.t(), what);
    }

    fn put_at(&self, inner: &mut Inner, t: f64, what: What) {
        let fact = Fact { t, what };
        if let What::Log { text } | What::Note { text } = &fact.what {
            inner.text += text.len();
        }
        let is_text = matches!(fact.what, What::Log { .. } | What::Note { .. });
        if is_text && inner.text > MAX_TEXT {
            if inner.late.len() == LOG_LINES {
                inner.late.pop_front();
            }
            inner.late.push_back(fact.clone());
        } else if let Some(out) = &mut inner.out {
            // a full disk must not stop the build, and nobody can be told here
            let _ = match fact.what {
                What::End(_) => out.write_end(&fact),
                _ => out.write(&fact),
            };
        }
        self.log(inner, &fact);
        lock(&self.facts).add(fact);
    }

    /// The same fact in the log of debug mode.
    fn log(&self, inner: &mut Inner, fact: &Fact) {
        let memory = |m: &Sample| {
            let free = m.free.zip(m.total);
            let free = free.map_or(String::new(), |(free, total)| {
                format!(", free {} of {}", mb(free), mb(total))
            });
            format!(
                "Memory: build {}, app {}, swap {}{free}",
                mb(m.build),
                mb(m.app),
                mb(m.swap)
            )
        };
        let t = fact.t;
        let line = match &fact.what {
            What::Start(s) => {
                let all = s.settings.iter().map(|(k, v)| format!("{k}: {v}"));
                format!("start. {}", all.collect::<Vec<_>>().join(", "))
            }
            What::Phase { phase } => format!("{t:.0} s: {phase}"),
            What::Ran { node, s } if *s >= 1.0 => {
                format!("{t:.0} s: {} ran for {s:.1} s", self.start.node(*node))
            }
            What::Memory(m) if t - inner.logged >= LOG_S => {
                inner.logged = t;
                let (done, total, _) = inner.counts.tiles;
                let run = inner.counts.running.keys().map(|n| self.start.node(*n));
                let run = run.collect::<Vec<_>>().join(", ");
                let run = if run.is_empty() {
                    run
                } else {
                    format!(". Running: {run}")
                };
                format!("{t:.0} s: {done} of {total} parts. {}{run}", memory(m))
            }
            What::End(_) => {
                let facts = lock(&self.facts);
                let word = match &facts.done {
                    Some(d) => d.outcome.clone(),
                    None => "no result".into(),
                };
                format!("end: {word} after {t:.0} s. {}", memory(&facts.peaks()))
            }
            _ => return,
        };
        log::line(Level::Info, "build", || line);
    }

    fn clean(&self, text: &str) -> String {
        let mut text = private::clean_with(&self.private, text);
        if let Some((at, _)) = text.char_indices().nth(MAX_CHARS) {
            text.truncate(at);
            text.push_str("...");
        }
        text
    }

    /// The build process runs.
    pub fn started(&self, pid: u32) {
        self.put(&mut lock(&self.inner), What::Process { pid });
    }

    /// One progress line of the build process.
    pub fn line(&self, line: &str) {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let t = self.t();
        let mut inner = lock(&self.inner);
        match v["event"].as_str() {
            Some("nodes") => {
                let nodes: Option<Vec<(u64, NodeRun, u8)>> =
                    serde_json::from_value(v["nodes"].clone()).ok();
                // else the line about the nodes that work comes just after this one
                if inner.counts.busy.is_none() {
                    self.peak(&mut inner);
                }
                for (t, what) in inner.counts.nodes(t, nodes.unwrap_or_default()) {
                    self.put_at(&mut inner, t, what);
                }
            }
            Some("busy") => {
                self.peak(&mut inner);
                let busy = serde_json::from_value(v["nodes"].clone());
                inner.counts.busy(t, busy.unwrap_or_default());
            }
            Some("tile") => {
                let n = |k: &str| v[k].as_u64().unwrap_or(0);
                let old = &mut inner.counts.tiles;
                let before = if n("done") < old.0 { 0 } else { old.2 };
                let skipped = before + u64::from(v["state"] == "skipped");
                *old = (n("done"), n("total"), skipped);
                // the first new tile begins a step
                let (done, _, ready) = inner.counts.told_tiles;
                if done == ready && n("done") > skipped {
                    self.peak(&mut inner);
                    self.tell_tiles(&mut inner);
                }
            }
            event => {
                if matches!(event, Some("phase" | "done")) {
                    self.peak(&mut inner);
                    // nobody tells that the last node of a step stopped its work
                    if inner.counts.busy.is_some() {
                        inner.counts.busy(t, Vec::new());
                    }
                }
                if event == Some("variant") {
                    // the name of the folder is from the build process, not from the user
                    *lock(&self.variant) = v["dir"].as_str().unwrap_or_default().into();
                    inner.counts.tiles = (0, 0, 0);
                    inner.counts.told_tiles = (0, 0, 0);
                }
                for mut what in facts_of(&v) {
                    match &mut what {
                        What::Note { text } => *text = self.clean(text),
                        What::Done(d) => d.message = self.clean(&d.message),
                        _ => {}
                    }
                    self.put(&mut inner, what);
                }
            }
        }
    }

    /// One log line of the build process.
    pub fn text(&self, line: &str) {
        let text = self.clean(line);
        let mut inner = lock(&self.inner);
        if inner.line.0 == text {
            inner.line.1 += 1;
            return;
        }
        self.repeated(&mut inner);
        inner.line.0.clone_from(&text);
        self.put(&mut inner, What::Log { text });
    }

    /// Write how often the last line came again.
    fn repeated(&self, inner: &mut Inner) {
        let n = std::mem::take(&mut inner.line.1);
        if n > 0 {
            let text = format!("(the same line {n} more times)");
            self.put(inner, What::Log { text });
        }
    }

    /// The memory can be higher than at the last sample, and the nodes that worked until now had
    /// it, not those that come next.
    fn peak(&self, inner: &mut Inner) {
        let pid = lock(&self.facts).pid;
        let Some(m) = pid.and_then(|p| Memory::of(&p.to_string())) else {
            return;
        };
        let c = &mut inner.counts;
        let build = if m.highest > c.highest {
            m.highest
        } else if c.busy.is_some() && c.changes < CHANGES {
            c.changes += 1;
            m.now
        } else {
            return;
        };
        c.highest = c.highest.max(m.highest);
        self.tell_work(inner);
        self.put(inner, What::Peak { build });
    }

    fn tell_work(&self, inner: &mut Inner) {
        let t = self.t();
        inner.counts.count(t);
        let work = std::mem::take(&mut inner.counts.work);
        if !work.is_empty() {
            let round = |s: f64| (s * 1000.0).round() / 1000.0;
            let nodes = work.into_iter().map(|(id, s)| (id, round(s))).collect();
            self.put_at(inner, t, What::Work { nodes });
        }
    }

    /// The user cancels. Called in a frame: the next look writes it.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn tell_cancel(&self, inner: &mut Inner) {
        if self.cancel.load(Ordering::Relaxed) && !lock(&self.facts).cancel {
            self.put(inner, What::Cancel);
        }
    }

    fn tell_tiles(&self, inner: &mut Inner) {
        let tiles = inner.counts.tiles;
        if tiles != inner.counts.told_tiles {
            inner.counts.told_tiles = tiles;
            let (done, total, skipped) = tiles;
            let what = What::Tiles {
                done,
                total,
                skipped,
            };
            self.put(inner, what);
        }
    }

    /// The counts since the last look.
    fn tell(&self, inner: &mut Inner) {
        self.tell_cancel(inner);
        self.tell_tiles(inner);
        for (t, what) in inner.counts.late(self.t()) {
            self.put_at(inner, t, what);
        }
        self.tell_work(inner);
    }

    /// Once a second: the memory and what is new.
    fn tick(&self, disk: Option<u64>) {
        let pid = lock(&self.facts).pid;
        // outside of the lock: a system without memory answers slowly
        let app = Memory::of("self");
        let build = pid.and_then(|p| Memory::of(&p.to_string()));
        // the system ends the process: its memory is free already, and its output is still open
        let dies = pid.is_some() && build.is_none();
        let (free, total) = super::super::free_memory().unzip();
        let wait = waits();
        let kills = new_kills(self.kills);
        let mut inner = lock(&self.inner);
        if lock(&self.facts).end.is_some() {
            return;
        }
        self.tell(&mut inner);
        if dies {
            return;
        }
        let c = &mut inner.counts;
        let kills = kills.filter(|k| *k > c.kills);
        c.kills = kills.unwrap_or(c.kills);
        c.disk = disk.or(c.disk);
        // a new highest value between two looks is not lost
        let highest = build.map_or(0, |b| b.highest);
        let build_now = build.map_or(0, |b| if highest > c.highest { highest } else { b.now });
        c.highest = c.highest.max(highest);
        let run = c.run();
        let run = (run != c.told_run).then(|| {
            c.told_run.clone_from(&run);
            run
        });
        let of = |m: Option<Memory>, get: fn(Memory) -> u64| m.map_or(0, get);
        let sample = Sample {
            build: build_now,
            app: of(app, |m| m.now),
            swap: of(app, |m| m.swapped) + of(build, |m| m.swapped),
            free,
            total,
            wait,
            disk: c.disk,
            run,
            kills,
        };
        self.put(&mut inner, What::Memory(sample));
        drop(inner);
        self.look();
    }

    /// Make the view of the tab new.
    fn look(&self) {
        let view = View::of(&lock(&self.facts));
        *lock(&self.view) = Some(Arc::new(view));
    }

    /// The build process could not start or could not be read.
    pub fn failed(&self, message: &str) {
        let message = self.clean(message);
        let done = super::Done {
            outcome: "failed".into(),
            message,
            ..super::Done::default()
        };
        self.put(&mut lock(&self.inner), What::Done(done));
        self.end(End::default());
    }

    /// The build process ended: write the end and the report.
    pub fn end(&self, mut end: End) {
        let mut inner = lock(&self.inner);
        // ends the thread
        drop(lock(&self.stop).take());
        if lock(&self.facts).end.is_some() {
            return;
        }
        self.tell(&mut inner);
        self.repeated(&mut inner);
        let late = std::mem::take(&mut inner.late);
        if let Some(out) = &mut inner.out {
            for fact in late {
                let _ = out.write(&fact);
            }
        }
        let kills = new_kills(self.kills).map(|n| n.saturating_sub(inner.counts.kills));
        end.kills = kills.filter(|n| *n > 0);
        end.at = Some(log::now());
        self.put(&mut inner, What::End(end));
        let report = self.report();
        if let Some(out) = inner.out.take() {
            // without room on the disk the next start makes it from the facts
            let _ = store::write_report(&out.path, &report);
        }
        drop(inner);
        self.look();
    }

    /// The app closes while the build runs. A panic is no such end: then the next start of the
    /// app writes the report.
    pub fn closed(&self) {
        if !std::thread::panicking() {
            self.end(End {
                closed: true,
                ..End::default()
            });
        }
    }

    /// The report as it is now, without private data.
    pub fn report(&self) -> String {
        let facts = lock(&self.facts).without_names(&self.private);
        text::report(&facts)
    }

    /// What the Build tab shows; at most a second old.
    pub fn view(&self) -> Option<Arc<View>> {
        lock(&self.view).clone()
    }

    /// The folder with the reports.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }
}

impl Counts {
    /// A new state of the nodes at second `t`: the lines for the file.
    fn nodes(&mut self, t: f64, now: Vec<(u64, NodeRun, u8)>) -> Vec<(f64, What)> {
        let mut out = Vec::new();
        let before: BTreeMap<u64, NodeRun> = self.nodes.iter().map(|n| (n.0, n.1)).collect();
        let runs = |id: u64| now.iter().any(|n| n.0 == id && n.1 == NodeRun::Running);
        let ended: Vec<u64> = self.running.keys().copied().filter(|n| !runs(*n)).collect();
        for id in ended {
            self.end_run(id, t, &mut out);
        }
        for (id, run, _) in &now {
            match run {
                NodeRun::Running if !self.running.contains_key(id) => {
                    let lines = self.lines.entry(*id).or_default();
                    *lines += 1;
                    let told = *lines <= OWN_LINES;
                    self.running.insert(*id, Run { began: t, told });
                    if told {
                        out.push((t, What::Begin { node: *id }));
                    }
                }
                // it began and ended between two lines
                NodeRun::Done
                    if !matches!(before.get(id), Some(NodeRun::Done | NodeRun::Running)) =>
                {
                    self.short.entry(*id).or_default().0 += 1;
                }
                _ => {}
            }
        }
        self.nodes = now;
        out
    }

    fn end_run(&mut self, id: u64, t: f64, out: &mut Vec<(f64, What)>) {
        let Some(run) = self.running.remove(&id) else {
            return;
        };
        let s = ((t - run.began) * 1000.0).round() / 1000.0;
        if run.told {
            out.push((t, What::Ran { node: id, s }));
        } else {
            let short = self.short.entry(id).or_default();
            short.0 += 1;
            short.1 += s;
        }
    }

    /// Runs that became long, and the sum of the short ones.
    fn late(&mut self, t: f64) -> Vec<(f64, What)> {
        let mut out = Vec::new();
        for (id, run) in self.running.iter_mut().filter(|(_, r)| !r.told) {
            run.told = true;
            out.push((run.began, What::Begin { node: *id }));
        }
        if !self.short.is_empty() {
            let runs = std::mem::take(&mut self.short);
            let runs = runs.into_iter().map(|(id, (n, s))| (id, n, s)).collect();
            out.push((t, What::Short { runs }));
        }
        out
    }

    /// A new set of nodes that work.
    fn busy(&mut self, t: f64, now: Vec<u64>) {
        self.count(t);
        self.worked.extend(&now);
        self.busy = Some(now);
    }

    /// Count the time of the nodes that work until `t`.
    fn count(&mut self, t: f64) {
        let s = (t - self.counted).max(0.0);
        self.counted = self.counted.max(t);
        for id in self.busy.iter().flatten().filter(|_| s > 0.0) {
            *self.work.entry(*id).or_default() += s;
        }
    }

    /// The nodes that worked since the last call.
    fn run(&mut self) -> Vec<(u64, u8)> {
        let worked = std::mem::take(&mut self.worked);
        self.worked.extend(self.busy.iter().flatten());
        let runs = |n: &&(u64, NodeRun, u8)| match self.busy {
            Some(_) => worked.contains(&n.0) || self.worked.contains(&n.0),
            None => n.1 == NodeRun::Running,
        };
        let run = self.nodes.iter().filter(runs);
        run.map(|n| (n.0, n.2)).collect()
    }
}

/// How many programs the system stopped since its start to get memory.
fn kills() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/vmstat").ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("oom_kill "))?;
    line.trim().parse().ok()
}

/// The same since `before`.
fn new_kills(before: Option<u64>) -> Option<u64> {
    kills()?.checked_sub(before?)
}

/// How much of the last 10 s all programs waited for memory, percent.
fn waits() -> Option<f32> {
    parse_waits(&std::fs::read_to_string("/proc/pressure/memory").ok()?)
}

fn parse_waits(text: &str) -> Option<f32> {
    let line = text.lines().find_map(|l| l.strip_prefix("full "))?;
    let word = line.split(' ').find_map(|w| w.strip_prefix("avg10="))?;
    word.parse().ok()
}

/// The bytes of the files in a folder and in the folders in it.
fn folder_size(dir: &Path) -> u64 {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let size = all.map(|e| match e.metadata() {
        Ok(m) if m.is_dir() => folder_size(&e.path()),
        Ok(m) => m.len(),
        Err(_) => 0,
    });
    size.sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_short_runs_of_a_node_are_one_line() {
        let mut c = Counts::default();
        let mut lines = 0;
        for i in 0..1000 {
            let t = f64::from(i);
            lines += c.nodes(t, vec![(1, NodeRun::Running, 0)]).len();
            lines += c.nodes(t + 0.5, vec![(1, NodeRun::Done, 100)]).len();
        }
        assert_eq!(lines, 2 * OWN_LINES as usize);
        // a request that ended between two lines
        c.nodes(
            1001.0,
            vec![(1, NodeRun::Waiting, 0), (2, NodeRun::Waiting, 0)],
        );
        c.nodes(
            1002.0,
            vec![(1, NodeRun::Done, 100), (2, NodeRun::Waiting, 0)],
        );
        let late = c.late(1002.0);
        assert_eq!(late.len(), 1);
        let What::Short { runs } = &late[0].1 else {
            panic!("{late:?}");
        };
        assert_eq!(
            runs[0],
            (1, 1001 - OWN_LINES, f64::from(1000 - OWN_LINES) * 0.5)
        );
        // a long run of the same node has its own line with its true start
        c.nodes(2000.0, vec![(1, NodeRun::Running, 3)]);
        assert_eq!(c.late(2001.0), [(2000.0, What::Begin { node: 1 })]);
        assert_eq!(c.run(), [(1, 3)]);
        let end = c.nodes(2004.0, Vec::new());
        assert_eq!(end, [(2004.0, What::Ran { node: 1, s: 4.0 })]);
    }

    /// In a build of tiles a node is "running" from its first to its last tile. Only the nodes
    /// that work get time.
    #[test]
    fn a_node_that_waits_gets_no_time() {
        let mut c = Counts::default();
        c.nodes(
            1.0,
            vec![(1, NodeRun::Running, 45), (2, NodeRun::Running, 1)],
        );
        c.busy(1.0, vec![1]);
        c.busy(3.0, vec![2]);
        c.count(10.0);
        assert_eq!(c.work, BTreeMap::from([(1, 2.0), (2, 7.0)]));
        assert_eq!(c.run(), [(1, 45), (2, 1)], "both worked");
        assert_eq!(c.run(), [(2, 1)]);
        c.busy(11.0, Vec::new());
        assert_eq!(c.run(), [(2, 1)], "until now");
        assert!(c.run().is_empty());
    }

    #[test]
    fn a_build_process_that_writes_very_much_does_not_fill_the_disk() {
        let d = tempfile::tempdir().expect("a folder");
        let r = Recorder::new(
            Some(d.path().into()),
            d.path(),
            SharedPrivate::default(),
            Start::default(),
        );
        r.begin();
        for _ in 0..1000 {
            r.text("the same");
        }
        let long = "x".repeat(MAX_CHARS - 10);
        let n = 2 * MAX_TEXT / MAX_CHARS;
        for i in 0..n {
            r.text(&format!("{long} {i}"));
        }
        r.end(End::default());
        let all = std::fs::read_dir(d.path()).expect("the folder").flatten();
        let facts = all
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "jsonl"))
            .expect("the facts");
        let text = std::fs::read_to_string(facts).expect("the facts");
        assert!(text.len() < MAX_TEXT * 5 / 4, "{}", text.len());
        assert!(text.contains("(the same line 999 more times)"));
        let facts = Facts::read(&text);
        assert!(facts.end.is_some() && facts.damaged == 0);
        let last = facts.log.back().expect("a line");
        assert!(last.ends_with(&format!(" {}", n - 1)), "the newest lines");
    }

    #[test]
    fn a_build_that_begins_after_the_app_closed_makes_no_file() {
        let d = tempfile::tempdir().expect("a folder");
        let dir = d.path().join("builds");
        let r = Recorder::new(
            Some(dir.clone()),
            d.path(),
            SharedPrivate::default(),
            Start::default(),
        );
        r.closed();
        r.begin();
        assert!(!dir.exists());
    }

    #[test]
    fn the_wait_for_memory_is_read() {
        let text = "some avg10=1.00 avg60=0.00 avg300=0.00 total=1\n\
                    full avg10=12.50 avg60=0.10 avg300=0.00 total=2\n";
        assert_eq!(parse_waits(text), Some(12.5));
        assert_eq!(parse_waits(""), None);
    }
}
