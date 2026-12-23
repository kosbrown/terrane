# Terrane

**Terrane is a native Linux desktop app for procedural terrain design.**
You build a terrain from nodes. You import a heightmap, or you generate one in the app.
Then you shape it with erosion, rivers, sand, snow, ice, roads and paint.
You colour it, light it and export it at sizes from 1K up to 256K.

Terrane is an original product. It is written in Rust. The UI uses eframe/egui on wgpu, and the 3D viewport uses wgpu.

> **Status: in development.** Milestones **M0** (foundation), **M1** (app shell), **M2** (node packs),
> **M2.5** (refinements) and **M3** (build, render, polish) are built and merged. The app opens a project,
> edits it with undo, shows it in the 3D viewport and builds it to files. It has 96 nodes in 20 packs.
> The next milestone is M4 "Proof and delivery".
> See [Status](#status) and [`devlog.md`](devlog.md).

## What Terrane will do

- **Node graph and layer stack.** Edit the same project as a graph of nodes or as a stack of layers.
- **Start from any source.** Generate terrain from noise and landforms, or import a heightmap
  (PNG, TIFF, EXR, RAW, JPEG, WebP, SVG) or a mesh (OBJ, glTF, STL).
- **Simulations.** Hydraulic and thermal erosion, river channels and water bodies, wind-blown sand,
  snow cover. Ice flow and glacial carving come in a reduced form in v1.
- **Paths and paint.** Draw paths for rivers and roads (Route Grade), paint masks and sketch heights
  directly on the terrain.
- **Surfacing and colour.** Rock layers and joints, data maps (slope, curvature, occlusion, sun exposure),
  palette and photo-gradient colouring, light bakes.
- **Live 3D viewport.** An **isometric** view by default (orthographic, 45° around, 35° up).
  You can orbit the camera to any angle, look straight down, and switch to perspective.
- **Large builds.** Previews up to 8K, tiled builds up to 256K × 256K, with exact tile seams.
- **Multithreaded.** Nodes, graph branches and tiles run on all CPU cores.
  On the CPU path, the result is the same for any thread count.
- **Optional GPU compute.** Selected nodes have GPU (wgpu compute) kernels. The CPU result is the
  reference, and Terrane falls back to the CPU when the GPU fails.
- **Export.** Heightmaps (PNG 8/16, TIFF 16/32f, BigTIFF, EXR, RAW r16/r32), colour and masks
  (also lossless WebP), meshes (OBJ, PLY), point clouds, SVG paths.
- **Weather simulation export.** A compatible export for the Tempestarium weather simulator
  (heightmap PNG plus a settings file). A climate node pack follows in the end phase.
- **Command-line tool.** `terrane` evaluates and builds projects without a window.

## Status

| Milestone | Content | State |
|---|---|---|
| **M0** | Foundation: engine core, node contract, threads, GPU runtime core, IO, tile store, test kit, CLI skeleton | **Built and merged** (PR #1, #2; [report](docs/dev/m0-report.md)) |
| **M1** | App shell: UI kit, panels (graph, stack, inspector, sidebar, viewport), viewport renderer, light kernels | **Built and merged** (PR #3; [report](docs/dev/m1-report.md)) |
| **M2** | Node packs: landforms, erosion, water, sand, snow, ice, surface, colour and more | **Built and merged** (PR #4; [report](docs/dev/m2-report.md)) |
| **M2.5** | Refinements: new nodes and options from the approved ideas of the [Hesiod review](docs/research/hesiod-review.md), two app fixes | **Built and merged** (PR #5; [report](docs/dev/m25-report.md), [clean-code report](docs/dev/cleanup-report.md)) |
| **M3** | Build, render, polish: tiled builds, export, render pack, app polish, GPU benchmark | **Built and merged** (PR #7; [report](docs/dev/m3-report.md)) |
| M4 | Proof and delivery: measured speeds, scale tests, templates, packaging for Linux, Tempestarium export | Active, next |
| M5 | End phase: climate pack (Climate and Weather State nodes), more GPU kernels | Planned |

### What M3 adds

| Area | Change |
|---|---|
| Build pipeline | `terrane build` and the **Build** tab build a project to files. A build has a plan with a time, memory and disk estimate. It runs in tiles, can be cancelled and resumes after a stop. Seed variants come in one build. |
| Exports | PNG, TIFF and BigTIFF, EXR, RAW, WebP, tile sets, splat maps for game engines, normal maps, and OBJ, PLY and GLB meshes (an adaptive mesh with fewer triangles on flat ground) |
| Render pack | A new pack **render** with **Light Bake** and **Camera View**: sun, sky light, soft shadows, fog and haze. `terrane render` renders from the command line. |
| New nodes | **Coastline Shaper**, **Branching Gullies**, **Point Stamp**, **Seamless Tile**, **Gradient Blend**, **Cliff Boost**, **Switch**, **Wire Point**, **Send**, **Receive**; four new Noise kinds; uplift and random receivers in Hydraulic Erosion |
| App polish | A Settings window, per-node presets, node time on the cards, previews on the cards, node notes, copy and paste of parameters, histograms on range sliders, an accessibility pass |
| GPU | A GPU kernel for Occlusion, `terrane gpu` commands and a GPU benchmark |

Known issues of M3 are in section 10 of the [M3 report](docs/dev/m3-report.md).
For example, real node chains use more memory than the budget at large sizes.

### What M2.5 adds

| Area | Change |
|---|---|
| New nodes (basic) | **Frequency Bands** (band equalizer), **Mask Morphology**, **Mask Regions** |
| New nodes (data maps) | **Coastal Fetch**, **Landform Classes**, **Terrain Metrics**, **Drainage Metrics**, **Map Clusters**, **Feature Select**; curvature at more than one scale |
| New nodes (paths) | **Path Roughen** (fractal and meander) |
| Noise | Three new kinds, an exact-edge cellular mode, and an optional octave fade (off by default) |
| Landform | Five new kinds: Cirque, Valley Head, Badlands, Plate Field, Basalt Columns |
| Erosion and flow | Nonlinear hillslope creep, a bedrock floor and painted outlets in Hydraulic Erosion; an adaptive flow-spread exponent (the old fixed mode stays) |
| Water | Flood tools in Water Bodies |
| App | The viewport shows the water on the height view; "frame all" in the graph keeps the node titles readable |
| Viewport | A **Topographic** display mode: soft height tints, brown contour lines, light relief shading, sea in pale blue (also in Flat 2D with "Map look") |
| Data maps display | Class maps (Landform Classes, Map Clusters) show one fixed colour per class; inspector thumbnails use the same colours |
| Code | A clean-code review of every crate: long functions split into named steps, named constants, shared helpers. Results are unchanged (all goldens bit-equal) |

All new ideas are written from published papers only. No code or text of other products is used (clean room).

All node names, the M2.5 and M3 names included, are approved ([`docs/names.md`](docs/names.md)).
The plan with the state of every work package: [`docs/PLAN.md`](docs/PLAN.md), [`docs/plan.html`](docs/plan.html).

## Architecture

```mermaid
flowchart TB
  app["terrane-app<br/>(window, M1)"] --> panels["panels: graph, stack, inspector,<br/>sidebar, viewport (M1), colors (M2), build (M3)"]
  app --> view["terrane-view<br/>viewport renderer (M1)"]
  app --> nodes["terrane-nodes<br/>registers every pack"]
  panels --> appcore["terrane-app-core<br/>state, undo, engine bridge (M1)"]
  panels --> uikit["terrane-ui-kit (M1)"]
  appcore --> uikit
  cli["terrane-cli<br/>command line"] --> nodes
  cli --> kernels["terrane-gpu-kernels"]
  kernels --> light
  nodes --> packs["node packs<br/>crates/packs/* (M2)"]
  packs --> core
  packs --> light["terrane-light<br/>light kernels (M1)"]
  packs --> color["terrane-color<br/>Oklab, gradients, palettes"]
  appcore --> core
  cli --> gpu["terrane-gpu<br/>wgpu compute runtime"]
  gpu --> core["terrane-core<br/>data model, node contract, evaluator,<br/>threads, ops, noise, flow, IO, tile store"]
  light --> core
  light --> color
  core --> color
  testkit["terrane-testkit<br/>conformance rules"] -.-> core
```

The diagram shows the main dependencies only.

- **One node contract** ([`docs/node-contract.md`](docs/node-contract.md), frozen) for every node:
  spec, ports, parameters, locality (pointwise, halo, pull, global), halos and refine levels.
- **One evaluator** with a content-hash cache, cancel, preview levels and tiled mode above 4096 px.
- **Determinism.** The CPU path is bit-exact. Results do not change with the thread count or the tiling.
- **GPU contract** ([`docs/gpu-contract.md`](docs/gpu-contract.md)). A GPU kernel is attached to a node
  by its type. It must match the CPU result within a stated tolerance.

## Build and run

You need Linux and Rust 1.97.0. The repository pins this version in `rust-toolchain.toml`.
GPU tests need Vulkan. Without a GPU, the software Vulkan driver **lavapipe** works.

```bash
cargo xtask ci --all
```

This runs format, name and dependency checks, clippy with `-D warnings`, and the tests of every crate
(quick tier, debug build). `cargo xtask ci --full` runs the full tier in release mode.

```bash
cargo build -p terrane-cli --features trial-nodes
```

This builds the command-line tool with the real node packs and the test nodes.
In a plain shell, the binary goes to `target/debug/terrane`. With the developer set-up
(`source tools/agent-env.sh me gpu`, then `tcargo build ...`), it goes to `target-gpu/debug/terrane`.

```bash
target/debug/terrane eval tests/fixtures/trial-landscape.terrane --node Thermal --res 1024 --out thermal.png
```

This evaluates the node labelled Thermal in a test project. It writes `thermal.png` (heights)
and `thermal.hillshade.png`. It also prints a JSON summary.

Read [`docs/dev/m0-report.md`](docs/dev/m0-report.md) section 8 for all test and run commands.

## Repository layout

| Path | Content |
|---|---|
| `crates/terrane-core` | Data model, node contract, evaluator, scheduler, threads, ops, noise, flow, IO, project files, tile store |
| `crates/terrane-color` | Colour maths, gradients, palette library |
| `crates/terrane-gpu`, `crates/terrane-gpu-kernels` | GPU runtime (wgpu, Vulkan) and the GPU kernels |
| `crates/terrane-testkit`, `crates/terrane-testkit-gpu` | Conformance rules for nodes and GPU kernels |
| `crates/packs/*` | One crate for each node pack (`terrane-pack-trial` holds the contract test nodes) |
| `crates/terrane-light` | Light kernels: hillshade, sky, sun, bakes |
| `crates/terrane-nodes` | Registers every node pack |
| `crates/panels/*`, `crates/terrane-app`, `crates/terrane-app-core`, `crates/terrane-ui-kit`, `crates/terrane-view` | App and UI (M1) |
| `crates/terrane-cli` | The `terrane` command-line tool |
| `xtask` | Developer tasks: `cargo xtask ci`, `cargo xtask names` (more come in later milestones) |
| `docs/PLAN.md`, `docs/plan.html` | The full build plan, with diagrams |
| `docs/mockup` | The approved look (flat dark theme) |
| `docs/dev` | Developer notes, milestone reports, handoff notes |
| `devlog.md` | What was built and when (updated when something happens) |

## Licence

All rights reserved. This is proprietary software. It is not published to crates.io.
