# Terrane M5 report: end phase, climate pack and GPU second set

**Status: M5 is merged into `main` by PR #22 (2026-12-25).** All eleven packages are built. The owner approved the four M5 name rows on 2026-12-25 (section 9). Open: the owner runs the GPU benchmark on the real cards (section 5). The owner decided the licence of the Blender add-on on 2026-12-25: GPL-3.0-or-later (section 9). The GPU test `stream_mask_gpu` failed at the merge; it is fixed after M5 (section 13).

Date: 2026-12-24 and 25. Branch `claude/m5-build` (starts from `main` after the M4 merge,
`9d4b754`; 40 commits on top of it with this report). Machine: 4 cores, 15 GB RAM, no
GPU. Software Vulkan: lavapipe for compute, llvmpipe for the window. Xvfb for every window.
Rust 1.97.0. **Load:** other agents (build agents, then verifiers) built and tested in the same
checkout during all of M5. The 1-minute load average was 4 to 25, mostly 10 to 16. Every time in
this report is an upper value for this machine.

M5 is the milestone "End phase: climate pack and GPU second set". It contains the eleven
packages of `docs/plan.json` with milestone M5: N21a, N21b, N21c, GP7, GP8, HL23, HL26, HL27,
HL29, HL30 and HL31. The user asked for M5 after the M4 merge. M5 was **built on the branch
`claude/m5-build` and merged into `main` by PR #22 (2026-12-25)**. The owner approved the names
(section 9) on 2026-12-25.

The app and the CLI now register **101 nodes in 21 packs** (M4: 96 in 20). New nodes: Climate
and Weather State (new pack `climate`), Terrain Resynthesis (form3d), Road Network (route) and
Water Flow (water). New options of existing nodes: Droplet flow and River rounds (Hydraulic
Erosion), Per block (Rock Layers). New GPU kernels: six (four GP7, two GP8). New app feature:
File > Live link to Blender... with a Blender add-on. New template: Island with climate (14
templates with Blank).

An HTML version of this report: [`m5-report.html`](m5-report.html) (images as files) and
[`m5-report-standalone.html`](m5-report-standalone.html) (every image inside the file).

## 1. Result in one paragraph

All eleven plan packages are built and committed. The climate kernel is a port of the user's
Tempestarium model: it agrees with the JavaScript model within 2.8e-4 in the unit of each
quantity on six worlds (tolerance 0.01), and the ocean part has the same bits as the source on
its fixed fields. The climate pack drives Hydraulic Erosion and Snow Cover in the new template
Island with climate. The six GPU kernels pass rule 12 on lavapipe in the quick and the full tier;
their speed on a real GPU is not known yet (no GPU here). Four new node behaviours (Water Flow,
Terrain Resynthesis, Road Network, river droplets) and the Rock Layers block mode pass the
conformance harness and give the same bits at 1, 2, 4 and 7 threads and in tiles. A verify round
found and fixed twelve faults (section 2, "Verify fixes"). The final CI check gives **3787 passed, 1 failed, 55 ignored** (section 8). The one failure was a real finding of this check: the GPU test `stream_mask_gpu` (section 13; fixed after M5). Clippy, rustfmt, the deny-list, the examples smoke (101 of 101), the release package and the clean-environment test (8 of 8) pass. The UI suite passes in tiers A and B (49 scripts; one timing-bound run passed alone).

## 2. What M5 contains, per package

Clean room: no Hesiod, HighMap or soillib code, docs text or distinctive label was read or
copied. The HL packages are built from the papers named below and our own design. nickmcd.me was
not reachable (the user did not allow the host): HL23 is built from the method as generally
published. Tempestarium is the user's own model; its port is authorised by the plan (N21a). The
handoff notes in `docs/dev/handoff/` give the details of each package.

### The eleven plan packages

| Package | What it gives | Definition of done |
|---|---|---|
| N21a Climate kernel | New crate `terrane-climate`: a Rust port of the Tempestarium weather model (grid 100-400, 30 min steps, ERA5 tables by latitude and month, one model year with four seasonal means). The arithmetic keeps the order of the source. | Met: within 2.8e-4 of the JavaScript model on 4 cases (tolerance 0.01); same bits at 1, 2, 4 and 7 threads. |
| N21b Climate pack | New crate `terrane-nodes-climate` (pack `climate`): **Climate** (one model year; rain, snow, temperature, wind, humidity, cloud, rain and snowfall masks, a colour map) and **Weather State** (one moment). Template **Island with climate**. Docs `docs/nodes/climate.md`, two examples. | Met, with notes: the Climate conformance runs as four ignored tests (about 500 model years); the wind into Wind Sand is a manual step (statistic `wind_from_deg`). Rule 6 with the file check passes since the verify round (child timeout `TERRANE_RULE6_TIMEOUT_S`). |
| N21c Ocean and tides | Module `terrane-climate/src/ocean/`: tide solver (M2, K1; S2, N2, O1 by ratios), tidal range, form factor, tidal mixing, deep currents, wind drift, longshore current, surge, lakes and seiches, sea temperature transport. An option of a model run. | Met: fixed fields bit-equal to the JavaScript model on 4 cases; season table within 3e-4. Without the ocean the N21a bits stay. **The nodes do not use the ocean yet** (no output, no names). |
| GP7 GPU second set | GPU tile phase of Hydraulic Erosion and Cut Deepen (Jacobi loops through a new additive offload hook, node contract row 17), Snow Cover and Wind Sand (mirrored tile phase). | Met on lavapipe: rule 12 quick and full tier; drainage outputs bit-equal; stream overlap 0.995 to 1.000 (gate 0.8); volume reports equal. Speed on a real GPU: not measured. |
| GP8 GPU light | GPU Sun Shadow (per-sample march over a max pyramid) and Light Bake (sky with bent normal on the GP5 horizon kernel, sun march, one or two bounces). | Met on lavapipe: rule 12 quick and full tier within 4/255; rule 3b tiles = whole (max 0); passes sum to `combined` bit for bit; wall shadow within 1 px. |
| HL23 River droplets | Hydraulic Erosion option **Droplet flow** (Independent, the default and old bits; **Discharge and momentum**) and **River rounds** (1-5). Persistent discharge and momentum maps over Jacobi rounds. | Met: the bed widens downstream (19.7 to 25.5 px against 9.8 to 16.1 px); rules 2, 3a, 3b pass at 5 rounds; old goldens pass; one new golden. |
| HL26 Terrain Resynthesis | New node `form3d.terrain_resynthesis` and the shared kernel `terrane_core::ops::quilt` (image quilting with minimum-error cut, Smooth Joins). | Met: 1 and 4 threads and tiles give the same bits; no visible seam; harness rules 1-11 quick and full, rule 4 as a structural test. |
| HL27 Strata per block | Rock Layers option **Per block** (Block size, Block offset, Block tilt): Voronoi blocks with their own strata offset and tilt, hardness blended across block edges. | Met: default bit-equal (hash test); volume rule holds; rule 4 passes in both modes (margin small, section 13). |
| HL29 Road Network | New node `route.road_network` (Vector, context height): roads between towns in gravity order, reuse of roads within a detour limit, A* with a reuse cost. | Met: every town is connected; the network is shorter than the direct links (39 % on the example); conformance quick and full. Vector, not Global (contract rule). |
| HL30 Water Flow | New node `water.water_flow`: shallow water with virtual pipes (staggered grid, face depth, momentum advection, implicit Manning friction), rain, infiltration, sea and open edges. | Met: volume kept to 6e-16 relative; dam-break front within 1.4 % / 8.2 % of Ritter; same bits at 1-7 threads; conformance quick and full; structural rule-4 test. |
| HL31 Live link to Blender | File > **Live link to Blender...**: watched-folder export (atomic files, manifest last) and a local socket (127.0.0.1 or a Unix socket) with a per-session token. Blender add-on in `tools/blender-addon/`. | Met on this machine: non-local addresses and wrong tokens are refused (tests); the add-on loads a real frame in Blender 5.3.1 (`bpy` headless). The steps with Blender's window are for the user. |

### Verify fixes

After the build agents, verifier agents checked M5 by lens (conformance, determinism, climate,
GPU, security, app). They fixed these faults, each with a test:

| Commit | Fault | Fix |
|---|---|---|
| `fe858d1` | Water Flow friction grew with the time step: thin sheet flow on coarse grids was up to 27 times too slow. | Implicit friction `v (1 + a |v|) = u*`; new structural rule-4 test (stream coverage 43 % before, 99.8 % after). |
| `2a234ef` | Water Flow ran at the preview S (512 or 1024) and did not finish in 20 min. | Its own `sim_res` defaults to 256. |
| `b0e57e1` | On worlds much smaller than 200 km the climate slope terms ran away (yearly means up to 33.6 degC). | The nodes run the model at a map width of at least 200 km; ERA5 attribution in node help and docs. |
| `a84d53b` | A wide Pull footprint past the world edge read clamped values in tiled mode (Rock Layers, up to 0.61 m in a band along the world edges). | The world field covers every substituted region. Image: `m5/verify-det-world-field-edge-before.png`. |
| `aac1460` | No test covered the M5 nodes at 2 and 7 threads and in offset tiles. | New `crates/terrane-nodes/tests/m5_determinism.rs`. |
| `13b2a6d`, `11776a0` | The rule-6 child of Climate needs about 6 min; the fixed harness timeout was 300 s. | `TERRANE_RULE6_TIMEOUT_S`; Climate rule 6 passes with the file check (1943 s). |
| `b460f5a` | The xtask lists did not have the two climate crates. | Added to `must_be_wgpu_free` and the clippy.toml copy check. |
| `5086359` | `terrane gpu bench` gave the GPU host work all cores but timed the CPU with cores - 1, so a GP7 or GP8 kernel could look faster than it is. | Same thread count on both sides. |
| `0822d9f`, `d98aecc` | Live link: a slow hello held the accept thread; the connection file could follow a planted link; a bad port crashed the add-on timer. | One deadline per hello; `create_new`; port check. |
| `1f5e78f`, `d8e7a25`, `8675ef7` | App: a second width column in Road Network; slider units widened the inspector past the window; output captions broke words ("Temperatu re"). | Fixed with UI tests. |
| `8228330`, `ac05a06` | Two proposed name rows had no target; the `new_template` goldens did not show the 14th template. | Targets added; goldens re-blessed (section 10). |
| `b8f4c9e` | Live-link add-on: a connection file that another user owns or can change was accepted; a socket path that is not text or a token that is not printable ASCII raised `TypeError` or `UnicodeEncodeError` past `LinkError`. | The add-on checks the owner, mode, socket path and token of the connection file; ports in non-ASCII digits are refused. |

## 3. Measured numbers: time, memory

Machine: 4 cores, 15 GB RAM, no GPU. **Load 4 to 25** from other agents during every
measurement. The numbers come from the handoff notes; the row says the source.

### Climate

| What | Time | Peak memory | Source |
|---|---:|---:|---|
| Kernel, one model year, grid 200, 1 / 4 threads | 27.4 / 23.4 s | 24 MB | N21a (load about 4) |
| Kernel, one model year, grid 400, 4 threads | 94.0 s | 85 MB | N21a |
| Kernel with the ocean, grid 200 / 400, 4 threads | 54.6 / 340.4 s (tide solver 4.3 / 35.7 s) | 41 / 153 MB | N21c (load 10-15) |
| JavaScript model (Chromium), one year, grid 200 | 47.9-53.2 s (ocean on: 141.7-232.1 s) | - | N21a, N21c |
| Climate node, one year, grid 100 (the default) | 7.6 s | - | N21b (load 10-19) |
| Climate `map`, 400 km world, 1024 / 2048 px | 15.4 / 20.5 s | 106 / 653 MB | N21b |
| Weather State example, 256 px | 0.5-0.7 s | - | N21b |
| Island with climate thumbnail (whole graph, render) | 58 s | 2.7 GB | N21b |

### GPU kernels on lavapipe (software, the same 4 cores: not a GPU speed)

`terrane gpu bench --gpu-allow-software --quick`, 1024 px, ns per pixel:

| Kernel | lavapipe | CPU | Ratio |
|---|---:|---:|---:|
| Snow Cover | 378 | 532 | 1.12x |
| Wind Sand | 508 | 1484 | 2.48x |
| Cut Deepen | 710 | 1290 | 1.70x |
| Hydraulic Erosion | 2075 | 2717 | 1.24x |
| Sun Shadow | 1658 | 217 | 0.13x |
| Light Bake (Preview, one bounce) | 5820 | 5933 | 1.00x |

The GP7 rows were measured before the bench fix `5086359` (the host work then had one more
thread than the CPU timing), so they are a little high in favour of the GPU.

### New nodes

| What | Time | Peak memory | Source |
|---|---:|---:|---|
| Terrain Resynthesis, 1024 px, S 1024, defaults / hard cut | 7.4 / 1.2 s (noise); 6.9 / 1.9 s (heightmap) | 65-115 MB | HL26 (load about 10) |
| Terrain Resynthesis, S 4096 (big-eval lock) | 39 s | 0.87 GB | HL26 |
| Road Network, 64 towns, Search grid 256 / 512 / 1024, 1 thread | 41 / 105 / 419 ms | 14 MB search buffers at 1024 | HL29 |
| Water Flow, 512 px, S 128 / 256 / 512, 1800 s of rain | 0.7 / 4.0 / 118 s | 36 / 45 / 87 MB | HL30 (**before the friction fix**; see section 13) |
| Water Flow solver, per cell and step, 1 / 4 threads | 210 / 80-126 ns | 16 f64 per cell | HL30 |
| Rock Layers Per block, 2048 px example | 3.8 s (off: 2.9 s) | 224 MB (same) | HL27 |
| Hydraulic Erosion, Discharge and momentum, 192 px test, three runs | 32 s | 318 MB | HL23 (debug with opt) |
| Live link, one 1024 x 1024 frame, height / with colour | 96-195 / 236-886 ms (worker thread) | about 24 B/px while a socket is on | HL31 |

### Final check (2026-12-25)

| What | Time | Peak memory | Load |
|---|---:|---:|---|
| Rerun of the 88 cut test targets (headless, debug with opt) | 90 min (09:38 to 11:08) | - | 4 to 12 |
| `cargo test -p terrane-app -p terrane-view` (cold app target) | 1234 s | - | 4 to 8 |
| GPU group tests (`terrane-cli`, `terrane-gpu`, `terrane-gpu-kernels`, `terrane-testkit-gpu`, lavapipe) | 1622 s | - | 5 to 7 |
| Examples smoke, 101 examples at 128 px (build included / render only) | 476 / 31.3 s | - | 5 to 7 |
| `packaging/test-clean.sh`, 8 checks | 62 s | - | about 5 |
| HR8 graph, erosion `flow` at 2048 px, CPU / lavapipe (3 GPU jobs) | 40.6 / 61.0 s | 0.94 / 1.57 GB | about 6 |

## 4. Climate: comparison with the JavaScript model

Harness: `crates/terrane-climate/compare/` (Playwright, headless Chromium). The harness reads
`tempestarium-weather-simulator.html` from the read-only clone and loads a patched copy from a
temporary folder; it never writes into the Tempestarium folder. The patches only expose state,
switch the ocean off (N21a) or make the ocean start state zero (N21c). Seed 20261224 unless the
row says otherwise.

| Case | World | Ocean | Largest difference (Rust - JS) | Map correlation |
|---|---|---|---|---:|
| default | Blightmarch, 1560 km, 42N | off | 9.2e-8 mm (spring precipitation) | 1.000000 |
| island45 | test world `isle`, 200 km, 45N | off | 2.8e-4 % (autumn land wet) | 1.000000 |
| high66 | Blightmarch, 1560 km, 66N | off | 6.6e-5 mm (winter precipitation) | 1.000000 |
| tropic-south | test world `cont`, 3000 km, 12S | off | 8.7e-8 mm | 1.000000 |
| isle 600 km, 30N, seed 4242 (verify, own script) | `isle` | off | 9.8e-5 mm of 3815 mm (wettest cell); 26 table rows | 1.00000000 |
| Blightmarch 2400 km, 15S, seed 77 (verify, own script) | Blightmarch | off | below 2e-4 | 1.00000000 |
| default-ocean | as default | on | fixed fields 0 (same bits); season table 3.0e-7 | 1.000000 |
| island45-ocean | as island45 | on | fixed fields 0; end state 2.9e-3 degC sea surface; table 2.8e-4 | 1.000000 |
| high66-ocean | as high66 | on | fixed fields 0; table 8.3e-5 | 1.000000 |
| tropic-south-ocean | as tropic-south | on | fixed fields 0; table 3.4e-8 | 1.000000 |

Quantities: air over land and sea, sea surface, frost %, wind, pressure, cloud %, humidity, land
wet %, snow cover %, snow share %, land precipitation (12 quantities x 4 seasons), the land
precipitation map as 20 x 20 block means; with the ocean also the tide fields, the deep current,
the lakes, the end state and the seasonal sea maps.

**Tolerances** (in the tests `tests/compare_js.rs` and `tests/ocean_js.rs`): 0.01 in the unit
of each quantity (degC, %, m/s, hPa, mm), about 35 times the largest measured difference; map
correlation at least 0.9999; ocean block means 1e-4 in the unit of the field. The small
differences come from the last bit of `exp`, `pow` and `atan2` (Rust libm against V8). A second
JavaScript run gives the same bits, so the reference is repeatable.

What is not ported: the pictures, the reality check, the month statistics, the editor; the
ocean state that the source keeps between worlds (the port starts from zero, as the source does
on its first world). Effect of the ocean on the weather (JS, default world): sea surface up to
-0.09 degC, cloud up to +0.19 %, land precipitation up to -2.5 mm.

Figure: `m5/n21c-ocean-default.png` (spring tidal range and summer sea surface, JS and Rust).

## 5. GPU: parity on lavapipe and what to run on the real GPU

The CPU path is the bit-exact reference. Every kernel goes through the GP2 calibration ("Auto
after benchmark"), the same as the first set: a kernel that is slower than the CPU on the
user's card stays on the CPU. On lavapipe the calibration is not stored (software adapter).

| Kernel | Rule 12 (lavapipe, strict) | Worst difference | Other checks |
|---|---|---|---|
| Hydraulic Erosion tile phase | quick and full tier pass | height 1.95e-3 m (4.8e-7 of the range), RMS 6.3e-5 m | drainage outputs bit-equal; stream overlap 0.995-1.000; height sum 1.4e-9 relative |
| Cut Deepen tile phase | pass | height 4.3e-4 m | as above |
| Snow Cover tile phase | pass | height 1.2e-4 m | volume report bit-equal |
| Wind Sand tile phase | pass | height 4.9e-4 m; slip face 6.3e-5 | volume report bit-equal; ripples world-anchored |
| Sun Shadow | pass (4/255, outliers at most 1e-3) | mask 1.0e-3 (set 2); march test 4.9e-3, 0 outliers in 1.85 M values | rule 3b tiles = whole max 0; wall shadow within 1 px |
| Light Bake | pass (4/255) | combined 2.9e-5; shadow 1.0e-3 | passes sum to combined bit for bit; rule 3b max 0 |

Cancel: 0.1 to 27 ms after the cancel (gate 1 s).

**What the user should run on the real GPU** (from `docs/perf/gpu/m5-kernels.md`):

```sh
terrane gpu info
terrane gpu selftest
terrane gpu bench --out ~/terrane-gpu          # full benchmark
terrane gpu bench --quick --out ~/terrane-gpu-quick   # 1024 px only, about 2 minutes
```

Send back `terrane-gpu-report.json`. The new rows are `erosion.hydraulic_erosion@1`,
`erosion.cut_deepen@1`, `aeolian.snow_cover@1`, `aeolian.wind_sand@1`,
`datamaps.sun_shadow@1` and `render.light_bake@1`. Expected: a gain for Snow Cover and Wind Sand,
a small gain or none for the two erosion kernels (the droplet step stays on the CPU and the
heights go back to the CPU before it), an uncertain result for Sun Shadow (0.13x on lavapipe), and
a gain for Light Bake (it uses the horizon scan of Occlusion, 5.31x / 2.32x on the user's cards
in M4). If the benchmark shows long Sun Shadow dispatches, the bands must be smaller (GP8).

## 6. Release package

`tools/agent-env.sh m5final app -- cargo xtask package` at HEAD `ac05a06` (2026-12-25 03:31 to
03:56, load 10-16, `-j 3`, the agent-env default):

| Item | Result |
|---|---|
| Release build of `terrane` and `terrane-app` | 23 min 49 s (warm dependency cache); 24 min 40 s for the whole command; largest process 1.2 GB |
| Archive | `terrane-0.1.0-linux-x86_64.tar.gz`: 31.9 MiB (M4: 30.2 MiB), unpacked 95.9 MiB (M4: 90.7 MiB); needs glibc 2.39 |
| Libraries | both programs link only `libc`, `libm`, `libgcc_s` and the loader |
| Third-party notices | 327 crates; 20 have no licence file in their source (the same 20 as in M4: egui, accesskit and others; a note is written) |

`packaging/test-clean.sh` on a copy of the archive (03:57 to 03:59, and again after the machine restart at 09:45, 62 s): **8 of 8 checks pass** both times:
extract, libs, install, cli-lavapipe, cli-no-vulkan, cli-chroot (746 files), app-lavapipe,
app-no-vulkan. The archive holds the new template and the 101 examples. **The Blender add-on
is not in the archive** (it is only in `tools/blender-addon/` of the repository; section 13).

## 7. Templates, examples and docs

- **Template:** Island with climate (`assets/templates/island-with-climate.terrane`): a 200 km
  mountain island; Climate's rain mask drives Hydraulic Erosion, its snowfall mask drives Snow
  Cover; a third Output writes the climate map. The Templates tab lists 14 entries.
- **Examples (HL24):** one per new node type: `climate.climate`, `climate.weather_state`,
  `form3d.terrain_resynthesis`, `route.road_network`, `water.water_flow` (101 example projects
  in all). The CI step "examples smoke" renders all of them (section 8).
- **Docs:** new `docs/nodes/climate.md`; new sections in `docs/nodes/erosion.md` (HL23),
  `form3d.md` (HL26), `surface.md` (HL27), `route.md` (HL29), `water.md` (HL30);
  `docs/perf/gpu/m5-kernels.md` (GP7, GP8); `tools/blender-addon/README.md` (HL31). Every new
  node and parameter has help text.

## 8. Test results

The full run `cargo xtask ci --all` (quick tier) started at 03:30 at HEAD `ac05a06`. A disk
clean-up at about 09:05 deleted `target/debug/deps` while the run was still going: 45 test binaries
then "could not execute", 38 doc-test sets could not build, the rule-6 child of `terrane-pack-water --test nodes` could not start
again (4 failures that are not code failures), and the steps after "clippy App" did not run. A
machine restart then stopped the run. This check ran every cut part again (09:38 to 12:20, HEAD
`b8f4c9e` and `7a6b543`):

| Step | Passed | Failed | Ignored | Note |
|---|---:|---:|---:|---|
| fmt, names (deny-list), clippy config copies, one wgpu, wgpu-free crates | ok | - | - | full run |
| clippy Headless, clippy App, clippy GPU group, clippy trial GPU kernels, clippy CLI with trial nodes | ok | - | - | `-D warnings` |
| test Headless: targets that ran in the full run | 2203 | 0 | 41 | 103 test binaries and doc-test sets |
| test Headless: the 88 cut or failed targets, run again | 971 | 0 | 7 | after `7a6b543` and one timing rerun (below) |
| test App (`terrane-app`, `terrane-view`) | 203 | 0 | 0 | |
| test GPU group (lavapipe, `--test-threads=1`) | 398 | **1** | 7 | `stream_mask_gpu` (section 13) |
| test trial GPU kernels | 2 | 0 | 0 | |
| test CLI binary (trial nodes) | 10 | 0 | 0 | |
| examples smoke | 101 of 101 | 0 | - | |
| **Total** | **3787** | **1** | **55** | M4 close: 3523 passed |

Failures of the full run before the clean-up, run again:

| Test | Full run | Rerun |
|---|---|---|
| `terrane-pack-basic` `noise::tests::octave_fade_passes_conformance` | rule 11: 839 ns/px (guideline 250), load 12-18 | rule 11 fails again in its set (333 ns/px, load 4-7); alone: passes |
| `terrane-pack-import` `tests::conformance_with_an_svg` | rule 5: 118 ms after the cancel (bound 100) | passes |
| `terrane-pack-life` `tests::check_pack_conformance` | rule 5: 185 and 129 ms (bound 100) | passes (1507 s) |
| `terrane-pack-paint` `tests::conformance_with_strokes_paint_mask` | rule 5: 104 ms; rule 11: 124 ns/px (guideline 100) | passes |
| `terrane-pack-water --test nodes` (4 tests) | rule 6: could not start the deleted test binary | passes (21 tests) |

A real failure found in the rerun and fixed: `terrane-ui-kit --test range_histogram` (2 snapshots):
the verify fix `d8e7a25` makes the value field of a slider 1 px wider, and nobody had blessed the
snapshots again. Re-blessed after a look at the before and after images (`7a6b543`, section 10).

**Package:** `cargo xtask package` passed (section 6). The archive was built at `ac05a06`; the
later commits change only test scripts, goldens, an example picture and the Blender add-on (not in
the archive), so the archive has the code of the final HEAD.

**UI suite** (`tests/ui/_harness/run.sh --tier both`, Xvfb, llvmpipe): at HEAD `7a6b543` (12:21 to 13:49, load 6 to 9): **97 of 98 runs pass** (49
scripts x 2 tiers). `render_sheet` tier B timed out (its wait for the render file) while other agents built and tested
(the same as in the first final run); run again alone: **passes**. The three big scripts
(`viewport_8k`, `viewport_edit_cancel`, `region_build`, under the big-eval lock) passed in both
tiers at 06:54 (HEAD `fdc8fe9`); the later commits change no app code (test scripts, goldens, an
example picture, the add-on and a ui-kit snapshot), so they were not run again while other agents
held the lock. With the earlier runs of this check, every UI script passes in both tiers.

## 9. Names (approved)

**The owner approved these four rows on 2026-12-25** (the owner's reply was "approved"; no
changes). Each row of `docs/names.md` now has the status *approved*, and the strict names check
(`TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names`) passes. `cargo xtask names`
(deny-list) passes.

| Row | Labels | Package |
|---|---|---|
| Climate node labels (new) | Parameter **Season** with Spring, Summer, Autumn, Winter, Whole year; parameters **Grid size**, **Prevailing wind**, **Full rain**, **Full snowfall**, **Day**, **Time of day**, **Map** (Latitude, Wind, Wind from and Seed are reused labels); Wind options **Auto**, **Set direction**; Map options **Rainfall**, **Snowfall**, **Temperature**, **Wind speed**, **Humidity**, **Cloud cover**, **Precipitation**, **Pressure**; outputs **Rainfall**, **Snowfall**, **Temperature**, **Wind speed**, **Wind direction**, **Humidity**, **Cloud cover**, **Rain mask**, **Snowfall mask**, **Map**, **Precipitation**, **Pressure**, **Snow on the ground**; groups **Place**, **Wind**, **Season**, **Masks**, **Map**, **Moment**; statistics `land_share`, `wind_from_deg`, `land_temperature_c`, `land_rain_mask`, `land_snowfall_mask` | N21b |
| Climate template (new) | **Island with climate** (template; file `assets/templates/island-with-climate.terrane`; Output file name `climate`) | N21b |
| Hydraulic Erosion droplet options (new) | Parameter **Droplet flow** with **Independent** and **Discharge and momentum**; parameter **River rounds** | HL23 |
| Live link to Blender (new) | File menu item **Live link to Blender...** (action `file.live_link`); window **Live link to Blender** (panel `live_link`); sections **Watched folder**, **Local socket**, **Status**; switches **Export to a folder**, **Serve a local socket**; rows **Folder**, **Socket** with **Unix socket**, **127.0.0.1**; button **Copy token**; browser title "Live link: choose a folder"; the four status lines; prefs key `live_link`; files `terrane-live.json`, `terrane-live-<n>.height.f32`, `terrane-live-<n>.color.png`, `live-link.json`, `live-link.sock`; hello `TERRANE-LIVE/1 <token>`, frame mark `TLF1`; threads `terrane-live-link`, `terrane-live-accept`; Blender add-on **Terrane Live Link** with tab **Terrane**, settings **Source** (**Watched folder**, **Local socket**), **Folder**, **Connection file**, **Scale**, **Max vertices per side**, buttons **Connect**, **Disconnect**, object and material **Terrane Terrain**, image **Terrane Color** | HL31 |

Already approved and used exactly: the node labels Climate, Weather State (G1), Terrain
Resynthesis, Road Network, Water Flow and the option Per block (HG2). The parameter labels of
HL26, HL27, HL29 and HL30 (for example Patch Size, Smooth Joins, Block size, Detour, Road reuse,
Duration, Roughness) are plain words and not name-gated, as for every other node; the user may
want to look at them. M5 adds no new CLI command or flag name. GP7, GP8, N21a and N21c add no
user-visible name.

**Licence of the Blender add-on (HL31), decided 2026-12-25:** Blender's Python API is GPL, and a
distributed add-on is expected to be GPL-compatible. The owner chose `GPL-3.0-or-later` for
`tools/blender-addon` only; the Terrane app stays all rights reserved. The add-on carries the
licence text and SPDX lines, and the release package ships it.

## 10. Re-blessed goldens

| Golden | Why | Before and after |
|---|---|---|
| `tests/ui/golden/new_template/{a,b}/templates_{dark,light}.png` (4 files, `ac05a06`) | The template Island with climate adds a 14th tile to the Templates tab ("14 of 14 available"); `templates_light` failed in both tiers (2.4 % of the pixels). The editor and viewport goldens of the script are unchanged. | `m5/new-template-golden-before-after.png` (tier B, light) |
| `crates/terrane-ui-kit/tests/snapshots/range_histogram_{dark,light}.png` (2 files, `7a6b543`) | The value field of a slider is 1 px wider since the verify fix `d8e7a25` (2 points of slack), so the track is 1 px shorter; 418 and 423 pixels differed. Nothing else changed. | `m5/range-histogram-snapshot-before-after.webp` (before, after, difference; light and dark) |
| `tests/ui/golden/card_preview/{a,b}/editor_{dark,light}.png` (4 files, `f625415`) | The graph editor is 3 px narrower (1053 against 1056 px) because the inspector of Palette Map is 3 px wider after the M5 inspector width fixes; the size check failed in both tiers. The pixels of the editor are the same: 0.27 to 0.31 % differ by more than 16 levels (rule: 1 %). | `m5/card-preview-golden-before-after.webp` (tier B, light) |

New goldens (no before image): `crates/packs/terrane-pack-erosion/tests/golden/hydraulic_rivers/`
(HL23). No `impl_version` was raised in M5: every new option is off by default and keeps the old
bits (tests: Hydraulic Erosion Independent, Rock Layers default hash). The Water Flow friction fix
changes the results of a node that is new in M5 (impl_version 1, not on `main`).

![Templates tab golden before and after](m5/new-template-golden-before-after.png)

![Card preview golden before and after](m5/card-preview-golden-before-after.webp)

![Range histogram snapshot before, after and difference](m5/range-histogram-snapshot-before-after.webp)

## 11. Screenshots

The app in tier B (Xvfb, llvmpipe, 1600 x 1000), at HEAD `fdc8fe9`, with the scripts
`m5-final-shots-v3.jsonl` and `-v4.jsonl` (scratch; they open each example, view and select the
new node, wait until the viewport is idle and 60 more frames, then take the screenshot). The
live-link screenshots come from the UI script `tests/ui/live_link.jsonl`. WebP copies, 1200 px wide:

| Image | What it shows |
|---|---|
| `m5/m5-final-island-climate-dark.webp` | The template Island with climate, Climate selected, the island in the viewport. |
| `m5/m5-final-island-climate-map-dark.webp`, `-light.webp` | The climate map (Output "climate") draped on the island. |
| `m5/m5-final-climate-dark.webp`, `-light.webp` | The Climate example: the inspector with Season, Place, Wind, Masks. The world is 409.6 km wide, so the relief looks flat at this scale. |
| `m5/m5-final-weather-state-dark.webp` | The Weather State example: Moment (Season, Day, Time of day) and its outputs. |
| `m5/m5-final-terrain-resynthesis-dark.webp` | Terrain Resynthesis of the sample heightmap. |
| `m5/m5-final-road-network-dark.webp` | Road Network: the nine towns and the roads over the hills. |
| `m5/m5-final-water-flow-dark.webp`, `-light.webp` | Water Flow after one hour of rain, water layer on. |
| `m5/m5-final-rock-layers-dark.webp` | Rock Layers with Per block on (block size 400 m). |
| `m5/m5-final-hydraulic-erosion-dark.webp` | Hydraulic Erosion with Droplet flow "Discharge and momentum". |
| `m5/m5-final-live-link-dark.webp`, `-light.webp` | The window Live link to Blender with both switches on. |

I looked at every image. Findings: in the first run the tutorial offer card covered a part of
the viewport (the scripts now click "Not now"), and the Terrain Resynthesis screenshot showed an empty
viewport: the waits for "idle" passed before the new evaluation started (a race in the scratch
script, which waited only 5 frames). With 30 or more frames the mesh shows. Neither is a fault of
the app.

## 12. Images of the packages

![Island with climate, full render](m5/n21b-island-with-climate.png)

| Image | What it shows |
|---|---|
| `m5/n21b-island-with-climate.png` | The template Island with climate, full render: lakes, rivers, snow on the peaks. |
| `m5/n21c-ocean-default.png` | Spring tidal range and summer sea surface, JS and Rust side by side. |
| `m5/hl23-independent-change.png`, `m5/hl23-rivers-change.png` | Change against no droplets: short rills (Independent) against a connected network of wider beds (Discharge and momentum). |
| `m5/hl26-heightmap.png`, `m5/hl26-noise.png`, `m5/hl26-joins.png` | Resynthesis of the sample heightmap and of ridged noise; hard cut against Smooth Joins. |
| `m5/hl27-per-block.png` | Rock Layers, Per block off and on. |
| `m5/hl29-network.png`, `m5/hl29-reuse-before-after.png`, `m5/hl29-graded.png` | The road network of 9 towns; reuse off (57.6 km) against the default (21.2 km); Route Grade on the roads. |
| `m5/hl30-dam-break.png`, `m5/hl30-rain-outputs.png` | Dam break against Ritter; one hour of rain (before the friction fix). |
| `m5/hl31-live-link-dark.png`, `m5/hl31-blender-canyon.png` | The live-link window; the Canyon loaded in Blender by the add-on (Cycles render). |

## 13. Open items and known issues

### Found in the final check

| Finding | Action | Owner |
|---|---|---|
| The example picture `docs/nodes/examples/water.water_flow.png` was older than the Water Flow friction fix (`fe858d1`). | Rendered again (256 px, S 256, CPU); small changes. Fixed in `fdc8fe9`. | Done |
| UI script `settings_performance` failed in both tiers: the six new GPU kernels make the self-test list longer, and Run self-test and Run benchmark are now below the visible part of the Settings window. The page scrolls; the buttons are there. | The script scrolls to the end of the page to check the two buttons and back (`b4920e9`). Passes in tiers A and B. | Done; the shell owner (A11) can decide to put the buttons above the list |
| UI script `card_preview` failed in both tiers: the golden of the graph editor is 1056 px wide, the editor is now 1053 px. The inspector of Palette Map is 3 px wider (307 against 304 px) after the M5 inspector width fixes (`d8e7a25` or `8675ef7`). The pixels of the editor are the same (0.29 % differ, rule 1 %). | Goldens `editor_{dark,light}` blessed again in both tiers (`f625415`; section 10). | Done; the inspector owner can say which row is 3 px wider |
| UI script `render_sheet` failed in the full suite: tier A was killed by the out-of-memory killer (another agent's process used 7.5 GB), tier B timed out (600 s) at a load of 17. | Run again alone: passes in tiers A and B. | Machine load |
| Test `noise::tests::octave_fade_passes_conformance` (terrane-pack-basic) failed rule 11 (speed guideline: 839 ns per pixel against 250) at a load of 12 to 18. | Failed again in the rerun of its set at a load of 4 to 7 (333 ns per pixel). Run alone (load about 4.5): **passes** (14 s). Known since M2.5 (M4 report, section 13); not an M5 change (the noise code did not change in M5). | Machine load |
| **Fixed after M5 (2026-12-25):** GPU test `terrane-cli --test stream_mask_gpu` failed: "the noise did not run on the GPU" (`gpu_jobs` 0). The cause was not the engine's GPU routing. The interim kernel self-test of the CLI (`selftest_kernels`) evaluates the upstream of every node with a kernel at 128 px, and since GP7 Hydraulic Erosion has a kernel, so the erosion is self-tested too. Below the S of a Global node the levels run at S whatever the request size, so the self-test's plan at 128 px and the request's plan at 256 px have the same steps. The request took them from the cache (GPU-tagged, made by the strict GPU run of the self-test): its result came from the GPU, but it ran no GPU job, so `gpu_jobs` was 0. In M4 the erosion had no kernel, the request computed its own noise on the GPU and the test passed. The engine follows rule 30 as designed: the inputs of `prepare` run on the CPU, the tile-phase inputs on the GPU. | Fixed by honest reporting, not by more work: the eval report counts `gpu_cache_hits` (cache hits of steps planned on the GPU, whose value a GPU kernel made; the backend is part of the cache key), and `terrane eval` prints it next to `gpu_jobs` (still the GPU jobs this request ran). `stream_mask_gpu` checks `gpu_jobs + gpu_cache_hits > 0` and the GPU backend; the CPU and GPU stream masks stay bit-equal. New check in `gpu_software_strict_png_within_tolerance`: a request at the self-test size runs no GPU job and counts its GPU cache hits (it fails without the count). A first fix cleared the cache after the self-test; the review measured that it doubled the HR8 GPU eval at 256 px (24-26 s to 48-50 s, the S-level erosion ran twice), so it was replaced. With the count, the HR8 GPU eval takes 19 s (load 6; `gpu_cache_hits` 1, `gpu_jobs` 0) and the flow EXR is byte-equal to the CPU run and to the run before the change. | GP7 with E1 (engine) |
| `terrane-ui-kit --test range_histogram` failed: the snapshots were older than the verify fix `d8e7a25`. | Re-blessed after a look (`7a6b543`; section 10). | Done |
| A disk clean-up deleted `target/debug/deps` during the full CI run, and a machine restart stopped the final check (section 8). Commit `b8f4c9e` (live-link add-on checks) came from a verifier after the restart. | All cut parts run again (section 8). | Lead (disk clean-up rules) |
| The debug app (`target-app/debug`) was deleted two times by another process while the UI suite ran (exit 127 for 82 of 98 runs). | The suite was run again after a new build. | Lead (disk clean-up rules) |
| After Discard changes, a project with a much larger world (Island with climate, 204.8 km, after an 8 km example) opened with the old camera: the viewport showed a close view of the sea. Seen once, in a scratch script; opened from the Templates tab, the camera frames the world. | Not fixed; to check. | Viewport (V-packages) |
| The Blender add-on (`tools/blender-addon/`) was not in the release archive. | Fixed for 1.0.0: the licence is decided (GPL-3.0-or-later, section 9) and `cargo xtask package` ships the add-on zip. | HL31, D1 |
| Water Flow example at 256 px, S 256, 3600 s of rain: 61.4 s on the CPU (load about 13). The HL30 table gives 4.0 s for S 256 and 1800 s before the friction fix. The implicit friction may take more steps. | Not fixed; measure again on a quiet machine with the figures (open item). | HL30 |

### Open items of the definition of done

| Item | Who | Package |
|---|---|---|
| Done 2026-12-25: the licence of the Blender add-on is GPL-3.0-or-later (section 9). The four name rows were approved on 2026-12-25. | User | HL31 |
| Run the GPU benchmark on the real cards (section 5) and send the report. | User | GP7, GP8 |
| Run the manual Blender check with a desktop Blender (`tools/blender-addon/README.md`, "Manual check"). | User | HL31 |
| Make the Water Flow figures and numbers again after the friction fix (`hl30-resolutions.png`, `hl30-rain-outputs.png`, the example picture `docs/nodes/examples/water.water_flow.png`, the speed table). The example picture is done (`fdc8fe9`); the two figures and the speed table are still old. | HL30 owner | HL30 |
| The climate nodes do not use the ocean (N21c) yet: an option "ocean" (off by default) and outputs for tidal range, sea temperature and currents need names and the harness. | N21b, N21c owners | N21c |

### Known issues of the M5 packages

| Issue | Owner |
|---|---|
| Climate conformance takes about 500 model years (17 to 63 min per group here); it runs as four ignored tests, not in the quick suite. | N21b, E7 (testkit) |
| Season and Map of Climate are `prepare` parameters: a change runs the model year again. | N21b (a contract field or a cheap second node; needs a name) |
| Rain shadow is weak on a round island (about 10 % more rain on the windward half): a property of the kernel at grid 100. | N21a |
| The climate depends a little on S (the model is chaotic); rule 4 is skipped. | N21b |
| Wind into Wind Sand is a manual step (`wind_from_deg` into Wind from). | N21b, N13 |
| Node warnings do not reach the `notices` of `terrane build` (they show in `terrane eval` and the app). | B2 (build driver) |
| The ERA5 attribution is in the code, the node help and the docs, but not in `THIRD-PARTY.md` (generated by xtask). | D1 (xtask package) |
| The tide solver and the ocean steps run on one thread (36 s at grid 400). | N21c |
| GPU speed on a real GPU is not known for the six new kernels; Sun Shadow is 0.13x on lavapipe. | User run, GP7, GP8 |
| The erosion kernels send the heights back to the CPU before every droplet step. | GP7 |
| `cargo test -p terrane-pack-erosion` takes about 65 min in debug on 4 cores. | N11, E7 |
| Terrain Resynthesis: views coarser and finer than S can show other arrangements (the supersampled `prepare` input; rule 4 only as a structural test). Proposed fix: an additive NodeSpec flag "prepare input without supersample". | HL26, node contract owner |
| Terrain Resynthesis: Smooth Joins cost 4-5x the hard cut; inputs with long straight creases show broken creases. | HL26 |
| River droplets: the maps live only inside one request; meanders stay small; the river share of the load leaves the tile phase (volume not kept, Independent keeps it); the constants are our own tuning. | HL23 |
| Rock Layers Per block: rule 4 margin for `hardness` is small (1.99 % against 2 %). | HL27 |
| Road Network: roads follow the 8-neighbour cells (they wind a little); a small town can get two short roads to one main road. | HL29 |
| Water Flow: run time grows with about S cubed; the 4096 maximum and 2 GB are estimates; no GPU kernel yet. | HL30 |
| Live link: handshakes run on the accept thread (clients admitted one at a time); `write_file_atomic` (core) follows a symbolic link at its temporary name; a short umask window of the Unix socket in the config-folder fallback. | HL31, E5 (core IO) |
| The add-on rebuilds the colour image on each frame (slow at 4096). | HL31 |

The known issues of the M4 report (section 13) that M5 did not touch stay open (memory above
the budget for real chains, no complete 256K build, the 8K budget check, template cards with an
icon, two "Build cancelled" toasts).

## 14. What is next

1. Done: the licence of the Blender add-on is GPL-3.0-or-later (decided 2026-12-25, section 9). The names of section 9 were
   approved on 2026-12-25.
2. The user runs `terrane gpu bench` on the two real cards (section 5) and the manual Blender
   check; the team reads the report and keeps or tunes the six kernels.
3. Done after M5: the GPU test `stream_mask_gpu` passes again (`terrane eval` counts GPU work taken
   from the cache as `gpu_cache_hits`; section 13).
4. The HL30 owner makes the Water Flow figures again after the friction fix.
5. M5 is merged into `main` by PR #22 (2026-12-25), after the owner approved the names.
6. Later (proposals, not planned packages): the ocean option of the Climate node; a cheap
   season pick for Climate; the NodeSpec flag for Terrain Resynthesis; a GPU kernel for Water
   Flow.

## 15. Commands

```sh
cargo xtask ci --all                                           # every crate, quick tier
tests/ui/_harness/run.sh --tier both                           # every UI script
tools/agent-env.sh <you> app -- cargo xtask package            # release build + tar.gz
packaging/test-clean.sh target-app/package/terrane-0.1.0-linux-x86_64.tar.gz
tools/agent-env.sh <you> headless -- cargo test -p terrane-climate       # JS comparison included
TERRANE_RULE6_TIMEOUT_S=3600 tools/agent-env.sh <you> headless -- cargo test --release \
  -p terrane-nodes-climate --lib conformance_climate -- --ignored        # Climate conformance
tools/agent-env.sh <you> gpu -- cargo test -p terrane-gpu-kernels --test erosion_tile_parity \
  --test snow_parity --test sand_parity --test sun_shadow_parity --test bake_parity -- --test-threads=1
TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names
```
