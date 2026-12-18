# Handoff Q1a: kernel benchmarks and first baseline

Status: done for every kernel that exists in M0; the two light kernels (L1, milestone M1) are rows
marked "not yet built". Commit: "M0 Q1a: Kernel benchmarks and first baseline".

## What was built

`tools/bench/`: crate `terrane-bench`, a workspace of its own (it has a `[workspace]` table), so
the root manifest (I0) did not change. It builds into the shared `target/` through
`tools/agent-env.sh` and uses the root's profiles (copied). `tools/bench/Cargo.lock` was seeded
from the root lock, so it uses the same dependency versions.

`src/lib.rs` (harness, no terrane-core dependency):

```rust
pub const THREADS: [u32; 3] = [1, 2, 4];   pub const SCHEMA: u32 = 1;
pub struct TimeCfg { warmup, min_runs, max_runs, min_time }   // FULL (7-40 runs, >= 1.5 s), QUICK (3 runs)
pub struct Timing { runs_ns: Vec<f64> }  // median_ns, min_ns, max_ns, spread
pub fn median(&[f64]) -> Option<f64>;
pub fn measure(&TimeCfg, impl FnMut()) -> Timing;
pub enum Class { Pointwise, Halo, HorizonScan, Sequential, FlowAccumulation, TiledBuild, None }
    // estimate() -> Option<[f64; 2]>: the 4T-vs-1T rows of plan 2.9; label()
pub enum Verdict { Below, Within, Above, NoEstimate };  pub fn verdict(measured, estimate) -> Verdict  // 5 % tolerance
pub struct ThreadRun { threads, timing, load: Option<f64>, foreign_cores: Option<f64> }
pub struct KernelResult { group, name, what, class, pixels, bytes, ns_px_estimate, note, runs }
    // ns_per_px(t), speedup(t), mb_per_s(t), max_foreign_cores(), verdict(), to_json()
pub struct Missing { .. }  pub struct Machine { .. }
pub struct Report { milestone, machine, kernels, missing, cost_inputs }  // to_json(), to_markdown()
pub struct CpuProbe;  // start(), foreign_cores(): CPU used by OTHER processes during a window
pub fn foreign_cores(machine_ticks, own_ticks, wall) -> f64;
pub fn parse_stat_busy(&str), parse_pid_stat_cpu(&str), parse_loadavg(&str), parse_cpu_model(&str),
       parse_mem_gb(&str), load_1min();  pub fn fmt_ns, fmt_x;
```

`src/main.rs` (binary `terrane-bench`): 27 kernels of terrane-core, each timed in an `EvalPool` of
1, 2 and 4 threads: blur (gaussian sigma 4 and 16, LOD low-pass sigma 64, Horn gradient), noise
(fBm 8 octaves value/gradient/simplex, cellular F1, warp), flow (priority-flood, Rho8 routing,
stack + accumulation, MFD), tile codec (encode and decode of 8 tiles of 1024^2, one tile per job,
for F32Lz4, F32Zstd, U16Zstd), tile store (write and read of 8 tiles), resample (Catmull-Rom up,
area down, pyramid downsample), ops::par (map_reduce, for_rows_mut, sort_by_key). Fields are
1024^2. It also measures the fsync disk write rate and writes:

- `docs/perf/m0/baseline.json`: machine, every kernel with median/min/max ns, runs, spread,
  ns/px, ns/px per thread, speed-up against 1T, MB/s, load and foreign CPU **per thread count**,
  the plan's 4T estimate and the verdict; `not_yet_built` (horizon scan, sun sweep);
  `cost_formula_inputs`.
- `docs/perf/m0/baseline.md`: the table that compares every kernel with plan 2.9, the ns/px
  targets table, throughput and the cost formula inputs.
- `docs/perf/m0/criterion-quick.txt`: one `--quick` run of the existing criterion benches of
  terrane-core (and the empty light stub), to show they run; not load-controlled.

Other agents build on this 4-core machine, so the runner measures the CPU used by other
processes during every point (`/proc/stat` minus this process) and repeats a point above 0.25
cores (`--max-foreign`, `--attempts`). In the recorded baseline every point is at or below 0.24
foreign cores.

## How to use it

```sh
tools/agent-env.sh Q1a -- cargo build --release -j 3 --manifest-path tools/bench/Cargo.toml
target/release/terrane-bench --out docs/perf/m0 --attempts 8      # about 6 min on a quiet machine
target/release/terrane-bench --quick --only noise --out /tmp/x    # smoke test, never record it
```

Run it from the repository root: the tile store under test is a temporary directory in the
working directory (a real disk, not tmpfs). To add a kernel: push a `Kernel` in `kernels()` of
`main.rs` with its plan 2.9 `Class`.

## Results in brief (measured on this machine, 2026-12-18; full table in baseline.md)

- Noise kernels scale as estimated: 3.87-3.97x at 4T (estimate 3.4-3.8x). But fBm with 8
  octaves costs 194-259 ns/px per thread and warp 327, above the 100 ns/px pointwise guideline of
  plan rule 11: noise nodes with many octaves must say so in their docs page (rule 11 allows it).
- Halo filters: blur sigma 16 at 3.09x (within 2.5-3.5x); blur sigma 4 at 2.32x and the Horn
  gradient at 2.34x are below (memory bound, few ns/px); LOD low-pass at 1.52x (its coarse blur
  and Catmull-Rom upsample are not parallel, see resample).
- Flow: priority-flood 0.86-0.94x and stack accumulation 0.72-1.01x (sequential, estimate 1x);
  routing 1.38-1.56x; MFD 1.60-2.02x (above the 1-1.5x estimate).
- Codecs, one tile per job: 3.50-3.96x. f32 lz4 encode 823 MB/s on one thread (B1 target 400).
- Tile store: write 2.66x (page cache, temp file + rename), read 4.03x.
- **resample and pyramid::downsample do not scale (1.00x)**: they have no `ops::par` loop.
  Estimate for pointwise work is 3.4-3.8x. They are fast (1.3-9.4 ns/px), but the LOD low-pass
  and every upsample of coarse results go through them.
- Cost formula inputs (plan 2.5): disk_rate with fsync 311 MB/s (376 in an earlier run);
  parallel efficiency at 4T (medians): pointwise 0.98, halo 0.58, flow 0.39, tile jobs 0.96. The formula `sum(ns_per_px x px) / threads`
  assumes efficiency 1; multiply `threads` by these until Q1b replaces the formula's inputs.
- Light: horizon scan and sun sweep are "not yet built" (L1, M1). The horizon-scan target derived
  from plan 2.6 (8K full resolution in 1-3 min on 4 cores) is 3,576-10,729 ns/px per thread
  (estimate). The plan has no figure for the sun sweep.

## Deviations from the plan

- The plan says "run the criterion benches of core and light in release". The existing criterion
  benches measure 1 and 4 threads only (par: 1, 2, 4) and cannot be told to use other counts
  without editing files Q1a does not own, so the baseline comes from `terrane-bench`, which times
  the same kernels at 1, 2 and 4 threads. The criterion benches were run once (`--quick`) and their
  output is stored; their numbers were taken without load control.
- Horizon scan and sun sweep: not measured (L1 does not exist yet), rows say "not yet built".
- The baseline was built from the working tree at commit 9fca84e, which had another
  agent's uncommitted edits in terrane-core (eval, node, graph, gpu types: none of the measured
  kernels).

## Contract change requests

None. Suggestions for owners (not contract changes): E1/E2 (`ops::resample`, `ops::pyramid`):
move the row loops to `ops::par::for_rows_mut` so resampling scales; Q1b: use the
`foreign_cores` check (or a quiet machine) for its tables.

## Edits outside the owned files

None.

## Known issues

- Run-to-run variation between two full runs on this machine: up to about 30 % for the 4T points
  of short or memory-bound kernels (blur sigma 4: 2.14x then 2.32x; MFD 1.60x then 2.02x;
  stack accumulation 1.01x then 0.72x). Sequential kernels sometimes run slower inside a 4-thread
  pool than in a 1-thread pool (priority-flood 0.86x); the cause (thread migration or memory
  placement) was not investigated.
- The machine is a 4-vCPU VM shared with other agents; the 4T numbers are as good as the
  foreign-CPU check makes them, not a dedicated-machine figure. More than 4 cores: not measured.
- Tile store figures are page-cache figures except `disk_rate (write, fsync)`.
- If the binary is killed, its temporary store directory (`.tmpXXXX`) stays in the working
  directory; delete it.
- `--max-foreign` uses USER_HZ = 100 (true on Linux x86_64).

## Test commands

```sh
tools/agent-env.sh Q1a -- cargo test -j 3 --manifest-path tools/bench/Cargo.toml        # 13 passed
tools/agent-env.sh Q1a -- cargo clippy -j 3 --all-targets --manifest-path tools/bench/Cargo.toml -- -D warnings  # clean
```
