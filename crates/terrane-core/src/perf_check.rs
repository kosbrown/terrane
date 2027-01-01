//! The performance check: fixed projects that are calculated at fixed sizes, to compare
//! computers and versions. Debug mode of the app and `terrane bench --check` run it.
//!
//! The projects are in the program (`assets/checks`), so they are the same everywhere and are
//! not in the list of templates. Each size starts with a new engine: nothing comes from the cache
//! of an earlier run or of the open document, and a node that several outputs need runs one time.
//!
//! A check must not fill the computer. A size starts only when its memory is free, and it stops
//! when the free memory falls below a floor. The largest size also needs a fast computer.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::eval::budget::{Budget, default_limit, parse_mem_line};
use crate::eval::engine::Engine;
use crate::eval::exec::ParallelExecutor;
use crate::eval::lock_unpoisoned;
use crate::eval::memory::{Memory, MemoryWatch};
use crate::eval::progress::{NodeProgress, NodeRun, ProgressHook};
use crate::eval::request::{CancelToken, EvalError, EvalOpts};
use crate::gpu::types::GpuSetup;
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::params::ParamValue;
use crate::project::format::Project;
use crate::project::spec::GraphSpec;
use crate::registry::Registry;

/// The sizes of a check, in pixels across the world.
pub const SIZES: [u32; 3] = [512, 1024, 2048];
/// Sizes above this run only when the size before took less than [`SLOW`].
const ALWAYS: u32 = 1024;
const SLOW: Duration = Duration::from_secs(60);
/// What the first size needs, and the least for the next ones ([`next_need`]).
const FIRST_NEED: u64 = 512 << 20;
/// Time between two looks at the memory of the process.
const SAMPLE: Duration = Duration::from_millis(20);
const OUTPUT: &str = "basic.output";

/// A fixed project.
#[derive(Debug)]
pub struct Check {
    pub name: &'static str,
    spec: &'static str,
}

/// All checks, from light to heavy.
pub const CHECKS: [Check; 5] = [
    Check {
        name: "Noise and landform",
        spec: include_str!("../../../assets/checks/noise-and-landform.tspec"),
    },
    Check {
        name: "Erosion",
        spec: include_str!("../../../assets/checks/erosion.tspec"),
    },
    Check {
        name: "Water and plants",
        spec: include_str!("../../../assets/checks/water-and-plants.tspec"),
    },
    Check {
        name: "Settlements and roads",
        spec: include_str!("../../../assets/checks/settlements-and-roads.tspec"),
    },
    Check {
        name: "Everything",
        spec: include_str!("../../../assets/checks/everything.tspec"),
    },
];

impl Check {
    pub fn project(&self, reg: &Registry) -> Result<Project, String> {
        let text = |p: Vec<crate::project::spec::SpecProblem>| {
            let all: Vec<String> = p.iter().map(|p| p.msg.clone()).collect();
            format!("{}: {}", self.name, all.join("; "))
        };
        let spec = GraphSpec::parse(self.spec).map_err(text)?;
        spec.to_project(reg).map_err(text)
    }
}

/// How a size ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    Cancelled,
    /// It did not start, or it stopped, because too little memory was free.
    NoMemory,
    /// It did not start because the size before took long.
    TooSlow,
    Failed(String),
}

impl End {
    /// The words for the user.
    pub fn text(&self) -> String {
        match self {
            End::Done => "Done".into(),
            End::Cancelled => "Cancelled".into(),
            End::NoMemory => "Not enough free memory".into(),
            End::TooSlow => "Left out: the size before took more than 1 min".into(),
            End::Failed(why) => format!("Failed: {why}"),
        }
    }
}

/// The time of one node: all its steps.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeTime {
    pub id: NodeId,
    pub label: String,
    pub ms: f64,
    pub gpu: bool,
}

/// One size of a check.
#[derive(Clone, Debug, PartialEq)]
pub struct SizeRun {
    pub res: u32,
    pub end: End,
    pub total_ms: f64,
    /// The highest memory of the process while it ran, bytes; 0 when the system does not tell it.
    pub highest: u64,
    /// In the order of the graph.
    pub nodes: Vec<NodeTime>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CheckResult {
    pub name: &'static str,
    pub runs: Vec<SizeRun>,
}

/// What a check runs with.
pub struct Config {
    pub reg: Arc<Registry>,
    pub threads: u32,
    pub compute: Option<GpuSetup>,
    pub sizes: Vec<u32>,
}

/// What runs now.
#[derive(Clone, Debug)]
pub struct Now {
    pub name: &'static str,
    pub res: u32,
    progress: Option<Arc<NodeProgress>>,
    labels: Arc<BTreeMap<NodeId, String>>,
}

impl Now {
    /// Finished nodes and all nodes.
    pub fn count(&self) -> (usize, usize) {
        let p = self.progress.as_deref();
        p.map_or((0, self.labels.len()), |p| (p.done(), p.len()))
    }

    /// The nodes that calculate at this moment.
    pub fn running(&self) -> Vec<String> {
        let states = self.progress.iter().flat_map(|p| p.states());
        states
            .filter(|(_, s)| *s == NodeRun::Running)
            .filter_map(|(id, _)| self.labels.get(&id).cloned())
            .collect()
    }
}

/// The results, and the run that goes on. The thread of the check writes it, others read it.
#[derive(Default)]
pub struct Board {
    running: AtomicBool,
    cancel: Mutex<CancelToken>,
    now: Mutex<Option<Now>>,
    results: Mutex<Vec<CheckResult>>,
}

impl Board {
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub fn now(&self) -> Option<Now> {
        lock_unpoisoned(&self.now).clone()
    }

    /// One result for each check that ran, the last run of each.
    pub fn results(&self) -> MutexGuard<'_, Vec<CheckResult>> {
        lock_unpoisoned(&self.results)
    }

    /// Stop the run. It ends at the next cancel check of the node.
    pub fn cancel(&self) {
        lock_unpoisoned(&self.cancel).cancel();
    }

    /// Run `checks` one after the other on a thread of its own. False when a run goes on.
    pub fn start(self: &Arc<Self>, checks: Vec<&'static Check>, cfg: Config) -> bool {
        if self.running.swap(true, Ordering::AcqRel) {
            return false;
        }
        let cancel = CancelToken::new();
        *lock_unpoisoned(&self.cancel) = cancel.clone();
        let board = self.clone();
        let started = std::thread::Builder::new()
            .name("terrane-check".into())
            .spawn(move || {
                // also after a panic of the thread the app must not wait for an end
                let _end = Ending(&board);
                for c in checks {
                    if cancel.is_cancelled() {
                        break;
                    }
                    run(c, &cfg, &board, &cancel);
                }
            });
        if started.is_err() {
            self.running.store(false, Ordering::Release);
        }
        started.is_ok()
    }
}

struct Ending<'a>(&'a Board);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        *lock_unpoisoned(&self.0.now) = None;
        self.0.running.store(false, Ordering::Release);
    }
}

/// Run one check. Its result is on the board after each size.
pub fn run(check: &Check, cfg: &Config, board: &Board, cancel: &CancelToken) -> CheckResult {
    run_with(check, cfg, board, cancel, &Memory::read)
}

/// [`run`] with another source of the free memory, for tests: these must not depend on what else
/// the computer does.
#[doc(hidden)]
pub fn run_with(
    check: &Check,
    cfg: &Config,
    board: &Board,
    cancel: &CancelToken,
    memory: &(dyn Fn() -> Option<Memory> + Sync),
) -> CheckResult {
    let mut result = CheckResult {
        name: check.name,
        runs: Vec::new(),
    };
    let show = |r: &CheckResult| {
        let mut all = board.results();
        match all.iter_mut().find(|o| o.name == r.name) {
            Some(old) => *old = r.clone(),
            None => all.push(r.clone()),
        }
        let place = |r: &CheckResult| CHECKS.iter().position(|c| c.name == r.name);
        all.sort_by_key(place);
    };
    let without = |res, end| SizeRun {
        res,
        end,
        total_ms: 0.0,
        highest: 0,
        nodes: Vec::new(),
    };
    let project = match check.project(&cfg.reg) {
        Ok(p) => p,
        Err(e) => {
            result.runs.push(without(0, End::Failed(e)));
            show(&result);
            return result;
        }
    };
    let (mut need, mut took) = (FIRST_NEED, 0);
    // from before the first size: what stays of a size belongs to its need too
    let base = resident_memory().unwrap_or(0);
    for res in cfg.sizes.iter().copied() {
        let before = result.runs.last().map_or(0.0, |r| r.total_ms);
        let run = if res > ALWAYS && before > SLOW.as_secs_f64() * 1e3 {
            without(res, End::TooSlow)
        } else if memory().is_some_and(|m| m.available < need.saturating_add(floor(&m))) {
            without(res, End::NoMemory)
        } else {
            let r = size(check, &project, res, cfg, board, cancel, memory);
            // the app must not hold the free blocks of a check, and the next size starts without them
            crate::eval::heap::give_back_free_blocks();
            let more = r.highest.saturating_sub(base);
            need = next_need(took, more);
            took = more;
            r
        };
        let goes_on = run.end == End::Done;
        result.runs.push(run);
        show(&result);
        if !goes_on {
            break;
        }
    }
    result
}

/// Sets a flag when it drops.
struct SetAtEnd<'a>(&'a AtomicBool);

impl Drop for SetAtEnd<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// What the next size needs, from what the last two took. A size has four times the pixels of the
/// size before, but a part of the memory is the same at each size ("Everything" with little free
/// memory: 1.1 GB at 512 px, 1.7 GB at 1024 px). With much free memory the cache keeps more, and
/// both are higher. The run stops when this is too little.
fn next_need(before: u64, last: u64) -> u64 {
    let pixels = match before {
        0 => 0,
        b => last.saturating_sub(b) * 4,
    };
    (last + pixels).max(last * 2).max(FIRST_NEED)
}

/// The memory that a check never takes.
fn floor(m: &Memory) -> u64 {
    (1 << 30).min(m.total / 8)
}

/// The memory of this process in RAM, bytes.
fn resident_memory() -> Option<u64> {
    parse_mem_line(
        &std::fs::read_to_string("/proc/self/status").ok()?,
        "VmRSS:",
    )
}

fn size(
    check: &Check,
    project: &Project,
    res: u32,
    cfg: &Config,
    board: &Board,
    cancel: &CancelToken,
    memory: &(dyn Fn() -> Option<Memory> + Sync),
) -> SizeRun {
    let nodes = &project.graph.nodes;
    let label = |t: &str| cfg.reg.spec(t).map_or(t, |s| s.label).to_string();
    let labels: BTreeMap<NodeId, String> = nodes
        .iter()
        .map(|(id, n)| (*id, label(&n.type_id)))
        .collect();
    let labels = Arc::new(labels);
    let now = Arc::new(Mutex::new(None::<Arc<NodeProgress>>));
    let show = |progress| {
        *lock_unpoisoned(&board.now) = Some(Now {
            name: check.name,
            res,
            progress,
            labels: labels.clone(),
        });
    };
    show(None);

    // a token of its own: too little memory stops this size, and the user stops all
    let stop = CancelToken::new();
    let (short, ended) = (AtomicBool::new(false), AtomicBool::new(false));
    let highest = AtomicU64::new(resident_memory().unwrap_or(0));
    let mut times: BTreeMap<NodeId, (Duration, bool)> = BTreeMap::new();
    let start = Instant::now();
    let (end, total) = std::thread::scope(|s| {
        // also after a panic: the scope waits for the thread below
        let _end = SetAtEnd(&ended);
        let watch = || {
            while !ended.load(Ordering::Acquire) {
                highest.fetch_max(resident_memory().unwrap_or(0), Ordering::Relaxed);
                if let Some(p) = lock_unpoisoned(&now).take() {
                    show(Some(p));
                }
                if memory().is_some_and(|m| m.available < floor(&m)) {
                    short.store(true, Ordering::Release);
                    stop.cancel();
                }
                if cancel.is_cancelled() {
                    stop.cancel();
                }
                std::thread::park_timeout(SAMPLE);
            }
        };
        let watcher = std::thread::Builder::new()
            .name("terrane-check-m".into())
            .spawn_scoped(s, watch);
        let end = match &watcher {
            Ok(_) => evaluate(project, res, cfg, &stop, &now, &mut times),
            Err(e) => End::Failed(e.to_string()),
        };
        let total = start.elapsed();
        ended.store(true, Ordering::Release);
        if let Ok(w) = &watcher {
            w.thread().unpark();
        }
        (end, total)
    });
    highest.fetch_max(resident_memory().unwrap_or(0), Ordering::Relaxed);
    let end = match end {
        End::Cancelled if short.load(Ordering::Acquire) && !cancel.is_cancelled() => End::NoMemory,
        end => end,
    };
    let time = |(id, (t, gpu)): (NodeId, (Duration, bool))| NodeTime {
        id,
        label: labels.get(&id).cloned().unwrap_or_default(),
        ms: t.as_secs_f64() * 1e3,
        gpu,
    };
    SizeRun {
        res,
        end,
        total_ms: total.as_secs_f64() * 1e3,
        highest: highest.into_inner(),
        nodes: times.into_iter().map(time).collect(),
    }
}

/// Calculate every Output of `project` with an empty cache.
fn evaluate(
    project: &Project,
    res: u32,
    cfg: &Config,
    stop: &CancelToken,
    now: &Arc<Mutex<Option<Arc<NodeProgress>>>>,
    times: &mut BTreeMap<NodeId, (Duration, bool)>,
) -> End {
    let engine = Arc::new(Engine::new(cfg.reg.clone(), Budget::new(default_limit())));
    let _watch = MemoryWatch::start(engine.cache());
    let exec = ParallelExecutor::new(engine);
    let snap = GraphSnapshot::new(project.graph.clone(), 0);
    let outputs = project.graph.nodes.iter();
    for (id, n) in outputs.filter(|(_, n)| n.type_id == OUTPUT) {
        let port = match n.params.get("port") {
            Some(ParamValue::Enum(p)) => p.clone(),
            _ => "height".into(),
        };
        let listener = now.clone();
        let opts = EvalOpts {
            world: project.world.clone(),
            threads: Some(cfg.threads),
            compute: cfg.compute.clone(),
            progress: Some(ProgressHook::new(move |p| {
                *lock_unpoisoned(&listener) = Some(p);
            })),
            // the simulations have the size of the check too
            ..EvalOpts::build(res)
        };
        let target = PortRef::new(*id, &port);
        let region = project.world.grid_region(res);
        let out = exec.evaluate(&snap, &target, region, &opts, stop);
        let on_gpu: BTreeSet<NodeId> = (out.exec.backends.iter())
            .filter(|(_, tags)| tags.iter().any(|t| t.is_gpu()))
            .map(|(id, _)| *id)
            .collect();
        for t in out.report.timings.iter().filter(|t| !t.cached) {
            let e = times.entry(t.node).or_default();
            e.0 += t.time;
            e.1 |= on_gpu.contains(&t.node);
        }
        match out.result {
            Ok(_) => {}
            Err(e) if e.is_cancelled() || stop.is_cancelled() => return End::Cancelled,
            Err(EvalError::Node { error, .. }) => return End::Failed(error.to_string()),
            Err(e) => return End::Failed(e.to_string()),
        }
    }
    End::Done
}

/// "340 ms", "12.3 s".
pub fn time_text(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{ms:.0} ms")
    } else {
        format!("{:.1} s", ms / 1e3)
    }
}

impl CheckResult {
    /// The rows of the table: each node with its time at each size (`None`: it did not run), and
    /// whether it ran on the GPU.
    pub fn rows(&self) -> Vec<(String, Vec<Option<f64>>, bool)> {
        let ids: BTreeSet<NodeId> = (self.runs.iter())
            .flat_map(|r| r.nodes.iter().map(|n| n.id))
            .collect();
        let row = |id: NodeId| {
            let at: Vec<Option<&NodeTime>> = (self.runs.iter())
                .map(|r| r.nodes.iter().find(|n| n.id == id))
                .collect();
            let label = at.iter().flatten().next().map(|n| n.label.clone());
            let gpu = at.iter().flatten().any(|n| n.gpu);
            let ms = at.iter().map(|n| n.map(|n| n.ms)).collect();
            (label.unwrap_or_default(), ms, gpu)
        };
        ids.into_iter().map(row).collect()
    }

    /// The result as a table of plain text.
    pub fn table(&self) -> String {
        let mut out = format!("{}\n", self.name);
        let mut line = |name: &str, cells: Vec<String>, last: &str| {
            let cells: String = cells.iter().map(|c| format!("{c:>10}")).collect();
            let row = format!("  {name:<22}{cells}  {last}");
            // a String takes any text
            let _ = writeln!(out, "{}", row.trim_end());
        };
        // what ran; a size that did not start has only its reason below
        let ran = |r: &&SizeRun| r.total_ms > 0.0;
        let runs: Vec<&SizeRun> = self.runs.iter().filter(ran).collect();
        if !runs.is_empty() {
            let sizes = runs.iter().map(|r| format!("{} px", r.res)).collect();
            line("Node", sizes, "");
            for (name, ms, gpu) in self.rows() {
                let cells = ms.iter().take(runs.len());
                let cells = cells.map(|ms| ms.map_or("-".into(), time_text)).collect();
                line(&name, cells, if gpu { "GPU" } else { "CPU" });
            }
            let total = runs.iter().map(|r| time_text(r.total_ms)).collect();
            line("Total", total, "");
            let memory = runs.iter().map(|r| format!("{} MB", r.highest >> 20));
            line("Highest memory", memory.collect(), "");
        }
        for r in self.runs.iter().filter(|r| r.end != End::Done) {
            let _ = writeln!(out, "  {} px: {}", r.res, r.end.text());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn result(runs: Vec<SizeRun>) -> CheckResult {
        CheckResult {
            name: "Erosion",
            runs,
        }
    }

    #[test]
    fn the_table_has_the_times_and_why_a_size_is_missing() {
        let node = |id, ms, gpu| NodeTime {
            id: NodeId(id),
            label: format!("Node {id}"),
            ms,
            gpu,
        };
        let r = result(vec![
            SizeRun {
                res: 512,
                end: End::Done,
                total_ms: 1540.0,
                highest: 700 << 20,
                nodes: vec![node(1, 40.0, false), node(2, 1500.0, true)],
            },
            SizeRun {
                res: 1024,
                end: End::NoMemory,
                total_ms: 0.0,
                highest: 0,
                nodes: Vec::new(),
            },
        ]);
        let lines: Vec<String> = r.table().lines().map(str::to_string).collect();
        assert_eq!(
            lines,
            [
                "Erosion",
                "  Node                      512 px",
                "  Node 1                     40 ms  CPU",
                "  Node 2                     1.5 s  GPU",
                "  Total                      1.5 s",
                "  Highest memory            700 MB",
                "  1024 px: Not enough free memory",
            ]
        );
    }

    #[test]
    fn the_need_of_a_size_comes_from_the_sizes_before() {
        const MIB: u64 = 1 << 20;
        assert_eq!(next_need(0, 100 * MIB), FIRST_NEED);
        assert_eq!(next_need(0, 1100 * MIB), 2200 * MIB);
        assert_eq!(next_need(1100 * MIB, 1700 * MIB), 4100 * MIB);
        // the second size took less: no wrong number
        assert_eq!(next_need(1700 * MIB, 1100 * MIB), 2200 * MIB);
    }

    #[test]
    fn nothing_starts_on_a_computer_without_free_memory() {
        let cfg = Config {
            reg: Arc::new(Registry::new()),
            threads: 1,
            compute: None,
            sizes: SIZES.to_vec(),
        };
        // a project without a node: only the memory decides
        let check = Check {
            name: "Erosion",
            spec: "terrane-spec 1\nname \"Erosion\"\n",
        };
        let go = |available| {
            let memory = move || {
                Some(Memory {
                    total: 16 * GIB,
                    available,
                })
            };
            let (board, cancel) = (Board::default(), CancelToken::new());
            let r = run_with(&check, &cfg, &board, &cancel, &memory);
            r.runs
                .into_iter()
                .map(|r| (r.res, r.end))
                .collect::<Vec<_>>()
        };
        let text = result(vec![SizeRun {
            res: 512,
            end: End::NoMemory,
            total_ms: 0.0,
            highest: 0,
            nodes: Vec::new(),
        }]);
        assert_eq!(text.table(), "Erosion\n  512 px: Not enough free memory\n");
        assert_eq!(go(GIB), [(512, End::NoMemory)]);
        assert_eq!(go(8 * GIB), SIZES.map(|s| (s, End::Done)));
    }
}
