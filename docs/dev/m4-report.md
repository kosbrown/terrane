# Terrane M4 report: proof and delivery

> **M4 DONE: merged into `main` by PRs #9 to #17 (2026-12-23 and 24).** The closing check (section 16, 2026-12-24) is green: `cargo xtask ci --all` **3523 passed, 0 failed, 46 ignored** on the committed HEAD, and the three 8K UI scripts **pass in tiers A and B (6 of 6 runs)**.
> The lines below are the results of the final check on branch `claude/m4-build` (2026-12-23/24), before the closing check.
> `cargo xtask ci --all` (quick tier, every crate, run in two parts): **3489 passed, 9 failed, 46 ignored.** 6 failures are timing bounds under load (rules 5 and 11) and pass alone; 3 came from uncommitted work of other agents. Clippy, the deny-list and the GPU, CLI and examples steps pass. rustfmt found 10 committed files unformatted; fixed (section 8).
> UI scripts, tiers A and B: **96 of 96 runs pass** (48 scripts); the Q3 end-to-end suite passed **twice in a row** in both tiers; `viewport_presets_golden` passes on its re-blessed goldens. The three 8K scripts did not run: the shared big-evaluation lock was held by a stale process (section 8).
> Package: `cargo xtask package` and `packaging/test-clean.sh`: **8 of 8 checks pass** (after a fix of the smoke script). Explainer: offline, light and dark, 0 outside requests.
> **R1:** the user signed off all nine review sheets (2026-12-23). **Names:** all M4 rows approved (recorded approval); none open.

Date: 2026-12-23 and 24. Branch `claude/m4-build` (starts from `main` after the M3 merge, `057e734`;
81 commits on top of it with this report, 874 files changed). Machine: 4 cores,
15 GB RAM, no GPU. Software Vulkan: lavapipe for compute, llvmpipe for the window (Mesa 25.2.8).
Xvfb for every window. Rust 1.97.0.

M4 is the milestone "Proof and delivery". It contains the ten packages of `docs/plan.json` with
milestone M4: Q1b, Q2, D3, Q3, R1, D1, D2, X1, HL24 and HL25. The lead added work that the
user asked for during M4 (section 2). The app and the CLI still register **96 nodes in 20
packs**; M4 adds no node type. Nothing of M5 is in M4.

An HTML version of this report: [`m4-report.html`](m4-report.html) (images as files) and
[`m4-report-standalone.html`](m4-report-standalone.html) (every image inside the file).

## 1. Result in one paragraph

All ten plan packages are built and committed, with the work the lead added (viewport layers,
grey base mesh, Import heightmap and Refine, the guided tutorial, Generate heightmap, the real-GPU
test). Q1b measured the node costs and the builds: after Q1b the estimate is within 2x for 7 of
12 builds (before, it was 1.7x-6.4x too low). The 8K budget check **failed** (Mountain Range at
8K: killed at 11.66 GiB) and is recorded with its numbers. Q2 proved tiled builds at 16K, 32K
and 64K, sparse 256K blocks and a full 256K tile row (bit-equal windows, no seams, resume); it did
not prove a complete 256K build or the heavy chains at 4096 and above. The tar.gz starts in a
clean environment with lavapipe and with no Vulkan at all. The user signed off the visual review.
The quick-tier CI shows no failure of committed code apart from timing bounds under load. Every
UI script passes in both tiers. This check fixed four small faults: unformatted files, a stale
smoke script and demo scene, and a stale feature row. Work of other agents was still in progress
during the check (section 13); its owners commit it with green checks before the PR.

## 2. What M4 contains, per package

Clean room: no Hesiod or HighMap code, docs text or distinctive label was read or copied. HL24
and HL25 are Terrane's own design; HL25 follows the OpenUSD specification. The handoff notes in
`docs/dev/handoff/` give the details of each package.

### The ten plan packages

| Package | What it gives | Definition of done |
|---|---|---|
| Q1b Measured estimates | `docs/perf/final/` (`devbox.json`, `README.md`, `node-costs.json`, raw runs, scripts). Measured `ns_per_px` of 50 node types in 47 pack files (metadata only; no result changed). A 25 % regression gate in `terrane-bench` (`--gate`, `--slow`). The 8K budget check. | Met, with a failed check: the 8K budget check is recorded as **failed** with its numbers (section 3). All numbers were taken under load from other agents. |
| Q2 Scale verification | `tools/scale/` (runs, seam metric, tiled = direct windows, resume, precision checks; 12 unit tests) and `docs/verification.md`. | Met: every run finished with a complete manifest; seam gates pass; the limits are stated in plain words (section 5). |
| D3 Templates and feature status | Twelve templates (plus Blank) with frames, a note on every node, Output nodes and thumbnails; `docs/features.toml` (112 rows). | Met: every template opens and evaluates with no warning; names pass the deny-list; one entry per coverage row. |
| Q3 End-to-end UI suite | Six scripts on real templates (`new_template.jsonl`, `e2e_*.jsonl`), goldens, `tools/ui-golden.sh` (repeat, bless, review sheets). The re-blessed `viewport_presets_golden` (section 10). | Met: the suite passed three passes in a row in tiers A and B (Q3), and again in this check (section 8). |
| R1 Human visual review | Nine contact sheets in `docs/review/sheets/`, the request with 17 questions, the result file. | Met: **the user signed off all nine sheets as they are on 2026-12-23** (section 11). |
| D1 Packaging and README | `cargo xtask package` (release build, library check, `THIRD-PARTY.md`, stage, reproducible `tar.gz`), `packaging/` (desktop file, icon, `install.sh`, `appimage.sh`, `test-clean.sh`), `LICENSE`, the user README. | Met on this machine (section 6). No container runtime: the clean environment is `env -i`, a private mount namespace with no Vulkan, and a chroot. |
| D2 Explainer and video | `cargo xtask video` (a 97 s captioned demo, MP4 and WebM, six stills) and `cargo xtask explainer` (one self-contained HTML page, light and dark). | Met: both commands run; the page opens offline in both themes; the video is 96.9 s (section 7). |
| X1 Tempestarium export | `terrane export tempestarium` and the Output layout Tempestarium: a 1000 x 1000 grey PNG and the settings files; four warnings (plus two clamp cases) as Build notices and in the settings file; a Rust reader of the PNG written from plan 5.1. | Met: the reader gives the land fraction and the peak within one grey level; every warning fires in a test. |
| HL24 Example graph per node | 96 example projects `assets/examples/<type id>.terrane`, `terrane examples render`, 96 pictures in `docs/nodes/examples/` and on the node pages, the CI step "examples smoke". | Met: one example per registered type (test), all run in CI, same bytes twice. |
| HL25 USD scene export | Output layout USD scene: one `.usda` text stage with the terrain mesh (HL10 adaptive mesh), a UsdPreviewSurface material with the colour texture, Points and BasisCurves. | Met: the test suite parses the file back and checks the prims; OpenUSD 0.26.11 opened the stages with 0 validation errors (by hand, scratch venv). `usdcat` is not installed here (optional check skipped). |

### Work the lead added during M4

| Work | What it gives | Handoff or record |
|---|---|---|
| Viewport layers | The 3D preview drapes the colour Output on the height Output. Layer switches Shape, Color, Light, Water, Points and curves, Mask overlay, Contour overlay (Alt+1 ... Alt+7, View menu, Layers chip). A template opens in colour with no click. | `M4-viewport-layers-engine.md`, `M4-viewport-layers-ui.md`, `docs/dev/m4/viewport-layers/` |
| Neutral grey base mesh | With the Color layer off, the terrain is a neutral grey, not a tinted base. | `docs/dev/m4/grey-base/before-after.png` |
| Build tab fix | The Build tab names each Output by its file name and shows the real memory budget. | `docs/dev/m4/build-tab-fix.png` |
| Import heightmap and Refine | File > Import heightmap... (Ctrl+Shift+I), the Import settings section, the Refine chips (Blur, Surface Style, Hydraulic Erosion, Thermal Erosion, Palette Map). | `M4-guide-import.md` |
| Real GPU test | The first run on real hardware (GTX 1060, AMD Radeon iGPU, by the user): all self-tests and benchmarks pass. Measured speed-ups replace the plan's GPU guesses. GPU findings fixed (zero timer guard, Fedora lavapipe ICD name). | `docs/dev/m4/gpu-real/report.md`, `M4-gaps-r1-b3.md` |
| Verifier and gap rounds | Checks of the numbers, the exports, the release, the docs and the cross-package wiring; two gap rounds (Tempestarium layout of the Output node, re-blessed goldens, name approvals). | `M4-gaps-r1-*.md`, `M4-gaps-r2-*.md` |
| No skirt walls | The terrain mesh in the 3D preview has no vertical skirt walls at its edges. | `1c1d752`, `d0861a0` |
| Generate heightmap | When no height image is imported, File > Generate heightmap... (and a button in the empty Import section) makes a new document from a seed and a size. | `400f795`, `docs/dev/m4/guide/generate-heightmap.md` |
| Guided tutorial | Help > Tutorials... and the Welcome card "Take the tutorial": three short lessons (First terrain, Import a heightmap, Refine) with coach marks. | `a575a88`, `tests/ui/tutorial_lesson1..3.jsonl` |
| Contour casing | The contour overlay draws a light casing on both sides of each dark line, so it reads on the dark colours of the drape. | `3808c24`, `d917b9c`, `docs/dev/m4/contour-casing/` |

The last four rows were committed during this check. The CI run of section 8 started before
them; the delta run and the UI scripts ran after the tutorial and Generate heightmap commits.
Review fixes of the Generate heightmap work and the tutorial were still uncommitted at the end of
this check (section 13).

### Changed results

No `impl_version` was raised in M4. Q1b changed only the declared costs (`ns_per_px`), which
are metadata (plan 2.3). HL25 added an option to the Output node; its results in the graph
did not change. No node golden was re-blessed. UI goldens that changed are listed in section 10.

## 3. Measured numbers: time, memory, disk

All numbers come from `docs/perf/final/` (Q1b) and `docs/verification.md` (Q2) unless the row
says otherwise. Machine: Intel Xeon 2.10 GHz, 4 cores, 15 GB RAM, no GPU. **Load:** up to three
other agents built and tested at the same time. The 1-minute load average was 3-15 during
these runs. Times at 4 threads are 1.5-3x slower than on a quiet machine (estimate from the
quiet M0 kernel table).

### Builds of the reference graphs (Q1b, `terrane build`, CPU)

| Graph | Size | Threads | Time | Peak memory | Load max |
|---|---:|---:|---:|---:|---:|
| light (N01) | 4096 | 1 / 2 / 4 | 7.1 / 6.1 / 6.3 s | 0.76-0.79 GiB | 3.4-4.8 |
| light | 8192 | 4 | 23.8 s | 2.89 GiB | 6.4 |
| light | 16384 | 4 | 84.1 s | 10.71 GiB | 8.6 |
| dunes | 2048 / 4096 | 4 | 10.2 / 18.9 s | 0.41 / 1.40 GiB | 6.2 |
| canyon | 2048 / 4096 | 4 | 21.2 / 54.7 s | 0.82 / 3.40 GiB | 7.8 |
| alpine | 1024 / 2048 | 4 | 30.2 / 163.9 s | 1.56 / 8.72 GiB | 10.6 |
| Mountain Range template | 4096 (context 2048) | 4 | 356.5 s | 8.82 GiB | 11.0 |
| Mountain Range template | 8192 (context 4096) | 4 | killed by the OOM killer after 308 s | 11.66 GiB at the kill | 15.2 |

Disk: at most 0.64 GiB of output per build (light 16K); the build removes its scratch.

### Scale runs (Q2, `--tile 2048 --mem-budget 4G --threads 4`, load 3-15)

| Run | Time | Peak memory | Disk |
|---|---:|---:|---:|
| light 16K / 32K | 50 / 215 s | 6.01 / 6.40 GiB | up to 4 GB |
| light 64K (u16 RAW) | 1379 s | 6.83 GiB | 16 GB (the largest) |
| erosion 16K / 32K (Hydraulic Erosion at S 1024, refine levels) | 519 / 1569 s | 7.47 / 8.74 GiB | |
| light 256K blocks (3 x 4096 px) | 3-4 s each | 0.6-0.9 GiB | |
| erosion 256K blocks (3) | 44-47 s each | 2.2-2.5 GiB | |
| light 256K tile row (262144 x 2048) | 72 s | 6.67 GiB | |
| GPU path 8K on lavapipe (noise, blur, thermal) | 58 s (CPU 37 s) | 4.97 GiB | |

Free disk never fell under 17.8 GB during the Q2 runs.

### Other measured numbers

| What | Number | Source |
|---|---|---|
| Release build of `terrane` and `terrane-app` (`-j 2`) | 15 min 2 s (D1); 9 min 10 s (warm cache, load 7-14) in this check | D1, section 6 |
| Package | archive 30.2 MiB, unpacked 90.7 MiB, needs glibc 2.39 | D1 |
| Demo video | 96.9 s, MP4 2.2 MB, WebM 2.5 MB; recording 2.5 min wall | D2 |
| Explainer page | 4.8 MiB with the WebM inside | D2 |
| All 96 examples at 256 px / 128 px (CI smoke) | 32-38 s / 13.6 s | HL24 |
| Templates at 1024 px (every Output) | 244 s for all twelve (Cliff Face 35.7 s the slowest) | D3 |
| Tempestarium export of N12 | 0.41 s, 40 MB | X1 |
| USD scene of N12 + scatter + 2 curves, 1024 / 2048 | 15.1 / 52.4 s, 1.1 / 4.0 GB, `.usda` 12.7 / 25.4 MB (about 81 bytes a triangle) | HL25 |
| End-to-end UI suite, one pass (12 runs) | about 10-11 min under load | Q3 |
| `cargo xtask ci --all` in this check | about 4 h wall for all steps (two parts, load 2-17); see section 8 | section 8 |

### GPU (user run on real hardware, not this machine)

| Kernel at 4096 px | NVIDIA GTX 1060 | AMD Radeon iGPU | Plan estimate before |
|---|---:|---:|---:|
| Occlusion | 5.31x | 2.32x | 20-60x |
| Noise | 2.17x | 0.80x | 5-20x |
| Thermal Erosion | 1.68x | 1.56x | 3-10x |
| Blur | 0.73x | 0.33x | 2-6x |

The CPU side was 15 threads of a Ryzen 7 7800X3D, so these numbers do not compare with the
CPU tables above. Below 1x the GPU is slower than the CPU. Source:
[`m4/gpu-real/report.md`](m4/gpu-real/report.md).

## 4. Estimate error before and after Q1b

The build estimate is `terrane plan`'s time. Q1b measured the cost of each node on this machine
and wrote it into the node specs.

| | Before Q1b | After Q1b |
|---|---|---|
| Light, dunes, canyon graphs | 1.7x-6.4x too low (M3 found 2x-25x) | measured / estimate 0.34-3.0, median 0.83 |
| Builds within 2x of the estimate | few | **7 of 12** |
| Outside 2x | | light at 4 threads (2.3x-3.0x too low: load), alpine 1024 and dunes 4096 (2.6x and 2.9x too high) |

Why the last two miss: a Global node has one `ns_per_px` for its `prepare` at S and for its tile
phase. A separate prepare cost in `NodeCost` would fix it (an additive contract change; not
done). The plan's **memory** estimate does not follow the measured peaks: measured / planned
peak is 0.64x-5.2x (light 16K 5.2x). The 64K and 256K memory projections are therefore not
reliable.

**Projections (estimates, not measurements):** 256K light about 6 h on this loaded machine
(2-3 h quiet), alpine about 123 h; 256K outputs and scratch need 415-1889 GB of disk, more than
this machine has (252 GB).

**Regression gate:** an unchanged kernel gave 0.62x of the baseline (pass); the same kernel
slowed 2x gave 1.79x (fail, exit 1).

## 5. Scale verification: proved and not proved

From [`docs/verification.md`](../verification.md) section 1.

**Proved on this machine:**

- Full tiled builds of the whole world at 16K and 32K (light graph and a Hydraulic Erosion graph)
  and at 64K (light graph, u16) finish with complete manifests.
- Tiled = direct: every 4096 px direct window over tile corners is **bit-equal** to the tiled
  build (10 windows on the full builds, 9 on the 256K blocks and row).
- The seam metric finds no seam in any build, and it fails when a seam is injected (self-test).
- Resume after cancel at 16K gives a bit-equal result (light and erosion graph).
- Sparse 256K blocks at the origin, the centre and the far corner: complete, seam-free,
  bit-equal to direct. Precision at the far corner: within 4.6 mm of the 16K build.
- One full 256K tile row (128 tiles) in 72 s: complete, seam-free, bit-equal.
- The GPU path on lavapipe (software) at 8K: no fallback, at most 0.61 mm from the CPU build.

**Not proved:**

- No complete 256K build (415 GB of disk for the light graph).
- The heavy chains do not build at these sizes here: the alpine chain fails at 4096 and above,
  the Mountain Range template is killed at 8K. The proofs above hold for the light graph and a
  one-node erosion graph only.
- Memory above the budget: every large build used 1.5-2.2x its 4 GiB engine budget (bounded,
  but not a hard limit).
- Speed and correctness on real GPUs at scale; times on more than 4 cores.
- Tiled = direct on whole 16K or 32K images (only 4096 px windows).

## 6. Release package

`cargo xtask package` was run once more in this check (commit `cf25a98`, release build
`-j 2` with a warm cache, 9 min 10 s at load 7-14; the first run of the check, before the tutorial
commit, took 21 min 58 s). Result: `target-app/package/terrane-0.1.0-linux-x86_64.tar.gz`,
archive **30.8 MiB**, unpacked **92.6 MiB**, needs **glibc 2.39** or newer. `ldd` of both
programs lists only `linux-vdso`, `libgcc_s`, `libm`, `libc` and the loader (X11, Wayland,
Vulkan and EGL are opened at run time). `THIRD-PARTY.md` lists 327 crates; 20 crates publish no
licence file (the package carries a note for each).

`packaging/test-clean.sh` (as root, 43 s):

| Check | What it does | Result |
|---|---|---|
| extract | unpack into an empty folder | PASS |
| libs | `ldd` lists only glibc, X11/Wayland and Vulkan loader libraries | PASS |
| install | `install.sh` links the programs and writes the menu entry; `--uninstall` | PASS |
| cli-lavapipe | `env -i`, lavapipe: `terrane gpu info`, `terrane build dune-field.terrane --res 512` | PASS |
| cli-no-vulkan | no Vulkan driver and no Vulkan loader (private mount namespace): CPU path | PASS |
| cli-chroot | a chroot with only the package and the five libraries: the build completes | PASS |
| app-lavapipe | the app under Xvfb opens Dune Field from the Welcome sheet, two screenshots | PASS |
| app-no-vulkan | the same with no Vulkan at all (wgpu GL fallback, llvmpipe) | PASS |

**Total: 8 of 8 checks pass**. The first run of
this check failed app-lavapipe and app-no-vulkan: the tutorial commit `a575a88` renamed the
"Skip tips" button to "Not now", and `packaging/smoke-app.jsonl` and the demo scenes
`docs/media/scenes/demo.jsonl` still waited for the old label. Fixed in `3246ad0` ("M4 final:
fix the package smoke script and the demo scenes after the tutorial"); then all checks passed.

Limits: no container runtime here (the clean environment is `env -i`, a mount namespace and a
chroot); tested only on Ubuntu 24.04 under Xvfb (not on a desktop session, not under Wayland,
not on Fedora or Debian); glibc 2.39 rules out Ubuntu 22.04 and Debian 12.

## 7. Templates, examples, explainer and video

- **Templates (D3).** Twelve files in `assets/templates/` plus Blank: Mountain Range, Canyon,
  Dune Field, River Valley, Island and Coast, Glacial Valley, Imported Heightmap, Rock Outcrop,
  Cliff Face, Layered Construction, Layered Erosion, Planet / Material Tile. Each has frames per
  step, a note on every node, two or three Output nodes and a thumbnail. The test
  `templates_open_check_and_evaluate` opens and evaluates all twelve with no warning; the UI
  scripts `templates_open.jsonl` and `new_template.jsonl` open them in the app.
- **Feature status (D3).** `docs/features.toml`: 112 rows, **99 proved** (65 in full, 34 in a
  reduced v1 form), **3 v1 rows not proved** (the two 256K rows, the GPU benchmark on the user's
  machine), 10 later. This check flipped the Tempestarium row to proved (the Output layout was
  added in gap round 1; the row was out of date).
- **Examples (HL24).** 96 example projects, one per node type, and 96 pictures on the node pages
  (`docs/nodes/examples/`, 11 MB). CI renders all of them at 128 px on every run.
- **Explainer and video (D2).** `cargo xtask explainer` writes `docs/explainer/terrane-explainer.html`
  (not committed: generated output). `cargo xtask video` writes `docs/media/terrane-demo.mp4`
  and `.webm` (committed, 96.9 s, six scenes on the Dune Field template).

In this check `cargo xtask explainer` wrote the page again (4.8 MiB; 112 features, 14 build
runs; under one second). The Playwright check `docs/explainer/check.cjs` (Chromium, `file://`,
every other request blocked) passed in both colour schemes: 13 images, 0 broken, 3 diagrams, the
video has its metadata (96.92 s), the theme switch changes the background, **0 outside
requests**, 0 page errors. The video was not recorded again (it needs about 5 minutes on a quiet
machine; the take of D2 is committed). Its scene script is now up to date with the tutorial
(`3246ad0`).

## 8. Test results

### `cargo xtask ci --all` (quick tier, debug profile)

The first run started at 21:30 (HEAD `0ecbc8e`). The tool that ran it stops a background
command after 2 hours, so the run stopped at 23:31 inside the headless tests (after
`terrane-pack-form3d`). I ran the remaining steps with the same commands, environment and target
folders (`TERRANE_TIER=quick TERRANE_RULE6_FILES=require`, `-j 2`, lavapipe), from 23:32 to
01:15. The machine was **not** quiet: up to three other agents built, tested and ran UI scripts
at the same time (load 2-17, mostly 6-12).

| Step | Result | Time |
|---|---|---:|
| fmt | **failed** on 5 committed files of the Import heightmap work (fixed in `6d61a4f`) and on uncommitted files of other agents; after the tutorial commit 5 more committed files (fixed in `cf25a98`). Committed files pass now. | 4 s |
| names (deny-list), clippy config copies, one wgpu, no wgpu in the headless crates | ok | 8 s |
| clippy `-D warnings`, headless (37 crates) | first run failed on 4 lints in uncommitted tutorial files; run again at 23:46: **ok** | 355 + 254 s |
| clippy, app / GPU / trial GPU kernels / CLI with trial nodes | ok | 412 / 296 / 123 / 8 s |
| tests, headless crates (165 test binaries) | **2954 passed, 9 failed, 41 ignored** (see below) | about 6600 + 7624 s |
| tests, app crates (`terrane-app`, `terrane-view`; 8 binaries) | 175 passed | 879 s |
| tests, GPU crates on lavapipe (22 binaries) | 348 passed, 5 ignored | 1902 s |
| trial GPU kernels (rule 12 on lavapipe) | 2 passed | 720 s |
| CLI binary tests (`tests/cli.rs`) | 10 passed | 108 s |
| examples smoke (`terrane examples render --res 128`, every node type) | ok: 96 rendered, 0 failed (19.2 s of rendering) | 653 s |
| **Total** | **3489 passed, 9 failed, 46 ignored** | about 4 h wall |

The 9 failures, and what I did:

| Test | Failure | What I did |
|---|---|---|
| `terrane-pack-basic` `noise::tests::octave_fade_passes_conformance` | rule 11 (speed): 265 ns/px, guideline 250 | Passed alone (load 5). Known since M2.5. |
| `terrane-pack-basic` `mask_morphology::tests::conformance_of_this_node` | rule 5 (cancel): 545 ms, bound 100 ms | Passed alone. |
| `terrane-pack-import` `tests::conformance_with_a_16_bit_png`, `tests::conformance_with_a_webp` | rule 5: 160 and 174 ms | Both passed alone. |
| `terrane-pack-paint` `tests::conformance_with_strokes_paint_mask` | rule 11: 106 ns/px, guideline 100 | Passed alone. |
| `terrane-pack-life` `tests::check_pack_conformance` | rule 5: Mask Collector 122 ms, Mask Split 170 ms | Failed once more alone at load 3-10 (30 min), passed on the next run alone (1630 s). Timing only. |
| `terrane-app-core` `tutorial::lesson::tests::titles_counts_targets_and_buttons_are_checked`; `terrane-nodes` `proposed_option_rows_have_a_target` | the tutorial files and name rows were uncommitted work in progress when the binaries were built | The tutorial was committed later (`a575a88`); see the delta run below. |
| `terrane-panel-sidebar` `the_welcome_sheet_opens_the_sheet_and_generate_makes_a_new_document` and its doc test | built from uncommitted Generate heightmap edits that another agent was changing at that time | See the delta run below. |

After these reruns no failure is left that is a fault of committed code, apart from the open
items of the delta run.

**Delta run** (02:00-02:16, HEAD `3808c24`, for the crates that changed after the first run:
`terrane-app-core`, `terrane-nodes`, `terrane-pack-import`, the colors, inspector, shell and
sidebar panels, `terrane-app`, `terrane-view`): clippy of all of them **ok**; `cargo xtask names
--strict` **ok**. The tests did not give a clean result, because other agents were again
changing these crates in the working tree: the sidebar tests did not compile against an
uncommitted signature change, the strict names test found one new uncommitted *proposed* row
("Generate heightmap, review fixes"), and `terrane-view` `overlay_goldens` failed against
uncommitted golden images of the contour work. These belong to the work in progress; its owners
run them when they commit (section 13).

### UI scripts

Every tracked UI script (48 scripts in `tests/ui/` and `tests/ui/_harness/`, without the three
big ones below) in tier A (`terrane-app --offscreen`, kittest with lavapipe) and tier B (the real
window under `xvfb-run`, llvmpipe), debug build of HEAD `8291f06`, `TERRANE_CLI` = the release
CLI of the package build, 02:45-03:36, load 3-13:

| Result | Runs |
|---|---|
| Pass in tiers A and B (48 scripts) | **96 of 96** |

Among them: the six Q3 end-to-end scripts (`new_template`, `e2e_build_export`, `e2e_edit_undo`,
`e2e_paint`, `e2e_path_route`, `e2e_save_reopen`) with their goldens, `viewport_presets_golden`
(the re-blessed goldens, section 10), `viewport_topographic_golden`, `card_preview`,
`theme_light_dark`, `templates_open`, `review_ui`, `import_heightmap`, `generate_heightmap`, the
three tutorial lessons, `viewport_layers` and `viewport_underside`. `verify_app_e2e`, the flaky
script of the M3 report, passed in both tiers.

**Q3 suite, second pass in a row:** `tools/ui-golden.sh --tier both --repeat 1` right after
the run above (03:36-03:41): **12 of 12 runs pass**. So the end-to-end suite passed twice in a
row in both tiers, goldens within tolerance.

**The three big scripts** (`viewport_8k`, `viewport_edit_cancel`, `region_build`: 8192 px
previews and builds) must run under `/tmp/terrane-bigeval.lock`. **They were not run in this
check:** an Xvfb process with no parent (its `xvfb-run` had ended; not started by me) held the
lock from about 00:57 to the end of the check, so every agent that waited for it was blocked. I
did not stop another agent's process. Q3 ran these three scripts in tiers A and B under the lock
before (all six runs passed, `docs/dev/handoff/Q3.md`). **Closing check:** all six runs pass (section 16). The command is
`TERRANE_CLI=$PWD/target-app/release/terrane flock /tmp/terrane-bigeval.lock tests/ui/_harness/run.sh --tier both tests/ui/viewport_8k.jsonl tests/ui/viewport_edit_cancel.jsonl tests/ui/region_build.jsonl`.

## 9. Names

The user approved all new M4 names on 2026-12-23 ("Approve all names",
[`m4/names-approval.md`](m4/names-approval.md)). This check set the status of the last six
committed M4 rows to *approved* (Viewport layers, Viewport layer actions, Viewport layers review
fixes, Import heightmap command, Import settings, Refine chips; commit "M4 final: approve the six
recorded M4 name rows"). No committed row is *proposed* now.

Work in progress during this check added eight more M4 rows (tutorial, Generate heightmap,
Add Camera View, Import empty state). They are covered by the same recorded approval ("the M4
rows that the running work still adds: guided tutorial, Generate heightmap ..."), so this check
set them to *approved* too (commit "M4 final: approve the M4 tutorial and generate name rows").
**Names to approve: none.** `cargo xtask names` (the deny-list) passes; the strict names check
result is in section 8.

## 10. Re-blessed goldens: `viewport_presets_golden`

The M3 report listed `viewport_presets_golden` as failing in tiers A and B (1.49 % of the pixels,
the old goldens with box side walls). The user approved the plane look on 2026-12-23. Q3
re-blessed the 44 goldens (22 per tier) and looked at every image: no walls; the terrain and each
camera preset are correct. Only the band of the old front walls changed.

![viewport_presets_golden before and after](m4/viewport-presets-before-after.png)

*Old golden from `main` (left), new golden (middle), changed pixels in red (right), four of the
presets.*

Other UI goldens that changed in M4, each with before/after images in `docs/dev/m4/`: the
`new_template` top view after the colour drape (`viewport-layers/new_template-viewport_top-*-before-after.png`)
and the render-bridge golden after the grey base mesh (`grey-base/`).

In this check `viewport_presets_golden` ran in tiers A and B against the re-blessed goldens (section 8).

## 11. Visual review (R1)

The reviewer is the user (plan decision 11). R1 made nine contact sheets (landforms, surface
styles, erosion at three world sizes, curated palettes, Natural mode palettes, biomes, templates,
app screens dark and light) and a request with 17 questions:
[`docs/review/request.md`](../review/request.md).

**State: signed off.** The user signed off all nine sheets as they are on 2026-12-23 ("Sign off
as is"), with no tuning round ([`docs/review/result.md`](../review/result.md)). The 17 questions
stay open as notes for later milestones.

What the user should still look at before the merge (new since the sheets, from this check):

1. The app started from the package, with a template open (section 12).
2. The explainer page in light and dark (section 12).
3. The viewport presets before and after (section 10).

## 12. Screenshots

All screenshots: window 1600 x 1000 under Xvfb (screen 1920 x 1200), llvmpipe for the window,
lavapipe for compute. Full size in the session scratchpad (`m4-final-*.png`); small WebP copies
in [`m4/final/`](m4/final/).

**The app started from the tar.gz** (`packaging/test-clean.sh`, check app-lavapipe: `env -i`,
HOME in an empty folder, the programs from the unpacked archive). The Welcome sheet shows the 13
templates, the tutorial card and the four start buttons:

![The packaged app: the Welcome sheet](m4/final/package-welcome.webp)

**A template open** (Dune Field, from the Welcome sheet; the script views Wind Sand, so the 3D
view shows the dunes in the neutral grey of the Shape layer; 5 nodes in four frames; Issues 0):

![The packaged app with the Dune Field template](m4/final/package-dune-field.webp)

The same smoke script with no Vulkan driver and no Vulkan loader (check app-no-vulkan) gives the same
picture through wgpu's GL fallback (preview 7.5 s against 13.9 s).

**A template in colour, light and dark** (`tests/ui/new_template.jsonl`, tier B: Dune Field
from the Welcome sheet, the top view with the colour drape of the viewport layers):

![Dune Field in the light theme](m4/final/template-light.webp)

![Dune Field in the dark theme](m4/final/template-dark.webp)

**The explainer page**, top of the page, light and dark (`prefers-color-scheme`):

![The explainer page, light](m4/final/explainer-light.webp)

![The explainer page, dark](m4/final/explainer-dark.webp)

What I saw: the Welcome sheet and the editor read well; the template cards still show an icon
instead of the thumbnail PNG (known, section 13). The explainer text, cards, video and stills
are clear in both themes; no overflow.

## 13. Open items and known issues

### Open items of the definition of done

| Item | Who | Packages |
|---|---|---|
| The 8K budget check failed (Mountain Range at 8192 killed at 11.66 GiB). Accept it as a recorded limit of this machine, or fix the memory of node `prepare` and workers. | Lead; B2, E4, N11, N12 | Q1b |
| All Q1b and Q2 numbers were taken under load 3-15. Re-run `docs/perf/final/scripts` and the gate baseline on a quiet machine before a release figure. | Lead / user | Q1b, Q2 |
| No complete 256K build; the heavy chains (alpine, Mountain Range) are not proved at 4096 and above. | Lead (accept) | Q2 |
| A manual import of a USD scene into Blender or usdview (written in `docs/nodes/basic.md`); `usdcat` is not installed here. | User | HL25 |
| A check of the Tempestarium files in Tempestarium itself (the Rust reader follows the plan text). | User | X1 |
| A test of the tar.gz on a real desktop (Wayland, Fedora, Debian) and with a real GPU. | User | D1 |

### Known issues and their owners

#### Found in this check

| Issue | Owner |
|---|---|
| The shared working tree changed during the check: uncommitted work of other agents (tutorial, Generate heightmap fixes, viewport overlay) did not compile or failed clippy and tests for some time. The numbers in section 8 say which run saw which state. **Resolved:** all of this work is committed; the closing check ran on the committed HEAD (section 16). | Lead (process) |
| Committed files were not rustfmt-clean twice (fe3c2c0, 400f795, a575a88). Fixed in `6d61a4f` and `cf25a98`. A pre-commit `cargo fmt --check` would stop this. | Lead (process), M4 guide |
| At the end of the check, uncommitted review fixes of Generate heightmap and the tutorial: the sidebar tests do not compile against a changed signature; a new name row "Generate heightmap, review fixes" is *proposed* (strict names check fails); `tutorial_facts.rs` and `tutorial/engine.rs` are not rustfmt-clean. **Resolved:** committed in `a81c05c` and `c3a33ad`; the two name rows got their target and *approved* status in `acbdac2`; rustfmt and the strict names check pass (section 16). | Fixed (M4 guide) |
| `packaging/smoke-app.jsonl` and `docs/media/scenes/demo.jsonl` waited for the old "Skip tips" label. Fixed in `3246ad0`. | Fixed (D1, D2) |
| `docs/features.toml` and the README still said the Tempestarium Output preset was not built. Fixed in `bd8a318` and `80ac100`. | Fixed (D3, D1) |
| The three 8K UI scripts (`viewport_8k`, `viewport_edit_cancel`, `region_build`) did not run in the final check. **Resolved:** 6 of 6 runs pass in the closing check (section 16). | Fixed (Q3) |
| In the closing check, the `region_build` screenshot `cancelled light` shows two identical "Build cancelled" warning toasts, one on top of the other. | Build panel (A9) |
| An Xvfb process without a parent held `/tmp/terrane-bigeval.lock` for more than 40 minutes, so the big UI scripts waited. It is not mine and was not stopped. **Resolved:** the process is gone; the three 8K scripts ran under the lock in the closing check (section 16). Its file `/tmp/.X99-lock` stays; `xvfb-run -a` skips display 99. | Lead (process) |
| Another agent's clean-up deleted `.rlib` files that cargo still needed during my test build (link errors); a rerun fixed it. The clean-up rule ("deps not modified for 2 hours") is not safe while a build runs. | Lead (process) |

#### M4 packages

| Issue | Owner |
|---|---|
| Memory above the engine budget in every large build (1.5-2.2x); the planner's peak estimate is 0.64x-5.2x off. | B2, E4 (engine), N11, N12 |
| One `ns_per_px` per node covers `prepare` and the tile phase, so Global nodes are over-charged on large builds (alpine 1024, dunes 4096). A separate prepare cost is an additive contract change. | B2, node contract owner |
| `life.plant_cover` cost not applied (shared constant with Habitat Layers); 22 node types have no fixture and were not measured. | N17, N18, Q1b |
| Template cards on the Welcome sheet and the Templates tab show an icon, not the thumbnail PNG. | Sidebar owner (A6) |
| Layer Stack's inspector lists Coverage 1 ... 8 outputs for a stack of three layers. | N08, inspector |
| Route Grade's Assist route puts the result into a new, unwired Path node. | N04, app-core node actions |
| The Dune Field frame "Outputs" is shorter than its second Output card's note; port labels are about 9 px at the default zoom. | D3, graph panel |
| Look of some templates: Rock Outcrop reads as a mesa, the Canyon's far wall is in shadow, the Planet's land is mostly one green (the user signed off as is). | D3 (later) |
| The video's build notice says "Auto asked, but this build has no GPU support"; the final toast shows a temporary path. | D2 |
| 11 MB of example pictures in the repository; CI does not re-render them. | HL24 |
| USD text is about 80-100 bytes a triangle; `check_scene` does not refuse non-finite point scales or curve widths; no water surface prim. | HL25 |
| The default Terrane world (16.4 km) always gives the Tempestarium width warning (as the plan expects). | X1 (by design) |
| `colored` (MPL-2.0) comes in through `egui_kittest`, a normal dependency of the app; 20 crates publish no licence file. | A0 (app dependencies) |
| The seam gate of Q2 is a heuristic (correlated pairs); the bit-equal windows are the proof. | Q2 |
| Rule 5 (cancel within 100 ms) and rule 11 (speed) fail under load (this check: Noise octave fade, Mask Morphology, Import 16-bit PNG and WebP); they pass alone. | E1 (testkit) |

The known issues of the M3 report (section 10) that M4 did not touch stay open (weak sky light,
stretched texels on cliffs, the node look issues of HL3, HL7, HL8, HL17, HL20, HL21, HL22).
Fixed in M4 from that list: `viewport_presets_golden` (re-blessed), the `verify_app_e2e` flaky
drag (a wait before the drag), the Build tab output names and memory budget, the flat plate for a
colour node (colour drape), the GPU speed figure (one user run on real hardware).

## 14. What is next

1. The user looks at the screenshots of section 12 and the open points of section 13.
2. Done: the owners committed the review fixes of the tutorial (`a81c05c`) and of Generate
   heightmap (`c3a33ad`). The lead ran the full CI and the three 8K UI scripts once more
   (section 16). PRs #9 to #17 merged M4 into `main`.
3. Next: M5, the End phase, starts at the user's request (plan.json milestone M5).

## 15. Commands

```sh
cargo xtask ci --all                                          # every crate, quick tier
tools/ui-golden.sh                                            # e2e suite, tiers A and B, 3 passes
TERRANE_CLI=$PWD/target/release/terrane flock /tmp/terrane-bigeval.lock \
  tests/ui/_harness/run.sh --tier both                        # every UI script
tools/agent-env.sh <you> app -- cargo xtask package           # release build + tar.gz
packaging/test-clean.sh target-app/package/terrane-0.1.0-linux-x86_64.tar.gz
tools/agent-env.sh <you> headless -- cargo xtask explainer    # docs/explainer/terrane-explainer.html
python3 tools/scale/verify.py summary                         # Q2 results
cd docs/perf/final/scripts && python3 check_numbers.py        # Q1b numbers against raw runs
TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names
```

## 16. Closing check (2026-12-24)

The lead ran this check after the review fixes of the tutorial and of Generate heightmap were
committed. The working tree had no uncommitted code. The CI run and the 8K scripts ran at the same time (load 1 to 6.6); no other work ran.

**`cargo xtask ci --all`** (quick tier, debug profile), HEAD `acbdac2` (that is `c3a33ad` plus
one fix commit): **exit 0, all 16 steps ok**, 9408 s.

| Step | Test binaries | Passed | Failed | Ignored |
|---|---:|---:|---:|---:|
| tests, headless crates (38 crates) | 179 | 2988 | 0 | 41 |
| tests, app crates (`terrane-app`, `terrane-view`) | 8 | 175 | 0 | 0 |
| tests, GPU crates on lavapipe | 22 | 348 | 0 | 5 |
| trial GPU kernels (rule 12) | 1 | 2 | 0 | 0 |
| CLI binary tests (`tests/cli.rs`) | 1 | 10 | 0 | 0 |
| **Total** | **211** | **3523** | **0** | **46** |

- fmt, the deny-list, the clippy config copies, one wgpu, no wgpu in the headless crates and
  every clippy step: ok. Examples smoke: 96 nodes rendered at 128 px, 0 failed.
- `cargo xtask names --strict`: ok. No timing-bound failure in this run.
- One fault was found and fixed (`acbdac2`): the names test
  `proposed_option_rows_have_a_target` failed on two *proposed* rows with no target
  ("Tutorial review fixes", "Generate heightmap, review fixes"). The fix gives both rows the
  target App and the status *approved* (recorded approval, `m4/names-approval.md`).
- Two earlier runs did not finish: the first stopped because the disk was full (no code
  failure; old `incremental` folders were deleted), the second stopped at the 2-hour limit of
  the tool after it found the names fault.

**The three 8K UI scripts**, under `/tmp/terrane-bigeval.lock`, debug build of `c3a33ad`:

| Script | Tier | Result | Wall time | Peak memory of the app |
|---|---|---|---:|---:|
| `viewport_8k` | A | pass | 43 s | 2.58 GB |
| `viewport_8k` | B | pass | 63 s | 2.61 GB |
| `viewport_edit_cancel` | A | pass | 20 s | 1.42 GB |
| `viewport_edit_cancel` | B | pass | 27 s | 1.52 GB |
| `region_build` | A | pass | 16 s | 0.89 GB |
| `region_build` | B | pass | 30 s | 0.86 GB |

The used memory of the whole machine stayed at 4.48 GB or less (of 15 GB). The logs have no
panic and no error. The screenshots are correct: the 8K preview fills in 16 tiles and ends at
8192 px with the status Ready; an edit cancels the 8K preview and shows the new seed at 1024 px;
the region build completes, cancels at 16 of 64 tiles and resumes. One small issue: two identical
"Build cancelled" toasts (section 13).

