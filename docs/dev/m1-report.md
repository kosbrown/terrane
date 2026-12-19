# Terrane M1 report: the app shell

> **M1 COMPLETE** (2026-12-19). Final check on branch `claude/terrane-app-shell`:
> `cargo xtask ci --all` (quick tier, every crate) **1465 passed, 0 failed, 0 ignored, 806 s**.
> The UI scripts pass in tier A (offscreen) and tier B (window under Xvfb):
> **28 of 28 runs ok (14 scripts x 2 tiers)**. The final check found one defect and fixed it (section 5).

Date: 2026-12-19. Branch `claude/terrane-app-shell` (starts from the M0 branch
`claude/terrane-foundation`; 57 commits on top of it before this report).
Machine: 4 cores, 15 GB RAM, no GPU. Software Vulkan: lavapipe for compute, llvmpipe for the
window (Mesa 25.2.8). Xvfb for every window. Rust 1.97.0.

M1 is the app shell. The app opens, shows a document, edits it with undo, evaluates it in the
background and shows it in a 3D viewport. There are no real terrain nodes yet. The app shows the
trial pack's nodes (feature `trial-nodes`). Real node packs come in M2. Builds come in M3.

An HTML version of this report: [`m1-report.html`](m1-report.html).

## 1. Result in one paragraph

Everything builds and passes. `cargo xtask ci --all` ran green on all 44 workspace crates:
format, name deny-list, one wgpu, no wgpu in the headless crates, clippy with `-D warnings` on
every crate group, and 1465 tests (122 test binaries) with 0 failures and 0 ignored tests. That
is 564 more tests than the M0 exit check (901). The app also starts under `xvfb-run` on
lavapipe, opens `tests/fixtures/trial-landscape.terrane` and shows the terrain in the Isometric
view (section 4).

## 2. What M1 contains, per crate

| Crate | Lines of src | Tests | State in M1 | Packages |
|---|---:|---:|---|---|
| `terrane-ui-kit` | 9,992 | 103 | Done. Tokens (dark and light), theme, bundled fonts, Lucide icons, hit registry, 16 base widgets, 6 editors (colour well, curve, gradient, dial, layer list, table). | K1, K2 |
| `terrane-app-core` | 14,315 | 103 | Done. `Panel` trait, `AppCore` layout, `AppState`, actions, edits, undo history, keymap, menus, command palette, engine bridge, node actions, prefs, autosave, automation (script runner, probes, goldens). | A0, A1, A2 |
| `terrane-app` (bin `terrane-app`) | 5,949 | 54 | Done. eframe window host, kittest host (`--offscreen`), command line, GPU set-up, render bridge, frame recording, start-up checks, JSON log. | A0, A2, A7 |
| `terrane-panel-graph` | 4,145 | 45 | Done. Node cards, wires, ports in data-kind colours, pan, zoom 25-200 %, box select, snap, quick add, frames, delete with auto-bridge. | A3 |
| `terrane-panel-stack` | 2,612 | 32 | Done. Stacks as column cards, reorder by drag with type check, bypass, side-input chips. | A4 |
| `terrane-panel-inspector` | 4,595 | 37 | Done. One widget per `ParamKind`, outputs with thumbnails, backend tag, Node / Build / View tabs, multi-select and document views. | A5 |
| `terrane-panel-sidebar` | 4,690 | 41 | Done. Node library (search, favourites, recents, drag to graph), Templates, Colors (placeholder), Outline, toolbar, status bar, Welcome sheet, coach marks, splash, file drop. | A6 |
| `terrane-panel-viewport` | 3,585 | 38 | Done. Camera control (Isometric default, orbit, pan, zoom, 10 presets, perspective), compass, picking, overlays, options bar, View tab. | A7 |
| `terrane-view` | 3,939 | 45 | Done. wgpu renderer: CDLOD terrain with page levels, sky, lighting, camera, picking; software budget from a measurement. | V1 |
| `terrane-light` | 3,304 | 35 | Done. Max pyramid, horizon scan, sun sweep with soft shadows, sun position, sky table, picking rays. | L1 |
| `terrane-gpu` | 4,423 | 78 | Robustness part added: buffer pool, watchdog (bounded waits), device-loss recovery, fault injection, heap budget. | GP1b |
| `tools/bench` | - | - | Light kernels added to the M0 baseline. | Q1a-light |

Line counts are `src/` only. Test counts are from the CI run (unit, integration and doc tests of
that crate). The M0 crates (`terrane-core`, `-color`, `-testkit`, `-testkit-gpu`, `-cli`,
`-pack-trial`) are unchanged in scope. They got small additive changes (section 6).

### The app in short

- **Hosts.** One `AppCore` runs in two hosts: the eframe window (tier B) and the kittest host
  `--offscreen` with its own lavapipe device (tier A). Both use the same panels.
- **Panels.** Each panel implements `Panel` (`id`, `title`, `slot`, `ui`). The slots are the
  Main mockup layout: menu bar, toolbar, sidebar, viewport, editor (Graph / Stack tabs),
  inspector, status bar.
- **State and undo.** Panels change the document only through `Edit`s. Every edit goes into the
  undo history. Actions (`Action`) come from menus, keys, the command palette and scripts.
- **Engine bridge.** The UI thread never waits for evaluation. The bridge sends preview requests
  to a `PreviewSession` on its own threads and takes results and tiles each frame. Preview
  generations only grow.
- **Viewport.** The render bridge turns preview results into terrain pages in jobs and uploads
  them within a texel budget per frame. Light maps come from `terrane-light` in jobs.
- **Automation.** `--script file.jsonl` runs steps (`action`, `click`, `drag`, `key`, `type`,
  `scroll`, `wait`, `screenshot`, `dump_ui`, `caption`, `assert`). A failed step writes
  `failure.png` and `failure.json` and exits 1.

## 3. Test results

### `cargo xtask ci --all` (quick tier, debug profile)

| Step | Result | Time |
|---|---|---:|
| fmt, names, clippy config copies, one wgpu (30.0.2), no wgpu in headless crates | ok | 7 s |
| clippy `-D warnings`: headless, app, GPU, trial GPU kernels, CLI with trial nodes | ok | 32 s |
| tests, headless crates (38 crates) | ok | 480 s |
| tests, app crates (`terrane-app`, `terrane-view`) | ok | 16 s |
| tests, GPU crates on lavapipe (`--test-threads=1`) | ok | 175 s |
| trial GPU kernels (rule 12 on lavapipe) | ok | 57 s |
| CLI binary tests | ok | 39 s |
| **Total** | **1465 passed, 0 failed, 0 ignored** | **806 s** |

Tests per crate (largest first): `terrane-core` 571, `terrane-ui-kit` 103,
`terrane-app-core` 103, `terrane-gpu` 78, `terrane-testkit` 58, `terrane-pack-trial` 56,
`terrane-app` 54, `terrane-panel-graph` 45, `terrane-view` 45, `terrane-testkit-gpu` 43,
`terrane-panel-sidebar` 41, `terrane` (CLI) 40, `terrane-color` 40, `terrane-panel-viewport` 38,
`terrane-panel-inspector` 37, `terrane-light` 35, `terrane-panel-stack` 32, `xtask` 23, the 20
pack stubs 1 each, `terrane-nodes` 2, `terrane-gpu-kernels` 1.

The sidebar test added by this check (`the_library_list_keeps_its_height_over_many_frames`) ran
after the CI run. The sidebar crate then passed 42 of 42.

### App tests with the trial nodes

`cargo test -p terrane-app --features trial-nodes -- --test-threads=1`: 54 passed, 0 failed
(39 s). The GPU tests ran on lavapipe; none was skipped. They include the 22 camera goldens of
the render bridge.

### UI scripts

`tests/ui/_harness/run.sh` (every script in `tests/ui/`, tiers A and B): **28 of 28 runs ok (14 scripts x 2 tiers)**
(175 s). The scripts: `open_fixture`, `keyboard_only`, `graph_edit_undo`, `stack_reorder`,
`inspector_params`, `viewport_navigate`, `viewport_terrain`, `viewport_8k`,
`viewport_edit_cancel`, `viewport_presets_golden` (22 golden checks per tier),
`verify_app_e2e`, and the harness's own `fresh_prefs`, `sample_open_fixture` and
`sample_failing` (expected to fail with exit 1).

## 4. Screenshots

Taken with the real window under `xvfb-run` (screen 1920x1200, window 1600x1000), llvmpipe for
the window and lavapipe for compute, by a script
(`terrane-app --window-size 1600x1000 --script m1_final.jsonl --exit-after-script`).

**Main window, Isometric view.** The landscape fixture is open. The viewport shows the Stack
node in the default camera: orthographic, azimuth 45°, elevation 35.3°. The graph shows 10 trial
nodes with status words and times.

![Main window](m1/m1-final-main.png)

**Welcome sheet.** It opens at the first start. Recent files are empty. Blank is the only
installed template (1 of 13); the other 12 are shown as not yet available.

![Welcome sheet](m1/m1-final-welcome.png)

**Inspector.** The Noise node is selected: seed with Dice, two sliders with units, a stepper,
the output thumbnail and the help text. Full window: [m1-final-inspector.png](m1/m1-final-inspector.png).

![Inspector pane](m1/m1-final-inspector-pane.png)

## 5. Defect found and fixed in this check

| Defect | Fix | Owner |
|---|---|---|
| The node library list in the sidebar lost a few points of height every frame until it showed about one row (seen in the first main-window screenshot). It measured the room for the help card from the side panel's `min_rect`, which fills the panel's height. | Measured from the cursor. Test `the_library_list_keeps_its_height_over_many_frames` (24 rows before and after 300 frames; it was 24, then 2). Commit "M1 final: fix the node library list shrinking every frame". | A6 (`nodes_tab.rs`) |

## 6. What is frozen

- **Node contract** (`docs/node-contract.md`) and **GPU contract part A** (engine side,
  `docs/gpu-contract.md`): frozen since M0 (E1b). M1 made no change to them.
- **Thread rules** (`docs/dev/threads.md`): frozen since M0. M1 follows them: the UI thread
  never waits for evaluation; kernels use `ops::par` only; every app thread has a name.
- **Approved names** (`docs/names.md`): all labels in the app come from this list.
- Additive public API added in M1 outside the M1 crates (no breaking change):
  `PreviewEvent::Tile` in `terrane-core` (A7), `ViewRenderer::set_terrain_page_texels` (verify
  viewport), `Engine::with_pool` / `pool_for` (M0 gaps, row 10 of the change log).
- **Not frozen:** the `Panel` trait and `AppCtx` (A0; panels of M2 and M3 can still ask for
  additive changes), the automation script language (A2; additive), and GPU contract part B
  (kernel side; draft until GP4b and GP5).

## 7. What is stubbed for M2 and M3

| Stub | What the app shows now | Package |
|---|---|---|
| 19 real node packs (`terrane-pack-basic` ... `-carto`) | Empty `register`; the library shows the trial pack (32 nodes) | N01-N19 (M2) |
| GPU kernels (`terrane-gpu-kernels`), GPU self-test | Module list; no node runs on the GPU in the app (`SelfTest::Pending`) | GP2, GP3, GP4a, GP4b (M2) |
| Viewport features: water pass, points, overlays, Flat 2D | Lit, Albedo, AO, Shadow, Height, Slope, Normal, LOD tint only | V2 (M2) |
| Viewport tools: Move, Path, Paint, Region | Toolbar buttons disabled; only Navigate | A8 (M2) |
| Colour library panel | Colors tab placeholder | A10 (M2) |
| Build pipeline, tiled export, build panel | Build button and Build tab answer "Not available yet." | B2, B3, B4, A9 (M3) |
| CLI `plan`, `build`, `bench`, `convert`, `cache`, `render`, `palette`, `gpu ...` | Stubs (M0) | B4, N20, GP6 (M3) |
| Templates (12 of 13) | Welcome shows them as not yet available | D3 (M4) |
| Settings window, Import heightmap, frames in the document | "Not available yet." toast | A11 (M3), N09 |

## 8. Known issues and their owners

| Issue | Owner |
|---|---|
| The app's `WgpuExecutor` gets no `set_ram_budget`, `set_lost_callback` or evaluation pool, so `gx.cpu` work would run on the GPU lane. No node uses the GPU in M1, so nothing is affected yet. | A0 with GP2 |
| A0's 150k-triangle test scene is still rendered once at start-up with a blocking wait on the UI thread (a one-time cost, not evaluation). | A0 |
| Light maps are converted to R8 on the UI thread: 38-57 ms once per sun or softness change at a 4096 rung (lavapipe). Needs a renderer API that takes prepared R8 maps. | V1 / A7 |
| No crack test of CDLOD without skirts; the seams are correct by construction but not proved pixel by pixel. | V1 |
| `wait idle` in scripts does not see the viewport's own busy flag; scripts wait for `/panels/viewport/busy` explicitly. | A2 |
| A failed save names the assets folder ("Cannot save: /path/x.assets: ...") instead of the `.terrane` file. | A1 |
| No CJK or emoji font: such text draws as boxes (no crash). | K1 |
| Command-line `--theme`, `--ui-scale` and `--compute` are saved to `prefs.json` if the prefs are saved later in that run. | A1 |
| Float sliders are linear; no logarithmic mapping for wide ranges. | A5 |
| Graph: no keyboard navigation between cards and ports. | A3 (A11 pass) |
| Stack: a drag cannot move a step into another stack; nested side chains show as chips. | A4 |
| The 22 viewport goldens and the UI-script goldens are lavapipe images; a hardware adapter needs its own (`TERRANE_BLESS=1`). | A7 |
| Match System theme falls back to Dark on this machine (no gsettings). | K1 |
| `cargo xtask ci` runs the `terrane-app` tests without `--features trial-nodes` and does not run the UI scripts; run both by hand (commands below). Today the test count is the same with and without the feature. | E0a (xtask) |
| A real device loss on hardware was not tested (no GPU here); only the simulation and `Device::destroy`. | A0, GP1b |

## 9. Commands

```sh
cargo xtask ci --all                                             # every crate, quick tier
tools/agent-env.sh <you> app -- cargo test -p terrane-app --features trial-nodes -- --test-threads=1
tests/ui/_harness/run.sh                                         # every UI script, tiers A and B
VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json xvfb-run -a -s "-screen 0 1920x1200x24" \
  target-app/debug/terrane-app --window-size 1600x1000 tests/fixtures/trial-landscape.terrane
```

## 10. What is next

M2 adds the real node packs N01-N19 on the frozen contract, the GPU self-test and the first GPU
kernels (GP2-GP4b), the viewport features (V2), the viewport tools (A8) and the colour library
panel (A10). The app shell of M1 shows their nodes without change: the library, graph, stack and
inspector read the registry and the `NodeSpec`s.
