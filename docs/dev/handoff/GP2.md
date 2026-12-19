# Handoff GP2: GPU self-test, calibration and measured cost model

Status: done. Commit: "M2 GP2: GPU self-test, calibration and measured cost model".

Plan 2.10 ("Self-test", "Backend choice", "Sliced dispatch"). Files:
`crates/terrane-gpu/src/{selftest,calibrate,store}.rs`, `crates/terrane-core/src/eval/cost.rs`,
`crates/terrane-gpu/tests/policy.rs`. Tested on lavapipe only (no hardware GPU here).

## What was built

- `store.rs`: `AdapterKey` (adapter name, vendor, device, kind, driver, driver info; `of(&GpuCaps)`,
  `id()` = the 16-hex device hash of the backend tag, `describe()`); `SelfTestRecord { state,
  max_abs, rms, outliers, probe_px, detail }` (differences in units of the output scale);
  `AdapterRecord { version, key, selftests: "<type_id>@<kernel_version>" -> record,
  calibration: Option<Calibration>, bench_report: Option<String> }` (+ `selftest`,
  `set_selftest`, `has_bench_report`); `GpuStore` (`new`, `default_dir_from`, `default_dir`
  = `$XDG_CACHE_HOME/terrane/gpu` or `$HOME/.cache/terrane/gpu`, `from_env` (also
  `TERRANE_GPU_STORE`), `path`, `load`, `load_or_empty`, `save` (atomic: temp file + rename),
  `update`); `StoreError { Io, Parse, Version, OtherAdapter }`; `STORE_VERSION` 1. One JSON file
  per adapter + driver. A bad file is reported and ignored (treated as empty), never trusted.
- `selftest.rs`: `probe(exec, node, kernel, side) -> KernelResult` (256 x 256 px probe at an odd
  world offset, deterministic inputs from the node's input plan, CPU node vs strict GPU attempt,
  compared per kernel output with `GpuOutput::tol` at its `TolScale`); `run(exec, nodes, kernels,
  store) -> SelfTestReport` (stored results reused, missing ones probed and stored);
  `SelfTestReport { key, results, store_error }` + `probes_run`, `get`, `notices` (one sentence
  per failed kernel), `apply(&WgpuExecutor)`; `load_stored(exec, kernels, store)` (at start);
  `spawn_background(exec, nodes, kernels, store) -> JoinHandle<SelfTestReport>` (thread
  `terrane-gpu-selftest`, applies its results when done); `Outcome { Passed, Failed, NotTested }`;
  helpers `probe_region`, `probe_field`, `probe_backend`, `probe_outputs`, `run_gpu`;
  constants `PROBE_SIDE` 256, `PROBE_PX` 8 m, `PROBE_ORIGIN`, `PROBE_SEED`.
- `calibrate.rs`: `calibrate(exec, nodes, kernels, &CalibrateOptions) -> Calibration`: fixed cost
  per job (8 x 8 alloc, one fill dispatch, readback), upload and readback rates (16 MiB), GPU
  ns/px of every kernel at 1024 (median after a warm-up, fixed cost and modelled transfers
  subtracted), CPU wall ns/px of its node at 1024 in an `EvalPool` of the Auto thread count
  (`auto_threads(AppPreview, cores)`; the Threads setting is never read), strip height.
  `Calibration { table: CostTable, kernels: Vec<KernelTiming>, strip_rows, side, cpu_threads,
  software, adapter_kind, notes }` + `is_speed_measurement()` (false on software),
  `cost_model()`, `summary()` (starts with "Software adapter: these numbers are not a speed
  measurement" on lavapipe). `strip_rows_for(kind, ns_per_px, width, target_ms)` (35 ms target
  over a 2048 px grid, multiple of 8, 8..1024; software and unusable numbers: 64).
  `store_calibration`, `load_calibration`, `cost_model(store, caps) -> Arc<dyn CostModel>`
  (measured when a usable calibration is stored, else `StaticCost`), `apply_strip_rows`
  (hardware only).
- `eval/cost.rs` (core): `MeasuredCost` (`new(CostTable)`, `table`, `is_usable`, `verdict`,
  `to_json`, `from_json`; implements `CostModel`: `t_gpu < 0.7 x t_cpu`, static `min_px` rule for
  kernels without a usable calibration), `CostVerdict { Measured { t_gpu_ns, t_cpu_ns, gpu },
  Static { min_px, gpu } }` with a Display text for the inspector. No thread input anywhere.

## How to use it (app / CLI integration, not done here)

```rust
let exec = Arc::new(WgpuExecutor::open(opts)?);
let store = GpuStore::from_env();
if let Some(s) = &store { let _ = selftest::load_stored(&exec, &kernels, s); }   // known results now
let cost = calibrate::cost_model(store.as_ref(), exec.caps());                   // measured or static
if let Some(c) = store.as_ref().and_then(|s| calibrate::load_calibration(s, exec.caps())) {
    calibrate::apply_strip_rows(&exec, &c);
}
let h = selftest::spawn_background(exec.clone(), nodes.clone(), kernels.clone(), store.clone())?;
// later (poll h.is_finished()): for n in h.join()?.notices() { show once }
// takes effect at the next BackendSnapshot::take (next edit or build)
// GP6 `terrane gpu bench`: let c = calibrate::calibrate(&exec_dyn, &nodes, &kernels, &Default::default())?;
//   calibrate::store_calibration(&store, exec.caps(), &c)?; store.update(&key, |r| r.bench_report = Some(path))?;
// "Auto after benchmark": ComputePolicy::after_benchmark(record.has_bench_report())
```

## Definition of done (lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| A kernel with a planted wrong constant fails the self-test and is not chosen | yes: the trial noise kernel with `v * u.scale * 1.01` swapped into its WGSL fails (max 1.39e-3, rms 1.20e-3 of the scale, all 65,536 values outside 2e-5), one notice, stored as failed, not probed again; the plan gives `CpuReason::SelfTestFailed` and `run_node` computes on the CPU with 0 GPU attempts. The real trial kernels pass (noise max 2.98e-8, blur exact) |
| A changed driver string runs the self-test again | yes: same device with another `driver_info`: new key, both probes run again, two separate files; a third run with that driver runs none |
| The calibration file round-trips | yes: lavapipe calibration stored and loaded equal (`calibration_runs_on_lavapipe...`), plus a unit round trip; f64 values exact |
| Synthetic CostTable: CPU for a 256 px session, GPU for a 4096 px noise job, same for every thread count | yes: `CpuReason::Cost` at 256, GPU at 4096, planned inside `EvalPool`s of 1-7 threads, all answers equal (the static model would pick the GPU at 256 for the trial kernel) |
| Auto never picks a software adapter unless forced | yes: `pick` gives `OnlySoftware` and `WgpuExecutor::new` gives `None` without the switch; with the switch off in the caps, Auto and GPU preferred plan `SoftwareAdapter` even with a calibration that favours the GPU and a passed self-test; forced, Auto picks it at 4096 |
| Nothing on this machine is reported as a speed measurement | yes: the lavapipe calibration has `software: true`, `is_speed_measurement() == false`, its summary starts with the warning, its strip height stays 64 and is never applied |

Also tested: the background self-test applies results; a snapshot taken before keeps
`SelfTestPending`, the next one plans the GPU; "Auto after benchmark" is CPU only until a bench
report path is stored.

## Measured speeds

None. lavapipe numbers printed by the test (plumbing only, not speeds): upload ~3.4 GB/s,
readback ~0.57 GB/s, fixed 0.5 ms per job; trial.noise GPU 21 ns/px vs CPU 3.9 ns/px, trial.blur
GPU 194 ns/px vs CPU 27 ns/px (3 threads). On a software adapter the GPU path is slower, as the
plan expects.

## Deviations from the plan, and why

- **Not-tested outcome.** A probe that cannot be built (required non-field input, CPU node
  error, failed `prepare` of a Global node) or that ends in a possibly passing GPU error (out of
  memory, device lost, timeout, cancel) is not stored: the node stays on the CPU (`Pending`) and
  the probe runs again at the next start. Validation, non-finite and unsupported errors, and
  results outside tolerance, are stored as failed. A kernel whose `supports()` refuses the
  default parameters is not tested.
- **Global nodes** are probed with `prepare` run on the probe region itself (no separate S pass).
  No Global kernel exists yet (GP4b); if its `prepare` cannot run on 256 px, it is not tested.
- **Calibration is not run automatically.** It runs when called (GP6 `terrane gpu bench`, or the
  app). Without it the static rule stays (the plan's cut order allows this).
- **Readback rate** includes one fill dispatch over the readback buffer (small next to the copy).
- The self-test of one kernel uses the executor's lane like any job; it does not block the UI.

## Contract change requests

None. `docs/gpu-contract.md` unchanged. Note for A0/A11 and E9/GP6: `GpuStatus.bench_report` is
still `false` in `WgpuExecutor::status` (GP1a's file); set it from
`AdapterRecord::has_bench_report()`.

## Edits outside the owned files

- `crates/terrane-gpu/Cargo.toml`: dev-dependency `terrane-pack-trial` (the trial kernels and
  nodes for `tests/policy.rs`); `Cargo.lock` gains that one line.

## Known issues

- Only lavapipe tested. The self-test on a real driver is the user's (plan).
- The app (`crates/terrane-app/src/gpu.rs`) and the CLI do not call the self-test or the store
  yet (A0/A11, GP6); `terrane gpu info|selftest|bench` stay GP6's (M3).
- Probe inputs are synthetic (ramp + texture); a kernel bug that only shows on other inputs or
  parameters passes the self-test (rule 12 covers parameter sets on lavapipe).
- `cpu_threads` of the calibration is C - 1 (app and build child Auto); a CLI run with C threads
  is a little faster than the stored number.

## Test command

```sh
tools/agent-env.sh GP2 gpu -- cargo test -p terrane-gpu -- --test-threads=1 --nocapture
#   lib 59 (store 5, selftest 2, calibrate 4 new), tests/policy.rs 8, faults 6, robust 8, runtime 16
source tools/agent-env.sh GP2 headless && tcargo test -p terrane-core --lib -- eval::cost   # 5
tools/agent-env.sh GP2 gpu -- cargo clippy -p terrane-gpu --all-targets -- -D warnings
```
