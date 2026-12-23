# Terrane M3 report: build, render, polish

> **M3 BUILT AND MERGED (PR #7, merge 9c0c74f, 2026-12-23).** Final check on branch `claude/m3-build` (2026-12-23).
> `cargo xtask ci --all` (quick tier, every crate): **3212 passed, 4 failed, 44 ignored (11820 s). The 4 failures pass when run again: 3 are timing bounds under machine load, 1 was a test race, fixed in `da7fa19` (section 4).**
> Conformance of the changed packs in the full tier (release): **7 of 7 packs (basic, compose, datamaps, erosion, render, rock, water), 34 of 34 conformance tests pass rules 1-11 (8269 s).**
> Rule 12 in the full tier on lavapipe: **4 of 4 rule-12 tests pass (noise 3, horizon scan 1); 16 of 16 kernel parity tests pass (207 s).**
> UI scripts, tiers A and B: **62 of 64 runs pass after one rerun (32 scripts x 2 tiers). `viewport_presets_golden` fails in both tiers (known since M2.5); `verify_app_e2e` failed once in tier A under load and passed when run again.**
> **Names:** the user approved the 7 proposed M3 name rows on 2026-12-23; the strict names check passes. **Next:** merge by PR.

Date: 2026-12-23. Branch `claude/m3-build` (starts from `main` after the M2.5 merge, `5d39d8a`;
71 commits on top of it with this report, 352 files changed). Machine: 4 cores, 15 GB RAM, no GPU. Software
Vulkan: lavapipe for compute, llvmpipe for the window (Mesa 25.2.8). Xvfb for every window.
Rust 1.97.0.

M3 is the milestone "Build, render, polish". It contains 32 packages: the build pipeline (B2, B3,
B4, A9), light and rendering (L2, N20), the GPU work (GP5, GP6), the shell polish (A11) and the
ideas HL1-HL22 and HL28 of the clean-room review
[`docs/research/hesiod-review.md`](../research/hesiod-review.md) (plan section 11, "Change of
2026-12-20"). The app and the CLI now register **96 nodes in 20 packs** (84 in 19 packs after
M2.5; the new pack is `render`). Nothing of M4 or M5 is in M3.

An HTML version of this report: [`m3-report.html`](m3-report.html).

## 1. Result in one paragraph

All 32 packages are built and committed. Two verifier rounds and two gap rounds followed (handoff
notes `M3-verify-build.md`, `M3-gaps-r1-*.md`, `M3-gaps-r2-*.md`). The quick-tier CI of every
crate gives 3212 passed, 4 failed and 44 ignored tests. Three failures are timing bounds (cancel latency, speed) that missed under a machine load of 5-9; they pass when their test binaries run again on a quiet machine. One was a race in an inspector test; I fixed the test. The changed packs pass rules 1-11 in the full tier (34 of 34 conformance tests in 7 packs). The
GPU kernels of noise and horizon scan pass rule 12 in the full tier on lavapipe. Of the 32 UI scripts, 31 pass in both tiers (one after a rerun of a load failure); `viewport_presets_golden` still fails on its old goldens, as in M2.5.
A project can now be built to files from the CLI and from the Build tab of the app: plan,
estimate, tiled evaluation in blocks, journal and resume, and export to PNG, TIFF, EXR, RAW,
WebP, tile sets, splat maps, normal maps, OBJ, PLY and GLB meshes. The render pack bakes light
and renders camera views. Builds of 1024 and 4096 px of the canyon chain and a 16384 px
noise-and-landform build finish on this machine (section 3). The user approved the new
names on 2026-12-23 (section 7). The lead accepts the open items of section 10 and merges.

## 2. What M3 contains, per package

Clean room: no Hesiod or HighMap code, docs text or distinctive label was read or copied. Each
method comes from the papers named below or is Terrane's own design. Code comments cite the
papers. Where the plan asked for a licence check (HL6, HL7), the check came first and is
recorded in `docs/research/`.

### Build pipeline

| Package | What it gives | Sources |
|---|---|---|
| B2 | `terrane_core::build`: build profiles (the seven approved profiles, Draft 1K ... Region x4), the plan (region, tiles, blocks of at most 4096 px, halo, context, refine levels, backend), the time / memory / disk estimate and the 8K-256K size table, the driver (blocks, tile cache, memory budget, cancel), the journal (resume skips verified tiles; a resume on another GPU adapter needs `--accept-driver-change`), the export of every Output node. | Plan 2.4, 2.5, 2.9, 2.10. No paper. |
| B3 | `io::tiles_out`: tile sets (naming presets and templates, shared edges, rows north or south first), PNG 8/16, RGBA PNG, WebP, OpenEXR, TIFF and BigTIFF, RAW r16/r32; the export runs on the build's pool and IO threads. | TIFF 6.0 (Adobe 1992), BigTIFF format note. |
| B4 | CLI `terrane build`, `plan`, `bench`, `convert`, `cache`: profiles, overrides, `--resume`, `--progress json`, `--low-priority`, GPU flags. | Plan 5. |
| A9 | Build tab in the inspector and a build child process: profile editor, area map (whole terrain or a drawn region), resolution and tiling read-out, live plan, progress, tile grid, cancel and resume, memory of the app and the child against one budget. | Plan 5 "Build tab", 2.9. |
| HL1 | Output layouts **Splat RGBA** (Unity, Unreal, Godot file sets; weights add up to exactly 255 / 65535 / 1) and **Normal map** (OpenGL or DirectX, 8 or 16-bit, linear). | Unity and Unreal manuals (file layout only); largest-remainder apportionment; central differences. |
| HL10 | Output layout **Adaptive mesh** written as **GLB mesh** (or OBJ): greedy insertion with a Max Error and a Max Triangles budget, colour texture, no cracks between mesh tiles. | Garland and Heckbert 1995 (CMU-CS-95-181); Guibas and Stolfi 1985; glTF 2.0 specification. |
| HL15 | Seed variants in one build: `terrane build --variants N [--vary ...]` and the Variants field of the Build tab; folders `variant-01` ... with the saved project of each variant. | Own design. |
| HL16 | `terrane spec from / validate / make`: a compact text form of a graph for scripts ([`graph-spec.md`](graph-spec.md)). | Own design. |

### Light and rendering

| Package | What it gives | Sources |
|---|---|---|
| L2 | `terrane-light`: texture-space light bake (direct sun with soft shadow, sky through ambient occlusion and bent normals, one or two bounces), CPU ray-marching camera render (perspective and orthographic, 1/4/16 samples, aerial haze, fog with light shafts, water), passes and tone mapping. | Landis 2002; Jimenez et al. 2016; Mayaux 2018; ACES fit 2015; L1's sky model. |
| N20 | Pack `render`: nodes **Light Bake** (`render.light_bake`) and **Camera View** (`render.camera_view`, action Render). CLI `terrane render` and `terrane palette extract`. User docs `docs/nodes/render.md`. | As L2; Oklab k-means for the palette. |
| GP5 | GPU kernel of the horizon scan (Occlusion), the first far-field kernel. Bit-equal or within 1.2e-7 of the CPU on lavapipe. | L1's horizon method. |
| GP6 | `terrane gpu info / selftest / bench`, the user's GPU benchmark (`tools/gpu-bench/`, `docs/perf/gpu/README.md`). | Plan 2.10. |

### New nodes and options (HL ideas)

| Idea | Package | Nodes and options (pack) | Papers and licence checks |
|---|---|---|---|
| L3 | HL3 | New node **Coastline Shaper** `water.coastline_shaper`: Shore profile, Smooth shore; outputs height, shoreline, beach. | Dean 1977 (equilibrium profile); Bruun 1954. |
| L4 | HL4 | Hydraulic Erosion: new input Uplift (mountain growth in the stream-power solve). Off without the input. | Braun and Willett 2013; Cordonnier et al. 2016; Schott et al. 2023. |
| L5 | HL5 | Hydraulic Erosion: random receivers per iteration (option, off by default). | Schott, Paris, Fournier, Guerin and Galin 2023; Freeman 1991; Quinn et al. 1991. |
| L6 | HL6 | `ops::flow::stochastic`; Flow accumulation = Stochastic in Water Bodies and Drainage Metrics (default Routed). | McDonald and Cordonnier 2026 (ACM TOG 45(4)). **Licence check:** `erosiv/geotransport` is MIT; only its LICENSE file was read, no source. `docs/research/hl6-licence.md`. |
| L7 | HL7 | New node **Branching Gullies** `rock.branching_gullies` (procedural erosion filter). | Tricard et al. 2019 (phasor noise). **Licence check:** the reference shader's licence is not clear (part CC BY-NC-SA 3.0 by second-hand sources; the page was not reachable). No shader code was read; the node uses the paper only. `docs/research/hl7-licence.md`. |
| L8 | HL8 | Noise: new kind **Dendritic**. | Gaillard, Benes, Guerin, Galin, Rohmer and Cani 2019 ("Dendry", I3D). |
| L9 | HL9 | New node **Point Stamp** `compose.point_stamp` (craters, cones, shapes from points or a path). | Bridson 2007; Pike 1977; McGetchin, Settle and Head 1973. |
| L11 | HL11 | Per-node time on the cards, in the Node tab and in the Outline (sort by time). | Own design. |
| L12 | HL12 | Histogram behind range sliders in the inspector. | Own design. |
| L13 | HL13 | Replace node, Copy parameters, Paste parameters, node notes. | Own design. |
| L14 | HL14 | New nodes **Switch**, **Wire Point**, **Send**, **Receive** (basic); hidden links count in the cycle check. | Own design. |
| L17 | HL17 | `ops::talus_fill`: talus-limited fill by fast marching. | Sethian 1996 (PNAS 93(4)). |
| L18 | HL18 | Output adjust group (pointwise: levels, invert, clamp ...) on the first height output; additive contract change through the change log. | Own design. |
| L19 | HL19 | Previews on node cards: Grey, Color ramp, Hillshade, Histogram, Slope and elevation. | Strahler 1952; Horn 1981; Imhof 1982. |
| L2 | HL2 | Per-node presets: save, apply, delete; built-in Noise presets. | Own design. |
| L20 | HL20 | New node **Seamless Tile** `compose.seamless_tile`: Cross-fade, Best cut. | Efros and Freeman 2001 (image quilting cut). |
| L21 | HL21 | New nodes **Gradient Blend** `compose.gradient_blend` and **Cliff Boost** `compose.cliff_boost`; Poisson right-hand side in `ops::laplace`. | Perez, Gangnet and Blake 2003; Brandt 1977; Briggs, Henson and McCormick 2000. |
| L22 | HL22 | Noise: new kinds **Gabor**, **Phasor**, **Wavelet**. | Lagae, Lefebvre, Drettakis and Dutre 2009; Tricard et al. 2019; Cook and DeRose 2005. No shader code was followed (no THIRD-PARTY notice). |
| L28 | HL28 | Drag-to-create registry sweep test: every node type can be made by a drag from a port. | - |

### Shell polish

| Package | What it gives |
|---|---|
| A11 | Settings window (Appearance, Performance with GPU adapter, self-test and benchmark, Shortcuts), Help > Node reference and About, the Issues popover, the HIG checklist pass (section 6), accessibility label audit. The Render sheet (Terrain > Render...) came in gap round 2. |

The handoff notes in `docs/dev/handoff/` (`B2.md` ... `HL28.md`) give the details. The node
pages in `docs/nodes/` describe every new node and option.

### Changed results: `impl_version` raises and goldens

**No `impl_version` was raised in M3.** Every changed node keeps its old results with the
default settings, and every new option is off by default: Hydraulic Erosion without the Uplift
input and with random receivers off (HL4, HL5), Water Bodies and Drainage Metrics with Routed
accumulation (HL6), Noise with the old kinds (HL8, HL22), Output with Layout Single file (HL1,
HL10). The tests check this bit for bit.

**No golden was re-blessed with a changed image.** New goldens were added (13 files: Branching
Gullies, uplift, card previews, Settings window, light and dark themes). One fixture project was
re-written: `tests/fixtures/m2/N01.terrane` gained the five new default Output parameters of HL1
and HL10 (commit `582d596`); every golden of that test stayed bit-equal under `TERRANE_BLESS=1`.

### Measured speeds of the new nodes

Release CLI, 4 threads, 1024 x 1024 px, `terrane eval` of the gallery fixtures, wall time with
upstream nodes, measured in this check while the CI run used the other cores (so the times are
high). Handoff figures are one thread unless stated.

| Node or option | This check (1024 px, wall, upstream included) | Handoff figure |
|---|---:|---|
| Noise Gabor / Phasor / Wavelet | 0.27 / 0.17 / 0.14 s | 495 / 482 / 74 ns/px (release, 1 thread) |
| Noise Dendritic | 0.38 s | - |
| Coastline Shaper | 4.5 s | 224 ns/px Shore profile, 149 ns/px Smooth shore |
| Hydraulic Erosion with Uplift / random receivers | 16.9 / 16.6 s (plain 19.5 s) | random receivers about +75 % solve time |
| Drainage Metrics, Stochastic | 39.4 s (Routed 40.6 s, with the erosion upstream) | 2.8 s at 1024 (4 threads, loaded) |
| Branching Gullies | 1.2 s | 1700-2000 ns/px (1 thread) |
| Point Stamp | 0.13 s | at most about 50 ns/px for the stamps |
| Seamless Tile (Cross-fade) | 1.5 s | 51 ns/px tile phase; `prepare` 30 ms at S 1024 |
| Gradient Blend / Cliff Boost | 17.4 / 0.7 s | Cliff Boost 352 ns/px with the S 1024 solve |
| Light Bake (all outputs) | 21 s | - |
| Camera View render (2048 px inputs, 960 x 540) | 75-87 s (bake 43-52 s, inputs 29-31 s, ray march 1.0-9.9 s) | bake 10-12 s, ray march 0.8-2.9 s at 1024 px inputs |
| Occlusion on the GPU (lavapipe) | - | about 2100 (Preview) and 7500 (Final) ns/px; CPU 1100 / 4500 |

Nodes above the 100 ns/px guideline have a documented cost in their node page.

## 3. The build pipeline

A build goes through five steps:

1. **Plan** (`build::plan`): the region, the tiles (2048 px by default), blocks of at most
   4096 px, the halo of every node, the context resolution, the refine levels and the backend.
2. **Estimate** (`build::estimate`): seconds (declared ns/px x pixels x padding / threads, plus
   disk), peak memory (tile cache, prepare, worker), scratch disk and output bytes, and a disk
   preflight (free disk must be at least 1.1 x what the build needs, or the build is refused).
3. **Driver** (`build::driver`): evaluates block after block inside the memory budget, writes
   every tile to the scratch store and to the journal, checks cancel, and resumes from the
   journal.
4. **Tiles** (`io::tiles_out`, the B1 store): the layers of every Output node in tiles.
5. **Export** (`build::export`, `export_splat`, `io::glb`): single files, tile sets, splat maps,
   normal maps and meshes, and `manifest.json` with a blake3 hash of every file.

### Measured builds (this check)

Release CLI (`target/release/terrane build`), CPU, 4 threads. Peak RSS is the largest resident
set of the process (`getrusage`); scratch is the build's own `peak_scratch_bytes`. The 1024 and
4096 builds ran while the CI run used the other cores (load 5-9), so their times are high.

| Build | Time: measured (estimate) | Peak RSS: measured (plan peak, budget) | Scratch: measured (estimate) | Output: measured (estimate) |
|---|---|---|---|---|
| Canyon chain with 5 Outputs (PNG16 height, colour PNG, Splat RGBA, Normal map, GLB mesh), 1024 px, direct | 13.1 s (1.2 s) | 0.83 GB (7.1 GiB, 7.9 GiB) | 24 MiB (57 MiB) | 7.7 MB (47.5 MiB) |
| Same project, 4096 px, tiles 2048, context 2048, `--mem-budget 4G` (32 tiles) | 639 s (45.7 s) | **8.71 GB** (3.0 GiB, 4 GiB) | 325 MiB (905 MiB) | 60 MB (302.5 MiB) |
| Noise and Landform, 16384 px, PNG16 + r16 + PNG16 tile set 1025 shared edge, `--mem-budget 2G` (192 tiles) | 66 s (27.8 s) | **3.74 GB** (1.3 GiB, 2 GiB) | 1.04 GiB (3.0 GiB) | 666 MB (1.5 GiB) |

Checks of these builds: every build ended `complete`, with 0 GPU fallbacks. The splat weights add
up to 255 in every pixel (checked on the 1024 build). 16 sampled tiles of the 16K tile set are
equal to the windows of the single 16K PNG. The disk preflight needed 114.5 MiB (1024),
1.3 GiB (4096) and 5.0 GiB (16K); the measured scratch plus output was below each.

Estimate against measured: the **time** is 2.4x (16K) to 14x (4096) too low, the **memory** is
too low by 2.8x on both large builds (the budget is not kept), and the **disk** is safe (the
measured scratch and output are 30-60 % of the estimate).

### Earlier measurements (M3 verify build, same machine)

From [`handoff/M3-verify-build.md`](handoff/M3-verify-build.md) and
[`handoff/B2.md`](handoff/B2.md):

| Build | Time (estimate) | Peak RSS (budget) | Scratch (estimate) |
|---|---|---|---|
| Canyon chain 1024, 17 layers | 22 s (1.3 s) | - | - |
| Canyon chain 4096, tiles 2048 | 397 s (16 s) | 7.4 GB (5 GiB) | - |
| Noise and Landform 16384, tile set 1025 with shared edges | 114 s (47 s) | 3.7 GB (2 GiB) | 1.07 GiB (3.0 GiB) |
| Alpine chain 1024 direct | 27.5 s (13.3 s) | 3.2 GB (6 GiB) | 16 MiB (24 MiB) |
| Alpine chain 2048, tiles 1024 | 164 s (115 s) | 10.1 GB (6 GiB) | 62 MiB (96 MiB) |
| Alpine chain 4096 | killed by the OOM killer, or stopped after 23 min in Thermal Erosion `prepare` | 8-9.5 GB | - |

What the numbers say:

- **The time estimate is too low**, by 2x to 25x. The declared `ns_per_px` of the chain nodes is
  far below the measured cost (Rock Layers about 4200 against 150, Step Terraces 1070 against
  80, Landform 1190 against 240), many chain nodes run on about one core, and every Halo
  consumer evaluates its Pull upstream again on the padded region.
- **Peak memory goes above the budget** for real chains, because node-internal memory in
  `prepare` (erosion, water) and the store's RAM cache are not charged to the budget.
- **The disk estimate is safe**: the measured scratch is always below the estimate.
- **Correctness**: tiled builds equal direct builds (bit-equal heights; 256 tiles of a 16K
  tile set equal the single PNG), uninterrupted builds are deterministic, and a resumed
  noise-and-landform build is bit-equal. See section 10 for the resume difference on the canyon
  chain.

## 4. Test results

### `cargo xtask ci --all` (quick tier, debug profile)

| Step | Result | Time |
|---|---|---:|
| fmt, names (deny-list), clippy config copies, one wgpu, no wgpu in the headless crates | ok | 9 s |
| clippy `-D warnings`: headless, app, GPU, trial GPU kernels, CLI with trial nodes | ok | 689 s |
| tests, headless crates (170 test binaries) | 2729 passed, **4 failed** (see below), 39 ignored | 9759 s |
| tests, app crates (`terrane-app`, `terrane-view`; 8 binaries) | 163 passed | 106 s |
| tests, GPU crates on lavapipe (21 binaries) | 308 passed, 5 ignored | 951 s |
| trial GPU kernels (rule 12 on lavapipe) | 2 passed | 264 s |
| CLI binary tests | 10 passed | 43 s |
| **Total** | **3212 passed, 4 failed, 44 ignored** | **11820 s** |

That is 666 more tests than the M2.5 exit check (2546). The 44 ignored tests are long tests
that are run by hand (speed tables, calibration tables, single-node conformance runs).

The machine load during the run was 5-9 on 4 cores: the CI run, my 4096 and 16K builds, the
release app build, the UI scripts and the full-tier conformance ran at the same time. What
failed, and what I did:

| Test | Failure | What I did |
|---|---|---|
| `terrane-pack-basic` `noise::tests::octave_fade_passes_conformance` | rule 11 (speed guideline): 463 ns/px against 250 under load | Passed alone, and the whole `--lib` binary passed on a quiet machine (130 passed, 0 failed). It failed once more in a `--lib` run at load 7.5. Known since M2.5. No code change. |
| `terrane-pack-basic` `mask_regions::tests::conformance_of_this_node` | rule 5 (cancel): 227 ms after the cancel, bound 100 ms | Passed alone and in the quiet `--lib` run. No code change. |
| `terrane-pack-import` `tests::conformance_with_a_webp` | rule 5 (cancel): 170 ms, bound 100 ms | Passed alone and in the quiet `--lib` run (37 passed). No code change. |
| `terrane-panel-inspector` `real_packs::add_row_in_the_habitat_table_starts_from_the_column_defaults` | "species is a list: None": the Add row click did nothing | A race: the test clicked after 4 frames, and rows that appear when the preview has run (the node time of HL11) can move the table down between the frame that placed the button and the click. **Fixed** in commit `da7fa19` ("M3 final: fix the habitat Add row test racing the node-time row"): the test waits for the app to be idle before the click. 2 of 2 tests pass, 8 of 8 runs of the test (also 8 at once), clippy and fmt clean. |

After the reruns and the fix, no failure is left that is not a timing bound under load.

### Conformance of the changed packs, full tier (release)

`TERRANE_TIER=full TERRANE_RULE6_FILES=require`, release build, `--test-threads=2`. Rules 1-11
of plan 2.3: determinism, thread-count independence, direct against tiled (exact halo), coarse
path, resolution coherence, cancel latency, no hidden state, finite output, volume, bypass and
params JSON, declared regions, speed guideline. The packs are the ones M3 changed.

| Pack | Tests run (filter) | Result | Time |
|---|---|---|---:|
| render (new) | `--lib conformance`: `check_pack_conformance` (Light Bake, Camera View) | 1 of 1 pass | 886 s |
| compose | `--lib conformance`: `check_pack_conformance` (7 nodes, with Point Stamp, Seamless Tile, Gradient Blend, Cliff Boost) | 1 of 1 pass | 291 s |
| compose | `--test nodes`: Point Stamp (craters with Max, input shape with Add, islands), Seamless Tile (Cross-fade, Best cut), Placement, Layer Stack, Detail Transfer | 11 of 11 pass | 608 s |
| rock | `--lib conformance`: `check_pack_conformance` (with Branching Gullies) | 1 of 1 pass | 118 s |
| water | `--lib conformance`: River Channel, Water Bodies, Coastline Shaper | 3 of 3 pass | 781 s |
| water | `--test nodes conformance`: Water Bodies flood options (4), Coastline Shaper Smooth shore | 5 of 5 pass | 773 s |
| datamaps | `--lib conformance`: `check_pack_conformance` (13 nodes, with Drainage Metrics and Occlusion) | 1 of 1 pass | 565 s |
| basic | `--lib conformance`: `check_pack_conformance` (with Switch, Wire Point, Send, Receive, Output), Noise new kinds (Gabor, Phasor, Wavelet, Dendritic), octave fade, Frequency Bands, Mask Morphology, Mask Regions | 6 of 6 pass | 620 s |
| erosion | `--lib conformance_hydraulic_erosion` | 1 of 1 pass | 1071 s |
| erosion | `--test nodes passes_rules`: Hydraulic Erosion with creep, bedrock Input, bedrock From elevation and slope, random receivers (HL5) | 4 of 4 pass | 2556 s |
| **Total** | | **34 of 34 pass** | **8269 s** |

The Uplift input of Hydraulic Erosion (HL4) is checked for bit-equality without the input, for
1 and 4 threads, and against its golden in the quick tier (`uplift_*` tests in the CI run).

### Rule 12 in the full tier (lavapipe)

`TERRANE_TIER=full cargo test -p terrane-gpu-kernels --test noise_parity --test horizon_parity -- --test-threads=1`
on lavapipe: **16 passed, 0 failed, 3 ignored** (by-hand speed and calibration tables), 207 s.

| Kernel | Rule-12 tests | Worst difference against the CPU | Tolerance |
|---|---|---|---|
| Noise (`basic.noise`, kernel version 2) | `rule_12`, `rule_12_with_the_octave_fade_at_three_pixel_sizes`, `rule_12_with_the_ported_kinds_runs_every_set_on_the_gpu`: pass | 3.05e-4 m on a scale of 4096 m (7.5e-8 of the scale), 0 outliers, 0 non-finite | 2e-5 of the scale |
| Horizon scan (`datamaps.occlusion`, GP5) | `rule_12` (4 random parameter sets, 256 px): pass; also `scan_matches_the_cpu`, `coarse_path_tiles_on_the_gpu`, `flat_plane_gives_ao_one`, `stale_kernel_is_refused`, `self_test_probe_runs_the_shader` | 0 (bit-equal) on every set, 0 outliers | 2/255 |

The other GPU kernels (blur, thermal) ran their parity tests in the quick tier of the CI run
(pass).

### UI scripts (`tests/ui/_harness/run.sh`, release build)

`TERRANE_CLI=target/release/terrane tests/ui/_harness/run.sh --release --tier both tests/ui/*.jsonl`
under the big-evaluation lock (one script builds 8192 px). Tier A: `terrane-app --offscreen`
(kittest with lavapipe). Tier B: the real window under `xvfb-run`.

| Result | Scripts |
|---|---|
| Pass in tiers A and B (30) | card_preview, color_library, error_missing_file, graph_edit_undo, hig_context_menus, inspector_params, keyboard_only, layers, node_presets, node_time, open_fixture, output_adjust, paint_mask, quick_add_drop, range_histogram, region_build, render_sheet, send_receive, settings_performance, spline_edit, stack_reorder, theme_light_dark, transform_gizmo, variants_build, viewport_8k, viewport_edit_cancel, viewport_navigate, viewport_terrain, viewport_topographic_golden, water_view |
| Pass in tier B; tier A failed once, then passed (1) | verify_app_e2e: a drag on the Blur radius slider left the value at 200 while the 16K build ran; passed in tier A when run again alone |
| Fail in tiers A and B (1) | viewport_presets_golden: 8189 of 549080 pixels (1.49 %) differ along the front edge of the terrain; old goldens with box side walls (known issue of the M2.5 report, owner Viewport) |

Total: **61 of 64 runs pass in the first run, 62 of 64 after the rerun.** The golden checks
of card_preview, theme_light_dark and viewport_topographic_golden pass in both tiers.

## 5. Screenshots

Taken with the real window under `xvfb-run` (screen 1920x1200, window 1600x1000), llvmpipe for
the window and lavapipe for compute, release build, by scripts
(`terrane-app --window-size 1600x1000 --script ... --exit-after-script`).

Fixtures: `tests/fixtures/m3/HL21.terrane` (Gradient Blend, Cliff Boost), `HL12.terrane`
(Remap, Band Select, Clamp), `tests/fixtures/m2/N01.terrane` (build) and `N20.terrane` (render).
My script for the first four pictures is in the scratchpad (`m3_final.jsonl`); the other pictures
come from the UI scripts of section 4. Copies: `docs/dev/m3/m3-final-*.png` (256 colours).

**The Build tab during a build** (`region_build.jsonl`, tier B). A Final 8K build of the whole
terrain runs in a child process: 16 of 64 tiles, 25 %, the tile grid, Cancel and Open folder.
The app previews with one evaluation thread meanwhile (status bar: "CPU · 1 thread").

![Build tab during a build](m3/m3-final-build-running.png)

**The node library with the new nodes.** Basic shows Receive, Send, Switch and Wire Point (HL14);
Compose shows Cliff Boost and Gradient Blend (HL21) and Point Stamp (HL9). The other new nodes are
in other groups of the same list: Coastline Shaper in Water (visible in the next picture),
Branching Gullies in Rock, and Camera View and Light Bake in the new Render group.

![Node library](m3/m3-final-library.png)

**Node cards with previews and times (dark).** Every card of the HL21 fixture shows a Hillshade
preview (HL19) and the time and run count of its last preview rung ("30 ms · 1×", "4 ms · 2×",
HL11). The inspector of Cliff Boost shows Last run 4.1 ms, the Presets button (HL2) and the
Adjust group (HL18).

![Cards with previews and times, dark](m3/m3-final-cards-dark.png)

**The same view in the light theme** (View > Theme).

![Cards with previews and times, light](m3/m3-final-cards-light.png)

**Inspector with histogram sliders** (`range_histogram.jsonl`, tier B). Remap draws the
histogram of its input behind Input Low and Input High (HL12).

![Histogram behind range sliders](m3/m3-final-histogram.png)

**Inspector with the Presets menu** (`node_presets.jsonl`, tier B). The built-in Noise presets
Rolling hills, Sharp ridges, Branching valleys; Save as preset..., Delete preset..., Show folder.

![Presets menu](m3/m3-final-presets.png)

**Settings in the light theme** (`theme_light_dark.jsonl`, tier B): Appearance page with Theme,
Accent, UI scale, Reduce motion, Increase contrast (A11).

![Settings, light theme](m3/m3-final-settings-light.png)

**The Render sheet** (`render_sheet.jsonl`, tier B): Terrain > Render... renders a Camera View
node to files (N20, gap round 2).

![Render sheet](m3/m3-final-render-sheet.png)

I looked at every picture. Text is readable, no control is cut, and the light theme reaches the
whole window. The script captions ("The first block is done ...") are part of the recordings.

## 6. HIG checklist

A11 checked every row of [`hig-checklist.md`](hig-checklist.md). Rows 4 (context menus for
outputs and the viewport selection) and 7 (New Window starts a second process) were completed in
gap round 1, batch 3.

| # | Item | Result |
|---|---|---|
| 1 | Title bar and unsaved mark | PASS |
| 2 | Minimum target 24 x 24 | PASS (0 undersized targets in the UI dumps) |
| 3 | One meaning per key | PASS |
| 4 | Context menus | PASS (completed in M3 gaps r1 b3) |
| 5 | Tooltips with shortcuts | PASS |
| 6 | File drop | PASS |
| 7 | One document per window | PASS (New Window re-run in M3 gaps r1 b3) |
| 8 | Toolbar labels and overflow | PASS |
| 9 | Destructive never default | PASS |
| 10 | Empty states with one primary button | PASS |
| 11 | Sheets only for blocking decisions | PASS |
| - | Light and dark, contrast, focus rings, labels, motion | PASS |

Result: **11 of 11 rows and the 5 extra checks pass.** Evidence for each row is in
[`handoff/A11.md`](handoff/A11.md).

## 7. Names (gate HG2)

All labels, type ids and option ids of the new nodes were approved names before M3 started
(HG2, 2026-12-21). The M3 packages added **7 rows with the status *proposed*** in
`docs/names.md`. **The user approved all 7 rows on 2026-12-23** (commit `8ced94e`); their status
is now *approved*. The table for the review was
[`m3/names-for-approval.md`](m3/names-for-approval.md).

| Row | Names | Package |
|---|---|---|
| Output formats (new) | GLB mesh (`glb`) | HL10 |
| Build profile settings | On GPU failure: Default, Recompute, Stop; Area: Whole terrain, Region | A9 |
| Build tab seed variants | Variants; folders variant-01, variant-02 ... | HL15 |
| Node menu items | Copy parameters, Paste parameters, Add note..., Edit note... | HL13 |
| Preset menu | Presets; Save as preset..., Delete preset..., Show folder; Built-in, Saved; Rolling hills, Sharp ridges, Branching valleys | HL2 |
| Node menu items | Card preview: Grey, Color ramp, Hillshade, Histogram, Slope and elevation | HL19 |
| Render node options | Orbit, 3D View; Perspective, Orthographic; 1, 4, 16; Beauty Only, All Passes; Off, One, Two; Direction, Time of Day; PNG and EXR, PNG 16-bit, EXR | N20 |

- `cargo xtask names` (deny-list) passes.
- The strict check `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` passes
  (11 of 11, run in this check after the approval).
- No new name is proposed by this check.
- The option ids (`glb`, `orbit`, `perspective` ...) are stored in project files. They cannot
  change after the merge.

## 8. Gallery

Made in this check with the release CLI from the fixtures `tests/fixtures/m3/HL*.terrane` and
`N20.terrane` (`terrane eval` at 1024 px, `terrane render`, `terrane build`). Heights use a muted
height ramp with the CLI hillshade. Masks are green over the hillshade. Wetness uses a
blue-yellow ramp over the terrain's hillshade. The PNGs are 512 px with 128 colours
(35 images, 4.7 MB). I looked at all of them: no seams, stripes, NaN holes or
flat garbage, except as noted under the images.

| | | | |
|---|---|---|---|
| ![](m3/gallery/noise_gabor.png) Noise: Gabor (stripes) | ![](m3/gallery/noise_gabor_isotropic.png) Noise: Gabor (isotropic) | ![](m3/gallery/noise_phasor.png) Noise: Phasor (dunes) | ![](m3/gallery/noise_phasor_maze.png) Noise: Phasor (maze) |
| ![](m3/gallery/noise_wavelet.png) Noise: Wavelet | ![](m3/gallery/noise_dendritic.png) Noise: Dendritic (valleys) | ![](m3/gallery/noise_dendritic_ridges.png) Noise: Dendritic (ridges) | ![](m3/gallery/coastline_shaper.png) Coastline Shaper: Shore profile |
| ![](m3/gallery/coastline_shaper_beach.png) Coastline Shaper: beach mask (Wide Beach) | ![](m3/gallery/erosion_plain.png) Hydraulic Erosion: before HL4/HL5 (defaults) | ![](m3/gallery/erosion_uplift.png) Hydraulic Erosion: Uplift input | ![](m3/gallery/erosion_random_receivers.png) Hydraulic Erosion: random receivers |
| ![](m3/gallery/flow_routed.png) Drainage Metrics: wetness, Routed | ![](m3/gallery/flow_stochastic.png) Drainage Metrics: wetness, Stochastic | ![](m3/gallery/branching_gullies.png) Branching Gullies (mountains) | ![](m3/gallery/branching_gullies_hills.png) Branching Gullies (hills) |
| ![](m3/gallery/point_stamp_craters.png) Point Stamp: crater field | ![](m3/gallery/point_stamp_islands.png) Point Stamp: island chain on a path | ![](m3/gallery/point_stamp_shapes.png) Point Stamp: input shapes | ![](m3/gallery/seamless_tile_before.png) Seamless Tile: input repeated 2 x 2 (seams) |
| ![](m3/gallery/seamless_tile.png) Seamless Tile: Cross-fade repeated 2 x 2 | ![](m3/gallery/plain_blend.png) Mask Blend (for comparison) | ![](m3/gallery/gradient_blend.png) Gradient Blend | ![](m3/gallery/cliff_boost.png) Cliff Boost |
| ![](m3/gallery/light_bake_combined.png) Light Bake: combined | ![](m3/gallery/light_bake_ao.png) Light Bake: ambient occlusion | ![](m3/gallery/light_bake_normal.png) Light Bake: normal | ![](m3/gallery/render_camera_view.png) Camera View: perspective render (N20) |
| ![](m3/gallery/render_fog_view.png) Camera View: fog with light shafts | ![](m3/gallery/render_top_view.png) Camera View: orthographic top view | ![](m3/gallery/render_top_ao.png) Camera View: AO pass | ![](m3/gallery/export_splat.png) Build export: Splat RGBA (R low, G high, B cliffs) |
| ![](m3/gallery/export_normal.png) Build export: Normal map (OpenGL) | ![](m3/gallery/export_glb_oblique.png) Build export: GLB mesh, oblique view | ![](m3/gallery/export_glb_wire.png) Build export: GLB mesh, triangles (crop) |  |

Notes on the gallery:

- Seamless Tile: the left picture repeats the input 2 x 2 and shows the seams; the right one
  repeats the Cross-fade result and shows none. Faint straight lines along the noise lattice are
  in both (they come from the Noise kind).
- Hydraulic Erosion with Uplift grows a ring-shaped range where the Ridge mask is. Random
  receivers change the channel pattern only a little (HL5 notes that the effect is modest).
- Drainage Metrics: Routed and Stochastic wetness look the same at this scale, as HL6 intends
  (the stochastic sum matches the routed one on average).
- Light Bake and the top view: the dark band is the canyon floor in the shadow of the south wall
  (sun at 28 degrees). The sky light is weak (section 10).
- GLB mesh: 173,230 triangles at 1024 px with Max Error 1 m; dense on the canyon walls and the
  gullies, sparse on the flat plateau (wire view).
- The camera renders are 960 x 540 and the oblique GLB view is 1600 x 1280, so they are not
  square.

## 9. What is frozen

- **Node contract** (`docs/node-contract.md`): frozen since M0. M3 made three additive changes
  through its change log: row 14 hidden links (HL14), row 15 the Output-adjust group (HL18),
  row 16 the node note (HL13). Every old result and cache key stays bit-equal.
- **GPU contract** (`docs/gpu-contract.md`): part A frozen since E1b; part B (kernel side) is
  now **frozen** with GP5, the first far-field kernel. `CostModel::gpu_ns` is recorded in it.
- **Thread rules** (`docs/dev/threads.md`): frozen. New loops use `ops::par` only.
- **Approved names**: the 7 M3 rows are approved (section 7); no row is proposed.

## 10. Open items and known issues

### Open items of the definition of done

| Item | Who | Packages |
|---|---|---|
| Accept that the real alpine chain does not build at 4096 and above on this machine (memory), and that B2's definition of done "peak RSS under the budget" and "tiled = direct at 4096 on three graphs" is met only for smaller or lighter chains. | Lead | B2, E4 |
| GPU items that need a real GPU: speed of the horizon kernel, a GPU build from the app, the stream-mask CPU/GPU comparison of B2, the calibration path of GP6. | Lead / user with a GPU | GP5, GP6, B2, A9 |
| Look at the new goldens (card previews, Settings, Branching Gullies, uplift). | Lead | HL19, A11, HL7, HL4 |

### Known issues and their owners

#### Found in this check

| Issue | Owner |
|---|---|
| `tests/ui/verify_app_e2e.jsonl` failed once in tier A (a drag on the Blur radius slider left the value at 200; the 16K build ran at the same time). It passed in tier B and when run again in tier A alone. Load-dependent; no code change. | A2 (harness), A5 |
| `tests/ui/viewport_presets_golden.jsonl` fails in tiers A and B (8189 of 549080 pixels, 1.49 %, along the front edge of the terrain): the old goldens with box side walls. Known since M2.5; still open. | Viewport (topographic follow-up) |
| Faint straight lines along the lattice of the gradient noise are visible in the hillshade of the Seamless Tile gallery input (both before and after the node). They come from the Noise kind, not from Seamless Tile. | N01 |

#### Build pipeline (B2, B3, B4, A9)

| Issue | Owner |
|---|---|
| Memory goes above the budget for real chains: 4096 canyon 8.7 GB with a 4 GiB budget (this check), 16K noise-and-landform 3.7 GB with 2 GiB. Node `prepare` memory and the store's RAM cache are not charged. The real alpine chain does not build at 4096 on this machine. | B2, E4 (engine), N11, N12 |
| The time estimate is 2x to 25x too low (declared `ns_per_px` far below measured; Halo consumers evaluate their Pull upstream again). | B2, node owners (declared costs) |
| A resumed canyon build is not bit-equal in the world-border tiles of layers below a Halo node (engine cache history); Step Terraces differs tiled against direct near the world border (up to 3.0 m). The alpine chain at 2048 differs from run to run in 3 of 16 tiles. | E4 (engine), N06 (surface), B2 |
| No GPU retry; no stream-mask CPU/GPU comparison; GPU builds not run (no GPU). | B2, GP |
| OpenEXR and WebP single files are encoded whole in memory (a 16K colour EXR needs about 12 GiB). | B3 |
| A build of one block shows no tile progress until the block ends. | B4, A9 |
| The build manifest does not carry B3's tile-set grid summary. | B2 |

#### Render and light (L2, N20, GP5, GP6)

| Issue | Owner |
|---|---|
| Sky light is weak (about 3 % of direct; 10-20 % is usual); shadows read dark blue. | L2 |
| Vertical cliffs show stretched texels (texture-space bake). Faint grain in the bounce and at the far end of fog shafts. | L2 |
| 8192 px renders were not run (estimate about 10 min and 6.7 GB for All Passes). | N20 |
| Only lavapipe was tested; no speed figure of a real GPU. | GP5, GP6 |

#### New nodes and app (HL)

| Issue | Owner |
|---|---|
| Coastline Shaper creases along the medial axis between two shores; narrow channels fill to the profile depth. | HL3 |
| Phasor noise and Branching Gullies show small hooks or dimples at phase singularities. | HL22, HL7 |
| Dendritic: level-0 links meet in a star at pits of the control function. | HL8 |
| Talus fill: tiles equal the whole only where fronts do not meet inside the reach (documented). | HL17 |
| Cliff Boost keeps the mean height, so high gains go below 0 m; large Simulation resolutions are slow (15-20 s at S 4096). | HL21 |
| Seamless Tile reads the upstream on up to 4 times its area. | HL20 |
| Switch, Wire Point, Send, Receive carry heights only (no "any" port kind). | HL14 |
| The adaptive mesh has no skirt or water mask; its texture is capped at 8192 px. | HL10 |
| Card previews make a card taller in place (overlap until Tidy); time badges are small at 50 % zoom. | HL19, HL11 |
| The quick-add pop-up can run over the status bar; category names show in lower case. | HL28 |
| The licence of HL7's reference shader stays unconfirmed (the code uses the paper only). | HL7 |
| Rule 5 (cancel within 100 ms) and rule 11 (speed guideline) fail under heavy machine load (Noise octave fade, Mask Regions); they pass alone. | E1 (testkit) |

The known issues of the M2.5 report that M3 did not touch stay open (see
[`m25-report.md`](m25-report.md), section 9).

## 11. What is next

1. The lead opens the PR `claude/m3-build` -> `main`, runs the full CI once more, and merges.
2. Then M4 starts (plan.json milestone M4).

## 12. Commands

```sh
cargo xtask ci --all                                              # every crate, quick tier
TERRANE_TIER=full tools/agent-env.sh <you> headless -- cargo test --release -p terrane-pack-compose --lib conformance
TERRANE_TIER=full tools/agent-env.sh <you> gpu -- cargo test -p terrane-gpu-kernels --test horizon_parity -- --test-threads=1
TERRANE_TIER=full tools/agent-env.sh <you> gpu -- cargo test -p terrane-gpu-kernels --test noise_parity rule_12 -- --test-threads=1
tests/ui/_harness/run.sh --release --tier both                    # every UI script
terrane build project.terrane --res 4096 --tile 2048 --mem-budget 4G --out out
TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names   # passes (11 of 11)
```
