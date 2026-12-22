# Handoff GP6: CLI gpu commands and the user's GPU benchmark

Status: done (see "Definition of done"; the numbers on this machine are lavapipe plumbing
checks, never speed measurements). Commit: "M3 GP6: CLI gpu commands and the user's GPU
benchmark".

## What was built

`terrane gpu info | selftest | bench` in `crates/terrane-cli/src/cmd/gpu.rs` (arguments,
dispatch, the build without the `gpu` feature) and its submodules `cmd/gpu/{open,info,selftest,
bench,report}.rs`; end-to-end tests `crates/terrane-cli/tests/gpu_cli.rs`; the bench project and
the smoke test in `tools/gpu-bench/`; the user guide `docs/perf/gpu/README.md`.

### `terrane gpu info [--json] [--gpu-adapter NAME|INDEX] [--gpu-mem SIZE] [--gpu-allow-software]`

Opens no device. Lists every Vulkan adapter (index, name, kind, vendor, device, driver; software
adapters marked), then for the adapter the choice picks (`TERRANE_GPU_ADAPTER` /
`TERRANE_GPU_ALLOW_SOFTWARE`, overridden by the flags; GP1a's `adapter::pick`): the driver, the
limits of the capability record, r32float storage and timestamps, the memory heaps (GP1b's
query), the adapter's wgpu features, the problems that keep the runtime from using it, the GPU
memory budget (`--gpu-mem` clamped, else the Auto rule), and what the GPU store holds for this
adapter and driver (record file, self-tests passed/failed, calibration and whether it came from
a software adapter, the benchmark mark). `--json` gives one object
`{adapters, chosen: {index, caps, heaps, features, problems, budget_bytes, budget_source, store},
message}`. Without a usable adapter: `chosen none` and a sentence that says why and that the CPU
is used (with a hint about `--gpu-allow-software` when only software adapters exist); exit 0.

### `terrane gpu selftest [--json] [adapter flags]`

GP2's self-test of every attached kernel, run fresh (`selftest::run` with no store), applied to
the executor and then stored (passed and failed results; "not tested" ones are not stored, GP2's
rule). One line per kernel: key, outcome, max, RMS, detail; `--json` gives
`{adapter, kind, driver, store, kernels: [...]}`. A failed kernel is a result, not an error
(exit 0). No usable adapter: exit 1, the message names `terrane gpu info` and
`--gpu-allow-software`.

### `terrane gpu bench [--out DIR] [--quick] [adapter flags]`

1. Self-test (as `selftest`); only kernels that pass are timed.
2. Kernel table: GP2's `calibrate` of each passed kernel **alone** at 1K, 2K and 4K (`--quick`:
   1K, one timed run), median of 3 timed runs after a warm-up: GPU ns/px (transfers and fixed
   cost taken out), CPU ns/px (Auto thread count of the app, GP2's rule), whole GPU job and CPU
   node in ms, and the speed-up `cpu_ms / gpu_job_ms`. Timing one kernel at a time lets the
   report name the kernel and size that set the **longest single dispatch** (the executor's
   running `max_strip_us`); above 100 ms it is marked ("the desktop may stutter").
3. Transfers: a calibration with no kernel gives the upload and readback rates and the fixed
   cost of a job; with the 1K kernel timings and GP2's strip-height rule it is the calibration
   that is stored (`merge_calibrations`).
4. A small tiled build of `tools/gpu-bench/bench.terrane` (Noise -> Thermal Erosion -> Blur ->
   Occlusion, two RAW f32 Output nodes; compiled into the binary with `include_str!`) with
   "GPU preferred" and on the CPU, cache bypassed (1024 px in 16 tiles of 256; quick 256 px in
   4 tiles of 128), in `<out>/terrane-gpu-bench-build/` (removed afterwards). Reported: both
   times, the nodes the plan put on the GPU, the GPU jobs the GPU build ran, fallbacks, and per
   output the largest and RMS difference, in the file's units and relative to its range; the
   largest relative difference is `largest_difference`.
5. Thread scaling of three CPU kernels (Noise, Blur, Thermal Erosion) on GP2's probe inputs at
   1024 px (quick 512) with 1, 2, 4 (those below the core count) and all cores, in pools named
   `terrane-bench-N`.

Writes `terrane-gpu-report.json` and `terrane-gpu-report.md` into `--out` (default `.`, created
if missing) and prints a short summary. The JSON's first field `notice` and the Markdown's first
line say what the numbers are; on a software adapter: "Software adapter: these numbers are not a
speed measurement (plumbing check only); the calibration and the benchmark mark are not
stored." On a hardware adapter with a store folder, the merged calibration and the benchmark
mark (`AdapterRecord::bench_report` = the JSON report's absolute path) are stored after the
report is written; if storing fails the report is rewritten with the reason. A failed step
becomes a note in the report; only "no usable GPU" (exit 1) and an unwritable `--out` (exit 1)
fail the command.

### Report format (`format: "terrane.gpu-report"`, `version: 1`)

`notice, format, version, speed_measurement, terrane_version, created_unix_s, quick, machine
{os, arch, cores, cpu_threads}, adapter {name, kind, software, vendor, device, driver,
driver_info, store_id}, caps, heaps, budget_bytes, selftest [...], transfers {upload_mb_s,
readback_mb_s, fixed_job_ms}, kernels [{key, label, sizes [{side, gpu_ns_per_px, cpu_ns_per_px,
gpu_job_ms, cpu_ms, gpu_speedup}]}], longest_dispatch {ms, kernel, side, over_limit, limit_ms},
tiled_build {res, tile, tiles, cpu_s, gpu_s, gpu_nodes, gpu_jobs, fallbacks, outputs [{file,
max_abs, rms, range, max_rel}], largest_difference}, thread_scaling [{key, label, side, runs
[{threads, ms, speedup}]}], stored {calibration, benchmark_mark, store_file, reason}, notes`.
The structs are `cmd::gpu::report::Report` (serde, both directions).

### Guide and smoke test

- `docs/perf/gpu/README.md`: one page for the user: install a Vulkan driver, `terrane gpu info`,
  `terrane gpu selftest`, `terrane gpu bench --out ~/terrane-gpu`, send back
  `terrane-gpu-report.json`; what the software notice means, `--quick`, where the measurement is
  stored and how to clear it.
- `tools/gpu-bench/smoke.sh [--bin PATH] [--out DIR] [--full]`: the three commands on lavapipe
  with a private store; checks exit codes, the JSON (adapter kind Software, `speed_measurement`
  false, the notice), the Markdown's first line, that no mark and no calibration were stored,
  and, with no Vulkan driver, info exit 0 with the message and bench exit 1.

## Edits outside the owned files

- `crates/terrane-cli/src/main.rs` (E9): the stub `GpuCommand` enum removed; `Command::Gpu`
  takes `cmd::gpu::GpuCommand` and dispatches to `cmd::gpu::main`; the GP6 rows removed from
  the stub test (`stubs_report_their_owner` keeps X1). The subcommand names `info`, `selftest`,
  `bench` are unchanged (`every_subcommand_is_declared` still passes).
- New files next to my owned `gpu.rs`: the folder `crates/terrane-cli/src/cmd/gpu/` (its
  submodules: one 600-line file would not read well) and the test file
  `crates/terrane-cli/tests/gpu_cli.rs`.
- No Cargo.toml change: `terrane-gpu`, `terrane-gpu-kernels`, `serde` and `tempfile` were
  already dependencies; wgpu's `Adapter::features().iter_names()` is called through
  `terrane_gpu::adapter::enumerate` without a direct wgpu dependency.

## Deviations from the plan, and why

- **Software adapters store nothing** (DoD: the benchmark mark is not set). I also do not store
  the calibration of a software adapter: GP2's `install` would use it as a measured cost model
  and its numbers are not a speed measurement. The self-test results are stored on any adapter
  (they are correctness results, as GP2 stores them).
- **Kernel table method**: `calibrate` is called per kernel and size (plus one transfer-only
  call), not once for all kernels, so the longest dispatch can be attributed. Each call also
  measures transfers (16 MiB, a few jobs): a few hundred ms extra per kernel and size on a real
  GPU. The stored calibration is the merge (transfers of the transfer-only call, kernels at 1K).
- `--quick` (1K only, one timed run, a 256 px build, 512 px scaling) is my addition for the
  smoke test; its report says `quick: true` and the guide says not to send it.
- `selftest` and `info` take `--json`; the adapter flags are a separate `AdapterFlags` (the
  three GPU flags of `EvalFlags`; `--threads` and `--compute` mean nothing here).
- No new user-visible labels (the CLI texts are not in docs/names.md); `cargo xtask names`
  unaffected.

## Observation for B2 (not changed)

In the tiled build of the bench project the plan's backend tags (`BuildPlan::backends`, also
`terrane plan`) name only **Occlusion** on the GPU; the materialised ("stored") nodes Noise and
Blur are tagged `cpu` even with "GPU preferred" and a passed self-test, and Thermal Erosion at
`res = sim_res` has no refine level for its kernel. Yet the GPU build ran 112 GPU jobs (full
run) and its height file differs from the CPU build by up to 2.4e-4 m, so more work runs on the
GPU than the tags say. The report shows both (`gpu_nodes`, `gpu_jobs`); whether the tags of
materialised nodes are right is B2's call.

## Measured on this machine (lavapipe, debug build, NOT speed measurements)

`--quick` run (`LP_NUM_THREADS=2`, other agents compiling at the same time): 28 s wall. Upload
3232 MB/s, readback 325 MB/s, fixed 0.22 ms/job. At 1K: blur GPU 200 ns/px vs CPU 19, noise 159
vs 108, occlusion 1959 vs 1148, thermal 1550 vs 2288 (CPU 3 threads, debug). Longest dispatch
40.7 ms (noise at 1K). Tiled build 256 px: CPU 1.27 s, GPU 1.55 s, largest difference 4.2e-7 of
the range (occlusion; height 1.2e-4 m of 2048 m). Thread scaling on a loaded 4-core machine is
noise (debug build, other builds running). Real numbers come from the user's machine.

Full run (`terrane gpu bench --gpu-allow-software`, debug build, under the shared big-evaluation
lock): exit 0, **786 s** wall, **peak RSS 5.2 GiB** (lavapipe's "device" memory is host memory,
and the 4K probes of occlusion and thermal erosion hold several 64 MiB layers on both sides). 4K
numbers: blur GPU 170 vs CPU 18 ns/px, noise 101 vs 109, occlusion 2015 vs 1584, thermal 479 vs
843. Longest dispatch **310 ms** (thermal erosion at 4096 px, marked: lavapipe keeps the fixed
64-row strips). Tiled build 1024 px in 16 tiles: CPU 37.1 s, GPU 34.3 s, 112 GPU jobs, 0
fallbacks, largest difference 6.0e-7 of the range (occlusion; height 2.4e-4 m of 2048 m). On a
user machine with a release build the run should take a few minutes; the 4K CPU timings of
occlusion and thermal erosion dominate.

## Definition of done

| Item | Met | Evidence |
| --- | --- | --- |
| All three commands run on lavapipe with --gpu-allow-software and exit 0 | yes | `info_and_selftest_run_on_lavapipe`, `quick_bench_on_lavapipe_writes_a_report_and_stores_no_mark` (tests/gpu_cli.rs); smoke.sh; the full (non-quick) bench run above, exit 0 |
| No adapter: clear message, exit 0 (info) / 1 (bench) | yes | `info_without_a_driver_says_so_and_exits_0`, `bench_and_selftest_without_a_driver_exit_1_with_a_message` (VK_ICD_FILENAMES to nothing; also in the build without the `gpu` feature); smoke.sh checks 8-10 |
| The report parses as JSON and names the adapter type | yes | the quick-bench test parses it, `adapter.kind == "Software"`; unit test `the_json_round_trips_and_names_the_adapter_type` |
| A software report says in its first line that it is not a speed measurement and does not set the benchmark mark | yes | JSON first field `notice` and Markdown line 1 checked by the test and smoke.sh; the store record after the bench has `bench_report: null` and `calibration: null` |
| The guide tells the user what to run and which file to send back | yes | docs/perf/gpu/README.md (`info`, `selftest`, `bench --out ~/terrane-gpu`; send `terrane-gpu-report.json`) |

## Known issues

- Only lavapipe tested; no hardware adapter on this machine, so the "stores the calibration and
  the mark" branch is covered by a unit test of the merge and by the code path, not end to end.
- The thread-scaling and CPU numbers depend on the build profile; the user must run a release
  build (the guide says "the `terrane` program of the build you were given").
- The longest dispatch is attributed to the kernel whose timing raised the running maximum; a
  kernel whose longest strip is below an earlier maximum is not listed separately.

## Test command

```sh
# unit tests (report, merge, info text) and the end-to-end tests (lavapipe, feature gpu)
tools/agent-env.sh GP6 gpu -- cargo test -j 2 -p terrane-cli --bin terrane --test gpu_cli
tools/agent-env.sh GP6 gpu -- cargo clippy -j 2 -p terrane-cli --all-targets -- -D warnings
# without the gpu feature
tools/agent-env.sh GP6 headless -- cargo test -j 2 -p terrane-cli --no-default-features --test gpu_cli
# smoke test of the built binary
tools/gpu-bench/smoke.sh --bin target-gpu/debug/terrane
```
