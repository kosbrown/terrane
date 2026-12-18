# Handoff E1d: Parallel plan executor and backend integration

Status: done. Commit: "M0 E1d: parallel plan executor and backend integration".

## What was built

`crates/terrane-core/src/eval/exec.rs` (plan 2.4, 2.9 "Four levels of parallel work" and
"Memory with parallel jobs", 2.10 "Fallback" and "Structure is always computed on the CPU").

```rust
pub struct ParallelExecutor;                       // over an Arc<Engine>
impl ParallelExecutor {
    pub fn new(engine: Arc<Engine>) -> Self;       // GPU lane started on first GPU step
    pub fn with_gpu_lane(engine: Arc<Engine>, lane: Arc<GpuLane>) -> Self;
    pub fn engine(&self) -> &Arc<Engine>;
    pub fn threads_for(opts: &EvalOpts) -> u32;    // opts.threads, else all cores; >= 1
    pub fn evaluate(&self, g, target: &PortRef, region, opts, cancel) -> ExecOutcome;      // plan + run + re-plan
    pub fn evaluate_with(&self, g, target, region, opts, cancel, snap: &BackendSnapshot) -> ExecOutcome;
    pub fn evaluate_regions(&self, g, target, regions: &[Region], opts, cancel) -> BatchOutcome; // tiles, one graph
    pub fn evaluate_ladder(&self, g, target, rungs: &[Region], opts, cancel) -> Vec<ExecOutcome>; // one snapshot
    pub fn execute(&self, plan: &Plan, opts, cancel) -> ExecOutcome;                    // one run, no re-plan
    pub fn execute_batch(&self, plans: &[Plan], opts, cancel) -> BatchOutcome;
    pub fn run_jobs<O>(&self, threads: Option<u32>, graph: JobGraph<O>, cancel: Arc<dyn CancelFlag>,
                       gpu_lane: bool) -> Result<RunReport<O>, RunFailure>;           // light-map / bake jobs
}
pub struct ExecOutcome { pub result: Result<Data, EvalError>, pub report: EvalReport, pub exec: ExecStats }
pub struct BatchOutcome { pub results: Vec<Result<Data, EvalError>>, pub report: EvalReport, pub exec: ExecStats }
pub struct ExecStats { threads, spans: Vec<ExecSpan>, sched: SchedStats, gpu_jobs, discarded_gpu_entries,
                       peak_reserved, backends: BTreeMap<NodeId, BTreeSet<BackendTag>>, sequential }
pub struct ExecSpan { unit, plan, step, node, what, lane: Lane, thread: String, cached, start, end } // .overlaps()
pub struct MemoryGate;  // impl sched::Reserve: new(Arc<Cache>), with_limit, with_headroom, reserved, peak, limit, headroom
pub fn job_bytes(spec: Option<&NodeSpec>, step: &Step) -> JobBytes;
pub fn layer_bytes(region: &Region, channels: u8, layers: u64) -> u64;
pub fn backends_by_node<'a>(plans: impl IntoIterator<Item = &'a Plan>) -> BTreeMap<NodeId, BTreeSet<BackendTag>>;
pub fn context_closure(plan: &Plan) -> BTreeSet<StepId>;   // prepare steps and everything they read
```

How it works:

- Plans come from E1's planner (`Engine::plan_with`) with one `BackendSnapshot`. Several plans
  (tiles, ladder rungs are run one by one) are merged into units; steps with equal key and node
  are one unit.
- The pull pass of the reference executor runs first (needed steps; stored cache hits are pinned
  and become input-less hit jobs). Every other needed step is one job of `sched::Scheduler`,
  with the step's inputs as deps, plus one sink job per target that keeps the target output.
- A job computes its step with **`Engine::run_step`**, the same code as the reference executor
  (cache insert and pin, mask blend, validation, `catch_unwind`), so results are bit-equal for
  every thread count. Node errors become `Error`/`Blocked` statuses as in the reference;
  independent branches go on.
- Steps planned on the GPU (`backend.is_gpu()` and kind `Eval`) are `Lane::Gpu` jobs: they run on
  the `terrane-gpu` lane thread through `backend::attempt`. A failed attempt ends the run; the
  request is planned again with the same snapshot (the kernel is off now, so the node and every
  step after it get CPU keys), and every cache entry the run stored for the failed kernel's steps
  and their dependants is removed (`exec.discarded_gpu_entries`). Strict mode returns
  `EvalError::Gpu`.
- Before a run, a plan whose `context_closure` holds a GPU-tagged step is refused with a
  `Contract` error; nothing runs. (The planner never makes such a plan; this guards the rule.)
- Memory: each job reserves `job_bytes` (outputs by kind and channels + `mem_layers` x padded
  region scratch) through a `MemoryGate` before it starts; see deviations.
- Called from a rayon pool thread (the scheduler needs a coordinator thread), the request runs on
  the sequential reference executor (`exec.sequential = true`).

## How to use it

```rust
let exec = ParallelExecutor::new(Arc::new(engine));      // or with_gpu_lane(engine, process_lane)
let opts = EvalOpts { threads: Some(3), ..EvalOpts::default() };
let out = exec.evaluate(&graph, &PortRef::new(id, "height"), region, &opts, &CancelToken::new());
let data = out.result?;                                   // out.report as from Engine::evaluate_full
let tiles = exec.evaluate_regions(&graph, &target, &tile_regions, &opts, &cancel); // E1c
let rungs = exec.evaluate_ladder(&graph, &target, &rung_regions, &opts, &cancel);   // preview
```

## Deviations from the plan, and why

- **Memory reservation goes through `MemoryGate`, not E1's `Budget` directly** (2.9). The engine
  already charges the `Budget` for every node allocation and every cache entry; reserving the same
  bytes there again counted them twice and made nodes fail with `OutOfBudget` under load. The gate
  is a separate counter with the budget's limit; a reservation that fits first evicts LRU cache
  entries (`Cache::make_room`) so the real allocations find space.
- **Headroom heuristic in the gate**: a reservation smaller than the largest job of the run is
  admitted only while `reserved + max(bytes, largest) <= limit`. Without it the scheduler, which
  skips a job that does not fit and starts smaller ones behind it (MT1b known issue), filled the
  gate with source outputs of a wide graph and ended in forced starts and `OutOfBudget`.
- A `prepare` step reserves its scratch only (its state size is unknown before it runs).
- A fused Pointwise chain is not one job: each fused step is its own job whose output is not
  stored (the same as E1's reference: intermediates are never stored). The GPU-planned node that
  ends a chain is E1's planner (`fuse.rs`); the test checks it stays a stored step.
- After a failed GPU attempt the jobs already running finish (they are not cancelled); no new job
  starts. Their CPU results are valid cache entries.
- `PreviewSession` (E1's `preview.rs`) still calls `Engine::evaluate_full`. The ladder API with
  one snapshot is `evaluate_ladder`; switching the session over is a change in E1's file
  (request below).

## Contract change requests

- E1 (`preview.rs`): run the ladder through `ParallelExecutor::evaluate_ladder` (or
  `evaluate_with` with one snapshot per edit) so the preview uses the parallel executor.
- E1c (`tiled.rs`): use `evaluate_regions`/`execute_batch` for tile jobs; tile jobs should be
  marked `.tile(true)` with the IO hand-off of the window ticket (not done here: no IO in direct
  mode).
- MT1b (`sched.rs`, optional): reserve a job's output and scratch in one call (the gate sees two
  calls today), and age a waiting big job so the headroom heuristic is not needed.
- The process should own one `GpuLane` (GP1/app); pass it with `ParallelExecutor::with_gpu_lane`.

## Edits outside the owned files

- `crates/terrane-core/src/eval/engine.rs` (E1): visibility only, so the parallel executor runs
  each step with the reference code: `Slot` and its fields, `StepFail`, `Engine::run_step` and
  `Engine::pool` are now `pub(crate)`. No behaviour change.

## Known issues

- Each request has its own gate: two requests at the same time (preview and a bake) can together
  reserve more than the budget; the real budget still refuses (`OutOfBudget`) as before.
- The headroom rule is a heuristic tested on one wide graph (16 branches, 4 MiB budget, peak at
  or under the limit, no forced start at 1, 4 and 7 threads). Not proven for every graph.
- GPU tested only with `MockExecutor` (and a wrapper that fails the n-th job), not on lavapipe.
- `run_jobs` gives light-map and bake jobs the same pool and gate; there is no light-map or bake
  code yet to call it.
- Speed was not measured beyond the overlap test (two 150 ms branches finish in under 290 ms at
  2 and 4 threads).

## Test command

```sh
source tools/agent-env.sh E1d
cargo test -p terrane-core --test exec_parallel          # 12 tests, about 1 s
cargo test -p terrane-core --lib -- eval::exec           # 6 unit tests
cargo clippy -p terrane-core --all-targets -- -D warnings
```

Definition-of-done tests (`tests/exec_parallel.rs`):
`same_bits_as_the_reference_on_stub_graphs_at_1_2_4_7_threads` (11 stub graphs: source, chain,
fused chain, halo, diamond, wide, pull, global with prepare and refine level, mask blend, override,
error/blocked; bits, statuses and computed counts equal the reference),
`two_independent_branches_run_at_the_same_time`, `peak_memory_of_a_wide_graph_stays_under_the_test_budget`,
`gpu_fault_at_any_point_of_a_direct_request_ends_in_the_cpu_result` (fault at lane job 1, 2, 3
with five error kinds, a dispatch fault, strict mode),
`gpu_fault_at_tile_5_of_16_ends_in_the_cpu_result`, `cpu_and_gpu_entries_of_one_node_are_separate_cache_entries`,
`all_rungs_of_one_preview_ladder_use_one_backend_per_node`, `prepare_and_its_inputs_are_never_sent_to_the_lane`,
plus cancel within 100 ms, batches, `run_jobs`, and the pool-thread fallback.
