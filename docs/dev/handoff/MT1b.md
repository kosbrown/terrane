# Handoff MT1b: job scheduler

Status: done. Commit: "M0 MT1b: job scheduler".

## What was built

`crates/terrane-core/src/eval/sched.rs` (plan 2.9: "Four levels of parallel work", "No
over-subscription", "Memory with parallel jobs").

Traits for E1 (and the loom models):

```rust
pub trait Reserve: Send + Sync {
    type Guard: Send + 'static;                          // Drop gives the bytes back
    fn try_reserve(&self, bytes: u64) -> Option<Self::Guard>;
    fn force_reserve(&self, bytes: u64) -> Self::Guard;  // added: "one job always runs"
}
pub trait CancelFlag: Send + Sync { fn is_cancelled(&self) -> bool; }
pub trait Atomic64 / AtomicFlag                           // std impls; loom newtypes in the tests
```

Primitives (generic over `Atomic64`, default `std::sync::atomic::AtomicU64`):

```rust
ReadyCounter::new(n) .complete_one() -> bool /* true exactly once */ .left() .is_ready()
RunTokens::new(t) .try_acquire() .release() .in_use() .capacity() .high_water()
TileWindow::new(cap) .try_enter() .leave() .in_flight() .capacity() .high_water()
ByteBudget::new(limit) (Clone shares) .try_take(b) .force_take(b) .used() .peak() .forced() .limit()
    impl Reserve; BudgetGuard .bytes()
AtomicCancel::new() .cancel(); impl CancelFlag.   NeverCancel, Unlimited (Reserve that never fails)
```

Graph and run:

```rust
pub type JobId = usize;  pub const MAX_NESTING: u32 = 4;  pub const GPU_LANE_NAME = "terrane-gpu";
enum Lane { Pool, Gpu }   struct JobBytes { output: u64, scratch: u64 }   enum JobError { Cancelled, Failed(String) }
JobSpec::new(|ctx: &JobCtx<O>| -> Result<O, JobError>) .deps(ids) .bytes(JobBytes) .lane(Lane) .tile(bool)
JobGraph::<O>::new() .add(spec) -> Result<JobId, SchedError> /* inputs must be added before */ .on_unpin(hook) .len()
JobCtx: .id() .inputs() -> &[Arc<O>] /* deps order, repeats kept */ .cancelled() .take_window_ticket() .forced()
WindowTicket                    // drop = the tile leaves the window (hand it to the IO write)
trait PoolHandle { fn spawn_batch(&self, Vec<Task>) }  // impl for EvalPool and rayon::ThreadPool
GpuLane::start() .submit(task)  // one thread "terrane-gpu"
SchedConfig { run_tokens, tile_window }  SchedConfig::for_threads(t) = (t, 2t)
Scheduler::new(&pool, Arc<R: Reserve>, config) .with_gpu_lane(&lane)
    .run(graph, Arc<dyn CancelFlag>) -> Result<RunReport<O>, RunFailure>
RunReport { outputs: Vec<Option<Arc<O>>> /* sinks only */, stats: SchedStats }
RunFailure { error: SchedError, stats }
SchedStats { jobs_total, jobs_done, jobs_started, max_running, max_nesting, forced_starts, max_tile_window }
SchedError { BadGraph, NoGpuLane, CalledFromPool, Cancelled, Job{id,message}, Panicked{id,message}, Spawn, Internal }
```

How it works: `run` is the coordinator loop (call it on a coordinator thread; a pool thread is
refused). It starts the ready jobs (spawn into the pool through `PoolHandle`, GPU jobs to the
lane), then waits on an event channel (5 ms poll for the cancel flag). A job that finishes on a
pool thread stores its output, unpins inputs whose last consumer it was (reservation dropped,
`on_unpin` hook called), counts down its consumers' `ReadyCounter`s and starts the next jobs
itself with `rayon::spawn` (same pool). GPU-lane completions and window-ticket drops wake the
coordinator instead. No job ever waits for another job. Token changes, window entries and the
"nothing runs" check all happen under one queue lock, so "one job always runs" has no lost
wake-up. Job panics are caught (`SchedError::Panicked`); the first error stops new starts.

Order of ready jobs: most pinned bytes freed by the job's finish, then depth (longest input
chain), then lowest id. A job that does not fit is skipped; smaller ones behind it may start. When
nothing runs, the first ready job is forced (`force_reserve`) and runs alone.

## How to use it

```rust
let pool = EvalPool::for_plan(&plan)?;
let sched = Scheduler::new(&pool, Arc::new(budget), SchedConfig::for_threads(pool.threads()));
let mut g = JobGraph::new();
let a = g.add(JobSpec::new(|_| Ok(field_a())).bytes(JobBytes::new(out, scratch)))?;
let b = g.add(JobSpec::new(|ctx| filter(&ctx.inputs()[0], ctx)).deps([a]))?;
let report = sched.run(g, cancel_token.clone())?;   // report.outputs[b]
```

Tile jobs: `.tile(true)`; inside the job `if let Some(t) = ctx.take_window_ticket() {
io.submit(move || { write(bytes); drop(t); }); }`.

## Deviations from the plan

- `Reserve` has a second method, `force_reserve`, so a forced job is still counted in the budget
  (plan 2.9 names only `try_reserve`). E1's `Budget` must implement both.
- The primitives are generic over `Atomic64`/`AtomicFlag` and the loom models use newtypes over
  loom's atomics, instead of a `cfg(loom)` build: a `--cfg loom` build would rebuild the whole
  shared `target/` for every agent. The scheduler loop itself (mutex + channel) is covered by the
  stress test, not by loom.
- The 3-thread run-token model uses a loom preemption bound of 2 (unbounded it ran for more than
  10 minutes); a 2-thread, 1-token model is complete (unbounded).
- The nesting counter is a per-run map keyed by thread id, not a thread-local: clippy's
  `disallowed_macros` rule for `thread_local!` cannot be allowed for one expansion (neither the
  `#[allow]` on the `eval` module nor one in the file worked). It counts nesting of jobs of the
  same run only.
- GPU lane jobs take no run token (plan: the lane uses almost no CPU); at most one runs at a time.
  The `GpuLane` thread is owned by the caller (one per process); GP1 may run its device work in it.
- `EvalPool` has no `spawn`; the coordinator starts jobs with `install(|| rayon::spawn(..))`,
  which waits until a pool thread takes the closure (short; only on the coordinator).

## Contract change requests

- Optional, for MT1a: `EvalPool::spawn(&self, f)` (a non-blocking `ThreadPool::spawn`) would let
  the coordinator start jobs without the `install` round trip. Not needed for correctness.

## Edits outside the owned files

None. (The other agent's in-progress files under `eval/` and `gpu/` were left alone; only
`eval/sched.rs`, the two test files and this note are committed.)

## Known issues

- A big job can wait behind a stream of small jobs that fit; it runs at the latest when nothing
  else runs (forced). No ageing.
- A job that takes its window ticket and never drops it blocks later tile jobs (the run then ends
  only through the cancel flag).
- Measured on this machine (4 cores, stress test, dev profile): worst cancel latency 1.4-2.1 ms,
  max nesting depth 2-3 at 1 to 8 threads, the whole stress test about 5 s. The wide graph peaks
  at 1.95 GB of the 2 GB budget with 4 threads and no forced start (mock budget, no real
  allocation).
- The priority is recomputed by sorting the ready list on every pump: O(r log r); fine for
  node graphs and tile windows, an estimate for very large graphs (thousands of ready jobs).

## Test command

```sh
source tools/agent-env.sh MT1b
cargo test -p terrane-core --lib -- sched::                   # 19 tests
cargo test -p terrane-core --test sched_loom                  # 8 loom models, about 12 s
cargo test -p terrane-core --test threads_stress -- --nocapture   # 3 tests, about 5 s; prints latency/nesting
cargo clippy -p terrane-core --all-targets -- -D warnings
```
