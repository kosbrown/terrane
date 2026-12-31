# Terrane 1.1.7 "Swift Current": build list

Speed, memory and GPU stability. No new nodes, no changed terrain, few new words.

- Source read: branch claude/v1.1.6-volcano at 815f8ff. Nothing was built or run for this plan.
- **[CODE]** = proved by reading the code. **[MEASURE]** = must be measured first or after.
- Paths are below `crates/`. `core` = `terrane-core/src`. `RB` = `terrane-app/src/render_bridge.rs`.
- Start from finished 1.1.6, not from 815f8ff: `claude/v1.1.6-join` already moves lines in
  `core/build/driver.rs`, `core/build/plan.rs` and `packs/terrane-pack-erosion/src/hydraulic.rs`.
  Search by function name when a line number does not agree.
- Details: `cpu-memory.md`, `gpu-loss.md`, `gpu-settings.md`, `uploads.md`, `drawing-loop.md`,
  `repeated-work.md` in this folder. **Where they differ from this plan, this plan is right**: it has the
  corrections of the critic and four new ones, marked **NEW**.
- 1.1.5 repaired only the RAM rule of the result cache and builds. All items below are still open.
- There is no proof that the GPU, the uploads or the redraws caused the user's crash. The changelog must
  not say so.

## 1. What the user gets

| # | Value | Items |
|---|---|---|
| 1 | Low memory no longer makes a node or a build fail | A1, A2, A3 |
| 2 | After a graphics reset, Terrane starts again with the work | B1, B2, C3, D1-D3 |
| 3 | The 3D view sends 2 to 21 times fewer bytes for each edit | C1, C2, C4 |
| 4 | Climate shows another season at once; some erosion sliders answer sooner | A4 |
| 5 | Pictures come during a constant drag | A5 |
| 6 | The window does not draw at the full monitor rate while it only waits | S2, C5, C6 |
| 7 | GPU adapter and GPU memory limit in Settings work for the preview | B3, B4, B5 |

Order of value against risk: A1, B1, D1-D3, C1-C4, A4, S2+C5, B3+B4, A5, then the rest.

## 2. Step 0: one small commit first (one person, size M)

It gives the four teams fixed interfaces, so that they do not edit the same files. No visible change, except S2.

| # | Change | Place |
|---|---|---|
| S1 | "N frames" in the log line "preview ready" (size S). It is the "before" number for C5 | `terrane-app-core/src/debug/mod.rs:229-243` |
| S2 | The core asks for frames, not the 3D view (size S), see below | `terrane-app-core/src/core.rs:1140-1142`, `ctx.rs:211` |
| S3 | New `pace.rs`: `WORK_FRAME` 33 ms, `wait_frame`, `wake`, `settle` | `terrane-ui-kit/src/pace.rs` |
| S4 | `PreviewSession::start_with_wake(engine, cfg, Option<Arc<dyn Fn() + Send + Sync>>)`; `start` calls it with `None`. A wake after each `Rung`, `Tile`, `Failed` and `Finished`; the bridge passes one | `core/eval/preview.rs:347, 359, 370, 464, 496`, `terrane-app-core/src/engine_bridge.rs:767` |
| S5 | `ComputeRequest` gets `setting_adapter`, `budget_mib`, `ram_budget` (not used yet). One function `ComputeRequest::for_app(args, prefs, window_adapter, ram)` fills it at both call sites. `EngineBridge::budget()` returns a clone. App flag `--gpu-mem` is parsed | `terrane-app/src/gpu.rs:87`, `eframe_host.rs:305`, `main.rs:102`, `cli.rs`, `engine_bridge.rs:447` |
| S6 | `ViewportBackend::set_wake` and `set_lost` with empty defaults; `BackendStatus.uploads` (skipped in serde). The hosts call both after `render_bridge::install` | `panels/terrane-panel-viewport/src/backend.rs:57, 118`, `eframe_host.rs:285`, `kittest_host.rs` |
| S7 | Fault kind `PanicInPoll` (declared only) | `terrane-gpu/src/fault.rs` |
| S8 | `Budget::set_limit_value()` = the set limit without the cap | `core/eval/budget.rs:62` |

**S2 in detail.** Today only the 3D panel asks for frames. With the graph maximised it is not drawn, and
`HostRequests.repaint` is read by no host **[CODE]**. A short preview, a node action or a file job can then show
its result only when the mouse moves **[MEASURE: reproduce in a real window, mouse still, no script]**.
- Repair: queued work -> `request_repaint`; not idle, or `jobs`/`io_jobs` not empty -> `wait_frame`;
  busy to idle -> `settle` once. Delete `HostRequests.repaint`. Do not make the host obey it: the quick-add list
  (`terrane-panel-graph/src/canvas.rs:2862`) would then redraw without end.
- Tests: graph maximised and preview held open -> delay at most 33 ms; three passes after the end -> no request.
- Risk: none for terrain.

**Take the "before" numbers at this commit** (section 7).

## 3. Package A: memory and repeated work

**Files (only this team):** `core/eval/{budget,cache,engine,exec,tiled,memory,preview}.rs`, `core/build/driver.rs`,
`core/node.rs`, `terrane-core/tests/*`, `terrane-cli/src/main.rs`, `terrane-cli/src/cmd/{build,eval}.rs`,
`terrane-app-core/src/engine_bridge.rs` (not `set_build_running`), `terrane-nodes-climate/*`,
`packs/terrane-pack-erosion/*`, `packs/terrane-pack-landform/src/lava_flow.rs`, `docs/nodes/climate.md`,
`docs/node-contract.md`.

### A1. Low free memory slows work down; it does not fail it. Size M. FIRST.
- **Problem [CODE]:** the cap of the memory watch (down to 1 GiB) is part of `Budget::limit()` (`budget.rs:62`). A step
  that must run is refused with "Not enough memory". How often: [MEASURE].
- **Change:** the cap decides what is evicted and how many jobs start. A step that must run is judged by the set limit.
  1. New `Cache::charge_needed(bytes)`: evict first; if only the cap is in the way, force the charge. Use it in
     `try_alloc` (`engine.rs:1172`), the prepare check (`engine.rs:2411`) and the tiled insert (`tiled.rs:1468`).
     `Cache::insert` has the same rule and needs the same way in.
  2. Planner: `budget_limit` from the set limit (`engine.rs:1853`, used at `:872`).
  3. `EngineLimit::set` saves and restores the set limit (`driver.rs:239-240`). Today a low cap at the start of a build
     becomes the set limit for the whole build.
  4. Gate from the set limit (`exec.rs:183`), **and** in `try_reserve` (`exec.rs:226`) the headroom is at most the
     present cap. Without the second part every reservation fails while the cap is low.
  5. While the reserved bytes are above the cap, at most one job may start by force.
- **Before / after:** counts of `OutOfBudget`, forced charges and most jobs at a time, with a fake cap of 1 GiB. Goal:
  `OutOfBudget` 0. Also peak budget bytes and VmHWM.
- **Tests:** cap below one output -> same bits as without a cap; set limit below one output -> still `OutOfBudget`; build
  with a low cap at its start -> set limit unchanged after it; cap rises during a run -> more jobs start; **cap 1 GiB plus
  a preview of a large node** (extend `tests/memory_pressure.rs`). The tests at `engine.rs:3476` and `:3727` stay as they are.
- **Risk:** terrain none. The memory can pass the cap by one job, so this weakens the rule of 1.1.5 a little. Test
  under a real memory limit before the merge.
- **New words:** none.

### A2. Memory limits of a group (cgroup v1), also for the start limit. Size S.
- **Problem [CODE]:** `memory.rs:109` reads only version 2. `default_limit()` (`budget.rs:193`) reads no group limit.
- **Change:** read `memory.limit_in_bytes`, `memory.usage_in_bytes` and `total_inactive_file`, in all parent folders.
  `default_limit()` = half of min(memory, group limit).
- **Before / after:** on this machine the watch and `default_limit()` see the v1 limit (now: not seen).
- **Tests:** fake folders: v1, v1 without a limit, v2, both, nested.
- **Risk:** in a container a build can choose other tiles or fewer workers. The tile tests must show equal bits.
- **New words:** none.

### A3. `terrane eval` protects the memory too. Size S. After A1.
- **Problem [CODE]:** `terrane-cli/src/main.rs:190` starts no watch and no heap setting; only `cmd/build.rs:198-200` does.
- **Change:** start both once in `runtime()`, keep the watch in the setup, remove the pair in `build.rs`.
- **Before / after:** VmHWM of `eval` of Mountain Range at 1024 and 2048 with another process that holds 3 GB.
- **Tests:** one watch for each setup; equal output hash with a low and a high cap.
- **Risk:** none for terrain. **New words:** none.

### A4. Display settings do not start a whole-map calculation again. Size M.
- **Problem [CODE]:** all parameters are in the key of the `prepare` step (`engine.rs:960`, `key_of` `:395`). Climate runs its
  whole year (`climate.rs:247`) and only then picks the season (`:256`).
- **Change:**
  1. New default method in `core/node.rs`: the list of parameters that only `eval` uses. The planner gives `prepare` the
     **default values** of these parameters. The key follows by itself, and `prepare` cannot read the real value.
  2. Only these, each checked in the code:

     | Node | Parameters |
     |---|---|
     | Climate | season, map, full_rain, full_snow |
     | Weather State | map |
     | Lava Flow | roughness (used only at `lava_flow.rs:1486`, in the tile phase) |
     | Hydraulic Erosion, Cut Deepen | mask_depth, incision |
     | Thermal, Talus Apron | mask_depth |

  3. Climate: keep the year and the land mask in the state; do `season_cells`, the statistics and the choice of map in `eval`.
  4. **NEW:** the memo for these cells must be keyed by (season, full_rain, full_snow). A `OnceLock` is wrong here: the same
     state now serves many seasons, and it would show the first season for ever.
- **Before / after:** `prepare` steps computed after each of these changes: 1 -> 0. State bytes of Climate at grid 100:
  about 0.4 -> 1.4 MB (calculated).
- **Tests:** for each listed parameter: two values, `prepare` is a cache hit, and the bits equal a run with an empty cache.
  Climate: Summer, Winter, Summer on one cache.
- **Risk:** a wrong entry in the list would give a stale result. The test above finds it. No parameter without this test.
- **New words:** one changed help sentence (section 8).

### A5. Pictures during a constant drag. Size M.
- **Problem [CODE]:** each edit cancels the running preview at once (`preview.rs:215`) and starts the 30 ms wait again (`:377`).
  At 60 edits each second no picture is ready.
- **Change:**
  1. If the new and the running request are both drag requests with the same target and the same extra outputs, and the
     first rung is not ready, do not cancel. Keep only the newest request as waiting. After that rung, go to it.
  2. A drag request waits at most 30 ms from its first command.
  3. The end of a drag, and any other request, cancels at once, as now.
  4. **NEW:** `EngineBridge::poll` drops every event of an older request (`engine_bridge.rs:983`). It must accept this one
     kept rung as a picture, without its node states and failures. Without this the repair shows nothing.
- **Before / after:** pictures in a 2 s drag, an edit each 16 ms, a node of 60 ms: 0 -> more than 10.
- **Tests:** that drag; the end of a drag gives the full ladder of the last value; generations only grow; no failure of an old
  value is shown.
- **Risk:** a picture during a drag can be one step behind the slider. The final picture is the same.
- **New words:** none.

### A6. Keep the running preview when the new request is the same. Size S. ONLY IF TIME IS LEFT.
- **Change:** in `request_preview` (`engine_bridge.rs:792`), not in the session. Keep the running one only if all of these are
  equal: target, extra outputs, companions, `dragging`, world, resources, GPU setup, threads, resolution limit, and the
  signatures of all nodes before the target.
- **Before / after:** `prepare` starts in the script "edit, move a card, undo the move, pin": one for each edit.
- **Test:** each field changed alone starts a new request. Painting too.
- **Risk:** a forgotten field shows an old picture. So it is last and in its own commit.
- **New words:** none.

## 4. Package B: GPU calculation

**Files:** `terrane-gpu/*`, `terrane-testkit-gpu/*`, `terrane-app/src/gpu.rs`, `terrane-cli/src/cmd/gpu/*`, `gpu_setup` in
`terrane-cli/src/main.rs` (one call, after A3 is merged), `panels/terrane-panel-build/src/state.rs`, `README.md:254-271`, and one
line in `engine_bridge.rs:1361`.

### B1. A real reset is an error, not a panic. Size S/M. FIRST.
- **Problem [CODE]:** for a real loss `Device::poll` panics inside wgpu. The poll at `executor.rs:559` is outside the catch at `:542`.
  A reset during the self-test is stored as FAILED (`selftest.rs:389`), and that kernel then stays off in later sessions.
  Whether NVIDIA and AMD drivers report the loss in this way: needs a real card.
- **Change:** `catch_unwind` in `wait_at_most` (`device.rs:251`), mark the device as lost, return `DeviceLost`. A drop guard disarms the
  watchdog. `readback.rs:101-110` returns `DeviceLost` when the device is lost. Self-test: a loss during it = `NotTested`. The same
  wrapper for the poll at `terrane-app/src/gpu.rs:720`. (`terrane-view/src/renderer.rs:445` belongs to C.)
- **Before / after:** with `PanicInPoll`: losses counted 0 -> 1, failed self-tests stored 1 or more -> 0, jobs until the loss is seen
  1 -> 0.
- **Tests:** in `terrane-gpu/tests/faults.rs`; the node that fell back has the same bits as `--compute cpu`.
- **Risk:** none for terrain without a fault. **New words:** none.

### B2. Drop a dead device in its own thread. Size S.
- **Problem [CODE]:** the drop in wgpu waits without a limit and then can panic; `handle_loss` (`executor.rs:380-416`) holds a lock
  during this. Whether it happens: needs a real card.
- **Change:** a detached thread `gpu-drop` with `catch_unwind`. Nobody waits for it, also not at exit.
- **Before / after:** panics on the GPU lane with work in the queue: 0 after.
- **Tests:** destroy with queued work; the next job runs on the new device.
- **Risk:** two devices exist for a short time. **New words:** none.

### B3. Settings reach the preview. Size M. Merge together with B4.
- **Problem [CODE]:** the app passes only `--gpu-adapter`. The adapter and the memory limit of Settings do nothing at the start.
- **Change:** order of choice: flag, variable, setting, window adapter, ranking, in one pure function (`gpu.rs:135-159`). A stored
  adapter that is missing falls back to the window adapter with a log line. A wrong flag still gives no GPU. The limit goes into
  `ExecutorOptions`. When a build ends, lift the cap with `u64::MAX` (`engine_bridge.rs:1361`).
- **Before / after:** `status().budget_bytes` with a 256 MiB setting: automatic value -> 268435456.
- **Tests:** table of choices; `open_compute` on the software GPU; build start and end keep the limit.
- **Risk:** the limit changes no terrain: the planner does not read it. A user who stored another adapter now really calculates on it.
  GPU results of two cards can differ inside the documented tolerance, as today. The changelog says it.
- **New words:** app flag `--gpu-mem` (the CLI has it).

### B4. GPU memory that is RAM counts as RAM. Size S/M. After A1.
- **Problem [CODE]:** `set_ram_budget` (`executor.rs:351`) has no caller outside tests. An integrated GPU can keep up to 2 GiB of RAM
  that nobody counts.
- **Change:** set the bridge's budget in `open_compute` before the self-test starts (`gpu.rs:199`), and the same in the CLI.
  **NEW:** no new method on `GpuExecutor`: at the end of each job, if that budget is over its limit, the executor empties its idle
  buffers itself. So `SoftwareGate` needs no change. Do it outside the cache lock.
- **After the review:** idle buffers also go when the free memory falls while no GPU job runs, and before a step is refused at
  the set limit (`Budget::set_give_back`).
- **Before / after:** `ram.used()` after a job on the software GPU: 0 -> pool bytes; idle bytes after a job at a low cap: 0.
- **Tests:** one shared budget (`Budget::same`); **cap 1 GiB, a full pool and a large CPU node -> no failure**; tight-budget bit
  tests with these charges on.
- **Risk:** before A1 this would make CPU nodes fail. **New words:** none.

### B5. The limit during a build, and an honest number. Size S.
- **Problem [CODE]:** `status()` reports the old limit (`executor.rs:612`), and `reserve` ignores the cap (`:481`). The build child starts
  before the app makes room (`terrane-panel-build/src/state.rs:260-265`).
- **Change:** use `pool.effective_limit`; make room before the start; undo it when the start fails.
- **Before / after:** reported limit during a build: old value -> 256 MiB.
- **Tests:** real executor on the software GPU: shrink, read, lift. A start that fails restores the cap.
- **Risk:** none for terrain. **New words:** none.

## 5. Package C: 3D view

**Files:** `terrane-app/src/render_bridge.rs`, `terrane-view/*`, `panels/terrane-panel-viewport/*`,
`terrane-app-core/src/debug/report.rs`, `terrane-ui-kit/src/widgets/progress.rs`, and the wait lines of C6 in the panels Sidebar, Colors
and Inspector. **Order inside the package: C1, C2, C3, C4, C5, C6.**

### C1. Count what goes to the GPU. Size S.
- **Problem [CODE]:** nothing counts uploads or texture memory.
- **Change:** `UploadStats` (bytes by kind, writes, textures made, live bytes), counted in `write_layer` (`renderer.rs:632`), `texture`
  (`:610`) and `modes.rs:399`; shown in `BackendStatus` and the Debug report.
- **Before / after:** this item gives the numbers. Expected before C4: the table of C4, column "now".
- **Tests:** exact bytes for 512 and 1024. **Risk:** none. **New words:** Debug report only (section 8).

### C2. Colours only on their own terrain; a stopped fill ends. Size S. Before C4.
- **Problem [CODE]:** (a) during an 8192 fill `scene` is still the old terrain, but the renderer has the new layout (`RB:1684-1711`).
  `want_colors` (`RB:1990`) can then cut colours for the wrong layout. Today they go to wrong places; with C4 it would be an error.
  (b) A fill that fails or loses its target stays "busy" for ever, so the window redraws without end (`backend.rs:109-114`).
- **Change:** (a) start and accept colours only when the layout of the scene equals the layout of the renderer. (b) In `update`, remove
  the fill when the preview bridge is idle, the tile queue is empty and `!fill.busy`; also when a newer request exists.
- **Before / after:** `busy()` after 1 of 4 tiles and a failure: true for ever -> false.
- **Tests:** beside `RB:3728`: failure after 1 tile; change to a mask during a fill; change of display mode during a fill; a normal end is
  not removed too soon.
- **Risk:** view only. **New words:** none.

### C3. The 3D view stops on a dead device. Size S.
- **Problem [CODE]:** `pump` still uploads and starts jobs (`RB:2148-2167`); buffer creation can panic there.
- **Change:** take the lost signal through `set_lost`. If it is set, `update`, `pump` and `render` drop everything and return. Catch the
  poll at `terrane-view/src/renderer.rs:445`.
- **Before / after:** bytes sent and jobs started after a loss (C1 counters): more than 0 -> 0.
- **Tests:** loss during a fill, during uploads and at rest.
- **Risk:** none without a loss. **New words:** none.

### C4. Page size that fits the picture. Size M. The main repair of this package.
- **Problem [CODE]:** each preview step uses full pages of 2052 x 2052, also for 256 px.

  Bytes for one edit, height and colour, at most (calculated; the critic calculated it again):

  | Preview limit | now | after |
  |---|---|---|
  | 512 and each drag step | 101.1 MB | 4.8 MB |
  | 1024 (start value) | 202.1 MB | 17.6 MB |
  | 2048 | 336.9 MB | 64.4 MB |
  | 4096 | 606.3 MB | 247.6 MB |

- **Change:** `TerrainLayout::fitted` in `pages.rs`: next power of two from 256 to 512, doubled up to 2048 while there are more than 256
  layers. Use it at the four places that must agree: `renderer.rs:1154`, `:1295`, `RB:791`, `RB:1687`. Remove the limit of 4 pages for
  each frame (`RB:91`, `:2097`) and keep the texel limit. No shader change.
- **Before / after:** C1 bytes against the table; frames until all pages are there; time of the upload calls on the software GPU.
- **Tests:** table of layouts, also long strips (262144 x 16): layers <= 256 and bytes not above today; old picture against new, at most
  1/255 difference; change the page count in the test at `RB:3835`; all viewport goldens.
- **Risk:** no terrain value changes. More, smaller calls (22 in place of 4 at 2048): their time on a real driver is not known.
- **If the pictures differ too much:** no 512 limit, only the next power of two up to 2048. This keeps the gain up to 1024.
- **New words:** none.

### C5. No full-rate drawing while Terrane only waits. Size M. After S2.
- **Problem [CODE]:** the 3D panel asks for a frame at once, in every frame of a preview (`viewport/src/lib.rs:1206-1213`). Only the
  monitor limits it. How much of the load is the window: [MEASURE].
- **Change:** camera or globe flight -> full rate, as now. Pages wait for upload (`uploads` > 0) -> full rate. Else busy -> `wait_frame`
  (33 ms). Busy to idle -> `settle` once. Jobs of `RB:1198` wake the window when they are ready.
- **Before / after:** frames for each preview (S1), processor ticks of each thread, frames until all pages are there (must not grow), time
  from a slider change to the picture (at most 5 ms more), frames at rest (0).
- **Tests:** the delay that egui reports: waiting 33 ms, flight 0, uploads 0, end one more pass and then none.
- **Risk:** an old label can stay without the `settle`. Terrain none. **New words:** none.

### C6. Other waits at the full rate. Size S.
- **Change:** `wait_frame` at: viewport `variations.rs:247`; sidebar `generate_flow.rs:559`, `import_flow.rs:448`, `export_color.rs:249`,
  `overlays.rs:129`, `tour_card.rs:535`; colors `tab.rs:1106, 1222`; inspector `import_settings.rs:80`. Check the endless bar at
  `terrane-ui-kit/src/widgets/progress.rs:103`: 33 ms if it stays smooth. 1.1.6 changed `export_color.rs`: use its new line.
- **Do not change** the motion in the graph, stack, tutorial and splash.
- **Before / after:** frames for each second during Variations and Import.
- **Tests:** the delay of each place. **Risk:** an answer is seen at most 33 ms later. **New words:** none.

## 6. Package D: start again after a reset

**Files:** `terrane-app/src/{eframe_host,kittest_host,main,update}.rs`, `cli.rs` (after step 0), a new `terrane-app/src/recover.rs`,
`terrane-app-core/src/state/autosave.rs`, `state/mod.rs`, `dispatch.rs`, `core.rs`, `ctx.rs`, `terrane-app/tests/app_startup.rs`,
`tools/ui-test.sh`.

### D1. A test that is like a real loss. Size S/M. FIRST.
- **Problem [CODE]:** `--simulate-device-loss` only raises a flag, so today's tests prove nothing about a real loss.
- **Change:** call `device.destroy()`, then poll once so that the lost signal is set, then go on. A second mode: loss inside a frame.
- **Before / after:** the checks at `tools/ui-test.sh:92` and `app_startup.rs:221` should now fail. **This confirms D2 on this machine. If they
  do not fail, stop and look at D2 again.**
- **Risk:** none for users (hidden flag). **New words:** none.

### D2. Save, and start again with the work. Size L.
- **Problem [CODE]:** egui panics at the first draw on a lost device, before the banner can appear. Up to 60 s of work can be lost.
- **Change:**
  1. Lost signal seen before or after the panels (`eframe_host.rs:185-242`): autosave, set a restart, close.
  2. `catch_unwind` around `run_native` (`:272`). Only when the lost signal is set: save if not saved, then restart. Any other panic goes
     on as now, with `crash.log`. Keep the document reachable outside the app; if it is borrowed, use the last autosave.
  3. Restart through the way that updates use (`main.rs:123`), with hidden arguments: autosave file, count and time of resets.
     **NEW:** also the path of the project file. `autosave::recover` makes a document without a path, so Save would ask for a name again.
  4. Second reset within 10 minutes: start with calculation on the CPU for that run. Third: no restart; write the message and the path of the
     autosave to the terminal and the log.
  5. A running build child gets the normal cancel (`ChildRun` does it when it drops). The user can continue it with Resume. Test it.
- **Before / after:** in the D1 test: panics that leave the program 1 -> 0, autosaves 1, restarts 1, project equal before and after.
- **Tests:** process tests in window mode under Xvfb: loss before the panels, inside a frame, new document without a name, two and three
  losses, failed save, loss with a running build, panic without a loss (must stay a crash).
- **Risk:** undo history and window state are lost; the changelog says it. Whether a real card gives a window at once after the restart: needs a
  real card. Terrain none.
- **New words:** 2 toasts and 1 terminal line (section 8).

### D3. Offer unsaved work after a crash. Size S/M.
- **Problem [CODE]:** `autosave.rs:8` says that the start offers "Recover", but `recoverable()` is called only in tests.
- **Change:** one toast at the start with the button Recover (the action exists).
  **NEW:** a file in the folder does not prove a crash. Quit without saving leaves its autosave there, and another open Terrane window uses the
  same folder. So write a small file for each running process (process number, start time, autosave path, project path); remove it, and the
  autosave of discarded work, at a normal end. Offer only the work of a process that is gone. Work of 1.1.6 and older is not offered.
- **Before / after:** toasts at the start: crash 0 -> 1; normal end 0; Quit without saving 0; second window 0.
- **Tests:** these four cases, and a process number that is in use again.
- **Risk:** a wrong offer would confuse; the cases above cover it. **New words:** one toast.

## 7. Merges and checks

```
Step 0 -> A1 + A2 + A3 -> B1 + B2 -> C1 ... C4 -> B3 + B4 + B5 -> C5 + C6 -> D1 + D2 + D3 -> A4 + A5 (+ A6)
```

- Coding goes on at the same time in all four packages. Fixed rules: B4 after A1; C4 after C2; C5 after S2; B3 not without B4; D last of
  the GPU items, because its process tests use B1 and C3.
- A4 and A5 do not depend on B, C or D. They can merge earlier when they are ready.
- One team for each file. Exceptions: `engine_bridge.rs:1361` and `gpu_setup` in `terrane-cli/src/main.rs` (B, after A3).
- The machine has 4 cores. Write at the same time, but run app, GPU and memory tests one at a time (`tools/agent-env.sh` has the locks). Memory
  measurements run alone.

**Measure at step 0 and again before the release:**

| What | How |
|---|---|
| Terrain unchanged | hash of all outputs of all templates, `--compute cpu`, 1 and 4 threads: **all equal** |
| Failures at a low cap | fake cap 1 GiB: `OutOfBudget` 0 |
| Peak memory | `memrun.py` (VmHWM), Mountain Range, 1024 and 2048 |
| Upload bytes | C1 counters for 512, 1024, 2048 and 4096 against the table |
| `prepare` after a change of Season | 1 -> 0 |
| Pictures in a 2 s drag | 0 -> more than 10 |
| Frames for a preview of 10 s, mouse still | S1 with `--debug`, no script (a script forces the full rate). 144 Hz is arithmetic, not a measurement |
| Reset | 0 panics that leave the program, 1 autosave, 1 restart |

**Only the user's computer can tell.** Ask for `terrane gpu info` and the Debug report with an 8K preview open. Open points: how the two drivers
report a loss; whether the window opens at once after a restart; the time of many small uploads; what the AMD GPU reports as its memory.

**If time is short:** leave out A6, C6, B5, then A5. A release with step 0, A1-A3, B1, B2, C1-C4 and D is already useful.

## 8. New user words (for the owner's approval)

| Where | Exact text |
|---|---|
| Toast after a restart | "The graphics card was reset. Terrane started again with your work." |
| Toast after the second reset | "The graphics card was reset again. Terrane now calculates on the CPU." |
| Terminal and log, third reset | "The graphics card was reset three times. Your work is in <path>." |
| Toast at the start | "Terrane found unsaved work from the last time." Button: "Recover" (exists) |
| Help of Climate, in place of "Changing any parameter runs the year again." | "Season, Map, Full rain and Full snowfall change at once. Other parameters run the year again." |
| App flag, `--help` | `--gpu-mem`: the same text as in the CLI |
| Debug report | "3D view: sent to the GPU 17.6 MB, textures 12.8 MB" |
| Debug log | "120 frames", added to the line "preview ready" |

**Two decisions: BOTH APPROVED by the owner on 2026-12-30:**
1. After a graphics reset Terrane starts again by itself (undo history is lost). Advice: yes. The other way is that it closes, as today.
2. A stored GPU adapter begins to work. Users who chose one can see small GPU differences inside the documented tolerance. Advice: yes, with a
   line in the changelog.

**Draft for the changelog:**
- Fixed: When little memory is free, Terrane calculates more slowly in place of a stop with "Not enough memory".
- Fixed: After a reset of the graphics card, Terrane saves your work and starts again with it. The undo history is not kept.
- Fixed: After a crash, Terrane offers your unsaved work at the next start.
- Fixed: "GPU adapter" and "GPU memory budget" in Settings now work for the preview. If you chose an adapter before, the preview now uses it.
- Changed: The 3D view sends much less data to the graphics card for each edit.
- Changed: Climate shows another season or map at once.
- Changed: The 3D view shows pictures during a long drag of a slider.
- Changed: While Terrane calculates, it draws its window about 30 times each second. The camera stays as smooth as before.

Use each line only after its measurement.

## 9. Not in 1.1.7

| Item | Reason |
|---|---|
| Eval drops results after the last reader; unused outputs (M2, M7) | A wrong count costs time. First measure whether this is the main cause of 8-9 GiB. First item for the next update |
| Real memory of nodes in the reservation (M6) | Numbers not proved; higher values also mean fewer jobs at once. Needs a counting allocator |
| Streaming of large pictures, Export color image (M8, M9) | M to L, and on top of new 1.1.6 code |
| Build tile cache in the budget (M10), thread count (M11), very large maps (M12) | Measure after A1 |
| Automatic GPU limit from free memory (G2) | Needs a real card. The first formula was wrong: it must use free + own pool |
| Exact adapter name (G5), "Calculates / Draws" (G6), smaller first blocks (G7) | Rare, more words, or not measured |
| Error handler of the window device (loss 2) | A hidden error can give a wrong picture. C4 lowers the need, D3 offers the work after such a crash |
| Timeout counts as a loss (loss 4) | Needs a decision and a real card: a slow healthy card could lose its GPU for the session |
| Planner says GPU after two losses and a change of the setting (loss 5) | Rare; the results are right |
| Old test scene at the start (loss 9) | Small gain; the offscreen tests use it |
| No upload of unchanged pictures (U3) | Can show an old picture; needs a clear "not confirmed" state |
| Copies in jobs and on the UI thread, tiled 8192, reference picture (U4-U7) | Same functions as C4. Do them after C4, with its numbers |
| Reuse of textures, exaggeration in the shader (U8, U9) | Needs a real card; large |
| Second solve above the simulation resolution (C) | Changes the coarse pictures: owner decision |
| Fusion keeps dear results (D), cache by calculation time (H) | Use more memory or change what is kept. Do them together, after A1 |
| Separate blend step (E), world values in keys (F) | A forgotten value gives a wrong picture |
| Card pictures after a move (G2 of repeated work) | The signature has no resources. **Possible bug today:** after painting, a card picture can stay old (`card_preview.rs:498`). Confirm with a test |
| Shared running work (G3, G4) | Deadlock risk; large |
| Lava Flow with Width 50 (I) | Gain not known: profile first |
| Missing-inputs plan, signatures in large graphs (J, K) | Good next items. J needs two keys: ghost paths depend on the card position |
| Late cancel in some nodes (N), step counts (L) | Many packs; no fault for the user in small previews |
| More display-only parameters (rest of B: droplets, Wind Sand, Snow, ice, water, staining) | Not checked in full. Add one by one with the test of A4 |
| Setting for the GPU that draws | A wrong choice can give no window; not testable here |
| JSON probes in each frame (L6) | The tutorial reads them; after C5 they cost less |
