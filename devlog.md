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

## Milestone M1: app shell

13 of 13 work packages committed.

| Package | Title | Status | Committed |
|---|---|---|---|
| K1 | UI kit base | Built | 2026-12-19 00:45 |
| K2 | UI kit editors | Built | 2026-12-19 01:21 |
| A0 | App hosts and panel trait | Built | 2026-12-19 01:14 |
| A1 | State, actions, undo and engine bridge | Built | 2026-12-19 01:42 |
| A2 | Automation | Built | 2026-12-19 02:05 |
| A3 | Graph panel | Built | 2026-12-19 02:40 |
| A4 | Stack panel | Built | 2026-12-19 03:21 |
| A5 | Inspector panel | Built | 2026-12-19 03:04 |
| A6 | Sidebar, toolbar, status bar, welcome | Built | 2026-12-19 03:06 |
| L1 | Light kernels | Built | 2026-12-19 00:33 |
| V1 | Viewport renderer core | Built | 2026-12-19 01:02 |
| A7 | Viewport panel and render bridge | Built | 2026-12-19 02:41 |
| GP1b | GPU runtime, robustness part | Built | 2026-12-19 01:37 |

## Log


### 2026-12-19

- **05:26** `025141e` M1 final: M1 report (6 files)
  - docs/dev/m1-report.md and m1-report.html (self-contained, architecture SVG, package table, test numbers, screenshots in docs/dev/m1/). CI --all quick tier: 1465 passed, 0 failed, 0 ignored, 806 s; UI scripts 28/28 (tiers A and B); terrane-app with trial-nodes 54/54.
- **05:20** `c06f750` M1 final: fix the node library list shrinking every frame (2 files)
  - The list left room for the help card measured from the side panel's min_rect, which fills the panel's height, so the list lost a few points per frame until it showed about one row. Measured from the cursor now. Test the_library_list_keeps_its_height_over_many_frames (24 rows before and after 300 frames; was 24 then 2). A6 file, small edit.
- **04:57** `f14e400` M1 gaps: handoff note round 2 batch 1 (1 files)
- **04:56** `e4d4e7b` M1 gaps: UI harness gives every script run its own XDG folders (fresh prefs) (2 files)
  - run.sh exported one XDG_CONFIG_HOME for all scripts and tiers, so coach_marks_done, favourites and recents leaked from one run into the next. Each run now gets OUT/<script>/<tier>/xdg-*. --self-test runs the new fresh_prefs.jsonl twice per tier and checks that the prefs stay in the run's own folder.
- **04:46** `c7d2277` M1 gaps: preview generations keep growing across preview sessions (viewport edit during an 8K fill) (1 files)
  - A new resolution cap starts a new PreviewSession whose generations count from 1 again; the viewport compares (generation, res) and took the edit's rungs as older than the 8K fill it cancelled, so it stayed busy. EngineBridge now offsets each session's generations so the ones it hands out only grow. Test: engine_bridge::tests::generations_keep_growing_across_sessions.
- **04:45** `f9fdae0` M1 gaps: appearance prefs (theme, UI scale, Reduce motion, Increase contrast) apply at start-up (4 files)
  - The core copies prefs.ui into the theme from the first frame on; --theme/--ui-scale go into the run's prefs so the keys step from what is shown.
- **04:26** `95ae229` M1 gaps: handoff note round 1 batch 1 (1 files)
- **04:25** `86ac515` M1 gaps: UI scripts compare the viewport with goldens (camera presets, free angle, both projections) (53 files)
  - A2's script language gets a golden condition ({"assert": {"golden": "x.png", "pane": "viewport"}}, also usable in wait until): the frame or a pane's part is compared with a PNG (at most 1% of the pixels may differ by more than 12), TERRANE_BLESS=1 writes the golden, a mismatch keeps <name>.actual.png. tests/ui/viewport_presets_golden.jsonl sets each camera preset and a dragged free angle in both p
- **04:23** `a26c5b9` M1 gaps: handoff note r1 b2 (1 files)
- **04:22** `bf93aa0` M1 gaps: inspector View tab, --template/--fixtures/--config-dir/--preview-res/--log-json, splash at start (11 files)
  - The inspector's View tab edits the viewport's shared ViewState (view_tab::shared_view_tab_ui, installed by panels::install_tabs). The five automation flags that were parsed but ignored now work (startup.rs, log.rs, record::app_state); the app reads and writes its prefs (config dir) for the first time. Tests: unit tests plus tests/app_startup.rs on the binary.
- **04:22** `7f7006b` M1 gaps: start-up splash before the Welcome sheet (5 files)
  - Plan 4: plain splash (name, load steps, progress line), then the Welcome sheet. New terrane-panel-sidebar::splash::Splash (in Extensions, put in by the app); the overlay host draws it and holds the Welcome sheet back until it closes; Welcome::skip_start for --template. Never drawn with a minimum time of 0 (automation).
- **04:10** `c24a7e5` M1 gaps: the software viewport's triangle budget comes from A0's measurement (2 files)
  - render_bridge::install now builds the bridge with bridge_for: on a software adapter it times A0's 150k-triangle scene (8 frames at 800x500, once per adapter and process) and passes the frame time to Caps, so the budget is Caps::software_budget(measured) instead of the 150k starting value. TERRANE_SOFTWARE_FRAME_MS pins the frame time (or 'off'); the UI script harness pins 35 ms so screenshots do n
- **04:07** `8686bd6` M1 gaps: GP1b robustness tests pass under the parallel cargo test (1 files)
  - Every test in tests/robust.rs holds one lock (poison-tolerant) and the shared executor is reset (faults, watchdog limit, pool cap) before use, so the file no longer needs --test-threads=1.
- **04:06** `ae70a39` M1 gaps: a shortcut of a disabled action does nothing (1 files)
  - AppCore queues a key's action only when dispatch::is_enabled allows it, like the greyed-out menu item (Ctrl+. with no build no longer toasts 'Cancel build: Not available yet.'). Test: core::tests::a_shortcut_of_a_disabled_action_does_nothing.
- **04:05** `eb2118c` M1 gaps: tooltips after 600 ms (2 files)
  - The theme's tooltip delay was 0.5 s; plan 4 says 600 ms. New token metrics::TOOLTIP_DELAY; theme test checks it for both themes.
- **03:50** `9a1350a` M1 verify app: handoff note (1 files)
- **03:49** `e333efc` M1 verify app: Ctrl+A in a text field selects its text, not every node (1 files)
  - The keymap treats chords with Ctrl as global, so Ctrl+A in the inspector's Document name (or any text field) also ran edit.select_all: every node got selected, the inspector switched to its multi-node view, the field disappeared and the typed text was lost. Ctrl+A is now left to the text field like copy, cut and paste. Test: keymap::tests::single_letters_never_act_in_a_text_field_and_tab_only_in_t
- **03:49** `7757ac2` M1 verify viewport: handoff note (1 files)
- **03:48** `20b2d1c` M1 verify app: the offscreen host draws a box for a missing glyph instead of panicking (1 files)
  - egui_kittest sets MissingGlyphPolicy::Panic for its snapshot tests, and the --offscreen host inherited it: typing, pasting or opening any text with a CJK character or an emoji (a node search, a document or file name) aborted the app with 'No glyph for ...'. The window host already drew a box. The kittest host now uses Tofu like the window. Test: kittest_host::tests::text_without_a_glyph_draws_a_bo
- **03:48** `2e8bf9a` M1 verify viewport: perspective Frame and preset fill the view (4 files)
  - CameraState::frame placed a perspective camera at the bounding-sphere distance, which left the default world on about 55 % of the view width (A7 known issue 'the perspective framing is far'). It now takes the smallest distance that keeps all eight box corners inside the 5 % margin. Ortho framing unchanged. Test perspective_frame_fills_the_view (3 boxes, 4 angles, 3 fields of view: inside the margi
- **03:46** `d40fc38` M1 verify viewport: bounded UI-thread work when a rung arrives (3 files)
  - Measured on lavapipe with a 4096 rung (software caps, 2048-px pages): applying the prepared scene took 212 ms on the UI thread (every height page cut there), each frame's 4 page uploads 200-250 ms (copied twice more through a Field), and a display-mode change put all colour pages up in one frame (122 ms). Pages are now cut in the prepare job, uploaded as texels through the new additive ViewRendere
- **03:46** `40c8ed4` M1 verify app: end-to-end UI script of the first-use flow (1 files)
  - tests/ui/verify_app_e2e.jsonl: Blank template, library inserts, a wire dragged in the graph, an inspector slider with undo and redo, Save dialog, save, reopen, Stack view, library search. Passes in tiers A and B (tests/ui/_harness/run.sh).
- **03:44** `6d967ac` M1 verify app: script clicks wait for a new dialog to be enabled (2 files)
  - egui lays out a new modal once invisible, and its buttons register as disabled in that pass. A click right after 'wait until <label>' (Save dialog: Ctrl+S, wait for the name field, click Cancel) failed with '"Cancel" is disabled' in both tiers. A disabled target is now retried for the same TARGET_RETRY_FRAMES as a missing one before the step fails. Test: automation::runner::tests::a_click_waits_fo
- **03:42** `bccdabc` M1 verify app: a failed Save As no longer renames the document (1 files)
  - save_to gave the document the new file's name before the write, and kept it when the write failed: Save As to an unwritable folder left the window titled with the new name while the path and dirty state were the old ones. The file is still written with the new name; the open document takes it only once the save succeeded. Test: dispatch::tests::a_failed_save_as_keeps_the_name_and_path.
- **03:42** `d9009bc` M1 verify threads-gpu: handoff note (1 files)
  - Findings, fixes, what holds and what is reported as not fixed.
- **03:41** `f6c7d03` M1 verify viewport: UI script for an edit during the 8K fill (1 files)
  - tests/ui/viewport_edit_cancel.jsonl: the 8K rung fills tile by tile, the user orbits, lowers the preview and edits the noise; the viewport must end idle on the 1024 rung without an error. Passes in tier A and tier B (xvfb-run, lavapipe).
- **03:41** `7cb7584` M1 verify app: keep the keys_active doc comment on its function (1 files)
- **03:41** `ea9cf72` M1 verify app: Ctrl+digit no longer also turns the viewport camera (1 files)
  - The viewport's number-key presets checked the frame's modifier state. A Ctrl+2 tap whose Ctrl press and release land in one frame (any script key step; a quick tap on a slow software frame) read as a plain 2: switching to the Stack view also animated the camera to a preset. The keys are now judged by the modifiers of the key event. Test: tests::a_quick_ctrl_digit_does_not_turn_the_camera.
- **03:40** `6e2ad8d` M1 verify viewport: a cancelled preview request leaves no node Computing (1 files)
  - request_preview marked only Done/Cached nodes outside the new target's upstream as Stale, and cancel() changed no state, so nodes of a replaced or cancelled request showed 'Computing' on their cards forever (seen after an edit during the 8K fill). Both now become Stale. Test: a_cancelled_request_leaves_no_node_computing.
- **03:40** `83f1e7b` M1 verify threads-gpu: bridge preview determinism test (1 files)
  - The engine bridge's preview of trial-landscape at 512 is bit-equal for 1 and 3 threads and equal to an evaluation with the options of terrane eval (checked once by hand against the CLI binary's EXR). No defect found; the test guards it.
- **03:38** `c2f36e2` M1 verify look: viewport captions readable in the light theme (1 files)
  - The camera and terrain captions were drawn in the theme's secondary text straight on the 3D image: in the light theme #5C5C61 on the dark sky and terrain was nearly invisible. Captions now sit on a 96 % panel-colour plate (radius 4); test checks 4.5:1 over black, white and sky in both themes.
- **03:38** `9ff77c2` M1 verify app: slider value field with a unit no longer overflows its column (1 files)
  - SliderField sized the track for a 64 px value field, but a value with a unit ("200.0 m", any metre parameter of the inspector) lays out about 75 px wide. The row overflowed by ~11 px every frame, so the inspector side panel grew to its 420 px maximum and spilled 11 px past the right edge of the window. The field now measures its text and the track gives way. Test: slider_field::tests::a_long_value
- **03:36** `c4e0dcf` M1 verify look: a document opens on terrain, not on a path sink (1 files)
  - default_target took the last sink in dependency order, so the landscape fixture opened viewing its Path node: the viewport showed only the sky and 'Paths are drawn by a later viewport version'. Sinks tagged output still win; then the last sink with a height output; then the last sink. Test adds a later path sink.
- **03:34** `d10b7ab` M1 verify threads-gpu: compute chip shows CPU when the GPU is not in use (2 files)
  - The status bar's compute chip said 'GPU <adapter>' whenever a usable adapter existed, also with the setting CPU only or after GPU compute was switched off for the session (two device losses). EngineBridge::gpu_in_use and statusbar::shown_compute; tests in both.
- **03:34** `622afbf` M1 verify viewport: cancel on edit ends a tiled fill; stale light maps dropped (1 files)
  - Render bridge: (1) an edit's rung arriving while a tiled rung filled left the fill busy forever ('Tiles 0 of 4', viewport busy); a newer request now ends the fill and a late lower rung of the same request no longer stops it. (2) A prepared scene compared its layout with the previous scene instead of the renderer's, so after a fill the new rung's pages were never resident (0 of 16). (3) Light and c
- **03:33** `6431132` M1 verify look: register the M1 panels in the app (2 files)
  - The binary still showed A0's look-alikes ('Nodes: Not available yet', 'Graph: Not available yet'): requests A3-A6 were not applied. panels::all() puts the graph, stack, inspector, toolbar, sidebar, status bar and Welcome inbox in place of the shell panels; render_bridge::panels() builds on it. Also read_back of the render bridge is test-only (it was a dead-code warning in the binary).
- **03:33** `d56debd` M1 verify look: compass north needle no longer crosses the Top label (1 files)
  - The needle started 9 px from the Top cell's centre and ran through the 'Top' text for the default isometric view. needle() now starts where the ray leaves the label box; test sweeps 360 directions.
- **03:33** `9ec3a73` M1 verify look: template card names are not cut off (1 files)
  - In the sidebar Templates tab 'Imported Heightmap' and 'Layered Construction' wrapped to a second line that was clipped by the 18 px name area. Cards now keep a two-line name area (sidebar card 96 x 106, the Welcome card keeps its size); test lays out every approved template name at both card widths.
- **03:33** `d461529` M1 verify look: status bar key hints read keys first (1 files)
  - In the status bar's right-to-left layout key_hint drew 'tidy L + Ctrl' instead of 'Ctrl + L tidy' (mockup: key caps, then the meaning). key_hint now reverses its pieces in a right-to-left layout; test reads the painted order in both directions.
- **03:33** `bb9be09` M1 verify look: primary button key cap is white on the fill (1 files)
  - Button laid out its label and key cap galleys with fixed colours, so the painter's colour argument was ignored: the Build button's 'Ctrl B' key cap stayed secondary grey on #2F6FD0 (about 1.6:1) and plain buttons did not brighten on hover. Galleys now use the placeholder colour; test checks the painted colours in dark and light.
- **03:33** `660303e` M1 verify app: rustfmt of the Escape test (1 files)
- **03:33** `a7eae38` M1 verify app: Escape that ends text editing no longer clears the selection (1 files)
  - egui drops a text field's focus on Escape before the panels run, so the keymap saw 'not typing' and also ran edit.escape: pressing Escape in the node library search (or graph quick-add) cleared the graph selection. The keymap now also counts the field that had focus at the end of the last frame. Test: core::tests::escape_that_ends_text_editing_keeps_the_selection.
- **03:32** `d889b53` M1 verify threads-gpu: app threads follow the plan (5 files)
  - terrane-app: init the rayon global pool (1 thread, terrane-global) first in main; --threads/TERRANE_THREADS become the engine bridge's overrides and --compute its compute setting (both were ignored). EngineBridge::eval_pool: the viewport's jobs run on the engine's own pool (solo pool during a build) instead of a second terrane-eval pool made on the bare engine. Tests: tests/app_threads.rs (thread 
- **03:30** `dc9a2db` M1 verify viewport: soft-shadow penumbra follows the visible part of the sun disc (1 files)
  - The two-limb sweep interpolated the two shadow heights (du / (du - dl)). The upper limb's running maximum is usually the ground just up-sun, so most of the penumbra came out nearly black (0.06 where 0.32 is right, 2-degree disc behind a 100 m wall). The partial case now uses the elevation of the limbs' dominant occluders; seeded samples keep the old interpolation. New test: penumbra_follows_the_vi
- **03:21** `0857c27` M1 A4: Stack panel (16 files)
  - Stack detection from primary ports, stack cards with rows, side-input chips, add, reorder, delete and bypass as graph transactions, row context menu, keys; stack_reorder script passes headless and undo restores the graph.
- **03:06** `893a6de` M1 A6: Sidebar, toolbar, status bar, welcome (23 files)
  - Sidebar host with tab registry (Nodes library with search, favourites, recents, help card; Templates; Colors placeholder; Outline), toolbar with labels and overflow, status bar with compute chip and pane keys, Welcome sheet, coach marks, file drop. Scripts keyboard_only and open_fixture pass headless; request A6 asks I0 to register the panels in the app.
- **03:04** `49ff945` M1 A5: Inspector panel (18 files)
  - Node tab generated from ParamSpec (a widget per ParamKind, groups, visible_when, reset, copy/paste), header with backend tag and reason tooltip, resolution and preview simulation pop-ups, error banner with fixes, action buttons, output thumbnails, Paint button for mask inputs, multi-selection, document properties. Headless tests for every trial node, every param kind, every action result kind; scr
- **02:41** `68231c3` M1 A7: Viewport panel and render bridge (43 files)
  - Viewport panel behind ViewportBackend (camera, presets, compass, display modes, View popover, options bar frame, context menu, pinning chips) and the render bridge on terrane-view (paged terrain from preview rungs, 8K rung filled tile by tile, async light maps, half-scale while interacting). Additive PreviewEvent::Tile and EngineBridge::take_tiles; goldens and UI scripts.
- **02:40** `b79cdcf` M1 A3: Graph panel (21 files)
  - Graph canvas panel: node cards, typed ports and wires, gestures, quick-add, insert on wire, auto-bridge, automatic Convert insertion by tag with adapter chip, frames, tidy layout, culling and level of detail, status badges, context menus, JSON clipboard, script probes. Loop refusal, undo-able edits, 300-node release perf gate (about 1 ms). Script tests/ui/graph_edit_undo.jsonl passes headless; app
- **02:05** `360a1f2` M1 A2: Automation (18 files)
  - JSON Lines script runner (all step kinds, HitRegistry targets, conditions, state snapshot, panel probes), virtual clock, frame recording to a folder or pipe, failure artefacts; driven by the kittest host (tier A) and the window (tier B). Harness tests/ui/_harness/run.sh, tools/ui-video.sh, sample scripts on fixtures.
- **01:53** `881deb7` M1 Q1a-light: light kernel baseline (8 files)
  - terrane-bench times 9 terrane-light kernels (max pyramid, horizon scan Final/Preview/Draft, sun sweep direct/tile/coarse, sky table, picking) at 1, 2 and 4 threads; baseline re-recorded with them replacing the not-yet-built rows; L1 criterion bench at 1, 2, 4 threads.
- **01:42** `8c99093` M1 A1: State, actions, undo and engine bridge (19 files)
  - AppState, Action/Edit enums, dispatcher, keymap, menus, command palette, transactions with inverses and coalescing, prefs, autosave and recovery, engine bridge with preview session and thread/compute settings, node actions applied as one undo step.
- **01:37** `ab2b509` M1 GP1b: GPU runtime, robustness part (10 files)
  - Size-class buffer pool with LRU inside the GPU budget (allocations only), RAM charging of staging and host-memory pools, Vulkan heap query into the capability record, watchdog bounding every wait, one device re-creation after a loss and switch-off on the second, device-level fault injection; tests on lavapipe in tests/robust.rs. Hooks in GP1a's executor.rs/device.rs and a 4-line update of the M0 f
- **01:21** `79a9287` M1 K2: UI kit editors (12 files)
  - Colour well with Oklch popover, gradient editor with drop target, curve editor, angle dial, reorderable layer list and table editor in terrane-ui-kit; kittest interaction tests and snapshots in both themes.
- **01:14** `f2c29e2` M1 A0: App hosts and panel trait (13 files)
  - AppCore::ui, Panel/AppCtx/GpuHandles, three-column shell, eframe and kittest hosts sharing one offscreen viewport texture, screenshot and dump-ui, AccessKit capture, in-app file browser, compute executor on its own device (software-gated), device-lost autosave and banner, 150k-triangle frame-time measurement, tools/ui-test.sh.
- **01:02** `1b442f7` M1 V1: Viewport renderer core (18 files)
  - CDLOD with instanced 65x65 grid, morphing, forced transition edges and skirts; R32Float array-texture pages with 2-texel gutters and CPU-built page levels; manual bilinear; per-pixel normals; sun + hemisphere with light maps, sky table, closed-form aerial perspective and height fog; orbit camera with orthographic (Isometric default) and perspective projection, projected-pixel-size LOD and parallel
- **00:45** `a609aaf` M1 K1: UI kit base (123 files)
  - Dark and light theme tokens matching docs/mockup/theme.css, bundled Inter, JetBrains Mono and Lucide icons with licences, HitRegistry, Match System detection with gsettings and Dark fallback, 16 base widgets with labels, focus rings and keyboard control, kit gallery, kittest snapshots and HIG checklist.
- **00:33** `86b5552` M1 L1: Light kernels (8 files)
  - Max pyramid, horizon scan (half res, 4x4 rotation, depth-aware blur, coarse far field), two-limb sun sweep with sun-aligned grid and coarse seeding, sun position, sky table and closed-form aerial perspective, CPU picking, criterion benches. Tiles equal the direct result at the same context resolution bit for bit.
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
