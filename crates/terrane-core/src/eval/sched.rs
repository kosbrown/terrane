//! Job scheduler (plan 2.9: "Four levels of parallel work", "No over-subscription", "Memory with
//! parallel jobs"). Owner: MT1b.
//!
//! A generic job graph runs on the evaluation pool. The rules:
//!
//! - A job starts when all its inputs are done ([`ReadyCounter`]). Ready pool jobs start with a
//!   spawn into the pool; no job ever waits for another job, so a pool thread never blocks on a
//!   result below it on its own stack.
//! - At most T pool jobs are started at one time ([`RunTokens`]), whatever the memory allows.
//! - Before it starts, a job reserves the bytes of its output and its scratch through
//!   [`Reserve`] (E1's `Budget` implements it; [`ByteBudget`] is the counting implementation used
//!   by tests). Its inputs are already pinned by their producers. A job that does not fit waits;
//!   when nothing runs, the best ready job starts anyway ("one job always runs").
//! - An output stays pinned until its last consumer has finished (consumer reference count), then
//!   it is unpinned: the scheduler drops its reservation and hands it to the unpin hook (the
//!   cache). Outputs of sinks (jobs without consumers) are returned in the [`RunReport`].
//! - Ready jobs are ordered depth-first: first the job whose finish frees the most pinned bytes,
//!   then the deepest job, then the lowest id.
//! - Tile jobs also enter the tile window ([`TileWindow`]). A tile job may take its
//!   [`WindowTicket`] and hand it to the IO write of its bytes, so pending writes count in the
//!   window and a slow disk slows the start of new tiles without blocking a pool thread.
//! - GPU lane jobs run one at a time on the [`GpuLane`] thread and take no pool run token.
//! - Cancel: a [`CancelFlag`] is polled by jobs ([`JobCtx::cancelled`]); once it is set no new
//!   job starts and the run ends when the running jobs have stopped.
//! - A debug counter measures how deep pool jobs nest on one stack (a job waiting inside an
//!   `ops::par` call can steal another job): [`SchedStats::max_nesting`].
//!
//! The concurrent primitives are generic over [`Atomic64`] / [`AtomicFlag`], so the `loom`
//! models in `tests/sched_loom.rs` can check them with loom's atomics without a `cfg(loom)` build
//! of the whole crate.

use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{JoinHandle, ThreadId};
use std::time::Duration;

use crossbeam_channel::{RecvTimeoutError, Sender, unbounded};

use super::threads::EvalPool;

/// Index of a job in its [`JobGraph`] (the order of [`JobGraph::add`]).
pub type JobId = usize;

/// The nesting depth of stolen jobs that the stress test accepts (plan 2.9).
pub const MAX_NESTING: u32 = 4;

/// Name of the GPU lane thread (plan 2.9 thread table).
pub const GPU_LANE_NAME: &str = "terrane-gpu";

/// How often the coordinator looks at the cancel flag when no event arrives.
const COORD_POLL: Duration = Duration::from_millis(5);

/// A task handed to the pool or the GPU lane.
pub type Task = Box<dyn FnOnce() + Send + 'static>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---------------------------------------------------------------------------------------------
// Atomic abstraction (so loom can check the primitives)
// ---------------------------------------------------------------------------------------------

/// The 64-bit atomic operations the primitives use. Implemented for `std`'s `AtomicU64`; the
/// loom models implement it for a newtype over loom's `AtomicU64`.
pub trait Atomic64: Send + Sync {
    /// A new atomic holding `v`.
    fn new(v: u64) -> Self
    where
        Self: Sized;
    /// Atomic load.
    fn load(&self, order: Ordering) -> u64;
    /// Atomic add; returns the previous value (wrapping).
    fn fetch_add(&self, v: u64, order: Ordering) -> u64;
    /// Atomic subtract; returns the previous value (wrapping).
    fn fetch_sub(&self, v: u64, order: Ordering) -> u64;
    /// Weak compare-exchange.
    fn compare_exchange_weak(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64>;

    /// Raises the value to at least `v` (a high-water mark); returns the value before.
    fn raise_to(&self, v: u64) -> u64 {
        let mut cur = self.load(Ordering::Relaxed);
        while cur < v {
            match self.compare_exchange_weak(cur, v, Ordering::AcqRel, Ordering::Relaxed) {
                Ok(_) => return cur,
                Err(now) => cur = now,
            }
        }
        cur
    }
}

impl Atomic64 for AtomicU64 {
    fn new(v: u64) -> Self {
        AtomicU64::new(v)
    }
    fn load(&self, order: Ordering) -> u64 {
        AtomicU64::load(self, order)
    }
    fn fetch_add(&self, v: u64, order: Ordering) -> u64 {
        AtomicU64::fetch_add(self, v, order)
    }
    fn fetch_sub(&self, v: u64, order: Ordering) -> u64 {
        AtomicU64::fetch_sub(self, v, order)
    }
    fn compare_exchange_weak(
        &self,
        current: u64,
        new: u64,
        success: Ordering,
        failure: Ordering,
    ) -> Result<u64, u64> {
        AtomicU64::compare_exchange_weak(self, current, new, success, failure)
    }
}

/// The boolean atomic operations [`AtomicCancel`] uses.
pub trait AtomicFlag: Send + Sync {
    /// A new flag holding `v`.
    fn new(v: bool) -> Self
    where
        Self: Sized;
    /// Atomic load.
    fn load(&self, order: Ordering) -> bool;
    /// Atomic store.
    fn store(&self, v: bool, order: Ordering);
}

impl AtomicFlag for AtomicBool {
    fn new(v: bool) -> Self {
        AtomicBool::new(v)
    }
    fn load(&self, order: Ordering) -> bool {
        AtomicBool::load(self, order)
    }
    fn store(&self, v: bool, order: Ordering) {
        AtomicBool::store(self, v, order)
    }
}

// ---------------------------------------------------------------------------------------------
// Primitives
// ---------------------------------------------------------------------------------------------

/// A countdown that reports "ready" exactly once. Used for the inputs of a job that are not done
/// yet, and for the consumers of an output that have not finished yet.
///
/// Memory order: everything a thread wrote before its [`ReadyCounter::complete_one`] is visible
/// to the thread that gets `true` (release on every decrement, acquire on the last).
#[derive(Debug)]
pub struct ReadyCounter<A: Atomic64 = AtomicU64> {
    left: A,
}

impl<A: Atomic64> ReadyCounter<A> {
    /// A counter waiting for `n` completions; `n = 0` is ready at once.
    pub fn new(n: u64) -> Self {
        Self { left: A::new(n) }
    }

    /// Counts one completion. Returns `true` for the call that brings the counter to zero, and
    /// only for that one. Extra calls on a ready counter return `false` and change nothing.
    pub fn complete_one(&self) -> bool {
        let mut cur = self.left.load(Ordering::Relaxed);
        loop {
            if cur == 0 {
                return false;
            }
            match self
                .left
                .compare_exchange_weak(cur, cur - 1, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return cur == 1,
                Err(now) => cur = now,
            }
        }
    }

    /// Completions still missing.
    pub fn left(&self) -> u64 {
        self.left.load(Ordering::Acquire)
    }

    /// `true` when no completion is missing.
    pub fn is_ready(&self) -> bool {
        self.left() == 0
    }
}

/// A counter bounded by a capacity: the shared core of [`RunTokens`] and [`TileWindow`].
#[derive(Debug)]
struct Bounded<A: Atomic64> {
    cap: u64,
    used: A,
    high: A,
}

impl<A: Atomic64> Bounded<A> {
    fn new(cap: u64) -> Self {
        Self {
            cap: cap.max(1),
            used: A::new(0),
            high: A::new(0),
        }
    }

    fn try_acquire(&self) -> bool {
        let mut cur = self.used.load(Ordering::Relaxed);
        loop {
            if cur >= self.cap {
                return false;
            }
            match self
                .used
                .compare_exchange_weak(cur, cur + 1, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => {
                    self.high.raise_to(cur + 1);
                    return true;
                }
                Err(now) => cur = now,
            }
        }
    }

    fn release(&self) -> bool {
        let mut cur = self.used.load(Ordering::Relaxed);
        loop {
            if cur == 0 {
                return false;
            }
            match self
                .used
                .compare_exchange_weak(cur, cur - 1, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => return true,
                Err(now) => cur = now,
            }
        }
    }

    fn used(&self) -> u64 {
        self.used.load(Ordering::Acquire)
    }

    fn high(&self) -> u64 {
        self.high.load(Ordering::Acquire)
    }
}

/// T run tokens: at most T pool jobs are started at one time (plan 2.9).
#[derive(Debug)]
pub struct RunTokens<A: Atomic64 = AtomicU64> {
    inner: Bounded<A>,
}

impl<A: Atomic64> RunTokens<A> {
    /// `t` tokens (0 counts as 1).
    pub fn new(t: u64) -> Self {
        Self {
            inner: Bounded::new(t),
        }
    }
    /// Takes a token if one is free.
    pub fn try_acquire(&self) -> bool {
        self.inner.try_acquire()
    }
    /// Gives a token back. Returns `false` (and changes nothing) if none was taken.
    pub fn release(&self) -> bool {
        self.inner.release()
    }
    /// Tokens taken now.
    pub fn in_use(&self) -> u64 {
        self.inner.used()
    }
    /// The number of tokens.
    pub fn capacity(&self) -> u64 {
        self.inner.cap
    }
    /// The most tokens ever taken at one time.
    pub fn high_water(&self) -> u64 {
        self.inner.high()
    }
}

/// The tile window: tiles in flight, counting tiles being computed and tiles whose bytes wait for
/// their IO write (plan 2.9).
#[derive(Debug)]
pub struct TileWindow<A: Atomic64 = AtomicU64> {
    inner: Bounded<A>,
}

impl<A: Atomic64> TileWindow<A> {
    /// A window of `cap` tiles (0 counts as 1).
    pub fn new(cap: u64) -> Self {
        Self {
            inner: Bounded::new(cap),
        }
    }
    /// Lets one more tile in if the window has room.
    pub fn try_enter(&self) -> bool {
        self.inner.try_acquire()
    }
    /// One tile leaves (its write is done). Returns `false` if the window was empty.
    pub fn leave(&self) -> bool {
        self.inner.release()
    }
    /// Tiles in flight now.
    pub fn in_flight(&self) -> u64 {
        self.inner.used()
    }
    /// The size of the window.
    pub fn capacity(&self) -> u64 {
        self.inner.cap
    }
    /// The most tiles ever in flight at one time.
    pub fn high_water(&self) -> u64 {
        self.inner.high()
    }
}

// ---------------------------------------------------------------------------------------------
// Reserve and CancelFlag
// ---------------------------------------------------------------------------------------------

/// Memory reservation (plan 2.9). E1's `Budget` implements it. Dropping the guard gives the
/// bytes back.
pub trait Reserve: Send + Sync {
    /// The reservation; its `Drop` releases the bytes.
    type Guard: Send + 'static;
    /// Reserves `bytes` if they fit in the free budget, else `None`.
    fn try_reserve(&self, bytes: u64) -> Option<Self::Guard>;
    /// Reserves `bytes` even if they do not fit. The scheduler calls it only when no job runs,
    /// so one job always runs; the budget may be over its limit until the guard drops.
    fn force_reserve(&self, bytes: u64) -> Self::Guard;
}

/// A cancel flag (plan 2.9). E1's `CancelToken` implements it.
pub trait CancelFlag: Send + Sync {
    /// `true` once the work should stop.
    fn is_cancelled(&self) -> bool;
}

/// A flag that is never set.
#[derive(Clone, Copy, Debug, Default)]
pub struct NeverCancel;

impl CancelFlag for NeverCancel {
    fn is_cancelled(&self) -> bool {
        false
    }
}

/// A plain atomic cancel flag. Whatever a thread wrote before [`AtomicCancel::cancel`] is visible
/// to a thread that then sees [`CancelFlag::is_cancelled`] return `true`.
#[derive(Debug)]
pub struct AtomicCancel<B: AtomicFlag = AtomicBool> {
    flag: B,
}

impl<B: AtomicFlag> Default for AtomicCancel<B> {
    fn default() -> Self {
        Self::new()
    }
}

impl<B: AtomicFlag> AtomicCancel<B> {
    /// A flag that is not set.
    pub fn new() -> Self {
        Self {
            flag: B::new(false),
        }
    }
    /// Sets the flag (it stays set).
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }
}

impl<B: AtomicFlag> CancelFlag for AtomicCancel<B> {
    fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

/// A byte budget that counts reservations: the reference [`Reserve`] implementation and the mock
/// of the tests. Clones share the same budget.
pub struct ByteBudget<A: Atomic64 = AtomicU64> {
    inner: Arc<BudgetInner<A>>,
}

struct BudgetInner<A: Atomic64> {
    limit: u64,
    used: A,
    peak: A,
    forced: A,
}

impl<A: Atomic64> Clone for ByteBudget<A> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<A: Atomic64> fmt::Debug for ByteBudget<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ByteBudget")
            .field("limit", &self.limit())
            .field("used", &self.used())
            .field("peak", &self.peak())
            .finish()
    }
}

/// A reservation of a [`ByteBudget`]; dropping it gives the bytes back.
pub struct BudgetGuard<A: Atomic64 = AtomicU64> {
    inner: Arc<BudgetInner<A>>,
    bytes: u64,
}

impl<A: Atomic64> BudgetGuard<A> {
    /// The bytes this guard holds.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl<A: Atomic64> fmt::Debug for BudgetGuard<A> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BudgetGuard")
            .field("bytes", &self.bytes)
            .finish()
    }
}

impl<A: Atomic64> Drop for BudgetGuard<A> {
    fn drop(&mut self) {
        self.inner.used.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

impl<A: Atomic64> ByteBudget<A> {
    /// A budget of `limit` bytes.
    pub fn new(limit: u64) -> Self {
        Self {
            inner: Arc::new(BudgetInner {
                limit,
                used: A::new(0),
                peak: A::new(0),
                forced: A::new(0),
            }),
        }
    }
    /// The limit.
    pub fn limit(&self) -> u64 {
        self.inner.limit
    }
    /// Bytes reserved now.
    pub fn used(&self) -> u64 {
        self.inner.used.load(Ordering::Acquire)
    }
    /// The most bytes ever reserved at one time.
    pub fn peak(&self) -> u64 {
        self.inner.peak.load(Ordering::Acquire)
    }
    /// How many reservations were forced past the limit.
    pub fn forced(&self) -> u64 {
        self.inner.forced.load(Ordering::Acquire)
    }

    /// Like [`Reserve::try_reserve`], without needing the trait in scope.
    pub fn try_take(&self, bytes: u64) -> Option<BudgetGuard<A>> {
        let i = &self.inner;
        let mut cur = i.used.load(Ordering::Relaxed);
        loop {
            let next = cur.checked_add(bytes)?;
            if next > i.limit {
                return None;
            }
            match i
                .used
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => {
                    i.peak.raise_to(next);
                    return Some(BudgetGuard {
                        inner: Arc::clone(i),
                        bytes,
                    });
                }
                Err(now) => cur = now,
            }
        }
    }

    /// Like [`Reserve::force_reserve`], without needing the trait in scope. Saturates at
    /// `u64::MAX` (then the guard holds only what was added).
    pub fn force_take(&self, bytes: u64) -> BudgetGuard<A> {
        let i = &self.inner;
        let mut cur = i.used.load(Ordering::Relaxed);
        loop {
            let next = cur.saturating_add(bytes);
            match i
                .used
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => {
                    i.peak.raise_to(next);
                    i.forced.fetch_add(1, Ordering::AcqRel);
                    return BudgetGuard {
                        inner: Arc::clone(i),
                        bytes: next - cur,
                    };
                }
                Err(now) => cur = now,
            }
        }
    }
}

impl<A: Atomic64 + 'static> Reserve for ByteBudget<A> {
    type Guard = BudgetGuard<A>;
    fn try_reserve(&self, bytes: u64) -> Option<Self::Guard> {
        self.try_take(bytes)
    }
    fn force_reserve(&self, bytes: u64) -> Self::Guard {
        self.force_take(bytes)
    }
}

/// A reservation that never fails and counts nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Unlimited;

impl Reserve for Unlimited {
    type Guard = ();
    fn try_reserve(&self, _bytes: u64) -> Option<()> {
        Some(())
    }
    fn force_reserve(&self, _bytes: u64) {}
}

/// Object-safe form of [`Reserve`] used inside the scheduler.
trait DynReserve: Send + Sync {
    fn try_dyn(&self, bytes: u64) -> Option<Pin>;
    fn force_dyn(&self, bytes: u64) -> Pin;
}

type Pin = Box<dyn Send>;

impl<R: Reserve> DynReserve for R {
    fn try_dyn(&self, bytes: u64) -> Option<Pin> {
        self.try_reserve(bytes).map(|g| Box::new(g) as Pin)
    }
    fn force_dyn(&self, bytes: u64) -> Pin {
        Box::new(self.force_reserve(bytes))
    }
}

// ---------------------------------------------------------------------------------------------
// Graph
// ---------------------------------------------------------------------------------------------

/// Where a job runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Lane {
    /// The evaluation pool; takes a run token.
    #[default]
    Pool,
    /// The GPU lane thread; one job at a time, no run token.
    Gpu,
}

/// Bytes a job reserves before it starts. Its inputs are pinned by their producers already.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct JobBytes {
    /// Output bytes: held from the start of the job until its last consumer has finished
    /// (sinks: until the end of the run).
    pub output: u64,
    /// Scratch bytes (`NodeCost.mem_layers x padded region bytes`): held while the job runs.
    pub scratch: u64,
}

impl JobBytes {
    /// Output and scratch bytes.
    pub const fn new(output: u64, scratch: u64) -> Self {
        Self { output, scratch }
    }
    /// Output plus scratch (saturating).
    pub const fn total(&self) -> u64 {
        self.output.saturating_add(self.scratch)
    }
}

/// Why a job did not produce an output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobError {
    /// The job saw the cancel flag and stopped.
    Cancelled,
    /// The job failed.
    Failed(String),
}

impl fmt::Display for JobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JobError::Cancelled => write!(f, "cancelled"),
            JobError::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for JobError {}

/// The work of a job.
pub type WorkFn<O> = Box<dyn FnOnce(&JobCtx<O>) -> Result<O, JobError> + Send + 'static>;

/// Called with an output when its last consumer has finished (the cache takes it).
pub type UnpinHook<O> = Arc<dyn Fn(JobId, Arc<O>) + Send + Sync + 'static>;

/// One job of a [`JobGraph`].
pub struct JobSpec<O> {
    deps: Vec<JobId>,
    bytes: JobBytes,
    lane: Lane,
    tile: bool,
    work: WorkFn<O>,
}

impl<O> fmt::Debug for JobSpec<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobSpec")
            .field("deps", &self.deps)
            .field("bytes", &self.bytes)
            .field("lane", &self.lane)
            .field("tile", &self.tile)
            .finish_non_exhaustive()
    }
}

impl<O> JobSpec<O> {
    /// A pool job without inputs, bytes or tile.
    pub fn new(work: impl FnOnce(&JobCtx<O>) -> Result<O, JobError> + Send + 'static) -> Self {
        Self {
            deps: Vec::new(),
            bytes: JobBytes::default(),
            lane: Lane::Pool,
            tile: false,
            work: Box::new(work),
        }
    }
    /// The inputs, in the order [`JobCtx::inputs`] gives them. An id may appear more than once.
    pub fn deps(mut self, deps: impl IntoIterator<Item = JobId>) -> Self {
        self.deps = deps.into_iter().collect();
        self
    }
    /// The bytes to reserve.
    pub fn bytes(mut self, bytes: JobBytes) -> Self {
        self.bytes = bytes;
        self
    }
    /// The lane.
    pub fn lane(mut self, lane: Lane) -> Self {
        self.lane = lane;
        self
    }
    /// Marks a tile job (it must enter the tile window).
    pub fn tile(mut self, tile: bool) -> Self {
        self.tile = tile;
        self
    }
}

/// A job graph in topological order: a job's inputs are jobs added before it.
pub struct JobGraph<O> {
    jobs: Vec<JobSpec<O>>,
    on_unpin: Option<UnpinHook<O>>,
}

impl<O> fmt::Debug for JobGraph<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobGraph")
            .field("jobs", &self.jobs)
            .field("on_unpin", &self.on_unpin.is_some())
            .finish()
    }
}

impl<O> Default for JobGraph<O> {
    fn default() -> Self {
        Self::new()
    }
}

impl<O> JobGraph<O> {
    /// An empty graph.
    pub fn new() -> Self {
        Self {
            jobs: Vec::new(),
            on_unpin: None,
        }
    }
    /// Adds a job; every input must be an id returned before.
    pub fn add(&mut self, job: JobSpec<O>) -> Result<JobId, SchedError> {
        let id = self.jobs.len();
        if let Some(&bad) = job.deps.iter().find(|&&d| d >= id) {
            return Err(SchedError::BadGraph(format!(
                "job {id} depends on job {bad}, which is not added before it"
            )));
        }
        self.jobs.push(job);
        Ok(id)
    }
    /// Sets the hook called when an output is unpinned.
    pub fn on_unpin(&mut self, hook: UnpinHook<O>) {
        self.on_unpin = Some(hook);
    }
    /// Number of jobs.
    pub fn len(&self) -> usize {
        self.jobs.len()
    }
    /// `true` without jobs.
    pub fn is_empty(&self) -> bool {
        self.jobs.is_empty()
    }
}

// ---------------------------------------------------------------------------------------------
// Errors and reports
// ---------------------------------------------------------------------------------------------

/// Why a run failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SchedError {
    /// The graph is not valid.
    BadGraph(String),
    /// The graph has GPU jobs and the scheduler no GPU lane.
    NoGpuLane,
    /// `run` was called from a thread of a rayon pool (it must run on a coordinator thread).
    CalledFromPool,
    /// The cancel flag was set (or a job returned [`JobError::Cancelled`]).
    Cancelled,
    /// A job failed.
    Job { id: JobId, message: String },
    /// A job or the unpin hook panicked; the panic was caught.
    Panicked { id: JobId, message: String },
    /// A thread could not be started.
    Spawn(String),
    /// A broken scheduler invariant (a bug).
    Internal(String),
}

impl fmt::Display for SchedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchedError::BadGraph(m) => write!(f, "bad job graph: {m}"),
            SchedError::NoGpuLane => write!(f, "the graph has GPU jobs but no GPU lane was given"),
            SchedError::CalledFromPool => {
                write!(
                    f,
                    "the scheduler must run on a coordinator thread, not a pool thread"
                )
            }
            SchedError::Cancelled => write!(f, "cancelled"),
            SchedError::Job { id, message } => write!(f, "job {id} failed: {message}"),
            SchedError::Panicked { id, message } => write!(f, "job {id} panicked: {message}"),
            SchedError::Spawn(m) => write!(f, "could not start a thread: {m}"),
            SchedError::Internal(m) => write!(f, "scheduler bug: {m}"),
        }
    }
}

impl std::error::Error for SchedError {}

/// Counters of one run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchedStats {
    /// Jobs in the graph.
    pub jobs_total: u64,
    /// Jobs that finished with an output.
    pub jobs_done: u64,
    /// Jobs whose work was called (including failed and cancelled ones).
    pub jobs_started: u64,
    /// The most pool jobs started at one time (at most the run tokens).
    pub max_running: u64,
    /// The deepest nesting of pool jobs on one thread's stack (1 = no nesting).
    pub max_nesting: u32,
    /// Jobs started with a forced reservation because nothing else ran.
    pub forced_starts: u64,
    /// The most tiles in the tile window at one time (pending writes included).
    pub max_tile_window: u64,
}

/// The result of a successful run.
pub struct RunReport<O> {
    /// One entry per job: the output of every sink (job without consumers); `None` for the
    /// others (they were unpinned and handed to the unpin hook).
    pub outputs: Vec<Option<Arc<O>>>,
    /// Counters.
    pub stats: SchedStats,
}

impl<O> fmt::Debug for RunReport<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RunReport")
            .field(
                "outputs",
                &self.outputs.iter().filter(|o| o.is_some()).count(),
            )
            .field("stats", &self.stats)
            .finish()
    }
}

/// A failed run: the error and the counters up to the stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunFailure {
    /// The first error.
    pub error: SchedError,
    /// Counters.
    pub stats: SchedStats,
}

impl fmt::Display for RunFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for RunFailure {}

// ---------------------------------------------------------------------------------------------
// Pool and GPU lane handles
// ---------------------------------------------------------------------------------------------

/// A rayon pool the scheduler can start jobs in, from the coordinator thread. Jobs that finish
/// on a pool thread start their successors with `rayon::spawn`, which stays in the same pool.
pub trait PoolHandle: Sync {
    /// Starts the tasks in the pool without waiting for them.
    fn spawn_batch(&self, tasks: Vec<Task>);
}

impl PoolHandle for EvalPool {
    fn spawn_batch(&self, tasks: Vec<Task>) {
        // `spawn` queues without waiting. (An `install` here made the coordinator wait until a
        // pool thread was free to take the closure; meanwhile it saw no event, such as a
        // cancel or the end of a GPU-lane job, when the pool was busy with another request.)
        for t in tasks {
            self.spawn(t);
        }
    }
}

impl PoolHandle for rayon::ThreadPool {
    fn spawn_batch(&self, tasks: Vec<Task>) {
        for t in tasks {
            self.spawn(t);
        }
    }
}

/// The GPU lane: one thread named [`GPU_LANE_NAME`] that runs GPU jobs one after the other. It
/// is the only evaluation thread that may block (on the device). Dropping it ends the thread
/// after the queued tasks.
pub struct GpuLane {
    tx: Option<Sender<Task>>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for GpuLane {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuLane").finish_non_exhaustive()
    }
}

impl GpuLane {
    /// Starts the lane thread.
    pub fn start() -> Result<Self, SchedError> {
        let (tx, rx) = unbounded::<Task>();
        let thread = std::thread::Builder::new()
            .name(GPU_LANE_NAME.to_string())
            .spawn(move || {
                for task in rx {
                    // A task never unwinds out (jobs are wrapped in catch_unwind); this keeps
                    // the lane alive should a bug do so anyway.
                    let _ = catch_unwind(AssertUnwindSafe(task));
                }
            })
            .map_err(|e| SchedError::Spawn(e.to_string()))?;
        Ok(Self {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    /// Queues a task on the lane. Returns `false` if the lane has stopped.
    pub fn submit(&self, task: Task) -> bool {
        match &self.tx {
            Some(tx) => tx.send(task).is_ok(),
            None => false,
        }
    }

    fn sender(&self) -> Option<Sender<Task>> {
        self.tx.clone()
    }
}

impl Drop for GpuLane {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Job context and window ticket
// ---------------------------------------------------------------------------------------------

/// A place in the tile window. Dropping it lets the next tile in. A tile job takes it with
/// [`JobCtx::take_window_ticket`] and drops it when its IO write is done.
pub struct WindowTicket {
    window: Arc<TileWindow>,
    wake: Sender<Event>,
}

impl fmt::Debug for WindowTicket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowTicket").finish_non_exhaustive()
    }
}

impl Drop for WindowTicket {
    fn drop(&mut self) {
        self.window.leave();
        // Wake the coordinator: a waiting tile may start now. An ended run ignores it.
        let _ = self.wake.send(Event::Wake);
    }
}

/// What a job sees while it runs.
pub struct JobCtx<O> {
    id: JobId,
    inputs: Vec<Arc<O>>,
    stop: Arc<StopFlags>,
    ticket: Mutex<Option<WindowTicket>>,
    forced: bool,
}

impl<O> fmt::Debug for JobCtx<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobCtx")
            .field("id", &self.id)
            .field("inputs", &self.inputs.len())
            .field("forced", &self.forced)
            .finish()
    }
}

impl<O> JobCtx<O> {
    /// The id of this job.
    pub fn id(&self) -> JobId {
        self.id
    }
    /// The outputs of the inputs, in the order of [`JobSpec::deps`].
    pub fn inputs(&self) -> &[Arc<O>] {
        &self.inputs
    }
    /// `true` once the run is cancelled or another job failed. Check it at least once per band,
    /// chunk or iteration (plan 2.3 rule 5).
    pub fn cancelled(&self) -> bool {
        self.stop.stopped()
    }
    /// Takes this tile job's place in the tile window, to drop it when the IO write is done.
    /// `None` for a job that is not a tile job, or the second time.
    pub fn take_window_ticket(&self) -> Option<WindowTicket> {
        lock(&self.ticket).take()
    }
    /// `true` when the job's reservation was forced past the budget (it runs alone).
    pub fn forced(&self) -> bool {
        self.forced
    }
}

struct StopFlags {
    cancel: Arc<dyn CancelFlag>,
    abort: AtomicBool,
}

impl StopFlags {
    fn stopped(&self) -> bool {
        self.abort.load(Ordering::Acquire) || self.cancel.is_cancelled()
    }
}

// ---------------------------------------------------------------------------------------------
// Scheduler
// ---------------------------------------------------------------------------------------------

/// Settings of a [`Scheduler`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SchedConfig {
    /// T: the most pool jobs started at one time (0 counts as 1).
    pub run_tokens: u32,
    /// Tiles in flight, pending writes included (0 counts as 1).
    pub tile_window: u32,
}

impl SchedConfig {
    /// T run tokens and a tile window of 2T (estimate: enough to keep T threads busy while T
    /// writes are pending).
    pub fn for_threads(t: u32) -> Self {
        let t = t.max(1);
        Self {
            run_tokens: t,
            tile_window: t.saturating_mul(2),
        }
    }
}

/// Runs job graphs on an evaluation pool (and a GPU lane).
pub struct Scheduler<'a> {
    pool: &'a dyn PoolHandle,
    gpu: Option<&'a GpuLane>,
    reserve: Arc<dyn DynReserve>,
    config: SchedConfig,
}

impl fmt::Debug for Scheduler<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scheduler")
            .field("config", &self.config)
            .field("gpu", &self.gpu.is_some())
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Wake,
    Finished,
}

struct Meta {
    deps: Vec<JobId>,
    unique_deps: Vec<JobId>,
    consumers: Vec<JobId>,
    bytes: JobBytes,
    lane: Lane,
    tile: bool,
    depth: u32,
}

struct Slot<O> {
    output: Option<Arc<O>>,
    pin: Option<Pin>,
}

struct Queue<O> {
    ready: Vec<JobId>,
    work: Vec<Option<WorkFn<O>>>,
    done: usize,
    gpu_in_flight: bool,
    error: Option<SchedError>,
    finished: bool,
}

struct Shared<O> {
    meta: Vec<Meta>,
    inputs_left: Vec<ReadyCounter>,
    consumers_left: Vec<ReadyCounter>,
    slots: Vec<Mutex<Slot<O>>>,
    queue: Mutex<Queue<O>>,
    tokens: RunTokens,
    window: Arc<TileWindow>,
    reserve: Arc<dyn DynReserve>,
    stop: Arc<StopFlags>,
    running: AtomicU64,
    /// Pool jobs of this run on each thread's stack (the nesting debug counter). A map, not a
    /// thread-local: clippy's thread-local rule cannot be allowed for one expansion.
    depth: Mutex<HashMap<ThreadId, u32>>,
    max_nesting: AtomicU64,
    forced: AtomicU64,
    started: AtomicU64,
    events: Sender<Event>,
    gpu_tx: Option<Sender<Task>>,
    on_unpin: Option<UnpinHook<O>>,
}

struct Launch<O> {
    id: JobId,
    lane: Lane,
    work: WorkFn<O>,
    ctx: JobCtx<O>,
    scratch: Option<Pin>,
    out_pin: Option<Pin>,
}

fn panic_message(p: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic".to_string()
    }
}

impl<'a> Scheduler<'a> {
    /// A scheduler on `pool` that reserves memory through `reserve`.
    pub fn new<R: Reserve + 'static>(
        pool: &'a dyn PoolHandle,
        reserve: Arc<R>,
        config: SchedConfig,
    ) -> Self {
        Self {
            pool,
            gpu: None,
            reserve,
            config,
        }
    }

    /// Adds the GPU lane for [`Lane::Gpu`] jobs.
    pub fn with_gpu_lane(mut self, lane: &'a GpuLane) -> Self {
        self.gpu = Some(lane);
        self
    }

    /// The settings.
    pub fn config(&self) -> SchedConfig {
        self.config
    }

    /// Runs `graph` until every job is done, the cancel flag is set or a job fails. Call it on
    /// a coordinator thread (not a pool thread). It returns after every started job has
    /// returned; tile window tickets held by IO may still be out.
    pub fn run<O: Send + Sync + 'static>(
        &self,
        graph: JobGraph<O>,
        cancel: Arc<dyn CancelFlag>,
    ) -> Result<RunReport<O>, RunFailure> {
        let n = graph.jobs.len();
        let mut stats = SchedStats {
            jobs_total: n as u64,
            ..SchedStats::default()
        };
        let fail = |error, stats| Err(RunFailure { error, stats });
        if rayon::current_thread_index().is_some() {
            return fail(SchedError::CalledFromPool, stats);
        }
        if self.gpu.is_none() && graph.jobs.iter().any(|j| j.lane == Lane::Gpu) {
            return fail(SchedError::NoGpuLane, stats);
        }
        if n == 0 {
            return Ok(RunReport {
                outputs: Vec::new(),
                stats,
            });
        }

        // Metadata: unique inputs, consumers, depth.
        let mut meta: Vec<Meta> = Vec::with_capacity(n);
        let mut work = Vec::with_capacity(n);
        for (id, job) in graph.jobs.into_iter().enumerate() {
            let mut unique = job.deps.clone();
            unique.sort_unstable();
            unique.dedup();
            if unique.iter().any(|&d| d >= id) {
                return fail(
                    SchedError::BadGraph(format!("job {id} has an input that is not before it")),
                    stats,
                );
            }
            let depth = unique
                .iter()
                .map(|&d| meta[d].depth.saturating_add(1))
                .max()
                .unwrap_or(0);
            for &d in &unique {
                meta[d].consumers.push(id);
            }
            meta.push(Meta {
                deps: job.deps,
                unique_deps: unique,
                consumers: Vec::new(),
                bytes: job.bytes,
                lane: job.lane,
                tile: job.tile,
                depth,
            });
            work.push(Some(job.work));
        }

        let (tx, rx) = unbounded::<Event>();
        let ready: Vec<JobId> = (0..n).filter(|&i| meta[i].unique_deps.is_empty()).collect();
        let shared = Arc::new(Shared {
            inputs_left: meta
                .iter()
                .map(|m| ReadyCounter::new(m.unique_deps.len() as u64))
                .collect(),
            consumers_left: meta
                .iter()
                .map(|m| ReadyCounter::new(m.consumers.len() as u64))
                .collect(),
            slots: (0..n)
                .map(|_| {
                    Mutex::new(Slot {
                        output: None,
                        pin: None,
                    })
                })
                .collect(),
            queue: Mutex::new(Queue {
                ready,
                work,
                done: 0,
                gpu_in_flight: false,
                error: None,
                finished: false,
            }),
            meta,
            tokens: RunTokens::new(u64::from(self.config.run_tokens)),
            window: Arc::new(TileWindow::new(u64::from(self.config.tile_window))),
            reserve: Arc::clone(&self.reserve),
            stop: Arc::new(StopFlags {
                cancel,
                abort: AtomicBool::new(false),
            }),
            running: AtomicU64::new(0),
            depth: Mutex::new(HashMap::new()),
            max_nesting: AtomicU64::new(0),
            forced: AtomicU64::new(0),
            started: AtomicU64::new(0),
            events: tx,
            gpu_tx: self.gpu.and_then(GpuLane::sender),
            on_unpin: graph.on_unpin,
        });

        // Coordinator loop: start what can start, then wait for events.
        loop {
            let launches = {
                let mut q = lock(&shared.queue);
                if q.finished {
                    break;
                }
                let l = shared.pump(&mut q);
                shared.check_finished(&mut q);
                l
            };
            self.start_outside(&shared, launches);
            match rx.recv_timeout(COORD_POLL) {
                Ok(Event::Finished) => break,
                Ok(Event::Wake) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }

        let q = lock(&shared.queue);
        stats.jobs_done = q.done as u64;
        stats.jobs_started = shared.started.load(Ordering::Acquire);
        stats.max_running = shared.tokens.high_water();
        stats.max_nesting =
            u32::try_from(shared.max_nesting.load(Ordering::Acquire)).unwrap_or(u32::MAX);
        stats.forced_starts = shared.forced.load(Ordering::Acquire);
        stats.max_tile_window = shared.window.high_water();
        let error = q.error.clone().or_else(|| {
            if q.done < n {
                // Stopped before the end without a recorded error: the cancel flag.
                Some(SchedError::Cancelled)
            } else {
                None
            }
        });
        drop(q);
        // Every started job has passed its bookkeeping (the run ends only when none runs), so
        // the slots are final: release every pin now, and keep the outputs of the sinks.
        let outputs: Vec<Option<Arc<O>>> = shared
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut s = lock(s);
                s.pin = None;
                let out = s.output.take();
                if shared.meta[i].consumers.is_empty() {
                    out
                } else {
                    None
                }
            })
            .collect();
        if let Some(error) = error {
            return fail(error, stats);
        }
        Ok(RunReport { outputs, stats })
    }

    /// Starts launches from the coordinator thread.
    fn start_outside<O: Send + Sync + 'static>(
        &self,
        shared: &Arc<Shared<O>>,
        launches: Vec<Launch<O>>,
    ) {
        let mut pool_tasks = Vec::new();
        for l in launches {
            match l.lane {
                Lane::Pool => pool_tasks.push(Shared::task(shared, l, true)),
                Lane::Gpu => shared.submit_gpu(l),
            }
        }
        self.pool.spawn_batch(pool_tasks);
    }
}

impl<O: Send + Sync + 'static> Shared<O> {
    fn stopping(&self, q: &Queue<O>) -> bool {
        q.error.is_some() || self.stop.stopped()
    }

    /// Ends the run if it is over. Called with the queue locked.
    fn check_finished(&self, q: &mut Queue<O>) {
        if q.finished {
            return;
        }
        let over = q.done == self.meta.len()
            || (self.stopping(q) && self.running.load(Ordering::Acquire) == 0);
        if over {
            q.finished = true;
            let _ = self.events.send(Event::Finished);
        }
    }

    fn record_error(&self, q: &mut Queue<O>, e: SchedError) {
        if q.error.is_none() {
            q.error = Some(e);
        }
        self.stop.abort.store(true, Ordering::Release);
    }

    /// Bytes freed when `id` finishes: outputs for which it is the last consumer left.
    fn frees(&self, id: JobId) -> u64 {
        self.meta[id]
            .unique_deps
            .iter()
            .filter(|&&d| self.consumers_left[d].left() == 1)
            .map(|&d| self.meta[d].bytes.output)
            .fold(0u64, u64::saturating_add)
    }

    /// Chooses and prepares the jobs that start now. Called with the queue locked; the caller
    /// starts them after unlocking.
    fn pump(&self, q: &mut Queue<O>) -> Vec<Launch<O>> {
        let mut launches = Vec::new();
        if q.finished || self.stopping(q) || q.ready.is_empty() {
            return launches;
        }
        let mut ready = std::mem::take(&mut q.ready);
        // Depth-first order: most freed bytes, then deepest, then lowest id.
        let mut keyed: Vec<(u64, u32, JobId)> = ready
            .iter()
            .map(|&id| (self.frees(id), self.meta[id].depth, id))
            .collect();
        keyed.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
        ready.clear();
        for (_, _, id) in keyed {
            let m = &self.meta[id];
            // Every token change and every window entry happens under the queue lock, so these
            // peeks stay true until the acquisitions below (window leaves from IO threads only
            // make room).
            let lane_free = match m.lane {
                Lane::Pool => self.tokens.in_use() < self.tokens.capacity(),
                Lane::Gpu => !q.gpu_in_flight,
            };
            let window_free = !m.tile || self.window.in_flight() < self.window.capacity();
            if !lane_free || !window_free {
                ready.push(id);
                continue;
            }
            // Reservation.
            let reserve = |bytes: u64| -> Option<Option<Pin>> {
                if bytes == 0 {
                    Some(None)
                } else {
                    self.reserve.try_dyn(bytes).map(Some)
                }
            };
            let mut forced = false;
            let (out_pin, scratch) = match (reserve(m.bytes.output), reserve(m.bytes.scratch)) {
                (Some(o), Some(s)) => (o, s),
                (o, s) => {
                    drop((o, s));
                    if self.running.load(Ordering::Acquire) == 0 {
                        // Nothing runs: one job always runs.
                        forced = true;
                        self.forced.fetch_add(1, Ordering::AcqRel);
                        let force = |b: u64| (b > 0).then(|| self.reserve.force_dyn(b));
                        (force(m.bytes.output), force(m.bytes.scratch))
                    } else {
                        ready.push(id);
                        continue;
                    }
                }
            };
            let lane_taken = match m.lane {
                Lane::Pool => self.tokens.try_acquire(),
                Lane::Gpu => true,
            };
            let window_taken = !m.tile || self.window.try_enter();
            if !lane_taken || !window_taken {
                if lane_taken && m.lane == Lane::Pool {
                    self.tokens.release();
                }
                self.record_error(
                    q,
                    SchedError::Internal(format!(
                        "job {id}: a peeked token or window place was gone"
                    )),
                );
                break;
            }
            let undo = |s: &Self| {
                if m.lane == Lane::Pool {
                    s.tokens.release();
                }
                if m.tile {
                    s.window.leave();
                }
            };
            // Work and inputs.
            let Some(work) = q.work[id].take() else {
                undo(self);
                self.record_error(q, SchedError::Internal(format!("job {id} started twice")));
                break;
            };
            let mut inputs = Vec::with_capacity(m.deps.len());
            let mut missing = None;
            for &d in &m.deps {
                match lock(&self.slots[d]).output.clone() {
                    Some(o) => inputs.push(o),
                    None => {
                        missing = Some(d);
                        break;
                    }
                }
            }
            if let Some(d) = missing {
                undo(self);
                self.record_error(
                    q,
                    SchedError::Internal(format!("job {id} is ready but input {d} is missing")),
                );
                break;
            }
            let ticket = m.tile.then(|| WindowTicket {
                window: Arc::clone(&self.window),
                wake: self.events.clone(),
            });
            self.running.fetch_add(1, Ordering::AcqRel);
            if m.lane == Lane::Gpu {
                q.gpu_in_flight = true;
            }
            launches.push(Launch {
                id,
                lane: m.lane,
                work,
                ctx: JobCtx {
                    id,
                    inputs,
                    stop: Arc::clone(&self.stop),
                    ticket: Mutex::new(ticket),
                    forced,
                },
                scratch,
                out_pin,
            });
        }
        q.ready = ready;
        launches
    }

    fn task(this: &Arc<Self>, l: Launch<O>, on_pool: bool) -> Task {
        let shared = Arc::clone(this);
        Box::new(move || shared.execute(l, on_pool))
    }

    fn submit_gpu(self: &Arc<Self>, l: Launch<O>) {
        let id = l.id;
        let task = Self::task(self, l, false);
        let sent = match &self.gpu_tx {
            Some(tx) => tx.send(task).is_ok(),
            None => false,
        };
        if !sent {
            // The lane is gone: count the job as stopped with an error.
            let mut q = lock(&self.queue);
            self.running.fetch_sub(1, Ordering::AcqRel);
            q.gpu_in_flight = false;
            self.record_error(
                &mut q,
                SchedError::Spawn(format!("GPU lane stopped before job {id}")),
            );
            self.check_finished(&mut q);
        }
    }

    /// Runs one job and does its bookkeeping. `on_pool`: this thread is a thread of the run's
    /// pool, so successors start with `rayon::spawn`.
    fn execute(self: Arc<Self>, l: Launch<O>, on_pool: bool) {
        let Launch {
            id,
            lane,
            work,
            ctx,
            scratch,
            out_pin,
        } = l;
        let me = std::thread::current().id();
        if lane == Lane::Pool {
            let depth = {
                let mut m = lock(&self.depth);
                let d = m.entry(me).or_insert(0);
                *d = d.saturating_add(1);
                *d
            };
            self.max_nesting.raise_to(u64::from(depth));
        }
        let result: Result<O, SchedError> = if ctx.cancelled() {
            Err(SchedError::Cancelled)
        } else {
            self.started.fetch_add(1, Ordering::AcqRel);
            match catch_unwind(AssertUnwindSafe(|| work(&ctx))) {
                Ok(Ok(o)) => Ok(o),
                Ok(Err(JobError::Cancelled)) => Err(SchedError::Cancelled),
                Ok(Err(JobError::Failed(message))) => Err(SchedError::Job { id, message }),
                Err(p) => Err(SchedError::Panicked {
                    id,
                    message: panic_message(p.as_ref()),
                }),
            }
        };
        if lane == Lane::Pool {
            let mut m = lock(&self.depth);
            if let Some(d) = m.get_mut(&me) {
                *d = d.saturating_sub(1);
                if *d == 0 {
                    m.remove(&me);
                }
            }
        }
        drop(ctx); // inputs and an untaken window ticket

        let mut newly_ready = Vec::new();
        let mut error = None;
        match result {
            Ok(out) => {
                {
                    let mut s = lock(&self.slots[id]);
                    s.output = Some(Arc::new(out));
                    s.pin = out_pin;
                }
                // Unpin inputs whose last consumer this was.
                for &d in &self.meta[id].unique_deps {
                    if self.consumers_left[d].complete_one() {
                        let (out, pin) = {
                            let mut s = lock(&self.slots[d]);
                            (s.output.take(), s.pin.take())
                        };
                        drop(pin);
                        if let (Some(hook), Some(out)) = (&self.on_unpin, out)
                            && let Err(p) = catch_unwind(AssertUnwindSafe(|| hook(d, out)))
                        {
                            error = Some(SchedError::Panicked {
                                id: d,
                                message: format!("unpin hook: {}", panic_message(p.as_ref())),
                            });
                        }
                    }
                }
                // Consumers that are ready now (the output above is visible to them: the
                // counter's last decrement is acquire, ours is release).
                for &c in &self.meta[id].consumers {
                    if self.inputs_left[c].complete_one() {
                        newly_ready.push(c);
                    }
                }
            }
            Err(e) => {
                drop(out_pin);
                error = Some(e);
            }
        }
        let ok = error.is_none();

        let launches = {
            let mut q = lock(&self.queue);
            // Token and running count change under the lock, so a pump never sees a finished
            // job's free token before its successors are in the ready list.
            // The scratch goes back together with the token, so tokens in use never count a
            // finished job whose bytes another job already took.
            drop(scratch);
            if lane == Lane::Pool {
                self.tokens.release();
            }
            self.running.fetch_sub(1, Ordering::AcqRel);
            if lane == Lane::Gpu {
                q.gpu_in_flight = false;
            }
            if ok {
                q.done += 1;
            }
            if let Some(e) = error {
                self.record_error(&mut q, e);
            }
            q.ready.extend(newly_ready);
            let l = if on_pool {
                self.pump(&mut q)
            } else {
                Vec::new()
            };
            self.check_finished(&mut q);
            l
        };
        if on_pool {
            for l in launches {
                match l.lane {
                    Lane::Pool => rayon::spawn(Self::task(&self, l, true)),
                    Lane::Gpu => self.submit_gpu(l),
                }
            }
        } else {
            // Off the pool (GPU lane): the coordinator starts the successors.
            let _ = self.events.send(Event::Wake);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    fn pool(t: u32) -> EvalPool {
        EvalPool::new("terrane-sched-test", t, 0).unwrap()
    }

    fn never() -> Arc<dyn CancelFlag> {
        Arc::new(NeverCancel)
    }

    #[test]
    fn ready_counter_fires_once() {
        let c: ReadyCounter = ReadyCounter::new(3);
        assert!(!c.is_ready());
        assert!(!c.complete_one());
        assert!(!c.complete_one());
        assert_eq!(c.left(), 1);
        assert!(c.complete_one());
        assert!(c.is_ready());
        assert!(!c.complete_one());
        assert_eq!(c.left(), 0);
        let z: ReadyCounter = ReadyCounter::new(0);
        assert!(z.is_ready());
        assert!(!z.complete_one());
    }

    #[test]
    fn run_tokens_bound_and_high_water() {
        let t: RunTokens = RunTokens::new(2);
        assert_eq!(t.capacity(), 2);
        assert!(t.try_acquire());
        assert!(t.try_acquire());
        assert!(!t.try_acquire());
        assert_eq!(t.in_use(), 2);
        assert!(t.release());
        assert!(t.release());
        assert!(!t.release());
        assert_eq!(t.in_use(), 0);
        assert_eq!(t.high_water(), 2);
        let one: RunTokens = RunTokens::new(0);
        assert_eq!(one.capacity(), 1);
    }

    #[test]
    fn tile_window_bound() {
        let w: TileWindow = TileWindow::new(3);
        assert_eq!(w.capacity(), 3);
        for _ in 0..3 {
            assert!(w.try_enter());
        }
        assert!(!w.try_enter());
        assert_eq!(w.in_flight(), 3);
        assert!(w.leave());
        assert!(w.try_enter());
        assert_eq!(w.high_water(), 3);
        assert_eq!(TileWindow::<AtomicU64>::new(0).capacity(), 1);
    }

    #[test]
    fn byte_budget_reserve_force_and_release() {
        let b: ByteBudget = ByteBudget::new(100);
        let g1 = b.try_reserve(60).unwrap();
        assert_eq!(g1.bytes(), 60);
        assert!(b.try_reserve(41).is_none());
        let g2 = b.try_reserve(40).unwrap();
        assert_eq!(b.used(), 100);
        let g3 = b.force_reserve(50);
        assert_eq!(b.used(), 150);
        assert_eq!(b.peak(), 150);
        assert_eq!(b.forced(), 1);
        drop((g1, g2, g3));
        assert_eq!(b.used(), 0);
        assert_eq!(b.limit(), 100);
        // Overflow never wraps.
        assert!(b.try_reserve(u64::MAX).is_none());
        let g = b.force_take(u64::MAX);
        assert_eq!(b.used(), u64::MAX);
        drop(g);
        assert_eq!(b.used(), 0);
        let shared = b.clone();
        let _g = shared.try_take(10).unwrap();
        assert_eq!(b.used(), 10);
    }

    #[test]
    fn cancel_flags() {
        let c: AtomicCancel = AtomicCancel::new();
        assert!(!c.is_cancelled());
        c.cancel();
        assert!(c.is_cancelled());
        assert!(!NeverCancel.is_cancelled());
        assert!(Unlimited.try_reserve(u64::MAX).is_some());
    }

    #[test]
    fn job_bytes_and_config() {
        assert_eq!(JobBytes::new(3, 4).total(), 7);
        assert_eq!(JobBytes::new(u64::MAX, 4).total(), u64::MAX);
        let c = SchedConfig::for_threads(0);
        assert_eq!((c.run_tokens, c.tile_window), (1, 2));
        assert_eq!(SchedConfig::for_threads(4).tile_window, 8);
    }

    #[test]
    fn graph_rejects_forward_edges() {
        let mut g: JobGraph<u32> = JobGraph::new();
        assert!(g.is_empty());
        let a = g.add(JobSpec::new(|_| Ok(1))).unwrap();
        assert!(g.add(JobSpec::new(|_| Ok(2)).deps([a + 1])).is_err());
        assert_eq!(g.len(), 1);
    }

    #[test]
    fn diamond_computes_and_returns_sinks() {
        let p = pool(3);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(3));
        let mut g: JobGraph<u64> = JobGraph::new();
        let a = g.add(JobSpec::new(|_| Ok(2))).unwrap();
        let b = g
            .add(JobSpec::new(|c| Ok(*c.inputs()[0] * 3)).deps([a]))
            .unwrap();
        let c = g
            .add(JobSpec::new(|c| Ok(*c.inputs()[0] + 1)).deps([a]))
            .unwrap();
        // Same input twice: inputs keep the order and repeats.
        let d = g
            .add(JobSpec::new(|c| Ok(c.inputs().iter().map(|x| **x).sum::<u64>())).deps([b, c, b]))
            .unwrap();
        let unpinned = Arc::new(Mutex::new(Vec::new()));
        let u2 = Arc::clone(&unpinned);
        g.on_unpin(Arc::new(move |id, v| lock(&u2).push((id, *v))));
        let r = s.run(g, never()).unwrap();
        assert_eq!(r.outputs[d].as_deref(), Some(&(6 + 3 + 6)));
        assert!(r.outputs[a].is_none() && r.outputs[b].is_none());
        let mut u = lock(&unpinned).clone();
        u.sort_unstable();
        assert_eq!(u, vec![(a, 2), (b, 6), (c, 3)]);
        assert_eq!(r.stats.jobs_done, 4);
        assert_eq!(r.stats.jobs_total, 4);
        assert!(r.stats.max_running <= 3);
        assert!(r.stats.max_nesting >= 1);
    }

    #[test]
    fn empty_graph_and_rayon_pool_handle() {
        let p = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(2));
        assert_eq!(s.config().run_tokens, 2);
        let r = s.run(JobGraph::<u8>::new(), never()).unwrap();
        assert!(r.outputs.is_empty());
        let mut g: JobGraph<u8> = JobGraph::new();
        g.add(JobSpec::new(|_| Ok(7))).unwrap();
        assert_eq!(s.run(g, never()).unwrap().outputs[0].as_deref(), Some(&7));
    }

    #[test]
    fn run_tokens_cap_running_jobs() {
        let p = pool(4);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(2));
        let now = Arc::new(AtomicUsize::new(0));
        let max = Arc::new(AtomicUsize::new(0));
        let mut g: JobGraph<()> = JobGraph::new();
        for _ in 0..16 {
            let (now, max) = (Arc::clone(&now), Arc::clone(&max));
            g.add(JobSpec::new(move |_| {
                let v = now.fetch_add(1, Ordering::SeqCst) + 1;
                max.fetch_max(v, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
                now.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            }))
            .unwrap();
        }
        let r = s.run(g, never()).unwrap();
        assert!(max.load(Ordering::SeqCst) <= 2);
        assert!(r.stats.max_running <= 2);
        assert_eq!(r.stats.jobs_done, 16);
    }

    #[test]
    fn oversized_reservation_waits_and_runs_alone() {
        let p = pool(4);
        let budget = Arc::new(ByteBudget::<AtomicU64>::new(1000));
        let s = Scheduler::new(&p, Arc::clone(&budget), SchedConfig::for_threads(4));
        let now = Arc::new(AtomicUsize::new(0));
        let big_alone = Arc::new(AtomicBool::new(true));
        let mut g: JobGraph<()> = JobGraph::new();
        for i in 0..8 {
            let now = Arc::clone(&now);
            let alone = Arc::clone(&big_alone);
            let big = i == 3;
            let bytes = if big { 5000 } else { 300 };
            g.add(
                JobSpec::new(move |ctx| {
                    let v = now.fetch_add(1, Ordering::SeqCst) + 1;
                    if big {
                        assert!(ctx.forced());
                        if v != 1 {
                            alone.store(false, Ordering::SeqCst);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(3));
                    if big && now.load(Ordering::SeqCst) != 1 {
                        alone.store(false, Ordering::SeqCst);
                    }
                    now.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                })
                .bytes(JobBytes::new(0, bytes)),
            )
            .unwrap();
        }
        let r = s.run(g, never()).unwrap();
        assert_eq!(r.stats.forced_starts, 1);
        assert!(big_alone.load(Ordering::SeqCst));
        assert_eq!(budget.used(), 0);
        assert!(r.stats.max_running <= 3, "300-byte jobs: 3 fit in 1000");
    }

    #[test]
    fn depth_first_order_prefers_freeing_bytes() {
        // One thread: the order is the scheduler's choice alone.
        let p = pool(1);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(1));
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut g: JobGraph<()> = JobGraph::new();
        let mut add = |deps: Vec<JobId>, out: u64| {
            let o = Arc::clone(&order);
            g.add(
                JobSpec::new(move |c| {
                    lock(&o).push(c.id());
                    Ok(())
                })
                .deps(deps)
                .bytes(JobBytes::new(out, 0)),
            )
            .unwrap()
        };
        // Two chains of two jobs, then a join.
        let a0 = add(vec![], 100);
        let b0 = add(vec![], 100);
        let a1 = add(vec![a0], 100);
        let b1 = add(vec![b0], 100);
        let _j = add(vec![a1, b1], 0);
        s.run(g, never()).unwrap();
        // a0 first (lowest id), then a1 frees a0's 100 bytes: depth first.
        assert_eq!(lock(&order).clone(), vec![0, 2, 1, 3, 4]);
    }

    #[test]
    fn job_error_and_panic_are_reported() {
        let p = pool(2);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(2));
        let mut g: JobGraph<u8> = JobGraph::new();
        let a = g
            .add(JobSpec::new(|_| Err(JobError::Failed("bad input".into()))))
            .unwrap();
        g.add(JobSpec::new(|_| Ok(1)).deps([a])).unwrap();
        let f = s.run(g, never()).unwrap_err();
        assert_eq!(
            f.error,
            SchedError::Job {
                id: 0,
                message: "bad input".into()
            }
        );
        assert!(f.to_string().contains("bad input"));

        let mut g: JobGraph<u8> = JobGraph::new();
        g.add(JobSpec::new(|_| panic!("boom"))).unwrap();
        let f = s.run(g, never()).unwrap_err();
        assert!(
            matches!(f.error, SchedError::Panicked { id: 0, ref message } if message == "boom")
        );
    }

    #[test]
    fn cancel_stops_new_jobs() {
        let p = pool(2);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(2));
        let cancel = Arc::new(AtomicCancel::<AtomicBool>::new());
        let ran = Arc::new(AtomicUsize::new(0));
        let mut g: JobGraph<()> = JobGraph::new();
        let mut prev = None;
        for _ in 0..50 {
            let (c, ran) = (Arc::clone(&cancel), Arc::clone(&ran));
            let job = JobSpec::new(move |ctx| {
                if ran.fetch_add(1, Ordering::SeqCst) == 4 {
                    c.cancel();
                }
                if ctx.cancelled() {
                    return Err(JobError::Cancelled);
                }
                Ok(())
            });
            let job = match prev {
                Some(p) => job.deps([p]),
                None => job,
            };
            prev = Some(g.add(job).unwrap());
        }
        let f = s.run(g, cancel).unwrap_err();
        assert_eq!(f.error, SchedError::Cancelled);
        assert_eq!(ran.load(Ordering::SeqCst), 5);
        assert_eq!(f.stats.jobs_done, 4);

        // Cancelled before the start: nothing runs.
        let pre = Arc::new(AtomicCancel::<AtomicBool>::new());
        pre.cancel();
        let mut g: JobGraph<()> = JobGraph::new();
        g.add(JobSpec::new(|_| Ok(()))).unwrap();
        let f = s.run(g, pre).unwrap_err();
        assert_eq!(f.error, SchedError::Cancelled);
        assert_eq!(f.stats.jobs_started, 0);
    }

    #[test]
    fn tile_window_counts_pending_writes() {
        let p = pool(4);
        let s = Scheduler::new(
            &p,
            Arc::new(Unlimited),
            SchedConfig {
                run_tokens: 4,
                tile_window: 2,
            },
        );
        let (wtx, wrx) = unbounded::<WindowTicket>();
        // A slow "IO thread" that finishes writes later.
        let io = std::thread::spawn(move || {
            for t in wrx {
                std::thread::sleep(Duration::from_millis(3));
                drop(t);
            }
        });
        let mut g: JobGraph<u32> = JobGraph::new();
        for i in 0..10u32 {
            let wtx = wtx.clone();
            g.add(
                JobSpec::new(move |ctx| {
                    let t = ctx.take_window_ticket().unwrap();
                    assert!(ctx.take_window_ticket().is_none());
                    wtx.send(t).unwrap();
                    Ok(i)
                })
                .tile(true),
            )
            .unwrap();
        }
        drop(wtx);
        let r = s.run(g, never()).unwrap();
        assert_eq!(r.stats.max_tile_window, 2);
        assert_eq!(r.stats.jobs_done, 10);
        io.join().unwrap();
    }

    #[test]
    fn gpu_lane_runs_gpu_jobs_on_its_thread() {
        let p = pool(2);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(2));
        let mut g: JobGraph<String> = JobGraph::new();
        g.add(JobSpec::new(|_| Ok("x".into())).lane(Lane::Gpu))
            .unwrap();
        assert_eq!(s.run(g, never()).unwrap_err().error, SchedError::NoGpuLane);

        let lane = GpuLane::start().unwrap();
        let s = s.with_gpu_lane(&lane);
        let mut g: JobGraph<String> = JobGraph::new();
        let name = || std::thread::current().name().unwrap_or("").to_string();
        let a = g
            .add(JobSpec::new(move |_| Ok(name())).lane(Lane::Gpu))
            .unwrap();
        let b = g
            .add(JobSpec::new(move |c| Ok(format!("{}+{}", c.inputs()[0], name()))).deps([a]))
            .unwrap();
        let c = g
            .add(
                JobSpec::new(move |c| Ok(format!("{}+{}", c.inputs()[0], name())))
                    .deps([b])
                    .lane(Lane::Gpu),
            )
            .unwrap();
        let r = s.run(g, never()).unwrap();
        let out = r.outputs[c].as_deref().unwrap().clone();
        assert!(
            out.starts_with("terrane-gpu+terrane-sched-test-") && out.ends_with("+terrane-gpu"),
            "{out}"
        );
        assert!(lane.submit(Box::new(|| {})));
    }

    #[test]
    fn run_from_a_pool_thread_is_refused() {
        let p = pool(1);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(1));
        let inner = pool(1);
        let f = inner.install(|| s.run(JobGraph::<u8>::new(), never()).unwrap_err());
        assert_eq!(f.error, SchedError::CalledFromPool);
    }

    #[test]
    fn many_independent_jobs_finish_quickly() {
        let p = pool(4);
        let s = Scheduler::new(&p, Arc::new(Unlimited), SchedConfig::for_threads(4));
        let mut g: JobGraph<u64> = JobGraph::new();
        let mut ids = Vec::new();
        for i in 0..2000u64 {
            ids.push(g.add(JobSpec::new(move |_| Ok(i))).unwrap());
        }
        let sum = g
            .add(JobSpec::new(|c| Ok(c.inputs().iter().map(|x| **x).sum())).deps(ids))
            .unwrap();
        let t0 = Instant::now();
        let r = s.run(g, never()).unwrap();
        assert_eq!(r.outputs[sum].as_deref(), Some(&(1999 * 2000 / 2)));
        assert!(t0.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn display_of_errors() {
        for e in [
            SchedError::BadGraph("x".into()),
            SchedError::NoGpuLane,
            SchedError::CalledFromPool,
            SchedError::Cancelled,
            SchedError::Spawn("s".into()),
            SchedError::Internal("i".into()),
        ] {
            assert!(!e.to_string().is_empty());
        }
        assert_eq!(JobError::Cancelled.to_string(), "cancelled");
        assert_eq!(JobError::Failed("f".into()).to_string(), "f");
    }
}
