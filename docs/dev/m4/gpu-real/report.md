# Terrane GPU test on real hardware: branch `claude/m4-build`

Date: 2026-12-23. Tree: `terrane-claude-m4-build` (ZIP download of `claude/m4-build`, no git history).
It is the first test of Terrane on a real GPU. M3 was tested only on lavapipe (M3 report, section 10).

**Result: all passed.** Both GPUs pass the self-test and the full benchmark. The CPU and GPU results
match within 8.4e-7 of the output range, and there was no GPU fallback. All GPU tests pass.

## Machine

| | |
|---|---|
| OS | Bazzite (Fedora based), Linux 6.18.68 |
| CPU | AMD Ryzen 7 7800X3D, 8 cores / 16 threads |
| GPU #0 | NVIDIA GeForce GTX 1060 6GB (discrete), driver NVIDIA 580.196.11 |
| GPU #1 | AMD Radeon (Raphael iGPU of the 7800X3D), radv Mesa 26.3.2 |
| Software | llvmpipe / lavapipe, Mesa 26.3.2 (LLVM 23.1.6) |
| Rust | 1.97.0 (pinned by `rust-toolchain.toml`, installed with rustup) |
| Build | `cargo build -p terrane-cli --target-dir target-gpu` (feature `gpu`, dev profile) |

## Summary

| Check | Adapter | Result |
|---|---|---|
| `cargo test` of terrane-gpu, terrane-gpu-kernels, terrane-testkit-gpu (`--test-threads=1`) | lavapipe | **198 passed**, 0 failed, 5 ignored |
| Parity tests of terrane-gpu-kernels, `TERRANE_TIER=full` (rule 12) | GTX 1060 | **69 passed**, 0 failed, 5 ignored |
| `tools/gpu-bench/smoke.sh` | lavapipe | **10 of 10 checks ok** |
| `terrane gpu selftest` | GTX 1060 | **4 of 4 kernels passed** |
| `terrane gpu selftest` | AMD iGPU | **4 of 4 kernels passed** |
| `terrane gpu bench` (full: 1K, 2K, 4K) | GTX 1060 | completed, calibration stored |
| `terrane gpu bench` (full: 1K, 2K, 4K) | AMD iGPU | completed, calibration stored |

## Self-test (CPU against GPU)

| Kernel | GTX 1060 max diff | AMD iGPU max diff |
|---|---|---|
| Blur (`basic.blur@1`) | 1.79e-7 | 1.79e-7 |
| Noise (`basic.noise@2`) | 1.19e-7 | 1.34e-7 |
| Occlusion (`datamaps.occlusion@1`) | 4.17e-7 | 4.77e-7 |
| Thermal Erosion (`erosion.thermal_erosion@1`) | 2.98e-8 | 2.98e-8 |

All results are within tolerance.

## Speed: GPU against CPU (15 threads), 4096 px

| Kernel | GTX 1060 | AMD iGPU |
|---|---|---|
| Occlusion | **5.31x** (432 ms vs 2294 ms) | **2.32x** (1004 ms vs 2326 ms) |
| Noise | **2.17x** (98 ms vs 214 ms) | 0.80x (slower) |
| Thermal Erosion | **1.68x** (2246 ms vs 3774 ms) | **1.56x** (2450 ms vs 3820 ms) |
| Blur | 0.73x (slower) | 0.33x (slower) |

| | GTX 1060 | AMD iGPU |
|---|---|---|
| Upload / readback | 9833 / 1296 MB/s | 16585 / 1206 MB/s |
| Fixed cost per job | 0.08 ms | 0.15 ms |
| Longest single dispatch (limit 100 ms) | 49.4 ms (Thermal Erosion, 4K) | 18.2 ms (Thermal Erosion, 4K) |
| Tiled build, 1024 px in 16 tiles: CPU / GPU | 1.59 s / 1.43 s | 1.52 s / 1.34 s |
| Tiled build: largest difference / range | 8.3e-7 | 7.7e-7 |
| Tiled build: GPU fallbacks | 0 | 0 |

Notes:
- On this CPU, Blur is faster on the processor on both cards. "Auto after benchmark" should keep it on the CPU.
- On the iGPU, Noise is slower than on the CPU. Only Occlusion and Thermal Erosion gain.
- No dispatch came near the 100 ms stutter limit.

## Findings

1. **Bug, fixed: the lavapipe path is wrong on Fedora.** Seven places hard-coded
   `/usr/share/vulkan/icd.d/lvp_icd.json`. Fedora (and Bazzite) names the file `lvp_icd.x86_64.json`,
   so `smoke.sh` and the test setup did not find lavapipe. The fix: the shell scripts source
   `tools/lavapipe-icd.sh`, which finds `lvp_icd.json` (Debian, Ubuntu) or `lvp_icd.<arch>.json`
   (Fedora, Bazzite) in `/usr/share/vulkan/icd.d` and `/etc/vulkan/icd.d`. `xtask/src/ci.rs` does the
   same search in its function `lavapipe_icd`. Changed files: `tools/lavapipe-icd.sh` (new),
   `tools/agent-env.sh`, `tools/ui-test.sh`, `tools/ui-video.sh`, `tools/gpu-bench/smoke.sh`,
   `tests/ui/_harness/run.sh`, `xtask/src/ci.rs`. `crates/terrane-testkit-gpu/src/runner.rs` uses the
   path only in an error message; that message now names both files. Not changed:
   `tools/scale/verify.py` (it belongs to the M4 build work in progress) still hard-codes the Debian
   path. The same fix is in `terrane-main`.
2. **Bug, fixed: a GPU time of zero.** In the GTX 1060 run, Blur at 2048 px shows GPU ns/px
   **0.000**, but its GPU job time is 14.96 ms. It did not appear in an earlier run of the same
   benchmark on `main`, so it is intermittent. The cause: Terrane uses no timestamp queries. The
   GPU work time is the job wall time minus the fixed cost and the transfer estimate. When the
   estimate is as large as the job, the result is 0 (or a small value that is only noise). The fix
   (`crates/terrane-gpu/src/calibrate.rs`): the work time is valid only when it is larger than the
   spread of the timed runs and not below 4e-4 ns/px (10 TB/s). Else the kernel is measured again
   (3 tries). If no try is valid, the GPU time is the work time plus the spread (`noise_bound`,
   mark "(bound)"), or the whole job (`wall_clock`, mark "(whole job)"). Both are too high, not too
   low. A stored calibration with a GPU time below the floor is not used.
3. **Test design, changed: two policy tests require lavapipe.**
   `calibration_runs_on_lavapipe_round_trips_and_is_not_a_speed_measurement` and
   `auto_never_picks_a_software_adapter_unless_forced` (`crates/terrane-gpu/tests/policy.rs`) assert
   that the adapter is software. With `VK_ICD_FILENAMES` set to the NVIDIA driver they failed. Now the
   test executor uses lavapipe whenever it is visible, also next to a hardware adapter. When no
   software adapter is visible, the two tests fail with a clear message; with
   `TERRANE_GPU_TESTS=skip` they are skipped. The parity tests were run separately on the GTX 1060.
4. **Setup step: run `cargo fetch` first.** The placement test runs `cargo tree --offline`. It fails
   when the app crates (e.g. `accesskit`) are not yet downloaded. After `cargo fetch` it passes.

## Same tests on `main` (terrane-main)

Results match: self-test 4/4 on both GPUs; lavapipe suite 197 passed (the 1 failure was the
placement test before `cargo fetch`); NVIDIA parity 69 passed. Speed-ups are within a few per cent
of the table above. The M4 branch does not change GPU code against `main`.

## Files

- `gpu_test-nvidia-gtx1060.json`: benchmark report of the GTX 1060. This is the file to send back, as described in `docs/perf/gpu/README.md`.
- `gpu_test-amd-radv-igpu.json`: benchmark report of the AMD iGPU.
- Calibrations (used by "Auto after benchmark"): `~/.cache/terrane/gpu/eab7de6e99cc1c4e.json` (GTX 1060),
  `~/.cache/terrane/gpu/c2b8f15a7584dc2e.json` (AMD iGPU).

## Not done

- No GPU build from the app window (Build tab) and no viewport check. Only the CLI was tested.
- Goldens were not changed. Nothing was committed or pushed (the tree has no git).

## Commands to repeat

```sh
export PATH=$HOME/.cargo/bin:$PATH LP_NUM_THREADS=2
cargo fetch
cargo build -p terrane-cli --target-dir target-gpu
# test suite on lavapipe
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json \
  cargo test --target-dir target-gpu -p terrane-gpu -p terrane-gpu-kernels -p terrane-testkit-gpu --no-fail-fast -- --test-threads=1
# parity on the real GPU
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/nvidia_icd.x86_64.json TERRANE_TIER=full \
  cargo test --target-dir target-gpu -p terrane-gpu-kernels --no-fail-fast -- --test-threads=1
tools/gpu-bench/smoke.sh
target-gpu/debug/terrane gpu selftest --gpu-adapter 0   # 1 = AMD iGPU
target-gpu/debug/terrane gpu bench --gpu-adapter 0 --out ~/terrane-gpu
```
