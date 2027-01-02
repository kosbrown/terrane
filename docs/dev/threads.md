# Threads: rules for developers

Owner: MT1a. The thread model is defined once, in plan section 2.9 (`docs/PLAN.md`). This page
is the short version for people who write kernels, nodes and engine code, and it says where the
code lives.

## Code

- `crates/terrane-core/src/ops/par.rs`: the parallel helpers. Kernels and nodes use only these.
- `crates/terrane-core/src/eval/threads.rs`: thread counts, the evaluation pool, the IO threads,
  priorities. Only the engine, the CLI and the app call it.
- `crates/terrane-core/tests/par_determinism.rs`: equal bits for 1, 2, 4 and 7 threads; thread
  names; `RAYON_NUM_THREADS`; low priority.
- `crates/terrane-core/tests/kernel_threads.rs`: every parallel kernel of terrane-core gives equal
  bits at 1, 2, 3, 4 and 7 threads; `crates/packs/terrane-pack-trial/tests/threads.rs`: every
  trial node through the job scheduler and the tiled mode at the same counts. A new kernel that
  uses `ops::par` gets a case in `kernel_threads.rs`.
- `kernel_threads.rs::resample_and_pyramid` (M0 close): `ops::resample` (all four filters, one and
  two channels, a one-band call), `ops::pyramid::{downsample, Pyramid::build, residual_transfer}`,
  `upsample` with `DeltaOf`, and `eval::resample_adapter::{adapt_field, box_down}` at 1, 2, 3, 4
  and 7 threads, plus FNV checksums taken from the single-threaded code before the change.
- `crates/terrane-core/benches/par.rs`: the helpers at 1, 2 and 4 threads.

## Rules for kernels and nodes

1. **Use `ops::par`, nothing else.** No rayon calls, no `std::thread`, no `thread_local!`, no
   `available_parallelism`, no reading the thread count. Clippy (`disallowed-methods` in the
   `clippy.toml` copies) rejects these everywhere except `ops/par.rs` and `eval/`.
2. **The result never depends on the thread count.** The helpers cut work into pieces whose size
   is fixed by the code, not by the machine:
   - `for_rows`, `for_rows_mut`, `for_rows_mut_n`, `map_reduce`: bands of `BAND_ROWS = 32` rows.
   - `for_each_chunk`, `map_chunks`: chunks of a size the caller fixes.
   - `for_blocks`, `for_blocks_collect`: blocks of the world pixel grid (`BlockId { bx, by }`
     depends only on the world position, never on the region or the tile).
3. **Sums and other reductions go through `map_reduce`, `map_chunks` or `for_blocks_collect`.**
   They return one value per piece and combine them in index order on the calling thread. Never
   add floats into a shared accumulator, never use atomics on float data.
4. **Randomness is keyed by world cell or world block**: `ops::hash::hash(seed, salt, ix, iy,
   round)`, or `BlockRng::new(seed, salt, id.bx, id.by)` inside `for_blocks`. Never per thread,
   never per band.
5. **Parallel updates are Jacobi** (read the old field, write a new one) or are collected per block
   and merged in block order.
6. **Several output fields at once**: `for_rows_mut_n(&mut [&mut a, &mut b, &mut c], |rows, s| ..)`
   gives the same band of every field as `s[0]`, `s[1]`, `s[2]`, without unsafe code. Fields may
   differ in width and channels, not in height (a different height is a bug and panics).
7. **Sorting**: `ops::par::sort_by_key` is stable, so equal keys keep their order and the result is
   the same for every thread count.
8. **Check `ctx.cancelled()` at least once per band, chunk or iteration.**
9. **Never hold a lock across a parallel call**, and never block a pool thread on IO or on the GPU.
10. `ctx.fetch`, `ctx.coarse` and `ctx.parent` are called on the thread that entered `eval`, not
    inside an `ops::par` closure.

## Threads of a process

| Thread | Name | Count | Created by |
|---|---|---|---|
| Evaluation pool | `terrane-eval-N` | T | `EvalPool::for_plan` |
| Preview pool while a build child runs (app only) | `terrane-solo-0` | 1 | `ThreadRuntime::start` |
| rayon global pool | `terrane-global` | 1 | `init_global_pool` |
| IO | `terrane-io-0`, `terrane-io-1` | 2 | `IoThreads::start` |
| UI, coordinator, GPU lane | `terrane-ui`, `terrane-coord`, `terrane-gpu` | owned by the app, the scheduler and the GPU runtime |
| Build child runner (app only, while a plan or build child runs) | `terrane-build-o` (starts the child, reads its output), `terrane-build-e` (reads its error output) | 2 per child (at most a plan and a build child at once), end with it | `terrane-panel-build` `child::ChildRun::start` (A9) |
| Room for a build (app only, between Build and the start of the child) | `terrane-build-r` (waits until the preview and the cards ended, gives memory back) | 1, at most about 10 s | `terrane-panel-build` `room::Room::start` |
| GPU self-test (app, at start, only when the executor may be used) | `terrane-gpu-selftest` (shows as `terrane-gpu-sel`) | 0 or 1, ends when the probes are done | `terrane-app` `gpu::open_compute`, `terrane_gpu::selftest::spawn_background` |
| Input histogram of a range node (app, HL12; the evaluation itself runs on the evaluation pool) | `terrane-histogram` (shows as `terrane-histogr`) | 0 or 1 (a cancelled job ends at its next cancel check) | `terrane-panel-inspector` `input_histogram::InputHistograms` |
| Card previews of the graph (app, HL19; evaluates on the 1-thread evaluation pool at nice +5) | `terrane-card-preview` (shows as `terrane-card-pr`) | 0 or 1 (a cancelled job ends at its next cancel check) | `terrane-panel-graph` `card_preview::CardPreviews` |
| Live link to Blender (app, HL31; converts and writes each frame, sends it to the socket's clients) | `terrane-live-link` (shows as `terrane-live-li`), `terrane-live-accept` (shows as `terrane-live-ac`; accepts clients and checks their token) | 0 or 1 each: the first while a folder or a socket is on (it stays until the app ends), the second while the socket is on | `terrane-app` `live_link::worker::Worker`, `live_link::server::Server` |
| File dialog of the desktop (app, window only) | `terrane-file-dialog` (shows as `terrane-file-di`); `zbus` starts a helper thread for its connection | 1 for each open dialog, ends with its answer or a cancel in the app (after at most 3 s when the portal does not answer) | `terrane-app` `native_dialog::NativeDialogs::open` |
| State file of debug mode (app, while debug mode is on) | `terrane-state` (writes what runs now, and the free memory, every 2 s) | 1, ends with debug mode | `terrane-app-core` `debug::last_run::Watch` |
| Search for a run that did not end correctly (app, at start) | `terrane-last-run` (shows as `terrane-last-ru`) | 0 or 1, ends when the folder is read | `terrane-app-core` `debug::last_run::Search` |
| Memory of a build (app, while a build runs) | `terrane-build-m` (reads the memory each second, writes it to the report of the build) | 0 or 1, ends with the build | `terrane-app-core` `debug::build_report::Recorder` |
| Earlier builds (app, when the list is open) | `terrane-builds` (reads the facts of the earlier builds) | 0 or 1, ends when the folder is read | `terrane-panel-build` `report` |
| Performance check (app in debug mode, `terrane bench --check`) | `terrane-check` (app only; waits for the engine of the check, which has its own evaluation pool), `terrane-check-m` (measures the memory) | 0 or 1 each, end with the check | `terrane-core` `perf_check` |

Evaluation threads have 8 MB stacks. A test (`only_named_threads_exist`) checks that a process
running pools, a stray `ops::par` call and IO writes has no thread without a `terrane-` name. The
kernel keeps 15 bytes of a name, so `terrane-eval-123` shows as `terrane-eval-12`.

## Thread counts

C = `std::thread::available_parallelism()` (respects cgroups and affinity), read only by
`threads::available_cores()`.

| Role | Auto | Notes |
|---|---|---|
| `Role::AppPreview` | C - 1 (at least 1) | evaluation threads at nice +5 |
| `Role::Cli` (started by hand) | C | low priority off unless `--low-priority` |
| `Role::BuildChild` | C - 1 (Auto or Inherit) | low priority on by default |

Precedence: `--threads`, then `TERRANE_THREADS`, then the setting (Settings > Performance or
the build profile field `threads`). A number is clamped to 1 ..= C; 0 becomes 1. An empty
`TERRANE_THREADS` is ignored; a value that is not `auto`, `inherit` or a whole number is an error
(`ThreadsError::BadSetting`), so the CLI can say so instead of guessing. `RAYON_NUM_THREADS` is
never read: every pool is built with an explicit size.

## Starting the threads

```rust
use terrane_core::eval::threads::{Role, ThreadPlan, ThreadRequest, ThreadRuntime, ThreadSetting};

let mut req = ThreadRequest::from_process(Role::Cli);      // reads TERRANE_THREADS
req.cli = Some("4".parse::<ThreadSetting>()?);             // --threads 4
let plan = ThreadPlan::for_this_machine(&req)?;
let rt = ThreadRuntime::start(plan)?;                      // low priority (if asked), global pool, pools, IO
let sum = rt.eval_pool().install(|| terrane_core::ops::par::map_reduce(h, |rows| ..., |a, b| a + b));
let ticket = rt.io().submit(move || std::fs::write(path, bytes));   // never blocks
let pending = rt.io().pending();                           // the tile window counts this
```

Call `ThreadRuntime::start` once, at the start of `main`, before anything touches rayon (so the
global pool gets one thread) and before other threads exist (so they inherit low priority).

The app calls `rt.set_build_running(true)` when it starts a build child and `false` when it
ends; `rt.preview_pool()` then gives the 1-thread solo pool, so the app and the child together
use at most C evaluation threads. Running jobs finish where they are.

## Priorities

- App evaluation threads: nice +5 (each thread raises its own nice when it starts).
- Low-priority mode (`enter_low_priority`, done by `ThreadRuntime::start` when the plan asks):
  nice at least +10 and the idle IO class on every thread of the process; threads started later
  inherit both. The idle IO class has an effect only with the BFQ disk scheduler; the kernel
  accepts it with any scheduler (tested on a machine with `mq-deadline`). Refusals are listed in
  `LowPriorityReport::warnings` and never fail the call.

## IO threads

`IoThreads::submit(job) -> IoTicket<R>` queues the job on an unbounded queue and returns at once;
`pending()` counts queued and running jobs. A finished tile hands its bytes to the IO threads and
moves on; the tile window counts pending writes, so a slow disk slows the start of new tiles
instead of blocking a pool thread. A panicking job is reported through its ticket
(`ThreadsError::JobPanicked`) and the thread goes on. Dropping `IoThreads` finishes the queued jobs
and joins the threads. `IoTicket::wait` and `IoThreads::wait_idle` block: never call them from a
pool job.

## Adding a helper

New helpers in `ops::par` are additive and allowed after the freeze: ask MT1a's owner with a
file in `requests/`. A helper must keep rule 2: fixed piece sizes and results in index order.
