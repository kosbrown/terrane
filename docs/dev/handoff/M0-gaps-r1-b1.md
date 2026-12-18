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
  nothing on the GPU. `selftest_kernels` in `main.rs` runs rule 12's `RanOnGpu` + `CpuParity`
  checks (`terrane_testkit_gpu::parity::GpuChecker`, quick tier, 128 px) for each attached kernel
  on the opened executor and stores the result with `WgpuExecutor::set_selftest`. Skipped when
  no kernel is attached or the adapter is not usable. Costs well under a second for the two
  trial kernels on lavapipe. **GP2 replaces it** with the real self-test and its store; the
  feature `gpu` of terrane-cli now also enables the optional dependency `terrane-testkit-gpu`
  (wgpu already comes with `gpu`; `--no-default-features` stays wgpu-free).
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

`crates/terrane-cli/Cargo.toml` (optional dep `terrane-testkit-gpu` under `gpu`), `Cargo.lock`
(that dependency), `docs/dev/handoff/E9.md` (DoD row, deviation and known issue updated).

## Test commands

```sh
tools/agent-env.sh GAPS gpu -- cargo test -p terrane-cli -- --test-threads=1 gpu_software
tools/agent-env.sh GAPS gpu -- cargo test -p terrane-cli --features trial-nodes --test cli -- --test-threads=1
tools/agent-env.sh GAPS gpu -- cargo test -p terrane-pack-trial --features gpu-tests --test gpu_kernels -- --test-threads=1
tools/agent-env.sh GAPS headless -- cargo test -p terrane-pack-trial --lib gpu
tools/agent-env.sh GAPS headless -- cargo test -p xtask
```
