# M0 gap fixes, round 1, batch 1

Three gaps from the M0 verification, fixed together because they touch the same path (CLI ->
GPU registry -> trial kernels -> CI).

## 1. E9 DoD: `--compute gpu --gpu-allow-software` in strict mode really runs on the GPU

- **Trial kernels moved into the pack library**: `crates/packs/terrane-pack-trial/src/gpu.rs`
  (new module `terrane_pack_trial::gpu`, re-exported `terrane_pack_trial::attach_gpu`). Only
  `terrane_core::gpu` traits, no wgpu (`cargo tree -e normal -p terrane-pack-trial` has none).
  - `pub fn attach_gpu(reg: &mut GpuRegistry)` attaches `trial.noise` and `trial.blur`.
  - `pub struct NoiseKernel`, `pub struct BlurKernel`, `pub static NOISE_KERNEL`, `BLUR_KERNEL`,
    `NOISE_KSPEC`, `BLUR_KSPEC`.
  - Unit tests: specs match the nodes, uniform/table sizes and layout, `attach_gpu` against no
    node info / the trial nodes / an empty registry (refused with a problem each).
  - `tests/gpu_kernels.rs` (feature `gpu-tests`) now imports them; the rule-12 tests are
    unchanged and pass on lavapipe.
- **CLI `gpu_setup`** (`crates/terrane-cli/src/main.rs`):
  `let mut kernels = GpuRegistry::for_nodes(reg); terrane_gpu_kernels::attach(&mut kernels);`
  plus `terrane_pack_trial::attach_gpu(&mut kernels)` with `cfg(any(feature = "trial-nodes",
  test))`. Problems of `GpuRegistry` become `compute: kernel not attached: ...` notes.
- **Interim self-test (deviation, needed)**: the planner only puts a node on the GPU when its
  kernel passed the self-test (plan 2.10; `CpuReason::SelfTestPending` otherwise), and GP2's
  `terrane-gpu::selftest` is still a stub. Attaching the kernels alone therefore still ran
  nothing on the GPU. New in `crates/terrane-cli/src/cmd/eval.rs`:
  `pub fn selftest_kernels(reg: &Arc<Registry>, project: &Project, setup: &Setup, target: NodeId)
  -> Vec<(String, SelftestOutcome)>` and `pub enum SelftestOutcome { Passed, Failed(String),
  Untested(String) }`, `pub const SELFTEST_RES: u32 = 128`. For each node upstream of the target
  (and the target) whose kernel this setup has not tested yet, every kernel output is evaluated
  at 128 px on the CPU and on the GPU (strict, fresh GPU session) and compared with the output's
  `GpuTol`; the result is stored on the executor (`WgpuExecutor::set_selftest`) through the new
  `Setup::selftest: Option<SelftestStore>` hook (`SelftestStore = Arc<dyn Fn(&str, u32,
  SelfTest) + Send + Sync>`, set by `gpu_setup`); `Setup::selftested` remembers the tested type
  ids. One `terrane: GPU self-test of ...` line per kernel on stderr. `evaluate` calls it;
  `run_eval` calls it before counting `gpu_jobs`, so the summary counts only the request's jobs.
  Only `terrane-core` is used (an earlier attempt with `terrane-testkit-gpu`'s checker broke
  GP1c's placement rule: no normal dependency on that crate). **GP2 replaces it** with the real
  self-test and its store.
- **Tests**:
  - `cmd::eval::tests::gpu_software_strict_png_within_tolerance` (unit, feature `gpu`): strict
    GPU setup; asserts both trial kernels are attached, `gpu_jobs > 0` for Noise and Blur, the
    field within `GpuTol::SMOOTH` of the CPU, and the decoded 16-bit PNG within `SMOOTH` plus one
    16-bit step (1/65535). Fails without an adapter unless `TERRANE_GPU_TESTS=skip`.
  - `tests/cli.rs::eval_gpu_software_strict` (binary): Noise, Blur and Stack with
    `TERRANE_GPU_STRICT=1 --compute gpu --gpu-allow-software`; `gpu_jobs > 0` for Noise and Blur;
    each PNG compared with the CPU golden (the checked-in Stack golden, a `--compute cpu` run for
    Noise and Blur) with the same PNG tolerance. Same adapter rule. Measured on lavapipe: max
    difference one 16-bit step.

## 2. GP0 / E0a (I0 change): `terrane_gpu_kernels::attach(reg: &mut GpuRegistry)`

Applied directly (the module list belongs to E0a/I0; this records it, no request file is left
open because the change is done):

- `crates/terrane-gpu-kernels/src/lib.rs`: `pub fn attach(reg: &mut GpuRegistry)` calls every
  module's `attach(reg)`.
- Every module stub (`bake, blur, erosion_tile, horizon, noise, sand, snow, sun_shadow,
  thermal`): `pub(crate) fn attach(_reg: &mut GpuRegistry) {}`.
- `attach_runs` test: attaches nothing and records no problem, with and without node info.
- Still open from E9's handoff: `terrane_nodes::register_all(&mut Registry)` (not part of this
  batch).

## 3. xtask CI runs the CLI binary tests

`xtask/src/ci.rs`: `pub fn runs_cli_binary_tests(selected) -> bool` (true when `terrane-cli` is
selected). Two Gpu-kind steps after "test trial GPU kernels":
`cargo clippy --offline -p terrane-cli --features trial-nodes --all-targets -- -D warnings`
("clippy CLI with trial nodes") and
`cargo test --offline -p terrane-cli --features trial-nodes --test cli -- --test-threads=1`
("test CLI binary (tests/cli.rs)"); `--release` with `--full`. Unit test
`cli_binary_tests_run_when_the_cli_is_selected`.

## Edits outside owned files

`docs/dev/handoff/E9.md` (DoD row, deviation and known issue updated). `Setup` (E9's
`main.rs`) gained the fields `selftest` and `selftested`.

## Test commands

```sh
tools/agent-env.sh GAPS gpu -- cargo test -p terrane-cli -- --test-threads=1 gpu_software
tools/agent-env.sh GAPS gpu -- cargo test -p terrane-cli --features trial-nodes --test cli -- --test-threads=1
tools/agent-env.sh GAPS gpu -- cargo test -p terrane-pack-trial --features gpu-tests --test gpu_kernels -- --test-threads=1
tools/agent-env.sh GAPS headless -- cargo test -p terrane-pack-trial --lib gpu
tools/agent-env.sh GAPS headless -- cargo test -p xtask
```
