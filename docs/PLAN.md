# Terrane: build plan (M0 to M5 are built and merged)

## Status on 2026-12-25

| Milestone | Title | State | Merged | Report |
|---|---|---|---|---|
| Plan | Plan page (P0) | **Done** | PR #1, merge 1cc5373, 2026-12-18 | [`plan.html`](plan.html) |
| M0 | Engine and contract | **Built and merged** | PR #1 (merge 1cc5373, 2026-12-18) and PR #2 (merge e4dd54b, 2026-12-19) | [`dev/m0-report.md`](dev/m0-report.md) |
| M1 | App shell | **Built and merged** | PR #3, merge 6d5d571, 2026-12-19 | [`dev/m1-report.md`](dev/m1-report.md) |
| M2 | Node packs and tools | **Built and merged** | PR #4, merge 47b611b, 2026-12-20 | [`dev/m2-report.md`](dev/m2-report.md) |
| M2.5 | Refinements (approved ideas of 2026-12-20) | **Built and merged** | PR #5, merge 5dcad3b, 2026-12-21 | [`dev/m25-report.md`](dev/m25-report.md) |
| M3 | Build, render, polish | **Built and merged** | PR #7, merge 9c0c74f, 2026-12-23 | [`dev/m3-report.md`](dev/m3-report.md) |
| M4 | Proof and delivery | **Built and merged** | PRs #9 to #18 (first merge f2aa12e, 2026-12-23; last merge 995faad, PR #18, 2026-12-24) | [`dev/m4-report.md`](dev/m4-report.md) |
| M5 | End phase: climate pack and GPU second set | **Built and merged** | PR #22, 2026-12-25 (branch `claude/m5-build`) | [`dev/m5-report.md`](dev/m5-report.md) |

- **M0** (22 packages, the gate G1 included): exit check `cargo xtask ci --full` 901 passed, 0 failed; ThreadSanitizer 0 reports. The node contract and GPU contract part A are frozen. The user approved all names on 2026-12-18 (gate G1).
- **M1** (13 packages, GP1b and the deferred light rows of Q1a included): 1465 tests passed; 28 of 28 UI script runs ok.
- **M2** (26 packages): 74 nodes in 19 packs (N01-N19), V2, A8, A10, GP2, GP3, GP4a, GP4b. `cargo xtask ci --all`: 2272 passed, 0 failed, 17 ignored. Full-tier conformance: 19 of 19 packs. Rule 12 GPU parity: 3 of 3 kernels on lavapipe. N14 (ice) is in the reduced v1 form of 3.14, not cut. Known issues: section 9 of the M2 report. At the merge the lead fixed the River Channel floodplain seams (review idea R1, River Channel `impl_version` 2).
- **M2.5** (16 packages: HG2, HR2-HR14, HA1, HA2): 84 nodes in 19 packs (10 new nodes and many new options). `cargo xtask ci --all` after the clean-code work: 2571 passed, 0 failed, 30 ignored. Full-tier conformance: 30 of 30 tests in 6 packs. Rule 12 GPU parity of the noise kernel: 3 of 3. The user approved all names on 2026-12-21 (gate HG2); the strict names check passes. Also merged with M2.5 (not packages): the Topographic display mode of the viewport (`dev/handoff/topographic.md`), one fixed colour per class for class maps (commit d60f61b), and a clean-code refactor of every crate with no change of results ([`dev/cleanup-report.md`](dev/cleanup-report.md)). Known issues: section 9 of the [M2.5 report](dev/m25-report.md). The old `viewport_presets_golden` UI goldens still show the removed box walls (the re-bless waits for the user). The UI scripts `open_fixture` and `verify_app_e2e` expect `trial.blur` first in the search.
- **M3 merged (PR #7, merge 9c0c74f, 2026-12-23).** 32 packages: the build pipeline (B2, B3, B4, A9), light and rendering (L2, N20), the GPU work (GP5, GP6), the shell polish (A11) and the ideas HL1-HL22 and HL28. 96 nodes in 20 packs (the new pack is `render`). A project builds to files from the CLI (`terrane build`) and from the Build tab: PNG, TIFF, EXR, RAW, WebP, tile sets, splat maps, normal maps, OBJ, PLY and GLB meshes. `cargo xtask ci --all` (quick tier): 3212 passed, 4 failed, 44 ignored; the 4 failures pass when run again (3 timing bounds under machine load, 1 test race fixed in da7fa19). Full-tier conformance: 34 of 34 tests in 7 packs. Rule 12 on lavapipe: 4 of 4 (noise 3, horizon scan 1). UI scripts: 62 of 64 runs pass after one rerun (`viewport_presets_golden` fails on its old goldens, as in M2.5). No `impl_version` was raised; no golden was re-blessed with a changed image. The user approved the 7 proposed M3 name rows on 2026-12-23 (commit 8ced94e); the strict names check passes. Open items and known issues: section 10 of the [M3 report](dev/m3-report.md); the largest are memory above the budget for real chains (the alpine chain does not build at 4096 on this machine), a time estimate 2x to 25x too low, and GPU items that need a real GPU.
- **M4 merged (PRs #9 to #18, 2026-12-23 and 2026-12-24).** 10 packages: measured estimates (Q1b), scale verification (Q2), templates and the feature status file (D3), the end-to-end UI suite (Q3), the visual review (R1), the Linux package and README (D1), the explainer and demo video (D2), the Tempestarium export (X1) and the ideas HL24 (example graph per node) and HL25 (USD scene export). Still 96 nodes in 20 packs; M4 adds no node type. Side features that the user asked for during M4 (not plan packages): viewport layers (the 3D preview drapes the colour Output on the height Output; layer switches Alt+1 ... Alt+7), a neutral grey base mesh, no skirt walls under the terrain mesh, a contour casing (a light casing on both sides of each contour line, so it reads on the coloured drape), a guided tutorial (Help > Tutorials..., three lessons), Import heightmap (File > Import heightmap..., Ctrl+Shift+I) with the Refine chips (Blur, Surface Style, Hydraulic Erosion, Thermal Erosion, Palette Map), and Generate heightmap (File > Generate heightmap..., five kinds). Also: the Build tab fix and the first test on real GPUs (GTX 1060, AMD Radeon iGPU; measured speed-ups in section 2.10). Closing check (2026-12-24, HEAD acbdac2): `cargo xtask ci --all` (quick tier) 3523 passed, 0 failed, 46 ignored; the three 8K UI scripts pass in tiers A and B (6 of 6). Final check before it: UI scripts 96 of 96 runs in tiers A and B; package checks 8 of 8. The user signed off the R1 review sheets and approved all M4 names (`dev/m4/names-approval.md`); the strict names check passes. Not fully as planned (details in the `statusNote` of each package): the Q1b 8K budget check failed (Mountain Range at 8192 killed at 11.66 GiB) and all Q1b and Q2 numbers were taken under load; Q2 did not prove a complete 256K build or the heavy chains at 4096 and above; the X1 Output preset (the Tempestarium layout of the Output node) came later, in gap round 2 (ffd53f0), and the files are not checked in Tempestarium itself; D1 is not tested on a real desktop or a real GPU. PR #18 ("M4 Done: closing checks, names, plan", merge 995faad, 2026-12-24 10:43 UTC) merged the closing check, the names fix and the closing docs. Open items and known issues: section 13 of the [M4 report](dev/m4-report.md).
- **M5 merged (PR #22, 2026-12-25).** 11 packages, built on branch `claude/m5-build`: the climate kernel (N21a, a port of the user's Tempestarium model), the climate pack (N21b: Climate, Weather State, template Island with climate), ocean and tides in the kernel (N21c), the second GPU set (GP7: erosion tile phase, snow, sand; GP8: light bake, sun shadow) and the ideas HL23 (river droplets), HL26 (Terrain Resynthesis), HL27 (Rock Layers Per block), HL29 (Road Network), HL30 (Water Flow) and HL31 (Live link to Blender). 101 nodes in 21 packs (5 new nodes, new pack `climate`). The climate kernel agrees with the JavaScript model within 2.8e-4 (tolerance 0.01); the six GPU kernels pass rule 12 on lavapipe in the quick and the full tier. Final check on 2026-12-25: cargo xtask ci --all (quick tier, the parts cut by a disk clean-up run again) 3787 passed, 1 failed (GPU test stream_mask_gpu, open), 55 ignored; UI suite passes in tiers A and B; release package and clean-environment test (8 of 8) pass. Not fully as planned: N21c is in the kernel only (the Climate node does not use the ocean yet); the Water Flow figures date from before the friction fix; the GPU speed and the Blender window check need the user. The user approved the four M5 name rows on 2026-12-25 (Climate node labels, Climate template, Hydraulic Erosion droplet options, Live link to Blender); the strict names check passes. Before the merge, `claude/m5-build` took in `main` with PRs #19 to #21 (sea fix, Generate heightmap kinds, guide lessons 4 and 5). Open items and known issues: section 13 of the [M5 report](dev/m5-report.md).
- **Map styles (after M5, 2026-12-25).** The owner's request of 2026-12-24: one-click map looks Natural, Old map and Inverse grey, Export color image, and two nodes, Relief Shade (`render.relief_shade`) and Value Lines (`carto.value_lines`): 103 nodes in 21 packs. Names approved by the owner on 2026-12-25. Details: [`dev/map-styles/README.md`](dev/map-styles/README.md).
- **Not fully as planned** (details in the `statusNote` of each package in the JSON): N14 reduced v1 form; N12 routes an unguided river along the main drainage stem and does not carve streams; N15 Mask Collector has six fixed Masks inputs (not variadic); GP4a checked the 4096 tiled build in its nearest form (no build driver before B4); Q1a measured the light kernels later (Q1a-light, M1); P0 is `docs/plan.html`, not `docs/plan/index.html`. M2.5: each package lists its deviations in its `statusNote` (for example, HR7 fades octaves between 1 px and 2 px, not 2 px and 4 px; HR6 adds a Scale parameter to Landform Classes; HA2 lets Ctrl - zoom the graph). M3: each package lists its deviations in its `statusNote` (for example, A9 draws the build region on its own area map; N20 Camera View bakes inside Render; HL14 nodes carry heights only; HL7 uses the paper only, the licence of its reference shader stays unconfirmed).
- **What is next:** the user runs `terrane gpu bench` on the real cards (`perf/gpu/m5-kernels.md`). The GPU test `stream_mask_gpu`, open at the M5 merge, passes again (section 13 of the M5 report). Changes reach `main` only by merged pull requests (user rule of 2026-12-22, "merge only"). The plan has no milestone after M5. The Blender add-on is under GPL-3.0-or-later (decided by the user on 2026-12-25); the rest of Terrane stays proprietary.
- Measured numbers so far: `docs/perf/m0` (Q1a, Q1a-light) and `docs/perf/final` (Q1b: builds, node costs, 64K/256K projections, the 8K budget check, on the shared 4-core dev machine). Every other time, memory size and frame rate in this plan is an estimate.

Terrane is an original native Linux desktop app for procedural terrain design: Rust (cargo 1.97), eframe/egui with the wgpu backend, a wgpu 3D viewport, multithreaded CPU evaluation (rayon) for every node (section 2.9), and optional GPU compute kernels (wgpu compute shaders) for selected nodes (section 2.10). Every run time, memory size and frame rate in this plan is an estimate unless it names a measurement. Package Q1a measured the core and light kernels after M0 and M1 (`docs/perf/m0`); Q1b replaces the other estimates with measurements.

This revision answers the two critics. The answers are listed one by one in section 11. The largest changes are:

1. Every node pack is its own crate, and every large UI panel is its own crate. Each agent works in its own git worktree with its own build directory.
2. The node contract is frozen only after a trial package (E1b) has run one node of every kind through the real evaluator, tiled and direct.
3. The contract gained: node actions, declared input regions, pixel alignment, per-input halos, refine levels for simulations, and open mask keys.
4. Every request above 4096 px is evaluated in tiles, the preview included. The tile store moved to milestone M0.
5. Simulations keep one fixed layout across preview resolutions ("stable layout").
6. Node names that the critics flagged were changed, a deny-list test was added, and the user's name approval is a gate before any pack starts.

**Change of 2026-12-18.** The user asked for GPU support and multithread support. Section 2.9 (multithreading) and section 2.10 (GPU compute) are new, 15 work packages were added, and the places that said "no GPU compute" were changed. Two critics reviewed the addition; their findings and the answers are at the end of section 11. The development machine has no GPU, so GPU kernels are tested for correct results on software Vulkan only and every GPU speed number is an estimate.

**Change of 2026-12-20.** M0, M1 and M2 are built and merged. The user read the clean-room review of the free tool Hesiod (`docs/research/hesiod-review.md`) and approved all its ideas. A new milestone **M2.5 (Refinements)** comes before M3, with 16 packages (HG2, HR2-HR14, HA1, HA2). The 31 later ideas are packages HL1-HL31 in M3, M4 and M5. The details, the ID mapping and the clean-room rule are in section 11, "Change of 2026-12-20".

## 0. Design choices that were in conflict, and which one won

| # | Conflict | Choice | Why |
|---|---|---|---|
| 1 | Crate layout | `terrane-color`, `terrane-core`, `terrane-testkit`, `terrane-light`, one crate per node pack under `crates/packs/`, thin `terrane-nodes`, `terrane-view`, `terrane-ui-kit`, `terrane-app-core`, one crate per panel under `crates/panels/`, `terrane-cli`, `terrane-app`, `xtask` | A half-written file in one pack or panel cannot break another agent's build. `terrane-sim` is dropped: each pack holds its own simulation kernels |
| 2 | Shared kernels | Generic kernels exist once, in `terrane-core::ops`. Packs never depend on each other | One implementation, one set of tests |
| 3 | Node contract | One contract (section 2.3): static `NodeSpec`; localities `Pointwise`, `Halo`, `Pull`, `Global`, `Vector`; Global nodes have `prepare` and a tile-phase `eval` | Smallest contract that serves every design |
| 4 | Tile seams | Exact halo evaluation. No overlap-add blending | Blending hides errors |
| 5 | Build tile size | 2048 core pixels (1024 and 4096 selectable). 256K = 16,384 tiles | Lower padding overhead for large halos |
| 6 | Tile order and intermediates | Row-major sweep. Only nodes that need it are stored as aligned tiles (section 2.5); all other chains are computed in memory per padded tile | Keeps scratch I/O small |
| 7 | Compression | Scratch: byte-shuffle + lz4_flex. Build layers: byte-shuffle + zstd 3, or u16 + zstd | Speed for scratch, size for output |
| 8 | Vector data | Data kind `Paths`, port kind `Path`, world metres | Metres match every other parameter |
| 9 | Colour field | 4 channels, linear Rec.709 RGBA. f32 in nodes; stored as 16-bit float in the cache above 4096 | Alpha is needed; halves cache memory |
| 10 | Simulation mask bundle | Data kind `Masks` (`MaskSet`) with fixed keys plus open `user.` keys | Required feature; species masks need open keys |
| 11 | Paint storage | Analytic stroke list; raster bake only by the node action "Flatten strokes" | Sharp at any resolution |
| 12 | Stack membership | Derived from `NodeSpec.primary` | One source of truth |
| 13 | Viewport tools | Driven by param kinds (`Transform2D`, `Transform3D`, `Paths`, `Paint`, `Region`) | Node authors write no UI code |
| 14 | Node-specific commands | `NodeSpec.actions` + `Node::run_action`; the inspector shows them as buttons | No pack edits app files; no app file names a pack |
| 15 | Viewport mesh | CDLOD in `terrane-view` | Handles the software-adapter triangle budget |
| 16 | wgpu dependency | Declared once in `[workspace.dependencies]` at the version egui-wgpu 0.38 uses; checked by `cargo tree -d` in CI | One wgpu |
| 17 | Widgets | Gradient editor, curve editor, layer list, table editor in `terrane-ui-kit` | One owner per file |
| 18 | Testkit | Own crate, dev-dependency only | Keeps test code out of core |
| 19 | Release profile | `panic = "unwind"` | A panicking node becomes a node error |
| 20 | Glacier and GI renderer | v1-reduced, scheduled last, first on the cut list | Complete designs exist |
| 21 | Mesh import formats | OBJ, glTF/GLB, STL. No FBX | Small readers |
| 22 | Golden compare | UI: ImageMagick `compare -metric AE -fuzz 2%`, pass under 0.5 %. Nodes: 16-bit PNG, tolerance 2/65535. `TERRANE_BLESS=1` | One rule each |
| 23 | Coarse resolution name | **context resolution G** (`profile.context_res`, default 4096, max 8192) | One concept |
| 24 | Camera render and SVG export | Node actions that write files. They are not node outputs | A camera image is not a world-grid field, so the conformance rules do not apply to it |
| 25 | Dirty-rectangle repaint while painting | Later. v1 re-evaluates at 256-512 px during a stroke | Not on the critical path |
| 26 | Where node work runs | Every node has a CPU kernel, which is the reference. A node may also have a GPU kernel (WGSL compute through wgpu). The backend is chosen in the planning step; any GPU error falls back to the CPU (2.10) | The user asked for GPU support; the dev machine has no GPU, so the CPU path must always work |
| 27 | GPU hook and the contract freeze | A side registry by `type_id`; `Node` and `NodeSpec` do not change; packs hold no GPU code. The engine side freezes with the contract in E1b. The kernel-side traits stay a draft until a Global-node kernel and a far-field kernel have merged | The trial runs only two kinds of kernel; no pack uses the kernel traits, so they can freeze later |
| 28 | GPU data and device | Fields are storage buffers, not textures. Compute has its own device on the viewport's adapter | No optional wgpu feature needed; validation errors stay apart. It does not protect against a GPU reset |
| 29 | Thread model | One pool per process, jobs run as a dependency graph, fixed 32-row bands, ordered reduction, GPU work on one lane thread (2.9) | No over-subscription; on the CPU path results do not depend on the thread count |
| 30 | Backend choice against stable results | The backend of a node is fixed per preview session or per build from static inputs, never from the thread count or the request size. `prepare` and every context pass always run on the CPU | The preview must not shift between rungs; rivers and lakes must be equal on every machine |

## 1. Goals and non-goals

**Goals for v1**
1. A native Linux x86_64 app with toolbar + sidebar + inspector, following the Apple Human Interface Guidelines in layout and behaviour, custom light and dark theme, full keyboard access.
2. Terrain from an imported heightmap or generated in the app, through one node graph that is also shown as stacks.
3. Every item in the user's feature list has a node, a tool or an honest status (section 7).
4. One evaluation path serves the preview (256 to 8192), region builds and tiled builds to 262,144 x 262,144.
5. A headless core and CLI, so AI agents can build and test without a GPU (lavapipe + Xvfb). GPU kernels are tested for correctness on the same software adapter.
6. A data-driven node contract, frozen after a trial, so 20 node packs can be written in parallel.
7. Delivery: tar.gz package, README, HTML explainer with diagrams, demo video recorded from the real app.
8. Multithreading as a described feature: all cores are used inside nodes, between graph branches and between tiles; thread count and low-priority settings; on the CPU path results do not depend on the thread count (section 2.9).
9. GPU compute through wgpu compute shaders for a first set of nodes (Noise, Blur, Thermal Erosion tile phase, Occlusion), with a choice fixed per session or build, CPU fallback, a self-test on the user's adapter and a benchmark command for the user's GPU machine (section 2.10).

**Non-goals for v1**
- No GPU-only node: every node has a CPU kernel and works without a GPU. No vendor-specific GPU API and no multi-GPU. No GPU kernels in v1 for `prepare` of any simulation, flow routing, priority-flood, droplet erosion or the camera renderer (section 2.10 says why).
- No speed promise for the GPU path: it cannot be measured on the development machine.
- No names or node names of existing terrain products.
- No true 3D geometry: the heightfield is 2.5D and stores no overhangs.
- No spherical topology, multi-sheet worlds, subgraphs, shortcut editor, translation, pen pressure, FBX, path tracing.
- No satellite-derived palette data.
- No complete 256K build on the development machine.
- macOS and Windows are not targets.

## 2. Architecture

### 2.1 Workspace

```
Cargo.toml  Cargo.lock  rust-toolchain.toml  clippy.toml  .cargo/config.toml
crates/terrane-color/        leaf: Oklab maths, Gradient, Palette, Library, generator, k-means
crates/terrane-core/         headless engine (depends on terrane-color)
  src/ field region world data paths points maskset params spec node ctx registry error graph variation paint
       gpu/{mod,types,registry,cost,wgsl}.rs  gpu/wgsl/{hash,cell,common}.wgsl   (GPU hook: types and shared WGSL text, no wgpu)
       ops/{hash,fmath,resample,pyramid,blur,gradient,distance,sdf,curve,smooth,raster,scatter,volume,par}.rs
       ops/flow/{priority_flood,flats,routing,streams}.rs
       noise/{value,gradient,simplex,cellular,fbm,warp}.rs
       eval/{engine,cache,budget,request,global,levels,fuse,mask_blend,resample_adapter,preview,tiled,threads,sched,exec,backend,cost}.rs
       io/{common,image_in,image_out,raw,mesh_in,mesh_out,points_out,tiles_out,manifest}.rs
       tile/{store,codec,pyramid}.rs
       build/{profile,plan,driver,journal,estimate,export}.rs
       project/{format,migrate,resources}.rs
crates/terrane-testkit/      conformance harness, goldens, seam metrics, CPU hillshade PNG
crates/terrane-light/        CPU lighting: max pyramid, horizon scan, sun sweep, sky, bake, camera render, picking
crates/packs/terrane-pack-<name>/   one crate per pack: nodes + its own simulation kernels + tests + benches
crates/packs/terrane-pack-trial/    trial and fixture nodes (feature `trial-nodes`)
crates/terrane-nodes/        thin: calls each pack's `register`
crates/terrane-view/         wgpu viewport renderer, no egui
crates/terrane-gpu/          GPU compute runtime: adapter, capabilities, executor, buffer pool, readback, self-test, calibration (wgpu, no egui)
crates/terrane-gpu-kernels/  GPU kernels and WGSL files, attached to nodes by type_id (depends on core and light, no wgpu)
crates/terrane-testkit-gpu/  conformance rule 12 (GPU parity), fault-injecting executor; dev-dependency only
crates/terrane-ui-kit/       theme tokens, fonts, icons, widgets, HitRegistry (egui only)
crates/terrane-app-core/     AppState, Action, Edit, undo, Panel trait, engine bridge, automation (egui only, no wgpu)
crates/panels/terrane-panel-<name>/  graph, stack, inspector, sidebar, viewport, colors, build, shell (egui only)
crates/terrane-cli/          headless eval, build, plan, bench, render, palette, gpu (info, selftest, bench); cargo feature `gpu` (default on) links terrane-gpu
crates/terrane-app/          binary: eframe host, kittest host, render bridge, panel registration
xtask/                       cargo xtask ci | golden | package | explainer | video | bench
assets/{fonts,icons,templates,palettes}/  docs/  tests/{ui,golden,fixtures}/  tools/  requests/
```

Dependency order: `color -> core -> {testkit, light} -> packs -> nodes -> {cli, app}`; `gpu` depends on core and wgpu; `gpu-kernels` depends on core and light (no wgpu; its tests dev-depend on `gpu`, `testkit-gpu` and the one pack under test); `testkit-gpu` depends on testkit and `gpu`; `app` links `gpu` and `gpu-kernels`, and `cli` links them behind its feature `gpu`; CI checks with `cargo tree -e normal` that core, light, `gpu-kernels` and every pack have no wgpu; `view` depends on core and color; `ui-kit` on egui and color; `app-core` on core and ui-kit; panels on app-core; `app` on everything. Packs depend only on core, color and (two packs) light. Panels never depend on wgpu: the viewport panel draws through a `ViewportBackend` trait that `terrane-app` implements.

**Rules for parallel agents**
- Each agent has its own git worktree and its own `CARGO_TARGET_DIR` (set by `tools/agent-env.sh <package>`). A headless target (core + one pack) is estimated at 1-2 GB, an egui-only panel target at 2-3 GB. The directory is deleted when the package is merged. At most 8 agent targets exist at once and at most 4 agents compile at once.
- One shared target, `target-app/`, is used for crates that link wgpu (`terrane-view`, `terrane-app`). It is taken by one agent at a time through a file lock in `tools/agent-env.sh`. A second shared target with its own lock, `target-gpu/`, serves only `-p terrane-gpu -p terrane-gpu-kernels -p terrane-testkit-gpu` runs and the full CLI build (I0, GP6). wgpu therefore compiles in both shared targets (estimated 3-4 GB each; the E0a spike reports the real size). CLI packages build `terrane-cli --no-default-features` in their own small targets.
- **Integrator role (package I0, standing through all milestones).** After E0a and A1 hand over, only the integrator edits: all `Cargo.toml` files, `Cargo.lock`, `terrane-nodes/src/lib.rs`, the panel registration list in `terrane-app`, and `action.rs`, `edits.rs`, `menus.rs`, `keymap.rs` in `terrane-app-core`. Other agents ask through a small file `requests/<package>.toml` (new dependency, new Action, menu entry, key binding). The integrator applies requests one at a time, merges finished worktrees and runs the full CI tier.
- Module lists (`lib.rs`, `mod.rs`) are written in full by E0a with stub modules. Owners fill module bodies; they never edit the lists. E0a also declares every bench target and dev-dependency named in this plan, with an empty stub file per bench.
- Dev profile: `[profile.dev] opt-level = 1, debug = "line-tables-only"`; `[profile.dev.package."*"] opt-level = 2`; `terrane-core`, `terrane-light`, `terrane-color` and every pack crate at `opt-level = 3` with debug assertions on. Release: `lto = "thin"`, `codegen-units = 4`, `panic = "unwind"`.
- Maths that affects results uses `ops::fmath` (wrappers over `libm`). `clippy.toml` disallows `f32::sin/cos/exp/powf/mul_add` and the f64 forms in core, light and packs.
- **Merge only** (user rule, 2026-12-22): changes reach `main` only by merged pull requests. No agent commits or pushes to `main` directly.
- CI exists from E0a: `cargo xtask ci` (quick tier: fmt, clippy `-D warnings`, tests of changed crates, `cargo tree -d` wgpu check, name deny-list) and `cargo xtask ci --full` (release profile, all crates, registry-wide conformance, full parameter sets; run by the integrator at merges and nightly).

Crates (versions seen on crates.io on 2026-12-17): eframe/egui/egui-wgpu/egui_extras/egui_kittest 0.38.1, rayon 1.12, glam 0.34, bytemuck 1.25, blake3 1.8, serde 1, serde_json 1, image 0.25, png 0.18, tiff 0.11, exr 1.74, zstd 0.14, lz4_flex 0.14, tobj 4.0, gltf 1.4, stl_io 0.11, kurbo 0.13, crossbeam-channel 0.5, thiserror 2, clap 4.6, libm, half, ab_glyph, criterion 0.8, proptest. `zbus` 5.19 (XDG portal) for the file dialogs of the desktop.

### 2.2 Data model (terrane-core)

```rust
pub struct Region { pub origin: DVec2, pub px: f64, pub w: u32, pub h: u32 }   // world metres, f64
pub struct WorldInfo { pub rect: DRect, pub height_range: (f32,f32), pub sea_level: f32, pub seed: u64 }
pub enum FieldKind { Height, Mask, Scalar, Vector2, Color }                     // channels 1,1,1,2,4
pub struct Field { pub kind: FieldKind, pub region: Region, pub channels: u8, pub unit: Unit, data: AlignedVec<f32> }
pub enum Data { Field(Arc<Field>), Paths(Arc<PathSet>), Points(Arc<PointSet>), Masks(Arc<MaskSet>) }
pub enum PortKind { Height, Mask, Scalar, Vector2, Color, Path, Points, Masks }

pub struct PathSet { pub paths: Vec<PathCurve> }
pub struct PathCurve { pub knots: Vec<Knot>, pub closed: bool, pub kind: CurveKind }
pub struct Knot { pub pos: DVec2, pub handle_in: DVec2, pub handle_out: DVec2, pub elevation: Option<f32>,
                  pub width: f32, pub strength: f32, pub corner: bool, pub attrs: [f32;4] }
pub struct PointSet { pub pos: Vec<[f64;2]>, pub z: Vec<f32>, pub scale: Vec<f32>, pub yaw: Vec<f32>,
                      pub class: Vec<u16>, pub color: Vec<[u8;4]> }
pub struct MaskSet { pub maps: BTreeMap<Cow<'static, str>, Arc<Field>> }
// fixed keys: snow, snow_depth, water, water_depth, fresh_water, salt_water, sea, sand, sand_depth, ice,
//             ice_depth, debris, debris_depth, trees, vegetation, wear, deposit, flow
// open keys: any key that starts with "user." (for example "user.species.pine", "user.layer.2")
```

- Height is f32 metres. Mask is 0..1. Scalar is any data map with a `unit` tag. Color is linear Rec.709 RGBA; gradients interpolate in Oklab; sRGB encoding happens only at export and in the viewport.
- Axes: +X east, +Y north, +Z up. Sun azimuth is degrees clockwise from north.
- Implicit port conversions: Mask to Scalar, Height to Scalar. Everything else needs a `Convert` node. The graph canvas inserts it automatically (it finds the node by the tag `convert`) and shows an adapter mark.
- World coordinates are f64. Noise splits a position into an i64 cell and an f32 fraction. At 256K over 16 km a pixel is 6.25 cm; f32 positions would band.
- Default world: 16,384 m square, heights 0 to 4,096 m, sea level 0.
- Paths are flattened with `kurbo` at tolerance `max(0.25*px, 0.05 m)` for drawing and at a fixed 0.5 m for global work.
- Standard output names: `height`, `mask`, `flow`, `flow_dir`, `wear`, `deposit`, `sediment`, `soil_flow`, `debris`, `snow_depth`, `water_depth`, `water_type` (0 none, 1 river, 2 lake, 3 sea), `points`, `masks`.

Memory: 1K height 4 MB; 4K 64 MB; 8K 256 MB; 8K colour 1 GB as f32, 512 MB as 16-bit float; one 2048 tile 16 MiB; a padded 2720 x 2720 tile 29.6 MB per layer.

### 2.3 Node contract (draft in E0b, frozen after E1b)

```rust
pub enum ParamKind {
  Float{min,max,soft_min,soft_max,default,step,unit:Unit,log:bool}, Int{min,max,default}, Bool{default},
  Enum{options:&'static [(&'static str,&'static str)], default}, Seed, Vec2, Vec3, Angle, Color,
  Gradient, Curve1D, Text, FilePath{filters:&'static [&'static str]},
  Transform2D, Transform3D, Region,
  Paths{closed:Option<bool>, per_knot:&'static [&'static str]},
  Paint{kind:FieldKind},
  PaletteRef,
  LayerList{item:&'static [ParamSpec], inputs:&'static [&'static str]}, // several parallel variadic inputs, e.g. ["layers","layer_masks"]
  Table{columns:&'static [ParamSpec], max_rows:u32},
}
pub struct ParamSpec { pub id, pub label, pub group, pub kind:ParamKind, pub ui:UiHint, pub help,
                       pub visible_when:Option<Cond>, pub mutation:Option<f32> }

pub struct NodeSpec {
  pub type_id:&'static str,          // "pack.name", never changes
  pub label:&'static str, pub category:&'static str, pub help:&'static str,
  pub tags:&'static [&'static str],  // roles the app looks up: "convert", "paint-mask", "output"
  pub impl_version:u32,
  pub inputs:&'static [InputSpec],   // {id,label,kind,required,variadic}
  pub outputs:&'static [OutputSpec], // {id,label,kind,upsample:Upsample}
  pub params:&'static [ParamSpec],
  pub actions:&'static [ActionSpec], // {id,label,help,needs:ActionNeeds}  node-specific commands
  pub locality:Locality,
  pub maskable:bool,
  pub primary:Option<(&'static str,&'static str)>,
  pub context_inputs:&'static [&'static str],
  pub cost:NodeCost,                 // {ns_per_px:f32, mem_layers:u8}; replaced by measured values in Q1b
  pub detail:bool,
}
pub enum Locality { Pointwise, Halo, Pull, Global{base_res:u32, default_res:u32, max_res:u32}, Vector }
pub enum Upsample { Smooth, DeltaOf(&'static str), Nearest }

pub trait Node: Send + Sync + 'static {
  fn spec(&self) -> &'static NodeSpec;
  /// Halo in metres for one input. The evaluator converts to pixels (ceil).
  fn halo_m(&self, _p:&Params, _px:f64, _input:&str) -> f64 { 0.0 }
  /// The input region's origin and size are multiples of this on the world pixel grid.
  fn align_px(&self, _p:&Params) -> u32 { 1 }
  /// Pure planning. Which input regions does `out` need? Default: derived from halo_m and align_px.
  fn input_regions(&self, _p:&Params, _out:Region, _w:&WorldInfo) -> InputPlan { InputPlan::FromHalo }
  /// Global nodes only. Runs once on the world rect plus a 5 % margin at the simulation resolution.
  fn prepare(&self, _ctx:&mut PrepareCtx) -> Result<GlobalState, NodeError> { Err(NodeError::Contract("no prepare".into())) }
  /// Every node. Writes outputs exactly on ctx.region(). For Global nodes this is the tile phase.
  fn eval(&self, ctx:&mut EvalCtx) -> Result<(), NodeError>;
  /// Node-specific commands listed in spec().actions.
  fn run_action(&self, _id:&str, _ctx:&mut ActionCtx) -> Result<ActionResult, NodeError> { Err(NodeError::Contract("no action".into())) }
  /// Test sizes, iteration cuts and tolerances for the conformance harness.
  fn conformance(&self) -> ConformanceCfg { ConformanceCfg::for_locality(self.spec().locality) }
}
pub enum InputPlan { FromHalo, Explicit(Vec<InputRequest>) }   // InputRequest{input:&'static str, region:Region, lod:u32}
pub enum ActionResult { ParamEdits(Vec<ParamEdit>), GraphEdits(GraphPatch), FileWritten(PathBuf),
                        Paths(PathSet), Palette(Palette), ResourceEdit(ResourceId, Resource), Image(Field) }
// ActionCtx gives: params, evaluated inputs at a chosen resolution, the viewport sun and camera, an output folder, a progress and cancel handle.

pub struct EvalCtx<'a> { backend: &'a mut dyn CtxBackend }   // E1 supplies the real backend; E0b ships MemBackend for tests
impl EvalCtx<'_> {
  fn region(&self)->Region; fn world(&self)->&WorldInfo; fn world_px(&self)->[i64;2];
  fn p(&self)->&Params; fn seed(&self)->u64;
  fn field(&self,id:&str)->Option<&Field>;     // on that input's own padded, aligned region
  fn fields(&self,id:&str)->&[Arc<Field>];     // variadic
  fn paths(&self,id:&str)->Option<&PathSet>; fn points(&self,id:&str)->Option<&PointSet>; fn masks(&self,id:&str)->Option<&MaskSet>;
  fn coarse(&self,id:&str)->Option<&Field>;    // whole-world input at the simulation resolution
  fn global<T:SimState>(&self)->Option<&T>;    // prepare() result
  fn parent(&self,output:&str)->Option<&Field>;// Global nodes: this node's output one refine level below, upsampled onto this region (at most 4x)
  fn level(&self)->LevelInfo;                  // {ratio_to_parent:u32, is_final:bool}
  fn fetch(&self,id:&str,r:Region)->Result<Arc<Field>,NodeError>;   // lookup of a region declared in input_regions
  fn resource(&self,id:ResourceId)->Option<Arc<Resource>>;
  fn wants(&self,output:&str)->bool; fn alloc(&self,kind:FieldKind)->Field; fn scratch(&self,w:u32,h:u32,c:u8)->Field;
  fn apply_coarse(&mut self,c:&CoarseOutputs)->Result<(),NodeError>;
  fn set(&mut self,id:&str,d:impl Into<Data>);
  fn stat(&mut self,key:&'static str,v:f64); fn warn(&mut self,msg:String);
  fn cancelled(&self)->Result<(),NodeError>; fn progress(&self,f:f32); fn quality(&self)->Quality;
}
```

**Locality classes**
- **Pointwise**: output pixel depends on the same world point of the inputs. Tiled equals whole, bit for bit (CPU kernels; a Pointwise GPU kernel must give the same on one device, rule 12).
- **Halo**: bounded neighbourhood declared in metres per input by `halo_m`. If a halo exceeds 512 px, the evaluator runs the node at the coarsest power-of-two resolution where it fits and upsamples by each output's `Upsample` rule, with a notice.
- **Pull**: the node declares the input regions it needs in `input_regions` (transforms, layer stacks, coarse low-pass on world-aligned LOD grids). The evaluator fetches them before `eval`; `ctx.fetch` is a lookup. A fetch outside the declared set is a Contract error.
- **Global**: `prepare` once at the simulation resolution S, then `eval` per region. See 2.5.
- **Vector**: outputs are Paths only.

**Rules for node authors**
- `ctx.fetch`, `ctx.coarse` and `ctx.parent` are called only from the thread that entered `eval`, before any parallel section (debug assertion on the thread id).
- Rotated or resampled working grids (for example a wind-aligned or sun-aligned grid) are allowed only in `prepare`. A tile phase works on the world pixel grid.
- A node that builds a local pyramid in its tile phase returns `align_px` = the coarsest factor (4, 8 ...), so its coarse levels sit on the same lattice in every tile.
- Packs do not depend on other packs.
- Threads (section 2.9): `eval` and `prepare` can run for several regions at the same time. Parallel loops use `ops::par` (fixed bands and chunks, ordered reduction). Direct rayon calls, thread spawns and reading the thread count are contract errors. `ctx.cancelled()` is checked at least once per band, chunk or iteration. `CtxBackend` is `Send`.
- GPU (section 2.10): a node never needs a GPU and holds no GPU code. A GPU kernel is attached by `type_id` in the `GpuRegistry`; it names the `impl_version` it matches, the outputs it can produce and their tolerances. `ops::hash` uses 32-bit word operations only, so a WGSL copy gives the same integers. A node raises `impl_version` on any change of its result; a kernel that names an older version is taken off.

**`Upsample` rules**
- `Smooth`: Catmull-Rom bicubic up, area average down.
- `DeltaOf(input)`: `out_hi = in_hi + up(out_lo - down(in_hi))`. `down` is a box filter, and `prepare` receives inputs that were box-filtered from a 2x supersample, so both sides see the same coarse input (no aliasing band).
- `Nearest`: id maps.

**Conformance rules** (`terrane_testkit::conformance`, sizes from `ConformanceCfg`)

Default sizes: Pointwise 1024; Halo 512; Global 256 with simulation resolution 64-128 and reduced iterations; 4 random parameter sets in the quick tier and 16 in the full tier.

1. **Output size**: output fields equal `ctx.region()`.
2. **Determinism** (CPU kernels): same bits for 1 and 4 threads for all parameter sets, and for 2 and 7 threads for one parameter set per node in the full tier; the result never depends on the thread count (2.9). Randomness only from `ops::hash(seed, salt, ix, iy, round)`. Parallel updates are Jacobi or merged in a fixed order.
3. **Tile invariance, two set-ups.** (a) Whole against a 3 x 3 tile layout placed at an odd, non-zero world offset. (b) For Global nodes, Halo-fallback nodes and far-field nodes: the same with `context_res` forced to request/4 and request/16 and the halo cap lowered to 32 px, so the coarse-to-fine path is really used. The reference is the direct result **with the same context resolution**. Bounds: Pointwise bit-exact; Halo, Pull, Global tile phase at most 1e-5 of the value range; far-field nodes (Occlusion, Sun Shadow, Light Bake) 4/255. The difference to a full-resolution whole-image result is a separate accuracy number that is reported, not gated.
4. **Resolution coherence.** Procedural nodes: 512 against the 1024 result box-filtered to 512, RMS at most 2 % of range. Simulations: a structural test instead. Example for erosion: the stream mask at simulation resolution 512, dilated by 2 cells, covers at least 80 % of the main streams of the 1024 result (target value, confirmed or changed in E1b). `detail: true` nodes are exempt.
5. **Cancel** honoured within 100 ms (CPU kernels; GPU kernels: rule 12).
6. **No hidden state**: no statics, no file writes outside `ctx`, no panic on a missing optional input.
7. **Finite output** for default and random parameter sets, and at the far corner of a 256K grid.
8. **Volume** where the node declares it, including one run with a painted mask.
9. **Bypass** is a pass-through of `primary`; params round-trip through JSON.
10. **Declared regions**: `eval` reads nothing outside `input_regions`.
11. **Speed guideline**: Pointwise at most 100 ns per pixel per core; slower nodes say so in their docs page.
12. **GPU parity** (only for nodes with a GPU kernel; crate `terrane-testkit-gpu`; runs on software Vulkan in strict mode, so a silent CPU fallback is a failure, and the test asserts that the kernel ran on the GPU): GPU against the CPU reference within the kernel's tolerance per output; GPU tiled against GPU whole (bit-equal for Pointwise kernels, the bounds of rule 3 for the others); the same bits on a second run; finite at the far corner of a 256K grid; cancel within the software gate (target 1 s, fixed after the E0a spike); a GPU node with a painted mask followed by a GPU node; an injected GPU error (also at tile 5 of 16) ends with the CPU bits, one notice and no GPU-tagged entry of that node. Speed is not tested.

Each pack crate has `pub fn register(r:&mut Registry)` and a test `conformance::check_pack(register, tier)` that checks only its own nodes. The registry-wide run happens in the full CI tier at integration.

**Freeze procedure.** E0b writes the contract as a draft with an in-memory backend. E1, E1c and E7 implement evaluator and harness. E1b writes one trial node per case: Pointwise noise, Halo blur, Pull placement (rotated), Global thermal with `prepare` + tile phase at ratio 4 and a refine level, Vector path, a Points producer, a Masks pass-through, a layer-stack-shaped node (two parallel variadic inputs), a table-shaped node with open mask keys, a node with an action of every `ActionResult` kind, and one fixture node per `ParamKind`. All run tiled and direct through the harness. Contract changes found here are made by E0b's owner. The trial also attaches two trial GPU kernels (to the Pointwise noise node and the Halo blur node) and runs them through rule 12 on lavapipe, with a forced fallback; it runs every trial node at 1, 2, 4 and 7 threads; and the Global thermal trial node uses the multi-output form `for_rows_mut_n` and runs two regions at the same time. Only then is the contract frozen, together with the thread rules and the engine side of the GPU hook. The kernel-side GPU traits stay a draft until GP4b and GP5 have merged (2.10). Later changes must be additive.

### 2.4 Evaluator

```rust
fn evaluate(&self, g:&GraphSnapshot, target:PortRef, region:Region, o:&EvalOpts, c:&CancelToken) -> Result<Data, EvalError>
```

Pull-based, depth-first, memoised. Planning is depth-first and pure: it gives cache keys, input regions and the backend (CPU or GPU kernel) of every node. E1 executes a plan in depth-first order on one thread (the reference executor); E1d executes the same plan on the evaluation pool as a dependency graph, so independent branches run in parallel, and sends GPU-planned nodes to the GPU lane (2.9, 2.10). Both give the same bits. A failed GPU attempt is discarded, the kernel is switched off and the request is planned again with the CPU kernel. Per node: (1) cache key = blake3 over type_id, impl_version, canonical params, bypass, override, upstream keys, region, quality, resource revisions, seed, compute backend tag (`cpu` or `gpu/<kernel_version>/<adapter and driver hash>`, fixed in the plan); (2) hit: return; (3) input regions from `input_regions` (default from `halo_m`, expanded to `align_px`); (4) evaluate upstream, run `eval` inside `catch_unwind`; (5) validate outputs; (6) mask blend for `maskable` nodes: `out = lerp(primary_in, out, mask*strength)`; (7) store.

- **Bypass**: identity from primary input to primary output; other outputs zero.
- **Per-node resolution override** (256 ... 8192, none): the node is evaluated on the whole world at that resolution as a cached world field and consumers sample it by the `Upsample` rule.
- **Resample adapter**: an input on another grid is resampled automatically.
- **Errors**: a failing node gets `Error(msg)`, dependants `Blocked(by)`; the viewport keeps the last good result.
- **Chain fusion** (`eval/fuse.rs`): a run of Pointwise nodes with single consumers is computed in one pass per region and its intermediates are never stored. A node planned on the GPU ends a fused chain; its output is a stored layer.
- **Two request modes.** *Direct*: the region as asked, used up to 4096. *Tiled* (`eval/tiled.rs`): every request above 4096, **the preview included**, is answered in 2048 tiles. Finished tiles of the viewed output go straight to the viewport pages, so the 8K rung appears tile by tile. Both modes call the same `Node::eval`; rule 3 keeps them equal.
- **Colour in the cache** above 4096 is stored as 16-bit float RGBA; nodes still see f32.

**Preview session** (`eval/preview.rs`)
- Latest wins; debounce 30 ms. Ladder 256, 512, 1024, 2048, 4096, 8192 up to the user's cap. Rungs above 4096 run tiled, so the ladder does not stop for memory; it stops only if a single node's working set for one tile does not fit the budget, and the status bar says which node.
- "Lock preview to node" is a pinned target.
- During a drag the session evaluates at 256-512 and refines on release.

**Threads and memory**
- The UI thread never evaluates. One coordinator thread per session. One evaluation pool per process; its size is the Threads setting (Auto = cores - 1 in the app, all cores in a CLI run started by hand). Section 2.9 is the single description of the thread model.
- `Budget{limit, used}`, default 50 % of RAM (7.5 GB here). The memory watch (`eval/memory.rs`) lowers this limit while other programs need the memory: a fifth of the RAM (1 to 8 GiB) stays free, and the cache drops its oldest results for it. `alloc` evicts LRU cache entries first, then returns `OutOfBudget`. Jobs of the parallel executor reserve their bytes before they start and wait when the reservation does not fit (2.9). Viewport textures are charged to the same budget, and so are GPU staging buffers and, on integrated and software adapters, the GPU buffer pool (2.10).
- When the app starts a build child process it first shrinks its own preview cache to 1 GB. The child receives `budget - 1 GB - viewport textures`. The two never add up to more than the budget.

### 2.5 Simulations, tiling and the 256K scheme

**Global nodes = base solve + refine levels + final tile phase.**

1. **Simulation resolution S.** Build: `S = min(profile.context_res, node max_res, node sim_res param)`. Preview: `S = min(S_build, preview_sim_res)`; `preview_sim_res` is a framework parameter on every Global node (512, 1024 (default), 2048, "Same as build").
2. **Stable layout.** A Global node never runs below S. All preview rungs at or below S use the one cached result at S (lower rungs downsample it). So rivers, lakes and dunes do not move while the preview refines. The price: the first result of an erosion node takes the full time of the S run (estimated 3-4 s at 1024) even on the 256 rung; the previous terrain stays visible with a "computing" badge until then.
3. **Stable structure between S values.** Flow routing is solved first at a fixed base level (`base_res`, 512). Each finer level inherits the receivers of its parent and refines them only locally. All hashes are keyed on world cells of the base level. So the main drainage at S = 1024 (preview) and S = 4096 (build) is the same network; small tributaries and small lakes can differ. Choosing "Same as build" removes the difference and costs time.
4. **`prepare`** runs once at S on the world plus a 5 % margin. Its inputs are box-filtered from a 2x supersample when the request is finer than S. For S = 8192 this means one extra 16K tiled pass of the upstream (stated in the build estimate).
5. **Refine levels** (`eval/levels.rs`). For a request resolution R above S the evaluator builds levels S x 4, S x 16 ... below R. Each level is a normal tiled sweep of the node's tile-phase `eval`, written as a cached layer. `eval` at a level reads its inputs at that level and `ctx.parent(output)` (the level below, upsampled at most 4x), applies the delta, then its local pass. No single upsample is larger than 4x. Estimated extra cost: about 1/16 + 1/256 of the final pass, plus the upstream at those levels. At 256K with G = 4096 the levels are 16K and 64K.
6. **Honest limit**, shown in the inspector and docs: new large features (rivers, lakes, dune fields, glaciers) come only from the solve at S (at most 8192). Refine levels sharpen channels and re-run the local erosion at each scale; they do not create new drainage. If the refine levels are cut for time, the erosion rows in section 7 change to "erosion structure is 4K-8K; above 32K only procedural detail is added".

**Build driver** (`build/`), used for builds above 4096 and for region builds:
1. **Plan**: classify nodes, compute halos and declared input regions, list tiles, decide which nodes are materialised, estimate bytes and seconds, choose `workers = min(threads, (budget - tile cache - resident prepare states) / peak_worker_bytes)`. Fix the compute backend of every node for the whole build and write it to the journal (2.10).
2. **Materialisation rule.** A node's output is stored as aligned tiles only if it has a Halo, Pull or Global consumer, or more than one consumer, or is a refine level or a build output. Everything else is fused and computed in memory on the padded tile. A node planned on the GPU ends a fused chain; its output counts as one layer in `peak_worker_bytes`. Upstream Pointwise nodes are evaluated directly on the padded region; they are not assembled from 9 neighbour tiles.
3. **Pull footprints.** The planner uses `input_regions` for reference counts. If one tile's declared footprint on an input spans more than 4 tile rows (for example Placement rotated by 90 degrees), that input's upstream is evaluated once as a world field at `min(8192, request)` and sampled from there, with a notice. Stated limit: a rotated or strongly scaled Placement above 8K reads its source at 8K.
4. **Preflight**: refuse when free disk is under 1.1 x (output bytes + live scratch + refine-level layers), unless forced. Live scratch = sum over materialised nodes of `live_rows x tiles_per_row x tile_bytes x channels`.
5. **Context pass**: `prepare` for every Global node, overridden nodes, refine levels, in topological order. `prepare` and all its inputs are always computed with CPU kernels, so the structure does not depend on the compute setting (2.10).
6. **Tile sweep**: row-major over 2048 tiles; RAM LRU 2 GiB over a disk directory (lz4); reference counts from the plan.
7. **Write, pyramid, export.** `build/export.rs` runs every Output node for direct and tiled builds: images, raw, terrain mesh, water-surface mesh, point clouds.
- **Journal and resume**: append-only JSON lines, one per finished tile with blake3 and graph key. The journal also holds the backend of every node; a resume reads it and does not choose again.
- **Cancel**: workers stop within 250 ms; finished tiles stay valid; manifest says `"complete": false`.
- **Region build**: the same driver on a sub-rectangle with its own pixel size. Global nodes still solve the whole world.

**Tile store** (`tile/`, package B1 in M0): `manifest.json` plus `L<lod>/<layer>/y####/x####.ttl`; 32-byte header + payload; codecs `F32Zstd`, `U16Zstd`, `U8Zstd`, `F16Lz4`, `F32Lz4`. API: `create/open`, `write_tile`, `read_tile`, `read_region`, `tiles_done`.

**Size arithmetic**

| Size | Pixels | f32 layer | u16 layer | RGBA8 | 2048 tiles |
|---|---|---|---|---|---|
| 8K | 67,108,864 | 256 MiB | 128 MiB | 256 MiB | 16 |
| 16K | 268,435,456 | 1 GiB | 512 MiB | 1 GiB | 64 |
| 32K | 1,073,741,824 | 4 GiB | 2 GiB | 4 GiB | 256 |
| 64K | 4,294,967,296 | 16 GiB | 8 GiB | 16 GiB | 1,024 |
| 256K | 68,719,476,736 | 256 GiB | 128 GiB | 256 GiB | 16,384 |

256K is 2^36 = 68.7 billion pixels (the feature list rounds to 65 billion).

**Build time.** `terrane plan` prints: `seconds = sum over nodes(ns_per_px x pixels x padding_factor) / threads + gpu_seconds + scratch_bytes / disk_rate`. `threads` is the number the build will really get (2.9). Nodes planned on the GPU leave the first sum and enter `gpu_seconds = sum(gpu_ns_per_px x pixels x padding_factor + transfer_bytes / transfer_rate)`, with values from the calibration on the build machine; without a calibration the plan prints the CPU figure and says so. The hours for a 256K build: Q1b projects (from measured ns per pixel; **estimate**, not a measurement) about 6 h for the light graph on the loaded 4-core dev machine (2-3 h on a quiet one), 26-35 h for the dunes and canyon chains and 79-123 h for the Mountain Range template and the alpine chain at context 8192 (`docs/perf/final/README.md`). The earlier figure of 1.6 h for a light graph was too low. The recommended recipe for 256K: simulations at G = 8192 with refine levels, procedural detail at full resolution.

**What will and will not be proved on the dev machine (60 GB disk, 4 cores)**
- Proved: full 8K (direct at 4K against tiled at 8K, compared on shared pixels; tiled against direct at 4096); full 16K and 32K tiled; optional overnight 64K of a light graph to u16 tiles; bounded memory (peak RSS); resume and cancel; the 256K plan arithmetic; sparse 256K builds (2 x 2 tile blocks at the origin, centre and far corner with seam and precision checks, including refine levels); one full 256K tile row of a light graph; file offsets above 4 GiB with sparse files.
- Not proved: a complete 256K build, real GPU behaviour and frame rates, the speed of GPU compute and its results on vendor drivers, timings on more cores. The user's run of `terrane gpu bench` gives the GPU numbers.

### 2.6 Lighting kernels and renderer (terrane-light: the CPU reference; GPU kernel for the horizon scan in 2.10)

- **Max pyramid** (maximum mipmaps).
- **Horizon scan** (ambient occlusion, sky visibility): per pixel and azimuth (8 draft, 16 final, 32 high) march with growing steps over the pyramid up to radius R; interleaved 4 x 4 direction rotation and a depth-aware blur. `ao = mean(cos^2 e)`; also bent normal and horizon angles. **By default AO and bounce are computed at half resolution with depth-aware upsampling; full resolution only at `Quality::Final`. Beyond 64 px the scan uses 8 directions.** In tiles the full-resolution march is limited to a 256 px halo and continues in the coarse world field.
- **Sun sweep** (shadows): running-maximum sweep along the sun azimuth with two limb heights for soft shadows. **The coarse sweep runs in `prepare` on a height field resampled into a sun-aligned grid, so sweep lines are rows.** In tiles the start height on the up-sun halo border comes from that coarse sweep. The conformance reference is the direct result with the same context resolution (rule 3b); the difference to a full-resolution whole-image sweep is reported.
- **Sun position** from latitude, day and time. **Sky**: 64 x 32 single-scattering table; closed-form aerial perspective.
- **Texture-space bake** and **camera ray-march renderer**: section 3.20.
- **Picking**: CPU ray against the max pyramid.
- Both kernels are listed in Q1a with a ns-per-pixel target. Estimate from the critics' count: horizon scan at 8K full resolution is 1-3 minutes on 4 cores; half resolution is about a quarter of that.

### 2.7 Viewport renderer (terrane-view, wgpu, no egui)

```rust
impl ViewRenderer {
  pub fn new(device:&wgpu::Device, queue:&wgpu::Queue, fmt:wgpu::TextureFormat, caps:Caps)->Self;
  pub fn set_terrain_page(&mut self, page:PageId, height:&Field);  pub fn set_color_page(&mut self, page:PageId, rgba8:&[u8]);
  pub fn set_light_maps(&mut self, ao:Option<&Field>, lit:Option<&Field>);
  pub fn set_water(&mut self, water:Option<WaterInput>);   pub fn set_overlay_mask(&mut self, m:Option<(&Field,[f32;4])>);
  pub fn set_points(&mut self, layers:&[PointLayer]);  pub fn set_reference(&mut self, r:Option<ReferenceImage>);
  pub fn set_mesh_proxy(&mut self, m:Option<MeshProxy>);
  pub fn draw_lines(&mut self, lines:&[LineVertex]);
  pub fn render(&mut self, cam:&Camera, s:&ViewSettings, target:&wgpu::TextureView, size:[u32;2]);
}
```
- Renders to an offscreen colour + depth texture that egui shows as an image. The same path works in a window, under Xvfb and in the kittest host.
- **Camera**: orbit camera with a pivot on the terrain. Two projections: **orthographic** and **perspective** (field of view 20-90 degrees), switched with one key. The **default view is Isometric**: orthographic, azimuth 45 degrees, elevation 35.264 degrees, terrain framed. The user can move the camera to any angle: azimuth 0-360 degrees, elevation from 0 degrees (horizon) to 90 degrees (straight top-down), pan, zoom, and a new pivot with a double-click. Presets with number keys and a view compass in the viewport corner: Isometric (4 corners), Top, North, East, South, West, Perspective. Preset changes are animated (off with reduced motion). The camera and projection are saved in the project; the default projection is a preference. In orthographic projection CDLOD selects levels by projected pixel size, not by distance, and picking uses parallel rays. Owner: A7 (camera control, presets, compass), V1 (orthographic LOD metric and picking).
- **Geometry: CDLOD**: quadtree, one shared 65 x 65 grid drawn instanced, morphing and forced morph on transition edges (watertight; no skirts hang below the surface). Triangle budget 600k on hardware; the software budget is set from a frame-time measurement in A0 (starting value 150k).
- **One portable texture path, no optional wgpu features.** Height is `R32Float`, read with `textureLoad` and bilinear interpolation written in the shader (R32Float is not filterable by default). Pages are layers of one 2D array texture: 2048 px + a 2-texel gutter on each side, 16 layers at 8K. Height mips are built on the CPU from the world pyramid so all pages agree. Colour is an `Rgba8UnormSrgb` array with the same gutters. `R16Unorm` is used only if the adapter reports the feature. A V1 test renders across a page boundary and compares with a single-page render.
- **Software mode** (adapter type Cpu or `TERRANE_SOFTWARE=1`): viewport textures capped at 4096, render scale 0.5, no MSAA, baked light maps only, repaint on change, 30 fps cap. So on this machine the 8K preview is computed and can be exported, but the viewport shades from 4K textures.
- **Lighting**: sun + hemisphere; `lit` and `ao` light maps computed asynchronously on the CPU (as jobs of the evaluation pool), capped at 2K. Using the GPU horizon kernel for the `ao` map is later (2.10). Analytic aerial perspective and height fog.
- **Water**: second CDLOD pass at the water surface height (ground plus depth, computed on the CPU; a sea or a lake is one level, flat at every LOD; the true terrain cuts the coast; sloping water such as a river keeps its depth on the mesh), Beer-Lambert tint, Schlick Fresnel, procedural ripples. **Points**: instanced discs with stable decimation; 2M on hardware, 200k on software. **Display modes**: Lit, Albedo, Height ramp, Topographic (a topographic map draped on the terrain: soft height tints, brown contours with darker major lines, soft hillshade, the sea in pale blue; added in M2.5 at the user's request), Slope, AO, Shadow, Normal, Mask overlay, Contour overlay, LOD wireframe, Flat 2D with tiling preview and an optional map look (the Topographic shading).
- Golden images: `LP_NUM_THREADS` is pinned and the Mesa version is written into the golden manifest; viewport goldens are skipped (not failed) when the version differs.

### 2.8 App structure

- `AppCore::ui(&mut self, ctx:&egui::Context, gpu:&GpuHandles)` has no eframe types. Two thin hosts in `terrane-app`: the eframe host (window) and the kittest host, which creates its own wgpu device on lavapipe and its own egui-wgpu renderer. Both show the same offscreen viewport texture.
- Panels implement one trait, `Panel { fn id(); fn ui(&mut self, ui:&mut egui::Ui, cx:&mut AppCtx) }`, and are listed in one registration list.
- One `Action` enum for menus, toolbar, shortcuts, command palette and scripts. A1 writes the full enum and the full `Edit` enum from section 4 at the start; variants not yet implemented answer "not available". `Action::Panel(PanelId, Box<dyn PanelAction>)` and `Edit::Custom(Box<dyn CustomEdit>)` let panels add behaviour without touching the enums.
- Document changes are `Edit`s in `Transaction`s; `apply` returns the inverse. 200 undo steps; one drag is one step.
- Node actions: the inspector shows `NodeSpec.actions` as buttons, calls `run_action` on a worker and applies the `ActionResult` as one transaction (param edits, graph patch, new paths, new palette, resource edit) or shows the written file.
- `engine_bridge.rs` is the only file that talks to the evaluator. `terrane-app/src/render_bridge.rs` is the only file that talks to `terrane-view`.
- Builds run as a `terrane-cli build` child process with JSON-lines progress. The child gets the thread count, the low-priority flag, the compute policy, the GPU adapter and the GPU memory budget from the profile and the settings; the app keeps one preview thread and 256 MiB of GPU memory while it runs (2.9, 2.10). Cancel = SIGTERM, SIGKILL after 5 s.
- Script targets are resolved through the ui-kit `HitRegistry`, which every widget and canvas item fills each frame, in both test tiers. `ctx.enable_accesskit()` is called when `--dump-ui` or a script is active, because eframe builds the AccessKit tree only on request.
- Files: project `name.terrane` (JSON) plus `name.assets/`; prefs under `$XDG_CONFIG_HOME/terrane/`; user palettes under `$XDG_DATA_HOME/terrane/palettes/`; autosave every 60 s under `$XDG_STATE_HOME/terrane/autosave/`. Unknown param ids and node types are kept on load and save.

### 2.9 Multithreading (one description for the whole program)

Multithreading is a feature of v1, with settings and tests. This section is the only place that defines the thread model; other sections point here. Every scaling number below is an estimate.

**Threads in the app process**

| Thread | Count | Work |
|---|---|---|
| UI (`terrane-ui`) | 1 | egui, input, viewport draw calls. Never evaluates, never waits on a lock held by evaluation |
| Coordinator (`terrane-coord`) | 1 per preview session | Plans a request, feeds the job scheduler, handles latest-wins and cancel |
| Evaluation pool (`terrane-eval-N`) | T (the Threads setting) | One rayon pool, created by `eval/threads.rs`, with 8 MB stacks. Runs node jobs, the loops inside nodes, tile jobs, light-map and bake jobs, compression and encoding |
| IO (`terrane-io-N`) | 2 | File reads and writes only: project, autosave, tile store, exports. IO threads only do system calls |
| GPU lane (`terrane-gpu`) | 0 or 1 | Runs GPU kernels and waits for the device (2.10). It is the only evaluation thread that may block. Uses almost no CPU |

`terrane-cli` has the same pool, IO threads and GPU lane, and no UI thread. A build started from the app is a separate `terrane-cli build` process with its own pool.

**Four levels of parallel work, one pool**
1. *Inside a node*: loops through `ops::par` (below).
2. *Between nodes*: independent branches of the graph. A request is planned first (depth-first, pure: cache keys, input regions, the backend of every node). The planned jobs form a dependency graph. The scheduler (`eval/sched.rs`, used by `eval/exec.rs`) starts a job when all its inputs are done. No job waits for another job, so a pool thread never blocks on a result that sits below it on its own stack (the known rayon deadlock).
3. *Between tiles*: in tiled requests and builds, a row-major window of tiles is in flight. Tile jobs are jobs of the same scheduler in the same pool.
4. *Between processes*: the app and its build child.

**No over-subscription**
- One evaluation pool per process. Nested parallel calls share it by work stealing. Tile workers are pool jobs, not extra threads.
- The scheduler holds T run tokens: at most T node and tile jobs are started at one time, whatever the memory budget allows. A job that waits inside an `ops::par` call can still steal another job; the tokens bound this, and a debug counter measures the nesting depth (reported in the stress test, with a limit of 4).
- `RAYON_NUM_THREADS` is ignored; the pool size comes from the setting only. The rayon global pool is built with 1 thread at start, so a library that uses it by mistake (image or EXR encoders) cannot start a second set of threads. Encoders and codecs are called inside the evaluation pool (`pool.install`).
- A lock is never held across a parallel call. Pool jobs do not block on IO: a finished tile hands its bytes to the IO threads, and writes that are still pending count in the tile window, so a slow disk slows the start of new tiles and never blocks a pool thread on a full channel.
- GPU work runs on the GPU lane. A pool job never waits for the device.
- On a software adapter the driver's own threads are extra; the viewport repaints only on change there (2.7).
- Several windows are several processes (section 4). Each has its own pool; the limit is per process.

**Thread counts.** C = `std::thread::available_parallelism()` (it respects cgroup limits and CPU affinity).

| Case | Evaluation threads T |
|---|---|
| App, preview | Auto = C - 1 (minimum 1) |
| `terrane-cli` started by hand | Auto = C |
| Build child started from the app | Auto or Inherit = C - 1. While it runs, the app's preview pool drops to 1 thread. The two can add up to C; the UI thread is extra |
| A number in the setting, the profile or `--threads` | That number, clamped to 1 ... C |

`terrane plan` and the time formula use the number the build will really get.

**Settings**

| Setting | Where | Values | Default |
|---|---|---|---|
| Threads | Settings > Performance; `--threads`; `TERRANE_THREADS` | Auto, 1 ... C | Auto |
| Threads for this build | Build profile field `threads` | Inherit, Auto, 1 ... C | Inherit |
| Low-priority background mode | Settings > Performance; profile field `low_priority`; `--low-priority` | on, off | on for builds started from the app, off in the CLI |

Low priority sets nice +10 on the build process and asks for the idle IO class. The IO class is best effort: it has an effect only with the BFQ disk scheduler. In the app the evaluation threads always run at nice +5, so the UI thread wins when both want a core.

**Determinism: on the CPU path the result never depends on the thread count**
- Fixed chunking: `ops::par` cuts work into bands of 32 rows (`BAND_ROWS`) or into chunks of a size the caller fixes, whatever the thread count.
- Ordered reduction: `map_reduce`, `map_chunks` and `for_blocks_collect` give one value per band, chunk or block and combine them in index order on the calling thread. Sums, means and the volume rule use only these.
- Randomness: only `ops::hash(seed, salt, ix, iy, round)` keyed by world cell. Where a kernel wants a stream, it is seeded per world-aligned block (`for_blocks`), never per thread and never per band.
- Parallel updates are Jacobi (read old, write new) or merged in a fixed order (`for_blocks_collect`, then a merge in block order). No atomics on float data.
- The order in which jobs finish changes nothing: a job's inputs are fixed by its cache key.
- The choice between CPU and GPU kernel does not look at the thread count (2.10). All equal-bits promises and tests for thread counts are for a fixed backend plan; the tests use `--compute cpu`.

```rust
// crates/terrane-core/src/ops/par.rs (MT1a). Kernels and nodes use these; they do not call rayon directly.
pub const BAND_ROWS: u32 = 32;
pub fn for_rows(h: u32, f: impl Fn(Range<u32>) + Sync);                          // disjoint row bands
pub fn for_rows_mut(out: &mut Field, f: impl Fn(Range<u32>, &mut [f32]) + Sync);
pub fn for_rows_mut_n(outs: &mut [&mut Field], f: impl Fn(Range<u32>, &mut [&mut [f32]]) + Sync); // the same bands of N fields
pub fn map_reduce<T: Send>(h: u32, map: impl Fn(Range<u32>) -> T + Sync, fold: impl FnMut(T, T) -> T) -> T;
pub fn for_blocks(r: Region, block_px: u32, f: impl Fn(BlockId, Region) + Sync);  // world-aligned blocks
pub fn for_blocks_collect<T: Send>(r: Region, block_px: u32, f: impl Fn(BlockId, Region) -> T + Sync) -> Vec<T>; // results in block order
pub fn for_each_chunk(n: usize, chunk: usize, f: impl Fn(Range<usize>) + Sync);  // plain index range: lakes, paths, azimuths, sweep lines
pub fn map_chunks<T: Send>(n: usize, chunk: usize, map: impl Fn(Range<usize>) -> T + Sync) -> Vec<T>; // results in index order
pub fn join<A: Send, B: Send>(a: impl FnOnce() -> A + Send, b: impl FnOnce() -> B + Send) -> (A, B);
pub fn sort_by_key<T: Send, K: Ord>(v: &mut [T], key: impl Fn(&T) -> K + Sync);  // stable, same order for every thread count
```

The owner of MT1a adds helpers on request (a file in `requests/`). Additions are allowed after the freeze, because they are additive.

**What the node contract states** (added to 2.3 before the freeze)
- `eval` and `prepare` may be called for different regions at the same time on different threads. Nodes hold no mutable state (rule 6 already says this).
- Parallel loops use `ops::par`. Direct rayon calls, thread spawns, thread-locals that affect results and reading the thread count are contract errors. A clippy `disallowed-methods` rule checks this in `terrane-core` (except `ops/par.rs` and `eval/`), `terrane-light`, every pack crate and the climate crates.
- `ctx.fetch`, `ctx.coarse` and `ctx.parent` stay on the thread that entered `eval` (unchanged rule). `CtxBackend` is `Send`, because the engine can move a context to the GPU lane.
- `ctx.cancelled()` is checked at least once per band, chunk or iteration.

**Memory with parallel jobs.** The old depth-first pull kept few intermediate results alive. A scheduler that starts every ready job keeps more. So:
- A job reserves, before it starts: the bytes of its inputs that it pins + the bytes of its outputs (by kind and channel count; colour is 4 channels) + `NodeCost.mem_layers x padded region bytes` of scratch. The scheduler asks through a small trait, `Reserve { fn try_reserve(&self, bytes) -> Option<Guard> }`, defined in `sched.rs` and implemented by the `Budget` of E1. A job that does not fit waits; one job always runs.
- An output stays pinned until its last consumer has run (consumer reference count), then it becomes a normal cache entry that can be evicted.
- Ready jobs are ordered depth-first: the scheduler prefers the job that frees the most pinned bytes, so a wide graph is not opened breadth-first.
- The build planner subtracts the tile cache and the resident `prepare` states of all Global nodes before it computes `workers`.
- Example for a build child started from the app on this machine (estimate): 7.5 GB budget - 1 GB app cache - about 0.5 GB viewport textures = about 6 GB; - 2 GiB tile cache = about 4 GB; - `prepare` states of one erosion node at S = 4096 (about 8 layers x 64 MiB = 0.5 GB) = about 3.5 GB. An erosion tile job needs about 12 layers x 29.6 MB = 355 MB, so 3 workers fit (the child has 3 threads). At S = 8192 the states take about 2 GB and the same 3 workers still fit, with little room. A second erosion node at 8192 would reduce the workers; the plan prints this.

**Cancel latency.** Node: 100 ms (rule 5). Preview: a new edit stops the old ladder within 100 ms. Build: 250 ms. GPU work: 2.10.

**Tests**
- Rule 2 (CPU path): same hash for 1 and 4 threads for all parameter sets; 2 and 7 threads for one parameter set per node in the full tier; direct and tiled.
- Build: the manifest hashes of one 4096 build with `--compute cpu` are equal for `--threads 1` and `--threads 4`. The backend plan of a build is equal for 1 and 4 threads when both read the same calibration file.
- `sched.rs` (ready counter, reservation, run tokens, cancel, tile window) has `loom` models. A stress test runs 200 random job graphs with random cancel points at 1 to 8 threads under a 60 s watchdog and checks: no deadlock, never more than T running jobs, every job stops within 100 ms of the cancel, nesting depth at most 4.
- A wide graph (16 branches at 4096) stays under a 2 GB test budget.
- A test counts the threads of the process during an export: only the named threads exist.
- ThreadSanitizer needs a nightly toolchain. It runs as a nightly job on the core tests that reports and does not gate.

**Expected scaling (estimates, not measured; Q1a and Q1b measure 1, 2 and 4 threads)**

| Work | 4 threads against 1 | Note |
|---|---|---|
| Pointwise and noise kernels | 3.4-3.8x | |
| Halo filters, Jacobi iterations | 2.5-3.5x | limited by memory bandwidth |
| Horizon scan | 3.5-3.8x | |
| Priority-flood, flat resolution | 1x | sequential by nature |
| Flow accumulation, implicit stream-power solve | 1-1.5x | order-dependent; only side work is parallel |
| Hydraulic Erosion `prepare` as a whole | 1.5-2x | |
| Tiled build of a procedural graph | 3.3-3.8x | until the disk is the limit |
| Graph with independent branches | no gain on top of the rows above where the nodes already scale; a real gain only where the nodes are sequential (two sequential branches: up to 2x) | the total can never exceed T |

In the app Auto is 3 threads on this machine, so the preview reaches about three quarters of the 4-thread numbers. More cores than 4: not measured here; the README says so.

### 2.10 GPU compute (wgpu compute shaders, WGSL)

GPU compute is a planned feature. A node may have a GPU kernel next to its CPU kernel. **The CPU kernel is mandatory and is the reference.** No node needs a GPU. The development machine has no GPU: correctness is tested on software Vulkan (lavapipe); speed is not. Every speed-up number in this plan is an estimate until the user's benchmark (below) measures it.

**What freezes when.** The GPU hook has two sides.
- *Engine side*, frozen with the node contract in E1b: `EvalOpts.compute`, the backend choice in the planning step, the backend tag in the cache key, the attempt wrapper with CPU fallback, `CtxBackend: Send` and a call that discards the outputs of a failed attempt. `Node` and `NodeSpec` do not change.
- *Kernel side* (`GpuKernel`, `GpuCtx`, `GpuKernelSpec` in `docs/gpu-contract.md`): a draft owned by GP0 until the first kernel of a Global node (GP4b) and the first far-field kernel (GP5) have merged. If both are cut, it freezes with GP4a. This is possible because no pack uses these traits: kernels are attached by `type_id` in a side registry and live in their own crate. The E1b trial runs only a Pointwise and a Halo kernel, so it cannot prove the traits for the other kinds.

```rust
// crates/terrane-core/src/gpu/ (GP0): types only, no wgpu dependency
pub enum ComputePolicy { Auto, CpuOnly, GpuPreferred }
pub struct GpuTol { pub max_abs: f32, pub rms: f32, pub outlier_fraction: f32 }   // in units of the output's scale
pub struct GpuOutput { pub id: &'static str, pub scale: TolScale /* HeightRange | One */, pub tol: GpuTol }
pub struct GpuKernelSpec { pub type_id: &'static str, pub for_impl_version: u32, pub kernel_version: u32,
    pub outputs: &'static [GpuOutput],          // the outputs this kernel can produce
    pub min_px: u32, pub scratch_layers: u8, pub covers: GpuCovers /* Eval in v1; PrepareAndEval is reserved */ }
pub trait GpuKernel: Send + Sync + 'static {
    fn spec(&self) -> &'static GpuKernelSpec;
    fn supports(&self, _p: &Params, _q: Quality, _l: LevelInfo, _caps: &GpuCaps) -> bool { true }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError>;   // runs on the GPU lane thread
}
pub trait GpuCtx {                         // implemented by terrane-gpu
    fn caps(&self) -> &GpuCaps;
    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError>;
    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError>;         // tables, pyramids, integer data, state from prepare
    fn alloc(&mut self, w: u32, h: u32, channels: u8) -> Result<GpuBuf, GpuError>;
    fn program(&mut self, id: &'static str, wgsl: &[&'static str], entry: &'static str) -> Result<GpuProg, GpuError>;
    fn dispatch_rows(&mut self, p: GpuProg, binds: &[GpuBind], uniforms: &[u8], grid: [u32; 2]) -> Result<(), GpuError>; // the runtime cuts the grid into row strips
    fn checkpoint(&mut self) -> Result<(), GpuError>;                            // flush, poll, cancel check, watchdog
    fn cpu(&mut self, f: &mut (dyn FnMut() + Send));                             // CPU part of a kernel, run in the evaluation pool
    fn readback(&mut self, b: GpuBuf, kind: FieldKind, core: Region) -> Result<Field, GpuError>; // core region only
}
pub trait GpuExecutor: Send + Sync { /* caps, run(job, reserve_bytes), shrink(bytes), status */ }
pub struct GpuRegistry { /* type_id -> &'static dyn GpuKernel */ }
pub trait CostModel: Send + Sync { fn prefers_gpu(&self, k: &GpuKernelSpec, ref_px: u64, bytes_up: u64, bytes_down: u64) -> bool; }
pub struct CostTable { /* per kernel: gpu_ns_per_px, cpu_wall_ns_per_px; up_rate, down_rate, t_fixed */ }
pub enum GpuError { Unsupported, OutOfMemory, DeviceLost, Validation(String), Timeout, Cancelled, NonFinite }
```

- `EvalOpts` gains `compute: Option<GpuSetup { executor: Arc<dyn GpuExecutor>, kernels: Arc<GpuRegistry>, policy, cost: Arc<dyn CostModel> }>`. `None` means CPU, as today. `terrane-core`, `terrane-light` and all packs build without wgpu.
- `CostModel` and `CostTable` belong to GP0 (with the static `min_px` model). GP2 only supplies the measured model. So no M0 file needs a type from an M2 package.
- A kernel whose `for_impl_version` differs from the node's `impl_version` is not attached ("stale kernel") and the node runs on the CPU. The quick CI tier reports it as a warning. The full tier at the end of a milestone fails on it. The pack author files `requests/<kernel package>.toml`; after a kernel package has merged, the integrator owns its kernel files.
- `ops::hash` is defined in 32-bit word operations only, with test vectors, so WGSL gives the same integers. World cells (i64) are passed to WGSL as two u32 words. WGSL has no 64-bit integer and no f64 type. The shared WGSL sources (hash, cell arithmetic on two words, common bindings) are `&'static str` constants in `terrane-core::gpu::wgsl`, next to the CPU hash vectors, so the kernel crate needs no wgpu crate to use them.
- WGSL kernels use + - * /, `sqrt`, `min`, `max`, `floor`, `abs`, `clamp`. `sin`, `cos`, `exp`, `pow` only with a wider tolerance written in the kernel spec. Drivers may still contract `a*b+c` and do not round division and `sqrt` exactly. That is fine for smooth outputs. For outputs with jumps (cell ids, thresholds of the Collapse mode, hard masks) one bit can flip a whole value, so those outputs are compared by `outlier_fraction`, and id outputs are not produced by GPU kernels at all: a request that wants an output outside `spec.outputs` is planned on the CPU.
- Tolerances are stated in the output's scale: the world height range for heights (4096 m by default), 1.0 for masks, AO and other 0..1 maps.

**Where a kernel runs.** `GpuKernel::eval` runs on the GPU lane thread. This thread may block on the device; pool threads never do. The CPU parts of a kernel (a max pyramid, the non-finite scan of the result) go through `gx.cpu(..)`, which runs them in the evaluation pool while the lane waits. One lane thread means one GPU job in flight in v1. `ctx.fetch`, `ctx.coarse` and `ctx.parent` are called on the lane thread, which is the thread that entered `eval`.

**Crates.** `terrane-gpu` (runtime; depends on core and wgpu). `terrane-gpu-kernels` (kernels and WGSL files; depends on core and light, neither has wgpu; its tests dev-depend on `terrane-gpu`, `terrane-testkit-gpu` and the one pack under test). `terrane-testkit-gpu` (rule 12; a separate crate and not a feature of the testkit, so a workspace test run never makes a pack compile wgpu). `terrane-app` links `terrane-gpu`. `terrane-cli` links it behind the cargo feature `gpu` (on by default); CLI packages build with `--no-default-features` in their own small targets. The second shared target `target-gpu/` serves only `-p terrane-gpu -p terrane-gpu-kernels -p terrane-testkit-gpu` runs and the full CLI build of I0 and GP6. So wgpu compiles twice, in `target-app/` and in `target-gpu/` (estimated 3-4 GB each).

**Device selection and capability checks**
- Vulkan backend only. With no Vulkan adapter, GPU compute is off and everything runs on the CPU.
- Adapter order: discrete, integrated, virtual, then software. Override: Settings > Performance > GPU, `--gpu-adapter <name|index>`, `TERRANE_GPU_ADAPTER`.
- A software adapter (type Cpu, for example lavapipe) is never used by Auto, because it is slower than the CPU kernels. Tests force it with `TERRANE_GPU_ALLOW_SOFTWARE=1` or `--gpu-allow-software`.
- **Fields live on the GPU as storage buffers (`array<f32>`, channels interleaved), not as textures.** Reason: read-write storage textures exist portably only for 1-channel 32-bit formats, and `R32Float` is not filterable without an optional feature. Buffers work for 1, 2 and 4 channels with no optional feature.
- Checked at start and written to the log and to `terrane gpu info`: `max_storage_buffer_binding_size` and `max_buffer_size` (the adapter's real values are requested; the portable minimum is 128 MiB and 256 MiB), `max_storage_buffers_per_shader_stage` (kernels use at most 8), compute workgroup limits (kernels use 8 x 8), `max_texture_dimension_2d` and `r32float` storage support (both recorded only), `TIMESTAMP_QUERY` (optional), and the size of the device-local memory heaps (below).
- A job whose largest buffer exceeds the binding limit cannot run on the GPU. This is checked in the planning step for the largest job of the session or build, so the node is then on the CPU for all of it. With the portable minimum a padded 2720 x 2720 tile fits (29.6 MB per channel, 118 MB for colour); a direct 4096 colour field (256 MB) does not.

**Own device.** Compute uses its own wgpu device on the same adapter as the viewport. This isolates validation errors and buffer bookkeeping, gives the CLI and the app one code path, and leaves kittest unchanged. It does **not** protect against a GPU reset: a driver fault or reset on real hardware usually takes every device of the process on that GPU, the window's device included, and eframe has no recovery for it. So A0 adds a device-lost handler on the viewport device: autosave, then a banner "The graphics device was reset. Restart Terrane to continue." (tested with a simulated loss). Price of the own device: no zero-copy from a kernel into a viewport texture (later).

**GPU memory budget.** wgpu cannot read GPU memory. At start the runtime reads the sizes of the device-local heaps through the raw Vulkan handle (`VK_EXT_memory_budget` when present); the E0a spike checks that this works with the pinned wgpu version. Setting `gpu_mem_budget`: Auto = min(2 GiB, 40 % of the largest device-local heap) minus the estimate of the viewport's own textures (0.6-0.8 GB at 8K, estimate), at least 256 MiB; 512 MiB when the heap size is unknown; user range 256 MiB to 16 GiB (Settings and `--gpu-mem`). A job reserves `(inputs + outputs + scratch_layers) x padded bytes` before it starts and waits when it does not fit; waiting never changes the backend. Staging buffers for upload and readback are host memory on every adapter, and on integrated and software adapters the whole GPU pool is host memory: both are charged to the RAM `Budget`. The budget is the defence against running out of GPU memory. A clean out-of-memory error is not reliable on real drivers (over-commit often ends in a device loss or in swapping); the runtime still empties its pool and retries once when it gets one, as best effort. While a build child runs, the app shrinks its GPU pool to 256 MiB.

**Tiling.** Requests above 4096 already arrive as 2048 tiles with halo (2.4, 2.5); the same tiles go to the GPU, no second tile scheme.

**Sliced dispatch.** No kernel sends one long dispatch. `dispatch_rows` cuts every grid into row strips and calls `checkpoint()` between them; the horizon kernel also cuts by azimuth, and iteration kernels send iterations in batches. Strip height: set from the calibration so one strip takes about 20-50 ms (estimate) on the user's adapter; a fixed 64 rows on software adapters and before a calibration exists. This keeps the desktop compositor responsive, stays under the hang check of GPU drivers and bounds cancel. `terrane gpu bench` reports the longest single dispatch and marks any above 100 ms.

**Transfer and readback.** v1 reads every GPU result back at once; the CPU cache stays the only source of truth. Upload: `queue.write_buffer` of the padded inputs. Readback: a crop pass, a copy to a pooled `MAP_READ` staging buffer, `map_async`. Only the core region and only outputs that `ctx.wants()`. Estimate: 5-30 ms each way for one padded tile on hardware. **No buffer is reused between nodes in v1**: after readback the engine still changes a result on the CPU (mask blend, validation, resample adapter, 16-bit colour cache), and a consumer's input is its own padded region put together from tiles, so a resident GPU copy would be wrong data. The pool reuses allocations only. Keeping chains on the GPU is later (it needs lazy readback).

**When the GPU is not used**
- Pointwise nodes with inputs (Field Math, Remap, Clamp, colour maps) at any size in v1: the transfer costs more than the work.
- A session or build whose largest job for that node is below the kernel's `min_px` (defaults: sources 512 x 512, filters and iterations 1024 x 1024).
- `prepare` of every Global node, and every evaluation made for a context pass (rule below).
- Algorithms that are sequential by nature (list below).

**Backend choice: in the planning step, from static inputs only** (`eval/backend.rs`)

The backend of every node is fixed when the request is planned, and it is part of the plan: once per graph edit for a preview session (all rungs of the ladder and all tiles use it), once per build (written to the journal). The inputs are: the policy; the adapter and its limits; whether a kernel is attached, `supports()` the parameters and can produce the wanted outputs; the stored self-test result; the stored calibration; and the largest job of the session's top rung or of the build. The inputs are **not**: the thread count, the size of the single request, the free memory at that moment. So:
- the preview does not switch backend between rungs, and the terrain does not shift while it refines;
- the same graph on the same machine gets the same plan for every thread count;
- a new self-test result or calibration takes effect at the next edit or build, never inside a ladder.

The GPU is chosen only if all of these hold: the policy is not CPU only; a hardware adapter is present (or software is forced); a kernel is attached, supports the parameters and outputs; the kernel passed the self-test on this adapter and driver; the largest job fits the limits; and
- **Auto**: `t_gpu < 0.7 x t_cpu` for the reference job, with `t_gpu = t_fixed + upload_bytes / up_rate + px x gpu_ns_per_px + readback_bytes / down_rate` and `t_cpu = px x cpu_wall_ns_per_px`. Both rates come from the calibration on the user's machine (2-5 s, estimate; stored per adapter and driver version). `cpu_wall_ns_per_px` is measured once with the Auto thread count and stored; the Threads setting is not read. (A user who sets Threads to 1 can thus get a CPU choice that is slower than the GPU; "GPU preferred" is the switch for that.) Without a calibration the static rule `px >= min_px` is used.
- **GPU preferred**: the cost test is skipped.
- **CPU only**: never.

Setting: Settings > Performance > Compute (Auto, CPU only, GPU preferred); build profile field `compute` (Inherit, Auto after benchmark, Auto, CPU only, GPU preferred); `--compute auto|cpu|gpu` on every command that evaluates. The status bar shows the active backend and adapter. The node inspector shows which backend computed the last result, and why.

**Structure is always computed on the CPU.** A GPU result is within a tolerance of the CPU result, but nodes after it can make discrete choices: flow routing and priority-flood pick receivers, lakes get a table, and a 2e-5 change can move a river. So: `prepare` always runs the CPU kernel, and every evaluation made for a context pass (the inputs of `prepare`, at S or at the 2x supersample) runs with CPU kernels, in the preview and in builds. The drainage, the lakes, the dune field and every other structure that comes from a `prepare` are therefore bit-equal on every machine and for every compute setting, and the stable-layout promise of 2.5 holds. GPU kernels are used only for tile-phase work and for work that feeds no context pass. Prices, stated: (1) a node that feeds a Global node is computed twice at the context resolution when it is also viewed on the GPU (once CPU-tagged, once GPU-tagged); (2) a preview at or below S of a graph that ends in a simulation uses almost no GPU work; (3) other discrete outputs after a GPU node (scatter points, contour lines, id maps) can differ in a few places from the CPU result. "CPU only" removes (3).

**Self-test.** At first start on an adapter and driver version (and after a driver change), every kernel runs a 256-512 px probe on the real device and is compared with the CPU reference at its tolerance. A kernel that fails is off on that adapter, with a notice. Results are cached under `$XDG_CACHE_HOME/terrane/gpu/`. Until the test is done, nodes run on the CPU. This is the only check that runs on the user's real GPU.

**Fallback (one rule for preview and builds).** A GPU attempt fails on any `GpuError`, on a non-finite output, or when the watchdog sees no finished checkpoint for 10 s (100 s on a software adapter). Then: the outputs of the attempt are discarded; the request is cancelled; the kernel is switched off for the session; the request is planned again, so the node and everything after it get CPU-tagged keys; tiles of that node that the GPU already made in this request are not used. Nothing is ever stored under a GPU tag unless the GPU made it, and no layer mixes backends. The user sees one notice ("Blur ran on the CPU: GPU out of memory"). A lost device is created again once; a second loss turns GPU compute off for the session with a banner.

**Strict mode for tests.** A silent fallback would let a parity test compare CPU with CPU. With `TERRANE_GPU_STRICT=1` (set by `terrane-testkit-gpu` and by every forced-GPU build in CI) any `GpuError` is a test failure, and the tests assert from the evaluation stats or the manifest that the kernel really ran on the GPU.

**Builds.** `terrane build --compute auto|cpu|gpu [--gpu-adapter ..] [--gpu-mem ..] [--threads ..] [--low-priority]`. Headless with a GPU: the same executor. Headless without a GPU or without Vulkan: CPU, one log line, same exit codes.
- The plan step fixes the backend of every node and writes it to the journal. A resume reads it from the journal and does not choose again.
- Profile default `compute = Auto after benchmark`: the GPU is used in a build only when a `terrane gpu bench` report is stored for this adapter and driver; otherwise the build runs on the CPU and says so. Reason: a final build should not be the first run of a path that no developer has run on a real GPU.
- A failed tile is tried again up to 3 times (the device is created again when lost). Then `on_gpu_failure` decides: `recompute` moves the node to the CPU and computes its finished tiles and their dependants again; `stop` ends the build cleanly for a later resume and prints the cost of a recompute. Default: `recompute` up to 256 tiles, `stop` above.
- A resume on another adapter or driver version stops with a message. The user picks `--accept-driver-change` (run the self-test again and continue; finished tiles stay; the manifest records both drivers), `--compute cpu` for the rest (the GPU nodes' tiles are computed again), or a fresh build.
- The manifest records policy, adapter, driver, the backend of every node, retries and fallbacks.

**Determinism policy**

| Case | Promise |
|---|---|
| CPU path | Same bits on every machine and for every thread count (unchanged) |
| Structure from `prepare` (drainage, lakes, dunes) | Same bits on every machine and for every compute setting, because it is always computed on the CPU |
| GPU path, same adapter and driver | Same bits from run to run (target; gated on lavapipe) |
| GPU against CPU, per node | Within the kernel's tolerance |
| After a GPU node | Smooth nodes stay close. Discrete outputs (points, contour lines, ids) can differ in a few places. Stated in the README |
| GPU on different vendors | Each within tolerance of the CPU result; not bit-equal to each other |
| Inside one build or one preview session | One backend per node. The cache key holds a backend tag: `cpu`, or `gpu/<kernel_version>/<adapter and driver hash>`. Downstream keys include it, so results never mix |
| Seams between GPU tiles | GPU tiled against GPU whole on one device: bit-equal for Pointwise source kernels (integer world cells make this possible); the bounds of rule 3 for the others |
| Final builds | "CPU only" gives the bit-exact result. Default: decision 13 |

Tolerance targets against the CPU reference, confirmed or changed in writing by GP3-GP5 on lavapipe: noise and other sources 2e-5 of the scale; filters 2e-5; Jacobi iterations (thermal) 1e-3 maximum, 1e-4 RMS, outlier fraction 1e-4 in Collapse mode, and mass within 1e-5 relative; horizon scan 2/255. Goldens always compare the CPU result.

**Which nodes get kernels**

| Order | Node or kernel | Why | Set | Speed-up at 4096 px: measured GTX 1060 / AMD iGPU (rows 1-4); estimate (rows 5-8) |
|---|---|---|---|---|
| 1 | Noise (fBm, ridged, billow, cellular distance, warp) | source, no upload, heavy per pixel | v1 (GP3) | 2.17x / 0.80x (planned estimate 5-20x) |
| 2 | Blur (separable Gaussian) | used in many graphs | v1 (GP4a) | 0.73x / 0.33x, slower than the CPU (planned estimate 2-6x) |
| 3 | Thermal Erosion, tile phase only | Jacobi iterations with no transfer between them | v1, third on the cut list (GP4b) | 1.68x / 1.56x for the tile phase (planned estimate 3-10x); no gain at or below S |
| 4 | Occlusion (horizon scan) | 1-3 CPU minutes at 8K (estimate) | v1, first on the cut list (GP5) | 5.31x / 2.32x (planned estimate 20-60x) |
| 5 | Hydraulic Erosion tile phase: guided incision and thermal steps | Jacobi; the droplet step stays on the CPU between them | later (GP7) | estimate: 2-4x for the tile phase |
| 6 | Snow Cover relaxation, Wind Sand avalanche and ripples | Jacobi, shares the thermal WGSL | later (GP7) | estimate: 5-20x |
| 7 | Light Bake and Sun Shadow | reuse the horizon kernel; the shadow becomes a per-pixel march | later (GP8) | estimate: 10-40x |
| 8 | Landform sources; fused Pointwise chains, colour maps and resampling kept on the GPU without readback; `prepare` of Jacobi simulations | need a WGSL chain generator, lazy readback, and an answer to the structure rule | later, no package yet | unknown |

Rows 1-4 are measured: one user run of `terrane gpu bench` (2026-12-23, development build) on an NVIDIA GTX 1060 and the AMD Radeon iGPU of a Ryzen 7 7800X3D, against the CPU with 15 threads, transfer included ([`docs/dev/m4/gpu-real/report.md`](dev/m4/gpu-real/report.md)). They are below the planned guesses, which assumed 4 CPU threads; Blur is slower on the GPU on both cards and Noise on the iGPU, so "Auto after benchmark" should keep them on the CPU there (its choice on these cards was not checked). Rows 5-8 are still guesses for a mid-range discrete GPU against 4 CPU threads. One card per vendor was measured; other cards will differ.

**Effect on a whole graph in v1 (estimate).** A graph of noise and blur without a simulation: 3-10x in the preview above 2K. A graph ruled by Hydraulic Erosion: **no gain in v1** in the preview (the solve is `prepare`, on the CPU), and a small gain in large builds from the noise, blur, thermal and occlusion tiles; 1.2-2x for its tile phase only after GP7.

**Stays on the CPU, said plainly**
- `prepare` of every Global node in v1 (the structure rule). Thermal Erosion runs all its `iterations` in `prepare` at S and only `talus_detail` iterations per refine level in the tile phase, so its GPU kernel helps in builds and preview rungs above S, not below.
- Priority-flood, flat resolution, receiver graphs, MFD flow accumulation, the implicit stream-power solve (Hydraulic Erosion, Water Bodies, flow kernels E4): they follow a global order. GPU forms exist in the literature but need many data-dependent passes. Not planned. So the drainage solve does not get faster with a GPU.
- Batched droplet erosion: each droplet walks a path and adds to cells others also write. That needs float scatter-add, which WGSL does not have. A GPU form would be a different algorithm (a grid pipe model) with its own CPU reference and a different look. Later, as a separate mode, not a silent swap.
- The constrained lake fill of Water Bodies, Poisson scatter, the banded distance transform, the slab model of Wind Sand, all Vector nodes, the camera ray-marcher (later).
- The climate kernel of the end phase (N21a): CPU, multithreaded through `ops::par`.
- The Tempestarium export (X1) always evaluates with CPU only, so the exported file is equal on every machine.

**Testing without a GPU**
- Conformance rule 12 (GPU parity, crate `terrane-testkit-gpu`) runs every kernel on lavapipe in strict mode: GPU against CPU at the kernel tolerance; GPU tiled (3 x 3, odd offset) against GPU whole; the same bits on a second run; the far corner of a 256K grid; cancel; a GPU node with a painted mask followed by a second GPU node; and fault injection through a wrapping executor (validation error, out of memory, lost device, timeout, at tile 5 of 16 in a tiled request) that must end with the CPU bits, one notice, and no GPU-tagged entry of that node in the result.
- GPU tests run in one process with one shared device, `--test-threads=1`, `LP_NUM_THREADS=2` and a 2-thread pool, because lavapipe has its own threads and compiles every shader with LLVM. In the quick tier rule 12 runs only for changed kernels at 256 px. The E0a spike measures the shader compile time and one 1024 dispatch on lavapipe; the cancel gate for software adapters (target 1 s) is fixed from that number.
- lavapipe proves the WGSL and the plumbing. It does not prove vendor drivers. The self-test on the user's machine covers that.
- Speed is not measured on this machine. Docs and UI say "estimate" next to every GPU number until a report exists.
- **`terrane gpu bench [--out <dir>]`** (GP6) is run by the user on a GPU machine: adapter, limits and heap sizes, self-test result, upload and readback rates, ns per pixel of every kernel on CPU and GPU at 1K, 2K and 4K, the longest single dispatch, one small tiled build on both backends, and the largest difference found. It writes `terrane-gpu-report.json` and `.md` and stores the calibration. Also `terrane gpu info` and `terrane gpu selftest`.

**Viewport.** Nothing moves in v1: the viewport keeps its CPU light maps (2.7). The Occlusion node gets the GPU kernel; using it for the viewport AO map, and real-time shadows in the fragment shader, are later.

**Cost and cut order.** M0 gains MT1a, MT1b, E1d, GP0, GP1a and GP1c (all before the freeze; GP0 and MT1a hand over their signatures first, so E1 can start against them). M1 gains GP1b. M2 gains GP2, GP3, GP4a, GP4b. M3 gains GP5, GP6. M5 gains GP7, GP8. If time runs short the cuts are, in this order: GP5; the measured cost model in GP2 (the static thresholds stay); GP4b. Not cut: MT1a, MT1b, E1d, GP0, GP1a, GP1b, GP1c, GP3, GP4a, the self-test, the fallback and `terrane gpu bench`. Without those the feature would not be real. If GP1a slips, E1b freezes the engine side with the mock executor, and the lavapipe trial follows as an additive check.

## 3. Node catalog by pack

All names were chosen to be generic and original. The names the critics flagged were changed (old working names are not used anywhere in the product). `tools/names/deny.txt` lists names that must not appear; a test in `cargo xtask ci` fails if a `NodeSpec` label, `type_id`, template name or docs heading matches it. The user approves the list in gate G1 before any pack starts. `type_id` = `<pack>.<name>`.

### 3.1 basic (N01)
- **Noise**: fBm, ridged, billow, cellular; world-space lattice hashed from (cell, seed). Pointwise.
- **Constant**, **Field Math** (two inputs: add, subtract, multiply, max, min, smooth max/min with radius k, average, difference), **Mask Blend** (lerp by mask), **Remap** (range + Curve1D), **Clamp**, **Invert**, **Band Select** (height or slope band to mask), **Convert** (tag `convert`), **Blur** (Gaussian, Halo 3 sigma), **Output** (tag `output`: port, format, depth, layout, naming, normalisation; accepts Height, Mask, Color, Points; a height or water-surface input can be written as a mesh).

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Frequency Bands** (M2.5, HR2): Laplacian pyramid (Burt and Adelson 1983) on world-anchored scales, up to 8 bands with a weight each, optional mask. Pull (coarse bands read a declared LOD region).
- **Mask Morphology** (M2.5, HR3): Grow, Shrink, Open, Close, Top-hat (Serra 1982) with an exact distance transform. Halo = radius.
- **Mask Regions** (M2.5, HR3): remove small areas, keep the largest areas, skeleton (Zhang and Suen 1984), centre distance. Global (decided at S, edges refined at full resolution).
- **Noise**: new kinds Damped ridged, Damped turbulence (de Carpentier and Bidarra 2009), Exponential (Parberry 2015) and the cellular mode Exact edge (M2.5, HR12, CPU only); opt-in octave fade by pixel size (M2.5, HR7, also in the GP3 kernel). Later: kind Dendritic (M3, HL8; Gaillard et al. 2019), kinds Gabor, Phasor, Wavelet (M3, HL22).
- **Switch**, **Wire Point**, **Send**, **Receive** (M3, HL14).
- **Output**: layouts Splat RGBA and Normal map (M3, HL1), Adaptive mesh as GLB (M3, HL10), USD scene (M4, HL25).

### 3.2 landform (N02)
- **Landform** (the parametric base shape). In: `base` opt, `silhouette` Path opt, `profile_mask` opt. Out: `height`, `mask`, `distance`. Groups: Geometry (`placement` Transform2D, `height`, `base_level`); Silhouette (`footprint` ellipse | rounded box | polygon | capsule | custom path; `irregularity`, `irregularity_scale`); Deformation (`warp_amount`, `warp_scale`, `warp_octaves`, `asymmetry`, `twist`); Profile (preset cone, dome, bell, plateau, shield, spire, bowl, custom Curve1D); Blend (`mode` add | max | smooth max | replace | min; `skirt`; `inner_feather`; `conform`); Character (`roughness`, `ridge_sharpness`, `detail_scale`, `seed`).
  Per pixel: rotate and scale into the footprint frame; asymmetry shift; domain warp; signed distance to the footprint; irregularity; `u = clamp(-d,0,1)`; `s = H*profile(u)`; kind character; blend weight `m`; `b = lerp(base_level, lowpass(base), conform)`; combine by mode.
  Kinds: Peak (ridged multifractal, derivative-damped), Range, Cone (crater and gullies), Tableland, Gorge, Basin, Impact, Rolling, Isle, Scarp, Dome, Spire, Custom.
  Pointwise when `conform = 0`, else Pull with a declared LOD region. Estimated 15-60 ms at 1K; Peak is about 300-500 ns per pixel per the critics' estimate.
- **Plane**: level + tilt.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Landform** kinds Cirque (Evans and Cox 1974), Valley Head, Badlands, Plate Field, Basalt Columns (M2.5, HR14). The old kinds keep their result.

### 3.3 path (N03)
- **Path** (source, edited by the Path tool), **Path Resample**, **Path Offset**. Vector.
- **Region Mask** (closed Path to Mask), **Distance Field** (Path to metres). Pointwise.
- **Profile Sweep** (envelope tool): `h(p) = z(s) + H(s)*c(d/w(s))` with a cross-section Curve1D, per-knot width and strength, end caps, blend modes.
- **Contour Surface**: curves with elevations as constraints, Laplace equation by multigrid in `prepare` (Hnaidi et al. 2010), curves re-imposed exactly per tile. Global.
- **Flatten Area**: closed path to a level (absolute, boundary mean from `ctx.coarse`, per-knot) with feather and bank slope.
- Distance kernel `ops::sdf`: segments in a uniform grid, 3 x 3 cell test, returns distance, arc length, side, attributes.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Path Roughen** (M2.5, HR11): midpoint displacement (Fournier, Fussell and Carpenter 1982) or meander bends, hashed on arc length so an edit far away does not move the start. Vector.

### 3.4 route (N04)
- **Route Grade** (road). In `height`, `route` Path. Out `height`, `surface`, `shoulder`, `cut`, `fill`, `route_out`. Params `width`, `shoulder`, `cut_slope`, `fill_slope`, `max_grade`, `smooth_length`, `follow`, `crossfall`, ditch, `corner_round`, `max_influence`, per-segment "no earthwork".
  `prepare`: resample the route, sample the coarse terrain, Whittaker smoother by banded Cholesky, grade limiter forward and backward, 5 alternations, pins kept (warning if they break the limit); stores the profile and cut/fill balance.
  `eval`: nearest point gives arc length and lateral distance; `upper = z_r + e*cut_slope`, `lower = z_r - e*fill_slope`; `h = smin(smax(h_in, lower), upper)`; ditch in cut. Output equals input outside `max_influence`.
- **Action "Assist route"** on Route Grade (`ActionResult::Paths`): least-cost path between two selected knots on the 1024 coarse grid, A* over 16 neighbours with grade, water and turn costs (Galin et al. 2010), simplified into editable knots.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Road Network** (M5, HL29): a network that links several towns and reuses roads (Molinero and Hernando 2020; Galin et al. 2011). Output Paths for Route Grade.

### 3.5 paint (N05)
Stroke model in `core::paint`: polyline strokes with radius, hardness, value, opacity and op (Paint, Erase, Add, Subtract, MaxWith, MinWith, FlattenTo). Coverage is analytic: `c = 1 - smoothstep(hardness, 1, dist/radius)`.
- **Paint Mask** (tag `paint-mask`): out `mask`; `feather`, `invert`. Action "Flatten strokes" (`ResourceEdit`) bakes to a sparse raster.
- **Sketch Height**: strokes carry height and cross profile; tools Raise, Ridge, Carve, Flatten; `naturalize` adds ridged fBm scaled by sketched height.

### 3.6 surface (N06) - volume-preserving
**Volume rule** (`ops::volume`, owned by E2). Surface nodes are **not** framework-maskable. They take their own `mask` input and `strength`, `slope_range`, `altitude_range`. With candidate `F(h)`: `delta = F(h) - h`; `d = mask * strength * range_weight * delta`; `out = h + d - LP_sigma(d)`. The masked change is high-passed after masking, so the volume is kept with a painted mask too. sigma = `keep_scale`. `sigma/px <= 48`: exact Gaussian (Halo 3 sigma). Larger: a declared LOD region with `sigma/px_k` in 24..48 (Pull). Accuracy: exact path `|mean(out) - mean(in)| < 1e-4 * mean|d|`; coarse path `< 0.01 * mean|d|`. Both are tested with and without a mask.
- **Rock Layers** (strata): tilted, folded beds with hard and soft layers and shaped risers. Out `height`, `layer_id`, `riser`, `hardness`.
- **Rock Joints** (fractures): two or three joint sets from stretched cellular noise, per-block offset and tilt. Out `height`, `cracks`, `block_id`.
- **Fine Detail**: band-limited noise, slope-scaled. `detail: true`.
- **Deposit Smooth**: flux-form slope-limited diffusion; conserves volume by construction. `align_px` 4 for its coarse level.
- **Step Terraces**.
- **Surface Style** (one node replaces a chain): styles Layered rock, Jointed rock, Weathered, Sediment-soft, Alpine, Desert rock; `scale`, `strength`, `age`, `seed`. Action "Expand" returns a `GraphPatch` that replaces the node by the equivalent chain.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Rock Layers** mode Per block: each Voronoi block gets its own strata offset and tilt; the volume rule holds (M5, HL27).

### 3.7 rock (N07)
- **Rock Masses** (large outcrops): jittered grid of faceted convex bodies joined by smooth max; anchors from a declared coarse region. Adds volume by design. Pull.
- **Gully Carve**: noise stretched along the low-passed gradient, two phase-shifted samples; uses `ops::volume`.
- **Rock presets**: parameter sets for Rock Layers and Rock Joints (by `type_id` string, no crate dependency): sandstone-like, limestone-like, layered rock.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Branching Gullies** (M3, HL7): a multi-octave procedural erosion filter; gullies follow the accumulated gradient. Licence check of the reference shader first. Gully Carve stays (one scale, volume rule).

### 3.8 compose (N08)
- **Layer Stack** (construction). Variadic `layers` and `layer_masks`, one `LayerList` over both. Per layer: name, visible, solo, blend mode, opacity, k, transform, z scale/offset, edge mode. `input_regions` returns each layer's inverse-transformed bounding box. Out `height`, `coverage_0..7`. Pull.
- **Placement**: transform any field (Transform2D, z scale/offset, edge mode, filter). Pull. Limit from 2.5: above 8K a rotated or scaled source is read at 8K.
- **Detail Transfer** (transposition). `D_s = S - LP(S)`; modulation `M = a * (1 + slope_adapt*(slope - mean slope))`; **`D' = M*D_s - LP_sigma(M*D_s)`** (high-passed again after modulation, so the integral is zero); Add `out = T + gain*D'`; Replace `out = LP(T) + gain*D'`. Add keeps the target volume for every setting.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Point Stamp** (M3, HL9): stamp a shape or any height at points or along a path; Max (order independent) or Add (fixed order).
- **Seamless Tile** (M3, HL20): make any field tile; Cross-fade or Best cut (Efros and Freeman 2001). Global.
- **Gradient Blend** and **Cliff Boost** (M3, HL21): Poisson image editing (Perez, Gangnet and Blake 2003), solved at S. Global.

### 3.9 import (N09)
- **Import** (one node for image or mesh). Image: PNG 8/16, TIFF 8/16/32f, EXR, JPEG, WebP (lossless and lossy, 8-bit), SVG (rasterised with `resvg` at a chosen size up to 16384 px; fill and stroke luminance becomes height or mask), raw r16/r32; `channel`, height range, placement, edge, filter, `deband`. Out `height`, `mask`, `color`. Limit 32768 px. Mesh: OBJ, glTF/GLB, STL; Transform3D, up axis, fit, surface top | bottom | thickness; edge-function rasterisation with max-z. About 20 million triangles. Dropping an image or mesh file on the window creates this node. WebP and JPEG are 8-bit: the inspector shows a notice that 256 height levels give terraces, and `deband` is on by default for them. **SVG as paths**: the Import node action "Make paths from SVG" converts SVG path, line, polyline, polygon, rect, circle and ellipse elements (transforms applied, curves kept as Beziers) into a Paths value on a new path node, so a drawing from a vector program becomes roads, rivers or envelopes. SVG text, filters, gradients and embedded images are ignored for paths and are drawn only by the raster branch.

### 3.10 form3d (N10)
- **Volume Displace** (2.7D): lift vertices to 3D, displace along smoothed normals by 3D noise or a triplanar pattern, rasterise the displaced triangles top-down with a max-z buffer; `overhang` mask. Only the top envelope is stored.
- **Pattern** (tileable material textures): masonry, wood rings/planks, cells/cracks, hex tiles, stripes, studs, weave.
- **Sphere Noise** (planet maps, equirectangular, seamless at the wrap).
- **Variant**: warp layout and reseed detail of a fixed input. Pull.
- `core::variation::propose(graph, selection, strength, rng)` (in core, package E0b): new seeds plus jitter of params that declare `mutation`.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Terrain Resynthesis** (M5, HL26): expand or reshuffle a real DEM from its own patches (Efros and Freeman 2001; Guerin et al. 2016). Global.

### 3.11 erosion (N11; kernels inside the pack crate)
- **Hydraulic Erosion**. In `height`, opt `hardness`, `rain`, `area`, `loose`, `masks`. Out `height`, `flow`, `flow_dir`, `wear`, `deposit`, `sediment`, `soil_flow`, `masks`.
  `prepare`: stream-power law with deposition solved implicitly in O(n) (Braun and Willett 2013; Cordonnier et al. 2016; Yuan et al. 2019) on a pyramid from the base level 512 to S. Each finer level inherits receivers from its parent (stable structure). Filled surface and flats: plain labelled priority-flood plus an integer flat-resolution pass, no epsilon. Thermal iterations after each level.
  `eval` at each refine level and at the final level: (a) add the parent delta; **the re-added input detail is damped where material was deposited or water flows: `detail *= 1 - saturate(deposit + channel)`**, so river beds and deposit flats stay smooth; (b) guided incision, 8 Jacobi iterations with the frozen discharge; (c) droplet detail (Beyer 2015) as batched Jacobi rounds, hashed by world cell; (d) 8 thermal iterations. Halo 336 px, `align_px` 4. With `preserve_volume` the deposit is rescaled so deposit equals wear; `volume_delta` is always reported. Estimated 3-4 s at 1K, 2-3 min at 8K on the CPU (4 cores). No GPU kernel in v1: `prepare` is sequential by nature and always runs on the CPU; a GPU kernel for the incision and thermal steps of the tile phase is in the later set (2.10).
- **Thermal Erosion** (thermal and gravitational). Two layers (bedrock, debris), Jacobi over 8 neighbours; `talus`, `iterations`, `talus_detail`, `mode` Talus | Collapse, `anisotropy`, `direction`, `area` and `removal` masks, `erode_bedrock = false` (the no-erosion option). Out `height`, `debris`, `wear`, `soil_flow` (accumulated loose-material flux), `masks`. Mass exact outside removal areas on the CPU; within 1e-5 relative with the GPU kernel. `prepare` runs all `iterations` at S on the CPU. The tile phase adds the parent delta and runs `talus_detail` iterations in a pyramid at 1/4, 1/2, full with `align_px` 4. GPU kernel in v1 (GP4b, third on the cut list) for the tile phase only: it helps in builds and preview rungs above S, not at or below S.
- **Talus Apron** (thermal limited to slopes above a cliff angle; debris only), **Debris Settle** (droplets that move only the loose layer; out `soil_flow`), **Cut Deepen** (incision with no deposition, alternated with Collapse), **Rill Lines** (droplets with deposition off; path density mask and `flow_dir`).

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Hydraulic Erosion**: nonlinear hillslope creep q = K S / (1 - (S/Sc)^2) between channels (M2.5, HR4; Roering et al. 1999, 2001; off by default); bedrock input, bedrock mode and painted outlet mask (M2.5, HR9; defaults keep the old result). Later: uplift input (M3, HL4; Braun and Willett 2013, Schott et al. 2023), random receivers per iteration (M3, HL5; Schott et al. 2023), droplets with discharge and momentum maps (M5, HL23; McDonald's articles, not soillib).

### 3.12 water (N12)
- **River Channel**. In `height`, opt `guide` Path, `reference` Height (any resolution), `hardness`. Out `height`, `water_depth`, `water`, `direction`, `floodplain`, `oxbows`, `wear`, `deposit`, `path`, `masks`.
  `prepare` (vector): centreline from the guide or by least-cost routing; meander migration (Howard and Knutson 1984; Ikeda, Parker and Sawai 1981) with neck cutoffs kept as oxbows; long profile. **Bank level and floodplain level are sampled from the coarse terrain per centreline sample and stored.**
  `eval`: distance and arc length to the centreline; parabolic bed shifted to the outer bank; bank and floodplain blended toward the stored levels. **The levels and the floodplain width are blended over the near axis segments, not read from the single nearest segment** (changed at the M2 merge, River Channel `impl_version` 2, review idea R1: the old rule left steps at the floodplain edge on the inner side of bends). Nothing is read from neighbouring terrain, so halo 0 is true. Reduced: one channel per guide, no braiding.
- **Water Bodies**. In `height`, opt `dam`, `rain`, `lake_shapes` (closed Paths: a forced lake with a given level inside each shape). Out `height`, `water_surface`, `water_depth`, `water`, `lakes`, `sea`, `streams`, `fresh_water`, `water_type`, `flow`, `shore_distance`, `lake_id`, `masks`.
  `prepare`: labelled priority-flood (Barnes et al. 2014) gives the lake table; sea; dam overflow traced as a stream; MFD accumulation to stream polylines.
  `eval`: **a constrained local priority-flood inside each lake's dilated mask, seeded only from cells connected to the coarse lake interior; the lake level is clamped to the lowest fine height along the coarse outlet cell.** So a lake ends at its real fine shore and does not fill separate hollows behind thin ridges. Halo = dilation width + 256 px; lakes larger than a tile are consistent because connectivity is taken through the halo and the coarse interior. Reduced: static fill, no time-stepped flow.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Water Bodies** option flood: Fill basins (today), From point, Below level, Smooth over mask (Laplace surface) (M2.5, HR10). Flooding from the map edges is the existing Sea setting Custom level.
- **Coastline Shaper** (M3, HL3): beach or cliff profile at the shore (Dean 1977, h = A y^(2/3); Bruun 1954). Halo.
- **Water Flow** (M5, HL30): shallow water with virtual pipes (Mei, Decaudin and Hu 2007). CPU first.

### 3.13 aeolian (N13)
- **Wind Sand** (dunes). Slab model (Werner 1995; Paris et al. 2019) in `prepare` on a wind-aligned grid at 1024 (max 2048): shadow recursion, hop, deposit by `collect` and `block` masks, avalanche to 33 degrees. Tile phase on the world grid: upsample `sand_depth`, 16 avalanche iterations, procedural ripples. Out `height`, `sand_depth`, `bedrock`, `shadow`, `slip_face`, `masks`.
- **Snow Cover**. Deposit by altitude, slope and multi-scale concavity (Fearing 2000); layered relaxation at `slope_limit`; degree-day melt with an aspect term; volume-preserving softness. Out `height`, `snow_depth`, `snow`, `melt_water`, `avalanche_deposit`, `masks`.

### 3.14 ice (N14) - scheduled last in M2, first on the cut list
- **Ice Flow** (glacier). Shallow ice approximation (Hutter 1983; Mahaffy 1976), n = 3, with sliding, on a 256-512 grid. Tile phase: upsample the ice surface; crevasses from strain rate. Test: Halfar 1981 solution within 5 %.
- **Ice Carve** (glaciation). Erosion rate `K*|u_sliding|/hardness`; epochs of flow and erosion; `downcutting`, `coverage`, `rock_hardness`, `flow_depth`, `widen`, `moraine`. Out `height`, `wear`, `flow_depth`, `coverage`, `deposit`.
- **Pack Ice** (ice floes). Hashed Voronoi plates on water, denser near shore. Procedural.

### 3.15 life (N15)
- **Fragment Scatter** (debris). Hash-grid priority Poisson scatter; fragments roll downhill to the friction angle; stamped as rotated superellipsoids with `max` (order independent). Types, distributions, colour gradient, `embed`. Out `height`, `debris`, `debris_depth`, `color`, `points`, `masks`. 5 million points are about 200 MB. **Rock Scatter** is a preset of it for talus and channels.
- **Plant Cover** (vegetation). Temperature from altitude, moisture from wetness index and distance to fresh water, biome table, per-species response curves, scatter with canopy shading and self-thinning. Six biome presets. Out `density`, `biome`, `canopy_height`, `color`, `points`, `masks` (species masks under `user.species.<name>`), plus fixed outputs `species_0..7`.
- **Habitat Layers** (ecosystem). Same engine with a `Table`: up to 4 layers x 4 species, explicit weights for `dead_zone`, `water`, `sand`, `snow`. Fixed outputs `layer_0..3` (area masks), `points`, `density`, `masks`.
- **Mask Collector** (variadic Masks; max for masks, sum for depths), **Mask Split** (one Field per fixed key plus `depth` and `fresh_water`). Every simulation node passes its `masks` input through and merges its own channels.
- Scatter rule (from E3): after 3 passes every still-undecided point is dropped; the scatter halo is 4 x r, so every tile decides the same way.

### 3.16 datamaps (N16)
- **Slope**, **Curvature**, **Occlusion** (horizon scan), **Sun Shadow** (sun sweep; time of day; action "Use viewport sun" returns `ParamEdits`), **Sun Exposure**, **Soil Cover** (static estimate from slope, concavity and flow; a wired `sediment` or `soil_flow` replaces the estimate), **Direction Hue** (Vector2 to colour).
- Geological maps are the standard outputs of the simulation nodes (`sediment`, `soil_flow`, `wear`, `snow_depth`, `flow_dir`); this pack supplies a default display gradient for each.

**Added by the approved ideas of 2026-12-20** (labels in `docs/names.md`, approved on 2026-12-21, gate HG2):
- **Coastal Fetch** (M2.5, HR5): mean ray distance to land from each water cell (Shore Protection Manual 1984); outputs fetch and exposure. Far-field scheme of Occlusion.
- **Landform Classes** (geomorphons, Jasiewicz and Stepinski 2013), **Terrain Metrics** (TPI, TRI, rugosity), **Drainage Metrics** (wetness index, valley width; Global) and **Map Clusters** (k-means at S; Global) (M2.5, HR6).
- **Feature Select** (Valley, Blob, Facing slope, Seam, Soil and rock) and a `scales` parameter for Curvature (M2.5, HR13).

### 3.17 color (N17)
- **Palette Map** (colorize). Value to colour through a 1024-entry Oklab LUT; auto range from `ctx.coarse`. **Natural mode**: soft class weights (rock, scree, soil, low and dense vegetation, sediment, sand, snow) from slope, altitude, flow; each class takes a ramp from the palette's swatch roles. Action "Make palette" returns `Palette`.
- **Lookup Map** (two scalar maps sample a 256 x 256 lookup).
- **Color Layers** (layered texturing). Variadic `layers` and `layer_masks` with one `LayerList`: mask, opacity, blend mode, visible, solo. Up to 16 layers. In tiled mode only one tile of each layer is in memory.
- **Photo Gradient** (photo or bitmap to gradient and lookup): k-means++ in Oklab or lightness quantiles.
- **Water Tint** (all water bodies in one pass): Beer-Lambert by depth with presets per water type; turbidity; shore band.

### 3.18 weather (N18)
- **Pigment Transport** (colour moved by sediment transport; works on any colour field or imported bitmap). `prepare` at S: mass-weighted colour routing downstream with MFD weights, pick-up by wear, deposit by sediment. `eval`: joint bilateral upsampling guided by full-resolution height (Kopf et al. 2007), through refine levels. Steady state, not time-stepped.
- **Mineral Staining** (weathering): stains routed down steepest descent with decay; presets iron, manganese, copper, carbonate. Salt: basin depth, shoreline rings, crust on flats. Out `color`, `stain`, `salt`.

### 3.19 carto (N19)
- **Map Sheet** (cartography in one node). Hypsometric tint or wired colour; multi-direction hillshade; raster contours (tile-safe); water features; elevation labels on index contours; styles Topographic, Hypsometric, Ink, Nautical, Blueprint; grid, scale bar, north arrow. Out `color`. Action "Export SVG" (`FileWritten`): marching squares, stitched, simplified, up to 8192 x 8192; also `terrane eval --action carto.map_sheet:export_svg`.

### 3.20 render (N20, with terrane-light L2)
- **Light Bake** (texture space). Out `combined`, `direct`, `sky`, `bounce`, `shadow`, `ao`, `normal`. Direct sun with the soft-shadow map, sky table over the visible horizon slices, one diffuse bounce gathered in a second horizon scan (optional second). AO and bounce at half resolution unless `Quality::Final`. Not path tracing.
- **Camera View**. A node that holds camera, sun, fog and pass settings; its `eval` passes `height` and `color` through, so all conformance rules apply. Action "Render" (`FileWritten` / `Image`) runs the CPU ray-marcher in terrane-light up to 8192 x 8192: max-pyramid ray walk, shading from Light Bake textures, water, aerial perspective, height fog plus optional 32-step fog with light shafts, 4 or 16 samples; passes beauty, albedo, direct, sky, bounce, shadow, ao, fog, depth, normal, water, points to PNG16 or EXR. Also `terrane render`.

### 3.21 Palette library (terrane-color, E8)
- `Gradient`, `Palette`, `Library` with text and tag search and similarity (8 Oklab samples). File `*.tpal.json`.
- **Honest substitute for the real-landscape palette set**: 2,400 procedural palettes generated deterministically (24 biome archetypes x 10 rock families x 10 variations, with chroma and lightness constraints, in gamut) plus about 120 hand-written palettes. None is derived from real-landscape data. Users can derive palettes from their own images (Photo Gradient, `terrane palette extract`).

### 3.22 Core operations added by the approved ideas (2026-12-20)
- `ops::flow` adaptive MFD exponent (M2.5, HR8; Qin et al. 2007): the exponent follows the local slope. Callers get the option Fixed for the old result.
- `ops::laplace` multigrid Laplace solve with fixed cells (M2.5, HR10), later with a Poisson right-hand side (M3, HL21).
- `ops::flow::stochastic` stochastic flow accumulation (M3, HL6; licence check of the reference code first).
- `ops::talus_fill` slope-limited fill by fast marching (M3, HL17; Sethian 1996, Detrixhe et al. 2013).

## 4. App UX summary

**Window** (minimum 1100 x 700, default 1600 x 1000). Title bar: `<document name> - Terrane`, with a dot before the name when there are unsaved changes. One document per window; File > New Window opens another process. In-window menu bar (File, Edit, View, Graph, Terrain, Build, Window, Help), toolbar (44), sidebar left (240, 200-360), inspector right (300, 260-420), centre split into 3D viewport and Graph/Stack editor, status bar (state, preview time, cache use, compute chip with thread count and GPU adapter or "CPU", issues, build, and the single-letter keys of the focused pane). Both side panels collapse. Ctrl is the primary modifier wherever the HIG says Command.

**Toolbar**: sidebar toggle; `+ Node`; tool control Navigate, Move, Path, Paint, Region (disabled with an explaining tooltip when the selected node has no matching param); preview resolution and pin; Build with profile pull-down (becomes a progress capsule with Cancel); inspector toggle. Items show icon and text label when width allows; below 1300 px labels hide; below 1150 px the least used items move into a `>>` overflow menu.

**Sidebar tabs**: Nodes (search, categories, favourites, recents, help card, drag or Enter to insert), Templates, Colors (swatches, gradients, palettes; search, tags, Find Similar, Palette Editor, New from Image), Outline (keyboard-navigable node list with status).

**Inspector tabs**: Node (name, kind, status; Resolution pop-up; Preview simulation resolution for Global nodes; error banner with a fix button; parameter groups generated from `ParamSpec`; **action buttons from `NodeSpec.actions`**; outputs with thumbnails and an eye button; "Paint..." on every mask input, which creates the node tagged `paint-mask`, wires it and enters the Paint tool), Build (section 5), View (display mode, sun, softness, AO, fog, exaggeration, water, grid, reference overlay).

**Widget per ParamKind**: Float slider + field; Int stepper; Seed field + dice; Bool checkbox; Enum segmented or pop-up; Angle dial; Vec fields; Curve1D curve editor; Gradient editor; Color well + popover; FilePath field + file dialog; Paths summary + Edit in Viewport + knot table; Paint thumbnail + Edit in Viewport; Transform and Region fields + Edit in Viewport; LayerList layer list (drag reorder, eye, solo, blend, opacity, mask, transform, "Show source"); Table editor; PaletteRef strip + browser. Right-click a label: Reset, Copy Value, Paste Value.

**Graph**: node cards with typed ports marked by colour and shape, Bezier wires, header states (idle, stale, computing, cached, error, bypassed, pinned, viewed, resolution chip). Gestures: pan, zoom 25-200 %, box select, drag with snap, wire from a port, drop a wire on empty canvas (filtered quick-add), drop a node on a wire, Tab quick-add, double-click to view, Delete with auto-bridge, duplicate/copy/paste, tidy layout, frames. Wires go around the cards they are not attached to; after tidy layout no wire goes under such a card or its note line. Tidy layout keeps the nodes of a frame together, moves the frame with them in the same undo step, and keeps frames apart (`tidy/framed.rs`). The header of a card has the color of its category (`tint.rs`). A node from which no wire leads to an Output has a dashed line and the label "No Output" (`no_output.rs`). A new node gets a wire for each input with one clear source (`terrane-app-core/src/wiring.rs`: chains table, same label, required input, primary port); controls such as Hardness stay open, and a message names the inputs. Automatic Convert insertion with an adapter mark. A cycle is refused with "This would create a loop". While a wire is dragged, the ports that take it have a ring and the others are weak; the marks and the drop use one set of rules (`terrane-app-core/src/wiring/combine/fit.rs`). A failed card gives its reason in the info line and opens "Why it failed" beside it (`canvas/why.rs`; the texts are in `terrane-app-core/src/failure.rs`). Performance target: 300 nodes under 3 ms UI time per frame **in a release build**, with off-screen cards culled, fewer wire segments at low zoom and text hidden below 50 % zoom; in debug builds the number is reported, not gated.

**Stack view**: a stack is a maximal chain joined primary-output to primary-input with single consumers. Column cards, tail on top; add, reorder, delete and bypass are the same `Edit`s as in the graph.

**Viewport tools**: Navigate; Move (translate, rotate, scale handles with snapping); Path (add, insert, move, delete knots, Bezier handles, closed toggle, per-knot width/elevation/strength; road segments over the grade limit are drawn in a warning colour with a pattern); Paint (Paint, Erase, Raise, Ridge, Carve, Flatten; strokes are ray-cast onto the displayed terrain and stored in world coordinates, so painting on the pinned downstream result edits the upstream node); Region; Reference overlay (image, opacity, placement, lock; never affects builds); Variations sheet (8 thumbnails, strength; one undo step); Render sheet.

**Keyboard**: Ctrl+N/O/S/Shift+S, Ctrl+Z / Ctrl+Shift+Z, Ctrl+X/C/V/D, Ctrl+A, Esc, Delete, Tab quick-add, Ctrl+K command palette, Ctrl+F library search, Ctrl+, settings, F frame, Ctrl+1/2 Graph/Stack, Ctrl+L tidy, Ctrl+Alt+S / Ctrl+Alt+I panels, Ctrl+B build, Ctrl+. cancel build, Ctrl+= / - / 0 UI scale, F6 / Shift+F6 pane cycle, Ctrl+Shift+D theme, F1 node help. Tool keys work the same in every pane: V Navigate, W Move (E rotate, R scale), P Path, B Paint, G Region. Graph commands use other keys so no letter has two meanings: Ctrl+E bypass, Ctrl+P pin preview. Single letters never act in a text field.

**Context menus** (right-click or Shift+F10 or Menu key): node (View, Pin, Bypass, Duplicate, Copy, Delete, Reset, Help), wire (Insert Node, Delete), canvas (Add Node, Paste, Tidy, Frame All), stack row, layer row, palette (Apply, Find Similar, Copy, Edit, Delete), viewport (Frame, Top View, display mode). **Tooltips** on every toolbar item and icon button after 600 ms, with the shortcut. **File drop**: an image or mesh creates an Import node; a `.terrane` file opens; a `.tpal.json` is added to the library.

**Theme**: modern flat dark interface, as shown in the approved mockup (`docs/mockup/screens-1.png`, `docs/mockup/screens-2.png`; token and class reference `docs/mockup/theme.css`; canvas https://claude.ai/artifact/PvcwMqBd66qq4L6vDGVX11). Tokens in `terrane-ui-kit`. Fonts bundled with licences: Inter (all interface text, sentence case), JetBrains Mono (numeric values and key caps only), Lucide icons (16 px line icons, stroke 1.5). Type scale 11/12/13/15. 4 px spacing grid. Radii: 4 controls, 6 cards and panels, 8 dialogs. **Control heights 26 and 28; the smallest interactive target is 24 x 24** (20 px is used only for non-interactive rows). Borders 1 px. No glass, no blur, no gradients on surfaces or controls; a shadow (0 12 32, 50 % black) only under dialogs and floating panels. Focus ring 2 px accent. Motion 120/200 ms, 0 with Reduce motion. **Dark is the designed theme and the default.** Dark colours: window #17181B; panel (sidebar, inspector, toolbar) #1F2024; card and node body #26282D; row hover #2B2D33; field #141518; viewport and graph canvas #121316 (graph has a 16 px dot grid); separator #2E3036; control border #3D4048; text primary #E7E8EB; text secondary #9A9EA7; accent #3D8BFD (selection, slider fill, focus); accent fill for the primary button #2F6FD0 with white text (4.5:1); selection tint accent at 15 %; success #58C27D; warning #E5A73B; error #F0685F. One solid accent button per window. Selected state is an accent border or accent tint, never an inverted block. Data-kind colours (ports are 10 px circles, wires 1.5 px in the colour of the port they leave): height #C9CCD3, mask #58C27D, water #4AA8E8, color #E58A5A, path #C78BF0, points #E5A73B. Node category colours (3 px bar on top of a node card, 8 px square in the library): landform #8FB86A, erosion #D9895B, water #4AA8E8, snow and sand #B9C4D6, rock #A58F7A, route and path #C78BF0, color #E5708F, life #58C27D, mask #58C27D, output #9A9EA7. Colour is never the only signal: each port also has a label and each status has a word. A Light theme is a second token set with the same accent and the same structure (window #ECECEC, panel #E3E3E5, content #F6F6F7, canvas #DCDCDF, control #FFFFFF, separator #C9C9CD, text #1D1D1F / #5C5C61, accent #0A6CDE); it is built after the dark theme and is first on the cut list for K1. Six accent presets. A unit test checks 4.5:1 contrast for every text/background pair. Modes: Dark (default), Light, Match System. Match System reads the theme from the window system through egui; if that gives nothing it runs `gsettings get org.gnome.desktop.interface color-scheme` once; if that fails it uses Dark. It is best effort on Linux. The app opens with a plain splash screen (name, load steps, progress line), then the About Terrane window when there is no document.

**Accessibility**: labels on every widget and canvas item; full keyboard access; visible focus; UI scale 80-200 %; Reduce motion; Increase contrast; colour is never the only signal. Limits: painting needs a pointer; screen-reader quality depends on AT-SPI and egui.

**HIG checklist** (owned by K1, verified in A11): title bar and unsaved mark; minimum target 24; one meaning per key; context menus; tooltips with shortcuts; file drop; one document per window; toolbar labels and overflow; destructive buttons never default; empty states with one primary button; sheets only for decisions that block.

**Empty states and errors**: inline field validation; node badge + inspector banner + Issues popover; toasts for background events; modal sheets only for unsaved changes, overwrite, revert, recover, out of disk.

**Onboarding**: at start the About Terrane window (version, Check for updates, licences); the Welcome sheet (recents, templates, New Blank, Open) from Help > Welcome. Templates (D3): Blank, Mountain Range, Canyon, Dune Field, River Valley, Island and Coast, Glacial Valley, Imported Heightmap, Rock Outcrop, Cliff Face (Scarp landform + Rock Layers + Rock Joints + Volume Displace with horizontal direction), Layered Construction, Layered Erosion (its ice step is optional and is left out if N14 is cut), Planet / Material Tile. Three coach marks. Help > Node Reference is generated from `NodeSpec`.

**Automation**: `terrane-app [FILE] --template --fixtures --script <file.jsonl> --exit-after-script --screenshot --window-size --ui-scale --theme --no-animations --fixed-dt --config-dir --preview-res --threads --compute --gpu-adapter --gpu-allow-software --dump-ui --record-frames <dir|pipe> --log-json --offscreen`. Script steps: `action`, `click`, `drag`, `key`, `type`, `scroll`, `wait`, `screenshot`, `dump_ui`, `caption`, `assert`. Targets: HitRegistry `label`, `node`/`port`, `pane` + `uv`, `pos`. A failed step writes `failure.png` and the UI dump and exits 1. M1 scripts run on fixture documents (`tests/fixtures/*.terrane`, built from the trial pack, one fixture node per ParamKind). Scripts that need real packs and templates are in Q3.

**Changes from the approved ideas of 2026-12-20.** M2.5: water shows with the height view when View > Water is on (HA1); graph "frame all" never zooms below the zoom where titles are drawn (HA2). M3: per-node time on cards, in the inspector and in the Outline (HL11), histogram behind range sliders (HL12), Replace with, copy and paste of all parameters, node notes (HL13), previews on node cards (HL19), per-node presets (HL2), an Output-adjust group on height outputs (HL18), a drag-to-create sweep test (HL28).

## 5. Build and export

**Build tab**: profile pop-up; Area (whole terrain or region); Resolution 1024 ... 262144 with metres per pixel; tiling and halo readout; context resolution; memory budget with estimated peak; seed; bypass cache; threads (Inherit, Auto, number); compute (Inherit, Auto after benchmark, Auto, CPU only, GPU preferred) with the backend planned for each node; on GPU failure (recompute, stop); run at low priority; output folder template; outputs; estimate of time and disk (output + scratch + refine levels) from the plan formula; Build. During a build: tile grid coloured by state, percent, elapsed, remaining, Cancel, Show Log, Open Folder. Above 4096 tiling is always used. Notices list overrides, Pull inputs read at 8K, and Global nodes whose structure stops at S.

**Profiles**: `{name, res, tile, context_res, region, seed, vary_seed, bypass_cache, mem_budget, threads, compute, low_priority, on_gpu_failure, out_dir, outputs[]}`. Built in: Draft 1K, Preview 4K, Final 8K, Large 16K, Huge 64K, World 256K (tiles only), Region x4.

**CLI**: `terrane eval <project> --node --res --out [--action node:id]`, `info`, `nodes`, `plan`, `build <project> --profile|--profile-json --resume --force --progress json`, `bench`, `convert`, `cache`, `palette extract`, `render`, `gpu info|selftest|bench`. Global flags on every command that evaluates (`eval`, `plan`, `build`, `bench`, `render`, `export`): `--threads N|auto`, `--compute auto|cpu|gpu`, `--gpu-adapter`, `--gpu-mem`, `--gpu-allow-software`; `build` also accepts `--low-priority` and `--accept-driver-change`. `export tempestarium` always evaluates with CPU only. Exit codes: 0 done, 1 error, 2 cancelled, 3 preflight refused.

**Formats**

| Format | Use | Single-file cap | Notes |
|---|---|---|---|
| PNG 16-bit grey, 8-bit RGBA | height, masks, colour | 16384 | streamed by rows; ordered dither for 8-bit |
| WebP lossless 8-bit RGBA | colour maps, masks, previews | 16383 (format limit) | `image-webp` crate; not offered for height (8-bit only) |
| TIFF u16 / f32, BigTIFF above 4 GiB | height | 65536 | strips; smoke-tested in E0a, fallback EXR and tiles |
| OpenEXR f32 / f16 | height + masks, render passes | 16384 | |
| RAW r16 / r32 + JSON sidecar | any | none | written at offsets in any tile order |
| OBJ, binary PLY mesh | terrain and water surface | 4096 x 4096 vertices | regular grid, UVs, optional skirt; water masked to depth > 0 |
| Point cloud CSV, binary PLY | fragments, plants, habitats | streamed | x, y, z, scale, yaw, class, r, g, b |
| SVG | contours from Map Sheet; paths of any path node (roads, rivers, envelopes) | 8192 input | node action; paths are written in world units with a viewBox |

Tile sets: naming tokens `{name} {channel} {x} {y} {row} {col} {lod}`; any tile size including 2^n+1; `shared_edge`; `y_up`. Height normalisation: fixed world range (default) or measured range. Every build writes `manifest.json` with hashes and `complete`.

**Added by the approved ideas of 2026-12-20**: splat map and normal map export (M3, HL1), adaptive mesh as GLB (M3, HL10), seed variants in one build `terrane build --variants N` (M3, HL15), compact graph spec `terrane spec` (M3, HL16), example graph per node `terrane examples render` (M4, HL24), USD scene `.usda` (M4, HL25), live link to Blender over a local socket only (M5, HL31).

### 5.1 Tempestarium: weather export (v1) and climate pack (end phase)

Tempestarium is the user's own weather and climate sandbox (repository kosbrown/Tempestarium, one HTML file). Its "Your own world" panel reads a heightmap and four typed values. The facts below come from its source (`readHeightFile`, `makeWorld`):

- Image: SVG, PNG, WebP or JPG; light = high, dark = low; luminance times alpha; 8 bits. The image is fitted into a 1000 x 1000 square; space outside the image is open sea. Heights are normalised from the darkest to the lightest pixel. An image with less than 2 % range is refused.
- Typed values: Sea level 1-90 % of the normalised range; Highest peak 200-9000 m (land runs from the coast at 0 m to this value); World width 200-5000 km (west to east, the map is square); latitude as a centre value (-70 to 70) or as north and south edges.
- The model grid is 200 x 200 cells. Water joined to the map edge, or a large water body, is sea; small closed water is a lake. Sea is deeper where the image is darker.

**v1, package X1 "Tempestarium export" (M4).** An Output preset and a CLI command `terrane export tempestarium <project> --node <id> --out <dir>`. It writes:
1. `tempestarium-height.png`: 1000 x 1000, 8-bit grey, the whole square terrain, resampled with an area filter. The sea level comes from the Sea Level node when the graph has one, else from a field in the preset. Heights below the sea keep their relative depth, so Tempestarium gets a sea floor. Ordered dither is off (it would add noise to a 200-cell model).
2. `tempestarium-settings.txt` (and the same as JSON): the exact values to type: Sea level in % = round(100 x (sea - min) / (max - min)), Highest peak in m = max height above the sea, World width in km, centre latitude (from the project's latitude setting, which the sun position already uses). Each value is checked against the Tempestarium range and the file says so when a value was clamped.
3. Warnings, in the Build notices and in the settings file: world width under 200 km (Tempestarium's minimum; the default Terrane world is 16.4 km, so a weather export needs a larger world or the user accepts the 200 km reading); sea level outside 1-90 %; peak outside 200-9000 m; terrain range under 2 %.
The export always evaluates with CPU kernels (it is cheap at 1000 px), so the file is equal on every machine. The export does not change Tempestarium. Test: the exporter's own reader repeats the Tempestarium normalisation and sea test in Rust and checks that land fraction and peak agree with the Terrane terrain within one grey level.

**End phase, milestone M5 "End phase: climate pack and GPU second set" (after delivery M4; not part of v1).** The GPU packages GP7 and GP8 are described in 2.10; GP7 starts after N21b, because N21b may change the nodes that GP7 writes kernels for. The climate kernel runs on the CPU, multithreaded through `ops::par`. A native port of the Tempestarium model, so the weather runs inside Terrane and its results drive other nodes. The pack is named `climate` (the name `weather` is taken by the mineral-staining pack N18).
- **N21a Climate kernel** (crate `terrane-climate`, headless): port of the model to Rust: 200 x 200 grid (the grid size becomes a parameter, 100-400), 30-minute steps, sun, heat, wind with a set direction, water vapour, clouds, rain and snow, soil and snow cover; one full year gives four seasonal means. The ERA5 climate tables by latitude are taken from the Tempestarium file with the attribution that the ERA5 licence needs. Ocean currents and tides are a second step (N21c) and are cut first. Test: for the built-in comparison cases, seasonal means agree with the JavaScript model within a stated tolerance (the two run the same steps; exact bit equality is not promised).
- **N21b Climate nodes** (pack `climate`): node **Climate** (inputs height, water; params latitude, wind, season, grid size; locality Global with a fixed small grid, so it is cheap in tiled builds; outputs per season: rainfall, snowfall, temperature, wind speed, wind direction, humidity, cloud cover) and node **Weather State** (one moment: season, day, time). Uses: rainfall drives Hydraulic Erosion rain masks and river discharge; temperature and snowfall drive Snow Cover and Ice Flow; rainfall and temperature drive Habitat (vegetation) in place of the simple climate guess; wind drives Wind Sand. Viewport: the climate outputs show as map layers with the standard gradients.
- **N21c Ocean and tides** (optional): surface currents, sea temperature, tides as extra outputs.
- Limits, stated in the node help: this is a worldbuilding model on a coarse grid, not a forecast and not a full climate model; a terrain under 200 km wide has almost one climate, so the node warns there.

## 6. Milestones and work packages

**The `workPackages` list in the JSON part of this plan is the only source for ownership, dependencies and definitions of done.** The table below is a summary of it.

**State on 2026-12-25:** P0, G1, M0, M1, M2, M2.5, M3, M4 and M5 are done (built and merged); I0 is a standing role; M5 merged by PR #22 on 2026-12-25 (all 11 packages; N21c in the kernel only). The Status column below says this per row; the JSON has `status`, `builtIn`, `report` and `statusNote` for each package and a `milestones` list.

**Order from 2026-12-25.** M5 is merged (PR #22, 2026-12-25; final check and report: `dev/m5-report.md`). The user approved the M5 names on 2026-12-25. The plan has no milestone after M5; the open items of the M5 report stay open. Changes reach `main` only by merged pull requests.

**Order from 2026-12-24.** M4 is merged (PRs #9 to #18, last merge 995faad, PR #18, 2026-12-24). M5 starts next, at the user's request. Each M5 package starts when the packages it depends on (table below) are done; GP7 starts after N21b. Changes reach `main` only by merged pull requests.

**Order from 2026-12-23.** M3 is merged (PR #7, merge 9c0c74f, 2026-12-23). M4 is active. Each M4 package starts when the packages it depends on (table below) are done. Changes reach `main` only by merged pull requests.

**Order from 2026-12-22.** M2.5 is merged (PR #5, merge 5dcad3b, 2026-12-21). M3 is active. Each M3 package starts when the packages it depends on (table below) are done. Changes reach `main` only by merged pull requests.

**Order from 2026-12-20.** M2.5 (Refinements) starts now and must merge before M3 starts. HG2 goes first: the names test accepts proposed rows, so the build agents can register nodes with the proposed labels. Then one agent per crate at a time: basic HR2, then HR3, then HR12, then HR7 (HR7 also changes the GP3 noise kernel; the HR12 kinds run on the CPU because the GP3 kernel declines them); datamaps HR5, then HR6, then HR13; erosion HR4, then HR9; water HR10; path HR11; landform HR14; app viewport HA1 (render bridge and preview requests); graph panel HA2. HR8 (adaptive MFD in `terrane-core` `ops::flow`) goes last, after HR4, HR9, HR10, HR5, HR6 and HR13 (the datamaps crate is free then), because it changes the flow goldens of the water, weather and datamaps packs. The user approves the new names (HG2) before the M2.5 merge. The later ideas HL1-HL31 run in M3, M4 and M5 after the packages they depend on (table below).

**Original order (M0 to M5, done up to M2):** P0 (plan page). M0: E0a, then E0b, then MT1a and GP0 (both hand over their type signatures first), then E1-E8, B1, MT1b and GP1a in parallel, E1d, E1c, E7, GP1c, then E1b (contract trial and freeze, with the thread rules and the engine side of the GPU hook). GP1b runs in M1, GP2-GP4b in M2, GP5 and GP6 in M3, GP7 and GP8 in M5. G1 (name approval) runs during M0. M1 (app shell) starts after E0a/A0; M2 packs start only after E1b **and** G1. M3 after its dependencies. M4 is the delivery; M5 (end phase) follows it. I0 (integrator) runs through all of them, M5 included. Every package: no warnings under `clippy -D warnings`, edits only files it owns, documents public items, ships tests, quick-tier tests finish in 60 s per test with the sizes of section 2.3, uses no name on the deny-list.

| ID | Title | Milestone | Depends on | Status |
|---|---|---|---|---|
| P0 | Plan page (HTML with three diagrams) | Plan | - | Done |
| E0a | Workspace, module lists, spikes, CI, deny-list | M0 | - | Done |
| E0b | Types and contract draft, in-memory backend | M0 | E0a | Done |
| I0 | Integrator (standing) | M0-M5 | E0a | Standing (active) |
| G1 | Name approval gate | M0 | E0b | Done (approved 2026-12-18) |
| E1 | Evaluator (direct mode, levels, fusion, preview) | M0 | E0b, MT1a, GP0 | Done |
| B1 | Tile store | M0 | E0b, MT1a | Done |
| E1c | Tiled request mode | M0 | E1, B1, E1d | Done |
| E2 | Ops: filters, geometry, volume rule | M0 | E0b, MT1a | Done |
| E3 | Noise and scatter | M0 | E0b, MT1a | Done |
| E4 | Flow kernels | M0 | E0b, MT1a | Done |
| E5 | IO | M0 | E0b, MT1a | Done |
| E6 | Project, resources, paint model | M0 | E0b, E8, MT1a | Done |
| E7 | Testkit | M0 | E1, E1c | Done |
| E8 | Colour library | M0 | E0a | Done |
| E1b | Contract trial, fixtures, freeze | M0 | E1, E1c, E7, E2, E3, E6, E1d, GP1a, GP1c | Done |
| E9 | CLI skeleton | M0 | E1b, E5, GP1a | Done |
| Q1a | Kernel benchmarks, first baseline | M0 | E2, E3, E4, B1, L1 | Done |
| MT1a | Parallel helpers (`ops::par`) and thread pools | M0 | E0b | Done |
| MT1b | Job scheduler | M0 | MT1a | Done |
| E1d | Parallel plan executor and backend integration | M0 | E1, MT1b, GP0 | Done |
| GP0 | GPU hook: types, backend choice, fallback, shared WGSL | M0 | E0b | Done |
| GP1a | GPU runtime, core part | M0 | E0a, GP0 | Done |
| GP1c | GPU conformance crate (rule 12) | M0 | E7, GP0, GP1a | Done |
| K1 | UI kit base | M1 | E0a | Done |
| K2 | UI kit editors | M1 | K1, E8 | Done |
| A0 | App hosts and panel trait | M1 | K1, E0b, GP1a | Done |
| A1 | State, actions, undo, engine bridge | M1 | A0, E1, E6 | Done |
| A2 | Automation | M1 | A0, A1 | Done |
| A3 | Graph panel | M1 | K1, A1, A2, E1b | Done |
| A4 | Stack panel | M1 | K1, A1, A2, E1b | Done |
| A5 | Inspector panel | M1 | K1, K2, A1, A2, E1b | Done |
| A6 | Sidebar, toolbar, status bar, welcome | M1 | K1, A1, A2, E1b | Done |
| L1 | Light kernels | M1 | E0b, MT1a | Done |
| V1 | Viewport renderer core | M1 | E0b | Done |
| A7 | Viewport panel and render bridge | M1 | A1, A2, V1, L1, E1c, E1b | Done |
| GP1b | GPU runtime, robustness part | M1 | GP1a | Done |
| N01-N19 | Node packs (one crate each) | M2 | E1b, G1, plus kernels (see JSON) | Done (N14 in the reduced v1 form) |
| V2 | Viewport renderer features | M2 | V1 | Done |
| A8 | Viewport tools | M2 | A5, A7, V2, E6, E1b | Done |
| A10 | Colour library panel | M2 | K2, E8, A1, A2, A6 | Done |
| GP2 | GPU self-test, calibration, measured cost model | M2 | GP1b, E1b | Done |
| GP3 | GPU kernel: noise | M2 | GP1a, GP1c, E1b, E3, N01 | Done |
| GP4a | GPU kernel: blur | M2 | GP1a, GP1c, E1b, E2, N01 | Done |
| GP4b | GPU kernel: thermal erosion tile phase | M2 | GP1a, GP1c, E1b, N11 | Done |
| HG2 | Names for the new nodes (name gate) | M2.5 | G1 | Done (approved 2026-12-21) |
| HR2 | Frequency Bands node (band equalizer) (review R2) | M2.5 | N01, E2, HG2 | Done |
| HR3 | Mask Morphology and Mask Regions nodes (review R3) | M2.5 | N01, E2, HR2, HG2 | Done |
| HR12 | More noise kinds, first set (review R12) | M2.5 | N01, E3, GP3, HR3, HG2 | Done |
| HR7 | Noise octave fade by pixel size (opt-in) (review R7) | M2.5 | N01, E3, GP3, HR12 | Done |
| HR5 | Coastal Fetch data map (review R5) | M2.5 | N16, L1, HG2 | Done |
| HR6 | Landform classes and terrain metrics (review R6) | M2.5 | N16, E4, HR5, HG2 | Done |
| HR13 | Feature Select node and multi-scale curvature (review R13) | M2.5 | N16, HR6, HG2 | Done |
| HR4 | Nonlinear hillslope creep in Hydraulic Erosion (review R4) | M2.5 | N11 | Done |
| HR9 | Bedrock floor and painted outlet mask in Hydraulic Erosion (review R9) | M2.5 | N11, E4, HR4, HG2 | Done |
| HR10 | Flood tools in Water Bodies (review R10) | M2.5 | N12, E4, HG2 | Done |
| HR11 | Path Roughen node (fractal and meander) (review R11) | M2.5 | N03, HG2 | Done |
| HR14 | New Landform kinds (review R14) | M2.5 | N02, HG2 | Done |
| HR8 | Adaptive MFD exponent in ops::flow (review R8) | M2.5 | E4, HR4, HR9, HR10, HR5, HR6, HR13, HG2 | Done |
| HA1 | Water shows with the height view (View > Water) (review A1) | M2.5 | A7, A1, V2, N12 | Done |
| HA2 | Graph frame-all keeps node titles readable (review A2) | M2.5 | A3 | Done |
| B2 | Build planner, driver, export of Output nodes | M3 | E1c, B1, E5, MT1b, GP0 | Done |
| B3 | Tiled export | M3 | E5, B1, MT1a | Done |
| B4 | CLI build commands | M3 | E9, B2, B3, GP1a | Done |
| A9 | Build panel | M3 | A1, A2, A8, B4 | Done |
| L2 | Bake and camera render kernels | M3 | L1, MT1a | Done |
| N20 | Pack render, CLI render and palette | M3 | L2, E9, E1b, G1, N16, N17 | Done |
| A11 | Shell polish, HIG checklist, accessibility | M3 | A3-A10, N08, N09, N17, N20, GP2, GP6 | Done |
| GP5 | GPU kernel: horizon scan (Occlusion) | M3 | GP1b, GP1c, GP2, L1, N16 | Done |
| GP6 | CLI gpu commands and the user's GPU benchmark | M3 | E9, B4, GP2, GP3, GP4a | Done |
| HL1 | Splat map and normal map export (review L1) | M3 | B2, B3, N01 | Done |
| HL2 | Per-node presets (review L2) | M3 | A5, A1, E6, A11 | Done |
| HL3 | Coastline Shaper node (review L3) | M3 | N12, E2, HR10, HR5, HG2 | Done |
| HL4 | Uplift-driven mountain growth in Hydraulic Erosion (review L4) | M3 | N11, HR4, HR9, HR8 | Done |
| HL5 | Random receivers per iteration in the stream-power solve (review L5) | M3 | N11, E4, HL4 | Done |
| HL6 | Stochastic flow accumulation (review L6) | M3 | E4, HR8, B2 | Done |
| HL7 | Branching Gullies node (procedural erosion filter) (review L7) | M3 | N07, E3, HG2 | Done |
| HL8 | Dendritic Noise kind (review L8) | M3 | N01, HR7, HG2 | Done |
| HL9 | Point Stamp node (review L9) | M3 | N08, E3, N15, HG2 | Done |
| HL10 | Adaptive mesh and GLB export (review L10) | M3 | B2, B3, E5, N01, HL1 | Done |
| HL11 | Per-node time in the UI (review L11) | M3 | A1, A3, A5, A6, HA2 | Done |
| HL12 | Histogram behind range sliders (review L12) | M3 | K2, A5, A11 | Done |
| HL13 | Replace node, copy and paste all parameters, node notes (review L13) | M3 | A3, A1, E6, A11, HL11 | Done |
| HL14 | Switch, Wire Point, Send and Receive nodes (review L14) | M3 | N01, A3, E1b, HG2 | Done |
| HL15 | Seed variants in one build (review L15) | M3 | B4, A9 | Done |
| HL16 | Compact graph spec for scripts (review L16) | M3 | E9, E6, B4 | Done |
| HL17 | Talus-limited fill operation (eikonal) (review L17) | M3 | E2, MT1a | Done |
| HL18 | Output-adjust block (pointwise only) (review L18) | M3 | E1, E1b, A5, I0 | Done |
| HL19 | Previews on node cards (review L19) | M3 | A3, A7, HL11, HL13 | Done |
| HL20 | Seamless Tile node (review L20) | M3 | N08, HL9, HG2 | Done |
| HL21 | Gradient Blend and Cliff Boost nodes (review L21) | M3 | N08, HR10, HL20, HG2 | Done |
| HL22 | More noise kinds, second set (review L22) | M3 | N01, E3, HR12, HL8, HG2 | Done |
| HL28 | Drag-to-create registry sweep test (review L28) | M3 | A3, A11, HL14 | Done |
| Q1b | Measured estimates | M4 | Q1a, B4, packs, GP6 | Done |
| Q2 | Scale verification | M4 | B4, N01, N02, N11, GP4a | Done |
| D3 | Templates and feature status file | M4 | N01-N19, E9, A11 | Done |
| Q3 | End-to-end UI suite | M4 | A11, D3 | Done |
| R1 | Human visual review gate | M4 | D3, Q3 | Done |
| D1 | Packaging, README | M4 | Q1b, Q2, A11, Q3, GP6 | Done |
| D2 | Explainer and demo video | M4 | D1, Q3, D3, R1 | Done |
| X1 | Tempestarium export | M4 | E5, E9, MT1a | Done |
| HL24 | Example graph per node, rendered into the docs (review L24) | M4 | D3, E9, B4, Q3 | Done |
| HL25 | USD scene export (review L25) | M4 | HL10, B2, E5, N15, N04, N12 | Done |
| N21a-c | Climate kernel, climate pack, ocean and tides | M5 | see JSON | Done (N21c in the kernel only) |
| GP7 | GPU kernels, second set (erosion tile phase, snow, sand) | M5 | GP4b, N11, N13, N21b, D1 | Done |
| GP8 | GPU light bake and sun shadow | M5 | GP5, L2, N20, D1 | Done |
| HL23 | Droplets with discharge and momentum maps (review L23) | M5 | N11, HL5, D1 | Done |
| HL26 | Terrain Resynthesis node (quilting) (review L26) | M5 | N10, N09, HL20, HG2 | Done |
| HL27 | Strata per block in Rock Layers (review L27) | M5 | N06, E3, HG2 | Done |
| HL29 | Road Network node (review L29) | M5 | N04, E3, HG2 | Done |
| HL30 | Water Flow node (shallow water, virtual pipes) (review L30) | M5 | N12, HR10, HG2 | Done |
| HL31 | Live link to Blender (review L31) | M5 | D1, B2, A11 | Done |

## 7. Coverage matrix (every feature in the user's list)

Status: **v1** = as described; **v1-reduced** = in v1 with the stated limit; **later** = not in v1. The JSON `coverage` list carries the full notes. The group "Approved ideas (2026-12-20)" lists the features of M2.5 and of HL1-HL31; their status is v1 for M2.5, M3 and M4 and later for M5 (after delivery), and the last column names the milestone.

| Group | Feature | Status | Package | Parts and limit |
|---|---|---|---|---|
| Headline | Terrain generation from editable shapes | v1 | N02, N05, N03, N08, A8 | Landform (13 kinds), Sketch Height, Profile Sweep, Layer Stack, Move tool |
| Headline | Hydraulic erosion | v1-reduced | N11 | Drainage is solved at S (max 8192); refine levels sharpen, they add no new rivers. CPU minutes at 8K; multithreaded, but no GPU kernel in v1 (the drainage solve is sequential and always on the CPU) |
| Headline | River simulation | v1-reduced | N12, A8 | River Channel. One channel per guide, no braiding |
| Headline | Dune simulation | v1-reduced | N13 | Wind Sand at 1K-2K; ripples are procedural |
| Headline | Road and spline design | v1-reduced | N04, A8 | Route Grade, Assist action, Path tool. No bridges, tunnels, junctions |
| Headline | Terrain surfacing | v1-reduced | N17, N16, N18 | Palette Map natural mode, data maps, Color Layers, Mineral Staining. Colour only |
| Headline | Graph and stacks | v1 | A3, A4 | Subgraphs later |
| Headline | Live 8K previews | v1-reduced | E1, E1c, V1, A7 | See the three limits in the JSON note |
| Headline | Large terrain builds up to 256K | v1-reduced | B1, E1c, B2, B3, Q2 | Tested in parts; no complete 256K run here; hours unknown until measured |
| Terrains | Geological primitives | v1 | N02 | Landform kinds |
| Terrains | Parametric terrain design | v1 | N02 | Geometry, Silhouette, Deformation, Profile, Blend |
| Terrains | Simplified creation | v1 | N02, N06, A5 | Landform + Surface Style, Expand action |
| Terrains | Vector tools | v1-reduced | N03, N12, A8 | Path nodes, envelopes, lake shapes. No shape booleans |
| Terrains | Road design | v1-reduced | N04, A8 | As the headline item |
| Terrains | Terrain drawing | v1-reduced | N05, E6, A8, V2 | No pressure or smudge; 256-512 px during a stroke |
| Terrains | Volume-preserving surface nodes | v1 | N06, E2 | Holds with masks too; about 1 % of the change above 48 px keep-scale |
| Terrains | Construction (layers editor) | v1 | N08, K2, A5, A8 | Layer Stack; rotated layers above 8K read at 8K |
| Terrains | Rock formation tools | v1-reduced | N06, N07 | No overhangs; rock types are presets |
| Terrains | Terrain transposition | v1 | N08 | Detail Transfer, volume kept in Add mode for all settings |
| Terrains | 3D model import | v1-reduced | N09, E5, V2, A8 | OBJ, glTF, STL; top-down; no mesh colour |
| Terrains | Effect painting | v1 | E1, N05, A5, A8 | mask + strength, Paint button |
| Terrains | Terrain transforms | v1-reduced | N08, A8 | Placement, Move tool; above 8K a rotated source is read at 8K |
| Terrains | World space | later | - | Groundwork only |
| Terrains | Terrain mutations | v1-reduced | E0b, N10, A8 | Variations sheet, Variant node |
| Terrains | 2.7D terrain and displacement | v1-reduced | N10 | Top envelope + overhang mask |
| Terrains | Open-ended creation | v1-reduced | N10, V2, D3 | Pattern, Sphere Noise, Cliff Face template; cliffs are steep heightfields |
| Simulations | Erosion (hydraulic, thermal, gravitational) | v1-reduced | N11, GP4b | Same limit as the headline row; thermal mass exact on the CPU; GPU kernel for the thermal tile phase (within tolerance, on the cut list) |
| Simulations | River simulation with reference heightmap | v1-reduced | N12, E1 | One channel per guide |
| Simulations | Water simulation | v1-reduced | N12, B2, E5 | Static fill; water heightfield and grid mesh export |
| Simulations | Sand simulation | v1-reduced | N13 | One wind direction per node |
| Simulations | Advanced erosion workflows | v1-reduced | N11, N15, N14, D3 | Limited by S; ice step optional |
| Simulations | Thermal erosion | v1 | N11 | All listed options |
| Simulations | Snow simulation | v1 | N13 | No wind transport |
| Simulations | Glacier and ice floe simulation | v1-reduced | N14 | 256-512 grid; first on the cut list |
| Simulations | Glaciation | v1-reduced | N14 | Simple moraine; on the cut list |
| Simulations | Debris simulation | v1-reduced | N15, B2, E5, V2 | Viewport shows a subsample |
| Simulations | Vegetation simulation | v1-reduced | N15 | Static; dots in the viewport |
| Simulations | Ecosystem tools | v1-reduced | N15, K2 | 4 layers x 4 species |
| Simulations | Global simulation masks | v1 | E0b, N15 | Masks kind, Mask Collector, Mask Split |
| Simulations | More snow tools | later | - | Roadmap |
| Color | Color erosion | v1-reduced | N18 | Pigment Transport, steady state at S |
| Color | Layered texturing | v1 | N17, K2 | Color Layers |
| Color | Color library | v1 | E8, A10, K2 | All listed functions |
| Color | Colorize | v1 | N17 | Palette Map; rule-based natural mode |
| Color | Large palette library from real landscapes | v1-reduced | E8 | 2,400 procedural + about 120 curated; not from real data |
| Color | Synth | v1-reduced | N17, A10 | Photo Gradient + Lookup Map; statistical |
| Color | Data maps | v1 | N16, L1, N01 | Slope, Curvature, Soil Cover, Occlusion, Sun Shadow, Sun Exposure |
| Color | Geological maps | v1 | N11, N12, N13, N16 | sediment, soil_flow, wear, snow_depth, flow_dir |
| Color | Water color | v1 | N17 | Water Tint |
| Color | Weathering | v1-reduced | N18 | Mineral Staining at S |
| Color | Rendering as light and shadow baker | v1-reduced | L2, N20 | Horizon and sweep methods, multithreaded CPU in v1; the Occlusion node has a GPU kernel (GP5); GPU Light Bake is later (GP8) |
| Color | Renderer with GI, volume fog, atmosphere | v1-reduced | L2, N20, A11 | One or two bounces; on the cut list |
| Color | Cartography | v1-reduced | N19 | Map Sheet; labels are contour elevations |
| Build | 256K builds | v1-reduced | B2, Q2 | Not run end to end here |
| Build | Hybrid builds | v1 | E1, E1c, B2 | Budget, tiles, base solve + refine levels |
| Build | High-resolution region builds | v1 | B2, A9, A8 | Linked to the full graph |
| Build | Build area and profiles | v1 | B2, B4, A9 | Profile, seed, bypass cache, output, cancel, resume |
| Build | Per-node resolution override | v1 | E1, A5 | 256 to 8192 or Inherit |
| App | HIG layout and behaviour, theme, light/dark, keyboard | v1 | K1, K2, A0-A7, A11 | Screen reader support and Match System are best effort |
| Added by the user | Multithread support | v1 | MT1a, MT1b, E1d, E1c, B2, E7, A11, A9 | One pool, parallel nodes, branches and tiles; thread and low-priority settings; same CPU result for every thread count. Scaling numbers are estimates until Q1a and Q1b |
| Added by the user | GPU support (GPU compute for nodes) | v1-reduced | GP0, GP1a-c, GP2, GP3, GP4a, GP4b, GP5, E1d, B2, B4, A11 | First set: Noise, Blur, Thermal Erosion tile phase (cut third), Occlusion (cut first). `prepare` and the drainage solve stay on the CPU. CPU fallback always. Tested on software Vulkan only; speed unmeasured until the user runs `terrane gpu bench` |
| Added by the user | GPU benchmark on the user's machine | v1 | GP6, A11 | `terrane gpu info`, `selftest`, `bench`; the only source of measured GPU numbers |
| Added by the user | GPU kernels, second set | later | GP7, GP8 | Erosion tile phase, snow, sand, light bake, sun shadow (M5). Flow routing and droplet erosion stay on the CPU |
| Approved ideas (2026-12-20) | Frequency band equalizer | v1 | HR2 | Frequency Bands node (basic). Pull locality; bands coarser than 48 px read a declared LOD region. CPU only. Milestone M2.5. |
| Approved ideas (2026-12-20) | Mask morphology and mask regions | v1 | HR3 | Mask Morphology (Halo), Mask Regions (Global). Area removal, skeleton and centre distance are decided at S, edges refined at full resolution. Milestone M2.5. |
| Approved ideas (2026-12-20) | Nonlinear hillslope creep | v1 | HR4 | Hydraulic Erosion parameters creep and critical slope. Off by default; old projects keep their result. Milestone M2.5. |
| Approved ideas (2026-12-20) | Coastal fetch and wave exposure | v1 | HR5 | Coastal Fetch node (datamaps). Far-field scheme of Occlusion; CPU only. Milestone M2.5. |
| Approved ideas (2026-12-20) | Landform classes and terrain metrics | v1 | HR6 | Landform Classes, Terrain Metrics, Drainage Metrics, Map Clusters. Drainage Metrics and Map Clusters are Global (solved at S). Milestone M2.5. |
| Approved ideas (2026-12-20) | Noise octave fade by pixel size | v1 | HR7 | Noise parameter octave fade, GP3 kernel. Opt-in; off keeps the old result. Milestone M2.5. |
| Approved ideas (2026-12-20) | Adaptive multiple-flow routing | v1 | HR8 | ops::flow adaptive MFD exponent; Water Bodies, Pigment Transport, Drainage Metrics. Changes flow results; option Fixed keeps the old result. Milestone M2.5. |
| Approved ideas (2026-12-20) | Bedrock floor and painted outlets for erosion | v1 | HR9 | Hydraulic Erosion inputs bedrock and outlets, bedrock mode. Defaults keep the old result. Milestone M2.5. |
| Approved ideas (2026-12-20) | Flood tools | v1 | HR10 | Water Bodies flood option: From point, Below level, Smooth over mask. Flood from the map edges is the existing Sea setting Custom level. Milestone M2.5. |
| Approved ideas (2026-12-20) | Natural-looking paths | v1 | HR11 | Path Roughen node (Fractal, Meander). Vector node; hashed on arc length. Milestone M2.5. |
| Approved ideas (2026-12-20) | More noise kinds (first set) | v1 | HR12 | Noise kinds Damped ridged, Damped turbulence, Exponential; cellular Exact edge. CPU only in M2.5 (the GPU kernel declines them). Milestone M2.5. |
| Approved ideas (2026-12-20) | Extra selectors and multi-scale curvature | v1 | HR13 | Feature Select node; Curvature scales. Halo locality. Milestone M2.5. |
| Approved ideas (2026-12-20) | New landform kinds | v1 | HR14 | Landform kinds Cirque, Valley Head, Badlands, Plate Field, Basalt Columns. Milestone M2.5. |
| Approved ideas (2026-12-20) | Water visible with the height view | v1 | HA1 | Viewport, View > Water. Fix of an M2 known issue. Milestone M2.5. |
| Approved ideas (2026-12-20) | Readable graph after frame all | v1 | HA2 | Graph panel. Fix of an M2 known issue. Milestone M2.5. |
| Approved ideas (2026-12-20) | Splat map and normal map export | v1 | HL1 | Output layouts Splat RGBA and Normal map. Engine presets; linear data. Milestone M3. |
| Approved ideas (2026-12-20) | Per-node presets | v1 | HL2 | Inspector preset menu. Milestone M3. |
| Approved ideas (2026-12-20) | Coastline shaping | v1 | HL3 | Coastline Shaper node (water). Beach or cliff profile at the shore. Milestone M3. |
| Approved ideas (2026-12-20) | Uplift-driven mountain growth | v1 | HL4 | Hydraulic Erosion uplift input. Solve at S, as all erosion. Milestone M3. |
| Approved ideas (2026-12-20) | Random receivers in the stream-power solve | v1 | HL5 | Hydraulic Erosion routing option. Milestone M3. |
| Approved ideas (2026-12-20) | Stochastic flow accumulation | v1 | HL6 | ops::flow stochastic. Licence of the reference code is checked first. Milestone M3. |
| Approved ideas (2026-12-20) | Procedural branching gullies | v1 | HL7 | Branching Gullies node (rock). Licence of the reference shader is checked first. Milestone M3. |
| Approved ideas (2026-12-20) | Dendritic pattern | v1 | HL8 | Noise kind Dendritic. CPU only. Milestone M3. |
| Approved ideas (2026-12-20) | Point stamping (craters, islands, volcano fields) | v1 | HL9 | Point Stamp node (compose). Milestone M3. |
| Approved ideas (2026-12-20) | Adaptive mesh and GLB export | v1 | HL10 | Output mesh option, io::glb. Milestone M3. |
| Approved ideas (2026-12-20) | Per-node time in the UI | v1 | HL11 | Graph cards, inspector, Outline. Milestone M3. |
| Approved ideas (2026-12-20) | Histogram behind range sliders | v1 | HL12 | Inspector range widgets. Milestone M3. |
| Approved ideas (2026-12-20) | Replace node, copy parameters, node notes | v1 | HL13 | Graph panel, document format (additive). Milestone M3. |
| Approved ideas (2026-12-20) | Switch, wire point, send and receive | v1 | HL14 | Switch, Wire Point, Send, Receive nodes. Milestone M3. |
| Approved ideas (2026-12-20) | Seed variants in one build | v1 | HL15 | terrane build --variants, Build tab. Milestone M3. |
| Approved ideas (2026-12-20) | Compact graph spec for scripts | v1 | HL16 | terrane spec validate and make. Milestone M3. |
| Approved ideas (2026-12-20) | Talus-limited fill | v1 | HL17 | ops::talus_fill. Core operation for later nodes. Milestone M3. |
| Approved ideas (2026-12-20) | Output-adjust block | v1 | HL18 | Adjust group on height outputs. Pointwise only; additive contract change. Milestone M3. |
| Approved ideas (2026-12-20) | Previews on node cards | v1 | HL19 | Graph panel. Milestone M3. |
| Approved ideas (2026-12-20) | Seamless tiling of any field | v1 | HL20 | Seamless Tile node (compose). Global. Milestone M3. |
| Approved ideas (2026-12-20) | Gradient-domain blend and cliff boost | v1 | HL21 | Gradient Blend, Cliff Boost nodes (compose). Global solve at S. Milestone M3. |
| Approved ideas (2026-12-20) | More noise kinds (second set) | v1 | HL22 | Noise kinds Gabor, Phasor, Wavelet. CPU only. Milestone M3. |
| Approved ideas (2026-12-20) | Droplets with discharge and momentum | later | HL23 | Hydraulic Erosion droplet step. Milestone M5. |
| Approved ideas (2026-12-20) | Example graph per node | v1 | HL24 | assets/examples, terrane examples render. Milestone M4. |
| Approved ideas (2026-12-20) | USD scene export | v1 | HL25 | Output format .usda. Milestone M4. |
| Approved ideas (2026-12-20) | Terrain resynthesis from patches | later | HL26 | Terrain Resynthesis node (form3d). Milestone M5. |
| Approved ideas (2026-12-20) | Strata per block | later | HL27 | Rock Layers mode Per block. Milestone M5. |
| Approved ideas (2026-12-20) | Drag-to-create sweep test | v1 | HL28 | Graph panel test. Test only. Milestone M3. |
| Approved ideas (2026-12-20) | Road network between several towns | later | HL29 | Road Network node (route). Milestone M5. |
| Approved ideas (2026-12-20) | Shallow-water flow | later | HL30 | Water Flow node (water). CPU reference first. Milestone M5. |
| Approved ideas (2026-12-20) | Live link to Blender | later | HL31 | Watched-folder export, local socket, add-on. Local connections only. Milestone M5. |

## 8. Risks and mitigations

See the JSON `risks` list (42 items; 10 are about threads and GPU compute; 8 are about the approved ideas of 2026-12-20 and are listed at the end of this section). The five largest: the contract freeze; unmeasured performance; the limit of simulated structure at S; no complete 256K run; and the amount of work (132 packages in the JSON list; the thread model and GPU compute add 15 of them, the approved ideas of 2026-12-20 add 47). Cut order if time runs short: refine levels above 32K are not cut (they are required for honest 256K erosion); cut instead, in this order (the GPU pieces come first, because every node still works on the CPU without them): GP5 (horizon-scan GPU kernel), the measured cost model in GP2 (static size thresholds stay), GP4b (thermal GPU kernel); then: Ice pack, Camera View render, Habitat Layers table, Map Sheet labels and SVG, Assist route, Contour Surface.

**Risks added on 2026-12-20 (approved ideas):**

35. HR8 changes the flow results of several packs (water, weather, datamaps) and the look of old projects that use them. Mitigation: HR8 runs last in M2.5, after the other packages that touch erosion, water and datamaps. Each changed node raises impl_version and gets the option Fixed, which keeps the old result bit for bit. The new goldens are blessed in one commit and the images are looked at.
36. The octave fade (HR7) would change the result of every old project with a Noise node. Mitigation: The fade is opt-in (default off), so old projects keep their bits and Noise keeps its impl_version. If the default ever changes, impl_version must rise. The GP3 kernel gets the same fade and rule 12 covers it.
37. The new noise kinds and other new nodes have no GPU kernel, so previews of graphs that use them stay on the CPU. Mitigation: The GP3 kernel declines the new kinds; the CPU path is the reference and is multithreaded; the docs list CPU-only kinds. A GPU port can come with the second GPU set.
38. The new labels are not approved when the build agents start, and the names test fails for unapproved type ids. Mitigation: HG2 first changes the names test to accept proposed rows; a strict check fails on proposed rows at the M2.5 merge. Renames are cheap until the merge.
39. Clean-room breach: code, docs text or labels from Hesiod (GPL-3.0) or HighMap (LGPL-2.1) enter Terrane. Mitigation: Agents work only from the papers and articles that the plan cites; they do not open the Hesiod or HighMap sources; the integrator checks new text and code for copied labels; L6 and L7 start with a licence check of their reference code.
40. M2.5 adds 16 packages before M3 and delays the builds and the delivery. Mitigation: Packages run in parallel per crate. If M2.5 runs long, these move to M3 in this order: HR14, HR13, the Map Clusters part of HR6, HR12. HA1, HA2, HR2, HR3 and HR4 are not moved.
41. New Global nodes (Mask Regions, Drainage Metrics, Map Clusters, Seamless Tile, Gradient Blend) decide their structure at S, so detail below one S pixel is lost. Mitigation: Their eval refines edges at full resolution where the method allows it; the docs state the limit; rule 3b tests the coarse path.
42. The viewport change of HA1 asks for a second output in the same preview request; a wrong request could evaluate the node twice and halve the preview speed. Mitigation: One request with two wanted outputs; a test counts the evaluations of the node per rung (must be 1).

## 9. Test strategy

- **Node conformance**: the 12 rules of 2.3, per pack (`check_pack`) in the quick tier, registry-wide in the full tier. Sizes per locality; coarse-path set-up (rule 3b) for every Global, Halo-fallback and far-field node.
- **Contract trial** (E1b): one node per locality and data kind, tiled and direct, before the freeze.
- **Golden images**: `tests/golden/<node>/<case>.png`, 256 x 256, 16-bit, tolerance 2/65535, plus hillshade PNG. Cap 200 files.
- **Analytic tests** per pack (talus cone, Halfar, sinuosity, wall shadow length, pyramid rasterisation, contour counts, volume with and without mask, 4096-cell flat at 4000 m for flow routing, dense scatter at several tile splits).
- **IO**: proptest round trips; stitch test; sparse large-offset tests; ImageMagick `identify`.
- **Build**: tiled against direct at 4096; resume after kill; cancel; memory cap with app + child; plan arithmetic; scratch preflight; Q2 scale runs.
- **UI tier A** (`cargo test`, no X server): kittest host with its own lavapipe device; panel crates test without wgpu through HitRegistry queries. **UI tier B**: `xvfb-run` with scripts.
- **UI goldens**: ImageMagick compare, under 0.5 % differing pixels, light and dark; Mesa version pinned in the manifest.
- **Smoke scripts** on fixtures (M1-M3): `open_fixture`, `graph_edit_undo`, `inspector_params`, `stack_reorder`, `spline_edit`, `paint_mask`, `transform_gizmo`, `region_build`, `color_library`, `keyboard_only`. On real packs and templates (A11, Q3): `new_template`, `layers`, `theme_light_dark`, `error_missing_file`, and the e2e scripts.
- **Performance**: criterion benches per crate; Q1a baseline after M0; Q1b full tables; 25 % regression gate; a Q1b check that the Mountain Range template reaches the 8K rung within the 7.5 GB budget.
- **CI**: quick tier under 15 minutes for changed crates; full tier in release, nightly and at merges.
- **Threads** (2.9), all on the CPU path: same hash for 1 and 4 threads per node (2 and 7 threads for one parameter set) and for a 4096 build at 1 and 4 threads; the backend plan is equal for 1 and 4 threads; `loom` models of the job scheduler; a random-graph stress test with cancels under a watchdog (no deadlock, at most T running jobs, cancel latency, nesting depth); a wide graph under a 2 GB budget; a thread-count check during an export; ThreadSanitizer as a nightly job that reports and does not gate.
- **GPU** (2.10): rule 12 for every kernel on lavapipe in strict mode (one process, one device, `--test-threads=1`, `LP_NUM_THREADS=2`); fault injection for every `GpuError`, also in the middle of a tiled request; a stale-kernel test (`impl_version` mismatch); a test that the stream mask of a noise to Hydraulic Erosion graph is bit-equal for `--compute cpu` and for forced GPU; a 4096 tiled build with the GPU path forced on the software adapter, compared with the CPU build at kernel tolerance and checked for seams; a simulated loss of the viewport device; no speed test on this machine. `terrane gpu bench` is run by the user on real hardware and its report is added to `docs/perf/gpu/`.

## 10. Decisions only the user can make

1. Accept partial proof of 256K (full 16K and 32K, sparse 256K blocks, one 256K tile row)? Recommended: yes.
2. Accept the palette substitute (2,400 procedural + about 120 curated, not from real landscapes)? Recommended: yes.
3. Approve the node names (gate G1) before any pack is written. Recommended: review `docs/names.md` once; add any name you know from another product to the deny-list.
4. Cut order: first the GPU pieces of section 8 (GP5, the measured cost model, GP4b), then Ice pack, Camera View render, Habitat Layers table, Map Sheet labels and SVG, Assist route, Contour Surface. Recommended: accept.
5. Default context resolution: 4096, with 8192 in the Final and World profiles. Recommended: yes.
6. Default preview simulation resolution: 1024 (fast, main structure matches the build) or "Same as build" (exact, slower). Recommended: 1024.
7. Default world: 16,384 m square, heights 0 to 4,096 m. Recommended: yes.
8. Linux conventions: in-window menu bar, Ctrl as the primary modifier, in-app file browser. Recommended: yes. Changed on 2026-12-27 by a request of the owner: the file dialogs of the desktop (XDG portal) are the default; the in-app browser is the fallback, and scripts and `--offscreen` always use it.
9. Default build output precision: 16-bit exports, float store up to 64K, 16-bit store at 256K. Recommended: yes.
10. Product licence (the LICENSE file in D1). Recommended: decide before D1; proprietary "all rights reserved" by default if no choice is made, because an open licence cannot be taken back.
11. Visual review (gate R1): who looks at the contact sheets of landform kinds, surface styles, palettes and templates, and when. Recommended: the user, once, after Q3; allow one round of tuning.
12. Delivery details: silent captioned demo video, English-only UI, tar.gz as the guaranteed package. Recommended: yes.
13. Default backend. Preview: Auto (GPU where a kernel exists and passed the self-test; results within tolerance of the CPU; rivers and lakes are equal to the CPU result in every case). Final builds: "Auto after benchmark" (CPU until `terrane gpu bench` has run on that adapter and driver, then Auto) or always CPU only (bit-exact on every machine, slower)? Recommended: preview Auto, builds "Auto after benchmark", with "CPU only" as one switch in the profile.
14. GPU proof: the GPU path is tested only on software Vulkan here. Will you run `terrane gpu bench` on a machine with a real GPU and send the report, once when the first kernels land (M2) and once before delivery? Recommended: yes; without it v1 ships with every GPU speed figure marked as an estimate, and builds stay on the CPU by default.
15. First GPU set and its cut order: Noise, Blur, Thermal Erosion tile phase, then Occlusion; `prepare` of every simulation (the drainage solve of Hydraulic Erosion included) stays on the multithreaded CPU; cuts in the order of section 8; second set in M5. Recommended: accept.

16. **Answered 2026-12-20.** Approve the ideas of the clean-room review of Hesiod: R2-R14, L1-L31, N1 (keep Clamp, Constant, Remap, Path, Path Resample, Slope), A1 (water with the height view) and A2 (readable graph after frame all)? Answer: approve all, deny none. Planned as M2.5 and HL1-HL31 (section 11).
17. **Answered 2026-12-21 (gate HG2).** Approve the new labels, type ids and option names in `docs/names.md` (status "proposed 2026-12-20, awaiting approval")? Answer: "Approve all names". All 47 rows of the HG2 table are approved, the HL rows included (commit 81beac1).

## 11. Critic findings and answers

Blockers and majors are all resolved in the plan text above. One line each:

1. **(blocker) All packs in one crate, one target directory.** Accepted. One crate per pack, simulation kernels inside the pack, thin `terrane-nodes`, own worktree and target per agent, `check_pack` per pack, registry-wide run only at integration (2.1). Extended to the app: one crate per panel, no wgpu in panels.
2. **(blocker) Contract frozen before any Global/Pull/Vector node exists; E0 too large.** Accepted. E0 split into E0a and E0b; `EvalCtx` wraps `&dyn CtxBackend`; new package E1b runs a trial node per locality and data kind through E1, E1c and E7; freeze only after E1b (2.3).
3. **(major) No hook for node-specific commands.** Accepted. `NodeSpec.actions`, `run_action`, `ActionResult`; inspector renders them; `propose` moved to core.
4. **(major) Pull nodes break planning and the 3-row bound.** Accepted. `input_regions`; fetch outside it is an error; footprints over 4 tile rows fall back to a world field at 8K with a notice; limit stated for Placement (2.5).
5. **(major) 64x upsample cannot sharpen; detail re-added on river beds; aliasing in `down`.** Accepted. Refine levels at x4 steps, supersampled context inputs, detail damping by deposit and channel masks (2.5, 3.11). If the levels are cut, the coverage note changes as written in 2.5.
6. **(major) Conformance never exercises the coarse path.** Accepted. Rule 3b: forced context resolution /4 and /16, halo cap 32, odd offsets, 3 x 3 tiles; reference is direct mode at the same context resolution; full-resolution accuracy is reported.
7. **(major) Direct mode at 8K does not fit the budget.** Accepted. Tiled mode above 4096 including the preview, tiles streamed to viewport pages, chain fusion, 16-bit float colour cache, app cache shrinks to 1 GB during a build, B1 and tiled mode moved to M0 (2.4).
8. **(major) Scratch I/O and the 1.6 h estimate.** Accepted. Materialisation rule, direct evaluation of Pointwise upstream on padded tiles, scratch in the preflight, time as a formula, 256K hours marked unknown until Q1b.
9. **(major) Dev profile too slow for tests.** Accepted. opt-level 3 for core, light and packs; dependencies at 2; conformance sizes per class; quick and full CI tiers.
10. **(major) Simulation layout changes between preview rungs.** Accepted. Stable layout (never below S), hierarchical routing from base level 512, `preview_sim_res`, structural coherence test (2.5, rule 4).
11. **(major) Texture formats and pages.** Accepted. R32Float with `textureLoad`, array-texture pages with gutters, CPU mips, no optional features, page-boundary test (2.7).
12. **(major) Tier A harness and AccessKit under Xvfb.** Accepted. `AppCore::ui` without eframe types, kittest host with its own device, HitRegistry targets, explicit `enable_accesskit` (2.8, A0).
13. **(major) Wrong or missing dependencies.** Accepted. Table and JSON corrected; fixtures replace templates in M1; module lists belong to E0a only; Q1 owns only docs/perf and tools/bench.
14. **(major) Manifests and hot files.** Accepted. E0a declares benches and dev-dependencies; integrator role I0 with request files; full enums at the start plus `Action::Panel` and `Edit::Custom`; one Panel trait.
15. **(major) Pixel alignment and per-input halos.** Accepted. `align_px`, `halo_m(.., input)`, rotated grids only in `prepare`.
16. **(major) Water and River tile phases.** Accepted. Constrained local flood with outlet clamp and declared halo; river bank levels stored in `prepare`.
17. **(minor) Epsilon fill in f32.** Accepted. No epsilon; labelled flood plus integer flat resolution; test with a 4096-cell flat at 4000 m.
18. **(minor) Fetch from rayon threads.** Accepted. Fetch is a lookup of pre-fetched regions, entry thread only.
19. **(minor) Scatter passes.** Accepted. Undecided points dropped; halo 4 x r.
20. **(minor) Graph frame target and lavapipe goldens.** Accepted. Release-only gate, culling; A0 measures software frame time; Mesa version pinned, goldens skipped on mismatch.
21. **(minor) Horizon scan and sun sweep cost.** Accepted. Half-resolution AO and bounce by default, 8 far directions, sun-aligned coarse grid, both in Q1a.
22. **(blocker) Node names.** Accepted. All flagged names changed, plus neighbouring ones as a precaution (3). Deny-list file and CI test in E0a. Gate G1 before N01-N20. I cannot verify every remaining name against every product; that is what G1 is for.
23. **(major) Volume rule broken by the framework mask.** Accepted. Surface nodes are not framework-maskable; mask applied before the high-pass; volume test with a painted mask.
24. **(major) Detail Transfer volume.** Accepted. High-pass again after modulation; test with `match_amplitude = 1`, `slope_adapt = 1`.
25. **(major) Species masks, per-layer outputs, per-layer masks.** Accepted. Open `user.` mask keys, fixed `species_0..7` and `layer_0..3` outputs, `LayerList.inputs` with several variadic inputs; both shapes are in the E1b trial.
26. **(major) Scene Render and SVG as outputs.** Accepted. Both are node actions; Camera View's `eval` is a pass-through. No new locality.
27. **(major) "Preview predicts the build" and "interactive at 256-1K".** Accepted. Limits stated in the coverage row; stable layout; tiled rungs instead of stopping the ladder; Q1b budget check.
28. **(major) Inconsistent erosion statuses.** Accepted. Both rows are v1-reduced; the ice step in the Layered Erosion template is optional.
29. **(major) M1 packages need templates and packs.** Accepted. Fixture documents from the trial pack; real-pack scripts moved to A11 and Q3.
30. **(major) No CI before D1; Q1 too late.** Accepted. `xtask ci` in E0a; Q1a after M0, Q1b in M4.
31. **(major) Conformance cannot fit the time budget.** Accepted. Same answer as 9: sizes in `ConformanceCfg`, two tiers, written into the contract document.
32. **(major) Features without an owner.** Accepted. Assist route, Expand, Use viewport sun, Make palette, Flatten strokes, Export SVG are node actions (owner: the pack; buttons: A5). Convert insertion: A3. Output-node export for direct and tiled builds including meshes and points: B2 (`build/export.rs`). Match System: K1 with the stated fallback.
33. **(minor) Soil flow map; lakes from a path.** Accepted. Standard output `soil_flow`; `lake_shapes` input on Water Bodies.
34. **(minor) Cliff workflow undefined.** Accepted. Template "Cliff Face" in D3; the row says cliffs are steep heightfields.
35. **(minor) HIG gaps.** Accepted. HIG checklist in section 4, owned by K1 and verified in A11.
36. **(minor) Table and JSON disagree.** Accepted. The JSON is the only source; the table is a summary; D1 depends on A11 and Q3.
37. **(minor) Missing decisions and the plan page.** Accepted. Decisions 10 and 11; package P0 renders this plan as one HTML page with three diagrams before the build phase.

### Change of 2026-12-18: GPU support and multithread support

The user asked for GPU support and multithread support. The architect's addition (sections 2.9 and 2.10) was reviewed by two critics. Findings that both critics made are listed once.

38. **(blocker) The GPU hook is synchronous, but pool threads may never wait.** Accepted. Kernels run on the GPU lane thread, the only evaluation thread that may block; CPU parts of a kernel run in the pool through `gx.cpu`; one GPU job in flight in v1; `CtxBackend: Send` and a discard call are in the contract (2.9, 2.10, E0b, GP0).
39. **(blocker) Under Auto the backend depended on the thread count and the request size.** Accepted. The backend is fixed in the planning step, once per preview session or build, from static inputs; the thread count is not an input. Equal-bits promises for thread counts are for a fixed backend plan and are tested with `--compute cpu`; a test checks that the backend plan is equal for 1 and 4 threads.
40. **(blocker) The hook would freeze after a trial of two kernels of two kinds.** Accepted, with the second of the two offered fixes: only the engine side freezes in E1b; the kernel-side traits stay a draft owned by GP0 until GP4b (Global node) and GP5 (far field) have merged. `upload_raw` was added for tables, pyramids and state. Not accepted: two more trial kernels before the freeze. Reason: they would put more GPU work on the path that every pack waits for, and the later freeze costs nothing because no pack uses these traits.
41. **(major) Cache key and fallback did not fit together.** Accepted. One rule for preview and builds: a failed attempt is discarded, the request is cancelled and planned again with the kernel off; nothing is stored under a GPU tag unless the GPU made it; budget pressure makes a job wait and never changes the backend; a self-test or calibration result takes effect at the next edit or build. Tests in E1d and GP1c (fault at tile 5 of 16).
42. **(major) A silent fallback hides failures in tests; the 10 s watchdog was per job.** Accepted. Strict mode `TERRANE_GPU_STRICT=1`; tests assert that the kernel ran on the GPU; the watchdog is per checkpoint and is 100 s on software adapters.
43. **(major) Single long dispatches stall the desktop and break cancel.** Accepted. Sliced dispatch is a runtime rule (`dispatch_rows`, strips of about 20-50 ms, fixed 64 rows on software); the benchmark reports the longest dispatch.
44. **(major) "A lost compute device cannot take the window down" is an overclaim; clean out-of-memory errors are not reliable.** Accepted. The text now says what the own device does and does not protect against; A0 gets a device-lost handler on the viewport device (autosave and banner); the budget is the defence and the retry is best effort.
45. **(major) The 2 GiB GPU budget was a guess and ignored host memory.** Accepted. Heap sizes are read through the Vulkan handle (checked in the E0a spike; 512 MiB when unknown); Auto is min(2 GiB, 40 % of the heap) minus the viewport estimate; staging buffers, and the whole pool on integrated and software adapters, are charged to the RAM budget.
46. **(major) The memory reservation left out pinned outputs, channels, `prepare` states and the child budget.** Accepted. Reservation = pinned inputs + outputs by kind + scratch; consumer reference counts; depth-first order of ready jobs; the planner subtracts the tile cache and `prepare` states; the example was redone for the build child (3 workers, estimate); wide-graph test.
47. **(major) Ownership cycles: scheduler against `Budget`, backend against `CostTable`.** Accepted. `sched.rs` defines the traits `Reserve` and `CancelFlag`, and E1's types implement them; GP0 owns `CostModel` and `CostTable`, GP2 only supplies the measured model. Not accepted: a dependency of B2 on GP2. Reason: B2 reads cost values through the `CostModel` trait of GP0, so the cut of the measured model cannot block the build driver.
48. **(major) `ops::par` was too small and the clippy rule covered only packs.** Accepted. Added `for_rows_mut_n`, `for_blocks_collect`, `for_each_chunk`, `map_chunks`, `join`, `sort_by_key`; helpers can be added on request; the rule covers core, light, packs and the climate crates; L2, E5, E6, B3, X1, N21a and N21b got the thread rules.
49. **(major) Work stealing can invert latency and deepen stacks; a bounded IO channel blocks pool threads.** Accepted in part. Run tokens cap started jobs at T, pool stacks are 8 MB, pending writes count in the tile window, and the stress test checks cancel latency and nesting depth. Stealing between jobs cannot be removed inside one rayon pool; the plan says so and measures the depth.
50. **(major) Thermal Erosion is a Global node; a tile-phase kernel may accelerate little.** Accepted. 3.11 now says how the iterations split; `prepare` stays on the CPU; the speed-up claim is for the tile phase only and the text says that rungs at or below S do not gain.
51. **(major) Wrong or unanchored numbers.** Accepted. Hydraulic graphs: no gain in v1; the branch row was corrected; the GPU column names its assumption (mid-range discrete GPU, transfer included); a note covers the 3 threads of the app.
52. **(major) One GPU fault or a driver update could discard days of tiles; final builds would default to an unproved path.** Accepted. Three retries per tile; `on_gpu_failure = stop` above 256 tiles; a resume after a driver change asks (`--accept-driver-change`); builds default to "Auto after benchmark" (decision 13).
53. **(major) WGSL has no f64 or i64; contraction and rounding flip discontinuous outputs; "fraction of the range" was undefined.** Accepted. E3 defines noise coordinates without f64 (integer and fixed-point steps, documented for the port); `GpuTol` has `outlier_fraction` and a per-output scale; id outputs are never produced by GPU kernels.
54. **(major) GP1, MT1, E1 and GP4 were too large.** Accepted. Split into GP1a and GP1b, MT1a and MT1b, E1 and the new E1d, GP4a and GP4b.
55. **(major) Crate and dependency statements could not all be true.** Accepted. The shared WGSL text moved into `terrane-core::gpu`; rule 12 is the separate crate `terrane-testkit-gpu`; `gpu-kernels` depends on core and light; the CLI has a `gpu` feature; `target-gpu` has a stated use; the check is `cargo tree -e normal`; kernel tests depend on one pack only.
56. **(major) A GPU tolerance grows through discrete nodes: rivers and lakes could differ between machines.** Accepted. `prepare` and every context pass always run on the CPU, so structure is bit-equal for every compute setting; the remaining limit (scatter points, contour lines, ids after a GPU node) is stated; a test compares the stream mask for CPU and forced GPU.
57. **(major) Reusing a resident GPU buffer between nodes gives wrong data.** Accepted by removal: no buffer is reused between nodes in v1. Not accepted: an `input()` call with residency lookup. Reason: without reuse it has no purpose, and the kernel-side traits are still a draft when it is needed.
58. **(major) The thread numbers contradicted each other.** Accepted. One table with C = available parallelism: app C - 1, CLI C, build child C - 1 with the app preview at 1 thread; several windows are several processes.
59. **(major) plan.html kept false statements.** Accepted for the text: the fact cards, the limits, the diagram labels, the counts, the cut list, risks and decisions were corrected. Not accepted: redrawing the crate diagram and the milestone chart and adding table rows. Reason: the page keeps the layout of the first plan (earlier additions were added as cards too); the page says which packages the chart does not show and points to plan.json.
60. **(major) The end phase was not planned for.** Accepted. GP7 depends on N21b; M5 is renamed; I0 runs to M5; the climate kernel is CPU with the thread rules; GP8 includes GP5 if GP5 was cut (GP7 likewise for GP4b); X1 always exports with CPU kernels.
61. **(minor) lavapipe threads and shader compile times make timing tests flaky.** Accepted. One process, one device, `--test-threads=1`, `LP_NUM_THREADS=2`; the E0a spike measures compile and dispatch time before the cancel gate is fixed.
62. **(minor) The child thread sum and the rayon global pool.** Accepted. Thread numbers are clamped to C; the global pool is built with 1 thread and encoders run inside the evaluation pool. Not accepted: a test that the global pool is never started. Reason: a library can touch it without notice; a 1-thread global pool is the safer guard, and a test counts the threads.
63. **(minor) Package count.** Accepted. The JSON list has 85 packages; 15 are new.
64. **(minor) Idle IO class; four thread counts for every node.** Accepted. The IO class is best effort; 2 and 7 threads run on one parameter set per node.
65. **(minor) Statements left unqualified (Pointwise bit-exact, cancel 100 ms, thermal mass, materialisation).** Accepted. Each now names the CPU path or rule 12; a GPU node ends a fused chain and counts as a layer.
66. **(minor) Tables, cut orders and old risks disagreed.** Accepted. Section 7 and the JSON coverage list have the same four new rows; decision 4, the old risks about the lavapipe pool, the shared target and the package count, and the E7 scope were updated.
67. **(minor) CLI, profile and settings gaps.** Accepted. Global flags on every evaluating command; the GPU memory budget is a setting and a flag, not a profile field; A11 depends on GP2 and GP6; the app has `--gpu-allow-software`; a resume reads backends from the journal; a stale kernel is taken off and reported, and fails CI only in the full tier at the end of a milestone.

### Change of 2026-12-20: approved ideas from the Hesiod review

**What happened.** M2 merged on 2026-12-20 (PR #4). Before M3 the user paused and read the clean-room review `docs/research/hesiod-review.md`. Hesiod is a free node-based terrain tool. The review lists 14 ideas that fit M2 (R1-R14), 31 ideas for M3 to M5 (L1-L31), a name question (N1) and two app issues found at the M2 merge (A1, A2). On 2026-12-20 the user approved all of them and denied none.

**What was approved.**
- R1, the River Channel floodplain seam fix, is already done: the lead fixed it at the M2 merge (River Channel `impl_version` 2). Section 3.12 now says how the levels are blended.
- R2-R14, A1 and A2 form the new milestone **M2.5 (Refinements)** between M2 and M3. It starts now and merges before M3 starts.
- L1-L31 are placed in M3, M4 and M5 as the review proposes. L10 (adaptive mesh and GLB) could be M3 or M4; it is in M3, because B2 writes the Output export path and the build manifest in M3, and the USD export (M4) reuses the mesh.
- N1: the six labels Clamp, Constant, Remap, Path, Path Resample and Slope stay. Another free tool uses the same words, but they are generic and describe what the node does. "Hesiod" does not go on `tools/names/deny.txt`, because the scan covers the docs and the review names it.

**ID mapping.** The review's IDs R1, L1 and L2 are already used in this plan (R1 is the human visual review gate; L1 and L2 are the light kernels). The new packages therefore use the prefix H and keep the review number:

| Review ID | Package | Title | Milestone |
|---|---|---|---|
| R1 | (done) | River Channel floodplain seam fix, at the M2 merge | M2 |
| R2 | HR2 | Frequency Bands node (band equalizer) | M2.5 |
| R3 | HR3 | Mask Morphology and Mask Regions nodes | M2.5 |
| R4 | HR4 | Nonlinear hillslope creep in Hydraulic Erosion | M2.5 |
| R5 | HR5 | Coastal Fetch data map | M2.5 |
| R6 | HR6 | Landform classes and terrain metrics | M2.5 |
| R7 | HR7 | Noise octave fade by pixel size (opt-in) | M2.5 |
| R8 | HR8 | Adaptive MFD exponent in ops::flow | M2.5 |
| R9 | HR9 | Bedrock floor and painted outlet mask in Hydraulic Erosion | M2.5 |
| R10 | HR10 | Flood tools in Water Bodies | M2.5 |
| R11 | HR11 | Path Roughen node (fractal and meander) | M2.5 |
| R12 | HR12 | More noise kinds, first set | M2.5 |
| R13 | HR13 | Feature Select node and multi-scale curvature | M2.5 |
| R14 | HR14 | New Landform kinds | M2.5 |
| A1 | HA1 | Water shows with the height view (View > Water) | M2.5 |
| A2 | HA2 | Graph frame-all keeps node titles readable | M2.5 |
| L1 | HL1 | Splat map and normal map export | M3 |
| L2 | HL2 | Per-node presets | M3 |
| L3 | HL3 | Coastline Shaper node | M3 |
| L4 | HL4 | Uplift-driven mountain growth in Hydraulic Erosion | M3 |
| L5 | HL5 | Random receivers per iteration in the stream-power solve | M3 |
| L6 | HL6 | Stochastic flow accumulation | M3 |
| L7 | HL7 | Branching Gullies node (procedural erosion filter) | M3 |
| L8 | HL8 | Dendritic Noise kind | M3 |
| L9 | HL9 | Point Stamp node | M3 |
| L10 | HL10 | Adaptive mesh and GLB export | M3 |
| L11 | HL11 | Per-node time in the UI | M3 |
| L12 | HL12 | Histogram behind range sliders | M3 |
| L13 | HL13 | Replace node, copy and paste all parameters, node notes | M3 |
| L14 | HL14 | Switch, Wire Point, Send and Receive nodes | M3 |
| L15 | HL15 | Seed variants in one build | M3 |
| L16 | HL16 | Compact graph spec for scripts | M3 |
| L17 | HL17 | Talus-limited fill operation (eikonal) | M3 |
| L18 | HL18 | Output-adjust block (pointwise only) | M3 |
| L19 | HL19 | Previews on node cards | M3 |
| L20 | HL20 | Seamless Tile node | M3 |
| L21 | HL21 | Gradient Blend and Cliff Boost nodes | M3 |
| L22 | HL22 | More noise kinds, second set | M3 |
| L23 | HL23 | Droplets with discharge and momentum maps | M5 |
| L24 | HL24 | Example graph per node, rendered into the docs | M4 |
| L25 | HL25 | USD scene export | M4 |
| L26 | HL26 | Terrain Resynthesis node (quilting) | M5 |
| L27 | HL27 | Strata per block in Rock Layers | M5 |
| L28 | HL28 | Drag-to-create registry sweep test | M3 |
| L29 | HL29 | Road Network node | M5 |
| L30 | HL30 | Water Flow node (shallow water, virtual pipes) | M5 |
| L31 | HL31 | Live link to Blender | M5 |
| N1 | HG2 | Decision recorded in the name gate | M2.5 |
| (new) | HG2 | Names for the new nodes (name gate like G1) | M2.5 |

**Clean-room rule.** Hesiod is GPL-3.0; its library HighMap is LGPL-2.1. Terrane copies, translates or closely paraphrases no code, docs text, presets, example graphs or distinctive labels of either. The plan text is in our own words. Each package names the published papers and articles to implement from (the review's section 4 lists them). Agents do not open the Hesiod or HighMap sources. Permissive references that the review lists (for example oargudo/terrain-descriptors, MIT) may be read; their notice goes into `THIRD-PARTY.md` if any part is followed. The review's list of sources that must not be copied (for example soillib, LGPL-3.0, and the MPL-2.0 shader of the Phacelle method) applies.

**Licence condition of L6 and L7.** HL6 (stochastic flow accumulation) and HL7 (Branching Gullies) start with a licence check: confirm the upstream licence of erosiv/geotransport (HL6) and the licence header of the shadertoy MtGcWh (HL7), and write the result into `docs/research`, before any code. If a licence is not clear, the package implements from the paper or the article text only.

**Name gate HG2.** The new node labels, type ids and option names are in `docs/names.md` with the status "proposed 2026-12-20, awaiting approval". The build agents of M2.5 use them from the start; renames are cheap until the merge. HG2 first lets the names test accept proposed rows; a strict check fails on proposed rows at the M2.5 merge. The user approves the M2.5 rows before the merge; the rows of HL packages are approved before each of those packages merges.

**Rules for old projects.** A package that changes the result of an existing node raises that node's `impl_version`. Most M2.5 packages add a parameter whose default keeps the old result bit for bit (HR4, HR7, HR9, HR10, HR12, HR13, HR14), so those nodes keep their `impl_version`. HR8 changes flow results on purpose: the changed nodes raise `impl_version` and offer the option Fixed for the old result.

**Counts.** 47 new packages: HG2, 13 HR packages, 2 HA packages, 31 HL packages. The JSON list has 132 packages. 8 new risks (section 8) and 2 new decisions (section 10, 16 answered and 17 open).
