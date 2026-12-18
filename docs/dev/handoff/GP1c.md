# Handoff GP1c: GPU conformance crate (rule 12)

Status: done. Commit: "M0 GP1c: GPU conformance crate (rule 12)".

Crate `crates/terrane-testkit-gpu` (dev-dependency only, built in `target-gpu/`). Plan sections:
2.3 rule 12, 2.10 "Strict mode for tests" and "Testing without a GPU", 9.

## What was built

- `runner.rs`: one device per test process and the test environment.
  `shared() -> Result<Arc<WgpuExecutor>, String>` (opened once: software allowed, 512 MiB budget,
  2-thread `EvalPool` for `gx.cpu`); `device() -> Option<Arc<WgpuExecutor>>` (panics without an
  adapter, `None` only with `TERRANE_GPU_TESTS=skip`); `device_with(GpuTests, found)`;
  `enum GpuTests { Run, Skip }` (+ `parse`, `from_env`); `serial() -> MutexGuard` (process-wide GPU
  test lock); `cancel_hook(&Arc<WgpuExecutor>)` (calls `cancel_current`); `eval_threads()` (= 2);
  `env_problems()` / `env_problems_of(lp, rust_test_threads, vk_icd, args)` (checks
  `LP_NUM_THREADS=2`, `--test-threads=1`, `VK_ICD_FILENAMES`); `test_threads_from_args`;
  `hash_selftest(&dyn GpuExecutor)` (runs `hash_selftest_source()` and `check_hash_selftest`).
  Constants `TESTS_ENV`, `POOL_THREADS` 2, `LP_THREADS`, `BUDGET`, `LAVAPIPE_ICD`.
- `faulty.rs`: `FaultyExecutor` wraps any `Arc<dyn GpuExecutor>`:
  `new(inner)`, `with_selftest(SelfTest)` (report one self-test state for all kernels),
  `inject(Fault)`, `fail_job(job, error)`, `clear_faults`, `jobs`, `records() -> Vec<JobRecord>`,
  `fired`, `inner`. `Fault { job (1-based), point: FaultPoint, error: GpuError }`;
  `enum FaultPoint { BeforeJob, Upload(n), Dispatch(n), Readback(n), AfterJob }` (+ `ALL`, `label`).
  `JobRecord { job, thread, uploads, allocs, programs, dispatches, readbacks, fault, fired, result }`
  (+ `did_gpu_work`: at least one dispatch and one readback). The job's `GpuCtx` is wrapped, so a
  fault can hit the n-th upload, dispatch or readback, or the end of a job that already set its
  outputs.
- `parity.rs`: rule 12.
  `check_gpu_kernels(register: impl FnOnce(&mut Registry), attach: impl FnOnce(&mut GpuRegistry),
  tier: Tier) -> GpuPackReport`; `GpuChecker::new(node, &'static dyn GpuKernel)` with `.tier`,
  `.only(&[Check])`, `.executor(exec, cancel_hook)`, `.size(px)`, `.world(w)`, `.run() ->
  KernelReport`. `enum Check { Stale, RanOnGpu, CpuParity, TiledWhole, SecondRun, FarCorner,
  Cancel, MaskChain, Faults, TiledFault }` (+ `ALL`, `title`); `enum Outcome { Pass, Fail, Skip,
  Warn }`; `CheckResult`; `KernelReport` (`outcome, failed, passed, failures, is_ok, summary`);
  `GpuPackReport { kernels, problems, notes, skipped }` (`is_ok, summary, assert_ok`);
  `compare_field(reference, got, GpuTol, scale) -> Result<String, String>`;
  `selected_kernels(Option<&str>)`. Constants `QUICK_SIZE` 256, `CANCEL_SIZE` (1024, 2048),
  `CANCEL_AFTER` 30 ms, `SOFTWARE_CANCEL_GATE` 1 s, `PARAM_SETS` (2, 4), `TILED_FAULT_JOB` 5,
  `TILED_FAULT_TILES` 16, `KERNELS_ENV` (`TERRANE_GPU_KERNELS`).
- `chain.rs` (new module, the crate is owned whole): the second GPU node of the chain check,
  `out = in * 0.5` (exact in f32 and WGSL) for one channel (`testkit_gpu.half_scalar`, takes
  Height/Mask/Scalar), Vector2 and Color, with kernels: `register`, `attach`, `type_for(PortKind)`,
  `HALF_WGSL`, `IN`, `OUT`.

What each check runs (all through E1d's `ParallelExecutor` with 2 threads, policy GPU preferred,
the kernel's self-test reported as passed, inputs from the testkit fixture sources):

| Check | Run | Pass when |
|---|---|---|
| Stale | attach to `GpuRegistry::for_nodes` | not stale (quick: warning, full: failure); else all other checks are skipped |
| RanOnGpu | strict GPU run, parameter set 0 | node GPU-tagged, no notice, every GPU job made at least one dispatch and one readback |
| CpuParity | CPU and strict GPU, test region at an odd offset, 2 / 4 parameter sets | every kernel output within its `GpuTol` at its `TolScale` |
| TiledWhole | GPU whole and GPU on the 3 x 3 tiles (odd cuts) | bit-equal for Pointwise, else `tile_tol` |
| SecondRun | two GPU runs on fresh engines | same bits |
| FarCorner | 64 px at the far corner of a 256K grid | finite and within tolerance of the CPU |
| Cancel | GPU request cancelled after 30 ms (grown x2, x4 up to 4096 if it finished first) | returns within 1 s, no notice, kernel not off, device usable after |
| MaskChain | node with a painted disc mask (`fx.mask` or its `mask` input) feeding the half node | both GPU-tagged, chain output within the node's tolerance |
| Faults | each of the 7 `GpuError`s at each `FaultPoint` of job 1, non-strict; plus one strict run | CPU bits, one notice, no GPU-tagged entry of the node in the cache, node CPU-tagged; strict: `EvalError::Gpu` |
| TiledFault | forced tiled request of 16 tiles, fault at GPU job 5 (out of memory at dispatch 1; device lost after the job) | CPU bits of the same tiled request, one notice, none of the 16 GPU tile keys in the cache, one backend per node |

## How to use it

In a kernel crate's tests (dev-dependencies `terrane-testkit-gpu`, the pack under test):

```rust
#[test]
fn rule_12() {
    terrane_testkit_gpu::parity::check_gpu_kernels(
        terrane_pack_basic::register,
        crate::attach,
        terrane_testkit::cfg::Tier::from_env(),
    )
    .assert_ok();
}
// one kernel, some checks:
let r = GpuChecker::new(Arc::new(MyNode), &MY_KERNEL).only(&[Check::CpuParity]).run();
// own GPU test on the shared device:
let _g = runner::serial();
let Some(exec) = runner::device() else { return };   // None only with TERRANE_GPU_TESTS=skip
```

Run with `tools/agent-env.sh <ID> gpu -- cargo test -p <crate> -- --test-threads=1`.

## Definition of done (measured here on lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Wrong constant caught | yes: `CpuParity` fails (x100.1 instead of x100); `RanOnGpu` and `TiledWhole` pass (`a_wrong_constant_is_caught_by_cpu_parity`) |
| Tile-local coordinate caught | yes: `CpuParity` and `TiledWhole` fail; `SecondRun` passes |
| Output set before a failing readback caught | yes: `Faults` fails with "unsupported at readback 1: the result is not the CPU result" (the placeholder is kept and no notice is made); `CpuParity`, `TiledWhole`, `RanOnGpu` pass |
| Silent fallback caught by the ran-on-GPU assertion | yes: a kernel that swallows a GPU error and returns the CPU bits fails `RanOnGpu` ("made 0 dispatches and 0 readbacks"); a kernel whose `supports()` declines fails it too ("did not run on the GPU ... plan says: ...") |
| Fault at tile 5 of 16: no GPU-tagged entry of the node, no layer with two backends | yes, after the fix in `eval/tiled.rs` below (it failed first: tiles 1-4 of earlier windows stayed in the cache) |
| Builds only in target-gpu | `tests/placement.rs::this_test_was_built_in_target_gpu` asserts the test binary lives under `target-gpu/`; `cargo xtask ci` already routes the crate there (`xtask/src/ci.rs` kind Gpu) |
| `cargo tree -e normal` shows no pack depending on it | yes: `cargo tree --workspace -e normal -i terrane-testkit-gpu` lists only the crate itself (asserted in `tests/placement.rs`) |

Good samples (Pointwise noise source; maskable Pointwise filter that uploads its input) pass all
ten checks, bit-equal to the CPU. Whole crate test run: about 2.5 s.

## Deviations from the plan, and why

- `check_gpu_kernels(register, attach, tier)` takes the pack's `register` too (plan: `(attach,
  tier)`): the CPU reference node is needed, and a kernel crate depends on its pack only in tests.
- The process cannot set `LP_NUM_THREADS` or `--test-threads` for itself (changing the
  environment needs `unsafe`; the harness owns its arguments). The test command sets them
  (`tools/agent-env.sh ... gpu` sets `LP_NUM_THREADS=2`); `runner::serial()` serialises GPU tests
  anyway, and `env_problems()` lists what is missing in the report notes.
- Quick tier "only changed kernels": selected by `TERRANE_GPU_KERNELS` (comma-separated type ids)
  set by the caller (CI); unset = all. Computing "changed" from git is the CI's job (xtask, I0).
- Rule 12 forces the self-test result to "passed" through `FaultyExecutor::with_selftest`:
  rule 12 is the parity test itself. The executor's stored self-tests are not touched.
- Cancel: `GpuExecutor::run` has no cancel flag (GP1a request 1), so the check also calls the
  executor's cancel hook (`WgpuExecutor::cancel_current`). Measured 3-18 ms after the cancel.
- Parameter sets of `CpuParity`: 2 (quick) / 4 (full); a later set that the kernel declines
  (`supports` false) is left out with a note, set 0 must run on the GPU.
- Faults injected with `Upload(1)` are skipped for kernels that upload nothing (sources); a fault
  at any other point that never fires is a failure.
- Added module `chain` to the crate's module list (allowed: the crate is owned whole).

## Contract change requests

- GP0 (`docs/gpu-contract.md`), supports GP1a request 1: an additive
  `GpuExecutor::run_cancellable(reserve, &dyn CancelFlag, job)` would let the harness drop the
  cancel hook.
- E1 (`EvalOpts`/`EvalReport`): it would help rule 12 if the report said per GPU step which
  kernel ran and how many jobs it took; today the harness counts through `FaultyExecutor`.

## Edits outside the owned files

- `crates/terrane-core/src/eval/tiled.rs` (E1c), real bug found by `TiledFault`: when a GPU
  attempt failed in a later window of a tiled request, the GPU-made entries that earlier windows
  had stored stayed in the engine cache (E1d's executor removes only the failing batch's
  entries). Fix: on `Replan`, a new private `discard_failed_gpu(engine, plans, report)` removes
  the entries of every earlier window's plan whose step ran the failed kernel on the GPU, and of
  every step after it. 41 lines, no API change. `cargo test -p terrane-core --lib -- eval::tiled`:
  15 pass; clippy clean.

## Known issues

- Only lavapipe was used; speed is not tested (plan).
- The cancel check measures wall time; on a loaded machine the 1 s gate has wide margin (measured
  3-18 ms). A fast kernel can finish before the cancel even at 4096 px; the note then says so and
  the check passes.
- `RanOnGpu` needs at least one dispatch and one readback per GPU job. A future kernel that
  legitimately reads back nothing in some job (none planned) would need an exception.
- Two GPU nodes in one test graph (`MaskChain`) only for field outputs (Height, Mask, Scalar,
  Vector2, Color); a kernel with only other outputs gets a failure there (none exist; id outputs
  are never GPU outputs).
- The full tier was run only through the stale-kernel test; the full sizes (`ConformanceCfg::size`,
  1024 for Pointwise) were not timed here.

## Test command

```sh
tools/agent-env.sh GP1c gpu -- cargo test -p terrane-testkit-gpu -- --test-threads=1
#   lib 20 tests, tests/placement.rs 2, tests/rule12.rs 9 (about 2.5 s); add --nocapture for the reports
tools/agent-env.sh GP1c gpu -- cargo clippy -p terrane-testkit-gpu --all-targets -- -D warnings
tools/agent-env.sh GP1c -- cargo test -p terrane-core --lib -- eval::tiled    # 15 pass (tiled.rs fix)
cargo tree --workspace -e normal -i terrane-testkit-gpu                        # only the crate itself
```
