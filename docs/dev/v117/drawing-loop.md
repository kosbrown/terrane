# Terrane 1.1.7: the drawing loop

Read at commit 815f8ff (wt-120). Line numbers are of that commit. Nothing was built or run.
Paths: `VP` = crates/panels/terrane-panel-viewport/src, `AC` = crates/terrane-app-core/src,
`APP` = crates/terrane-app/src, `P` = crates/panels, `EG` = egui 0.38.1/src/context.rs, `EF` = eframe 0.38.1/src/native.

Marks: [CODE] proved by reading. [OLD] in an earlier measurement. [MEASURE] still open.

## 0. What 1.1.5 repaired
Nothing in this topic. 1.1.5 (44bb54f, 87a719d) is about memory; the loop at VP/lib.rs:1206-1213 is
from older commits (git blame 68231c3a, a5774eca). [CODE]

## 1. How the loop works now
- VP/lib.rs:1206-1213: `status.busy() || camera animation || globe animation || computing_text().is_some()`
  -> `request_repaint()`. `computing_text` is Some during the whole preview (VP/lib.rs:577-579, bridge not idle). [CODE]
- `request_repaint()` = delay 0 AND one more pass (EG:143, 112-124). So the next frame starts at once,
  and only vsync stops it: the present mode is egui's default AutoVsync, frame latency 2
  (egui-wgpu lib.rs:98-99); APP/eframe_host.rs:259-267 sets nothing else. => monitor rate, 144/s on a 144 Hz monitor. [CODE]
- egui takes the SMALLEST delay of a pass (EG:163-171). One `request_repaint()` anywhere cancels every limit.
  So the limit of 33 ms for the squares (AC/core.rs:453) has no effect while the 3D view is shown. [CODE]
- A delay > 0 gives ONE pass, not two (EG:139-150). The settling pass after the end is then gone. See item 1.
- The 3D terrain is NOT drawn again each frame: APP/render_bridge.rs:2196 (`last_render != key`). The cost of
  a needless frame is: all panels, text layout, tessellation, upload of vertices, one pass over the full
  window with the 3D picture as a texture, present; also JSON probes (VP/lib.rs:1223, 385-412). [CODE]
- `HostRequests.repaint` (AC/ctx.rs:211) is written in many places (AC/core.rs:1141, VP/lib.rs:938,970,1212,
  P/terrane-panel-graph/src/canvas.rs:2860,2863, P/terrane-panel-stack/src/panel.rs:1459) and NO host reads it
  (APP/eframe_host.rs:220-243 uses viewport_size, screenshot, file_dialog, close). [CODE]
- `Caps.fps_cap = Some(30)` for software (crates/terrane-view/src/renderer.rs:97,130) is read only by a test
  (2113). The header line 18 promises "30 fps cap"; the app has none. [CODE]
- Camera drag and wheel do not need the busy loop: each pointer or wheel event makes egui ask at once
  (egui input_state/mod.rs:676-685, EG:522,590). Camera flights ask by themselves (VP/lib.rs:936-938, 968-970).
  Hover effects and menus use egui's own animation requests. [CODE]
- Script runs draw each frame at full rate (APP/eframe_host.rs:213-218, APP/record.rs:571-573). So `--script`
  and `--record-frames` CANNOT measure this item, and their results do not change.

### Earlier measurement (crash/ui-loop/lc-terrane-1.1.4/snaps, 1.1.4, Xvfb, llvmpipe 1 thread) [OLD]
t=7 s to t=37 s of a running preview, clock ticks of 10 ms:
| thread | ticks | share of one core |
| app threads named terrane-app (UI) | 311 -> 582 | 9 % |
| llvmpipe (draws the window, and compute nodes when they use the GPU) | 386 -> 2252 | 62 % |
| terrane-eval-* together | 184 -> 1364 | 39 % |
llvmpipe mixes window drawing and GPU nodes, so the part of the window is [MEASURE] (repeat with compute = CPU).
Idle (crash/ui-loop/idle/snaps): 283 ticks at t=9 and at t=17: no drawing at rest. Good, must stay so.
Side fact for the GPU team: in lc4/lc5 the main thread had 0 ticks for ~30 s; the 2 stack samples of lc5
(stacks5:297-311, 624-638) are in Queue::submit -> maintain -> TextureView::drop, waiting in the driver.
On this machine the UI could thus stand still in submit. Fewer submits = fewer chances. Not proved for NVIDIA.

## 2. All request_repaint calls
Rate: FULL = each frame while the condition holds; ONCE = one time; T = with a delay.

### A. During work (the subject)
| place | when | rate |
|---|---|---|
| VP/lib.rs:1211 | preview runs, viewport jobs/uploads/light maps/tiles, camera flight | FULL |
| VP/lib.rs:1288 | build of files runs | T 100 ms |
| AC/core.rs:453 | squares are shown | T 33 ms |
| VP/variations.rs:247 | variations calculate | FULL |
| P/terrane-panel-sidebar/src/generate_flow.rs:559 | generated pictures, tiles, save | FULL |
| P/terrane-panel-sidebar/src/import_flow.rs:448 | a heightmap is read / added | FULL |
| P/terrane-panel-sidebar/src/export_color.rs:249 | color export runs | FULL |
| P/terrane-panel-sidebar/src/overlays.rs:129 | a template or dropped file loads | FULL |
| P/terrane-panel-sidebar/src/tour_card.rs:535 | tour waits for the ground preview (counts 3 frames, :76) | FULL |
| P/terrane-panel-colors/src/tab.rs:1106 / 1222 | picture is read / palettes load | FULL |
| P/terrane-panel-inspector/src/import_settings.rs:80 | facts of a file are read | FULL |
| P/terrane-panel-build/src/state.rs:180 (constant :58) | build or its plan runs | T 200 ms |
| P/terrane-panel-shell/src/settings/mod.rs:208 / 202 | GPU test runs / answer came | T 250 ms / ONCE |
| P/terrane-panel-shell/src/debug.rs:161 | a report is saved | T 50 ms |
| APP/update.rs:301 / 258 | download runs / the first passes after the start | T 200 ms / FULL, few |
| APP/live_link.rs:438 | live link on | T 500 ms |
| P/terrane-panel-sidebar/src/tutorial_card.rs:513,524,526 | tour project opens; lesson waits | T 50 / <=500 / 500 ms |

### B. Wake from a thread (good pattern: no polling)
P/terrane-panel-graph/src/card_preview.rs:520, P/terrane-panel-inspector/src/input_histogram.rs:246,
APP/update.rs:153, APP/native_dialog.rs:110, screenshots APP/eframe_host.rs:135 and APP/record.rs:508.

### C. Motion (must stay FULL)
VP/lib.rs:937, 969 (camera, globe flight); P/terrane-panel-graph/src/canvas.rs:984 (wire at the edge moves the view);
P/terrane-panel-stack/src/panel.rs:702 (drag of a row); tutorial_card.rs:522 (outline, 1.2 s after a new step);
P/terrane-panel-sidebar/src/tutorial_reveal.rs:49 (scroll to a row); splash.rs:163;
crates/terrane-ui-kit/src/widgets/progress.rs:103 (moving bar without a fraction; no app caller uses it now).

### D. One time, or short
crates/terrane-ui-kit/src/press.rs:17 (button is down and can still be a click: FULL, at most a click long);
image_size_field.rs:64 (T WATCH); toast.rs:208 (T next end); AC/core.rs:431,532,885,921;
APP/eframe_host.rs:96,151 (one-shot runs), 223 (new size); shell/frame.rs:129; canvas/missing.rs:350,367;
canvas/suggest.rs:369,490; colors/image_sheet.rs:152; colors/tab.rs:981; library_filter.rs:283,521,536;
nodes_tab.rs:698,973. canvas/why.rs:177 and inspector/why_failed.rs:86: T 1 s ("12 s ago").
Scripts only: APP/eframe_host.rs:218, APP/record.rs:573. Examples/spikes: gallery.rs:69, spike_window.rs:57.

## 3. Items

### L1. Limit the redraw while Terrane only waits (M) - main item
Problem: section 1. A preview of 30 s on a 144 Hz monitor draws up to 4,320 windows; about 900 are enough.
Effect for the user: less load on the GPU and one CPU core during a calculation, cooler and quieter; the graphics
card gets fewer jobs beside the compute jobs. On a computer without a GPU, more CPU for the terrain.
Is this the cause of the crash? NOT proved. It is a reduction of load only.

Repair:
1. New `crates/terrane-ui-kit/src/pace.rs`: `WORK_FRAME = 33 ms`; `wait_frame(ctx)` =
   `request_repaint_after(WORK_FRAME)`; `wake(ctx)` = `request_repaint_after(1 ms)` (one pass; delay 0 would give two);
   `settle(ctx)` = `request_repaint()`.
2. VP/lib.rs:1206-1213 becomes three cases:
   - camera or globe flight -> `request_repaint()` (as now);
   - pages wait for upload -> `request_repaint()`. REASON: APP/render_bridge.rs:91-95, 2097-2145 uploads at most 4 pages
     per FRAME; a limit here would make a large picture arrive 2 to 5 times slower. BackendStatus.jobs mixes
     jobs and uploads (render_bridge.rs:2316): add a field `uploads` (skip it in serde so that dumps do not change);
   - else busy -> `wait_frame`.
   Do NOT keep `computing_text` here; it goes to L2, which also holds with the graph maximised.
3. Edge: was busy in the last frame and is not busy now -> `settle` once. REASON: the bars are drawn before the
   3D view (AC/core.rs:389-420) and read what it put in `ext` in the frame before (VP/lib.rs:1221). Today the
   second pass of `request_repaint` hides this; with a delay it is gone and the old text could stay.
4. Results without a delay (wake from the thread):
   - APP/render_bridge.rs:1198-1212 `spawn`: after `tx.send(d)` call the wake. A new picture needs a chain of jobs
     (prepare -> upload -> colors -> light, `pump` 1964-1978); without the wake each step could add up to 33 ms.
     Give the bridge the egui Context by a new `ViewportBackend::set_wake` with an empty default (VP/backend.rs:118).
   - crates/terrane-core/src/eval/preview.rs: `PreviewConfig` is Copy/Eq, so do not put it there. New
     `PreviewSession::start_with_wake(engine, cfg, Option<Arc<dyn Fn() + Send + Sync>>)`; wrap the sender so that
     each `send` (347, 359, 370, 464, 496) then calls it. Called from AC/engine_bridge.rs:762-790.
     terrane-core gets no egui dependency.
   No wake is lost: a request during a pass has that pass number and eframe takes pass N and N+1 (EF/run.rs:362-376).

Smooth?
- Camera drag, wheel, flights, hover, menus: same rate as now (section 1).
- Squares: the pulse has a period of 1.8 s (crates/terrane-ui-kit/src/widgets/node_squares.rs:132-134). At 33 ms the
  largest step is pi x 33/1800 = 5.8 % of the range. 50 ms: 8.7 %, 100 ms: 17 % (visible). Keep 33 ms. The
  code already chose it for the squares (AC/core.rs:453). The squares come after 250 ms (AC/squares.rs), at most 33 ms later.
- Real rate is a little below 30/s: the delay starts in the pass, then the frame time and vsync are added.
- Software drawing: the declared cap is the same number (renderer.rs:130). Remove `fps_cap` or make it the source of
  WORK_FRAME; do not leave a field without effect. If one frame takes 100 ms, a 33 ms wait helps only about 25 %.
  Optional: wait max(33 ms, last frame interval) = at most half of the time is drawing. Decide after the measurement.
Risk: no terrain result changes: only when a frame is drawn. UI risk: a stale label at the end (point 3).
A hidden dependence: panels that count frames, e.g. tour_card.rs:76.

### L2. The bridge, not the 3D view, must keep the frames coming (S) - correctness, needed with L1
Problem: only VP/lib.rs:1206 asks for frames during a preview. With the graph maximised the 3D panel is not drawn
(AC/core.rs:560-565), so nobody asks. AC/core.rs:1140 sets `requests.repaint`, which no host reads. The squares ask
only after they are shown (AC/core.rs:451), and they need a frame at 250 ms to be shown. Results are taken only in a
frame (AC/state/mod.rs:814-818). [CODE]
Effect: with the graph maximised, a preview result, the squares and errors can stay away until the mouse moves.
[MEASURE: reproduce in a real window; mouse still. A script cannot show it.]
Same gap: node actions and opening/saving of files (AC/dispatch.rs:782-840; `jobs`, `io_jobs`) have no request and no wake.
E.g. Open: the document can appear only at the next mouse move. [CODE: no request in the list of section 2; MEASURE]
Repair: AC/core.rs:1140-1142 (`end_frame_a1`, after `app.end_frame()`, which sends the preview request AFTER the panels,
AC/state/mod.rs:845):
  queued() > 0 -> `request_repaint()`; else not idle, or jobs / io_jobs not empty -> `pace::wait_frame(ctx)`;
  busy -> idle -> `settle`.
Then delete `HostRequests.repaint`. Do NOT make the host obey it: canvas.rs:2862 sets it each frame while the
quick-add list is open, which would make a new endless full-rate loop.
Risk: none for terrain. Test at rest: no request.

### L3. An abandoned tiled preview keeps the window at full rate for ever (S) - bug
Only with a preview limit above 4096 px (tiled above DIRECT_MAX_PX, crates/terrane-core/src/eval/request.rs:29).
Problem: `BackendStatus.busy()` is true while tiles_done < tiles_total (VP/backend.rs:113). The fill is removed only by a
height picture of another generation (APP/render_bridge.rs:1884-1892) or by its own end (2168-2178). Two ways to stay: [CODE]
 a) some tiles came, then the rung fails (`PreviewEvent::Failed`, preview.rs:359; e.g. a GPU error or too little memory).
    The bridge becomes idle (engine_bridge.rs, `settle`), the render bridge is not told: fill stays, e.g. 12 of 64.
 b) an 8K fill runs and the user selects a mask or water output. `show_output_with` -> `show_output` returns early for an
    overlay (render_bridge.rs:1844-1856) and never reaches `show_rung_of`.
Effect: the window redraws at the monitor rate with no work, until the next height preview; scripts that wait for the
view wait until their time is over. This hits the user after a GPU or memory failure, the worst moment.
Repair: APP/render_bridge.rs `update`, beside 2168: if a fill exists, its queue is empty, not `busy`, `preparing` is None,
the bridge is idle, and `bridge.latest()` is not (fill.generation, fill.res) -> `self.fill = None`. The tiles on screen stay.
For b) also when the newest generation of the bridge is above fill.generation. L1 makes the result milder (30/s), not right.
Risk: no terrain result. Check that a normal end (Rung + Finished in the same poll) does not clear too soon: `take_rung`
runs before the check and sets `preparing`.
Test: beside `gpu_an_edit_during_a_tiled_rung_abandons_the_fill` (3728): feed 1 of 4 tiles, end with a failure -> !busy;
feed 1 of 4 tiles, then a mask of generation 3 -> !busy.

### L4. The other waits at full rate (S)
variations.rs:247, generate_flow.rs:559, import_flow.rs:448, export_color.rs:249, overlays.rs:129, colors/tab.rs:1106 and 1222,
import_settings.rs:80, tour_card.rs:535 -> `pace::wait_frame`. They only look at a channel. An answer is seen at most 33 ms later.
Without this one of them cancels L1 (smallest delay wins), e.g. variations during a preview.
Do not touch the motion list (C). tour_card: 3 frames become about 100 ms; good for the eye.
Risk: none for terrain.

### L5. A number that shows the drawing (S)
Without a script there is no count of frames. Add in AC/debug/mod.rs:174-245 a counter: at "preview ready" the
debug log also says "N frames" (text for reports; line 236). Private data: none. It is the before/after measure below.

### L6. Later, not 1.1.7 unless time is left (M)
Each frame builds JSON probes also without a script (VP/lib.rs:385-412, 1216-1225; 33 files use ScriptProbes). The tutorial
reads probes in normal runs (P/terrane-panel-sidebar/src/overlays.rs, tutorial_card.rs), so they cannot simply be switched
off. After L1 they cost a fraction. Measure first with `perf` or the frame time in Debug mode.
Also: a covered window on Wayland runs only `App::logic` (EF/run.rs:36, 268-287), which Terrane does not have. Results then wait
in the channel, with their data, until the window is seen again. At most one request; low priority.

## 4. Measure before and after (this machine; no script mode)
1. L5 first, alone, on the old loop. Start with `--debug` under Xvfb (crash/ui-loop/run.sh), a project whose preview takes
   >= 10 s, compute = CPU (so llvmpipe is only the window), mouse still. Read: frames and ms -> frames per second.
   Then with L1. Expected: at most about 30/s; preview time not longer. Xvfb has no real vsync, so "before" is a machine number;
   for 144 Hz use arithmetic, do not claim a measurement.
2. Ticks per thread with the `snap` function of run.sh: terrane-app, llvmpipe-*, terrane-eval-*. Do 3 runs each.
3. Upload speed: number of frames from a 4096 picture to pages_resident == pages_total must not grow.
4. Time from slider change to the new picture (generation on screen): median must not grow by more than 5 ms.
5. Idle for 10 s: 0 frames, before and after.
6. One terrain file built before and after: same bytes (must be trivial).

## 5. Tests (headless, no GPU)
egui gives the answer: `ctx.run(..).viewport_output[ROOT].repaint_delay`.
- pace: `wait_frame` -> delay 33 ms; with a `request_repaint` in the same pass -> 0.
- VP with a fake backend (tests in lib.rs from ~1300 have one): jobs = 1 -> >= 33 ms; camera flight -> 0; uploads = 1 -> 0;
  jobs 1 -> 0: exactly one more immediate pass, then no request.
- Core with gate nodes (AC tests/common/gate_nodes.rs): preview held open, graph maximised -> finite delay <= 33 ms;
  after the end -> Duration::MAX within 3 passes. This is the guard for "no redraw at rest".
- Wake: a session with a counting wake: at least one call after each Rung, Failed and Finished.
- Source guard (optional): a list of the files that may call `request_repaint()` directly, so that a new wait uses `pace`.
Use the virtual time of egui in tests, not sleeps.

## 6. Words, size, order
New user words: none in the normal window. Only "frames" in the debug log (L5).
Changelog text: "Terrane draws its window about 30 times each second while it calculates, not at the full rate of the monitor.
The camera stays as smooth as before." and "With the graph maximised, a finished preview shows at once, also when you do not move the
mouse." (the second only after it was reproduced).
Order: L5, L2 + L1 together, L4, L3. L1 = M, the rest S. No terrain result changes in any item.
