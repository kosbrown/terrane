# Terrane 1.1.7: GPU reset and device loss

Read-only study of wt-120 (HEAD 815f8ff = 1.1.5 + committed 1.1.6 parts). Nothing was built or run.
Paths are relative to wt-120/crates. EGUI = egui-wgpu-0.38.1/src, WGPU = wgpu-30.0.2/src,
CORE = wgpu-core-30.0.2/src, HAL = wgpu-hal-30.0.2/src (all in ~/.cargo/registry; not patched).
"Proved" = follows from the code. "Measure" = needs a run or a real card.

## State today

- 1.1.5 (commit 44bb54f) repaired RAM only. It changed nothing in terrane-gpu, terrane-view,
  terrane-app/src/gpu.rs or render_bridge.rs. No device-loss repair.
- There are two devices. COMPUTE device: terrane-gpu. WINDOW device: made by eframe, shared by egui's
  paint, ViewportDriver and RenderBridge/ViewRenderer.
- Compute already has a good base: first loss opens the device again once, second loss or a failed
  reopen turns GPU off (terrane-gpu/src/recover.rs:30-36, 81-105; executor.rs:380-416, 478-506). A failed
  job's outputs are discarded and the CPU does the node (terrane-core/src/eval/backend.rs:627-706,
  745-775). So a loss cannot put half a GPU result in the terrain.
- Window: loss makes an autosave and a banner (terrane-app-core/src/core.rs:711-736), with "Quit" only.
- All tests use `device.destroy()` (terrane-gpu/src/fault.rs:234) or only raise a flag
  (terrane-app/src/eframe_host.rs:193-200; kittest_host.rs:35-39). Neither is a driver reset: see 1 and 3.

## 1. Window device lost: the app panics at the next paint  [HIGH, L]

Problem: the banner "The graphics device was reset. Restart Terrane..." cannot appear after a real loss.
Proof (proved):
- EGUI/renderer.rs:1087-1100 (index) and 1133-1146 (vertex): `write_buffer_with` = None -> `panic!`.
- CORE/device/queue.rs ~751: write_buffer validation starts with `check_is_valid()` -> Err(Lost).
  WGPU/backend/wgpu_core.rs:304: a DeviceLost error is not reported, the call returns None.
- EGUI/winit.rs:885 fills the buffers BEFORE :903 gets the surface texture, so EGUI's own handling of a
  lost surface is never reached.
- Every frame with anything to draw does this. The panic is on the UI thread.
- Same type of panic in our code: `create_buffer_init` ends in `.expect("Failed to get mapped range...")`
  (WGPU/util/device.rs:70-72); on a lost device create_buffer gives an invalid buffer. Used at
  terrane-view/src/renderer.rs:2088-2100 (callers 897, 903), terrane-view/src/mesh_proxy.rs:205, 212,
  terrane-app/src/gpu.rs:496, 501.
Effect: the app closes. If the loss is seen before `ui()`, the autosave at core.rs:711 runs first. If the
loss happens later in the same frame, the panic comes first and work since the last timed autosave
(default 60 s, state/autosave.rs:59) is lost.
Repair:
 a. eframe cannot replace the device of a running Painter, so restart the program. main.rs:123-128 already
    does this after an update (exec of `update::Restart`). Reuse it: on loss, autosave, then exec the same
    program with a hidden argument `--recover-after-reset <autosave>`.
 b. eframe_host.rs:185 `ui()`: right after `d.prepare` (:201) and again at the end (:241), if `lost()` is
    set: save, set the restart. `ViewportCommand::Close` is not enough alone: eframe still paints that
    frame. So also (c).
 c. eframe_host.rs:272: catch_unwind around `eframe::run_native`. If it unwinds AND LostSignal is set: save
    if not saved yet, then restart. If LostSignal is not set: resume_unwind (a normal crash must stay a
    crash with its log). Saving after unwind needs the document outside the App: hold AppCore in an
    Rc<RefCell<..>> shared with run() (try_borrow; if it fails use the last autosave).
 d. debug/crash.rs:75-90 `guard` writes crash.log only for a panic that leaves it. The catch of (c) is
    inside `guard`, so a handled loss gives no crash report; write one log line instead.
 e. Loop guard: carry a count and time in the hidden argument. The second reset within 10 minutes starts
    with compute = CPU for that run and a software window adapter (lavapipe) if there is one. The third
    does not restart; it prints the message and the autosave path.
 f. Compute after a restart: first restart keeps the user's setting (a new process gets one new try).
Risk: terrain none. App: the document passes through the existing autosave format; Undo history and window
state are lost, say so in the release notes. A running build child (Build tab) must keep or stop
cleanly: check panels/terrane-panel-build/src/child.rs before coding.
Measure: count panics (0), saves (1), restarts (1), with a real `rs.device.destroy()` at frame N under Xvfb
and lavapipe. Compare the project before and after. The before value: a crash at frame N+1 is EXPECTED
from the code; run it first to confirm.
Tests: loss before ui(), loss inside ui(), loss with a new document, two losses, failed save.
New words: "The graphics card was reset. Terrane started again with your work."

## 2. No error handler on the window device: one GPU error closes the app  [HIGH, M]

Proof (proved): only the compute device calls on_uncaptured_error (terrane-gpu/src/device.rs:173). The
default handler panics (WGPU/backend/wgpu_core.rs:692-695). The window device takes textures and buffers
of large size: terrane-app/src/render_bridge.rs:1216, 2097-2145, 2199. Also, when the driver has no memory
for some calls, wgpu marks the device lost (CORE/device/resource.rs:701-710), which leads to item 1.
Effect: a full graphics memory while showing a large terrain can close the app.
Repair: terrane-app/src/gpu.rs:302 `install_lost_handler`: also set on_uncaptured_error. Record the first
message, count them, log each kind once. Out of memory -> viewport state "not enough graphics memory";
RenderBridge drops its target and pages and tries once with half the page budget. Validation -> log, keep
the last image. Wrap the big creations in an OutOfMemory error scope (terrane-gpu/src/error.rs `scoped`
is the pattern), so the bridge knows which one failed.
Do not hide errors in tests: kittest host must fail when the count is not 0.
Risk: terrain none. A hidden validation error could give a wrong picture: hence count and log.
Measure: error count; panics 0 with `fault::provoke_validation` (fault.rs:221) on the window device.
New words: "Not enough graphics memory for the 3D view."
Overlap: the uploads/VRAM topic (uploads.md) owns the page budget.

## 3. A real reset makes `Device::poll` panic, not return an error  [HIGH, S]

Proof (proved for the library; that a given driver returns DEVICE_LOST here is Measure):
WGPU/backend/wgpu_core.rs:1916-1926: every poll error except Timeout and WrongSubmissionIndex is fatal
(`handle_error_fatal`). HAL/vulkan/device.rs:3045-3071 maps VK_ERROR_DEVICE_LOST to Lost;
CORE/device/resource.rs:884-899 passes it on. `destroy()` never takes this path, so no test covers it.
Places:
- terrane-gpu/src/device.rs:256: poll first, `is_lost()` only after (:260).
- terrane-gpu/src/executor.rs:559: `dev.wait(None)` is OUTSIDE the catch_unwind at :542. The panic skips
  watchdog.disarm (:560), drop order and handle_loss (:503-506). It is caught only at
  terrane-core/src/eval/backend.rs:656, as "executor panicked" (Validation).
- terrane-gpu/src/readback.rs:101, 107: a failed map becomes Validation, not DeviceLost (:104, :110).
- UI thread: terrane-app/src/gpu.rs:720 (Scene::render_and_wait), :730ff (read_back);
  terrane-view/src/renderer.rs:445-454 (`wait_indefinitely`; screenshots and tests).
Effect: result is still right (CPU), but the loss is noticed one job late (executor.rs:486), a second node
loses its GPU try, and the user reads a technical message.
Worse, a saved wrong fact: in the self-test, Validation means FAILED (terrane-gpu/src/selftest.rs:389-392)
and FAILED is stored (:539-553). A reset during the self-test therefore turns that kernel off on this
driver in every later session. DeviceLost would be "not tested, again later" (:394).
Repair: in `wait_at_most` wrap `device.poll` in catch_unwind; on panic, `self.errors` lost-flag set (add
`mark_lost(msg)`), return DeviceLost. :559 is then safe; disarm through a Drop guard. In readback.rs map
errors to DeviceLost when `dev.is_lost()`. In selftest.rs:389 check the executor's device_losses before
and after: if it changed -> NotTested. Same wrapper for the three UI-thread polls.
A caught panic gives no crash.log (debug/crash.rs:75-90 writes only when a panic leaves `guard`), but the
hook still runs and may print on stderr: check that it does not alarm the user.
Risk: terrain none. catch_unwind around the poll: wgpu-core locks are parking_lot (no poison) - confirm.
Measure: new fault kind `PanicInPoll` (fault.rs) that panics inside the wrapped closure: device_losses,
notices (1), watchdog state, stored self-tests (0 failed).
Size S for the repair, S for the tests. New words: none.

## 4. After a timeout the hung device is used again  [MEDIUM, S/M]

Proof (proved): checkpoint Timeout only fires the watchdog (executor.rs:958-963); then :559 waits the full
device limit again; is_lost() is false, so no handle_loss. The engine turns off only that kernel, so each
other kernel can wait again. Limit 10 s (watchdog.rs:20): up to about 20 s for each kernel (calculated).
Repair: in `run_locked`, when r is Timeout skip the wait at :559 (or wait 100 ms); in :503 treat Timeout
as a loss: `handle_loss` with "the graphics card did not answer". First time: new device; second: off.
Buffers of the old device must not go to the pool: pool.reset already changes the generation
(pool.rs:276-279, 307-311).
Risk: a slow but healthy card loses its device after one long strip. Results are the same (CPU). Two such
timeouts end GPU compute for the session: that is a decision for the coordinator.
Measure: seconds from fault to CPU result, and number of waits, with the injected hang (faults.rs tests).
New words: "The graphics card did not answer. Terrane now calculates on the CPU."

## 5. The executor is off but the planner still chooses GPU  [MEDIUM, S/M]

Proof (proved): `off` lives in the executor for the whole process; the session's own flag lives in
GpuSetup, made new when the compute setting changes (terrane-app-core/src/engine_bridge.rs:698-706).
`plan()` checks only the session (terrane-core/src/eval/backend.rs:404); `gpu_in_use` too
(engine_bridge.rs:679-689). `set_lost_callback` (executor.rs:361) has no caller except tests/robust.rs:287.
Effect: change CPU -> Auto after two losses: status bar says GPU, nodes try GPU, each fails, up to two more
false "device lost" notices, then off again. Results stay right.
Repair: add `is_off()` to the GpuExecutor trait (default false) next to `status()`; `BackendSnapshot::take`
/plan() returns SessionOff; gpu_in_use() and statusbar.rs:63-69 follow. Settings text exists already
(panels/terrane-panel-shell/src/settings/performance.rs:436-438). Connect the lost callback to ONE toast;
suppress the per-node toast for DeviceLost (engine_bridge.rs:1281-1293), keep it in Issues.
Risk: terrain none. Measure: GPU jobs tried after off (must be 0), number of toasts (1).
New words: "The graphics card was reset. Terrane uses it again." (device opened again) and
"The graphics card was reset. Terrane now calculates on the CPU." (off).

## 6. The 3D view keeps feeding a dead device  [MEDIUM, S]

Proof (proved): the panel stops only `render` (panels/terrane-panel-viewport/src/lib.rs:985-1013).
RenderBridge::update -> pump still uploads and starts light, sky and colour jobs (render_bridge.rs:1964-1980,
2148-2167). create_buffer_init there can panic (item 1).
Repair: give RenderBridge the LostSignal; at the start of update(), pump() and render(): if lost, drop
renderer, target, queues and return. gpu.rs:849 `prepare` already does its part.
With item 1 this state lasts at most a frame, but it is needed for the case "no restart" (1e, third loss).
Measure: bytes uploaded and jobs started after loss (0). New words: none.

## 7. Buffers in flight and drop of the dead device  [MEDIUM, S; the panic itself is Measure]

Proved safe: map callbacks return an error on loss; leases of the old device are dropped, not pooled
(pool.rs:276-279); no GPU buffer lives across jobs (executor.rs:675-683).
Open: `Queue::drop` (CORE/device/queue.rs:275-311) accepts Lost, but panics on other errors, and after
Lost too it asserts `queue_empty`: unfinished work on the dead device can fail that assert. handle_loss drops the old device (executor.rs:395, :381 `old`), outside any
catch in terrane-gpu, while it holds the `recovery` lock. After a hang (item 4) this is more probable.
HAL/vulkan/mod.rs:1513 uses queue_wait_idle, which has no time limit: on a hung card the drop can block.
Repair: send dead devices to a detached thread "gpu-drop" that drops inside catch_unwind; do not wait for
it, also not at exit. Mutex use already handles poison (into_inner).
Measure: with a real hang only. On lavapipe: destroy with work still queued, count panics.

## 8. Window surface  [LOW, no work now]

Surface loss with a healthy device is handled: EGUI/lib.rs:423-445 (Outdated -> configure, Lost ->
create again, others skip). `configure_surface` has an `.expect("The surface isn't supported...")`
(EGUI/winit.rs:362); after an adapter reset it can panic (Measure). catch_unwind of item 1c covers it when
the device is also lost; else it stays a normal crash with the timed autosave.

## 9. Old test scene blocks the UI thread  [LOW, S]

Proof (proved): ViewportDriver::prepare draws the built-in Scene and waits for it at start and after each
size change (gpu.rs:849-904, 713-727), although RenderBridge draws the real view. It is one of the three
polls of item 3 on the UI thread.
Repair: in the window host do not create Scene when RenderBridge is present; keep it for --offscreen tests.
Check first who uses the frame_ms of `RendererInfo` and `viewport_json` (kittest_host.rs:197).
Measure: calls of render_and_wait for 20 resizes (before: about 20 by the code; after: 0).

## 10. Offer the autosave after a crash  [MEDIUM, S/M]

Proof: state/autosave.rs:8 says the app offers "Recover" at start. `recoverable()` (:175) has only test
callers (grep over all crates). So after a crash the user must know the path. The action exists
(action.rs:188; dispatch.rs:357-371).
Repair: at start, one toast if there is a file from an unfinished session. Item 1 uses the same open path
but without the question.
New words: "Terrane found unsaved work from the last time." with the button "Recover" (exists).

## 11. Tests that behave like a real loss  [must come first, M]

- `--simulate-device-loss N`: call `rs.device.destroy()` as well (eframe_host.rs:193, kittest_host.rs:35).
  This changes tools/ui-test.sh:92-94 and terrane-app/tests/app_startup.rs:221-252: they will fail until
  item 1 is done. That is the proof for item 1.
- fault.rs: `PanicInPoll` (item 3).
- kittest host: catches nothing today; it needs the same recovery function or the test must be a process
  test in window mode under Xvfb.
- Terrain guard: same graph with a loss in the middle, strict compare with the CPU result of the node
  that fell back (must be bit-equal to `--compute cpu` for that node).

## Order

11 (part a) -> 3 -> 1 -> 6 -> 2 -> 5 -> 4 -> 7 -> 10 -> 9. If time is short: 11, 3, 1.

## Terrain results

No item changes a kernel or a CPU node. But which device does a node can change after a loss, as today:
GPU and CPU agree within the kernel tolerance, not bit by bit. Items 4 and 5 make the CPU more frequent
after a fault only. In a session without a fault nothing changes.

## Not proved, needs a real card (NVIDIA and AMD)

- Does the wait return DEVICE_LOST or only time out? Are both devices lost together?
- Does the device open again in the same process? If not, compute goes to CPU (path exists).
- Does the restarted window open directly after a reset, or does it need a short wait and retry?
- Does the drop of a dead device block or panic (item 7)?
- AMD (from memory, not checked): `cat /sys/kernel/debug/dri/*/amdgpu_gpu_recover` as root causes a reset. The user must agree first:
  it can end the desktop session.
- Not read: panic protection of every CLI caller of `exec.run` (gpu bench, gpu info).
