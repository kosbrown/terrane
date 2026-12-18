# Terrane devlog

What was built and when. This file is generated from the git history by `tools/devlog/devlog.py`; times are UTC.

## Milestone M0: foundation

1 of 22 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| E0a | Workspace, module lists, spikes, CI and deny-list | Built | 2026-12-18 13:50 |
| E0b | Types and contract draft | Not yet |  |
| MT1a | Parallel helpers (ops::par) and thread pools | Not yet |  |
| MT1b | Job scheduler | Not yet |  |
| GP0 | GPU hook: types, backend choice, fallback and shared WGSL | Not yet |  |
| GP1a | GPU runtime, core part | Not yet |  |
| G1 | Name approval gate | Not yet |  |
| E1 | Evaluator (direct mode) | Not yet |  |
| E1d | Parallel plan executor and backend integration | Not yet |  |
| B1 | Tile store | Not yet |  |
| E1c | Tiled request mode | Not yet |  |
| E2 | Ops: filters, geometry and the volume rule | Not yet |  |
| E3 | Noise and scatter | Not yet |  |
| E4 | Flow kernels | Not yet |  |
| E5 | IO: images, raw, meshes, points | Not yet |  |
| E6 | Project file, resources and paint model | Not yet |  |
| E7 | Testkit | Not yet |  |
| GP1c | GPU conformance crate (rule 12) | Not yet |  |
| E8 | Colour library crate | Not yet |  |
| E1b | Contract trial, fixtures and freeze | Not yet |  |
| E9 | CLI skeleton | Not yet |  |
| Q1a | Kernel benchmarks and first baseline | Not yet |  |

## Log


### 2026-12-18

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
