# M2 verification: GPU

Adversarial check of GP2, GP3, GP4a and GP4b and of their use in the app and CLI. Verifier,
2026-12-19. Machine: 4 cores, no GPU, lavapipe (`LP_NUM_THREADS=2`).

## Defect found and fixed

| Defect | Evidence | Fix (commit "M2 verify gpu: app runs the kernel self-test") |
|---|---|---|
| The app never ran the GPU self-test, so no node ever ran on the GPU in the app, whatever the policy (`--compute gpu --gpu-allow-software` included). Every kernel stayed `SelfTest::Pending` and the planner answered `CpuReason::SelfTestPending`. Plan 2.10 says the self-test runs at first start. | `grep` showed no caller of `terrane_gpu::selftest` outside its tests; `WgpuExecutor::selftest` defaults to `Pending`. | `gpu::open_compute` (A0's file): when the executor may be used (hardware, or software allowed), it loads the stored results of this adapter and driver at once, then probes the missing kernels on a background thread `terrane-gpu-selftest`. That thread applies the results and logs one warning per failed kernel. `ComputeRequest.store_dir` (None: `TERRANE_GPU_STORE` or `$XDG_CACHE_HOME/terrane/gpu`) and `ComputeOpen.selftest` (the join handle) were added. When software is not allowed, no probe runs. Test `allowed_software_adapter_runs_the_kernels_after_the_selftest`: Noise, Blur and Thermal Erosion pass on lavapipe. After that, Auto and GPU preferred plan all three on the GPU at 2048 px, and CPU only keeps the CPU. A second start reads the store and runs 0 probes. |

Checked by hand: `terrane-app --offscreen --gpu-allow-software` logs "self-test: 0 of 3 kernels
known", then "ran 3 probe(s)". The store holds `basic.noise@1`, `basic.blur@1` and
`erosion.thermal_erosion@1`, all Passed (max 3e-8, 0, 3e-8 of the scale). The next start says
"3 of 3 kernels known". Without the switch there is no self-test, and Auto stays on the CPU.

Also edited: `main.rs` and `eframe_host.rs` (field `store_dir: None`, the handle is dropped, so the
thread is detached). `docs/dev/threads.md` has a new row for `terrane-gpu-selftest`.

## Checked, holds

- Quick tier: `terrane-gpu` (lib 59, faults 6, policy 8, robust 8, runtime 16),
  `terrane-gpu-kernels` (lib 19, blur 7, noise 6, thermal 8) and `terrane-testkit-gpu`. All pass.
- Full tier: rule 12 for noise, blur and thermal (`TERRANE_TIER=full`, strict). All pass.
- Fallback on injected faults (`faults.rs`, testkit-gpu faulty executor). Passes.
- "Auto after benchmark" is CPU until a bench report is stored (`policy.rs`). Software is never
  used unless allowed.
- GPU contract part B is still DRAFT and the change log says it freezes after GP5 (M3). That is
  correct.
- Thread names: one `terrane-gpu` lane (`GPU_LANE_NAME`). The self-test thread has a
  `terrane-` name.

## Not fixed (reported)

- **The CLI still uses its interim self-test** (`cmd/eval.rs::selftest_kernels`, whose comment
  says GP2's self-test is a stub). It is not GP2's `selftest::run`, it stores nothing between
  runs, and for Thermal Erosion it probably tests nothing on the GPU. It evaluates the whole world
  at 128 px, a rung at or below S, where the tile phase does no GPU work (GP2's own probe uses a
  4x coarser `prepare` for this reason). I did not run this to confirm it. It belongs to GP6
  (`terrane gpu selftest`, M3) or E9.
- `WgpuExecutor::status().bench_report` is still always `false` (GP1a's file; GP6/A11 in M3).
- The app's `ComputeHandles::setup` always uses `StaticCost`, not
  `calibrate::cost_model(store, caps)`. No calibration is ever made in M2 (GP6 bench, M3), so the
  result is the same today.

## Test command

```sh
tools/agent-env.sh verify-gpu app -- cargo test -p terrane-app --bin terrane-app gpu:: -- --test-threads=1
tools/agent-env.sh verify-gpu app -- cargo clippy -p terrane-app --all-targets -- -D warnings
```
