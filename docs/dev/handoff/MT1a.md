# Handoff MT1a: parallel helpers (ops::par) and thread pools

Status: done. Commit: "M0 MT1a: parallel helpers (ops::par) and thread pools".

## What was built

Rules for developers: `docs/dev/threads.md` (the short form of plan 2.9).

`crates/terrane-core/src/ops/par.rs` (API of plan 2.9, plus three small additive helpers):

```rust
pub const BAND_ROWS: u32 = 32;
pub fn band_count(h: u32) -> u32;                         // added
pub fn band_rows(i: u32, h: u32) -> Range<u32>;           // added
pub fn for_rows(h: u32, f: impl Fn(Range<u32>) + Sync);
pub fn for_rows_mut(out: &mut Field, f: impl Fn(Range<u32>, &mut [f32]) + Sync);
pub fn for_rows_mut_n(outs: &mut [&mut Field], f: impl Fn(Range<u32>, &mut [&mut [f32]]) + Sync);
pub fn map_reduce<T: Send>(h: u32, map: impl Fn(Range<u32>) -> T + Sync, fold: impl FnMut(T, T) -> T) -> T;
pub struct BlockId { pub bx: i64, pub by: i64 }
pub fn blocks(r: Region, block_px: u32) -> Vec<(BlockId, Region)>;   // added: the block order
pub fn for_blocks(r: Region, block_px: u32, f: impl Fn(BlockId, Region) + Sync);
pub fn for_blocks_collect<T: Send>(r: Region, block_px: u32, f: impl Fn(BlockId, Region) -> T + Sync) -> Vec<T>;
pub fn for_each_chunk(n: usize, chunk: usize, f: impl Fn(Range<usize>) + Sync);
pub fn map_chunks<T: Send>(n: usize, chunk: usize, map: impl Fn(Range<usize>) -> T + Sync) -> Vec<T>;
pub fn join<A: Send, B: Send>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B + Send) -> (A, B);
pub fn sort_by_key<T: Send, K: Ord>(v: &mut [T], key: impl Fn(&T) -> K + Sync);
```

- Band values in `for_rows_mut` are the band's rows, all channels interleaved, row-major.
- `map_reduce` folds band results left to right on the calling thread; `h = 0` returns `map(0..0)`.
- Blocks: block `(bx, by)` covers world pixels `bx*b .. (bx+1)*b`; order is south to north, west
  to east; each block comes with its part of the region. `block_px = 0` and `chunk = 0` count as 1.
- `for_rows_mut_n` panics if the fields differ in height (a caller bug; `MemBackend` turns it into
  `NodeError::Panic`).
- The helpers run in the calling thread's rayon pool (the evaluation pool inside `install`);
  outside any pool they run in the 1-thread global pool.

`crates/terrane-core/src/eval/threads.rs`:

```rust
pub enum Role { AppPreview, Cli, BuildChild }
pub enum ThreadSetting { Auto, Inherit, Count(u32) }          // FromStr ("auto", "inherit", "4"), Display
pub enum ThreadSource { Cli, Env, Setting }
pub struct ThreadRequest { role, setting, cli: Option<ThreadSetting>, env: Option<String>, low_priority: Option<bool> }
ThreadRequest::new(role) / ::from_process(role)              // from_process reads TERRANE_THREADS
pub struct ThreadPlan { role, cores, threads, source, eval_nice, low_priority }
ThreadPlan::resolve(&req, cores) -> Result<ThreadPlan, ThreadsError> / ::for_this_machine(&req)
pub fn auto_threads(role, cores) -> u32;  pub fn available_cores() -> u32;
pub fn init_global_pool() -> bool;                            // 1 thread "terrane-global"
pub struct EvalPool;  EvalPool::for_plan(&plan) / ::new(prefix, threads, nice_delta); .threads(); .prefix(); .install(f)
pub struct IoThreads; IoThreads::start(); .submit(job) -> IoTicket<R>; .pending(); .wait_idle()
pub struct IoTicket<R>; .try_take() -> Option<Result<R, ThreadsError>>; .wait() -> Result<R, ThreadsError>
pub struct LowPriorityReport { niced, io_idle, warnings };  pub fn enter_low_priority() -> LowPriorityReport;
pub struct ThreadRuntime; ThreadRuntime::start(plan); .plan(); .eval_pool(); .preview_pool();
    .set_build_running(bool); .build_running(); .io(); .global_pool_built(); .low_priority()
pub fn process_thread_names() -> Vec<String>;
pub enum ThreadsError { BadSetting { source_name, value }, Spawn(String), JobPanicked }
consts: ENV_THREADS, EVAL_STACK_BYTES (8 MiB), IO_THREADS (2), APP_EVAL_NICE (5), LOW_PRIORITY_NICE (10),
        EVAL_PREFIX "terrane-eval", SOLO_PREFIX "terrane-solo", IO_PREFIX "terrane-io", GLOBAL_NAME "terrane-global"
```

## How to use it

See `docs/dev/threads.md`, section "Starting the threads". In short: `ThreadRuntime::start(
ThreadPlan::for_this_machine(&ThreadRequest::from_process(Role::Cli))?)?` at the start of `main`,
then `rt.eval_pool().install(|| ...)` around evaluation; kernels call `ops::par::*` only.

## Deviations from the plan

- Additive helpers `band_count`, `band_rows` and `blocks` (plan 2.9 allows additions). They make
  the band and block order explicit for callers and tests.
- The 1-thread preview pool's thread is named `terrane-solo-0`, a name the plan does not give.
- An unparsable `TERRANE_THREADS` is an error, not ignored, so the CLI (E9) can report it. An
  empty value is ignored.
- `ThreadSetting::Inherit` means Auto for every role (for the build child Auto = C - 1, as in the
  table of 2.9). If "Inherit" should copy the app's number, E9 resolves that before calling.
- The thread-count test of plan 2.9 ("during an export") runs pools, a stray `ops::par` call and
  IO file writes, since no export code exists in M0. E5/B1 can reuse
  `threads::process_thread_names()` for the export version.

## Contract change requests

None.

## Edits outside the owned files

- Root `Cargo.toml`: `libc = "0.2.191"` in `[workspace.dependencies]` (already in `Cargo.lock`).
  `crates/terrane-core/Cargo.toml`: `libc.workspace = true`. `Cargo.lock`: `libc` added to the
  terrane-core dependency list. Reason: `setpriority`, `getpriority`, `gettid` and the
  `ioprio_set` syscall for nice +5 / +10 and the idle IO class. The unsafe code is in the private
  module `eval::threads::sys` with `#[allow(unsafe_code)]` and a `// SAFETY:` comment per block.
  Only my hunks were committed; the naga lines another agent added in the same files at the same
  time were left unstaged.

## Known issues

- E0b's `ops::resample` and `ops::pyramid` are still single-threaded; they can move to
  `for_rows_mut` now (E0b's note).
- Nice values: each evaluation thread of the app raises its own nice by 5 when it starts. If the
  app process is already at nice 15 or more, the cap at 19 makes the difference smaller.
- The idle IO class has no effect on this machine (scheduler `mq-deadline`, no BFQ); the call is
  accepted and the test checks that it never fails. Its effect with BFQ was not measured.
- Bench numbers (dev profile, `--quick`, this machine; estimates, not a baseline; Q1a measures):
  for_rows_mut with sin and exp on 1024 x 1024: 17.2 ms / 8.6 ms / 4.6 ms at 1 / 2 / 4 threads;
  sort_by_key of 1 M pairs (including a clone): 69 / 35 / 18 ms; map_reduce sum of 1024 x 1024:
  0.58 / 0.36 / 0.28 ms (memory bound).
- The scheduler's nesting-depth counter and run tokens belong to MT1b (`sched.rs`), not here.

## Test command

```sh
source tools/agent-env.sh MT1a
tcargo test -p terrane-core --lib -- par:: threads::       # 26 tests
tcargo test -p terrane-core --test par_determinism         # 8 tests (3 re-run the binary as a child)
tcargo clippy -p terrane-core --all-targets -- -D warnings
tcargo bench --profile dev -p terrane-core --bench par -- --quick   # 1, 2 and 4 threads
```

At the time of this commit the working tree had uncommitted, not yet compiling edits of another
package in `crates/terrane-core/src/gpu/`; the results above come from a copy of HEAD plus the
MT1a files, built in the shared `target/`.
