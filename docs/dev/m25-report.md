# Terrane M2.5 report: refinements

> **M2.5 BUILT AND MERGED** (PR #5, merge 5dcad3b, 2026-12-21). Final check on branch `claude/terrane-refinements`.
> `cargo xtask ci --all` (quick tier, every crate): **2546 passed, 0 failed, 30 ignored** (7959 s; one load-dependent cancel-latency failure in the first run passed when its test binary ran again, section 3).
> Conformance of the changed packs in the full tier (release): **6 of 6 packs (basic, datamaps, erosion, water, path, landform), 30 of 30 conformance tests pass rules 1-11** (5489 s).
> Rule 12 of the noise kernel in the full tier on lavapipe: **3 of 3 tests pass** (26.6 s).
> **Open gate:** the user must approve the M2.5 names (HG2). The merge waits for it.

Date: 2026-12-21. Branch `claude/terrane-refinements` (starts from `main` after the M2 merge;
59 commits on top of it). Machine: 4 cores, 15 GB RAM, no GPU. Software Vulkan: lavapipe for
compute, llvmpipe for the window (Mesa 25.2.8). Xvfb for every window. Rust 1.97.0.

M2.5 is the refinements milestone. It builds the ideas of the clean-room review
[`docs/research/hesiod-review.md`](../research/hesiod-review.md) that the user approved on
2026-12-20: R2-R14 (packages HR2-HR14), A1 and A2 (HA1, HA2) and the name gate HG2. R1 (the
River Channel seam fix) was done at the M2 merge. The app and the CLI now register **84 nodes**
(74 + 10 new) in the same 19 packs. No package of M3-M5 (HL) and no build pipeline is in M2.5.

An HTML version of this report: [`m25-report.html`](m25-report.html).

## 1. Result in one paragraph

All 16 packages are built and committed. Ten new nodes and many new options are in the
registry. Every new or changed node passes the conformance harness. The quick-tier CI of every
crate passes: 2546 tests pass and 0 fail. In the first run one Noise conformance test missed the 100 ms cancel bound under heavy machine load (190 ms); its test binary then passed (97 of 97), and the test passed 3 times alone. The six changed packs pass rules 1-11 in the full tier
(30 of 30 conformance tests, 5489 s). The noise GPU kernel passes rule 12 in the full tier, also with the new
octave fade. The app starts under `xvfb-run` on lavapipe. It shows the new nodes in the
library, an eroded cirque chain in the isometric view, the water of Water Bodies on its height
view (HA1), and a frame-all graph at 50 % with readable titles and the status bar notice (HA2).
Two items need people: the user approves the 64 proposed names (HG2), and the lead looks at
the golden hillshades (section 8).

## 2. What M2.5 contains, per package

Clean room: no Hesiod or HighMap code, docs text or distinctive label was read or copied. Each
method comes from the papers named below or is Terrane's own design. Code comments cite the
papers.

| Review idea | Package | Nodes and options (pack) | Papers and sources |
|---|---|---|---|
| R2 Frequency Bands | HR2 | New node **Frequency Bands** `basic.frequency_bands` (basic): up to 8 bands of `base_scale x 2^k` m, weight 0-3 each, low-pass rest, optional mask. Outputs height, removed. | Burt and Adelson 1983 (Laplacian pyramid) |
| R3 Mask Morphology | HR3 | New nodes **Mask Morphology** `basic.mask_morphology` (Halo): Grow, Shrink, Open, Close, Top-hat (bright), Top-hat (dark); **Mask Regions** `basic.mask_regions` (Global): Remove small areas, Keep largest areas, Skeleton, Centre distance. | Serra 1982; Felzenszwalb and Huttenlocher (exact distance transform); Zhang and Suen 1984 (thinning) |
| R4 Hillslope creep | HR4 | Hydraulic Erosion: new parameters Creep (K) and Critical slope (Sc). Off by default. | Roering, Kirchner and Dietrich 1999; Roering et al. 2001 |
| R5 Coastal Fetch | HR5 | New node **Coastal Fetch** `datamaps.coastal_fetch`: 8-32 rays, wind direction, outputs fetch (m) and exposure. | US Army Corps of Engineers, Shore Protection Manual 1984 |
| R6 Landform classes and metrics | HR6 | New nodes **Landform Classes** (10 geomorphon classes), **Terrain Metrics** (Position index, Ruggedness index, Rugosity), **Drainage Metrics** (Wetness index, Valley width), **Map Clusters** (k-means). | Jasiewicz and Stepinski 2013; Weiss 2001; Riley et al. 1999; Jenness 2004; Beven and Kirkby 1979; Lloyd 1982 |
| R7 Octave fade | HR7 | Noise: new Bool parameter Octave fade (off by default). | Norton, Rockwood and Skolmoski 1982; Lagae et al. 2010; Musgrave in Ebert et al. 2003 |
| R8 Adaptive MFD | HR8 | `ops::flow`: `MfdExponent::Fixed` and `Adaptive`. New parameter Flow spread (Adaptive, Fixed) in Water Bodies, Pigment Transport, Drainage Metrics. | Qin, Zhu, Pei, Li, Zhou and Yang 2007; Freeman 1991; Quinn et al. 1991 |
| R9 Bedrock and outlets | HR9 | Hydraulic Erosion: input bedrock, input outlets, parameter Bedrock (None, Input, From elevation and slope). Defaults keep the old bits. | Own design |
| R10 Flood tools | HR10 | Water Bodies: parameter Flood (Fill basins, From point, Below level, Smooth over mask). New kernel `ops::laplace`. The Move tool moves the flood point. | Barnes, Lehman and Mulla 2014 (priority-flood); Briggs, Henson and McCormick, A Multigrid Tutorial (Laplace solve) |
| R11 Path Roughen | HR11 | New node **Path Roughen** `path.path_roughen` (Vector): Fractal, Meander. | Fournier, Fussell and Carpenter 1982 |
| R12 Noise kinds | HR12 | Noise: new kinds Damped ridged, Damped turbulence, Exponential; new cellular mode Exact edge. | de Carpentier and Bidarra 2009; Parberry 2015 (JCGT); Quilez, article on Voronoi edges (idea only) |
| R13 Feature Select | HR13 | New node **Feature Select** `datamaps.feature_select`: Valley, Blob, Facing slope, Seam, Soil and rock. Curvature: new parameter Scales (1-4). | Lindeberg 1998; Koenderink and van Doorn 1992 |
| R14 Landform kinds | HR14 | Landform: new kinds Cirque, Valley Head, Badlands, Plate Field, Basalt Columns. | Evans and Cox 1974; own hex lattice |
| A1 Water with height | HA1 | View > Water: the height view of Water Bodies or River Channel shows its water. One request, one evaluation per rung, two outputs. The View tab says "Water from <node>". | App fix |
| A2 Frame all | HA2 | Frame all never zooms below 50 % (title zoom). A larger graph centres on the viewed node; the status bar says "The graph is larger than the view · Ctrl - zooms out". | App fix |
| N1 / names | HG2 | 64 proposed names in `docs/names.md`; strict check `TERRANE_NAMES_STRICT=1`. | - |

The handoff notes in `docs/dev/handoff/` (`HR2.md` ... `HA2.md`, `HG2.md`) give the details.
The node pages `docs/nodes/basic.md`, `datamaps.md`, `erosion.md`, `water.md`, `path.md`,
`landform.md` and `weather.md` describe every new node and option.

Also on the branch (not M2.5 packages, asked for by the user during the check):

- **Class colours** (`d60f61b`): the `class` output of Landform Classes and Map Clusters showed as
  grey relief. Each class now has one fixed colour (`Display::Categories` in
  `terrane-pack-datamaps/src/display.rs`), in the viewport and in the inspector thumbnails. The
  thumbnails of every data map now use the default display instead of grey. Fixed; a legend is
  not there yet.
- **Topographic display mode** (`a19dbd0`, review fixes `fc57f5a`): View > Display mode >
  Topographic gives soft height tints, brown contours with every fifth line darker, a light
  hillshade and pale blue below sea level. Flat 2D gets it with the "Map look" checkbox. The
  colours are shared with the Map Sheet in `terrane-color/src/topographic.rs`; Map Sheet output is
  unchanged. Every older renderer golden still matches. See `docs/dev/handoff/topographic.md`.

### Changed results: `impl_version` raises and goldens

| Node | `impl_version` | Why | Goldens |
|---|---|---|---|
| Water Bodies | 1 -> 2 | HR8: the default Flow spread is Adaptive; it changes the `flow` output. | Unchanged (they hold no `flow`). New goldens for the flood options and the default hillshade. |
| Pigment Transport | 1 -> 2 | HR8: Adaptive spread changes both outputs. | The weather pack has no image goldens. Fixed = old result, tested bit for bit. |
| Curvature | 1 -> 2 | M2.5 terrain verifier: above 16 px of smoothing sigma the stencil is sigma/8 (the f32 rounding gave salt-and-pepper noise at fine pixels). | Unchanged: the result is bit-identical below 16 px; the goldens are below. |
| Drainage Metrics (new) | 2 | HR8 added Flow spread after HR6. | `drainage_metrics/wetness.*` re-blessed. Fixed was checked bit-equal against the old golden first. |
| Feature Select (new) | 2 | Same stencil fix as Curvature, before the merge. | Blessed with the fixed code. |

Every other changed node keeps its `impl_version`, because its defaults give the old bits:
Noise (octave fade off, new kinds are new options), Hydraulic Erosion (creep 0, Bedrock None, no
outlets), Landform (13 old goldens byte-for-byte unchanged).

### Measured speeds

One thread unless stated. Test build = packs at opt-level 3 with debug assertions.

| Node or option | Speed | Source |
|---|---|---|
| Frequency Bands, 6 bands | 92-100 ns/px (test build) | HR2 |
| Mask Morphology | 40-128 ns/px by operation (test build) | HR3 |
| Mask Regions `prepare` at S 1024 | 45-50 ms (areas), 370 ms (skeleton), 310 ms (centre distance) | HR3 |
| Noise, new kinds (8 octaves, release) | Damped ridged 50-90, Damped turbulence 73-215, Exponential 48, Exact edge 94 ns/px | HR12 |
| Noise, Octave fade on (16 octaves, 256 m px) | 193 -> 41 ns/px | HR7 |
| Coastal Fetch, 16 directions | 4894 ns/px (1 thread), 1542 ns/px (4 threads); CLI 1024 px about 4 s | HR5 |
| Landform Classes / Terrain Metrics | 1224 ns/px / 59-116 ns/px (test build) | HR6 |
| Drainage Metrics, Map Clusters (4 threads) | 1.2 s / 1.0 s at S 1024 | HR6 |
| Feature Select | 19-110 ns/px by mode (test build) | HR13 |
| Hydraulic Erosion, creep 0.003 (CLI fixture) | about 22 s (16 s without creep) | HR4 |
| Hydraulic Erosion, bedrock modes (CLI 1024) | 12.6-18.0 s (plain 16.0 s) | HR9 |
| Water Bodies flood options (CLI 1024, 4 cores) | 0.33-0.51 s | HR10 |
| Path Roughen, Fractal defaults | 2,241 points in 1.4 ms | HR11 |
| Landform new kinds (1 / 4 threads) | 206-631 / 80-174 ns/px | HR14 |
| MFD accumulate 1024 px, Adaptive vs Fixed (4 threads) | 119 ms vs 118 ms | HR8 |

Nodes above the 100 ns/px guideline have a documented cost in their node page (Halo and Global
nodes have no speed gate; rule 11).

## 3. Test results

### `cargo xtask ci --all` (quick tier, debug profile)

| Step | Result | Time |
|---|---|---:|
| fmt, names (deny-list), clippy config copies, one wgpu, no wgpu in the headless crates | ok | 7 s |
| clippy `-D warnings`: headless, app, GPU, trial GPU kernels, CLI with trial nodes | ok | 394 s |
| tests, headless crates (153 test binaries) | 2154 passed, 1 failed (see below), 26 ignored | 6532 s |
| tests, app crates (`terrane-app`, `terrane-view`; 8 binaries) | 161 passed | 565 s |
| tests, GPU crates on lavapipe (`--test-threads=1`, 17 binaries) | 218 passed, 4 ignored | 346 s |
| trial GPU kernels (rule 12 on lavapipe) | 2 passed | 72 s |
| CLI binary tests | 10 passed | 42 s |
| **Total, after the rerun** | **2546 passed, 0 failed, 30 ignored** | **7959 s** |

That is 274 more tests than the M2 exit check (2272). The 30 ignored tests are long tests that
are run by hand (speed tables, conformance runs of single nodes, the contract probe).

What failed in the first run, and what I did:

- `test Headless`: `terrane-pack-basic` `noise::tests::octave_fade_passes_conformance` (Billow
  with the octave fade) failed rule 5: "returned 190 ms after the cancel (bound 100 ms)". The
  machine load was about 11 on 4 cores then (the CI run, my release conformance run and another
  agent's build). The node checks the cancel flag before every row; one row costs less than
  1 ms. The latency comes from waiting for the thread pool under load, not from the node. The
  test passed 3 times alone, and the whole `terrane-pack-basic --lib` binary passed again
  (97 passed, 0 failed, 130 s). It passed in the full tier too (section 3, next table). No code
  change. It is listed as a known issue.
- The first start of the CI run stopped at once: the disk was full (0 bytes free). I deleted
  the incremental caches and the stale duplicate build files (older than 2 hours) in `target*/`
  and old scratch files, as the agent rules allow (27 GB free after it). Then the whole CI run
  ran again from the start; the numbers above are from that run.

### Conformance of the changed packs, full tier (release)

`TERRANE_TIER=full TERRANE_RULE6_FILES=require`, release build, `--test-threads=2`. Rules 1-11
of plan 2.3: determinism, thread-count independence, direct against tiled (exact halo), cancel
latency, speed bound or documented cost, no file writes outside the context, mass where the
plan states it.

| Pack | Tests run (filter) | Result | Time |
|---|---|---|---:|
| basic | `--lib conformance`: `check_pack` (all 14 nodes), Frequency Bands, Mask Morphology, Mask Regions alone, Noise new kinds, Noise with the octave fade | 6 of 6 pass | 443 s |
| path | `--lib conformance`: `check_pack` (9 nodes), Path Roughen alone | 2 of 2 pass | 199 s |
| landform | `check_pack`; `tests/kinds.rs` every kind (18) with and without conform | 2 of 2 pass | 467 s |
| datamaps | `check_pack` (13 nodes); HR6 nodes and HR13 nodes alone; Coastal Fetch far-field conformance | 4 of 4 pass | 644 s |
| water | River Channel, Water Bodies; Water Bodies with each flood option (From point, Below level, Below level joined to the edge, Smooth over mask) | 6 of 6 pass | 1167 s |
| erosion | the 6 nodes; Hydraulic Erosion with creep, bedrock Input, bedrock From elevation and slope (rules 2, 3a, 3b) | 9 of 9 pass | 2569 s |
| **Total** | | **30 of 30 pass** | **5489 s** |

The weather pack (Pigment Transport, `impl_version` 2) ran its conformance in the quick tier of
the CI run (pass); its full tier was not run in this check.

### Rule 12 in the full tier

`TERRANE_TIER=full cargo test -p terrane-gpu-kernels --test noise_parity rule_12` on lavapipe:
**3 of 3 pass** in 26.6 s: `rule_12`, `rule_12_with_the_octave_fade_at_three_pixel_sizes`
(256, 512, 1024 px) and `rule_12_with_the_ported_kinds_runs_every_set_on_the_gpu`. Worst height
difference 6.1e-4 m on a scale of 4096 m (1.5e-7 of the scale; the tolerance is 2e-5 of the
scale). 0 outliers, 0 non-finite values. Exponential is not ported to the GPU; the kernel
declines it and the CPU runs it.

## 4. Screenshots

Taken with the real window under `xvfb-run` (screen 1920x1200, window 1600x1000), llvmpipe for
the window and lavapipe for compute, release build, by scripts
(`terrane-app --window-size 1600x1000 --script ... --exit-after-script`). Fixtures:
`tests/fixtures/m25/verify-terrain-alpine.terrane` (17 nodes: Noise, Landform Cirque and
Badlands, Hydraulic Erosion with creep and automatic bedrock, Water Bodies from a point, Coastal
Fetch, Landform Classes, five Feature Select nodes, Mask Morphology, two Mask Regions, Palette
Map, Frequency Bands), `HR2.terrane` and `HR10.terrane`.

**Node library with the new nodes.** Route and path shows Path Roughen; Mask shows Mask
Morphology and Mask Regions. The inspector shows Frequency Bands with its band weights.

![Node library](m25/m25-final-library.png)

**Datamaps group.** Coastal Fetch, Drainage Metrics, Feature Select, Landform Classes, Map
Clusters are new (Terrain Metrics is below the fold). The help card shows Coastal Fetch.

![Datamaps group](m25/m25-final-library-datamaps.png)

**A chain with the new nodes, isometric view.** The viewport shows Boost Large (Frequency Bands)
at the end of the alpine chain: a cirque and badlands on noise, eroded with creep over an
automatic bedrock. The cirque basin is the dark hollow in front.

![Chain in the isometric view](m25/m25-final-chain.png)

**HA1: the height of Water Bodies with its water.** Flood Point (Flood = From point) is viewed as
a height. View > Water is on and the View tab says "Water from Flood Point". Only the chosen
basin holds water.

![Water Bodies height view with water](m25/m25-final-water.png)

**HA2: the graph after frame all.** 17 nodes do not fit at 50 %. The view stays at 50 % (titles
are drawn), centres on the viewed node Base Hills, and the status bar says "The graph is larger
than the view · Ctrl - zooms out (titles hide below 50 %)".

![Graph after frame all](m25/m25-final-frame-all.png)

### Gallery: one image per new node, kind or option

Made with the release CLI (`terrane eval`) from the fixtures `tests/fixtures/m25/HR2.terrane` ...
`HR14.terrane`. Each output is evaluated at 1024 px (landform kinds at 4096 px and cropped to the
footprint; path images and flow images are crops). Heights use a muted height ramp with the CLI
hillshade. Masks are green over the hillshade of their terrain. Scalars use a blue-yellow ramp,
signed values a blue-red ramp, class maps one colour per class, water depth blue. The PNGs are
512 px with 128 colours (38 images, 5 MB). I looked at all of them: no seams, stripes, NaN holes
or flat garbage. The flow images show the known straight lines on filled flats (section 9).

| | | | |
|---|---|---|---|
| ![](m25/gallery/frequency_bands.png) Frequency Bands: sharp detail | ![](m25/gallery/frequency_bands_big.png) Frequency Bands: big shapes | ![](m25/gallery/mask_morphology.png) Mask Morphology: Close | ![](m25/gallery/mask_morphology_tophat.png) Mask Morphology: Top-hat |
| ![](m25/gallery/mask_regions_largest.png) Mask Regions: largest areas | ![](m25/gallery/mask_regions_skeleton.png) Mask Regions: skeleton | ![](m25/gallery/mask_regions_centre.png) Mask Regions: centre distance | ![](m25/gallery/noise_damped_ridged.png) Noise: damped ridged |
| ![](m25/gallery/noise_damped_turbulence.png) Noise: damped turbulence | ![](m25/gallery/noise_exponential.png) Noise: exponential | ![](m25/gallery/noise_exact_edge.png) Noise: exact edge | ![](m25/gallery/noise_octave_fade.png) Noise: octave fade (ridged) |
| ![](m25/gallery/coastal_fetch.png) Coastal Fetch: west wind | ![](m25/gallery/landform_classes.png) Landform Classes | ![](m25/gallery/terrain_metrics_tpi.png) Terrain Metrics: position index | ![](m25/gallery/terrain_metrics_rugosity.png) Terrain Metrics: rugosity |
| ![](m25/gallery/drainage_metrics.png) Drainage Metrics: wetness | ![](m25/gallery/map_clusters.png) Map Clusters | ![](m25/gallery/feature_select_valley.png) Feature Select: valley | ![](m25/gallery/feature_select_blob.png) Feature Select: blob |
| ![](m25/gallery/feature_select_facing.png) Feature Select: facing slope | ![](m25/gallery/feature_select_soil_rock.png) Feature Select: soil and rock | ![](m25/gallery/curvature_scales.png) Curvature: 3 scales | ![](m25/gallery/landform_cirque.png) Landform: Cirque |
| ![](m25/gallery/landform_valley_head.png) Landform: Valley Head | ![](m25/gallery/landform_badlands.png) Landform: Badlands | ![](m25/gallery/landform_plate_field.png) Landform: Plate Field | ![](m25/gallery/landform_basalt_columns.png) Landform: Basalt Columns |
| ![](m25/gallery/path_roughen_meander.png) Path Roughen: Meander (river) | ![](m25/gallery/path_roughen_fractal.png) Path Roughen: Fractal (road) | ![](m25/gallery/hydraulic_creep.png) Hydraulic Erosion: creep | ![](m25/gallery/hydraulic_bedrock.png) Hydraulic Erosion: bedrock |
| ![](m25/gallery/hydraulic_outlets.png) Hydraulic Erosion: outlets | ![](m25/gallery/water_flood_point.png) Water Bodies: From point | ![](m25/gallery/water_flood_level.png) Water Bodies: Below level | ![](m25/gallery/water_flood_mask.png) Water Bodies: Smooth over mask |
| ![](m25/gallery/flow_spread_adaptive.png) Flow spread: Adaptive | ![](m25/gallery/flow_spread_fixed.png) Flow spread: Fixed | | |

## 5. Defects found and fixed in this check

No code defect was found in this check, so there is no "M2.5 final: fix" commit.

| Finding | What I did | Owner |
|---|---|---|
| Rule 5 (cancel within 100 ms) of the Noise octave-fade conformance test failed once under a machine load of about 11 on 4 cores (190 ms). | Ran it again: 3 of 3 pass alone, the pack's test binary passes, the full tier passes. Known issue: rule 5 is sensitive to machine load and to other tests in the same process that share the evaluation pool. | E1 (testkit), N01 |
| The disk was full when the CI run started (shared target directories about 39 GB, old scratch files about 4 GB). | Deleted incremental caches and stale duplicate build files older than 2 hours, and old scratch files; ran CI from the start. | E0a (agent environment) |
| The gallery images need care to show a feature: a landform kind covers about 20 % of the 16 km world, a skeleton is 1 px wide, a path is thin. | The gallery script renders the landform kinds at 4096 px and crops to the footprint, thickens the skeleton by 2 px for display only, and crops the path and flow images. The node results are not changed. | - |

## 6. Names awaiting approval (gate HG2)

The user approves the M2.5 names before the merge. The table for the review is
[`m25/names-for-approval.md`](m25/names-for-approval.md). It lists 10 node labels with their type
ids and the option names of 13 rows (64 names in use). All are *proposed 2026-12-20, awaiting
approval* in `docs/names.md`. The type ids are stored in project files; they cannot change after
the merge.

- The plain names test passes. The strict check
  (`TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names`) fails by design until the
  approval: it lists the 64 names.
- `cargo xtask names` (deny-list) passes.
- After the approval: change the rows to *approved*, run the strict check, then merge.

## 7. What is frozen

- **Node contract** (`docs/node-contract.md`): frozen since M0. M2.5 made no contract change
  (new parameters, options, inputs and nodes only).
- **GPU contract part A**: frozen. **Part B**: still DRAFT (freezes with GP5 in M3). The noise
  kernel is version 2 (octave fade); its self-test and cost entries are keyed by version.
- **Thread rules** (`docs/dev/threads.md`): frozen. New loops use `ops::par` only.
- **Approved names**: unchanged. The M2.5 names are proposed only (section 6).

## 8. Open items of the definition of done

| Item | Who | Packages |
|---|---|---|
| Approve (or rename) the 64 proposed names; then the strict names check must pass. | User | HG2, HR2, HR3, HR5, HR6, HR8-HR14 |
| Look at the golden hillshades (the lead's review step). Images: `crates/packs/*/tests/golden/` of the new tests, HR14 contact sheet. I looked at the gallery of this report; that is not a substitute for the golden review. | Lead | HR2-HR6, HR8-HR14 |
| Accept the documented deviations: HR7 fade range smoothstep(1 px, 2 px) and not for Cellular or the damped kinds; HR13 Curvature `impl_version` 2; HR6 extra Scale parameter of Landform Classes; HA2 Ctrl - zooms the graph when the pointer is over it. | Lead | HR7, HR13, HR6, HA2 |
| plan.json names the report `docs/dev/m2.5-report.md`; this report is `docs/dev/m25-report.md` as the final-check task asks. | Lead | - |

## 9. Known issues and their owners

### Known issues of the M2 report closed in M2.5

From [`m2-report.md`](m2-report.md), section 9 "Known issues and their owners":

| M2 known issue | Closed by | Evidence |
|---|---|---|
| Water is drawn only when the `water_depth` output itself is viewed. Viewing the height of Water Bodies or River Channel shows no water. | **HA1** (View > Water). With View > Water on, the preview requests the node's `water_depth` (or the `water_depth` key of its `masks` output) together with the height, in one request at the same rung (one evaluation, two wanted outputs); the View tab names the source ("Water from <node>"). With Water off there is no extra request; a node without water shows no water and no error. | `crates/terrane-app/tests/water_view.rs` (kittest: water pixels with Water on, none with Water off); `crates/terrane-app-core` engine-bridge tests `water_comes_with_the_height_from_one_evaluation_per_rung` and `water_outputs_follow_the_viewed_port`; UI script `tests/ui/water_view.jsonl` in tiers A and B. Screenshot in section 4. Handoff: `docs/dev/handoff/HA1.md`. |
| Graph "frame all" can zoom to about 28-41 %, where node titles are not drawn. | **HA2** (frame all keeps titles readable). Frame all never zooms below the title zoom (50 %). A graph that does not fit at 50 % is shown around the viewed node (else the selection, else its centre), and the status bar says "The graph is larger than the view · Ctrl - zooms out (titles hide below 50 %)" until the view changes. Manual zoom down to 25 % stays possible. | `crates/panels/terrane-panel-graph/tests/graph_panel.rs` (`frame_all_keeps_titles_readable_on_5_20_and_60_nodes`, `ctrl_minus_over_a_large_graph_zooms_the_canvas_and_clears_the_notice`); `crates/panels/terrane-panel-sidebar/tests/sidebar_ui.rs` (`the_status_bar_says_when_the_graph_is_larger_than_the_view`); UI script `tests/ui/graph_edit_undo.jsonl` in tiers A and B. Screenshot in section 4. Handoffs: `docs/dev/handoff/HA2.md`, `docs/dev/handoff/M25-gaps-r2-b1.md`. |

The other M2 known issues stay open.

### New known issues

| Issue | Owner |
|---|---|
| Memory: tiled 4608 px evaluations of the alpine chain peak at 6-12 GB (Water Bodies about 5-6.5 GB at S 4096; Coastal Fetch, Mask Regions, Palette 11-12 GB) and were killed in a 14 GB cgroup. | N12, HR5, HR3, E4 (engine) |
| Hydraulic Erosion with `sim_res` 0 solves at S 4096 even for a 1024 px request (3.1 GB, 50 s per iteration); creep roughly triples that, and `creep::step` allocates 5 full-size buffers per step. | N11, HR4 |
| The engine's coarse path (halo above 512 px) upsamples with unclamped Catmull-Rom: masks overshoot 0..1 (Feature Select Blob with a 1500 m radius: -0.07..0.87). | E2 / E4 (engine) |
| Straight 45 degree and axis-parallel lines on filled flats in flow and erosion results (visible in the Flow spread gallery images). Creep softens them; painted outlets avoid them. Pre-existing. | N11 / E4 |
| River Channel creases on the inside of bends tighter than the valley width; Path Roughen Meander reaches such bends easily. Meander has no cut-offs and symmetric bends. | N12, HR11 |
| Coastal Fetch is slow (about 5 us/px per core) and its far field can show faint arcs about 256 px from a coast. | HR5 |
| Landform Classes costs about 1.2 us/px per core at the default radius; Plate Field 631 ns/px. | HR6, HR14 |
| Feature Select Blob and Valley saturate on strong relief at the default Threshold 0.05. | HR13 |
| UX: the Water Bodies flood point is in world metres; the Feature Select reference point is a 0..1 fraction. | HR10, HR13 |
| New mask and class outputs lie flat in the viewport like every colour or mask output since M1. | A7 / V2 |
| Undo back to the saved state still counts as unsaved (by design of `Document::revision`). | A1 |
| At 50 % (HA2's floor) the card titles are drawn but small (about 6 px text). A higher floor is one constant. | HA2 |
| Path outputs (Path Roughen) show no preview in the viewport (as every path output since M1). | V2 |
| Rule 5 (cancel latency, 100 ms) can fail under heavy machine load or when other tests share the evaluation pool (Noise octave fade: 190 ms once in this check; passes alone). | E1 (testkit) |
| `tests/ui/viewport_presets_golden.jsonl` fails in tiers A and B (1.49 % of the pixels along the front edge of the terrain): old goldens with box side walls. | Viewport (topographic follow-up) |

## 10. Commands

```sh
cargo xtask ci --all                                             # every crate, quick tier
TERRANE_TIER=full tools/agent-env.sh <you> headless -- cargo test --release -p terrane-pack-basic --lib conformance
TERRANE_TIER=full tools/agent-env.sh <you> headless -- cargo test --release -p terrane-pack-erosion --test nodes _passes_rules_2_and_3
TERRANE_TIER=full tools/agent-env.sh <you> gpu -- cargo test -p terrane-gpu-kernels --test noise_parity rule_12 -- --test-threads=1 --nocapture
TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names   # passes after the approval
target-gpu/release/terrane eval tests/fixtures/m25/HR13.terrane --node Valleys --res 1024 --out /tmp/v.png
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json xvfb-run -a -s "-screen 0 1920x1200x24" \
  target-app/release/terrane-app --window-size 1600x1000 tests/fixtures/m25/verify-terrain-alpine.terrane
```

## 11. What is next

1. The user approves the M2.5 names (or renames them) in
   [`m25/names-for-approval.md`](m25/names-for-approval.md). The rows in `docs/names.md` become
   *approved*; the strict names check must pass.
2. The lead looks at the golden hillshades and accepts the documented deviations (section 8).
3. Merge M2.5 to `main`.
4. M3 starts: builds and export (B2, B3, B4, A9, N20, GP5, GP6) and the M3 packages of the review
   ideas (HL1-HL22 and HL28 that the plan puts in M3).
