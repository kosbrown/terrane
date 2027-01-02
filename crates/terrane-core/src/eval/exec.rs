//! The parallel plan executor (plan 2.4, 2.9, 2.10).
//!
//! Owner: E1d. It runs the [`Plan`] of E1's planner as a job graph on the evaluation pool
//! through the scheduler of `eval/sched.rs`, so independent branches run at the same time. Each
//! step is computed by the same code as the sequential reference executor
//! (`Engine::run_step`: cache hit or `eval` inside `catch_unwind`, validation, mask blend), so
//! both give the same bits for every thread count.
//!
//! - **Jobs.** One job per needed step (the pull pass of the reference executor decides which
//!   steps are needed and pins their cache hits first) plus one small sink job per target. A job
//!   starts when its inputs are done; no job waits for another job.
//! - **Memory.** Each job reserves its output bytes (by kind and channels; colour is 4) and
//!   `NodeCost.mem_layers` x padded region bytes of scratch before it starts, through a gate of
//!   the engine's budget limit ([`MemoryGate`]); outputs stay reserved until their last consumer
//!   has run. A job that does not fit waits; one job always runs.
//! - **GPU.** Steps planned on the GPU run on the GPU lane through the attempt wrapper of
//!   `eval/backend.rs`. A failed attempt switches the kernel off and ends the run; the request is
//!   planned again (now CPU-tagged) and the cache entries the run stored for that kernel's steps
//!   (and for every step after them) are removed, so GPU-made tiles of a failed request are never
//!   used. `prepare` steps and every step a `prepare` reads are never sent to the lane.
//! - **Batches.** [`ParallelExecutor::evaluate_regions`] runs several regions of one output
//!   (tiles) as one job graph with one backend plan; a GPU fault in any tile re-plans all of them.
//! - **Ladders.** [`ParallelExecutor::evaluate_ladder`] fixes the backend snapshot once for all
//!   rungs of a preview ladder.
//! - **Other work.** [`ParallelExecutor::run_jobs`] runs light-map and bake job graphs on the same
//!   pool and the same memory gate.

use crate::data::Data;
use crate::error::NodeError;
use crate::eval::backend::{BackendSnapshot, BackendTag, GpuNotice};
use crate::eval::budget::BudgetGuard;
use crate::eval::cache::{Cache, CacheKey, CacheValue};
use crate::eval::context::ContextPins;
use crate::eval::engine::{
    Engine, MAX_REPLANS, Plan, RunCtx, Slot, Step, StepFail, StepId, StepKind, pull_pass,
    target_error,
};
use crate::eval::lock_unpoisoned;
use crate::eval::progress::NodeProgress;
use crate::eval::request::{CancelToken, EvalError, EvalOpts, EvalReport, NodeStatus, StepTiming};
use crate::eval::sched::{
    ByteBudget, CancelFlag, GpuLane, JobBytes, JobCtx, JobError, JobGraph, JobSpec, Lane, Reserve,
    RunFailure, RunReport, SchedConfig, SchedError, SchedStats, Scheduler,
};
use crate::eval::threads::available_cores;
use crate::gpu::types::GpuError;
use crate::graph::{GraphSnapshot, NodeId, PortRef};
use crate::region::Region;
use crate::registry::Registry;
use crate::spec::NodeSpec;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const REPLAN_MESSAGE: &str = "a GPU attempt failed; plan again";
const STRICT_MESSAGE: &str = "a GPU error in strict mode";

// ---------------------------------------------------------------------------------------------
// Byte estimates
// ---------------------------------------------------------------------------------------------

/// Bytes of `layers` f32 layers with `channels` channels on `region`.
pub fn layer_bytes(region: &Region, channels: u8, layers: u64) -> u64 {
    region
        .pixel_count()
        .saturating_mul(u64::from(channels))
        .saturating_mul(4)
        .saturating_mul(layers)
}

/// The widest field output of a node (channels), at least 1.
fn widest_output(spec: &NodeSpec) -> u8 {
    spec.outputs
        .iter()
        .filter_map(|o| o.kind.field_kind())
        .map(|k| k.channels())
        .max()
        .unwrap_or(1)
}

/// The bytes a step's job reserves (plan 2.9 "Memory with parallel jobs"): its field outputs and
/// mask maps on the step region (by kind and channel count) and `NodeCost.mem_layers` layers of scratch on the
/// padded region (the largest of the step region and its input regions). A `prepare` step
/// reserves its scratch only (its state is counted when it is there); `Resample`
/// and `Bypass` steps reserve their outputs only; `Invalid` steps nothing. Inputs are not counted
/// here: their producers reserved them and hold them until their last consumer has run.
pub fn job_bytes(spec: Option<&NodeSpec>, step: &Step) -> JobBytes {
    let Some(spec) = spec else {
        return JobBytes::default();
    };
    let outputs = || -> u64 {
        spec.outputs
            .iter()
            .filter_map(|o| o.kind.field_kind())
            .map(|k| layer_bytes(&step.region, k.channels(), 1))
            .fold(0u64, u64::saturating_add)
            .saturating_add(layer_bytes(
                &step.region,
                1,
                u64::from(spec.all_mask_maps()),
            ))
    };
    let scratch = |layers: u16| -> u64 {
        let padded = step
            .inputs
            .iter()
            .map(|b| b.region)
            .chain(std::iter::once(step.region))
            .max_by_key(|r| r.pixel_count())
            .unwrap_or(step.region);
        layer_bytes(&padded, widest_output(spec), u64::from(layers))
    };
    match step.kind {
        StepKind::Eval => JobBytes::new(outputs(), scratch(u16::from(spec.cost.mem_layers))),
        StepKind::Prepare if spec.prepare_layers > 0 => {
            JobBytes::new(0, scratch(spec.prepare_layers))
        }
        StepKind::Prepare => JobBytes::new(0, scratch(u16::from(spec.cost.mem_layers))),
        StepKind::Bypass | StepKind::Resample { .. } => JobBytes::new(outputs(), 0),
        StepKind::Invalid(_) => JobBytes::default(),
    }
}

/// The memory that one plan must have, whatever the budget is ([`plan_need`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanNeed {
    /// The most bytes that are in use at one moment when the steps run one after the other and
    /// each result goes after its last reader.
    pub bytes: u64,
    /// Outputs and work of the largest single step.
    pub largest_job: u64,
    /// The step that runs at the moment of `bytes`.
    pub step: Option<StepId>,
}

/// How [`plan_need`] counts a step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepUse {
    /// It does not run.
    Skip,
    /// Its result is read, but it does not run here.
    Read,
    /// As `Read`, and the caller counts its bytes.
    Held,
    Run,
}

/// The memory that the steps of `plan` must have. `uses` has an entry for each step (none: it
/// runs). The executor can run more steps at the same time and can keep results, but only while
/// its budget has room. So this is what no budget and no number of threads makes smaller.
pub fn plan_need(reg: &Registry, plan: &Plan, uses: &[StepUse]) -> PlanNeed {
    let mut readers: Vec<usize> = plan.consumers().iter().map(Vec::len).collect();
    let needed = plan.needed();
    let mut held = vec![0u64; plan.steps.len()];
    let mut live = 0u64;
    let mut need = PlanNeed::default();
    for (i, step) in plan.steps.iter().enumerate() {
        let deps = step.deps();
        let step_use = uses.get(i).copied().unwrap_or(StepUse::Run);
        if step_use != StepUse::Skip && needed[i] {
            let spec = reg.spec(&step.type_id);
            let mut job = job_bytes(spec, step);
            let mut state = state_bytes(spec, step);
            match step_use {
                StepUse::Read => job.scratch = 0,
                StepUse::Held => (job, state) = (JobBytes::default(), 0),
                _ => {}
            }
            let now = live.saturating_add(job.total());
            need.largest_job = need.largest_job.max(job.total());
            if now > need.bytes {
                (need.bytes, need.step) = (now, Some(i));
            }
            held[i] = job.output.saturating_add(state);
            live = live.saturating_add(held[i]);
        }
        for d in deps {
            readers[d] = readers[d].saturating_sub(1);
            if readers[d] == 0 && !plan.is_root(d) {
                live = live.saturating_sub(std::mem::take(&mut held[d]));
            }
        }
    }
    need
}

/// The state of a simulation, which [`job_bytes`] does not count: at least its fields and maps.
pub fn state_bytes(spec: Option<&NodeSpec>, step: &Step) -> u64 {
    let Some(spec) = spec.filter(|_| step.kind == StepKind::Prepare) else {
        return 0;
    };
    let fields = spec.outputs.iter().filter_map(|o| o.kind.field_kind());
    let all = fields.map(|k| u32::from(k.channels())).sum::<u32>() + spec.all_mask_maps();
    let layers = match spec.state_layers {
        0 => all,
        n => u32::from(n),
    };
    layer_bytes(&step.region, 1, u64::from(layers))
}

/// The backend tags of every node in a set of plans (a node with two tags mixes backends).
pub fn backends_by_node<'a>(
    plans: impl IntoIterator<Item = &'a Plan>,
) -> BTreeMap<NodeId, BTreeSet<BackendTag>> {
    let mut m: BTreeMap<NodeId, BTreeSet<BackendTag>> = BTreeMap::new();
    for p in plans {
        for s in &p.steps {
            if matches!(s.kind, StepKind::Eval | StepKind::Prepare) {
                m.entry(s.node).or_default().insert(s.backend.tag);
            }
        }
    }
    m
}

/// Steps of a plan that a `prepare` step reads, directly or through other steps, and the
/// `prepare` steps themselves. They must all be CPU (plan 2.10, structure rule).
pub fn context_closure(plan: &Plan) -> BTreeSet<StepId> {
    let mut out = BTreeSet::new();
    let mut stack: Vec<StepId> = plan
        .steps
        .iter()
        .enumerate()
        .filter(|(_, s)| s.kind == StepKind::Prepare)
        .map(|(i, _)| i)
        .collect();
    while let Some(i) = stack.pop() {
        if !out.insert(i) {
            continue;
        }
        if let Some(st) = plan.steps.get(i) {
            stack.extend(st.deps());
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Memory gate
// ---------------------------------------------------------------------------------------------

/// The reservation the scheduler asks before a job starts: a counter of reserved bytes with the
/// engine budget's limit. A reservation that fits first evicts least recently used unpinned
/// cache entries until the budget has room for it, so the job's real allocations (which the
/// engine charges to the budget as before) find space.
///
/// The gate is a separate counter and not the budget itself because the engine already charges
/// the budget for every allocation and every cache entry; reserving the same bytes there again
/// would count them twice and make nodes fail with `OutOfBudget` under load.
///
/// What the budget holds before the run and cannot give back (pinned results, kept tiles) is not
/// free for the jobs: [`MemoryGate::less`] takes it from the limit.
///
/// **Headroom** (a heuristic). A reservation smaller than the headroom (the largest job of the
/// run) is admitted only while the headroom is free before it: `reserved + max(bytes, headroom)
/// <= limit`. Without it a wide graph fills the gate with the outputs of many small source jobs,
/// the big jobs that consume them no longer fit, and the run ends in forced starts past the
/// budget. (A stricter rule, `reserved + bytes + headroom`, starved the end of a run, where only
/// small jobs are left, into forced starts.)
#[derive(Clone, Debug)]
pub struct MemoryGate {
    gate: ByteBudget,
    cache: Arc<Cache>,
    headroom: u64,
}

impl MemoryGate {
    /// A gate with the set limit of the cache's budget and no headroom. The cap counts at each
    /// reservation, so a cap that is low now does not hold for the whole run.
    pub fn new(cache: Arc<Cache>) -> Self {
        Self::with_limit(cache.budget().set_limit_value(), cache)
    }

    /// A gate with its own limit and no headroom.
    pub fn with_limit(limit: u64, cache: Arc<Cache>) -> Self {
        Self {
            gate: ByteBudget::new(limit),
            cache,
            headroom: 0,
        }
    }

    /// The same gate without `bytes` that something else holds for the whole run.
    pub fn less(mut self, bytes: u64) -> Self {
        self.gate = ByteBudget::new(self.gate.limit().saturating_sub(bytes));
        self
    }

    /// The same gate keeping `bytes` free for the largest job (capped at the limit).
    pub fn with_headroom(mut self, bytes: u64) -> Self {
        self.headroom = bytes.min(self.gate.limit());
        self
    }

    /// Bytes reserved now.
    pub fn reserved(&self) -> u64 {
        self.gate.used()
    }

    /// The most bytes reserved at one time.
    pub fn peak(&self) -> u64 {
        self.gate.peak()
    }

    /// The limit.
    pub fn limit(&self) -> u64 {
        self.gate.limit()
    }

    /// The headroom kept for the largest job.
    pub fn headroom(&self) -> u64 {
        self.headroom
    }
}

impl Reserve for MemoryGate {
    type Guard = crate::eval::sched::BudgetGuard;
    fn try_reserve(&self, bytes: u64) -> Option<Self::Guard> {
        // The memory watch can lower its cap while a run is on: fewer jobs then run at a time.
        // The headroom is at most the cap, else no job could reserve while the cap is low.
        let allowed = self.gate.limit().min(self.cache.budget().cap());
        let wanted = bytes.max(self.headroom.min(allowed));
        if self.gate.used().saturating_add(wanted) > allowed {
            return None;
        }
        let g = self.gate.try_take(bytes)?;
        // Best effort: make room in the real budget; a failure shows later as OutOfBudget,
        // exactly as in the reference executor.
        let _ = self.cache.make_room(bytes);
        Some(g)
    }
    fn force_reserve(&self, bytes: u64) -> Self::Guard {
        let _ = self.cache.make_room(bytes);
        self.gate.force_take(bytes)
    }
}

// ---------------------------------------------------------------------------------------------
// Reports
// ---------------------------------------------------------------------------------------------

/// When and where one step ran.
#[derive(Clone, Debug, PartialEq)]
pub struct ExecSpan {
    /// Index of the job's step in the merged list of the run (for one plan: the step id).
    pub unit: usize,
    /// The plan of the batch and the step in that plan.
    pub plan: usize,
    pub step: StepId,
    pub node: NodeId,
    pub what: &'static str,
    pub lane: Lane,
    /// Name of the thread that ran the step.
    pub thread: String,
    pub cached: bool,
    /// Start and end, measured from the start of the run.
    pub start: Duration,
    pub end: Duration,
}

impl ExecSpan {
    /// True when the two spans ran at the same time for some instant.
    pub fn overlaps(&self, o: &ExecSpan) -> bool {
        self.start < o.end && o.start < self.end
    }
}

/// What the parallel executor did, besides the [`EvalReport`].
#[derive(Clone, Debug, Default)]
pub struct ExecStats {
    /// Evaluation threads of the run.
    pub threads: u32,
    /// One span per step that ran (in step order).
    pub spans: Vec<ExecSpan>,
    /// Scheduler counters of the last run.
    pub sched: SchedStats,
    /// Jobs sent to the GPU lane (all runs of the request).
    pub gpu_jobs: u64,
    /// Cache entries removed after failed GPU attempts.
    pub discarded_gpu_entries: usize,
    /// The most bytes the memory gate held reserved at one time (last run).
    pub peak_reserved: u64,
    /// Backend tags per node of the plans of the last run.
    pub backends: BTreeMap<NodeId, BTreeSet<BackendTag>>,
    /// True when the request ran on the sequential reference executor because it was started
    /// from a pool thread (the scheduler needs a coordinator thread).
    pub sequential: bool,
}

/// The result of one request.
#[derive(Debug)]
pub struct ExecOutcome {
    pub result: Result<Data, EvalError>,
    pub report: EvalReport,
    pub exec: ExecStats,
}

/// The results of a batch of requests (one per plan or region, in order).
#[derive(Debug)]
pub struct BatchOutcome {
    pub results: Vec<Result<Data, EvalError>>,
    pub report: EvalReport,
    pub exec: ExecStats,
}

impl BatchOutcome {
    fn single(self) -> ExecOutcome {
        let BatchOutcome {
            results,
            report,
            exec,
        } = self;
        let result = results
            .into_iter()
            .next()
            .unwrap_or(Err(EvalError::Cancelled));
        ExecOutcome {
            result,
            report,
            exec,
        }
    }

    fn failed(n: usize, e: EvalError) -> Self {
        Self {
            results: (0..n).map(|_| Err(e.clone())).collect(),
            report: EvalReport::default(),
            exec: ExecStats::default(),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Run state
// ---------------------------------------------------------------------------------------------

/// A step result held during a run. A pinned cache entry is unpinned on drop.
struct Held {
    value: CacheValue,
    pin: Option<(Arc<Cache>, CacheKey)>,
    _guard: Option<BudgetGuard>,
    /// The part of the result that the job did not reserve (a state, more maps than planned).
    _more: Option<crate::eval::sched::BudgetGuard>,
}

impl Drop for Held {
    fn drop(&mut self) {
        if let Some((c, k)) = self.pin.take() {
            c.unpin(&k);
        }
    }
}

/// A cache entry pinned by the pull pass. Unpinned on drop unless a job took it.
struct PrePin {
    cache: Arc<Cache>,
    key: Option<CacheKey>,
}

impl Drop for PrePin {
    fn drop(&mut self) {
        if let Some(k) = self.key.take() {
            self.cache.unpin(&k);
        }
    }
}

/// The output of a job.
enum StepOut {
    Value(Held),
    /// The step failed or is blocked; the node that failed first.
    Failed(NodeId),
    /// A target: its output, or the failed node (`None`: the port is missing).
    Sink(Result<Data, Option<NodeId>>),
}

/// A step of the merged job list (steps with equal key and node in several plans are one unit).
struct Unit {
    plan: usize,
    local: StepId,
    deps: Vec<usize>,
    store: bool,
}

struct UnitRecord {
    status: NodeStatus,
    error: Option<NodeError>,
    timing: Option<StepTiming>,
    span: Option<ExecSpan>,
    local: EvalReport,
    computed: bool,
    hit: bool,
}

impl UnitRecord {
    /// A unit blocked by the failure of node `origin` upstream.
    fn blocked(origin: NodeId) -> Self {
        Self {
            status: NodeStatus::Blocked(origin),
            error: None,
            timing: None,
            span: None,
            local: EvalReport::default(),
            computed: false,
            hit: false,
        }
    }

    /// A unit taken from the cache.
    fn hit(timing: StepTiming, span: ExecSpan, local: EvalReport) -> Self {
        Self {
            status: NodeStatus::Cached,
            error: None,
            timing: Some(timing),
            span: Some(span),
            local,
            computed: false,
            hit: true,
        }
    }

    /// A unit computed by its node.
    fn done(timing: StepTiming, span: ExecSpan, local: EvalReport) -> Self {
        Self {
            status: NodeStatus::Done,
            error: None,
            timing: Some(timing),
            span: Some(span),
            local,
            computed: true,
            hit: false,
        }
    }

    /// A unit whose node failed with `e`.
    fn failed(e: NodeError, span: ExecSpan, local: EvalReport) -> Self {
        Self {
            status: NodeStatus::Error(e.to_string()),
            error: Some(e),
            timing: None,
            span: Some(span),
            local,
            computed: false,
            hit: false,
        }
    }
}

#[derive(Default)]
struct Records {
    units: Vec<Option<UnitRecord>>,
    gpu_notices: Vec<GpuNotice>,
    replan: bool,
    strict: Option<(NodeId, GpuError)>,
    inserted: Vec<(usize, CacheKey)>,
    gpu_jobs: u64,
}

impl Records {
    /// Count a job that ran on the GPU lane.
    fn count_gpu_job(&mut self, lane: Lane) {
        if lane == Lane::Gpu {
            self.gpu_jobs += 1;
        }
    }
}

struct Shared {
    engine: Arc<Engine>,
    plans: Vec<Arc<Plan>>,
    units: Vec<Unit>,
    opts: EvalOpts,
    cancel: CancelToken,
    snap: BackendSnapshot,
    use_cache: bool,
    progress: Option<Arc<NodeProgress>>,
    gate: MemoryGate,
    t0: Instant,
    rec: Mutex<Records>,
}

impl Shared {
    fn step(&self, u: usize) -> &Step {
        let unit = &self.units[u];
        &self.plans[unit.plan].steps[unit.local]
    }

    fn record(&self, u: usize, r: UnitRecord, lane: Lane) {
        let mut g = lock_unpoisoned(&self.rec);
        g.count_gpu_job(lane);
        if let Some(slot) = g.units.get_mut(u) {
            *slot = Some(r);
        }
    }

    fn span(&self, u: usize, lane: Lane, cached: bool, start: Duration) -> ExecSpan {
        let unit = &self.units[u];
        let st = self.step(u);
        ExecSpan {
            unit: u,
            plan: unit.plan,
            step: unit.local,
            node: st.node,
            what: st.kind.name(),
            lane,
            thread: std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_string(),
            cached,
            start,
            end: self.t0.elapsed(),
        }
    }

    /// A pre-pinned cache hit: take the entry (it needs none of its inputs).
    fn hit(&self, u: usize, pre: &mut PrePin, lane: Lane) -> Result<StepOut, JobError> {
        let start = self.t0.elapsed();
        let t = Instant::now();
        let Some(key) = pre.key.take() else {
            return self.compute(u, &[], lane);
        };
        match self.engine.cache().get(&key) {
            Some(value) => {
                let st = self.step(u);
                let span = self.span(u, lane, true, start);
                let timing = StepTiming {
                    step: u,
                    node: st.node,
                    what: st.kind.name(),
                    region: st.region,
                    cached: true,
                    time: t.elapsed(),
                };
                let mut local = EvalReport::default();
                if let CacheValue::State(_, messages) = &value {
                    local.repeat(st.node, messages);
                }
                self.record(u, UnitRecord::hit(timing, span, local), lane);
                Ok(StepOut::Value(Held {
                    value,
                    pin: Some((self.engine.cache().clone(), key)),
                    _guard: None,
                    _more: None,
                }))
            }
            None => {
                // The entry vanished: give the pin back and compute (as the reference does).
                self.engine.cache().unpin(&key);
                self.compute(u, &[], lane)
            }
        }
    }

    /// Compute one step from its inputs (`Engine::run_step`, the reference code).
    fn compute(&self, u: usize, inputs: &[Arc<StepOut>], lane: Lane) -> Result<StepOut, JobError> {
        let start = self.t0.elapsed();
        let t = Instant::now();
        let unit = &self.units[u];
        let plan = &self.plans[unit.plan];
        let st = &plan.steps[unit.local];
        if self.cancel.is_cancelled() {
            return Err(JobError::Cancelled);
        }
        let blocked = inputs.iter().find_map(|o| match o.as_ref() {
            StepOut::Failed(n) => Some(*n),
            _ => None,
        });
        let run = RunCtx {
            opts: &self.opts,
            cancel: &self.cancel,
            snap: &self.snap,
            progress: self.progress.as_deref(),
        };
        if let Some(origin) = blocked {
            run.blocked(st);
            self.record(u, UnitRecord::blocked(origin), lane);
            return Ok(StepOut::Failed(origin));
        }
        let mut slots: Vec<Option<Slot>> = (0..plan.steps.len()).map(|_| None).collect();
        for (d, o) in st.deps().into_iter().zip(inputs) {
            if let (Some(slot), StepOut::Value(h)) = (slots.get_mut(d), o.as_ref()) {
                *slot = Some(Slot {
                    value: h.value.clone(),
                    pinned: None,
                    _guard: None,
                });
            }
        }
        let mut local = EvalReport::default();
        let r = self
            .engine
            .run_step(plan, unit.local, &slots, run, &mut local);
        drop(slots);
        match r {
            Ok(value) => {
                let cache = self.engine.cache();
                let planned = job_bytes(self.engine.registry().spec(&st.type_id), st).output;
                let more = value.bytes().saturating_sub(planned);
                let more = (more > 0).then(|| self.gate.force_reserve(more));
                let inserted =
                    unit.store && self.use_cache && cache.insert_pinned(st.key, value.clone());
                let held = if inserted {
                    Held {
                        value,
                        pin: Some((cache.clone(), st.key)),
                        _guard: None,
                        _more: more,
                    }
                } else {
                    let bytes = value.bytes();
                    Held {
                        value,
                        pin: None,
                        _guard: Some(self.engine.budget().force_guard(bytes)),
                        _more: more,
                    }
                };
                if inserted {
                    cache.set_cost(&st.key, t.elapsed());
                    lock_unpoisoned(&self.rec).inserted.push((u, st.key));
                }
                let span = self.span(u, lane, false, start);
                let timing = StepTiming {
                    step: u,
                    node: st.node,
                    what: st.kind.name(),
                    region: st.region,
                    cached: false,
                    time: t.elapsed(),
                };
                self.record(u, UnitRecord::done(timing, span, local), lane);
                Ok(StepOut::Value(held))
            }
            Err(StepFail::Replan) => {
                {
                    let mut g = lock_unpoisoned(&self.rec);
                    g.replan = true;
                    g.gpu_notices.append(&mut local.gpu_notices);
                    g.count_gpu_job(lane);
                }
                Err(JobError::Failed(REPLAN_MESSAGE.into()))
            }
            Err(StepFail::Strict(e)) => {
                {
                    let mut g = lock_unpoisoned(&self.rec);
                    g.strict.get_or_insert((st.node, e));
                    g.count_gpu_job(lane);
                }
                Err(JobError::Failed(STRICT_MESSAGE.into()))
            }
            Err(StepFail::Node(e)) if e.is_cancelled() || self.cancel.is_cancelled() => {
                Err(JobError::Cancelled)
            }
            Err(StepFail::Node(e)) => {
                let span = self.span(u, lane, false, start);
                self.record(u, UnitRecord::failed(e, span, local), lane);
                Ok(StepOut::Failed(st.node))
            }
        }
    }
}

/// The outcome of one run of a batch.
enum BatchRun {
    Done(Vec<Result<Data, EvalError>>),
    /// A GPU attempt failed: plan again.
    Replan,
}

// ---------------------------------------------------------------------------------------------
// The executor
// ---------------------------------------------------------------------------------------------

/// The parallel executor of an [`Engine`]: evaluation pools come from the engine (one per thread
/// count), the GPU lane is started on first use (or given).
pub struct ParallelExecutor {
    engine: Arc<Engine>,
    lane: Mutex<Option<Arc<GpuLane>>>,
}

impl std::fmt::Debug for ParallelExecutor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ParallelExecutor")
            .field("engine", &self.engine)
            .field("gpu_lane", &lock_unpoisoned(&self.lane).is_some())
            .finish()
    }
}

/// True on a thread of a rayon pool (the scheduler needs a coordinator thread).
fn on_pool_thread() -> bool {
    rayon::current_thread_index().is_some()
}

impl ParallelExecutor {
    /// An executor over `engine`; the GPU lane starts when a plan first needs it.
    pub fn new(engine: Arc<Engine>) -> Self {
        Self {
            engine,
            lane: Mutex::new(None),
        }
    }

    /// An executor that sends GPU steps to `lane` (the process's one GPU lane).
    pub fn with_gpu_lane(engine: Arc<Engine>, lane: Arc<GpuLane>) -> Self {
        Self {
            engine,
            lane: Mutex::new(Some(lane)),
        }
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// The evaluation threads of a request: `opts.threads`, or every core when unset (a CLI run
    /// started by hand; the app passes its Threads setting). At least 1.
    pub fn threads_for(opts: &EvalOpts) -> u32 {
        opts.threads.unwrap_or_else(available_cores).max(1)
    }

    fn gpu_lane(&self) -> Result<Arc<GpuLane>, EvalError> {
        let mut g = lock_unpoisoned(&self.lane);
        if let Some(l) = g.as_ref() {
            return Ok(l.clone());
        }
        let l = Arc::new(GpuLane::start().map_err(|e| EvalError::Threads(e.to_string()))?);
        *g = Some(l.clone());
        Ok(l)
    }

    /// Plan, execute in parallel, and plan again after a failed GPU attempt (like
    /// `Engine::evaluate_full`).
    pub fn evaluate(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> ExecOutcome {
        let snap = Engine::snapshot(opts, region);
        self.evaluate_with(g, target, region, opts, cancel, &snap)
    }

    /// [`ParallelExecutor::evaluate`] with the results of a context pass.
    pub fn evaluate_after(
        &self,
        context: &ContextPins,
        g: &GraphSnapshot,
        target: &PortRef,
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> ExecOutcome {
        let snap = Engine::snapshot(opts, region);
        let mut report = EvalReport::default();
        loop {
            let plan = match self.engine.plan_with(g, target, region, opts, &snap) {
                Ok(p) => context.with_results(p),
                Err(e) => return BatchOutcome::failed(1, e).single(),
            };
            let mut out = self.execute(&plan, opts, cancel);
            // A GPU kernel that failed is off now.
            let again = out.report.replans > 0 && report.replans < MAX_REPLANS;
            merge_report(&mut report, std::mem::take(&mut out.report));
            if !again {
                out.report = report;
                return out;
            }
        }
    }

    /// [`ParallelExecutor::evaluate`] against a given backend snapshot.
    pub fn evaluate_with(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        region: Region,
        opts: &EvalOpts,
        cancel: &CancelToken,
        snap: &BackendSnapshot,
    ) -> ExecOutcome {
        if on_pool_thread() {
            let out = self.engine.evaluate_full(g, target, region, opts, cancel);
            return ExecOutcome {
                result: out.result,
                report: out.report,
                exec: ExecStats {
                    sequential: true,
                    ..ExecStats::default()
                },
            };
        }
        self.regions_with(g, target, &[region], opts, cancel, snap)
            .single()
    }

    /// Evaluate one output on several regions (the tiles of a request) as one job graph with
    /// one backend snapshot. A failed GPU attempt in any region plans all regions again.
    pub fn evaluate_regions(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        regions: &[Region],
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> BatchOutcome {
        let Some(largest) = regions.iter().max_by_key(|r| r.pixel_count()).copied() else {
            return BatchOutcome::failed(0, EvalError::Cancelled);
        };
        let snap = Engine::snapshot(opts, largest);
        if on_pool_thread() {
            let mut out = BatchOutcome {
                results: Vec::new(),
                report: EvalReport::default(),
                exec: ExecStats {
                    sequential: true,
                    ..ExecStats::default()
                },
            };
            for r in regions {
                let o = self.engine.evaluate_full(g, target, *r, opts, cancel);
                merge_report(&mut out.report, o.report);
                out.results.push(o.result);
            }
            return out;
        }
        self.regions_with(g, target, regions, opts, cancel, &snap)
    }

    /// Evaluate the rungs of a preview ladder with one backend snapshot (plan 2.10: the backend
    /// plan is fixed once per graph edit for all rungs). The largest job is `opts.largest_job`,
    /// or the largest rung. Stops after the first rung that fails.
    pub fn evaluate_ladder(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        rungs: &[Region],
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> Vec<ExecOutcome> {
        let Some(top) = rungs.iter().max_by_key(|r| r.pixel_count()).copied() else {
            return Vec::new();
        };
        let snap = Engine::snapshot(opts, top);
        let mut out = Vec::new();
        for r in rungs {
            let o = self.evaluate_with(g, target, *r, opts, cancel, &snap);
            let stop = o.result.is_err();
            out.push(o);
            if stop {
                break;
            }
        }
        out
    }

    fn regions_with(
        &self,
        g: &GraphSnapshot,
        target: &PortRef,
        regions: &[Region],
        opts: &EvalOpts,
        cancel: &CancelToken,
        snap: &BackendSnapshot,
    ) -> BatchOutcome {
        let t0 = Instant::now();
        let mut report = EvalReport::default();
        let mut exec = ExecStats::default();
        for _ in 0..=MAX_REPLANS {
            let mut plans = Vec::with_capacity(regions.len());
            for r in regions {
                match self.engine.plan_with(g, target, *r, opts, snap) {
                    Ok(p) => plans.push(Arc::new(p)),
                    Err(e) => {
                        let mut out = BatchOutcome::failed(regions.len(), e);
                        out.report = report;
                        out.exec = exec;
                        out.report.total = t0.elapsed();
                        return out;
                    }
                }
            }
            match self.run_batch(plans, opts, cancel, snap, &mut report, &mut exec) {
                BatchRun::Done(results) => {
                    report.total = t0.elapsed();
                    return BatchOutcome {
                        results,
                        report,
                        exec,
                    };
                }
                BatchRun::Replan => report.replans += 1,
            }
        }
        let mut out = BatchOutcome::failed(
            regions.len(),
            EvalError::Node {
                node: target.node,
                error: NodeError::Failed("too many GPU re-plans".into()),
            },
        );
        out.report = report;
        out.exec = exec;
        out.report.total = t0.elapsed();
        out
    }

    /// Execute one plan once (like `Engine::execute`): a failed GPU attempt ends the request with
    /// an error asking for a re-plan.
    pub fn execute(&self, plan: &Plan, opts: &EvalOpts, cancel: &CancelToken) -> ExecOutcome {
        self.execute_batch(std::slice::from_ref(plan), opts, cancel)
            .single()
    }

    /// Execute several plans once as one job graph (steps with equal key and node are shared).
    pub fn execute_batch(
        &self,
        plans: &[Plan],
        opts: &EvalOpts,
        cancel: &CancelToken,
    ) -> BatchOutcome {
        let t0 = Instant::now();
        let Some(largest) = plans
            .iter()
            .map(|p| p.region)
            .max_by_key(|r| r.pixel_count())
        else {
            return BatchOutcome::failed(0, EvalError::Cancelled);
        };
        let snap = Engine::snapshot(opts, largest);
        if on_pool_thread() {
            let mut out = BatchOutcome {
                results: Vec::new(),
                report: EvalReport::default(),
                exec: ExecStats {
                    sequential: true,
                    ..ExecStats::default()
                },
            };
            for p in plans {
                let o = self.engine.execute(p, opts, cancel);
                merge_report(&mut out.report, o.report);
                out.results.push(o.result);
            }
            return out;
        }
        let mut report = EvalReport::default();
        let mut exec = ExecStats::default();
        let arcs = plans.iter().cloned().map(Arc::new).collect();
        let results = match self.run_batch(arcs, opts, cancel, &snap, &mut report, &mut exec) {
            BatchRun::Done(r) => r,
            BatchRun::Replan => {
                report.replans += 1;
                plans
                    .iter()
                    .map(|p| {
                        Err(EvalError::Node {
                            node: p.steps.get(p.target).map_or(NodeId(0), |s| s.node),
                            error: NodeError::Failed(REPLAN_MESSAGE.into()),
                        })
                    })
                    .collect()
            }
        };
        report.total = t0.elapsed();
        BatchOutcome {
            results,
            report,
            exec,
        }
    }

    /// Run another job graph (light-map and bake requests of the app) on the same evaluation
    /// pool and memory gate. `gpu_lane` attaches the GPU lane for [`Lane::Gpu`] jobs. Call it on
    /// a coordinator thread.
    pub fn run_jobs<O: Send + Sync + 'static>(
        &self,
        threads: Option<u32>,
        graph: JobGraph<O>,
        cancel: Arc<dyn CancelFlag>,
        gpu_lane: bool,
    ) -> Result<RunReport<O>, RunFailure> {
        let n = threads.unwrap_or_else(available_cores).max(1);
        let fail = |e: EvalError| RunFailure {
            error: SchedError::Spawn(e.to_string()),
            stats: SchedStats::default(),
        };
        let pool = self.engine.pool(n).map_err(fail)?;
        let lane = if gpu_lane {
            Some(self.gpu_lane().map_err(fail)?)
        } else {
            None
        };
        let gate = Arc::new(MemoryGate::new(self.engine.cache().clone()));
        let mut s = Scheduler::new(&*pool, gate, SchedConfig::for_threads(n));
        if let Some(l) = lane.as_deref() {
            s = s.with_gpu_lane(l);
        }
        s.run(graph, cancel)
    }

    /// One run of a batch of plans on the scheduler. An error before or after the run fails
    /// every plan with it.
    fn run_batch(
        &self,
        plans: Vec<Arc<Plan>>,
        opts: &EvalOpts,
        cancel: &CancelToken,
        snap: &BackendSnapshot,
        report: &mut EvalReport,
        exec: &mut ExecStats,
    ) -> BatchRun {
        let _work = self.engine.cache().work();
        let plan_count = plans.len();
        exec.backends = backends_by_node(plans.iter().map(|p| p.as_ref()));
        collect_notices(&plans, report);
        self.try_run_batch(plans, opts, cancel, snap, report, exec)
            .unwrap_or_else(|e| BatchRun::Done((0..plan_count).map(|_| Err(e.clone())).collect()))
    }

    /// The steps of [`ParallelExecutor::run_batch`]: merge the plans into units, pull pass,
    /// job graph with one sink per plan, scheduler run, records and results.
    fn try_run_batch(
        &self,
        plans: Vec<Arc<Plan>>,
        opts: &EvalOpts,
        cancel: &CancelToken,
        snap: &BackendSnapshot,
        report: &mut EvalReport,
        exec: &mut ExecStats,
    ) -> Result<BatchRun, EvalError> {
        check_prepare_not_on_gpu(&plans)?;
        let UnitTable { units, targets } = merge_units(&plans)?;
        let unit_count = units.len();
        let step_of = |u: usize| -> &Step { &plans[units[u].plan].steps[units[u].local] };
        let use_cache = !opts.bypass_cache;
        let cache = self.engine.cache().clone();
        let (needed, pinned) = pull_pass(
            unit_count,
            targets.iter().flatten().copied(),
            |u| units[u].store.then_some(step_of(u).key),
            |u| units[u].deps.clone(),
            &cache,
            use_cache,
        );
        let mut pre_pins: Vec<Option<PrePin>> = pinned
            .into_iter()
            .map(|key| {
                key.map(|key| PrePin {
                    cache: cache.clone(),
                    key: Some(key),
                })
            })
            .collect();
        let lanes: Vec<Lane> = (0..unit_count).map(|u| lane_of(step_of(u))).collect();
        let bytes: Vec<JobBytes> = (0..unit_count)
            .map(|u| {
                let st = step_of(u);
                job_bytes(self.engine.registry().spec(&st.type_id), st)
            })
            .collect();
        let any_gpu =
            (0..unit_count).any(|u| needed[u] && pre_pins[u].is_none() && lanes[u] == Lane::Gpu);
        let lane = if any_gpu {
            Some(self.gpu_lane()?)
        } else {
            None
        };
        let progress = opts.progress.as_ref().map(|hook| {
            let runs = (0..unit_count).filter(|u| needed[*u] && pre_pins[*u].is_none());
            hook.begin(runs.map(step_of))
        });
        let threads = Self::threads_for(opts);
        exec.threads = threads;
        let pool = self.engine.pool(threads)?;
        let headroom = (0..unit_count)
            .filter(|u| needed[*u])
            .map(|u| bytes[u].total())
            .max()
            .unwrap_or(0);
        // All results that the run reads are pinned now.
        let held = (cache.budget().used()).saturating_sub(cache.unpinned_bytes());
        let gate = MemoryGate::new(cache.clone()).less(held);
        let gate = gate.with_headroom(headroom);
        let shared = Arc::new(Shared {
            gate: gate.clone(),
            engine: self.engine.clone(),
            plans: plans.clone(),
            units,
            opts: opts.clone(),
            cancel: cancel.clone(),
            snap: snap.clone(),
            use_cache,
            progress,
            t0: Instant::now(),
            rec: Mutex::new(Records {
                units: (0..unit_count).map(|_| None).collect(),
                ..Records::default()
            }),
        });
        let (mut graph, job_of) = build_job_graph(&shared, &needed, &mut pre_pins, &lanes, &bytes)?;
        let sink_of = add_sinks(&mut graph, &plans, &targets, &job_of)?;
        drop(pre_pins);
        // Run.
        let gate = Arc::new(gate);
        let run = {
            let mut s = Scheduler::new(&*pool, gate.clone(), SchedConfig::for_threads(threads));
            if let Some(l) = lane.as_deref() {
                s = s.with_gpu_lane(l);
            }
            s.run(graph, Arc::new(cancel.clone()))
        };
        exec.peak_reserved = gate.peak();
        let (sinks, failure) = sink_results(run, &sink_of, exec);
        // Merge the records in step order (the same order as the reference executor).
        let rec = std::mem::take(&mut *lock_unpoisoned(&shared.rec));
        exec.gpu_jobs += rec.gpu_jobs;
        let errors = merge_records(&shared, rec.units, &needed, failure.is_some(), report, exec);
        report.gpu_notices.extend(rec.gpu_notices);
        if rec.replan {
            discard_tainted_gpu_entries(&shared, &rec.inserted, &cache, report, exec);
            return Ok(BatchRun::Replan);
        }
        if let Some((node, error)) = rec.strict {
            return Err(EvalError::Gpu { node, error });
        }
        if let Some(f) = failure {
            return Err(scheduler_error(f, &plans));
        }
        Ok(BatchRun::Done(results_from_sinks(&plans, &sinks, &errors)))
    }
}

/// The units of a batch: the plans' steps merged, and the unit of each plan's target.
struct UnitTable {
    units: Vec<Unit>,
    targets: Vec<Option<usize>>,
}

/// The output a sink job keeps: the target's port, or the failed node (`None`: no output).
type SinkResult = Result<Data, Option<NodeId>>;

/// Add the notices of every plan to `report`, once each.
fn collect_notices(plans: &[Arc<Plan>], report: &mut EvalReport) {
    for p in plans {
        for n in &p.notices {
            if !report.notices.contains(n) {
                report.notices.push(n.clone());
            }
        }
    }
}

/// The structure rule: nothing a `prepare` reads goes to the GPU.
fn check_prepare_not_on_gpu(plans: &[Arc<Plan>]) -> Result<(), EvalError> {
    for p in plans {
        if let Some(bad) = context_closure(p)
            .into_iter()
            .find(|i| p.steps.get(*i).is_some_and(|s| s.backend.is_gpu()))
        {
            return Err(EvalError::Node {
                node: p.steps[bad].node,
                error: NodeError::Contract(
                    "a prepare step or one of its inputs was planned on the GPU".into(),
                ),
            });
        }
    }
    Ok(())
}

/// Merge the plans into units: steps with equal cache key and node are one unit.
fn merge_units(plans: &[Arc<Plan>]) -> Result<UnitTable, EvalError> {
    let mut units: Vec<Unit> = Vec::new();
    let mut by_key: HashMap<(CacheKey, NodeId), usize> = HashMap::new();
    let mut targets = Vec::with_capacity(plans.len());
    for (pi, p) in plans.iter().enumerate() {
        // The unit of each step of this plan.
        let mut unit_of: Vec<usize> = Vec::with_capacity(p.steps.len());
        for (i, st) in p.steps.iter().enumerate() {
            if let Some(&u) = by_key.get(&(st.key, st.node)) {
                units[u].store |= st.store;
                unit_of.push(u);
                continue;
            }
            let deps = st
                .deps()
                .into_iter()
                .map(|d| unit_of.get(d).copied())
                .collect::<Option<Vec<usize>>>()
                .ok_or_else(|| EvalError::Node {
                    node: st.node,
                    error: NodeError::Contract("plan steps are not in dependency order".into()),
                })?;
            let u = units.len();
            units.push(Unit {
                plan: pi,
                local: i,
                deps,
                store: st.store,
            });
            by_key.insert((st.key, st.node), u);
            unit_of.push(u);
        }
        targets.push(unit_of.get(p.target).copied());
    }
    Ok(UnitTable { units, targets })
}

/// The lane of a step: GPU evals go to the GPU lane, everything else to the pool.
fn lane_of(st: &Step) -> Lane {
    if st.backend.is_gpu() && st.kind == StepKind::Eval {
        Lane::Gpu
    } else {
        Lane::Pool
    }
}

/// One job for each needed unit: a pre-pinned cache hit reads no inputs; any other unit computes
/// from the jobs of its deps. Returns the graph and the job of each unit.
fn build_job_graph(
    shared: &Arc<Shared>,
    needed: &[bool],
    pre_pins: &mut [Option<PrePin>],
    lanes: &[Lane],
    bytes: &[JobBytes],
) -> Result<(JobGraph<StepOut>, Vec<Option<usize>>), EvalError> {
    let unit_count = shared.units.len();
    let mut graph: JobGraph<StepOut> = JobGraph::new();
    let mut job_of: Vec<Option<usize>> = vec![None; unit_count];
    for u in 0..unit_count {
        if !needed[u] {
            continue;
        }
        let lane = lanes[u];
        let job_shared = shared.clone();
        let spec = match pre_pins[u].take() {
            Some(mut pin) => {
                JobSpec::new(move |_ctx: &JobCtx<StepOut>| job_shared.hit(u, &mut pin, Lane::Pool))
            }
            None => {
                let deps = shared.units[u]
                    .deps
                    .iter()
                    .map(|d| job_of[*d])
                    .collect::<Option<Vec<usize>>>()
                    .ok_or_else(|| EvalError::Node {
                        node: shared.step(u).node,
                        error: NodeError::Failed("an input step was not scheduled".into()),
                    })?;
                JobSpec::new(move |ctx: &JobCtx<StepOut>| job_shared.compute(u, ctx.inputs(), lane))
                    .deps(deps)
                    .bytes(bytes[u])
                    .lane(lane)
            }
        };
        let job = graph
            .add(spec)
            .map_err(|e| EvalError::Threads(e.to_string()))?;
        job_of[u] = Some(job);
    }
    Ok((graph, job_of))
}

/// One sink job per plan: it keeps the target output after its producer is unpinned. Returns the
/// sink of each plan (`None` when its target has no job).
fn add_sinks(
    graph: &mut JobGraph<StepOut>,
    plans: &[Arc<Plan>],
    targets: &[Option<usize>],
    job_of: &[Option<usize>],
) -> Result<Vec<Option<usize>>, EvalError> {
    let mut sink_of: Vec<Option<usize>> = Vec::with_capacity(plans.len());
    for (pi, t) in targets.iter().enumerate() {
        let Some(j) = t.and_then(|u| job_of[u]) else {
            sink_of.push(None);
            continue;
        };
        let port = plans[pi].port.clone();
        let spec = JobSpec::new(move |ctx: &JobCtx<StepOut>| {
            let out = match ctx.inputs().first().map(|o| o.as_ref()) {
                Some(StepOut::Value(h)) => h
                    .value
                    .as_outputs()
                    .and_then(|o| o.get(&port))
                    .cloned()
                    .ok_or(None),
                Some(StepOut::Failed(n)) => Err(Some(*n)),
                _ => Err(None),
            };
            Ok(StepOut::Sink(out))
        })
        .deps([j]);
        let sink = graph
            .add(spec)
            .map_err(|e| EvalError::Threads(e.to_string()))?;
        sink_of.push(Some(sink));
    }
    Ok(sink_of)
}

/// The outputs of the sinks after a scheduler run, or the run's error. Every other output is
/// released here.
fn sink_results(
    run: Result<RunReport<StepOut>, RunFailure>,
    sink_of: &[Option<usize>],
    exec: &mut ExecStats,
) -> (Vec<Option<SinkResult>>, Option<SchedError>) {
    match run {
        Ok(r) => {
            exec.sched = r.stats;
            let sinks = sink_of
                .iter()
                .map(|s| {
                    s.and_then(|j| r.outputs.get(j).cloned().flatten())
                        .and_then(|o| match o.as_ref() {
                            StepOut::Sink(v) => Some(v.clone()),
                            _ => None,
                        })
                })
                .collect();
            (sinks, None)
        }
        Err(f) => {
            exec.sched = f.stats;
            (Vec::new(), Some(f.error))
        }
    }
}

/// Merge the record of each unit into the report and stats, in unit order. A unit with no record
/// was not needed (a cache hit of the pull pass) or did not run before a failed run ended.
/// Returns the first error of each failed node.
fn merge_records(
    shared: &Shared,
    records: Vec<Option<UnitRecord>>,
    needed: &[bool],
    run_failed: bool,
    report: &mut EvalReport,
    exec: &mut ExecStats,
) -> BTreeMap<NodeId, NodeError> {
    let mut errors: BTreeMap<NodeId, NodeError> = BTreeMap::new();
    for u in 0..records.len() {
        let step = shared.step(u);
        if matches!(step.kind, StepKind::Eval) {
            report.note_px(step.node, step.region.px);
        }
    }
    for (u, r) in records.into_iter().enumerate() {
        let node = shared.step(u).node;
        if !needed[u] {
            report.set_status(node, NodeStatus::Cached);
            continue;
        }
        let Some(r) = r else {
            if run_failed {
                report.set_status(node, NodeStatus::Cancelled);
            }
            continue;
        };
        match r.error {
            Some(e) => {
                report.set_failed(node, e.clone(), shared.step(u).region);
                errors.entry(node).or_insert(e);
            }
            None => report.set_status(node, r.status),
        }
        if let Some(t) = r.timing {
            report.timings.push(t);
        }
        if let Some(s) = r.span {
            exec.spans.push(s);
        }
        if r.computed {
            report.computed += 1;
        }
        if r.hit {
            report.cache_hits += 1;
            if shared.step(u).backend.is_gpu() {
                report.gpu_cache_hits += 1;
            }
        }
        merge_report(report, r.local);
    }
    errors
}

/// After a failed GPU attempt: discard what this run stored for the failed kernels' steps and
/// every step after them. GPU-made tiles of a failed request are never used.
fn discard_tainted_gpu_entries(
    shared: &Shared,
    inserted: &[(usize, CacheKey)],
    cache: &Cache,
    report: &EvalReport,
    exec: &mut ExecStats,
) {
    let failed: BTreeSet<&str> = report
        .gpu_notices
        .iter()
        .map(|n| n.type_id.as_str())
        .collect();
    let unit_count = shared.units.len();
    let mut tainted = vec![false; unit_count];
    for u in 0..unit_count {
        let st = shared.step(u);
        tainted[u] = (st.backend.is_gpu() && failed.contains(st.type_id.as_str()))
            || shared.units[u].deps.iter().any(|d| tainted[*d]);
    }
    for (u, key) in inserted {
        if tainted[*u] && cache.remove(key).is_some() {
            exec.discarded_gpu_entries += 1;
        }
    }
}

/// The error of a scheduler run that failed: cancelled, or a failure of the first plan's target.
fn scheduler_error(f: SchedError, plans: &[Arc<Plan>]) -> EvalError {
    match f {
        SchedError::Cancelled => EvalError::Cancelled,
        other => EvalError::Node {
            node: plans
                .first()
                .and_then(|p| p.steps.get(p.target))
                .map_or(NodeId(0), |s| s.node),
            error: NodeError::Failed(other.to_string()),
        },
    }
}

/// The result of each plan from its sink: the target output, or the target's error.
fn results_from_sinks(
    plans: &[Arc<Plan>],
    sinks: &[Option<SinkResult>],
    errors: &BTreeMap<NodeId, NodeError>,
) -> Vec<Result<Data, EvalError>> {
    plans
        .iter()
        .enumerate()
        .map(|(pi, p)| {
            let target_node = p.steps.get(p.target).map_or(NodeId(0), |s| s.node);
            match sinks.get(pi).cloned().flatten() {
                Some(Ok(d)) => Ok(d),
                Some(Err(Some(origin))) => Err(target_error(target_node, origin, errors)),
                _ => Err(EvalError::NoOutput {
                    node: target_node,
                    port: p.port.clone(),
                }),
            }
        })
        .collect()
}

/// Add the warnings, stats and notices of `from` to `into` (statuses merge, counters add).
fn merge_report(into: &mut EvalReport, mut from: EvalReport) {
    into.merge_warnings(&mut from);
    for (n, s) in from.status {
        into.set_status(n, s);
    }
    into.merge_failures(from.failures);
    into.timings.extend(from.timings);
    for n in from.notices {
        if !into.notices.contains(&n) {
            into.notices.push(n);
        }
    }
    into.gpu_notices.extend(from.gpu_notices);
    into.stats.extend(from.stats);
    into.computed += from.computed;
    into.cache_hits += from.cache_hits;
    into.gpu_cache_hits += from.gpu_cache_hits;
    into.replans += from.replans;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::LevelInfo;
    use crate::data::PortKind;
    use crate::eval::backend::BackendDecision;
    use crate::eval::budget::Budget;
    use crate::eval::engine::{InputBinding, SourceRef};
    use crate::params::Params;
    use crate::registry::Registry;
    use crate::spec::{InputSpec, NodeCost, OutputSpec};

    static SPEC: NodeSpec = NodeSpec {
        inputs: &[InputSpec::new("a", "A", PortKind::Height)],
        outputs: &[
            OutputSpec::new("height", "Height", PortKind::Height),
            OutputSpec::new("color", "Color", PortKind::Color),
            OutputSpec::new("path", "Path", PortKind::Path),
        ],
        cost: NodeCost {
            ns_per_px: 1.0,
            mem_layers: 3,
        },
        ..NodeSpec::new("t.e", "E", "t")
    };

    fn step(kind: StepKind, region: Region, inputs: Vec<InputBinding>) -> Step {
        Step {
            key: CacheKey([0; 32]),
            node: NodeId(0),
            type_id: "t.e".into(),
            impl_version: 1,
            kind,
            region,
            params: Params::default(),
            inputs,
            coarse: Vec::new(),
            global: None,
            parent: None,
            level: LevelInfo::FINAL,
            mask: None,
            strength: 1.0,
            adjust: None,
            backend: BackendDecision {
                tag: BackendTag::Cpu,
                cpu_reason: None,
            },
            store: true,
        }
    }

    #[test]
    fn layer_bytes_counts_channels_and_layers() {
        let r = Region::on_grid(1.0, 0, 0, 10, 20);
        assert_eq!(layer_bytes(&r, 1, 1), 800);
        assert_eq!(layer_bytes(&r, 4, 3), 9600);
        assert_eq!(layer_bytes(&r, 4, 0), 0);
    }

    #[test]
    fn job_bytes_by_kind() {
        let r = Region::on_grid(1.0, 0, 0, 10, 10);
        let padded = Region::on_grid(1.0, -2, -2, 14, 14);
        let bind = InputBinding {
            input: "a".into(),
            region: padded,
            sources: vec![SourceRef {
                step: 0,
                port: "height".into(),
            }],
            slots: vec![0],
        };
        // Outputs: height (1 ch) + color (4 ch) on the region; the path output has no bytes.
        // Scratch: 3 layers x 4 channels (widest output) on the padded region.
        let e = job_bytes(Some(&SPEC), &step(StepKind::Eval, r, vec![bind.clone()]));
        assert_eq!(e.output, 100 * 4 * 5);
        assert_eq!(e.scratch, 196 * 4 * 4 * 3);
        let p = job_bytes(Some(&SPEC), &step(StepKind::Prepare, r, vec![bind]));
        assert_eq!(p.output, 0);
        assert_eq!(p.scratch, 196 * 4 * 4 * 3);
        let b = job_bytes(Some(&SPEC), &step(StepKind::Bypass, r, Vec::new()));
        assert_eq!(b, JobBytes::new(2000, 0));
        let i = job_bytes(
            Some(&SPEC),
            &step(
                StepKind::Invalid(NodeError::Failed("x".into())),
                r,
                Vec::new(),
            ),
        );
        assert_eq!(i, JobBytes::default());
        assert_eq!(
            job_bytes(None, &step(StepKind::Eval, r, Vec::new())),
            JobBytes::default()
        );
    }

    #[test]
    fn spans_overlap_only_when_they_share_time() {
        let s = |a: u64, b: u64| ExecSpan {
            unit: 0,
            plan: 0,
            step: 0,
            node: NodeId(0),
            what: "eval",
            lane: Lane::Pool,
            thread: String::new(),
            cached: false,
            start: Duration::from_millis(a),
            end: Duration::from_millis(b),
        };
        assert!(s(0, 10).overlaps(&s(5, 15)));
        assert!(s(5, 15).overlaps(&s(0, 10)));
        assert!(!s(0, 10).overlaps(&s(10, 20)));
        assert!(s(0, 30).overlaps(&s(10, 20)));
    }

    #[test]
    fn context_closure_and_backends_by_node() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let src = |i: usize| InputBinding {
            input: "a".into(),
            region: r,
            sources: vec![SourceRef {
                step: i,
                port: "height".into(),
            }],
            slots: vec![0],
        };
        let mut s0 = step(StepKind::Eval, r, Vec::new());
        s0.node = NodeId(1);
        let mut s1 = step(StepKind::Prepare, r, vec![src(0)]);
        s1.node = NodeId(2);
        let mut s2 = step(StepKind::Eval, r, vec![src(0)]);
        s2.node = NodeId(2);
        s2.global = Some(1);
        s2.backend.tag = BackendTag::Gpu {
            kernel_version: 1,
            device: 7,
        };
        let plan = Plan {
            steps: vec![s0, s1, s2],
            target: 2,
            port: "height".into(),
            region: r,
            notices: Vec::new(),
            fused: Vec::new(),
            roots: Vec::new(),
        };
        assert_eq!(context_closure(&plan), BTreeSet::from([0, 1]));
        let b = backends_by_node([&plan]);
        assert_eq!(b[&NodeId(1)].len(), 1);
        assert_eq!(b[&NodeId(2)].len(), 2);
    }

    #[test]
    fn memory_gate_reserves_up_to_its_limit_and_evicts() {
        let budget = Budget::new(1000);
        let cache = Arc::new(Cache::new(budget.clone()));
        // An unpinned entry of 800 bytes fills most of the budget.
        let mut o = crate::eval::cache::Outputs::new();
        o.insert(
            "h".into(),
            Data::from(crate::field::Field::new(
                crate::field::FieldKind::Height,
                Region::on_grid(1.0, 0, 0, 10, 20),
            )),
        );
        let key = CacheKey([0; 32]);
        assert!(cache.insert(key, CacheValue::Outputs(Arc::new(o))));
        assert_eq!(budget.used(), 800);
        let gate = MemoryGate::new(cache.clone());
        assert_eq!(gate.limit(), 1000);
        let a = gate.try_reserve(600).unwrap();
        // Room was made in the real budget: the entry is gone.
        assert!(!cache.contains(&key));
        assert!(gate.try_reserve(600).is_none());
        let b = gate.force_reserve(600);
        assert_eq!(gate.reserved(), 1200);
        drop((a, b));
        assert_eq!(gate.reserved(), 0);
        assert_eq!(gate.peak(), 1200);
        let g2 = MemoryGate::with_limit(10, cache.clone());
        assert!(g2.try_reserve(11).is_none());
        // What is held for the whole run counts too.
        let held = MemoryGate::with_limit(100, cache.clone()).less(70);
        assert!(held.try_reserve(31).is_none());
        assert!(held.try_reserve(30).is_some());
        // Headroom: small jobs leave room for the largest one.
        let g3 = MemoryGate::with_limit(100, cache.clone()).with_headroom(40);
        assert_eq!(g3.headroom(), 40);
        let a = g3.try_reserve(30).unwrap();
        let b = g3.try_reserve(35).unwrap();
        assert!(g3.try_reserve(1).is_none(), "65 + max(1, 40) > 100");
        assert!(g3.try_reserve(40).is_none());
        let big = g3.try_reserve(35).is_none();
        assert!(big);
        drop(b);
        let big = g3.try_reserve(40).unwrap();
        drop((a, big));
        assert_eq!(
            MemoryGate::with_limit(10, cache)
                .with_headroom(50)
                .headroom(),
            10
        );
    }

    #[test]
    fn threads_for_options() {
        let o = EvalOpts {
            threads: Some(3),
            ..EvalOpts::default()
        };
        assert_eq!(ParallelExecutor::threads_for(&o), 3);
        let o = EvalOpts {
            threads: Some(0),
            ..EvalOpts::default()
        };
        assert_eq!(ParallelExecutor::threads_for(&o), 1);
        assert!(ParallelExecutor::threads_for(&EvalOpts::default()) >= 1);
        let e = ParallelExecutor::new(Arc::new(Engine::new(
            Arc::new(Registry::new()),
            Budget::new(1 << 20),
        )));
        assert!(format!("{e:?}").contains("ParallelExecutor"));
        assert_eq!(e.engine().budget().limit(), 1 << 20);
    }
}
