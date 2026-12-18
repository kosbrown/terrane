# M0 gap fixes, round 2, batch 1

Two gaps of E9 / GP1a (plan 2.9 "Multithreading", 2.10 "GPU compute"): the CLI built a new
evaluation pool and GPU lane for every evaluation, ran kernels' CPU parts (`gx.cpu`) on the GPU
lane, encoded on the main thread and wrote files and loaded projects outside the IO threads.

## 1. One evaluation pool, one executor, one GPU lane per process; `gx.cpu` in the pool

- **Engine (E1 contract, additive; change log row 10 of `docs/node-contract.md`)**,
  `crates/terrane-core/src/eval/engine.rs`:
  - `pub fn with_pool(self, pool: Arc<EvalPool>) -> Self`: the engine uses `pool` for requests
    of `pool.threads()` threads instead of creating its own.
  - `pub fn pool_for(&self, threads: u32) -> Result<Arc<EvalPool>, EvalError>`: public form of
    the internal lookup. The internal `pool(threads)` now keys `threads.max(1)` (0 and 1 share).
  - Test `with_pool_is_the_pool_of_its_size`.
- **CLI `Setup`** (`crates/terrane-cli/src/main.rs`) gains `pool: Arc<EvalPool>`,
  `io: Arc<IoThreads>`, `exec: Arc<ParallelExecutor>`:
  - `Setup::from_flags(flags, reg: &Arc<Registry>)` (was `&Registry`) builds the pool with
    `EvalPool::for_plan(&plan)` (names `terrane-eval-N`, the plan's nice), starts `IoThreads`,
    builds one `Engine::new(..).with_pool(pool)` and one `ParallelExecutor` (its GPU lane starts
    at most once), and passes the same pool as `ExecutorOptions::eval_pool` in `gpu_setup`, so
    `gx.cpu` runs in the evaluation pool, not on the lane.
  - `Setup::cpu(reg: &Arc<Registry>, threads) -> Result<Setup, CliError>` (was
    `Setup::cpu(threads) -> Setup`).
  - `cmd::eval::evaluate(project, setup, target, res)` and
    `cmd::eval::selftest_kernels(project, setup, target)` lost their `reg` argument: they run on
    `setup.exec`, whose engine holds the registry. The self-test's CPU and GPU runs use the same
    executor (cache keys carry the backend tag, so a CPU result never answers a GPU step).
  - `TERRANE_THREAD_REPORT=1`: `terrane eval` prints `terrane: thread names: a,b,...` on stderr
    after the evaluation (`main::thread_report`), for the end-to-end checks.

## 2. Project loads and file writes on the IO threads, encoders in the pool

`crates/terrane-cli/src/cmd/eval.rs`, `cmd/info.rs`:
- `load_project(setup, path)` and `terrane info` read the project with
  `Project::load_on(&io, path).wait()` (info starts its own `IoThreads`; `info::run(a, reg, io)`).
- `pub fn export_file(setup, path, encode) -> Result<u64, CliError>`: `export_job(&pool, &io, ..)`
  + `wait_export`. Rasters (`raster_encoding` + `encode_field`), SVG paths and the hillshade are
  encoded inside the pool and written atomically by an IO thread; points (CSV/PLY) are streamed
  to the file by an IO-thread job. Action results (`Image`, `Paths`) go the same way, and the
  node action itself now runs inside the evaluation pool.
- `write_data(d, path, world, norm, setup)` and `describe_result(.., setup)` take the setup.
- New `pub fn raster_encoding(..) -> Result<FieldEncoding, CliError>`, `pub fn io_error`;
  `hillshade_png(f) -> IoResult<Vec<u8>>` (was `Result<_, CliError>`); `encode_raster` is now a
  test-only helper.

## Tests

- `cmd::eval::tests::gpu_kernel_cpu_parts_run_in_the_eval_pool` (feature `gpu`, lavapipe,
  strict): a probe kernel for `trial.noise` calls `gx.cpu` and records the thread name, then
  runs the real trial kernel; two evaluations on one setup; every recorded name starts with
  `terrane-eval-`; the engine's pool for T is the setup's pool.
- `tests/cli.rs::eval_uses_only_the_named_threads`: `--compute cpu --threads 2`; the threads are
  exactly main (`terrane`), `terrane-global`, `terrane-eval-0/1`, `terrane-io-0/1`; output and
  hillshade equal the goldens.
- `tests/cli.rs::gpu_eval_keeps_one_pool_and_one_lane`: `--compute gpu` strict on Blur (the
  self-test plus the request, several evaluations): 2 `terrane-eval-*`, 2 `terrane-io-*`, exactly
  one `terrane-gpu`, no unknown `terrane-*` thread.

## Known issues / notes

- The process-wide thread check is in the end-to-end test (its own process), not in the unit
  test: unit tests run in parallel in one process and each builds its own setup.
- On the GPU path the Vulkan driver (lavapipe/Mesa) starts threads of its own (`llvmpipe-N`,
  `terrane:disk$0`, and unnamed ones that show the process name `terrane`); the test allows and
  prints them, it only forbids unknown `terrane-*` names.

Test: `source tools/agent-env.sh <id> gpu; cargo test -j 3 -p terrane-cli --features trial-nodes`
(and `cargo test -j 3 -p terrane-core --lib with_pool`).
