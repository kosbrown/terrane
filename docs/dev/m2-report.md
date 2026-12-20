# Terrane M2 report: the node packs

> **M2 COMPLETE** (2026-12-20). Final check on branch `claude/terrane-node-packs`.
> `cargo xtask ci --all` (quick tier, every crate): **2272 passed, 0 failed, 17 ignored, 7006 s** (after one stale test was fixed and the two failed steps were run again).
> Pack conformance in the full tier (release): **19 of 19 packs, 74 of 74 nodes pass rules 1-11** (7009 s in total).
> Rule 12 (GPU against CPU) in the full tier on lavapipe: **3 of 3 kernels pass** (noise, blur, thermal).

Date: 2026-12-20. Branch `claude/terrane-node-packs` (starts from the M1 branch
`claude/terrane-app-shell`; 60 commits on top of it, about 120,000 added lines).
Machine: 4 cores, 15 GB RAM, no GPU. Software Vulkan: lavapipe for compute, llvmpipe for the
window (Mesa 25.2.8). Xvfb for every window. Rust 1.97.0.

M2 is the node packs. The app and the CLI now register **74 real nodes in 19 packs**. The
packs use only the frozen node contract. The first three GPU kernels run on the GPU path with
the CPU result as the bit-exact reference. The viewport got water, overlays, points, lines and
Flat 2D (V2). The viewport got its editing tools (A8). The Colors tab is the real colour
library (A10). The trial pack stays for tests (feature `trial-nodes`).

An HTML version of this report: [`m2-report.html`](m2-report.html).

## 1. Result in one paragraph

All 19 packs pass the conformance harness (rules 1-11 of plan 2.3) in the full tier. The
three GPU kernels pass rule 12 on lavapipe in the full tier. The CI run of the final check
found one failing test and one tool failure. The test expected the old node count of the CLI
(32 trial nodes); the CLI registers the 19 real packs too since N01. I fixed the test (commit
"M2 final: fix CLI nodes test count"). The tool failure was missing build files in the shared
target directory during the doc tests; a second run of the doc tests passed. Both steps then ran again and passed. The app
starts under `xvfb-run` on lavapipe, opens the alpine chain fixture and shows the eroded
mountain range (section 4).

## 2. What M2 contains, per pack

Speeds: wall time of `terrane eval <fixture> --node <node> --res N --out x.exr` with the
release CLI (all CPU, 4 cores, one process per call). The time includes the nodes above the
node in its fixture chain and the EXR write. It is not the cost of one node alone. Per-node
costs are in `docs/nodes/<pack>.md` and in the handoff notes.

| ID | Pack | Nodes | Timed node (fixture) | 1024 px | 4096 px | GPU |
|---|---|---|---|---:|---:|---|
| N01 | basic | Band Select, Blur, Clamp, Constant, Convert, Field Math, Invert, Mask Blend, Noise, Output, Remap (11) | Ridged Noise | 0.13 s | 1.13 s | Noise (GP3), Blur (GP4a) |
| N02 | landform | Landform (peak, range, cone, tableland, gorge, basin and more), Plane (2) | Peak on hills | 0.19 s | 4.81 s | - |
| N03 | path | Contour Surface, Distance Field, Flatten Area, Path, Path Offset, Path Resample, Profile Sweep, Region Mask (8) | Contour Surface | 1.64 s | 1.90 s | - |
| N04 | route | Route Grade (1) | Ring Road | 0.20 s | 3.54 s | - |
| N05 | paint | Paint Mask, Sketch Height (2) | Sketched Valley | 0.21 s | 2.83 s | - |
| N06 | surface | Deposit Smooth, Fine Detail, Rock Joints, Rock Layers, Step Terraces, Surface Style (6) | Style alpine | 2.27 s | 7.36 s | - |
| N07 | rock | Gully Carve, Rock Masses (2) | Gully Carve | 0.59 s | 3.27 s | - |
| N08 | compose | Detail Transfer, Layer Stack, Placement (3) | Detail Transfer | 0.46 s | 4.17 s | - |
| N09 | import | Import (1; PNG, TIFF, EXR, JPEG, WebP, SVG, raw, OBJ, glTF, STL) | Heightmap PNG | 0.12 s | 1.20 s | - |
| N10 | form3d | Pattern, Sphere Noise, Variant, Volume Displace (4) | Volume Displace | 0.18 s | 2.30 s | - |
| N11 | erosion | Cut Deepen, Debris Settle, Hydraulic Erosion, Rill Lines, Talus Apron, Thermal Erosion (6) | Hydraulic Erosion | 3.43 s | 18.8 s | Thermal tile phase (GP4b) |
| N12 | water | River Channel, Water Bodies (2) | Water Bodies | 0.49 s | 5.41 s | - |
| N13 | aeolian | Snow Cover, Wind Sand (2) | Wind Sand | 2.78 s | 8.60 s | - |
| N14 | ice | Ice Carve, Ice Flow, Pack Ice (3) | Ice Flow | 1.53 s | 5.99 s | - |
| N15 | life | Fragment Scatter, Habitat Layers, Mask Collector, Mask Split, Plant Cover, Rock Scatter (6) | Plant Cover | 0.73 s | 14.8 s | - |
| N16 | datamaps | Curvature, Direction Hue, Occlusion, Slope, Soil Cover, Sun Exposure, Sun Shadow (7) | Occlusion | 2.08 s | 38.8 s | - (GP5 in M3) |
| N17 | color | Color Layers, Lookup Map, Palette Map, Photo Gradient, Water Tint (5) | Natural Colors | 3.93 s | 48.5 s | - |
| N18 | weather | Mineral Staining, Pigment Transport (2) | Mineral Staining | 7.51 s | 63.4 s | - |
| N19 | carto | Map Sheet (1; 5 map styles) | Topographic Map | 0.28 s | 3.93 s | - |

Total: 74 nodes. Every node has its help text, every parameter has a help line, and each pack
has a user page `docs/nodes/<pack>.md`. Node labels and type ids are the approved names of
`docs/names.md` (test `tests/names.rs`).

The slowest 4096 times come from long chains (Natural Colors and Mineral Staining read an
eroded terrain and its flow) and from Occlusion (a horizon scan, about 6 µs per pixel per core;
plan 2.10 gives it the GPU kernel GP5 in M3).

### The other M2 packages

| ID | What | State |
|---|---|---|
| V2 | Viewport renderer features (`terrane-view`): display modes (Lit, Albedo, Height ramp, Slope, AO, Shadow, Normal, LOD wireframe, Mask overlay, Contour overlay, Flat 2D), water pass, points, draped lines, reference image, tiling preview | Done. Wired into the app in the gap round (View tab, overlays on the terrain). |
| A8 | Viewport tools: Move, Rotate, Scale, Path, Paint, Region, reference overlay, Variations sheet | Done. One undo step per gesture. Scripts `spline_edit`, `paint_mask`, `transform_gizmo`. |
| A10 | Colour library panel (Colors tab): 2,534 palettes, search, tag chips, Palettes / Gradients / Swatches, Palette Editor, drag to a node | Done. |
| GP2 | GPU self-test, calibration, measured cost model | Done. A kernel with a wrong constant fails the self-test and is not used. lavapipe is never reported as a speed measurement. |
| GP3 | GPU kernel: noise | Done. Rule 12 parity below. |
| GP4a | GPU kernel: blur | Done. Bit-equal to the CPU on lavapipe. |
| GP4b | GPU kernel: thermal erosion tile phase | Done. Mass exact in quanta without removal. |

Also on this branch: the viewport shows the terrain as a surface without the box side walls
(user request, commit "Viewport: show the terrain as a surface, without box side walls").

### GPU kernels: rule 12 parity (full tier, lavapipe, strict)

| Kernel | Node | Sets | Worst max difference | Worst RMS | Tolerance | Other checks |
|---|---|---:|---|---|---|---|
| Noise (GP3) | `basic.noise` | 4 (1 declined: strong warp) | 9.8e-4 m on a 4096 m scale (2.4e-7 of the scale) | 7.8e-5 m | 2e-5 of the scale | tiled = whole, same bits twice, 256K far corner, cancel, painted mask chain, injected errors, fault at tile 5 of 16: all pass |
| Blur (GP4a) | `basic.blur` | 4 | 0 (bit-equal) | 0 | 2e-5 of the scale | all pass |
| Thermal (GP4b) | `erosion.thermal_erosion` | 4 (2 in Collapse mode) | 2.4e-4 m (6e-8 of the scale) | 1.3e-5 m | 1e-3 max, 1e-4 RMS, 1e-4 outliers | 0 outliers; all pass |

No speed claim is made for the GPU: lavapipe runs the shaders on the same CPU cores. The app
keeps Auto on the CPU with a software adapter.

## 3. Test results

### `cargo xtask ci --all` (quick tier, debug profile)

| Step | Result | Time |
|---|---|---:|
| fmt, names, clippy config copies, one wgpu, no wgpu in the headless crates | ok | 8 s |
| clippy `-D warnings`: headless, app, GPU, trial GPU kernels, CLI with trial nodes | ok | 320 s |
| tests, headless crates (115 test binaries) | 1910 passed, 13 ignored (doc tests run again, see below) | 5475 s |
| tests, app crates (`terrane-app`, `terrane-view`) | 141 passed | 575 s |
| tests, GPU crates on lavapipe (`--test-threads=1`) | 209 passed, 4 ignored | 422 s |
| trial GPU kernels (rule 12 on lavapipe) | 2 passed | 167 s |
| CLI binary tests | 10 passed (after the fix) | 39 s |
| **Total** | **2272 passed, 0 failed, 17 ignored** | **7006 s** |

That is 807 more tests than the M1 exit check (1465). The 17 ignored tests are long tests that
are run by hand (speed tables, the contract probe, calibration).

What failed in the first run, and what I did:

- `test CLI binary`: `nodes_prints_json` expected 32 nodes (section 5). Fixed; the step ran
  again: 10 of 10 pass (40 s). Clippy and rustfmt of the CLI pass.
- `test Headless`: every unit and integration test passed (1909). The first doc test then
  failed with "can't find crate for `egui`" and "extern location ... does not exist": rlib files
  in the shared `target/` were gone (another build replaced them). The doc tests of the whole
  workspace ran again and passed (1 doc test; the other crates have none). No code change.

The headless step is slow (5475 s) because the 4 cores were shared with other builds and the
pack conformance tests run in the debug profile.

### Pack conformance, full tier (release)

`TERRANE_TIER=full TERRANE_RULE6_FILES=require`, release build, one pass. Rules 1-11 of plan
2.3 for every node: determinism, thread-count independence (1-7 threads), direct against tiled
(exact halo), cancel latency, speed bound or documented cost, no file writes outside the
context, mass where the plan states it.

| Pack | Time | Pack | Time | Pack | Time |
|---|---:|---|---:|---|---:|
| basic | 251 s | form3d | 160 s | life | 2097 s |
| landform | 14 s | erosion | 991 s | datamaps | 189 s |
| path | 170 s | water | 520 s | color | 223 s |
| route | 438 s | aeolian | 181 s | weather | 37 s |
| paint | 9.6 s | ice | 1011 s | carto | 30 s |
| surface | 515 s | import | 2.1 s | | |
| rock | 46 s | compose | 123 s | | |

**19 of 19 packs pass, 0 failures, 7009 s in total.** 15 packs run `check_pack`; aeolian,
erosion, ice, water and weather run one conformance test per node (`conformance_*`; the
weather `check_pack` is ignored on purpose because the per-node tests do the same checks).
I ran those five test binaries directly with `conformance_` as the filter. Life is the slowest
pack: its far-corner case computes the coarse context at 4096 px.

### Rule 12 in the full tier

`TERRANE_TIER=full cargo test -p terrane-gpu-kernels --test <noise|blur|thermal>_parity rule_12`:
3 of 3 pass (6.3 s, 3.4 s, 24.3 s). Numbers in section 2.

## 4. Screenshots

Taken with the real window under `xvfb-run` (screen 1920x1200, window 1600x1000), llvmpipe for
the window and lavapipe for compute, release build, by a script
(`terrane-app --window-size 1600x1000 --script m2_final.jsonl --exit-after-script`). The
document is `tests/fixtures/m2/chain-alpine.terrane`: Foothills (noise), Mountain Range
(landform), Hydraulic Erosion, Thermal Erosion, River Channel, Water Bodies, Snow Cover,
Palette Map, Water Tint (9 nodes).

**Main window, Isometric view.** The viewport shows the height of Snow Cover, the last height of
the chain: the mountain range after hydraulic and thermal erosion, rivers and snow. The graph
shows the 9 nodes with status words and times.

![Main window](m2/m2-final-main.png)

**Colour map.** The final colour output (Water Tint over Palette Map). A colour output is shown
as a flat plane (see known issues: it is not draped over the terrain yet).

![Colour map of the chain](m2/m2-final-colormap.png)

**Node library.** All groups closed: every pack's nodes are in a group, with the count, plus the
three rock presets.

![Node library](m2/m2-final-library.png)

**Inspector of Hydraulic Erosion.** Solve, Detail and Masks groups, the talus dial, the seed
with Dice.

![Inspector](m2/m2-final-inspector.png)

**Colors tab (A10).** 2,534 palettes, tag chips, the palette view.

![Colors tab](m2/m2-final-colors.png)

### Gallery: one image per pack

Made with the release CLI from the pack fixtures `tests/fixtures/m2/N01.terrane` ...
`N19.terrane`. Each node is evaluated at 1024 px. Heights are shown with a muted height ramp
and the CLI hillshade. Colour outputs are shown over the hillshade of their terrain. The PNGs in
the repository are scaled to 512 px (64 colours) to keep them small.

| | | | |
|---|---|---|---|
| ![basic](m2/gallery/basic.png) basic: Ridged Noise | ![landform](m2/gallery/landform.png) landform: Peak on hills | ![path](m2/gallery/path.png) path: Contour Surface | ![route](m2/gallery/route.png) route: Ring Road |
| ![paint](m2/gallery/paint.png) paint: Sketched Valley | ![surface](m2/gallery/surface.png) surface: Style alpine | ![rock](m2/gallery/rock.png) rock: Gully Carve | ![compose](m2/gallery/compose.png) compose: Detail Transfer |
| ![import](m2/gallery/import.png) import: Heightmap PNG | ![form3d](m2/gallery/form3d.png) form3d: Volume Displace | ![erosion](m2/gallery/erosion.png) erosion: Hydraulic Erosion | ![water](m2/gallery/water.png) water: Water Bodies |
| ![aeolian](m2/gallery/aeolian.png) aeolian: Wind Sand | ![ice](m2/gallery/ice.png) ice: Ice Flow | ![life](m2/gallery/life.png) life: Plant Cover | ![datamaps](m2/gallery/datamaps.png) datamaps: Occlusion |
| ![color](m2/gallery/color.png) color: Natural Colors | ![weather](m2/gallery/weather.png) weather: Mineral Staining | ![carto](m2/gallery/carto.png) carto: Topographic Map | |

## 5. Defect found and fixed in this check

| Defect | Fix | Owner |
|---|---|---|
| `crates/terrane-cli/tests/cli.rs` `nodes_prints_json` expected 32 nodes. The CLI registers the real packs too (106 with `trial-nodes`). | The test checks that `count` equals the list length, 32 trial nodes, and more than the trial nodes. Commit "M2 final: fix CLI nodes test count (trial nodes plus the real packs)". | E9 (CLI) |

## 6. What is frozen

- **Node contract** (`docs/node-contract.md`) and **GPU contract part A** (engine side): frozen
  since M0. M2 made only additive changes through the change log (for example
  `SimState::field`, the node-action graph patch for Surface Style Expand).
- **GPU contract part B** (kernel side): **still DRAFT**. Plan 2.10 freezes it when GP4b *and*
  GP5 (the first far-field kernel, Occlusion) have merged. GP4b has merged; GP5 is in M3.
- **Thread rules** (`docs/dev/threads.md`): frozen. Packs use `ops::par` only (CI checks that
  no pack depends on wgpu).
- **Approved names** (`docs/names.md`): every node label, type id and option name of M2 comes
  from this list.

## 7. What is stubbed for M3 and M4

| Stub | What the app or CLI shows now | Package |
|---|---|---|
| Render pack (`terrane-pack-render`) | Empty `register`; `terrane render` and `terrane palette` are stubs | N20 (M3) |
| Build pipeline, tiled export, build panel | Build button and Build tab answer "Not available yet."; `terrane plan` and `build` exist as M0 commands; `bench`, `convert`, `cache` say "not written yet (package B4)" | B2, B3, B4, A9 (M3) |
| GPU kernel for Occlusion (far field) | Occlusion runs on the CPU only | GP5 (M3) |
| `terrane gpu` self-test and benchmark commands | Stub | GP6 (M3) |
| Templates (12 of 13) | Welcome and Templates tab show them as not yet available | D3 (M4) |
| Climate pack | Not in the registry | M5 |

## 8. Cut list

- **N14 ice**: scheduled last in M2 and first on the cut list. **Not cut.** It is delivered in
  the v1-reduced form of the plan: Ice Flow and Ice Carve simulate on a 256-512 grid (shallow
  ice approximation), Pack Ice is pointwise. Its conformance passes.
- **GP4b** (third on the cut list): delivered.
- **GP5** (Occlusion kernel, first on the GPU cut list): M3, not started.

## 9. Known issues and their owners

| Issue | Owner |
|---|---|
| A colour output is shown as a flat plane, not draped over the terrain on screen (masks, water, points and paths are draped). To see the terrain in colour, the user cannot yet combine a height and a colour output. | A7 / V2 (`render_bridge.rs`) |
| Snow Cover's snow is not visible in the Lit view of its height (the snow depth is in the height; there is no white albedo from the `snow` mask unless a colour node is viewed). | A7 / N13 |
| Speeds above the 100 ns per pixel guideline (documented costs, rule 11): Occlusion about 6 µs/px per core, Color Layers with many layers, heavy Paint layers, Gully Carve on the coarse path, Noise with 16 octaves. | N16 (GP5), N17, N05, N07, N01 |
| Wind Sand `prepare` takes about 10 s at S 1024 (the avalanche step is sequential). | N13 |
| Conformance of River Channel takes about 7 minutes, of pack life about 28 minutes (quick tier); the far-corner case computes coarse context at 4096 px. | N12, N15 |
| Only lavapipe was tested for the GPU kernels; f32 products on a hardware driver can differ inside the tolerance. The self-test on a real GPU is the user's. | GP2, GP3, GP4a, GP4b |
| The blur kernel is naive (global-memory taps) and slower than the CPU on lavapipe. | GP4a |
| Contour Surface shows a slight crease at each contour; Path Offset keeps loops on tight inner bends; nearest-point creases on tight bends (path, route). | N03, N04 |
| Rivers: the upstream part stays nearly straight; bends are regular; on steep terrain the floodplain cuts deep. (Fixed at merge: dark blocky marks along the floodplain edge. The level and width came from the single nearest axis segment and jumped on the inner side of bends; they are now blended over the near segments, River Channel `impl_version` 2.) | N12 |
| Natural mode of Natural Colors is patchy on very rough eroded terrain at 16 m pixels. Document palettes are not visible to the nodes. | N17 |
| Map Sheet labels can be slightly off the drawn contour above 4096 px; no collision test between labels. | N19 |
| 200k points cost about 165 ms per frame on lavapipe. Viewport goldens are lavapipe images; a hardware adapter needs its own. | V2 |
| A8 tools in Flat 2D do not line up with the map unless the camera looks down from the north. | A8 / A7 |
| Category strings of three packs are capitalised ("Compose", "Import", "Weather"); the library maps them to its groups, so nothing shows wrong. | N08, N09, N18 |
| Water is drawn only when the `water_depth` output itself is viewed. Viewing the height of Water Bodies or River Channel shows no water, and there is no output picker in the Viewing chip. Fix: request the node's `water_depth` next to its height when View > Water is on. | A7 (`render_bridge.rs`, preview requests) |
| Graph "frame all" can zoom to about 28-41 %, where node titles are not drawn. | A3 (graph panel) |
| The shared target directory lost build files during the CI doc tests once (a concurrent build); a second run passed. | E0a (xtask, agent environment) |

## 10. Commands

```sh
cargo xtask ci --all                                             # every crate, quick tier
TERRANE_TIER=full tools/agent-env.sh <you> headless -- cargo test --release -p terrane-pack-<pack> --lib conformance
TERRANE_TIER=full tools/agent-env.sh <you> gpu -- cargo test -p terrane-gpu-kernels --test thermal_parity rule_12 -- --test-threads=1 --nocapture
target-gpu/release/terrane eval tests/fixtures/m2/N11.terrane --node "Hydraulic Erosion" --res 1024 --out /tmp/e.png --hillshade /tmp/e.hs.png
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json xvfb-run -a -s "-screen 0 1920x1200x24" \
  target-app/release/terrane-app --window-size 1600x1000 tests/fixtures/m2/chain-alpine.terrane
```

## 11. What is next

M3 is builds and export: the build pipeline and tiled export (B2, B3, B4), the build panel
(A9), the render pack N20, the Occlusion GPU kernel GP5 (which freezes GPU contract part B), and
the `terrane gpu` commands (GP6). Before M3 the user plans a pause: read the Hesiod review,
choose ideas, and adjust the plan.
