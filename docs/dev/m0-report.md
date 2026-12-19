# Terrane M0 report: the foundation

> **M0 COMPLETE** (2026-12-18). Exit check at commit `0066887` on branch
> `claude/terrane-foundation`: `cargo xtask ci --full` (release, full tier) **901 passed, 0
> failed, 0 ignored, 1373 s**; `cargo xtask ci --tsan` **0 TSan reports (0 suppressed) over 587 tests, quick tier 901 passed, 0 failed, 1625 s**. All 22 M0 work packages are
> committed. Open items that remain belong to later packages (section 7).

Date: 2026-12-18. Branch `claude/terrane-foundation`. First check at commit 8a0783e (57 commits);
exit check after the M0 close at commit 0066887 (74 commits).
Machine: 4 cores, 15 GB RAM, no GPU (software Vulkan: lavapipe), Rust 1.97.0; nightly 1.102.0
(2026-12-17) for ThreadSanitizer only.

M0 is the foundation only: engine core, the node and GPU contracts, threads, the GPU runtime
core, IO, the tile store, the test kits and the CLI skeleton. There are no real terrain nodes yet
(packs N01-N20 come in M2), no app UI and no viewport renderer.

A one-page HTML version of this report: `docs/dev/m0-report.html`.

## 1. Result in one paragraph

Everything that exists builds and passes. In the exit check, `cargo xtask ci --full` (every
crate, release profile with thin LTO, full conformance tier, GPU tests on lavapipe) ran green:
format, name deny-list, one wgpu, no wgpu in the headless crates, clippy with `-D warnings` on
every crate group, and **901 tests passed, 0 failed, 0 ignored** in 1373 s. `cargo xtask ci
--tsan` (quick tier on every crate, then the ThreadSanitizer step on nightly) also ran green: the quick tier again passed 901 tests, and TSan ran 587 tests (562 terrane-core, 25 terrane-gpu unit tests) with **0 reports, 0 suppressed**, step 214 s, whole command 1625 s. Nothing failed in the exit check, so there is no "M0 close: exit: ..." fix
commit. The earlier debug-profile run of `cargo xtask ci --all` (879 passed, 457 s, at 8a0783e)
is kept in section 3 for comparison.

## 2. What the foundation contains

| Crate | Size (lines of src) | State in M0 |
|---|---:|---|
| `terrane-core` | 44,954 | Done. Data model, node contract, ops, noise, flow, evaluator, scheduler, threads, GPU hook, IO, project files, tile store. `build/` is a module list only (B2, M3). |
| `terrane-color` | 3,156 | Done. Oklab maths, gradients, palettes (2,534 in the library), generator, k-means. |
| `terrane-testkit` | 4,435 | Done. Conformance rules 1-11, tiers, sandbox for rule 6, goldens, seam metrics. |
| `terrane-gpu` | 2,376 | Done (core part). wgpu 30.0.2 runtime on Vulkan: adapter choice, device, executor, budget, readback, error scopes. |
| `terrane-testkit-gpu` | 2,563 | Done. Rule 12 (GPU parity) and a fault-injecting executor. |
| `terrane-cli` (bin `terrane`) | 2,851 | Skeleton. `eval`, `info`, `nodes` work; the other commands are stubs. |
| `terrane-pack-trial` | 3,570 | Done. 32 trial and fixture nodes plus 2 trial GPU kernels; they prove the contract. Not a real pack. |
| `terrane-nodes` | 65 | Registers every pack (`register_all(&mut Registry)`). |
| `xtask` | 1,407 | `cargo xtask ci [--full] [--tsan] [--all] [--base REF] [--dry-run]`, `cargo xtask names`. |
| 20 real packs (`terrane-pack-basic` ... `-weather`) | stubs | Empty `register`, plus a conformance test that will check their nodes later. |
| `terrane-gpu-kernels` | 102 | Module list; every kernel is a stub (GP3 and later). |
| `terrane-light`, `terrane-view`, `terrane-ui-kit`, `terrane-app-core`, `terrane-app`, 8 panels | stubs | Module lists only (M1 and later). |

### Main types of terrane-core

- **Data model** (E0b): `Region` (world pixel grid, row 0 south), `WorldInfo`, `Field` /
  `FieldKind` / `AlignedVec`, `MaskSet`, `Paths`, `Points`, `Params`, `Graph`, `NodeSpec`,
  `Registry`, `Ctx` (what a node sees).
- **Evaluator** (E1, E1c, E1d): `Engine` (plan, cache, budget), `Plan` / `Step`, `EvalOpts`,
  `CancelToken`, `Budget`, LRU `Cache` keyed by blake3, multi-level global simulations, mask
  blend, `PreviewSession` (preview ladder on its own thread), `ParallelExecutor` (parallel plan
  executor), `eval::tiled` (tiled mode above 4096 px, 2048 px tiles).
- **Threads** (MT1a, MT1b): `ops::par` (fixed 32-row bands, so results never depend on the thread
  count), `EvalPool`, IO threads, `sched` job scheduler with memory reservation and cancel.
- **GPU hook** (GP0): `ComputePolicy`, `GpuKernel`, `GpuExecutor`, `GpuRegistry`, `GpuTol`,
  `BackendSnapshot` (CPU or GPU per node, with CPU fallback), cost model, shared WGSL.
- **Kernels**: ops (E2: Gaussian blur, low-pass, gradients, geometry, SDF, the volume rule),
  noise and scatter (E3: fixed-point world-space value, gradient, simplex, cellular, warp),
  flow (E4: priority-flood, Rho8, stack and MFD accumulation).
- **IO** (E5): PNG 8/16, TIFF u16/f32, EXR, WebP, raw, meshes (read glTF, OBJ, STL; write OBJ, PLY), points (CSV,
  PLY), SVG paths, atomic writes, readers that never panic (fuzz tested).
- **Project** (E6): `.terrane` project files, resources, the analytic paint-stroke model, autosave
  hooks.
- **Tile store** (B1): `.ttl` tile format, five codecs (F32Zstd, U16Zstd, U8Zstd, F16Lz4,
  F32Lz4), content-addressed store with manifest, refcounts and a disk cap.

### CLI commands (`terrane --help`)

| Command | State |
|---|---|
| `terrane eval <project> --node <id\|label\|type>[:port] --res N --out FILE` | Works. PNG/EXR/SVG/CSV/PLY by extension, hillshade PNG next to heights, JSON summary on stdout. |
| `terrane eval <project> --action <node>:<action> --out DIR` | Works. |
| `terrane info [<project>]` | Works (build set-up without a project). |
| `terrane nodes` | Works (registry as JSON). |
| `terrane export tempestarium ...` | Stub (X1). |
| `plan`, `build`, `bench`, `convert`, `cache` | Stubs (B4, M3). |
| `palette extract`, `render` | Stubs (N20). |
| `gpu info\|selftest\|bench` | Stubs (GP6, M3). |

Shared flags of every evaluating command: `--threads N|auto --compute auto|cpu|gpu
--gpu-adapter --gpu-mem --gpu-allow-software`. Exit codes: 0 done, 1 error, 2 cancelled,
3 preflight refused. A stub prints "`terrane <cmd>` is not written yet (package X)" and exits 1.

## 3. Test results

### 3.1 Exit check (M0 close, commit 0066887)

`cargo xtask ci --full` (release profile, thin LTO, `TERRANE_TIER=full`,
`TERRANE_RULE6_FILES=require`, `-j 3`, another agent's builds idle; free disk 37 GB), 1373 s:

| Step | Result | Time |
|---|---|---:|
| fmt check | ok | 0.8 s |
| names (deny-list) | ok | 0.3 s |
| clippy config copies | ok | 0.0 s |
| one wgpu in Cargo.lock and `cargo tree -d` | ok | 0.3 s |
| no wgpu in core, light, gpu-kernels, packs, CLI without `gpu` | ok | 4.3 s |
| clippy `-D warnings`, headless crates (38) | ok | 12.7 s |
| tests, headless crates (88 test binaries) | **770 passed**, 0 failed | 862.7 s |
| clippy / tests, app crates | ok / 0 tests (stubs) | 12.9 s / 42.1 s |
| clippy / tests, GPU crates and CLI on lavapipe | ok / **119 passed**, 0 failed | 16.1 s / 268.3 s |
| clippy / tests, trial GPU kernels on lavapipe (rule 12, full tier) | ok / **2 passed** | 9.6 s / 67.3 s |
| clippy / tests, CLI binary tests | ok / **10 passed** | 1.3 s / 74.1 s |
| **Total** | **901 passed, 0 failed, 0 ignored** | 1373 s |

Times include the release build. Slowest test binaries: trial pack conformance (all 32 nodes, full
tier, 5 tests) 330.7 s, terrane CLI unit tests (40) 94.7 s, CLI binary tests (10) 29.3 s,
broken-node rule checks (16) 16.1 s, scheduler loom models (8) 13.8 s, terrane-core unit tests
(504) 9.5 s. The 22 extra tests against the first check are the M0 close tests (noise bit
identity, resample and pyramid checksums, CLI mask set and clip warning, tsan step).

`cargo xtask ci --tsan` (quick tier on the changed crates, then the ThreadSanitizer step on
nightly; the step reports and never gates):

| Step | Result | Time |
|---|---|---:|
| fmt, names, clippy copies, one wgpu, no wgpu | ok | 5.8 s |
| clippy `-D warnings`, 5 groups | ok | 224.3 s |
| tests, headless crates (debug) | **770 passed**, 0 failed | 495.8 s |
| tests, app crates (stubs) | 0 tests | 470.2 s |
| tests, GPU crates and CLI on lavapipe | **119 passed**, 0 failed | 113.7 s |
| tests, trial GPU kernels on lavapipe | **2 passed** | 64.8 s |
| tests, CLI binary tests | **10 passed** | 36.8 s |
| **TSan step**: terrane-core lib (504) + 7 integration targets (58), terrane-gpu `--lib` (25) | **587 passed, 0 failed; 0 reports, 0 suppressed, 0 unsuppressed** | 214 s |
| **Total** | 901 + 587 passed, 0 failed | 1625 s |

The app and clippy steps include a debug rebuild of the wgpu/eframe crates (the release run had
used other artifacts). Left out under TSan, as printed by the step: the `sched_loom` target (loom
models, one OS thread) and the test `only_named_threads_exist` (TSan adds its own thread); both
passed in the release run above. The lavapipe tests are not run under TSan.

### 3.2 First check (before the M0 close, commit 8a0783e)

`cargo xtask ci --all` (quick tier, all crates, debug profile, `-j 3`), 457 s in total:

| Step | Result | Time |
|---|---|---:|
| fmt check | ok | 0.6 s |
| names (deny-list) | ok | 0.2 s |
| clippy config copies | ok | 0.0 s |
| one wgpu in Cargo.lock and `cargo tree -d` | ok | 0.2 s |
| no wgpu in core, light, gpu-kernels, packs, CLI without `gpu` | ok | 4.3 s |
| clippy `-D warnings`, headless crates (38) | ok | 5.8 s |
| tests, headless crates | **753 passed**, 0 failed | 228.9 s |
| clippy / tests, app crates | ok / 0 tests (stubs) | 3.2 s / 13.0 s |
| clippy / tests, GPU crates and CLI on lavapipe | ok / **116 passed**, 0 failed | 7.1 s / 123.3 s |
| clippy / tests, trial GPU kernels on lavapipe | ok / **2 passed** | 6.2 s / 45.6 s |
| clippy / tests, CLI binary tests | ok / **8 passed** | 1.4 s / 17.3 s |
| **Total** | **879 passed, 0 failed, 0 ignored** | 457 s |

Largest test binaries: terrane-core unit tests 495, terrane-pack-trial 49, terrane-testkit 42,
terrane-color 39, terrane CLI 37, terrane-gpu 25, terrane-testkit-gpu 20, xtask 16, broken-node
rule checks 16, GPU runtime 16, GPU hook mock 12, parallel executor 12, IO fuzz 10, rule 12 9,
kernel thread determinism 9, `ops::par` determinism 8, scheduler loom models 8.

**Full tier, extra runs (debug profile, `TERRANE_TIER=full`, `TERRANE_RULE6_FILES=require`):**

- `terrane-pack-trial` (conformance of all 32 trial nodes, determinism at 1-7 threads, direct
  against tiled): 56 passed, 0 failed, 281 s.
- `terrane-gpu` + `terrane-testkit-gpu` on lavapipe: 78 passed, 0 failed, 45 s.
- Trial GPU kernels, rule 12 on lavapipe: 2 passed. Every check passed for `trial.blur` and
  `trial.noise`: ran on the GPU, CPU parity, tiled against whole, same bits on a second run, far
  corner of a 256K grid, cancel (returned 1.5-2.0 ms after the cancel), mask chain, 35 injected
  faults all ending in the CPU result, fault at tile 5 of 16. Parity: blur bit-exact (max error
  0); noise max error 3.66e-4 m, rms up to 3.0e-5 m, 0 outliers (tolerance `GpuTol::SMOOTH`).

**CLI runs** (debug build with `gpu` and `trial-nodes`, fixture `tests/fixtures/trial-landscape.terrane`):

- `terrane --help`, `--version` (0.1.0), `info`, `info <project>` (10 nodes, 12 edges,
  1 resource), `nodes` (32 nodes): all exit 0.
- `eval --node Thermal --res 1024 --compute cpu`: 1.39 s wall; `--compute gpu
  --gpu-allow-software` on lavapipe: 1.62 s, 1 GPU job, GPU self-test passed. Same height range
  [40.10, 920.16] m; the files differ in low bits because the noise kernel is within tolerance,
  not bit-exact (as designed: the CPU path is the reference).
- `eval --node Noise --res 8192 --out n8k.exr` (tiled mode, 4 threads, CPU): 2.15 s wall.
- `eval --action Actions:measure`: exit 0, `ParamEdits` result. A missing project: exit 1 with
  a clear message. Stubs print their owner package.
- Without `--gpu-allow-software`, `--compute auto` says "no usable GPU (only software Vulkan
  adapters ...); CPU", as planned ("Auto after benchmark": CPU here).

**Dependencies:** `cargo tree -d` lists 20 duplicate crate versions (hashbrown, rustix, syn,
thiserror and others from third-party crates); **no duplicate wgpu or naga**. Cargo.lock has one
wgpu, 30.0.2.

## 4. Measured benchmark numbers (docs/perf/m0, Q1a)

Measured 2026-12-18 at commit 9fca84e, release profile, 4 cores, shared VM (other agents were
building; noisy points were timed again). Full table: `docs/perf/m0/baseline.md`, raw data
`baseline.json`.

| Kernel | ns/px 1 thread | ns/px 4 threads | Speed-up 4T |
|---|---:|---:|---:|
| fBm 8 octaves, value noise | 194 | 49.0 | 3.97x |
| fBm 8 octaves, gradient noise | 205 | 52.3 | 3.92x |
| fBm 8 octaves, simplex | 259 | 65.2 | 3.97x |
| cellular F1 | 259 | 65.8 | 3.93x |
| warp + fBm 4 | 327 | 84.4 | 3.87x |
| Gaussian blur sigma 16 | 14.8 | 4.79 | 3.09x |
| Gaussian blur sigma 4 | 5.48 | 2.36 | 2.32x |
| low-pass sigma 64 | 28.3 | 18.6 | 1.52x |
| priority-flood (sequential) | 94.8 | 111 | 0.86x |
| MFD accumulation | 270 | 134 | 2.02x |
| f32 lz4 tile encode | 4.86 | 1.26 | 3.84x |
| f32 zstd tile decode | 2.27 | 0.58 | 3.94x |

Throughput at 4 threads: lz4 encode 3,163 MB/s, tile store write 1,635 MB/s and read 5,590 MB/s
(page cache), disk write with fsync 311 MB/s (one thread). Parallel efficiency of pointwise and
noise kernels at 4 threads: 0.98.

Against the plan's targets at this baseline (commit 9fca84e): the noise kernels were **above** the
100 ns/px per-thread target (194-327 ns/px) and resampling and the pyramid were single-threaded.
Both were closed in the M0 close: the noise row path is now 38-75 ns/px on one thread and resample
and pyramid run through `ops::par` (section 8 has the before/after numbers). Codecs and the
`ops::par` loops meet their targets. The light kernels (horizon scan, sun sweep) are not built yet
(L1, M1).

## 5. What is frozen

- **Node contract** `docs/node-contract.md`: FROZEN (by the contract trial E1b), together with the
  thread rules (section 8, short form in `docs/dev/threads.md`). From now on only additive
  changes through the integrator, recorded in its change log.
- **GPU contract** `docs/gpu-contract.md`: part A (engine side) FROZEN; part B (kernel side)
  still DRAFT until the first Global-node kernel (GP4b) and far-field kernel (GP5) merge.
- **Determinism rules**: the CPU path is the bit-exact reference; results do not depend on the
  thread count (tested at 1, 2, 3, 4 and 7 threads) or on tiling (tested direct against tiled).
- Fixture documents `tests/fixtures/trial-*.terrane` and the trial pack are the contract's
  reference examples.

## 6. What is stubbed for later milestones

- **M1**: UI kit, app hosts and panel trait, app state and undo, graph/stack/inspector/sidebar
  panels, light kernels (`terrane-light`), viewport renderer (`terrane-view`), GPU runtime
  robustness part (GP1b).
- **M2**: the 20 node packs N01-N19 (each crate is an empty `register` with its conformance
  test ready), GPU kernels for noise, blur and thermal erosion, GPU self-test and calibration.
- **M3**: build planner and driver (`terrane-core/src/build/` is a module list), tiled export,
  CLI `plan`/`build`/`bench`/`convert`/`cache`, `render`, `palette`, `gpu` commands, the build
  panel.
- **M4/M5**: Tempestarium export (`export tempestarium` is a stub), packaging, climate, more GPU
  kernels.

## 7. Still open after M0

None of these blocks M0. Each item names the package or milestone that owns it.

1. **No hardware GPU.** All GPU work ran on lavapipe only; GPU speed is not measured, and
   `--compute auto` uses the CPU here. Owner: GP2 (self-test, calibration, measured cost model,
   M2) and GP6 (`terrane gpu bench` on the user's GPU, M3).
2. **GPU contract part B** (kernel side) is still DRAFT. Owner: GP4b (first Global-node kernel,
   M2) and GP5 (far-field kernel, M3) freeze it.
3. **Light kernels and their benchmarks** (horizon scan, sun sweep) do not exist yet. Owner: L1
   (M1); the bench rows join the baseline then.
4. **Noise one-position path.** `render(|w| plan.eval(w))` still costs 179-316 ns/px; nodes must
   fill fields with `render_many` / `eval_many`. Simplex sums of about 12+ octaves, several warp
   iterations and coarse pixel sizes (period 16 px or less: 93-154 ns/px) are still above
   100 ns/px/core on the row path; 3D noise and scatter are not tuned. Owner: N01/N02 (M2, use the
   row path), GP3 (GPU noise, M2); further CPU tuning is E3 code (documented in `noise::fbm`).
5. **Benchmark tool and baseline.** `terrane-bench` times only the one-position noise path, and it
   rewrites `docs/perf/m0/baseline.{json,md}` from scratch (it drops the appended "After M0 close"
   sections; pass `--out <scratch>`). The M0-close numbers were taken at load 2-8 from another
   agent, about 30 % spread. Owner: Q1a's tool, next changed by Q1b (measured estimates, M4),
   which also needs a quiet re-run.
6. **Resample scaling** at 4 threads is 1.4-2.6x (plan estimate 3.4-3.8x for pointwise work;
   memory bandwidth is the likely, unconfirmed cause); a fused band-local resample is not done.
   Owner: Q2 (scale verification, M4).
7. **Wall-time tests.** Rules 5 and 11 (cancel latency, speed bounds) measure wall time; under
   heavy load a node near the bound can fail. It did not happen in the exit check. Owner: E7 code,
   I0.
8. **ThreadSanitizer coverage.** The loom models (`sched_loom`) and the lavapipe GPU tests are not
   run under TSan, `only_named_threads_exist` is skipped there (reasons in
   `docs/dev/handoff/M0-close-tsan.md`), no scheduled job runs `--tsan`, and on a fresh machine the
   first run must go without `--offline`. Owner: I0 (CI).
9. **CLI output limits.** Mask sets are f32 EXR only (no f16, no `--precision`); PNG heights still
   clip to the world height range by default (now with a warning). Owner: B3 (tiled export, M3),
   X1 (M4).
10. **Small items.** `cargo doc -p terrane-core` with `-D warnings` fails on a broken link to
    `RasterImage` in `crates/terrane-core/src/io/common.rs:10`; nightly warns that
    `AtomicU64::fetch_update` (`eval/budget.rs`) is deprecated (matters when the toolchain pin
    moves); the E0a handoff note still says `--tsan` is skipped; 20 duplicate third-party crate
    versions (none of them wgpu). Owner: I0.

Closed in the M0 close (were items of this section before): release full tier not run (now run,
section 3.1), noise speed and single-threaded resample (section 8), CLI limits of E9, ThreadSanitizer.
Name approval (gate G1) was closed before: the user approved all names of `docs/names.md` on
2026-12-18 (commit 2e39a4f).

## 8. Changes in the M0 close

| Commit | What | Note |
|---|---|---|
| b674a52, d9f0a42 | `cargo xtask ci --tsan` on nightly with `-Zbuild-std`, own target `target/tsan/`, report counting | `docs/dev/handoff/M0-close-tsan.md` |
| a663f74, 0066887 | resample and pyramid through `ops::par`, bit-identical (checksums from the old code) | `M0-close-parallel-resample.md`, `M0-close-verify-parallel-resample.md` |
| f91ea7c, 42bee2c | noise row path (`render_many`, `eval_many`, `cellular2_many`, `Warp::apply_many`), bit-identical | `M0-close-noise-speed.md`, `M0-close-verify-noise-speed.md` |
| 6203d11, 6fe087a | CLI: mask set as one multi-channel f32 EXR; PNG clip warning; `--norm` documented | `M0-close-cli-limits.md` |
| this commit | exit check (`--full`, `--tsan`), this report, `m0-report.html` | `M0-close-exit.md` |

No frozen contract, golden file or tolerance changed. All new APIs are additive.

**Noise** (`cargo bench -p terrane-core --bench noise`, release, 512², ns per pixel, load about 3):

| Kernel | 1T before | 1T after, one position | 1T after, row path | 4T before | 4T after, row path |
|---|---:|---:|---:|---:|---:|
| fBm 8 octaves, value | 182 | 179 | 38 | 46.7 | 12.0 |
| fBm 8 octaves, gradient | 195 | 190 | 48 | 53.8 | 13.1 |
| fBm 8 octaves, simplex | 245 | 231 | 75 | 61.6 | 20.5 |
| cellular F1 | 239 | 183 | 58 | 60.9 | 16.0 |
| warp + fBm 4 | 306 | 316 | 66 | 78.9 | 18.2 |

The verifier's re-run under load 2.4-4.3 gave about 30 % higher absolute numbers on both paths
with the same ratios (value 228 -> 49, simplex 298 -> 99, cellular 227 -> 76).

**Resample and pyramid** (`terrane-bench`, release, ns per pixel, median of 40 runs):

| Kernel | 1T before | 4T before | 1T after | 4T after | 4T/1T after |
|---|---:|---:|---:|---:|---:|
| resample Catmull-Rom up 2 | 5.20 | 5.37 | 2.92 | 1.74 | 1.68x |
| resample area down 2 | 9.32 | 9.34 | 7.96 | 3.65 | 2.18x |
| pyramid downsample 2 | 1.33 | 1.34 | 1.42 | 0.54 | 2.61x |
| pyramid build, 4 levels | 2.44 | 2.47 | 2.42 | 1.71 | 1.41x |
| residual transfer 4x | 8.34 | 8.19 | 5.31 | 2.26 | 2.34x |
| low-pass sigma 64 | 29.9 | 19.2 | 20.6 | 8.51 | 2.42x |

**CI:** release full tier before: not run (disk); after: 901 passed, 0 failed, 1373 s. TSan
before: step printed "skipped"; after: 0 reports, 0 suppressed over 587 tests, 214 s.

**CLI:** `eval --node Masks --out m.exr` before: exit 1 ("cannot be written as one file yet");
after: exit 0, one EXR with one channel per key, byte-identical at 1-7 threads. Clipped PNG
heights before: silent; after: a warning with the exact pixel count and `clipped` in the JSON.

## 9. How to build and run the tests

```bash
cd /home/user/terrane
# quick tier for the crates changed against a base ref (default), or all crates:
cargo xtask ci            # changed crates
cargo xtask ci --all      # every crate, debug profile (what this report ran: 457 s)
cargo xtask ci --full     # every crate, release profile, full conformance tier (1373 s here)
cargo xtask ci --tsan     # adds ThreadSanitizer on nightly (reports, never gates)
cargo xtask ci --dry-run  # print the steps only

# one crate by hand, in the shared target directories:
source tools/agent-env.sh me headless
cargo test -j 3 -p terrane-core
source tools/agent-env.sh me gpu          # wgpu crates; sets VK_ICD_FILENAMES to lavapipe
tcargo test -j 3 -p terrane-testkit-gpu -- --test-threads=1
TERRANE_TIER=full tcargo test -j 3 -p terrane-pack-trial --features gpu-tests --test gpu_kernels -- --test-threads=1

# the CLI (with the trial nodes, since the real packs are empty in M0):
tcargo build -j 3 -p terrane-cli --features trial-nodes
target-gpu/debug/terrane info tests/fixtures/trial-landscape.terrane
target-gpu/debug/terrane eval tests/fixtures/trial-landscape.terrane --node Thermal --res 1024 --out /tmp/thermal.png
target-gpu/debug/terrane eval tests/fixtures/trial-landscape.terrane --node Blur --res 2048 --out /tmp/blur.png --compute gpu --gpu-allow-software
```

Benchmarks: `cargo bench -p terrane-core` (criterion), baseline in `docs/perf/m0/`.
