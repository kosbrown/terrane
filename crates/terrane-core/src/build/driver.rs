//! The build driver (plan 2.5 "Build driver" steps 4-7, "Journal and resume", "Cancel",
//! "Region build"; 2.9; 2.10 "GPU failure in a build").
//!
//! Owner: B2. [`run_build`] executes a [`BuildPlan`]:
//!
//! 1. **Preflight**: free disk against 1.1 x (output + scratch + refine levels), and free memory
//!    against what the build must have, unless forced.
//! 2. **Journal and store**: a fresh scratch folder (`<out>/.terrane-build`), or on resume the
//!    old one. A resume checks the build key, the device (another adapter or driver stops with a
//!    message unless the change is accepted or the build runs CPU only) and the backends: a node
//!    the journal moved to the CPU is switched off in the GPU session, so the engine plans it
//!    on the CPU again; a layer made by a backend that the current setup does not give is
//!    computed again. Every journal tile is verified (read back, blake3) and skipped when equal.
//! 3. **Sweep**: first the context pass ([`ContextLayout`]) makes the simulations (`prepare` of
//!    Global nodes, always on the CPU) and everything they read, in tiles. The results stay in
//!    the engine cache until the last block. Then blocks of tiles row-major from the south. Each
//!    layer of each Output node is one tiled request per block (tiles are jobs of the evaluation
//!    pool, at most `workers` in flight). A tile that a later tile reads can wait on the disk.
//!    Each finished tile is written to the store (lz4, lossless) and journaled at once.
//! 4. **GPU failure**: a request whose GPU kernel failed was already finished on the CPU by the
//!    evaluator; the kernel is off for the rest of the build. The driver then decides with
//!    [`OnGpuFailure::decide`]: recompute (the layers that depend on the node are invalidated and
//!    swept again, so no layer mixes backends) or stop (the same layers are invalidated and the
//!    build ends with a resumable journal and the recompute cost).
//! 5. **Points and export**: point outputs are evaluated once; every Output node is written
//!    (`export.rs`); `manifest.json` lists the files with blake3, the policy, the device, the
//!    backend of every node and the fallbacks. Thread counts and times are not in the manifest,
//!    so it is the same for every thread count.
//!
//! While the sweep runs, a second thread reports the node that runs now ([`BuildEvent::Work`]):
//! the simulations of a large build can take a long time before the first tile. A
//! [`MemoryGuard`] stops the build when the computer runs out of memory; the journal stays
//! resumable.
//!
//! Cancel: the token is checked by every node at least once per band (rule 5); the driver checks
//! it between requests and returns [`BuildOutcome::Cancelled`] with a resumable journal and
//! `"complete": false` in the manifest.

use crate::build::estimate::{Estimate, Preflight, memory_check, preflight};
use crate::build::export::{
    ExportError, ExportSource, OutputInputs, OutputLayer, PlannedOutput, WrittenFile,
    export_output_with,
};
use crate::build::export_tempestarium::{self as tempestarium, InputSources};
use crate::build::export_usd::{UsdSources, usd_scene_sources};
use crate::build::journal::{self, JOURNAL_VERSION, Journal, JournalState, Record, tile_hash};
use crate::build::plan::{Block, BuildPlan, BuildTile, DeviceInfo, context_layout, set_targets};
use crate::build::profile::OnGpuFailure;
use crate::data::Data;
use crate::eval::budget::Budget;
use crate::eval::context::{ContextPins, ContextRun};
use crate::eval::exec::ParallelExecutor;
use crate::eval::lock_unpoisoned;
use crate::eval::memory::{Memory, MemoryGuard, MemoryReader, gib, system_memory};
use crate::eval::progress::{NodeProgress, NodeRun, ProgressHook};
use crate::eval::request::{CancelToken, EvalError, EvalOpts};
use crate::eval::spill::SpillDir;
use crate::eval::threads::{EvalPool, IoThreads, enter_low_priority};
use crate::eval::tiled::{self, TileReady, TiledOpts, TiledOutcome, tile_grid};
use crate::field::{Field, FieldKind};
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::io::common::IoError;
use crate::io::manifest::ExportManifest;
use crate::io::tempestarium::TempestariumExport;
use crate::io::tiles_out::ExportThreads;
use crate::points::PointSet;
use crate::region::Region;
use crate::tile::codec::Codec;
use crate::tile::store::{LayerSpec, StoreManifest, StoreOptions, TileError, TileStore};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use thiserror::Error;

/// Name of the scratch folder inside the output folder.
pub const SCRATCH_DIR: &str = ".terrane-build";
/// Name of the tile store inside the scratch folder.
pub const STORE_DIR: &str = "store";
/// Name of the folder inside the scratch folder for the tiles that later tiles read.
const SPILL_DIR: &str = "kept";
/// Codec of the scratch layers: lossless, so a resumed build equals an uninterrupted one.
pub const SCRATCH_CODEC: Codec = Codec::F32Lz4;

/// Errors that end a build before or outside the sweep.
#[derive(Debug, Error)]
pub enum BuildError {
    #[error("not enough disk: {needed} bytes needed, {free} free (use force to build anyway)")]
    Preflight { needed: u64, free: u64 },
    #[error(
        "not enough memory: this build needs {}, and {} is free (use force to build anyway)",
        gib(*needed),
        gib(*free)
    )]
    Memory { needed: u64, free: u64 },
    #[error(
        "the journal belongs to another build (the project or profile changed); build again without resume"
    )]
    KeyChanged,
    #[error(
        "the journal was written on {old}, this run uses {new}; resume with accept-driver-change or CPU only"
    )]
    DriverChanged { old: String, new: String },
    #[error("journal: {0}")]
    Journal(String),
    #[error("scratch store: {0}")]
    Store(#[from] TileError),
    #[error("evaluation of {output:?}: {error}")]
    Eval { output: NodeId, error: EvalError },
    #[error("{0}")]
    Export(#[from] ExportError),
    #[error("{0}")]
    Io(#[from] IoError),
    #[error("internal: {0}")]
    Internal(String),
}

fn journal_error(e: std::io::Error) -> BuildError {
    BuildError::Journal(e.to_string())
}

/// How a build ended.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildOutcome {
    Complete,
    Cancelled,
    /// Stopped by the GPU failure rule (the message gives the recompute cost), or because the
    /// computer had too little free memory.
    Stopped(String),
}

/// The state of a tile in [`BuildEvent::Tile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    /// Verified from the journal of an earlier run.
    Skipped,
    Done,
}

/// Progress of a build, for the build tab and `--progress json`.
#[derive(Clone, Debug, PartialEq)]
pub enum BuildEvent {
    Phase(&'static str),
    Tile {
        layer: String,
        tx: u32,
        ty: u32,
        state: TileState,
        done: u64,
        total: u64,
    },
    Notice(String),
    /// What the running request does now. It comes when the node changes.
    Work {
        /// The label of a node that runs at this moment.
        node: String,
        /// Finished nodes of the request, and all of them.
        nodes_done: usize,
        nodes: usize,
        /// The tiles that the request makes.
        tiles: usize,
    },
    /// Every node of the running request with its state and its finished part in percent. It
    /// comes when one of them changes, at most once in each look.
    Nodes(Vec<(NodeId, NodeRun, u8)>),
    /// The nodes of which a step runs at this moment. A node of a tiled request is
    /// [`NodeRun::Running`] also while it waits for its next tile. It comes when the set changes,
    /// at most once in each look.
    Busy(Vec<NodeId>),
}

/// Receives build events on the driver's thread, and [`BuildEvent::Work`] and
/// [`BuildEvent::Nodes`] on one of its own.
pub type EventSink = Arc<dyn Fn(&BuildEvent) + Send + Sync>;

/// Options of one run of the driver.
#[derive(Clone, Default)]
pub struct BuildOptions {
    pub out_dir: PathBuf,
    /// Continue from the journal of an earlier run.
    pub resume: bool,
    /// Build even when the preflight refuses.
    pub force: bool,
    /// A resume on another adapter or driver continues and records both drivers.
    pub accept_driver_change: bool,
    /// Keep the scratch folder after a complete build.
    pub keep_scratch: bool,
    pub on_event: Option<EventSink>,
    /// Where the free memory is read; `None`: from this computer.
    pub memory: Option<MemoryReader>,
}

/// What a run did.
#[derive(Clone, Debug, PartialEq)]
pub struct BuildReport {
    pub outcome: BuildOutcome,
    pub tiles_total: u64,
    pub tiles_written: u64,
    pub tiles_skipped: u64,
    pub requests: u64,
    /// `prepare` steps computed (context passes); cache hits are not counted.
    pub prepares: u64,
    pub files: Vec<WrittenFile>,
    pub manifest: Option<PathBuf>,
    pub notices: Vec<String>,
    /// GPU fallbacks of this run (journal records).
    pub fallbacks: Vec<Record>,
    /// The most bytes the evaluator's memory gate reserved in one request.
    pub peak_reserved: u64,
    /// The largest size of the scratch store on disk during the run.
    pub peak_scratch_bytes: u64,
    pub elapsed: Duration,
}

/// The scratch folder of a build.
pub fn scratch_dir(out_dir: &Path) -> PathBuf {
    out_dir.join(SCRATCH_DIR)
}

/// Run a build (see the module documentation). Call it on a coordinator thread, never inside
/// the evaluation pool.
pub fn run_build(
    exec: &ParallelExecutor,
    graph: &GraphSnapshot,
    plan: &BuildPlan,
    opts: &BuildOptions,
    cancel: &CancelToken,
) -> Result<BuildReport, BuildError> {
    let _limit = EngineLimit::set(
        exec.engine().budget(),
        engine_limit(&plan.estimate),
        plan.estimate.engine_bytes,
    );
    let memory = opts.memory.clone().unwrap_or_else(system_memory);
    if let Some((m, _)) = memory() {
        let budget = exec.engine().budget();
        budget.set_step_limit(m.room().saturating_add(budget.used()));
    }
    let mut run = Run::start(exec, graph, plan, opts, cancel, &memory)?;
    let guard = MemoryGuard::start(cancel, memory);
    let reporter = run.work.start(opts.on_event.clone(), plan);
    let ended = run.sweep().and_then(|outcome| match outcome {
        BuildOutcome::Complete => run.export_all(),
        other => Ok(other),
    });
    drop(reporter);
    let low = guard.and_then(|g| g.stopped());
    let Some(m) = low.filter(|_| !matches!(ended, Ok(BuildOutcome::Complete))) else {
        return run.finish(ended?);
    };
    let msg = format!(
        "The computer had only {} of free memory left. Close other programs, or build a smaller image.",
        gib(m.available)
    );
    run.stopped(msg.clone())?;
    run.finish(BuildOutcome::Stopped(msg))
}

/// The time between two looks at the node that runs.
const WORK_PERIOD: Duration = Duration::from_millis(250);

/// The progress of the running request, and the number of its tiles.
type RunningRequest = Arc<Mutex<Option<(Arc<NodeProgress>, usize)>>>;

/// What the running request does, for the reporter thread.
#[derive(Clone, Default)]
struct WorkView(RunningRequest);

impl WorkView {
    /// The options of a request that makes `tiles` tiles.
    fn watched(&self, opts: &EvalOpts, tiles: usize) -> EvalOpts {
        let view = self.0.clone();
        let hook = move |p| *lock_unpoisoned(&view) = Some((p, tiles));
        EvalOpts {
            progress: Some(ProgressHook::new(hook)),
            ..opts.clone()
        }
    }

    /// Report to `sink` until the sender drops.
    #[allow(clippy::disallowed_methods)] // it only looks at the progress, it makes no result
    fn start(&self, sink: Option<EventSink>, plan: &BuildPlan) -> Option<Sender<()>> {
        let sink = sink?;
        let labels: BTreeMap<NodeId, String> = (plan.nodes.iter())
            .map(|(id, n)| (*id, n.label.clone()))
            .collect();
        let (stop, gone) = channel();
        let view = self.0.clone();
        let mut last = None;
        let mut shown = Vec::new();
        let mut worked = Vec::new();
        let report = move || {
            while let Err(RecvTimeoutError::Timeout) = gone.recv_timeout(WORK_PERIOD) {
                let Some((progress, tiles)) = lock_unpoisoned(&view).clone() else {
                    continue;
                };
                let nodes: Vec<_> = progress.parts().collect();
                if nodes != shown {
                    sink(&BuildEvent::Nodes(nodes.clone()));
                    shown = nodes;
                }
                let busy: Vec<NodeId> = progress.busy().collect();
                if busy != worked {
                    sink(&BuildEvent::Busy(busy.clone()));
                    worked.clone_from(&busy);
                }
                // The same node as before while it runs: the line does not jump between two.
                let same = last.as_ref().and_then(|(node, _)| *node);
                let same = same.filter(|n| busy.contains(n));
                let node = same.or_else(|| busy.first().copied());
                let now = (node, progress.done());
                if node.is_none() || last == Some(now) {
                    continue;
                }
                last = Some(now);
                let label = node.and_then(|n| labels.get(&n)).cloned();
                sink(&BuildEvent::Work {
                    node: label.unwrap_or_default(),
                    nodes_done: now.1,
                    nodes: progress.len(),
                    tiles,
                });
            }
        };
        std::thread::Builder::new()
            .name("terrane-work".into())
            .spawn(report)
            .ok()
            .map(|_| stop)
    }
}

/// Memory inside the nodes that the engine does not count (450 MiB measured with 4 workers).
const SHORT_LIVED_BYTES: u64 = 768 << 20;

/// The bytes that the engine may use in a build. It does not count the tiles that the tile store
/// keeps in memory, the copies of finished tiles, and the short-lived memory inside the nodes, so these
/// parts are taken from the budget. What the plan must have always fits.
fn engine_limit(e: &Estimate) -> u64 {
    let store = e.tile_cache_bytes.min(e.scratch_bytes);
    let short_lived = (e.budget / 8).min(SHORT_LIVED_BYTES);
    e.budget
        .saturating_sub(store + short_lived + e.copy_bytes)
        .max(e.engine_bytes.min(e.budget))
}

/// The limit of the engine's budget while a build runs.
struct EngineLimit {
    budget: Budget,
    before: u64,
}

impl EngineLimit {
    /// Raises the limit that the process was given only to `least`, which the build must have and
    /// which the memory check found free: with less, a node fails in the middle of the build.
    fn set(budget: &Budget, limit: u64, least: u64) -> Self {
        // not the cap: it is low only while the computer has little free memory
        let before = budget.set_limit_value();
        budget.set_limit(limit.min(before).max(least));
        Self {
            budget: budget.clone(),
            before,
        }
    }
}

impl Drop for EngineLimit {
    fn drop(&mut self) {
        self.budget.set_limit(self.before);
        self.budget.set_step_limit(0);
    }
}

/// One run of the driver.
struct Run<'a> {
    exec: &'a ParallelExecutor,
    graph: &'a GraphSnapshot,
    plan: &'a BuildPlan,
    opts: &'a BuildOptions,
    cancel: &'a CancelToken,
    store: TileStore,
    journal: Arc<Mutex<Journal>>,
    /// The simulations of the build and what they read, from the start of the sweep on.
    context: Option<Arc<ContextPins>>,
    /// The tiles that [`Run::context`] is for.
    prepared: BTreeSet<(String, usize)>,
    /// Verified or written tiles: `(layer, tile index)`.
    done: BTreeSet<(String, usize)>,
    /// Backends of this run (the plan's, updated by journal and fallbacks).
    backends: BTreeMap<NodeId, String>,
    devices: Vec<DeviceInfo>,
    report: BuildReport,
    t0: Instant,
    work: WorkView,
}

impl<'a> Run<'a> {
    fn start(
        exec: &'a ParallelExecutor,
        graph: &'a GraphSnapshot,
        plan: &'a BuildPlan,
        opts: &'a BuildOptions,
        cancel: &'a CancelToken,
        memory: &MemoryReader,
    ) -> Result<Self, BuildError> {
        let t0 = Instant::now();
        if plan.profile.low_priority {
            enter_low_priority();
        }
        if let Preflight::Refused { needed, free } =
            preflight(&plan.estimate, &opts.out_dir, opts.force)
        {
            return Err(BuildError::Preflight { needed, free });
        }
        // The engine gives results of an earlier build back when this one needs the room.
        let free = memory().map(|(m, _)| Memory {
            available: (m.available).saturating_add(exec.engine().budget().used()),
            ..m
        });
        if let Preflight::Refused { needed, free } = memory_check(&plan.estimate, free, opts.force)
        {
            return Err(BuildError::Memory { needed, free });
        }
        let scratch = scratch_dir(&opts.out_dir);
        let state = if opts.resume {
            journal::read(&scratch.join(journal::JOURNAL_NAME)).map_err(journal_error)?
        } else {
            remove_scratch(&scratch)?;
            JournalState::default()
        };
        // left by a build that was stopped
        remove_scratch(&scratch.join(SPILL_DIR))?;
        let store = open_store(plan, &scratch, opts.resume)?;
        let journal = Journal::open(&scratch).map_err(journal_error)?;
        let total = (plan.tiles.len() * plan.layers().count()) as u64;
        let mut run = Self {
            exec,
            graph,
            plan,
            opts,
            cancel,
            store,
            journal: Arc::new(Mutex::new(journal)),
            context: None,
            prepared: BTreeSet::new(),
            done: BTreeSet::new(),
            backends: plan.backends(),
            devices: plan.device.iter().cloned().collect(),
            report: BuildReport {
                outcome: BuildOutcome::Complete,
                tiles_total: total,
                tiles_written: 0,
                tiles_skipped: 0,
                requests: 0,
                prepares: 0,
                files: Vec::new(),
                manifest: None,
                notices: plan.notices.clone(),
                fallbacks: Vec::new(),
                peak_reserved: 0,
                peak_scratch_bytes: 0,
                elapsed: Duration::ZERO,
            },
            t0,
            work: WorkView::default(),
        };
        if opts.resume {
            run.check_resume(&state)?;
        }
        run.append_synced(&run.start_record(opts.resume))?;
        if opts.resume {
            run.verify_tiles(&state)?;
        }
        Ok(run)
    }

    fn append_synced(&self, r: &Record) -> Result<(), BuildError> {
        let mut journal = lock_unpoisoned(&self.journal);
        journal.append_synced(r).map_err(journal_error)
    }

    fn emit(&self, e: BuildEvent) {
        if let Some(sink) = &self.opts.on_event {
            sink(&e);
        }
    }

    fn notice(&mut self, msg: String) {
        self.emit(BuildEvent::Notice(msg.clone()));
        self.report.notices.push(msg);
    }

    fn start_record(&self, resumed: bool) -> Record {
        Record::Start {
            version: JOURNAL_VERSION,
            key: self.plan.key.clone(),
            backends: journal::backends_record(&self.backends),
            device: self.plan.device.clone(),
            policy: format!("{:?}", self.plan.policy),
            tiles: self.report.tiles_total,
            resumed,
        }
    }

    // ---- resume ----

    /// Key, device and backend checks of a resume.
    fn check_resume(&mut self, state: &JournalState) -> Result<(), BuildError> {
        if state.key.as_deref().is_some_and(|k| k != self.plan.key) {
            return Err(BuildError::KeyChanged);
        }
        self.check_device(state)?;
        self.adopt_journal_backends(state)
    }

    /// Another adapter or driver stops the resume unless accepted or the run is CPU only.
    fn check_device(&mut self, state: &JournalState) -> Result<(), BuildError> {
        let (Some(old), Some(new)) = (state.device(), self.plan.device.as_ref()) else {
            return Ok(());
        };
        if old.hash == new.hash {
            return Ok(());
        }
        if !self.opts.accept_driver_change {
            return Err(BuildError::DriverChanged {
                old: format!("{} ({})", old.adapter, old.driver),
                new: format!("{} ({})", new.adapter, new.driver),
            });
        }
        self.append_synced(&Record::DriverChange {
            old: Some(old.clone()),
            new: Some(new.clone()),
        })?;
        self.devices = state.devices.clone();
        if self.devices.last() != Some(new) {
            self.devices.push(new.clone());
        }
        self.notice(format!(
            "Resumed on {} ({}); the journal was written on {} ({}).",
            new.adapter, new.driver, old.adapter, old.driver
        ));
        Ok(())
    }

    /// The journal's backends win: a node it moved to the CPU is switched off in the GPU session;
    /// layers made by a backend this run cannot give are computed again.
    fn adopt_journal_backends(&mut self, state: &JournalState) -> Result<(), BuildError> {
        let mut changed = Vec::new();
        for (node, old) in &state.backends {
            let Some(new) = self.backends.get(node).cloned() else {
                continue;
            };
            if old == &new || same_kernel(old, &new) && self.opts.accept_driver_change {
                continue;
            }
            if old == "cpu" {
                self.switch_off(*node);
            } else {
                changed.push(*node);
            }
        }
        if !changed.is_empty() {
            let layers = self.layers_depending_on(&changed);
            self.invalidate(layers, "the backend of a node changed since the journal")?;
        }
        Ok(())
    }

    /// Switch a node's GPU kernel off for this build (the engine then plans it on the CPU).
    fn switch_off(&mut self, node: NodeId) {
        let Some(n) = self.plan.nodes.get(&node) else {
            return;
        };
        if let Some(setup) = &self.plan.opts.compute {
            setup.session.switch_off_kernel(&n.type_id);
        }
        self.backends.insert(node, "cpu".into());
    }

    /// Verified journal tiles go into `done`.
    fn verify_tiles(&mut self, state: &JournalState) -> Result<(), BuildError> {
        let index: BTreeMap<(u32, u32), usize> = self
            .plan
            .tiles
            .iter()
            .enumerate()
            .map(|(i, t)| ((t.tx, t.ty), i))
            .collect();
        for ((layer, tx, ty), hash) in &state.tiles {
            let Some(&i) = index.get(&(*tx, *ty)) else {
                continue;
            };
            if self.done.contains(&(layer.clone(), i)) || !self.tile_matches(layer, *tx, *ty, hash)
            {
                continue;
            }
            self.done.insert((layer.clone(), i));
            self.report.tiles_skipped += 1;
            self.emit_tile(layer, i, TileState::Skipped);
        }
        Ok(())
    }

    fn tile_matches(&self, layer: &str, tx: u32, ty: u32, hash: &str) -> bool {
        let Ok(k) = self.store.key(layer, 0, tx, ty) else {
            return false;
        };
        self.store.has_tile(k) && self.store.read_tile(k).is_ok_and(|f| tile_hash(&f) == hash)
    }

    // ---- sweep ----

    /// Every block, every layer; restarted after a GPU fallback that invalidated layers.
    fn sweep(&mut self) -> Result<BuildOutcome, BuildError> {
        self.emit(BuildEvent::Phase("sweep"));
        let plan = self.plan;
        let layers: Vec<_> = plan.layers().collect();
        'restart: loop {
            match self.make_context() {
                Err(BuildError::Eval { error, .. }) if error.is_cancelled() => {
                    return Ok(BuildOutcome::Cancelled);
                }
                made => made?,
            }
            for block in &plan.blocks {
                for i in 0..layers.len() {
                    match self.run_block(block, &layers[i..])? {
                        Step::Next => {}
                        Step::Restart => continue 'restart,
                        Step::End(outcome) => return Ok(outcome),
                    }
                }
            }
            return Ok(BuildOutcome::Complete);
        }
    }

    /// The tiles of `layer` in `block` that are not there yet.
    fn missing(&self, block: &Block, layer: &str) -> Vec<usize> {
        let done = |i: &usize| self.done.contains(&(layer.to_string(), *i));
        (block.tiles.iter().copied()).filter(|i| !done(i)).collect()
    }

    /// Make the simulations and what they read, before the first tile. Their results do not
    /// depend on a GPU, so they also serve the tiles after a GPU failure. Tiles that were finished
    /// at the start and must be made again then get what they still need.
    fn make_context(&mut self) -> Result<(), BuildError> {
        let plan = self.plan;
        let Some(whole) = plan.context.as_ref() else {
            return Ok(());
        };
        let first = self.prepared.is_empty();
        let mut targets = Vec::new();
        for (out, l) in plan.layers() {
            for (i, t) in plan.tiles.iter().enumerate() {
                let tile = (l.layer.clone(), i);
                if !self.done.contains(&tile) && self.prepared.insert(tile) {
                    targets.push((l.target(out.node), t.region));
                }
            }
        }
        let layout = if first && self.done.is_empty() {
            whole.clone()
        } else {
            let sets = set_targets(self.graph, &plan.outputs).filter(|_| first);
            let sets = sets.map(|(_, t)| (t, plan.points_region)).collect();
            let engine = self.exec.engine();
            let rest = context_layout(engine, self.graph, &plan.opts, targets, sets);
            match rest.map_err(|e| self.context_error(e))? {
                Some(l) => Arc::new(l),
                None => return Ok(()),
            }
        };
        let tiles = plan.blocks.first().map_or(1, |b| b.tiles.len());
        let pins = layout.run(&ContextRun {
            exec: self.exec,
            window: plan.estimate.workers,
            spill: Some(self.spill()),
            progress: self.work.watched(&plan.opts, tiles).progress,
            cancel: self.cancel,
        });
        let pins = pins.map_err(|e| self.context_error(e))?;
        self.report.prepares += pins.prepares;
        self.report.peak_reserved = self.report.peak_reserved.max(pins.peak_reserved);
        self.context = Some(Arc::new(
            match self.context.take().and_then(Arc::into_inner) {
                Some(mut before) => {
                    before.absorb(pins);
                    before
                }
                None => pins,
            },
        ));
        Ok(())
    }

    /// An error before the first tile, with the first Output that reads the node.
    fn context_error(&self, error: EvalError) -> BuildError {
        let reads = |o: &&PlannedOutput| match &error {
            EvalError::Node { node, .. } => {
                BuildPlan::closure_of(self.graph, o.node).contains(node)
            }
            _ => true,
        };
        let mut raster = self.plan.outputs.iter().filter(|o| !o.layers.is_empty());
        let output = raster.find(reads).or(self.plan.outputs.first());
        BuildError::Eval {
            output: output.map_or(NodeId(0), |o| o.node),
            error,
        }
    }

    /// Where tiles wait that later tiles read.
    fn spill(&self) -> SpillDir {
        SpillDir {
            dir: scratch_dir(&self.opts.out_dir).join(SPILL_DIR),
            keep: self.plan.estimate.keep_bytes,
        }
    }

    /// The missing tiles of the first of `layers` in one block: one request. Later layers that are
    /// other outputs of the same node, with the same missing tiles, come with it: the node makes
    /// all its outputs at one time. Each tile goes to the store and the journal when it is ready.
    fn run_block(
        &mut self,
        block: &Block,
        layers: &[(&PlannedOutput, &OutputLayer)],
    ) -> Result<Step, BuildError> {
        if self.cancel.is_cancelled() {
            return Ok(Step::End(BuildOutcome::Cancelled));
        }
        let Some(((out, layer), later)) = layers.split_first() else {
            return Ok(Step::Next);
        };
        let missing = self.missing(block, &layer.layer);
        let Some(region) =
            crate::build::plan::union(missing.iter().map(|&i| self.plan.tiles[i].region))
        else {
            return Ok(Step::Next);
        };
        let target = layer.target(out.node);
        // The tiles of a request lie on the grid of the world, those of the store begin at the
        // corner of the build. In a region build they can differ.
        let grid = tile_grid(&region, self.plan.tile_px);
        let on_grid = |i: &usize| grid.iter().any(|g| g.region == self.plan.tiles[*i].region);
        let hand_over = !self.plan.direct && missing.iter().all(on_grid);
        let mut of_request = vec![(layer.layer.clone(), target.port.clone())];
        let mut read_again = false;
        for (o, l) in later {
            let tiles = self.missing(block, &l.layer);
            let t = l.target(o.node);
            if hand_over && t.node == target.node && tiles == missing {
                of_request.push((l.layer.clone(), t.port));
            } else if !tiles.is_empty() {
                read_again |= BuildPlan::closure_of(self.graph, t.node).contains(&target.node);
            }
        }
        let writer = Arc::new(TileWriter {
            store: self.store.clone(),
            journal: self.journal.clone(),
            layers: of_request,
            tiles: (missing.iter().map(|&i| (i, self.plan.tiles[i]))).collect(),
            at_once: self.plan.opts.compute.is_none(),
            sink: self.opts.on_event.clone(),
            done: self.done.len() as u64,
            total: self.report.tiles_total,
            written: Mutex::new(Written::default()),
        });
        let to = hand_over.then_some(HandOver { read_again });
        let answer = self.evaluate_field(&target, region, &writer, to);
        let mut written = std::mem::take(&mut *lock_unpoisoned(&writer.written));
        if matches!(answer, Answer::Made) && written.error.is_none() && !writer.at_once {
            written.error = writer.commit_all(&written.tiles).err();
        }
        if writer.at_once || matches!(answer, Answer::Made) {
            for (l, i) in written.tiles.keys() {
                self.done.insert((writer.layers[*l].0.clone(), *i));
                self.report.tiles_written += 1;
            }
        }
        let disk = self.store.stats().disk_bytes;
        self.report.peak_scratch_bytes = self.report.peak_scratch_bytes.max(disk);
        if let Some(e) = written.error {
            return Err(e);
        }
        match answer {
            Answer::Made => Ok(Step::Next),
            Answer::Cancelled => Ok(Step::End(BuildOutcome::Cancelled)),
            Answer::Failed(error) => Err(BuildError::Eval {
                output: out.node,
                error,
            }),
            Answer::GpuFailed(types) => self.gpu_failure(&types),
        }
    }

    /// One request of the sweep. Its tiles go to `writer`.
    fn evaluate_field(
        &mut self,
        target: &PortRef,
        region: Region,
        writer: &Arc<TileWriter>,
        hand_over: Option<HandOver>,
    ) -> Answer {
        self.report.requests += 1;
        let read_again = hand_over.as_ref().is_some_and(|h| h.read_again);
        let hand_over = hand_over.is_some();
        let mut more_ports: Vec<String> = Vec::new();
        for (_, port) in &writer.layers {
            if *port != target.port && !more_ports.contains(port) {
                more_ports.push(port.clone());
            }
        }
        let to = writer.clone();
        let topts = TiledOpts {
            tile_px: self.plan.tile_px,
            window: Some(self.plan.estimate.workers),
            force: !self.plan.direct,
            on_tile: hand_over.then(|| Arc::new(move |t: &TileReady| to.take(t)) as _),
            context: self.context.clone(),
            spill: Some(self.spill()),
            hand_over,
            more_ports,
            read_again,
        };
        let opts = self.work.watched(&self.plan.opts, writer.tiles.len());
        let (exec, graph, cancel) = (self.exec, self.graph, self.cancel);
        let (result, report, stats) = if hand_over {
            let out = tiled::evaluate_tiled(exec, graph, target, region, &opts, &topts, cancel);
            let TiledOutcome {
                result,
                report,
                stats,
            } = out;
            (result.map(|_| None), report, stats)
        } else {
            let out = tiled::evaluate(exec, graph, target, region, &opts, &topts, cancel);
            (out.result.map(Some), out.report, out.stats)
        };
        self.report.peak_reserved = self.report.peak_reserved.max(stats.peak_reserved);
        self.report.prepares += report
            .timings
            .iter()
            .filter(|t| t.what == "prepare" && !t.cached)
            .count() as u64;
        let failed_gpu: BTreeSet<String> = report
            .gpu_notices
            .iter()
            .map(|n| n.type_id.clone())
            .collect();
        match result {
            Err(e) if e.is_cancelled() || self.cancel.is_cancelled() => Answer::Cancelled,
            Err(e) => Answer::Failed(e),
            Ok(_) if !failed_gpu.is_empty() => Answer::GpuFailed(failed_gpu),
            Ok(None) => Answer::Made,
            Ok(Some(Data::Field(f))) => {
                writer.take_all(&f);
                Answer::Made
            }
            Ok(Some(_)) => Answer::Failed(EvalError::NoOutput {
                node: target.node,
                port: target.port.clone(),
            }),
        }
    }

    fn emit_tile(&self, layer: &str, i: usize, state: TileState) {
        let t = self.plan.tiles[i];
        self.emit(BuildEvent::Tile {
            layer: layer.into(),
            tx: t.tx,
            ty: t.ty,
            state,
            done: self.done.len() as u64,
            total: self.report.tiles_total,
        });
    }

    // ---- GPU failure ----

    /// A GPU kernel failed in a request (the evaluator already switched it off): invalidate
    /// the layers that depend on its nodes, then recompute or stop.
    fn gpu_failure(&mut self, types: &BTreeSet<String>) -> Result<Step, BuildError> {
        let nodes: Vec<NodeId> = self
            .plan
            .nodes
            .iter()
            .filter(|(id, n)| {
                types.contains(&n.type_id) && self.backends.get(id).is_some_and(|b| b != "cpu")
            })
            .map(|(id, _)| *id)
            .collect();
        let layers = self.layers_depending_on(&nodes);
        let affected = self.done.iter().filter(|(l, _)| layers.contains(l)).count() as u64;
        let action = OnGpuFailure::decide(self.plan.profile.on_gpu_failure, affected);
        let action_id = match action {
            OnGpuFailure::Recompute => "recompute",
            OnGpuFailure::Stop => "stop",
        };
        for node in &nodes {
            let r = Record::Fallback {
                node: *node,
                from: self.backends.get(node).cloned().unwrap_or_default(),
                to: "cpu".into(),
                tiles: affected,
                action: action_id.into(),
            };
            self.append_synced(&r)?;
            self.report.fallbacks.push(r);
            self.backends.insert(*node, "cpu".into());
        }
        self.invalidate(layers, "a GPU kernel failed; the node moved to the CPU")?;
        match action {
            OnGpuFailure::Recompute => {
                self.notice(format!(
                    "A GPU kernel failed ({}); {affected} finished tiles are computed again on the CPU.",
                    types.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
                Ok(Step::Restart)
            }
            OnGpuFailure::Stop => {
                let secs = self.recompute_seconds(affected);
                let msg = format!(
                    "A GPU kernel failed ({}). Recomputing {affected} finished tiles on the CPU takes about {secs:.0} s; the build stopped. Resume to continue on the CPU.",
                    types.iter().cloned().collect::<Vec<_>>().join(", ")
                );
                self.stopped(msg.clone())?;
                Ok(Step::End(BuildOutcome::Stopped(msg)))
            }
        }
    }

    /// The journal gets the reason of a stop.
    fn stopped(&mut self, reason: String) -> Result<(), BuildError> {
        self.append_synced(&Record::Stopped { reason })
    }

    /// Seconds to compute `tiles` tiles again, by the plan's time per tile.
    fn recompute_seconds(&self, tiles: u64) -> f64 {
        let per_tile = self.plan.estimate.seconds / self.report.tiles_total.max(1) as f64;
        per_tile * tiles as f64
    }

    /// Layers of outputs whose upstream contains any of `nodes`.
    fn layers_depending_on(&self, nodes: &[NodeId]) -> Vec<String> {
        self.plan
            .outputs
            .iter()
            .filter(|o| {
                let up = BuildPlan::closure_of(self.graph, o.node);
                nodes.iter().any(|n| up.contains(n))
            })
            .flat_map(|o| o.layers.iter().map(|l| l.layer.clone()))
            .collect()
    }

    /// Forget the tiles of `layers` (journal record, store files and `done`).
    fn invalidate(&mut self, layers: Vec<String>, reason: &str) -> Result<(), BuildError> {
        if layers.is_empty() {
            return Ok(());
        }
        self.append_synced(&Record::Invalidate {
            layers: layers.clone(),
            reason: reason.into(),
        })?;
        for layer in &layers {
            for [tx, ty] in self.store.tiles_done(layer, 0)? {
                self.store.remove_tile(self.store.key(layer, 0, tx, ty)?)?;
            }
        }
        self.done.retain(|(l, _)| !layers.contains(l));
        Ok(())
    }

    // ---- points, export, manifest ----

    fn finish(mut self, outcome: BuildOutcome) -> Result<BuildReport, BuildError> {
        if outcome == BuildOutcome::Cancelled {
            self.append_synced(&Record::Cancelled)?;
        }
        self.write_manifest(outcome == BuildOutcome::Complete)?;
        if outcome == BuildOutcome::Complete {
            self.append_synced(&Record::Complete)?;
            if !self.opts.keep_scratch {
                remove_scratch(&scratch_dir(&self.opts.out_dir))?;
            }
        }
        self.emit(BuildEvent::Phase("done"));
        self.report.outcome = outcome;
        self.report.elapsed = self.t0.elapsed();
        Ok(self.report)
    }

    /// Writes the files. A cancel stops between two outputs, never inside a file.
    fn export_all(&mut self) -> Result<BuildOutcome, BuildError> {
        match self.write_outputs() {
            Err(BuildError::Eval { error, .. }) if error.is_cancelled() => {
                Ok(BuildOutcome::Cancelled)
            }
            other => other,
        }
    }

    fn write_outputs(&mut self) -> Result<BuildOutcome, BuildError> {
        self.emit(BuildEvent::Phase("export"));
        let points = self.evaluate_points()?;
        let scenes = self.evaluate_usd_sources()?;
        let heights = self.evaluate_tempestarium_heights()?;
        // Nothing reads the simulations any more.
        self.context = None;
        let pool = self
            .exec
            .engine()
            .pool(self.plan.threads)
            .map_err(|e| BuildError::Internal(e.to_string()))?;
        let weather = self.tempestarium_exports(&heights, &pool)?;
        let io = IoThreads::start().map_err(|e| BuildError::Internal(e.to_string()))?;
        let src = ExportSource {
            store: &self.store,
            world: &self.plan.opts.world,
            region: self.plan.region,
            out_dir: &self.opts.out_dir,
            threads: ExportThreads {
                pool: &pool,
                io: &io,
            },
        };
        let mut files = Vec::new();
        for out in &self.plan.outputs {
            if self.cancel.is_cancelled() {
                return Ok(BuildOutcome::Cancelled);
            }
            let scene = scenes.get(&out.node);
            let inputs = OutputInputs {
                points: points
                    .get(&out.node)
                    .or(scene.and_then(|s| s.points.as_ref()))
                    .map(|p| p.as_ref()),
                points_label: scene.and_then(|s| s.points_label.as_deref()),
                curves: scene.map_or(&[], |s| s.curves.as_slice()),
                tempestarium: weather.get(&out.node),
            };
            files.extend(export_output_with(&src, out, &inputs)?);
        }
        self.report.files = files;
        Ok(BuildOutcome::Complete)
    }

    /// Point outputs: one direct request each on the points region.
    fn evaluate_points(&mut self) -> Result<BTreeMap<NodeId, Arc<PointSet>>, BuildError> {
        let mut map = BTreeMap::new();
        for out in self.plan.outputs.iter().filter(|o| o.is_points()) {
            let target = PortRef::new(out.node, "points");
            if let Data::Points(p) = self.evaluate_once(out.node, &target)? {
                map.insert(out.node, p);
            }
        }
        Ok(map)
    }

    /// The points and curves wired into USD scene outputs (HL25): one direct request each on
    /// the points region.
    fn evaluate_usd_sources(&mut self) -> Result<BTreeMap<NodeId, UsdSources>, BuildError> {
        let mut map = BTreeMap::new();
        for out in &self.plan.outputs {
            let targets = usd_scene_sources(self.graph, out);
            if targets.is_empty() {
                continue;
            }
            let mut sources = UsdSources::default();
            for target in targets {
                let data = self.evaluate_once(out.node, &target)?;
                sources.add(
                    self.graph,
                    self.exec.engine().registry(),
                    out,
                    &target,
                    data,
                );
            }
            map.insert(out.node, sources);
        }
        Ok(map)
    }

    /// The heights of Tempestarium outputs (X1): one direct request each on the whole world at
    /// twice the image size, with the CPU kernels only (plan 5.1).
    fn evaluate_tempestarium_heights(&mut self) -> Result<BTreeMap<NodeId, Data>, BuildError> {
        let mut map = BTreeMap::new();
        let opts = tempestarium::cpu_only(&self.plan.opts);
        let region = tempestarium::eval_region(&opts.world);
        for out in self
            .plan
            .outputs
            .iter()
            .filter(|o| tempestarium::is_tempestarium(o))
        {
            self.report.requests += 1;
            let target = PortRef::new(out.node, "height");
            let r = tiled::evaluate(
                self.exec,
                self.graph,
                &target,
                region,
                &opts,
                &self.after_context(),
                self.cancel,
            );
            let data = r.result.map_err(|error| BuildError::Eval {
                output: out.node,
                error,
            })?;
            map.insert(out.node, data);
        }
        Ok(map)
    }

    /// The Tempestarium image and settings of every evaluated height, made in the evaluation
    /// `pool`; their warnings become Build notices.
    fn tempestarium_exports(
        &mut self,
        heights: &BTreeMap<NodeId, Data>,
        pool: &EvalPool,
    ) -> Result<BTreeMap<NodeId, TempestariumExport>, BuildError> {
        let mut map = BTreeMap::new();
        for out in &self.plan.outputs {
            let Some(height) = heights.get(&out.node) else {
                continue;
            };
            let sources = InputSources {
                graph: self.graph.doc(),
                registry: self.exec.engine().registry(),
                world: &self.plan.opts.world,
                target: out.node,
            };
            let result = pool.install(|| tempestarium::output_export(out, height, &sources))?;
            for n in tempestarium::notices(out, &result) {
                self.notice(n);
            }
            map.insert(out.node, result);
        }
        Ok(map)
    }

    /// One direct request for `target` on the points region (for Output node `output`).
    fn evaluate_once(&mut self, output: NodeId, target: &PortRef) -> Result<Data, BuildError> {
        self.report.requests += 1;
        let r = tiled::evaluate(
            self.exec,
            self.graph,
            target,
            self.plan.points_region,
            &self.plan.opts,
            &self.after_context(),
            self.cancel,
        );
        r.result.map_err(|error| BuildError::Eval { output, error })
    }

    /// The options of a request of the export phase: it reads the results of the context pass.
    fn after_context(&self) -> TiledOpts {
        TiledOpts {
            context: self.context.clone(),
            ..TiledOpts::default()
        }
    }

    /// `manifest.json` of the output folder: files with blake3 and the build facts.
    fn write_manifest(&mut self, complete: bool) -> Result<(), BuildError> {
        let dir = &self.opts.out_dir;
        let mut m = ExportManifest::default();
        for f in &self.report.files {
            let entry = m.add_file(dir, &f.rel, &f.format)?;
            entry.meta.extend(f.meta.iter().cloned());
        }
        m.complete = complete;
        m.info.insert("build".into(), self.build_info());
        m.info.insert("gpu".into(), self.gpu_info());
        self.report.manifest = Some(m.write(dir)?);
        Ok(())
    }

    fn build_info(&self) -> serde_json::Value {
        let p = &self.plan;
        json!({
            "key": p.key,
            "profile": p.profile.name,
            "res": p.profile.res,
            "tile": p.tile_px,
            "context_res": p.profile.context_res,
            "region": {
                "origin_px": p.region.world_px(),
                "w": p.region.w,
                "h": p.region.h,
                "px_m": p.region.px,
            },
            "seed": p.opts.world.seed,
            "tiles": p.tiles.len(),
            "direct": p.direct,
        })
    }

    fn gpu_info(&self) -> serde_json::Value {
        let backends: BTreeMap<String, &String> = self
            .backends
            .iter()
            .map(|(id, b)| (id.0.to_string(), b))
            .collect();
        json!({
            "policy": format!("{:?}", self.plan.policy),
            "devices": self.devices,
            "backends": backends,
            "retries": 0,
            "fallbacks": self.report.fallbacks,
        })
    }
}

/// What the sweep does after a request.
enum Step {
    Next,
    Restart,
    End(BuildOutcome),
}

/// A request gives each tile to its [`TileWriter`] when it is ready.
struct HandOver {
    /// A later layer of the block reads the same tiles ([`TiledOpts::read_again`]).
    read_again: bool,
}

/// The tiles that a [`TileWriter`] has written, with their hashes.
#[derive(Default)]
struct Written {
    /// By the place in [`TileWriter::layers`] and the index in the plan.
    tiles: BTreeMap<(usize, usize), String>,
    /// The first problem. Nothing is written after it.
    error: Option<BuildError>,
}

/// Writes the tiles of one request to the store, each one when it is ready.
struct TileWriter {
    store: TileStore,
    journal: Arc<Mutex<Journal>>,
    /// The layers of the request, each with the output that gives it.
    layers: Vec<(String, String)>,
    /// The tiles to write, by their index in the plan.
    tiles: BTreeMap<usize, BuildTile>,
    /// A tile counts at once. With a GPU it counts at the end of the request: a request whose
    /// kernel fails makes its tiles again.
    at_once: bool,
    sink: Option<EventSink>,
    /// Finished tiles before this request, and all tiles of the build.
    done: u64,
    total: u64,
    written: Mutex<Written>,
}

impl TileWriter {
    /// A finished tile of a tiled request.
    fn take(&self, t: &TileReady) {
        let tile = (self.tiles.iter()).find(|(_, b)| b.region == t.tile.region);
        let (Some((i, _)), Data::Field(f)) = (tile, &t.data) else {
            return;
        };
        for (l, (_, port)) in self.layers.iter().enumerate() {
            if *port == t.port {
                self.put((l, *i), Field::clone(f));
            }
        }
    }

    /// All tiles of a request for one layer, from one field that covers them.
    fn take_all(&self, f: &Field) {
        for (i, t) in &self.tiles {
            match f.crop(&t.region) {
                Ok(tile) => self.put((0, *i), tile),
                Err(e) => {
                    let msg = format!("tile {i} of {}: {e}", self.layers[0].0);
                    let error = &mut lock_unpoisoned(&self.written).error;
                    error.get_or_insert(BuildError::Internal(msg));
                }
            }
        }
    }

    fn put(&self, at: (usize, usize), tile: Field) {
        let mut written = lock_unpoisoned(&self.written);
        if written.error.is_some() {
            return;
        }
        let hash = tile_hash(&tile);
        let t = &self.tiles[&at.1];
        let key = self.store.key(&self.layers[at.0].0, 0, t.tx, t.ty);
        let stored = key.and_then(|k| self.store.write_tile(k, tile));
        let mut result = stored.map_err(BuildError::from);
        if self.at_once && result.is_ok() {
            result = self.commit(at, &hash, written.tiles.len() as u64 + 1);
        }
        match result {
            Ok(()) => {
                written.tiles.insert(at, hash);
            }
            Err(e) => written.error = Some(e),
        }
    }

    /// A tile is finished: the journal and the listener get it. It is number `n` of the request.
    fn commit(&self, (l, i): (usize, usize), hash: &str, n: u64) -> Result<(), BuildError> {
        let (t, layer) = (&self.tiles[&i], &self.layers[l].0);
        let record = Record::Tile {
            layer: layer.clone(),
            tx: t.tx,
            ty: t.ty,
            blake3: hash.to_string(),
        };
        (lock_unpoisoned(&self.journal).append(&record)).map_err(journal_error)?;
        if let Some(sink) = &self.sink {
            sink(&BuildEvent::Tile {
                layer: layer.clone(),
                tx: t.tx,
                ty: t.ty,
                state: TileState::Done,
                done: self.done + n,
                total: self.total,
            });
        }
        Ok(())
    }

    fn commit_all(&self, tiles: &BTreeMap<(usize, usize), String>) -> Result<(), BuildError> {
        for ((at, hash), n) in tiles.iter().zip(1..) {
            self.commit(*at, hash, n)?;
        }
        Ok(())
    }
}

/// The answer of one request of the sweep.
enum Answer {
    /// The writer has its tiles.
    Made,
    Cancelled,
    Failed(EvalError),
    /// Finished on the CPU after a GPU kernel of these node types failed.
    GpuFailed(BTreeSet<String>),
}

/// True when two backend tags name the same kernel version (they may differ by device).
fn same_kernel(a: &str, b: &str) -> bool {
    let kv = |s: &str| s.rsplit_once('/').map(|(head, _)| head.to_string());
    a.starts_with("gpu/") && kv(a) == kv(b)
}

/// How long [`remove_scratch`] tries again while another program still uses the folder.
const REMOVE_WAIT: Duration = Duration::from_secs(5);

/// Remove a scratch folder (only the folder the driver owns).
///
/// The folder can get a new file while it is removed: from the last writes of a build that was
/// just stopped, or from a file system that keeps a deleted file until its last reader closes it.
/// So "not empty" and "busy" are tried again for [`REMOVE_WAIT`].
fn remove_scratch(dir: &Path) -> Result<(), BuildError> {
    use std::io::ErrorKind::{DirectoryNotEmpty, NotFound, ResourceBusy};
    let start = Instant::now();
    loop {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == NotFound && !dir.exists() => return Ok(()),
            Err(e)
                if matches!(e.kind(), DirectoryNotEmpty | ResourceBusy | NotFound)
                    && start.elapsed() < REMOVE_WAIT =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(IoError::os(dir, &e).into()),
        }
    }
}

/// The scratch store: opened on resume when it matches the plan, else created.
fn open_store(plan: &BuildPlan, scratch: &Path, resume: bool) -> Result<TileStore, BuildError> {
    let dir = scratch.join(STORE_DIR);
    let opts = StoreOptions {
        ram_cap: plan.estimate.tile_cache_bytes,
        ..StoreOptions::default()
    };
    let manifest = store_manifest(plan);
    if resume && dir.join("manifest.json").exists() {
        let store = TileStore::open(&dir, opts)?;
        if store.manifest() == &manifest {
            return Ok(store);
        }
        return Err(BuildError::KeyChanged);
    }
    remove_scratch(&dir)?;
    Ok(TileStore::create(&dir, manifest, opts)?)
}

/// The one layer of the store of a build without raster outputs ([`store_manifest`]).
const NO_RASTER_LAYER: &str = "none";

/// The store layout of a plan: one lossless layer per output layer. A store needs a layer, so a
/// build that writes only points gets one that holds no tile.
pub fn store_manifest(plan: &BuildPlan) -> StoreManifest {
    let mut layers: Vec<LayerSpec> = plan
        .layers()
        .map(|(_, l)| {
            LayerSpec::new(&l.layer, l.kind, SCRATCH_CODEC).with_channels(l.kind.channels())
        })
        .collect();
    if layers.is_empty() {
        layers.push(LayerSpec::new(
            NO_RASTER_LAYER,
            FieldKind::Mask,
            SCRATCH_CODEC,
        ));
    }
    StoreManifest::new(plan.region, plan.tile_px, layers)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use crate::build::plan::{BuildInput, KeyMarks, build_key, smaller_builds};
    use crate::build::profile::BuildProfile;
    use crate::ctx::EvalCtx;
    use crate::ctx::PrepareCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::eval::backend::MockExecutor;
    use crate::eval::engine::Engine;
    use crate::eval::request::ResourceTable;
    use crate::gpu::cost::StaticCost;
    use crate::gpu::registry::GpuRegistry;
    use crate::gpu::types::{
        AdapterKind, ComputePolicy, GpuBind, GpuCaps, GpuCtx, GpuError, GpuExecutor, GpuJob,
        GpuKernel, GpuKernelSpec, GpuOutput, GpuSetup, GpuStatus, GpuTol, SelfTest, TolScale,
    };
    use crate::graph::{Edge, GraphDoc, NodeDoc};
    use crate::node::{GlobalState, Node, SimState, halo_px};
    use crate::params::{ParamKind, ParamSpec, ParamValue, Params};
    use crate::registry::Registry;
    use crate::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
    use crate::world::WorldInfo;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    const GB: u64 = 1 << 30;

    // ---- stub nodes ----

    static P_V: &[ParamSpec] = &[ParamSpec::float("v", "Value", -1e6, 1e6, 0.0)];
    static KONST: NodeSpec = NodeSpec {
        params: P_V,
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.konst", "Const", "t")
    };
    /// Pointwise source on world pixel indices.
    struct Konst;
    impl Node for Konst {
        fn spec(&self) -> &'static NodeSpec {
            &KONST
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            ctx.cancelled()?;
            let v = ctx.p().float32("v")?;
            let [ox, oy] = ctx.world_px();
            let f = Field::from_fn(FieldKind::Height, ctx.region(), |x, y, _| {
                let (gx, gy) = (ox + x as i64, oy + y as i64);
                v + 0.25 * gx as f32 + 0.125 * gy as f32 + ((gx * 7 + gy * 3) % 11) as f32
            });
            ctx.set("height", f);
            Ok(())
        }
    }

    static SIM: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("mask", "Mask", PortKind::Mask),
        ],
        locality: Locality::Global {
            base_res: 64,
            default_res: 256,
            max_res: 8192,
        },
        ..NodeSpec::new("t.sim", "Sim", "t")
    };
    struct Nothing;
    impl SimState for Nothing {
        fn bytes(&self) -> u64 {
            0
        }
    }
    /// Global with a mask, like an erosion: a level of its own above the simulation resolution.
    struct Sim;
    impl Node for Sim {
        fn spec(&self) -> &'static NodeSpec {
            &SIM
        }
        fn prepare(&self, _ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
            Ok(GlobalState::new(Nothing))
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            ctx.set("height", Field::new(FieldKind::Height, r));
            ctx.set("mask", Field::new(FieldKind::Mask, r));
            Ok(())
        }
    }

    static WEATHER: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("climate.climate", "Climate", "t")
    };
    /// Stands for the climate node, by its type id only.
    struct Weather;
    impl Node for Weather {
        fn spec(&self) -> &'static NodeSpec {
            &WEATHER
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            ctx.set("height", Field::new(FieldKind::Height, r));
            Ok(())
        }
    }

    static WATER: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("erosion.hydraulic_erosion", "Hydraulic Erosion", "t")
    };
    /// Stands for the Hydraulic Erosion node, by its type id only.
    struct Water;
    impl Node for Water {
        fn spec(&self) -> &'static NodeSpec {
            &WATER
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            ctx.set("height", Field::new(FieldKind::Height, r));
            Ok(())
        }
    }

    static FILE: NodeSpec = NodeSpec {
        params: &[ParamSpec::new(
            "filter",
            "Filter",
            ParamKind::Enum {
                options: &[("bilinear", "Bilinear"), ("bicubic", "Bicubic")],
                default: "bicubic",
            },
        )],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("import.import", "Import", "t")
    };
    /// Stands for the Import node, by its type id and its Filter only.
    struct FromFile;
    impl Node for FromFile {
        fn spec(&self) -> &'static NodeSpec {
            &FILE
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            ctx.set("height", Field::new(FieldKind::Height, r));
            Ok(())
        }
    }

    static P_R: &[ParamSpec] = &[ParamSpec::float("r", "Radius", 0.0, 1e6, 8.0)];
    static BLUR: NodeSpec = NodeSpec {
        params: P_R,
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        locality: Locality::Halo,
        ..NodeSpec::new("t.blur", "Blur", "t")
    };
    /// Halo: horizontal box mean of radius `r` metres.
    struct Blur;
    impl Node for Blur {
        fn spec(&self) -> &'static NodeSpec {
            &BLUR
        }
        fn halo_m(&self, p: &Params, _px: f64, _input: &str) -> f64 {
            p.float("r").unwrap_or(0.0)
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            ctx.cancelled()?;
            let a = ctx.field("a").ok_or(NodeError::MissingInput("a".into()))?;
            let r = ctx.region();
            let rad = halo_px(ctx.p().float("r")?, r.px) as i64;
            let [ax, ay] = a
                .region
                .offset_of(&r)
                .ok_or(NodeError::Contract("cover".into()))?;
            let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
                let s: f32 = (-rad..=rad)
                    .map(|d| a.get_clamped(i64::from(ax + x) + d, i64::from(ay + y), 0))
                    .sum();
                s / (2 * rad + 1) as f32
            });
            ctx.set("height", f);
            Ok(())
        }
    }

    static PTS: NodeSpec = NodeSpec {
        outputs: &[OutputSpec::new("points", "Points", PortKind::Points)],
        ..NodeSpec::new("t.pts", "Points", "t")
    };
    /// One point per 16 world pixels of the region.
    struct Pts;
    impl Node for Pts {
        fn spec(&self) -> &'static NodeSpec {
            &PTS
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            let mut p = PointSet::default();
            for y in (0..r.h).step_by(16) {
                for x in (0..r.w).step_by(16) {
                    let c = r.pixel_center(i64::from(x), i64::from(y));
                    p.pos.push([c.x, c.y]);
                    p.z.push(1.0);
                    p.scale.push(1.0);
                    p.yaw.push(0.0);
                    p.class.push(1);
                    p.color.push([1, 2, 3, 255]);
                }
            }
            ctx.set("points", Arc::new(p));
            Ok(())
        }
    }

    const PORT_OPTS: &[(&str, &str)] = &[
        ("height", "Height"),
        ("mask", "Mask"),
        ("color", "Color"),
        ("points", "Points"),
    ];
    const FORMAT_OPTS: &[(&str, &str)] = &[
        ("png", "PNG"),
        ("webp", "WebP"),
        ("tiff", "TIFF"),
        ("exr", "OpenEXR"),
        ("raw", "RAW"),
        ("obj", "OBJ mesh"),
        ("ply_mesh", "PLY mesh"),
        ("csv", "CSV points"),
        ("ply_points", "PLY points"),
    ];
    const DEPTH_OPTS: &[(&str, &str)] = &[("u8", "8"), ("u16", "16"), ("f16", "h"), ("f32", "f")];
    const LAYOUT_OPTS: &[(&str, &str)] = &[("single", "S"), ("tiles", "T")];
    const NORM_OPTS: &[(&str, &str)] = &[("world", "W"), ("measured", "M")];
    static OUT_PARAMS: &[ParamSpec] = &[
        ParamSpec::new(
            "port",
            "Write",
            ParamKind::Enum {
                options: PORT_OPTS,
                default: "height",
            },
        ),
        ParamSpec::new("name", "Name", ParamKind::Text),
        ParamSpec::new(
            "format",
            "Format",
            ParamKind::Enum {
                options: FORMAT_OPTS,
                default: "png",
            },
        ),
        ParamSpec::new(
            "depth",
            "Depth",
            ParamKind::Enum {
                options: DEPTH_OPTS,
                default: "u16",
            },
        ),
        ParamSpec::new(
            "layout",
            "Layout",
            ParamKind::Enum {
                options: LAYOUT_OPTS,
                default: "single",
            },
        ),
        ParamSpec::new(
            "tile_size",
            "Tile",
            ParamKind::Int {
                min: 16,
                max: 16384,
                default: 1024,
            },
        ),
        ParamSpec::new("shared_edge", "Shared", ParamKind::Bool { default: false }),
        ParamSpec::new("y_up", "Up", ParamKind::Bool { default: false }),
        ParamSpec::new("naming", "Naming", ParamKind::Text),
        ParamSpec::new(
            "normalization",
            "Norm",
            ParamKind::Enum {
                options: NORM_OPTS,
                default: "world",
            },
        ),
        ParamSpec::new("skirt", "Skirt", ParamKind::Bool { default: false }),
    ];
    static OUT: NodeSpec = NodeSpec {
        tags: &["output"],
        params: OUT_PARAMS,
        inputs: &[
            InputSpec::new("height", "Height", PortKind::Height).optional(),
            InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
            InputSpec::new("points", "Points", PortKind::Points).optional(),
        ],
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("mask", "Mask", PortKind::Mask),
            OutputSpec::new("points", "Points", PortKind::Points),
        ],
        ..NodeSpec::new("t.output", "Output", "t")
    };
    /// A stand-in of `basic.output` with the same parameter ids: passes its inputs through.
    struct Out;
    impl Node for Out {
        fn spec(&self) -> &'static NodeSpec {
            &OUT
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            let r = ctx.region();
            for (id, kind) in [("height", FieldKind::Height), ("mask", FieldKind::Mask)] {
                if ctx.wants(id) {
                    let f = match ctx.field(id) {
                        Some(f) => {
                            let c = f.crop(&r)?;
                            Field::from_fn(kind, r, |x, y, _| c.get(x, y, 0).unwrap_or(0.0))
                        }
                        None => Field::new(kind, r),
                    };
                    ctx.set(id, f);
                }
            }
            if ctx.wants("points") {
                let p = ctx.points("points").cloned().unwrap_or_default();
                ctx.set("points", Arc::new(p));
            }
            Ok(())
        }
    }

    // ---- GPU stubs ----

    static KOUT: &[GpuOutput] = &[GpuOutput {
        id: "height",
        scale: TolScale::HeightRange,
        tol: GpuTol::SMOOTH,
    }];
    static KSPEC: GpuKernelSpec = GpuKernelSpec {
        outputs: KOUT,
        min_px: 4,
        ..GpuKernelSpec::new("t.konst", 1, 1)
    };
    /// Writes v + 1000 everywhere, so a test sees which backend made a tile.
    struct KonstKernel;
    impl GpuKernel for KonstKernel {
        fn spec(&self) -> &'static GpuKernelSpec {
            &KSPEC
        }
        fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError> {
            let v = ctx
                .p()
                .float32("v")
                .map_err(|e| GpuError::Validation(e.to_string()))?;
            let r = ctx.region();
            let p = gx.program("t.konst", &["// mock"], "main")?;
            let out = gx.alloc(r.w, r.h, 1)?;
            gx.dispatch_rows(p, &[GpuBind::read_write(out)], &[], [r.w, r.h])?;
            ctx.set("height", Field::filled(FieldKind::Height, r, v + 1000.0));
            Ok(())
        }
    }
    static KERNEL: KonstKernel = KonstKernel;

    /// A mock adapter whose run number `at` fails (0 = never).
    struct FailAt {
        inner: MockExecutor,
        at: u64,
        runs: AtomicU64,
    }
    impl GpuExecutor for FailAt {
        fn caps(&self) -> &GpuCaps {
            self.inner.caps()
        }
        fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest {
            self.inner.selftest(type_id, kernel_version)
        }
        fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError> {
            let n = self.runs.fetch_add(1, Ordering::SeqCst) + 1;
            if n == self.at {
                return Err(GpuError::OutOfMemory);
            }
            self.inner.run(reserve_bytes, job)
        }
        fn shrink(&self, bytes: u64) {
            self.inner.shrink(bytes)
        }
        fn status(&self) -> GpuStatus {
            self.inner.status()
        }
    }

    fn gpu(adapter: &str, fail_at: u64) -> GpuSetup {
        let exec = FailAt {
            inner: MockExecutor::new(GpuCaps::portable(adapter, AdapterKind::Discrete)),
            at: fail_at,
            runs: AtomicU64::new(0),
        };
        let mut kreg = GpuRegistry::with_specs([&KONST]);
        kreg.attach(&KERNEL);
        GpuSetup::new(
            Arc::new(exec),
            Arc::new(kreg),
            ComputePolicy::GpuPreferred,
            Arc::new(StaticCost),
        )
        .with_strict(false)
    }

    // ---- rig ----

    static SLOW: NodeSpec = NodeSpec {
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("t.slow", "Slow", "t")
    };
    /// Works for 0.8 s.
    struct Slow;
    impl Node for Slow {
        fn spec(&self) -> &'static NodeSpec {
            &SLOW
        }
        fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
            for _ in 0..80 {
                ctx.cancelled()?;
                std::thread::sleep(Duration::from_millis(10));
            }
            ctx.set(
                "height",
                Field::filled(FieldKind::Height, ctx.region(), 7.0),
            );
            Ok(())
        }
    }

    fn executor() -> ParallelExecutor {
        let mut reg = Registry::new();
        reg.add(Slow);
        reg.add(Konst);
        reg.add(Blur);
        reg.add(Pts);
        reg.add(Out);
        reg.add(Sim);
        reg.add(Weather);
        reg.add(Water);
        reg.add(FromFile);
        assert!(reg.problems().is_empty(), "{:?}", reg.problems());
        ParallelExecutor::new(Arc::new(Engine::new(Arc::new(reg), Budget::new(GB))))
    }

    fn wire(g: &mut GraphDoc, a: NodeId, ap: &str, b: NodeId, bp: &str) {
        g.connect(Edge {
            from: PortRef::new(a, ap),
            to: PortRef::new(b, bp),
            slot: 0,
        })
        .unwrap();
    }

    fn output(g: &mut GraphDoc, name: &str, params: &[(&str, &str)]) -> NodeId {
        let mut n = NodeDoc::new("t.output");
        n.params.set("name", ParamValue::Text(name.into()));
        for (k, v) in params {
            n.params.set(*k, ParamValue::Enum((*v).into()));
        }
        g.add_node(n)
    }

    /// Konst -> Blur -> Output (png); Konst -> Output (raw, f32).
    fn graph() -> GraphDoc {
        let mut g = GraphDoc::new();
        let mut k = NodeDoc::new("t.konst");
        k.params.set("v", ParamValue::Float(3.0));
        let k = g.add_node(k);
        let mut b = NodeDoc::new("t.blur");
        b.params.set("r", ParamValue::Float(48.0));
        let b = g.add_node(b);
        wire(&mut g, k, "height", b, "a");
        let o1 = output(&mut g, "blurred", &[]);
        wire(&mut g, b, "height", o1, "height");
        let o2 = output(&mut g, "plain", &[("format", "raw"), ("depth", "f32")]);
        wire(&mut g, k, "height", o2, "height");
        g
    }

    fn plan_for(
        ex: &ParallelExecutor,
        g: &GraphSnapshot,
        profile: &BuildProfile,
        threads: u32,
        compute: Option<GpuSetup>,
    ) -> BuildPlan {
        BuildPlan::new(&BuildInput {
            engine: ex.engine(),
            graph: g,
            world: WorldInfo::default(),
            resources: Arc::new(ResourceTable::new()),
            profile,
            threads,
            compute,
            budget: GB,
            variant: 0,
        })
        .unwrap()
    }

    fn profile(res: u32, tile: u32) -> BuildProfile {
        BuildProfile {
            tile,
            ..BuildProfile::new("test", res, 256)
        }
    }

    /// A stopped build can still write for a moment while the next build clears its folder.
    #[test]
    #[allow(clippy::disallowed_methods)] // the other program of the test
    fn a_scratch_folder_that_still_gets_files_is_removed() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("scratch");
        std::fs::create_dir_all(dir.join("t")).unwrap();
        let writer = std::thread::spawn({
            let dir = dir.clone();
            move || {
                let end = Instant::now() + Duration::from_millis(300);
                let mut n = 0;
                while Instant::now() < end {
                    n += 1;
                    let _ = std::fs::write(dir.join("t").join(format!("{n}")), b"x");
                    let _ = std::fs::write(dir.join(format!("{n}")), b"x");
                }
            }
        });
        remove_scratch(&dir).unwrap();
        writer.join().unwrap();
        assert!(!dir.exists());
    }

    fn build_opts(dir: &Path) -> BuildOptions {
        BuildOptions {
            out_dir: dir.to_path_buf(),
            ..BuildOptions::default()
        }
    }

    fn manifest_files(dir: &Path) -> Vec<(String, String)> {
        ExportManifest::read(dir)
            .unwrap()
            .files
            .into_iter()
            .map(|f| (f.path, f.blake3))
            .collect()
    }

    fn raw_values(dir: &Path) -> Vec<f32> {
        crate::io::raw::read_raw(&dir.join("plain.r32"))
            .unwrap()
            .values()
    }

    // ---- tests ----

    #[test]
    fn the_engine_leaves_the_share_of_the_tile_store() {
        let mib = |n: u64| n << 20;
        let e = Estimate {
            budget: mib(8000),
            tile_cache_bytes: mib(1000),
            scratch_bytes: mib(4000),
            engine_bytes: mib(1200),
            copy_bytes: mib(500),
            ..Estimate::default()
        };
        assert_eq!(engine_limit(&e), mib(5732));
        // a small build fills only a part of the store
        let small = Estimate {
            scratch_bytes: mib(100),
            copy_bytes: 0,
            ..e.clone()
        };
        assert_eq!(engine_limit(&small), mib(7132));
        // what the build must have always fits, but never more than the budget
        let wide = Estimate {
            engine_bytes: mib(7500),
            ..e.clone()
        };
        assert_eq!(engine_limit(&wide), mib(7500));
        let too_wide = Estimate {
            engine_bytes: mib(9300),
            ..e
        };
        assert_eq!(engine_limit(&too_wide), mib(8000));

        let b = Budget::new(1000);
        {
            let _l = EngineLimit::set(&b, 700, 0);
            assert_eq!(b.limit(), 700);
        }
        assert_eq!(b.limit(), 1000);
        {
            let _l = EngineLimit::set(&b, 2000, 900);
            assert_eq!(b.limit(), 1000, "not raised");
        }
        {
            let _l = EngineLimit::set(&b, 700, 1500);
            assert_eq!(b.limit(), 1500, "what the build must have");
        }
        assert_eq!(b.limit(), 1000);

        // a low cap at the start of a build is not the limit after it
        let b = Budget::new(1000);
        b.set_cap(100);
        {
            let _l = EngineLimit::set(&b, 700, 0);
            assert_eq!((b.limit(), b.set_limit_value()), (100, 700));
        }
        b.set_cap(u64::MAX);
        assert_eq!(b.limit(), 1000);
    }

    /// Konst -> `n` times Blur -> Output.
    fn blurs(n: usize) -> GraphSnapshot {
        let mut g = GraphDoc::new();
        let mut from = g.add_node(NodeDoc::new("t.konst"));
        for _ in 0..n {
            let mut b = NodeDoc::new("t.blur");
            b.params.set("r", ParamValue::Float(8.0));
            let b = g.add_node(b);
            wire(&mut g, from, "height", b, "a");
            from = b;
        }
        let out = output(&mut g, "blurred", &[]);
        wire(&mut g, from, "height", out, "height");
        GraphSnapshot::new(g, 1)
    }

    /// A result goes after its last reader, so a longer chain does not need more memory. The
    /// plan of 1.2.7 counted all nodes at once.
    #[test]
    fn the_needed_memory_is_not_the_sum_of_all_nodes() {
        let ex = executor();
        let least = |n: usize| {
            let e = plan_for(&ex, &blurs(n), &profile(256, 256), 2, None).estimate;
            assert!(e.largest_job_bytes > 0 && e.largest_job_bytes <= e.least_bytes);
            assert!(!e.largest_node.is_empty());
            e.least_bytes as f64
        };
        let (short, long) = (least(3), least(12));
        // the padding of the first nodes grows a little with the length
        assert!(long < 2.0 * short, "{short} {long}");
    }

    #[test]
    fn the_largest_sizes_that_fit_are_offered() {
        let ex = executor();
        let g = blurs(2);
        let profile = profile(4096, 512);
        let input = BuildInput {
            engine: ex.engine(),
            graph: &g,
            world: WorldInfo::default(),
            resources: Arc::new(ResourceTable::new()),
            profile: &profile,
            threads: 2,
            compute: None,
            budget: GB,
            variant: 0,
        };
        let at = |res: u32| {
            let smaller = BuildProfile {
                res,
                ..profile.clone()
            };
            let input = BuildInput {
                profile: &smaller,
                ..input.clone()
            };
            BuildPlan::new(&input).unwrap().estimate.needed_bytes()
        };
        let got = smaller_builds(&input, at(1024));
        assert_eq!(got[0].res, 1024, "{got:?}");
        assert_eq!(got[0].context_res, profile.context_res);
        assert!(got.iter().all(|s| s.least_bytes <= at(1024)));
        assert!(smaller_builds(&input, 1).is_empty());
    }

    /// A computer of 16 GiB with `free` GiB after the first `reads` looks, and 8 GiB before.
    fn computer(reads: usize, free: u64) -> MemoryReader {
        let n = AtomicUsize::new(0);
        Arc::new(move || {
            let early = n.fetch_add(1, Ordering::SeqCst) < reads;
            let available = if early { 8 * GB } else { free };
            let total = 16 * GB;
            Some((Memory { total, available }, 4 * GB))
        })
    }

    /// The memory budget is below what the build must have: the check of the free memory decides,
    /// and no node fails in the middle for lack of budget.
    #[test]
    fn a_budget_below_the_need_does_not_stop_a_build() {
        let ex = ParallelExecutor::new(Arc::new(Engine::new(
            executor().engine().registry().clone(),
            Budget::new(1 << 20),
        )));
        let g = blurs(2);
        let plan = plan_for(&ex, &g, &profile(512, 512), 2, None);
        assert!(plan.estimate.least_bytes > 1 << 20);
        let tmp = tempfile::tempdir().unwrap();
        let opts = build_opts(tmp.path());
        let report = run_build(&ex, &g, &plan, &opts, &CancelToken::new()).unwrap();
        assert_eq!(report.outcome, BuildOutcome::Complete);
        assert_eq!(ex.engine().budget().set_limit_value(), 1 << 20);
    }

    #[test]
    fn a_build_without_enough_memory_does_not_start() {
        let ex = executor();
        let g = GraphSnapshot::new(graph(), 1);
        let plan = plan_for(&ex, &g, &profile(128, 32), 2, None);
        assert!(plan.estimate.least_bytes > 0);
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("out");
        let mut opts = BuildOptions {
            force: false,
            memory: Some(computer(0, GB)),
            ..build_opts(&dir)
        };
        let err = run_build(&ex, &g, &plan, &opts, &CancelToken::new()).unwrap_err();
        assert!(matches!(err, BuildError::Memory { free: 0, .. }), "{err}");
        assert!(!dir.exists(), "nothing was written");
        opts.force = true;
        let report = run_build(&ex, &g, &plan, &opts, &CancelToken::new()).unwrap();
        assert_eq!(report.outcome, BuildOutcome::Complete);
    }

    /// The memory gets low in a build: it stops with the reason, and a resume ends it with the
    /// same files as a build without a stop.
    #[test]
    fn a_build_stops_when_the_memory_gets_low_and_resumes() {
        let ex = executor();
        let mut doc = GraphDoc::new();
        let slow = doc.add_node(NodeDoc::new("t.slow"));
        let out = output(&mut doc, "plain", &[("format", "raw"), ("depth", "f32")]);
        wire(&mut doc, slow, "height", out, "height");
        let g = GraphSnapshot::new(doc, 1);
        let plan = plan_for(&ex, &g, &profile(128, 32), 2, None);
        let tmp = tempfile::tempdir().unwrap();
        let work = Arc::new(Mutex::new(Vec::new()));
        let seen = work.clone();
        let states = Arc::new(Mutex::new(Vec::new()));
        let parts = states.clone();
        let low = BuildOptions {
            memory: Some(computer(8, 1 << 20)),
            on_event: Some(Arc::new(move |e: &BuildEvent| match e {
                BuildEvent::Work { node, nodes, .. } => {
                    seen.lock().unwrap().push((node.clone(), *nodes));
                }
                BuildEvent::Nodes(n) => parts.lock().unwrap().push(n.clone()),
                _ => {}
            })),
            ..build_opts(&tmp.path().join("a"))
        };
        let report = run_build(&ex, &g, &plan, &low, &CancelToken::new()).unwrap();
        let BuildOutcome::Stopped(why) = &report.outcome else {
            panic!("{:?}", report.outcome);
        };
        assert!(why.contains("0.0 GiB of free memory"), "{why}");
        let work = work.lock().unwrap();
        assert!(!work.is_empty(), "the node that runs was told");
        let states = states.lock().unwrap();
        let runs = |n: &(NodeId, NodeRun, u8)| n.0 == slow && n.1 == NodeRun::Running;
        assert!(states.iter().flatten().any(runs), "{states:?}");
        assert!(states.windows(2).all(|w| w[0] != w[1]), "only changes");
        assert!(
            work.iter().all(|(node, n)| node == "Slow" && *n > 0),
            "{work:?}"
        );
        let again = BuildOptions {
            resume: true,
            ..build_opts(&tmp.path().join("a"))
        };
        let whole = build_opts(&tmp.path().join("b"));
        for opts in [&again, &whole] {
            let report = run_build(&ex, &g, &plan, opts, &CancelToken::new()).unwrap();
            assert_eq!(report.outcome, BuildOutcome::Complete);
        }
        let values = raw_values(&tmp.path().join("a"));
        assert_eq!(values, raw_values(&tmp.path().join("b")));
        assert!(values.iter().all(|v| *v == 7.0));
    }

    /// A cancel when the files are written is a cancel, not a failure, and a resume ends it.
    #[test]
    fn a_cancel_in_the_export_is_resumable() {
        let ex = executor();
        let g = GraphSnapshot::new(graph(), 1);
        let plan = plan_for(&ex, &g, &profile(128, 32), 2, None);
        let tmp = tempfile::tempdir().unwrap();
        let cancel = CancelToken::new();
        let c = cancel.clone();
        let opts = BuildOptions {
            on_event: Some(Arc::new(move |e: &BuildEvent| {
                if matches!(e, BuildEvent::Phase("export")) {
                    c.cancel();
                }
            })),
            ..build_opts(tmp.path())
        };
        let report = run_build(&ex, &g, &plan, &opts, &cancel).unwrap();
        assert_eq!(report.outcome, BuildOutcome::Cancelled);
        assert!(!ExportManifest::read(tmp.path()).unwrap().complete);
        let again = BuildOptions {
            resume: true,
            ..build_opts(tmp.path())
        };
        let report = run_build(&ex, &g, &plan, &again, &CancelToken::new()).unwrap();
        assert_eq!(report.outcome, BuildOutcome::Complete);
        assert_eq!(report.tiles_skipped, report.tiles_total);
    }

    #[test]
    fn a_cpu_build_writes_every_output_and_a_complete_manifest() {
        let ex = executor();
        let g = GraphSnapshot::new(graph(), 1);
        let plan = plan_for(&ex, &g, &profile(128, 32), 2, None);
        assert_eq!((plan.tiles.len(), plan.blocks.len()), (16, 1));
        assert!(plan.nodes.values().all(|n| n.backend == "cpu"));
        let konst = plan
            .nodes
            .values()
            .find(|n| n.type_id == "t.konst")
            .unwrap();
        assert!(konst.materialised, "two consumers");
        assert_eq!(
            konst.padding, 1.0,
            "its tiles are stored, each is made once"
        );
        let tmp = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let opts = BuildOptions {
            on_event: Some(Arc::new(move |e: &BuildEvent| {
                sink.lock().unwrap().push(e.clone())
            })),
            ..build_opts(tmp.path())
        };
        let rep = run_build(&ex, &g, &plan, &opts, &CancelToken::new()).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        assert_eq!((rep.tiles_written, rep.tiles_total), (32, 32));
        let m = ExportManifest::read(tmp.path()).unwrap();
        assert!(m.complete);
        assert_eq!(m.files.len(), 2);
        assert!(m.verify(tmp.path()).is_empty());
        assert!(!scratch_dir(tmp.path()).exists(), "scratch removed");
        let tiles = events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, BuildEvent::Tile { .. }))
            .count();
        assert_eq!(tiles, 32);
        // the f32 raw equals a direct evaluation of the source
        let want = Field::from_fn(FieldKind::Height, plan.region, |x, y, _| {
            let (gx, gy) = (x as i64, y as i64);
            3.0 + 0.25 * gx as f32 + 0.125 * gy as f32 + ((gx * 7 + gy * 3) % 11) as f32
        });
        let raw = raw_values(tmp.path());
        let north_first: Vec<f32> = (0..want.h())
            .rev()
            .flat_map(|y| want.row(y).to_vec())
            .collect();
        assert_eq!(raw, north_first);
    }

    #[test]
    fn tiled_equals_direct_and_threads_do_not_change_the_manifest() {
        let g = GraphSnapshot::new(graph(), 1);
        let mut manifests = Vec::new();
        for (threads, tile) in [(1, 32), (4, 32), (4, 128)] {
            let ex = executor();
            let plan = plan_for(&ex, &g, &profile(128, tile), threads, None);
            assert_eq!(plan.direct, tile == 128);
            let tmp = tempfile::tempdir().unwrap();
            run_build(&ex, &g, &plan, &build_opts(tmp.path()), &CancelToken::new()).unwrap();
            manifests.push((
                std::fs::read(tmp.path().join("manifest.json")).unwrap(),
                plan.backends(),
            ));
        }
        assert_eq!(manifests[0], manifests[1], "threads 1 and 4");
        // the halo node is tile-invariant: tiled and direct give the same files
        let files = |b: &[u8]| -> serde_json::Value {
            serde_json::from_slice::<serde_json::Value>(b).unwrap()["files"].clone()
        };
        assert_eq!(files(&manifests[1].0), files(&manifests[2].0));
    }

    #[test]
    fn cancel_then_resume_equals_an_uninterrupted_build() {
        let g = GraphSnapshot::new(graph(), 1);
        let full = tempfile::tempdir().unwrap();
        let ex = executor();
        let plan = plan_for(&ex, &g, &profile(256, 32), 2, None).with_block_px(64);
        assert_eq!(plan.blocks.len(), 16);
        run_build(
            &ex,
            &g,
            &plan,
            &build_opts(full.path()),
            &CancelToken::new(),
        )
        .unwrap();

        let part = tempfile::tempdir().unwrap();
        let ex = executor();
        let cancel = CancelToken::new();
        let c2 = cancel.clone();
        let opts = BuildOptions {
            on_event: Some(Arc::new(move |e: &BuildEvent| {
                if let BuildEvent::Tile { done, .. } = e
                    && *done >= 70
                {
                    c2.cancel();
                }
            })),
            ..build_opts(part.path())
        };
        let rep = run_build(&ex, &g, &plan, &opts, &cancel).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Cancelled);
        assert!(!ExportManifest::read(part.path()).unwrap().complete);
        let written = rep.tiles_written;
        assert!((64..128).contains(&written), "{written}");

        let ex = executor();
        let resume = BuildOptions {
            resume: true,
            ..build_opts(part.path())
        };
        let rep = run_build(&ex, &g, &plan, &resume, &CancelToken::new()).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        assert_eq!(rep.tiles_skipped, written);
        assert_eq!(rep.tiles_written + rep.tiles_skipped, 128);
        assert_eq!(manifest_files(full.path()), manifest_files(part.path()));
    }

    /// A kill can land between the tile writes of one block (cancel cannot: it is checked
    /// between requests). The resume verifies the journaled tiles of that block and writes
    /// only the others.
    #[test]
    fn a_resume_after_a_kill_inside_a_block_equals_an_uninterrupted_build() {
        let g = GraphSnapshot::new(graph(), 1);
        let full = tempfile::tempdir().unwrap();
        let plan = plan_for(&executor(), &g, &profile(256, 32), 2, None).with_block_px(128);
        let mut keep = BuildOptions {
            keep_scratch: true,
            ..build_opts(full.path())
        };
        run_build(&executor(), &g, &plan, &keep, &CancelToken::new()).unwrap();

        // The journal of a build killed after 5 tiles of the first block: the tiles of the
        // first layer's first block are journaled, the rest is not.
        let part = tempfile::tempdir().unwrap();
        keep.out_dir = part.path().to_path_buf();
        let cancel = CancelToken::new();
        cancel.cancel();
        run_build(&executor(), &g, &plan, &keep, &cancel).unwrap();
        let journal = scratch_dir(part.path()).join(journal::JOURNAL_NAME);
        let full_journal =
            std::fs::read_to_string(scratch_dir(full.path()).join(journal::JOURNAL_NAME)).unwrap();
        let part_journal = std::fs::read_to_string(&journal).unwrap();
        let mut lines: Vec<&str> = part_journal.lines().take(1).collect();
        let tiles: Vec<&str> = full_journal
            .lines()
            .filter(|l| l.contains("\"t\":\"tile\""))
            .take(5)
            .collect();
        lines.extend(tiles.iter().copied());
        std::fs::write(&journal, lines.join("\n") + "\n").unwrap();
        // the journaled tiles must be in the store for the resume to verify them
        let open = |dir: &Path| {
            TileStore::open(&scratch_dir(dir).join(STORE_DIR), StoreOptions::default()).unwrap()
        };
        let (src, dst) = (open(full.path()), open(part.path()));
        for l in &tiles {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            let k = |s: &TileStore| {
                s.key(
                    v["layer"].as_str().unwrap(),
                    0,
                    v["tx"].as_u64().unwrap() as u32,
                    v["ty"].as_u64().unwrap() as u32,
                )
                .unwrap()
            };
            dst.write_tile(k(&dst), (*src.read_tile(k(&src)).unwrap()).clone())
                .unwrap();
        }
        drop(dst);

        let resume = BuildOptions {
            resume: true,
            ..build_opts(part.path())
        };
        let rep = run_build(&executor(), &g, &plan, &resume, &CancelToken::new()).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        assert_eq!(rep.tiles_skipped, 5);
        assert_eq!(rep.tiles_written + rep.tiles_skipped, 128);
        assert_eq!(manifest_files(full.path()), manifest_files(part.path()));
    }

    #[test]
    fn a_resume_of_another_build_is_refused() {
        let g = GraphSnapshot::new(graph(), 1);
        let ex = executor();
        let tmp = tempfile::tempdir().unwrap();
        let plan = plan_for(&ex, &g, &profile(64, 16), 1, None);
        let cancel = CancelToken::new();
        cancel.cancel();
        run_build(&ex, &g, &plan, &build_opts(tmp.path()), &cancel).unwrap();
        let other = plan_for(&ex, &g, &profile(64, 32), 1, None);
        let r = run_build(
            &ex,
            &g,
            &other,
            &BuildOptions {
                resume: true,
                ..build_opts(tmp.path())
            },
            &CancelToken::new(),
        );
        assert!(matches!(r, Err(BuildError::KeyChanged)), "{r:?}");
    }

    /// Version 1.1.2 did not cut an enlarged mask to 0 to 1. A build that it started must not go
    /// on here, but only when the rule changes something: other builds keep their key.
    #[test]
    fn only_a_build_that_enlarges_a_mask_gets_a_new_key() {
        let ex = executor();
        let key_and_marks = |port: &str, own_resolution: Option<u32>| {
            let mut g = GraphDoc::new();
            let k = g.add_node(NodeDoc::new("t.konst"));
            let o = output(&mut g, "land", &[("port", port)]);
            g.nodes.get_mut(&o).unwrap().override_res = own_resolution;
            wire(&mut g, k, "height", o, port);
            let g = GraphSnapshot::new(g, 1);
            let profile = profile(512, 256);
            let input = BuildInput {
                engine: ex.engine(),
                graph: &g,
                world: WorldInfo::default(),
                resources: Arc::new(ResourceTable::new()),
                profile: &profile,
                threads: 1,
                compute: None,
                budget: GB,
                variant: 0,
            };
            let plan = BuildPlan::new(&input).unwrap();
            let mut world = WorldInfo::default();
            world.seed = profile.effective_seed(world.seed, 0);
            let key = |enlarges_mask| {
                let marks = KeyMarks {
                    enlarges_mask,
                    ..KeyMarks::default()
                };
                build_key(&input, &world, &plan.region, marks)
            };
            (plan.key.clone(), key(false), key(true))
        };
        for own in [None, Some(512), Some(1024)] {
            let (key, old, new) = key_and_marks("mask", own);
            assert_ne!(old, new);
            assert_eq!(key, old, "{own:?}");
        }
        let (key, _, new) = key_and_marks("mask", Some(128));
        assert_eq!(key, new);
    }

    /// A Global node above its simulation resolution has a refine level, which has the level below
    /// it as its parent. No mask is enlarged there, so the build goes on after an update.
    #[test]
    fn a_refine_level_keeps_the_key_of_the_build() {
        let ex = executor();
        let mut g = GraphDoc::new();
        let k = g.add_node(NodeDoc::new("t.konst"));
        let sim = g.add_node(NodeDoc::new("t.sim"));
        let o = output(&mut g, "land", &[("port", "mask")]);
        wire(&mut g, k, "height", sim, "height");
        wire(&mut g, sim, "mask", o, "mask");
        let key_and_marks = |own: Option<u32>| {
            let mut g = g.clone();
            g.nodes.get_mut(&sim).unwrap().override_res = own;
            let g = GraphSnapshot::new(g, 1);
            let profile = profile(2048, 256);
            let input = BuildInput {
                engine: ex.engine(),
                graph: &g,
                world: WorldInfo::default(),
                resources: Arc::new(ResourceTable::new()),
                profile: &profile,
                threads: 1,
                compute: None,
                budget: GB,
                variant: 0,
            };
            let plan = BuildPlan::new(&input).unwrap();
            let mut world = WorldInfo::default();
            world.seed = profile.effective_seed(world.seed, 0);
            let key = |enlarges_mask| {
                let marks = KeyMarks {
                    enlarges_mask,
                    ..KeyMarks::default()
                };
                build_key(&input, &world, &plan.region, marks)
            };
            let levels = plan.nodes.values().any(|n| !n.refine_levels.is_empty());
            (plan.key.clone(), key(false), key(true), levels)
        };
        let (key, old, _, levels) = key_and_marks(None);
        assert!(levels, "the build has no refine level");
        assert_eq!(key, old);
        // with a resolution of its own, the mask is enlarged
        let (key, _, new, _) = key_and_marks(Some(256));
        assert_eq!(key, new);
    }

    /// Up to version 1.1.3 high mountains got far too much rain. A build with a climate node that
    /// such a version started must not go on here. A climate node that no Output uses does not
    /// count.
    #[test]
    fn only_a_build_that_uses_the_climate_gets_a_new_key() {
        let ex = executor();
        for used in [false, true] {
            let mut g = GraphDoc::new();
            let k = g.add_node(NodeDoc::new("t.konst"));
            let c = g.add_node(NodeDoc::new("climate.climate"));
            let o = output(&mut g, "land", &[]);
            wire(&mut g, k, "height", c, "height");
            wire(&mut g, if used { c } else { k }, "height", o, "height");
            let g = GraphSnapshot::new(g, 1);
            let profile = profile(64, 32);
            let input = BuildInput {
                engine: ex.engine(),
                graph: &g,
                world: WorldInfo::default(),
                resources: Arc::new(ResourceTable::new()),
                profile: &profile,
                threads: 1,
                compute: None,
                budget: GB,
                variant: 0,
            };
            let plan = BuildPlan::new(&input).unwrap();
            let mut world = WorldInfo::default();
            world.seed = profile.effective_seed(world.seed, 0);
            let key = |climate| {
                let marks = KeyMarks {
                    climate,
                    ..KeyMarks::default()
                };
                build_key(&input, &world, &plan.region, marks)
            };
            assert_ne!(key(false), key(true));
            assert_eq!(plan.key, key(used), "used: {used}");
        }
    }

    /// Up to version 1.1.5 the sediment of a lake stood as walls in the water. A build with a
    /// Hydraulic Erosion node that such a version started must not go on here.
    #[test]
    fn only_a_build_that_uses_hydraulic_erosion_gets_a_new_key() {
        let ex = executor();
        for used in [false, true] {
            let mut g = GraphDoc::new();
            let k = g.add_node(NodeDoc::new("t.konst"));
            let c = g.add_node(NodeDoc::new("erosion.hydraulic_erosion"));
            let o = output(&mut g, "land", &[]);
            wire(&mut g, k, "height", c, "height");
            wire(&mut g, if used { c } else { k }, "height", o, "height");
            let g = GraphSnapshot::new(g, 1);
            let profile = profile(64, 32);
            let input = BuildInput {
                engine: ex.engine(),
                graph: &g,
                world: WorldInfo::default(),
                resources: Arc::new(ResourceTable::new()),
                profile: &profile,
                threads: 1,
                compute: None,
                budget: GB,
                variant: 0,
            };
            let plan = BuildPlan::new(&input).unwrap();
            let mut world = WorldInfo::default();
            world.seed = profile.effective_seed(world.seed, 0);
            let key = |lake_deposits| {
                let marks = KeyMarks {
                    lake_deposits,
                    ..KeyMarks::default()
                };
                build_key(&input, &world, &plan.region, marks)
            };
            assert_ne!(key(false), key(true));
            assert_eq!(plan.key, key(used), "used: {used}");
        }
    }

    /// Version 1.1.3 let Bicubic go outside the heights of the image. The other filters stay in
    /// that range, so their builds keep their key.
    #[test]
    fn only_an_import_with_bicubic_gets_a_new_key() {
        let ex = executor();
        for (filter, marked) in [
            (None, true),
            (Some("bicubic"), true),
            (Some("bilinear"), false),
        ] {
            let mut g = GraphDoc::new();
            let mut n = NodeDoc::new("import.import");
            if let Some(f) = filter {
                n.params.set("filter", ParamValue::Enum(f.into()));
            }
            let i = g.add_node(n);
            let o = output(&mut g, "land", &[]);
            wire(&mut g, i, "height", o, "height");
            let g = GraphSnapshot::new(g, 1);
            let profile = profile(64, 32);
            let input = BuildInput {
                engine: ex.engine(),
                graph: &g,
                world: WorldInfo::default(),
                resources: Arc::new(ResourceTable::new()),
                profile: &profile,
                threads: 1,
                compute: None,
                budget: GB,
                variant: 0,
            };
            let plan = BuildPlan::new(&input).unwrap();
            let mut world = WorldInfo::default();
            world.seed = profile.effective_seed(world.seed, 0);
            let key = |bicubic_import| {
                let marks = KeyMarks {
                    bicubic_import,
                    ..KeyMarks::default()
                };
                build_key(&input, &world, &plan.region, marks)
            };
            assert_ne!(key(false), key(true));
            assert_eq!(plan.key, key(marked), "{filter:?}");
        }
    }

    #[test]
    fn preflight_refuses_without_force() {
        let g = GraphSnapshot::new(graph(), 1);
        let ex = executor();
        let mut plan = plan_for(&ex, &g, &profile(64, 16), 1, None);
        plan.estimate.output_bytes = u64::MAX / 4;
        let tmp = tempfile::tempdir().unwrap();
        let r = run_build(&ex, &g, &plan, &build_opts(tmp.path()), &CancelToken::new());
        assert!(matches!(r, Err(BuildError::Preflight { .. })), "{r:?}");
        let forced = BuildOptions {
            force: true,
            ..build_opts(tmp.path())
        };
        assert!(run_build(&ex, &g, &plan, &forced, &CancelToken::new()).is_ok());
    }

    #[test]
    fn mesh_water_mesh_and_points_are_written() {
        let mut g = GraphDoc::new();
        let k = g.add_node(NodeDoc::new("t.konst"));
        let p = g.add_node(NodeDoc::new("t.pts"));
        let mesh = output(&mut g, "land", &[("format", "obj")]);
        wire(&mut g, k, "height", mesh, "height");
        let water = output(&mut g, "water", &[("format", "ply_mesh")]);
        wire(&mut g, k, "height", water, "height");
        let mut b = NodeDoc::new("t.blur");
        b.params.set("r", ParamValue::Float(0.0));
        let b = g.add_node(b);
        wire(&mut g, k, "height", b, "a");
        // the blur output (positive heights) stands in for the water depth
        let mut wn = g.nodes[&water].clone();
        wn.type_id = "t.output".into();
        g.nodes.insert(water, wn);
        g.connect(Edge {
            from: PortRef::new(k, "height"),
            to: PortRef::new(water, "mask"),
            slot: 0,
        })
        .unwrap();
        let pts = output(&mut g, "trees", &[("port", "points"), ("format", "csv")]);
        wire(&mut g, p, "points", pts, "points");
        let g = GraphSnapshot::new(g, 1);
        let ex = executor();
        let plan = plan_for(&ex, &g, &profile(64, 32), 2, None);
        assert_eq!(
            plan.outputs
                .iter()
                .map(|o| o.layers.len())
                .collect::<Vec<_>>(),
            vec![1, 2, 0]
        );
        let tmp = tempfile::tempdir().unwrap();
        let rep = run_build(&ex, &g, &plan, &build_opts(tmp.path()), &CancelToken::new()).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        let names: Vec<String> = rep.files.iter().map(|f| f.rel.clone()).collect();
        assert_eq!(names, ["land.obj", "water.ply", "trees.csv"]);
        let csv = std::fs::read_to_string(tmp.path().join("trees.csv")).unwrap();
        assert_eq!(csv.lines().count(), 1 + 16, "header + 4 x 4 points");
    }

    #[test]
    fn a_build_of_points_only_is_written() {
        let mut g = GraphDoc::new();
        let p = g.add_node(NodeDoc::new("t.pts"));
        let pts = output(&mut g, "trees", &[("port", "points"), ("format", "csv")]);
        wire(&mut g, p, "points", pts, "points");
        let g = GraphSnapshot::new(g, 1);
        let ex = executor();
        let plan = plan_for(&ex, &g, &profile(64, 32), 2, None);
        let tmp = tempfile::tempdir().unwrap();
        for resume in [false, true] {
            let opts = BuildOptions {
                resume,
                keep_scratch: true,
                ..build_opts(tmp.path())
            };
            let rep = run_build(&ex, &g, &plan, &opts, &CancelToken::new()).unwrap();
            assert_eq!(rep.outcome, BuildOutcome::Complete);
            assert_eq!(rep.tiles_total, 0);
            let names: Vec<String> = rep.files.iter().map(|f| f.rel.clone()).collect();
            assert_eq!(names, ["trees.csv"]);
        }
    }

    /// The plan refuses what the export cannot write, so nobody waits for the sweep first.
    #[test]
    fn the_plan_refuses_settings_that_the_export_cannot_write() {
        let refused = |res: u32, naming: &str, set: &[(&str, &str)]| -> Option<String> {
            let mut g = GraphDoc::new();
            let k = g.add_node(NodeDoc::new("t.konst"));
            let o = output(&mut g, "land", set);
            let params = &mut g.nodes.get_mut(&o).unwrap().params;
            params.set("naming", ParamValue::Text(naming.into()));
            params.set("tile_size", ParamValue::Int(64));
            wire(&mut g, k, "height", o, "height");
            let ex = executor();
            BuildPlan::new(&BuildInput {
                engine: ex.engine(),
                graph: &GraphSnapshot::new(g, 1),
                world: WorldInfo::default(),
                resources: Arc::new(ResourceTable::new()),
                profile: &profile(res, 32),
                threads: 1,
                compute: None,
                budget: GB,
                variant: 0,
            })
            .err()
            .map(|e| e.to_string())
        };
        let says = |r: Option<String>, text: &str| {
            assert!(r.as_ref().is_some_and(|e| e.contains(text)), "{r:?}");
        };
        says(
            refused(64, "", &[("depth", "f32")]),
            "PNG is 8-bit or 16-bit",
        );
        says(
            refused(64, "", &[("format", "raw"), ("depth", "u8")]),
            "RAW is 16-bit or 32-bit float",
        );
        says(
            refused(64, "", &[("port", "points")]),
            "points are written as CSV or PLY points",
        );
        let color = "Color cannot be written as RAW.";
        for depth in ["u16", "f32"] {
            for layout in ["single", "tiles"] {
                let raw = [("port", "color"), ("format", "raw")];
                let how = [("depth", depth), ("layout", layout)];
                says(refused(128, "", &[raw, how].concat()), color);
            }
        }
        for (port, name) in [("color", "Color"), ("mask", "Mask")] {
            for (format, mesh) in [("obj", "OBJ mesh"), ("ply_mesh", "PLY mesh")] {
                says(
                    refused(64, "", &[("port", port), ("format", format)]),
                    &format!("{name} cannot be written as {mesh}."),
                );
            }
        }
        let tiles = |depth| [("layout", "tiles"), ("depth", depth)];
        says(refused(128, "", &tiles("f16")), "png tiles cannot hold f16");
        says(refused(128, "{name}_{x}", &tiles("u16")), "two tiles");
        says(refused(128, "{name}_{z}", &tiles("u16")), "unknown token");
        assert_eq!(refused(128, "", &tiles("u16")), None);
        assert_eq!(refused(128, "{row}-{col}", &tiles("u16")), None);
        // one tile needs no position in its name
        assert_eq!(refused(64, "{name}", &tiles("u16")), None);
    }

    fn gpu_graph() -> GraphDoc {
        let mut g = GraphDoc::new();
        let mut k = NodeDoc::new("t.konst");
        k.params.set("v", ParamValue::Float(3.0));
        let k = g.add_node(k);
        let o = output(&mut g, "plain", &[("format", "raw"), ("depth", "f32")]);
        wire(&mut g, k, "height", o, "height");
        g
    }

    /// True when every value of the raw output was made by the CPU kernel (the GPU kernel
    /// writes v + 1000 = 1003).
    fn all_cpu(dir: &Path) -> bool {
        raw_values(dir).iter().all(|&v| v < 1000.0)
    }

    #[test]
    fn an_injected_gpu_fault_recomputes_and_no_layer_mixes_backends() {
        let g = GraphSnapshot::new(gpu_graph(), 1);
        let ex = executor();
        let plan = plan_for(&ex, &g, &profile(128, 32), 2, Some(gpu("mock A", 5)));
        assert!(plan.backends().values().any(|b| b.starts_with("gpu/")));
        let tmp = tempfile::tempdir().unwrap();
        let rep = run_build(&ex, &g, &plan, &build_opts(tmp.path()), &CancelToken::new()).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        assert_eq!(rep.fallbacks.len(), 1);
        assert!(all_cpu(tmp.path()), "the layer mixes backends");
        let m = ExportManifest::read(tmp.path()).unwrap();
        assert_eq!(m.info["gpu"]["fallbacks"].as_array().unwrap().len(), 1);
        assert!(
            m.info["gpu"]["backends"]
                .as_object()
                .unwrap()
                .values()
                .all(|b| b == "cpu")
        );
    }

    /// A finished layer that must be made again reads a simulation that the rest of the build does
    /// not read. The build prepares it then, as at the start.
    #[test]
    fn layers_made_again_after_a_gpu_fault_get_their_simulations() {
        let mut g = GraphDoc::new();
        let k = g.add_node(NodeDoc::new("t.konst"));
        let sim = g.add_node(NodeDoc::new("t.sim"));
        wire(&mut g, k, "height", sim, "height");
        let first = output(&mut g, "first", &[("port", "mask")]);
        wire(&mut g, sim, "mask", first, "mask");
        let plain = output(&mut g, "plain", &[("format", "raw"), ("depth", "f32")]);
        wire(&mut g, k, "height", plain, "height");
        let g = GraphSnapshot::new(g, 1);
        let tmp = tempfile::tempdir().unwrap();
        // stopped after the first layer
        let cancel = CancelToken::new();
        let (stop, tiles) = (cancel.clone(), AtomicU64::new(0));
        let opts = BuildOptions {
            on_event: Some(Arc::new(move |e: &BuildEvent| {
                let tile = matches!(e, BuildEvent::Tile { .. });
                if tile && tiles.fetch_add(1, Ordering::SeqCst) == 15 {
                    stop.cancel();
                }
            })),
            ..build_opts(tmp.path())
        };
        let ex = executor();
        let plan = plan_for(&ex, &g, &profile(128, 32), 2, Some(gpu("mock A", 0)));
        let rep = run_build(&ex, &g, &plan, &opts, &cancel).unwrap();
        assert_eq!((rep.tiles_written, rep.prepares), (16, 1));

        let ex = executor();
        let plan = plan_for(&ex, &g, &profile(128, 32), 2, Some(gpu("mock A", 1)));
        let opts = BuildOptions {
            resume: true,
            ..build_opts(tmp.path())
        };
        let (cancel, memory) = (CancelToken::new(), system_memory());
        let mut run = Run::start(&ex, &g, &plan, &opts, &cancel, &memory).unwrap();
        assert_eq!(run.report.tiles_skipped, 16);
        run.make_context().unwrap();
        assert!(run.context.is_none(), "no simulation before the fault");
        assert_eq!(run.sweep().unwrap(), BuildOutcome::Complete);
        assert_eq!((run.report.fallbacks.len(), run.report.prepares), (1, 1));
        assert!(run.context.as_ref().is_some_and(|c| !c.is_empty()));
    }

    #[test]
    fn above_the_threshold_a_gpu_fault_stops_with_a_resumable_journal() {
        let g = GraphSnapshot::new(gpu_graph(), 1);
        let ex = executor();
        let mut p = profile(128, 16);
        p.on_gpu_failure = Some(OnGpuFailure::Stop);
        // blocks of 4 tiles; the GPU fails in the third block
        let plan = plan_for(&ex, &g, &p, 2, Some(gpu("mock A", 10))).with_block_px(32);
        let tmp = tempfile::tempdir().unwrap();
        let rep = run_build(&ex, &g, &plan, &build_opts(tmp.path()), &CancelToken::new()).unwrap();
        let BuildOutcome::Stopped(msg) = &rep.outcome else {
            panic!("{:?}", rep.outcome);
        };
        assert!(msg.contains("Resume"), "{msg}");
        let st = journal::read(&scratch_dir(tmp.path()).join(journal::JOURNAL_NAME)).unwrap();
        assert_eq!(st.stopped.as_deref(), Some(msg.as_str()));
        assert!(st.backends.values().all(|b| b == "cpu"));
        // resume CPU only: completes, every value from the CPU
        let ex = executor();
        let cpu_plan = plan_for(&ex, &g, &p, 2, None).with_block_px(32);
        let rep = run_build(
            &ex,
            &g,
            &cpu_plan,
            &BuildOptions {
                resume: true,
                ..build_opts(tmp.path())
            },
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        assert!(all_cpu(tmp.path()));
    }

    #[test]
    fn a_resume_on_another_adapter_needs_acceptance() {
        let g = GraphSnapshot::new(gpu_graph(), 1);
        let tmp = tempfile::tempdir().unwrap();
        let p = profile(128, 16);
        let ex = executor();
        let plan_a = plan_for(&ex, &g, &p, 2, Some(gpu("mock A", 0)));
        let cancel = CancelToken::new();
        cancel.cancel();
        let rep = run_build(&ex, &g, &plan_a, &build_opts(tmp.path()), &cancel).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Cancelled);

        let ex = executor();
        let plan_b = plan_for(&ex, &g, &p, 2, Some(gpu("mock B", 0)));
        let resume = BuildOptions {
            resume: true,
            ..build_opts(tmp.path())
        };
        let r = run_build(&ex, &g, &plan_b, &resume, &CancelToken::new());
        assert!(
            matches!(&r, Err(BuildError::DriverChanged { old, new }) if old.contains("mock A") && new.contains("mock B")),
            "{r:?}"
        );
        let accept = BuildOptions {
            accept_driver_change: true,
            ..resume.clone()
        };
        let rep = run_build(&ex, &g, &plan_b, &accept, &CancelToken::new()).unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        let m = ExportManifest::read(tmp.path()).unwrap();
        let devices = m.info["gpu"]["devices"].as_array().unwrap();
        assert_eq!(devices.len(), 2, "{devices:?}");
        // CPU only needs no acceptance
        let tmp2 = tempfile::tempdir().unwrap();
        let ex = executor();
        run_build(&ex, &g, &plan_a, &build_opts(tmp2.path()), &cancel).unwrap();
        let ex = executor();
        let cpu = plan_for(&ex, &g, &p, 2, None);
        let rep = run_build(
            &ex,
            &g,
            &cpu,
            &BuildOptions {
                resume: true,
                ..build_opts(tmp2.path())
            },
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(rep.outcome, BuildOutcome::Complete);
        assert!(all_cpu(tmp2.path()));
    }

    #[test]
    fn backend_tags_of_one_kernel_compare_without_the_device() {
        assert!(same_kernel("gpu/1/00ab", "gpu/1/ffff"));
        assert!(!same_kernel("gpu/1/00ab", "gpu/2/00ab"));
        assert!(!same_kernel("cpu", "cpu"));
    }
}
