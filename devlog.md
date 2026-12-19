# Terrane devlog

What was built and when. This file is generated from the git history by `tools/devlog/devlog.py`. A git post-commit hook runs it after every commit (event-driven; install with `tools/devlog/install-hook.sh`). Times are UTC.

## Milestone M0: foundation

22 of 22 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| E0a | Workspace, module lists, spikes, CI and deny-list | Built | 2026-12-18 13:50 |
| E0b | Types and contract draft | Built | 2026-12-18 14:11 |
| MT1a | Parallel helpers (ops::par) and thread pools | Built | 2026-12-18 14:21 |
| MT1b | Job scheduler | Built | 2026-12-18 14:50 |
| GP0 | GPU hook: types, backend choice, fallback and shared WGSL | Built | 2026-12-18 14:28 |
| GP1a | GPU runtime, core part | Built | 2026-12-18 15:17 |
| G1 | Name approval gate | Built | 2026-12-18 16:47 |
| E1 | Evaluator (direct mode) | Built | 2026-12-18 15:01 |
| E1d | Parallel plan executor and backend integration | Built | 2026-12-18 15:19 |
| B1 | Tile store | Built | 2026-12-18 15:04 |
| E1c | Tiled request mode | Built | 2026-12-18 15:34 |
| E2 | Ops: filters, geometry and the volume rule | Built | 2026-12-18 15:31 |
| E3 | Noise and scatter | Built | 2026-12-18 15:50 |
| E4 | Flow kernels | Built | 2026-12-18 16:22 |
| E5 | IO: images, raw, meshes, points | Built | 2026-12-18 16:45 |
| E6 | Project file, resources and paint model | Built | 2026-12-18 16:07 |
| E7 | Testkit | Built | 2026-12-18 15:56 |
| GP1c | GPU conformance crate (rule 12) | Built | 2026-12-18 16:13 |
| E8 | Colour library crate | Built | 2026-12-18 14:03 |
| E1b | Contract trial, fixtures and freeze | Built | 2026-12-18 17:04 |
| E9 | CLI skeleton | Built | 2026-12-18 17:35 |
| Q1a | Kernel benchmarks and first baseline | Built | 2026-12-18 17:18 |

## Log


### 2026-12-19

- **00:11** `e477c0e` M0 close: M0 complete (3 files)
  - Exit check at 0066887: cargo xtask ci --full 901 passed, 0 failed (1373 s); cargo xtask ci --tsan 0 reports over 587 tests. m0-report marks M0 complete, lists only the open items with owners and the close changes; new m0-report.html.

### 2026-12-18

- **23:14** `0066887` M0 close: verify parallel-resample: honest docs and test comment (4 files)
  - Checked a663f74: checksums reproduced against d9f0a42 sources, all core/testkit/trial tests, clippy, rustfmt, bench re-run. Test doc no longer claims a tile-store case; memory-bandwidth cause marked as unconfirmed; verifier re-run numbers and the bench --out overwrite hazard recorded.
- **23:13** `42bee2c` M0 close: verify noise-speed: speed docs depend on pixel size (2 files)
  - Bits, tests, thread rules, clippy and fmt verified for f91ea7c. The row path meets 100 ns/px/core only when octaves span several pixels (bench: base period 128 px); at 8-32 m pixels 8-octave sums take 93-166 ns/px. Written into noise::fbm docs (rule 11); verifier note added.
- **23:06** `6fe087a` M0 close: verify cli-limits: mask-set channel list in EXR file order (2 files)
  - OpenEXR sorts channels by name; maskset_channels and the JSON channels list now use that order (differed for multi-channel maps). Doc fixes (RLE not ZIP; colour clamps uncounted). Verification notes in the handoff.
- **22:58** `6203d11` M0 close: CLI mask-set EXR and PNG clip warning (7 files)
  - terrane eval writes a Masks output as one multi-channel f32 OpenEXR (one channel per key, plan 5 Formats); clipped 16-bit PNG values give a stderr warning with the count and 'clipped' in the JSON; --help documents --norm. Unit and binary tests; m0-report 7.6 closed.
- **22:42** `f91ea7c` M0 close: noise speed (row path, bit-identical) (11 files)
  - Adds FbmPlan::eval_many, render_many, cellular2_many and Warp::apply_many: corner hashes once per lattice cell (key, column and row parts of the hash precomputed), y axis reused along a row, branch-free float passes over chunks of 64 that LLVM vectorises, simplex skew in i64 below 2^29. 8-octave fBm 38-75 ns/px on one thread (was 182-245), cellular 58 (239), warp 66 (306); all under 100 ns/px/core
- **22:36** `a663f74` M0 close: parallel resample and pyramid through ops::par (8 files)
  - ops::resample (both passes), ops::pyramid::downsample and residual_transfer run in fixed 32-row bands through ops::par. Bits unchanged: new kernel_threads test resample_and_pyramid checks 1/2/3/4/7 threads and checksums taken from the single-threaded code. Bench kernels pyramid_build4 and residual_transfer_4x; before/after rows appended to docs/perf/m0 baseline.
- **22:15** `d9f0a42` M0 close: tsan note and docs (3 files)
  - Handoff note M0-close-tsan.md (0 reports, 0 suppressed over 577 tests; run time), agents.md section 4 documents target/tsan and the step, m0-report item 7 closed.
- **21:49** `b674a52` M0 close: ThreadSanitizer step of cargo xtask ci --tsan (4 files)
  - rustup run nightly cargo test -Zbuild-std --target x86_64-unknown-linux-gnu with -Zsanitizer=thread in target/tsan on the terrane-core tests (sched_loom left out, only_named_threads_exist skipped, reasons printed) and the terrane-gpu unit tests. Reports go to target/tsan/reports; the step ends with 'tsan: N report(s), M suppressed' and never gates. Suppression file tools/tsan/suppressions.txt (no 
- **21:17** `18a4cde` README: project description, status, architecture and build steps (1 files)
  - Describes Terrane, its planned features, the milestone status (M0 built), a crate dependency diagram (Mermaid), build and run commands, the repository layout and the licence. Every claim was checked against the code, the plan and the M0 report.
- **21:13** `0d8d3e9` Devlog: event-driven updates through a post-commit hook (2 files)
  - The 2-minute refresh loop is replaced by a git post-commit hook (tools/devlog/install-hook.sh). Commits that change only devlog.md are not events. Each started milestone gets its own status table. The file is written atomically.
- **20:59** `3dcb06b` M0: G1 approval traced to the user; devlog up to date (3 files)
- **20:58** `4ac055b` M0 final: report lists export as a stub (1 files)
- **20:58** `abb5469` M0 final: report disk figure (1 files)
- **20:58** `1f68405` M0 final: foundation report (1 files)
  - docs/dev/m0-report.md: crates, types, commands, test results of the final check (cargo xtask ci --all: 879 passed; full-tier GPU parity on lavapipe), baseline numbers, frozen contracts, stubs, known issues.
- **20:37** `8a0783e` M0 gaps: CLI keeps one evaluation pool, executor and GPU lane per process; gx.cpu in the pool; IO through terrane-io threads (7 files)
  - Engine::with_pool/pool_for (additive, change log row 10). Setup owns the pool (EvalPool::for_plan), IoThreads and one ParallelExecutor; the GPU executor gets the same pool (ExecutorOptions::eval_pool). Projects load with Project::load_on; rasters, SVG and hillshade go through export_job (encode in the pool, write on an IO thread); points stream on an IO thread. Tests: probe kernel records gx.cpu t
- **20:29** `e502a29` M0 gaps: packs register into the Registry with check_pack tests; rule 6 file-write check asserted and required in CI (29 files)
  - Every pack stub takes &mut Registry and has a check_pack test (plan 2.3); terrane_nodes::register_all(&mut Registry) registers the trial pack under its feature and the CLI uses it (I0 change). Rule 6 fails a skipped file-write check with TERRANE_RULE6_FILES=require, which xtask ci sets; the trial conformance test asserts the check ran on every node.
- **19:56** `105e333` M0 gaps: xtask ci exports TERRANE_TIER (full tier with --full) and TERRANE_GPU_KERNELS (changed kernels, quick tier) (4 files)
  - Every cargo step of xtask ci gets TERRANE_TIER, so --full runs the full conformance tier and rule 12 in the full tier (stale kernels fail). In the quick tier the GPU steps get TERRANE_GPU_KERNELS with the type ids declared in the changed kernel files (terrane-gpu-kernels/src/<kernel>.rs, packs/<pack>/src/gpu.rs); any other GPU-path change, --all and --full leave it unset. The trial rule-12 test ex
- **19:45** `1d712ba` M0 gaps: interim kernel self-test in the CLI uses terrane-core only (6 files)
  - terrane-testkit-gpu must not be a normal dependency (GP1c placement test). cmd::eval::selftest_kernels compares each reached kernel's outputs with the CPU at 128 px (strict, fresh session) and stores Passed/Failed on the executor through Setup::selftest until GP2.
- **19:42** `12f83f8` M0 gaps: rule 6 checks file writes outside ctx in a sandboxed child process (6 files)
  - The rule-6 evaluations run once more in a child process (the same test binary, --exact <test>) whose cwd, TMPDIR, HOME and XDG_* point into a fresh temporary directory; new, changed or removed files there fail rule 6. The child replays the parent's earlier reports of the thread so multi-check tests behave the same. New broken sample node sample.file_leak is caught by rule 6 only.
- **19:35** `9e155d1` M0 gaps: trial GPU kernels run through the CLI, attach(&mut GpuRegistry), CLI binary tests in CI (21 files)
  - Trial kernels move to terrane_pack_trial::gpu (attach_gpu); the CLI attaches them plus terrane_gpu_kernels::attach(&mut GpuRegistry) and runs an interim parity self-test until GP2. GPU tests assert gpu_jobs > 0, compare with GpuTol and fail without an adapter unless TERRANE_GPU_TESTS=skip. xtask ci runs clippy and tests/cli.rs with trial-nodes.
- **19:02** `d6122e9` M0 verify io: tfield and tpaint check the zstd frame size before decompressing (3 files)
  - A few corrupt header bytes could claim up to 2^30 values (4 GiB) and decompress allocated the whole output before failing. The stated frame content size must now equal the size the header implies.
- **19:00** `c4498e8` M0 verify io: project worlds are validated on load; CLI stdout errors and failed nodes are reported (5 files)
  - WorldInfo::validate (finite rectangle within +-1e8 m, at least 1 mm wide and high, finite height range lo <= hi, finite sea level); Project::from_value refuses a bad world as Corrupt. Before, a world of 1e308 m made trial nodes overflow i64 and one of 1e-300 m made scatter overflow. The CLI writes results through emit(), so a full disk or closed stdout is exit 1, not a panic (exit 101). eval print
- **18:58** `e3b8937` M0 verify io: reader fuzz tests; raw size overflow, store manifest bounds, refcount underflow, unique atomic temp files (7 files)
  - decode_raw and RawSidecar::file_bytes saturate instead of overflowing on huge sizes. StoreManifest::validate bounds origin and extent (MAX_WORLD_PX), tiles per level (MAX_TILES_PER_LEVEL) and the top-level pixel size; tiles_covering sizes its Vec in usize. add_refs(k, 0) no longer stores a zero count that release() underflowed. write_file_atomic uses a unique temporary name per call (concurrent wr
- **18:42** `fb713b0` M0 verify gpu: rule 12 asserts every GPU job ran on the GPU lane thread (1 files)
  - The faulty executor recorded each job's thread, but nothing checked it. Plan 2.10: GpuKernel::eval runs on the lane; pool threads never block on the device.
- **18:39** `da4383b` M0 verify gpu: forced GPU faults on lavapipe, trial GPU kernels in CI, gpu_jobs in eval summary (5 files)
  - New crates/terrane-gpu/tests/faults.rs: bad shader, buffer over the limits, NaN output and a simulated device loss (device.destroy) on the real device, through run_node: CPU bits, one notice, kernel off, second loss turns the session off, strict mode returns the GpuError, no hang. xtask ci: the trial pack's gpu_kernels test (feature gpu-tests) was never run or linted by CI; it now runs in target-g
- **18:21** `fec0be9` M0 verify threads: threads.md lists the thread-count tests (1 files)
- **18:21** `9a0dec7` M0 verify threads: fix the flaky only_named_threads_exist test (1 files)
  - A new thread carries its creator's name until its start code renames it, and a rayon pool returns before all its threads have started, so the thread list sometimes showed one thread with the test's name (2 to 3 failures in 100 runs). The test now waits up to 5 s until every new thread has its own name; 200 runs, no failure.
- **18:19** `68b1b7c` M0 verify engine: cargo test --workspace green (placement check enforced in CI only) (2 files)
  - terrane-testkit-gpu's placement test failed under a plain cargo test --workspace, which builds every crate in one target dir by nature. It is now enforced when TERRANE_CHECK_PLACEMENT=1 (set by cargo xtask ci for the gpu kind) or under the gpu agent env, and reports the location otherwise.
- **18:10** `de952c6` M0 verify engine: non-finite Region and Paths params are errors (2 files)
  - The contract says non-finite numbers are errors in Params::normalize; Region and Paths values passed NaN and infinity through.
- **18:08** `332e4c8` M0 verify engine: rustfmt, GPU strip test robust under parallel tests (3 files)
  - no_dispatch_covers_more_than_one_strip counted dispatches of the shared executor and failed (8 != 5) when other tests of the file ran at the same time under plain cargo test --workspace; it now checks the exact split through the strip ids and the dispatch count as a lower bound.
- **18:07** `39edfbb` M0 verify threads: CLI eval also compared at 7 threads (1 files)
  - same_png_for_one_and_four_threads now checks every output of the landscape fixture (paths and points too) at 7 threads, more threads than cores.
- **18:00** `bf5592b` M0 verify threads: close gaps in the no-direct-rayon clippy rule (6 files)
  - Adds ThreadPool::{spawn, scope, join, broadcast, current_num_threads, ...}, ThreadPoolBuilder::build(_global), par_bridge, par_extend, from_par_iter, par_drain and the r/split chunk methods to the disallowed list of the three restricted clippy.toml copies (checked with a probe: each now warns). cargo xtask ci now also fails when the copies differ. rustfmt of the new tests.
- **17:59** `217dc88` M0 verify threads: non-blocking job start, run-return cancel latency in the stress test (3 files)
  - EvalPool::spawn (additive, MT1b's request) lets the scheduler queue pool jobs without install, so the coordinator never waits for a free pool thread. The stress test now also asserts that a cancelled run returns within 100 ms (worst measured 3.2 ms).
- **17:58** `3d541c0` M0 verify engine: planner-time node code is guarded (4 files)
  - A panic in halo_m/align_px/input_regions unwound through Engine::evaluate; now the node's step fails with NodeError::Panic. Infinite halos and input regions above 2^22 px a side fail with Contract instead of a huge allocation. topo_order: an edge from a missing node is not a loop. Field::get_clamped on an empty field returns 0 instead of panicking. Contract change log row 9.
- **17:48** `5a0a521` M0 verify engine: DeltaOf tile invariance, grid_region rounding, mask blend ends (6 files)
  - upsample keeps the DeltaOf input's margin and the engine plans that input on ops::resample::delta_margin_region (Halo fallback, overrides, refine levels); tests that failed before (0.43 m and 0.77 m tile mismatch). WorldInfo::grid_region gave 50 rows for 49 px across. Mask blend exact at t=0/1 for non-finite values, NaN mask = 0. Noise range test over every basis. Contract change log row 8.
- **17:47** `be3e46f` M0 verify threads: IO job results and the pending count change together (1 files)
  - IoTicket::wait could return before the IO thread lowered the pending count (the flaky io_job_panic_is_reported_not_fatal). The result is now published and the count lowered under the count's lock, so wait() implies not pending and wait_idle() implies every result is in its ticket. 300 reruns of the io tests: no failure.
- **17:46** `206babb` M0 verify threads: thread-count determinism tests at 1, 2, 3, 4 and 7 threads (6 files)
  - Every parallel kernel of terrane-core (kernel_threads.rs) and every trial node through the job scheduler and the tiled mode (trial tests/threads.rs) give equal bits at 1, 2, 3, 4 and 7 threads. Rule 2's full tier now adds 3 threads (the app's Auto here).
- **17:35** `6c43ec3` M0 E9: CLI skeleton (10 files)
  - clap command tree with every subcommand (stubs name their owner), global evaluation flags, thread plan and GPU executor set-up; eval (PNG/EXR/SVG/CSV/PLY plus hillshade, node actions), info and nodes (registry as JSON). Golden PNG test, 1 vs 4 thread equality, lavapipe strict run, wgpu-free --no-default-features build.
- **17:19** `e9a62c4` M0 G1: handoff note (1 files)
  - Handoff for the name gate: list, deny-list check, and an open question on whether the approval was given by the user.
- **17:18** `2e4bf80` M0 Q1a: Kernel benchmarks and first baseline (8 files)
  - tools/bench (terrane-bench) times 27 terrane-core kernels at 1, 2 and 4 threads with a foreign-CPU check, writes docs/perf/m0/baseline.json and baseline.md (table against plan 2.9 estimates, ns/px targets, cost formula inputs). Light kernels are rows marked not yet built.
- **17:04** `9fca84e` M0 E1b: Contract trial, fixtures and freeze (38 files)
  - Trial pack (10 trial nodes, 22 fixture nodes) through conformance in both tiers, at 1/2/4/7 threads, direct and tiled; two trial GPU kernels through rule 12 on lavapipe (feature gpu-tests); fixture documents in tests/fixtures; accepted contract change requests applied (framework names, fx.mask in check, run_cancellable + cancel_handle, ConformanceCfg far_field/structural, Resource non_exhaustive);
- **17:02** `2e39a4f` M0 G1: names approved by the user (1 files)
  - All rows of docs/names.md change from proposed to approved (user decision of 2026-12-18, no changes). tools/names/deny.txt starts empty.
- **16:48** `97eab0f` M0 G1: names list uses only plan names (1 files)
- **16:47** `358e22e` M0 G1: names list for approval (1 files)
  - docs/names.md lists every node label and type id, pack, template, tool and option name of plan sections 3, 4 and 5.1, all with status proposed, for the user's approval.
- **16:45** `3875593` M0 E5: IO: images, raw, meshes, points (12 files)
  - Readers for PNG 8/16, TIFF 8/16/32f, EXR, JPEG, WebP (lossless and lossy), raw r16/r32 with JSON sidecar, SVG as raster (resvg) and as geometry; writers for PNG16/8/RGBA8 (row streaming, ordered dither), TIFF u8/u16/f32 (BigTIFF), EXR f32/f16, lossless WebP, SVG paths in world units; OBJ/glTF/GLB/STL mesh readers; grid OBJ and binary PLY mesh writer with skirt, UVs and water mask; streamed CSV and
- **16:22** `0f1edb2` M0 E4: Flow kernels (6 files)
  - Labelled priority-flood with lake/spill table (no epsilon), integer flat resolution, D8 / hashed Rho8 / MFD routing, hierarchical routing inheriting parent receivers, stack and Kahn orders, accumulation, stream polylines with discharge and Strahler order, criterion benches.
- **16:13** `f678ddb` M0 GP1c: GPU conformance crate (rule 12) (9 files)
  - terrane-testkit-gpu: shared device runner, FaultyExecutor (faults at any job and point, per-job records), rule 12 checks (stale, ran on GPU, CPU parity, tiled vs whole, second run, far corner, cancel, painted mask + GPU chain, faults, fault at tile 5 of 16), check_gpu_kernels. Four broken sample kernels are caught. Fix in eval/tiled.rs: drop GPU entries of earlier windows after a failed GPU attemp
- **16:07** `56ccdba` M0 E6: project file, resources and paint model (5 files)
  - The .terrane JSON format with name.assets, migrations (v0 draft to v1), unknown nodes, params and keys kept on load and save, placeholders for unknown types. ResourceStore with revisions, blake3 hashes, content-named asset files and saves on the IO threads. Paint model: analytic strokes, seven ops, bounding-box index, tile- and thread-invariant compositing, sparse f32 bake (Flatten strokes) and th
- **15:56** `dfb0939` M0 E7: Testkit (12 files)
  - Conformance harness for rules 1-11 of plan 2.3 (3a and 3b separate) through the real evaluator with fixture source nodes, tiers and sizes from ConformanceCfg, check_pack, reported 3b accuracy, stream-overlap and seam metrics, goldens with TERRANE_BLESS, hillshade and false-colour PNG writers. Broken sample nodes caught by each rule. Fix in eval/engine.rs: Halo fallback covers the Catmull-Rom margi
- **15:50** `b27bfdf` M0 E3: handoff note test count (1 files)
- **15:50** `bf72556` M0 E3: noise and scatter (9 files)
  - Fixed-point (no f64) world-space noise: value, gradient and simplex 2D/3D with derivatives, cellular F1/F2 with id, fBm (standard, ridged, billow, damped), domain warp; hash-grid priority Poisson scatter (3 passes, halo 5r); bench; handoff note.
- **15:34** `030c750` M0 E1c: Tiled request mode (2 files)
  - Requests above 4096 answered in aligned 2048 tiles: materialisation rule with a reference-counted tile cache, world-field fallback for wide Pull footprints, tile-ready callback in row-major order, 16-bit float colour storage, tile units as windows of the shared scheduler, GPU-fault restart with one backend per node.
- **15:31** `e9139c0` M0 E2: ops: filters, geometry and the volume rule (10 files)
  - Separable Gaussian with one documented tap table and the exact/LOD low-pass; Horn gradient, slope, normals and Zevenbergen-Thorne curvature; banded exact EDT; polyline distance with a segment grid and even-odd fill; monotone cubic curve table; smooth min/max; triangle z-buffer rasteriser with a layer counter; the masked volume-preserving rule (ops::volume). Analytic and whole-equals-tiled tests, c
- **15:19** `105d5da` M0 E1d: parallel plan executor and backend integration (4 files)
  - eval/exec.rs runs E1's plans as job graphs on the evaluation pool (same bits as the reference executor at every thread count), GPU steps on the GPU lane with re-plan and discard of GPU entries after a failed attempt, a memory gate with headroom, tiled batches, one backend snapshot per preview ladder, and run_jobs for light-map and bake jobs. engine.rs: visibility of run_step, Slot, StepFail and po
- **15:17** `338e0fd` M0 GP1a: GPU runtime, core part (8 files)
  - WgpuExecutor and its GpuCtx on wgpu (Vulkan only): adapter ranking and override, capability record (JSON), own device with error scopes, GPU memory budget with waiting, row-strip dispatch with a checkpoint and cancel check per strip, crop pass and MAP_READ readback, pipeline cache by blake3 of the WGSL. Tested on lavapipe (16 device tests, 25 unit tests).
- **15:04** `18653bf` M0 B1: Tile store (5 files)
  - Tile file format (.ttl, 32-byte header) with byte-shuffled F32Zstd, U16Zstd, U8Zstd, F16Lz4 and F32Lz4 codecs; TileStore with manifest, atomic writes (newest wins), RAM LRU with byte cap, disk cap, reference counts, async writes on the IO threads with a tile-window ticket, read_region with stitching and resampling; tiled pyramid builder; codec and store bench.
- **15:01** `2438e31` M0 E1: evaluator (direct mode) (11 files)
  - Pure depth-first planning with blake3 keys (backend tag included), the sequential reference executor with pull pass, pins and consumer counts, budget with LRU eviction and shrink, bypass, framework mask blend, override world fields, Halo fallback, Global prepare at S with stable layout and refine levels (ratio 4), resample adapter, chain fusion, GPU attempt and re-plan, status and timings, cancel,
- **14:50** `248253a` M0 MT1b: job scheduler (4 files)
  - eval/sched.rs: job graph with ready counters, T run tokens, byte reservations (Reserve trait, ByteBudget), consumer reference counts, depth-first ready order, tile window with IO tickets, GPU lane, cancel flag and a nesting counter. loom models of the primitives, a 200-graph stress test with cancels under a 60 s watchdog, the oversized-reservation and 2 GB wide-graph tests, and the handoff note.
- **14:28** `814682e` M0 GP0: GPU hook types, backend choice, fallback and shared WGSL (14 files)
  - core::gpu types and traits without wgpu (policy, tolerances, kernel spec, GpuKernel/GpuCtx/GpuExecutor, caps, handles, errors, GpuSetup), GpuRegistry with the stale-kernel check, CostModel/CostTable with the static min_px rule, shared WGSL (hash, two-word cell arithmetic, common bindings) checked with naga and an IR interpreter against ops::hash test vectors; eval/backend.rs with the static backen
- **14:21** `8a8f725` M0 MT1a: parallel helpers (ops::par) and thread pools (9 files)
  - ops::par with fixed 32-row bands, ordered reductions, world-aligned blocks, chunks, join and a stable parallel sort; eval/threads.rs with ThreadPlan (setting, --threads, TERRANE_THREADS, cores), named evaluation pool with 8 MB stacks, 1-thread global and solo preview pools, two counted IO threads, nice +5 in the app and low-priority mode. Determinism tests at 1, 2, 4 and 7 threads, thread-name and
- **14:11** `83f1549` M0 E0b: types and contract draft (23 files)
  - Data model, params, NodeSpec, Node trait, contexts over dyn CtxBackend with MemBackend, Registry, graph document and patches, variation::propose, ops::hash (32-bit words, test vectors), fmath, resample, pyramid and residual transfer; docs/node-contract.md as a draft with the thread rules.
- **14:03** `107cf79` M0 E8: colour library crate (16 files)
  - Oklab/Oklch/sRGB maths and gamut clip, Gradient with 1024 LUT, Palette and .tpal.json, Library with search and 8-sample similarity, k-means++ and quantile extraction, 24x10x10 procedural generator (2,400 palettes), 134 curated palettes, contact sheet example and PNG.
- **13:53** `332c096` Add devlog.md and its generator (2 files)
  - devlog.md lists what was built and when, generated from the git history by tools/devlog/devlog.py.
- **13:50** `bb920f4` M0 E0a: workspace, module lists, spikes, CI and deny-list (371 files)
  - All crates of plan 2.1 as compiling stubs with full module lists, benches and dev-dependencies; profiles, lints and clippy determinism rules; tools/agent-env.sh with shared app/gpu targets and locks; cargo xtask ci (quick, full, tsan) and the name deny-list; spike programs and results in docs/dev/agents.md; handoff notes README and E0a note.
- **12:48** `376c624` Add GPU compute and explicit multithreading to the plan (3 files)
  - New sections 2.9 (thread model) and 2.10 (GPU compute through wgpu), 15 new work packages, changed packages, coverage rows, risks and decisions.
- **12:13** `ced9d53` Fix file ownership of the Tempestarium export package (1 files)
- **12:13** `d6d7436` Add Tempestarium export and the end-phase climate pack to the plan (3 files)
  - v1: export preset and CLI command that write the heightmap and settings Tempestarium reads. End phase M5: port of the Tempestarium weather model as a Climate node whose outputs drive erosion, snow, plants and sand.
- **12:08** `21d6bef` Add WebP and SVG image support to the plan (3 files)
  - Import: WebP raster, SVG raster and SVG geometry as paths. Export: lossless WebP for colour maps and masks, SVG for contours and paths.
- **12:00** `c350d90` Set the app theme to the flat dark look of the approved mockup (6 files)
  - Update the theme section of the plan (PLAN.md, plan.json, plan.html) and add the mockup stylesheet and screenshots as the reference for the UI kit.
- **07:46** `9960f6f` Add build plan for the Terrane native terrain app (3 files)
  - Plan documents for phase 1: PLAN.md, plan.json and plan.html with diagrams, node catalog, coverage table and viewport camera specification.

### 2026-12-17

- **22:41** `d044896` Initial commit (1 files)
