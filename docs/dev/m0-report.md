# Terrane M0 report: the foundation

Date: 2026-12-18. Branch `claude/terrane-foundation`, checked at commit 8a0783e (57 commits).
Machine: 4 cores, 15 GB RAM, no GPU (software Vulkan: lavapipe), Rust 1.97.0.

M0 is the foundation only: engine core, the node and GPU contracts, threads, the GPU runtime
core, IO, the tile store, the test kits and the CLI skeleton. There are no real terrain nodes yet
(packs N01-N20 come in M2), no app UI and no viewport renderer.

## 1. Result in one paragraph

Everything that exists builds and passes. `cargo xtask ci --all` (every crate, quick tier,
debug build) ran green: format, name deny-list, one wgpu, no wgpu in the headless crates, clippy
with `-D warnings` on every crate, and **879 tests passed, 0 failed, 0 ignored** in 457 s. The GPU
parity tests (rule 12) also passed in the **full** tier on lavapipe. Nothing needed fixing in this
final check, so there is no "M0 final: fix" commit. The release-profile full tier
(`cargo xtask ci --full`) was **not** run to the end: see section 7.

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

## 3. Test results (measured in this check)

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

Against the plan's targets: the noise kernels are **above** the 100 ns/px per-thread target
(194-327 ns/px); codecs, resampling and the `ops::par` loops meet theirs. Resampling and pyramid
code is still single-threaded. The light kernels (horizon scan, sun sweep) are not built yet (L1,
M1).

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

## 7. Known issues

1. **Release full tier not run.** `cargo xtask ci --full` builds every crate in the release
   profile (thin LTO) in three target directories. The disk had only 3.4 GB free at the start of
   this check (96 % used; `target/` 34 GB, `target-gpu/` 17 GB, `target-app/` 4.5 GB). I deleted
   incremental caches older than 2 hours (about 5.3 GB, they rebuild on demand), which was still
   too little for a full release build of everything. Instead I ran the same checks in the debug
   profile over all crates, plus the full conformance tier for the trial pack and the GPU crates
   (section 3). Free disk at the end of the check: 4.7 GB (94 % used; other agents build here too). Run `cargo xtask ci --full` once there is
   about 15 GB free (estimate).
2. **Name approval (gate G1): closed.** The user approved all names of `docs/names.md` without changes in the conversation on 2026-12-18 ("Approve all names"), recorded in commit 2e39a4f. `tools/names/deny.txt` is empty.
3. **No hardware GPU.** All GPU work was tested on lavapipe only; GPU speed is not measured.
   `--compute auto` uses the CPU here until `terrane gpu bench` exists (GP6) and has run.
4. **Noise speed** is about 2-3x slower than the plan's per-thread target; resampling and the
   pyramid are single-threaded. Both are tuning work for later packages.
5. **Wall-time tests.** Rules 5 and 11 (cancel latency, speed bounds) measure wall time; under
   heavy load from other builds a node near the bound can fail. It did not happen in this check.
6. **CLI limits (E9): closed** (M0 close, `docs/dev/handoff/M0-close-cli-limits.md`). `terrane eval`
   writes a mask set as one multi-channel f32 EXR (one channel per key, plan 5 "Formats"); PNG
   heights still clip to the world height range unless `--norm measured`, but the CLI now prints a
   warning with the count of clipped pixels on stderr (and `clipped` in the JSON summary), and
   `--help` documents `--norm`.
7. **ThreadSanitizer: closed** (M0 close, `docs/dev/handoff/M0-close-tsan.md`). `cargo xtask ci --tsan` runs on the nightly toolchain: 0 reports, 0 suppressed over 577 terrane-core and terrane-gpu unit tests (loom models left out, one thread-list test skipped; reasons in the note); about 5.5 min.
8. 20 duplicate third-party crate versions (none of them wgpu); harmless, but they cost build time.

Per-package details are in `docs/dev/handoff/<ID>.md`.

## 8. How to build and run the tests

```bash
cd /home/user/terrane
# quick tier for the crates changed against a base ref (default), or all crates:
cargo xtask ci            # changed crates
cargo xtask ci --all      # every crate, debug profile (what this report ran: 457 s)
cargo xtask ci --full     # every crate, release profile, full conformance tier (needs disk space)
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
