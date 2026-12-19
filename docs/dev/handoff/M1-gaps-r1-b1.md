# M1 gaps, round 1, batch 1

Four definition-of-done gaps closed, each with tests. Commits: `M1 gaps: ...` (4 commits).

## 1. V1 / A0: the software triangle budget comes from A0's measurement

- `crates/terrane-app/src/render_bridge.rs`: `install` now calls the new `bridge_for(rs)`. On a
  software adapter (a Cpu device type, or `TERRANE_SOFTWARE`), `bridge_for` gets the frame time
  from `software_frame_ms(rs)` and passes it to `RenderBridge::new`, so the caps use
  `Caps::software_budget(measured)` instead of the 150k starting value.
- `software_frame_ms`: `TERRANE_SOFTWARE_FRAME_MS` if set (`FRAME_MS_ENV`; a number of ms, or
  `off` / `none` / `0` for the starting budget). Otherwise A0's `measure_frame_time` on the
  150,152-triangle scene at 800 x 500 for `STARTUP_MEASURE_FRAMES` (8) frames after one warm-up
  frame. The median is scaled to 150k triangles (`frame_ms_150k`). The result is cached for each
  adapter (name, driver) and process. This takes about 0.3 to 0.6 s at start-up on lavapipe.
  A failed measurement prints a note and uses the starting budget.
- New accessors: `RenderBridge::caps()` and `RenderBridge::measured_ms()`. At start-up the app
  prints one line to stderr:
  `terrane-app: software viewport on <adapter>: 35.0 ms per 150k triangles, budget 85714 triangles`.
- The UI script harness (`tests/ui/_harness/run.sh`) pins `TERRANE_SOFTWARE_FRAME_MS=35`, A0's
  32-37 ms measurement on the reference machine. Without the pin, screenshots and goldens would
  depend on how fast the machine is and how loaded it is. One run here measured 57 ms
  while another agent was building, which gives a budget of 52,655.
- Tests: `render_bridge::tests::the_frame_time_setting_is_read`,
  `the_frame_time_is_scaled_to_150k_triangles`, and
  `gpu_the_installed_bridge_takes_its_budget_from_the_measurement`. On lavapipe this last test
  checks software mode, a measured value, `budget == Caps::software_budget(measured)`, a budget
  below 150k when the frame time is over 20 ms, the per-process cache, and that the backend the
  hosts install reports software mode.

## 2. A7: a UI script checks camera presets and a free angle against goldens

- A2's script language has a new condition, `golden`. It works in both `assert` and `wait until`:
  `{"assert": {"golden": "${script_dir}/golden/x.png", "pane": "viewport", "tolerance"?: 12, "max_differ"?: 0.01}}`.
  It compares the frame image, or the part covered by a pane, with a PNG. The sizes must match,
  and at most `max_differ` of the pixels may differ by more than `tolerance` in R, G or B. The
  defaults are A7's (1 % of the pixels, 12 levels). With `TERRANE_BLESS=1` the image is written
  as the golden. When a comparison fails, the image is kept as `<out>/<name>.actual.png`.
  The code is in the new `crates/terrane-app-core/src/automation/golden.rs` (`crop`, `read_png`,
  `write_png`, `count_differing`, `check`), plus `script.rs` (parse), `runner.rs` (eval;
  `Snapshot` now carries `out_dir`) and `mod.rs`. terrane-app-core now depends on `png`
  (workspace dependency).
- `tests/ui/viewport_presets_golden.jsonl`: opens the landscape fixture and shows the Stack node.
  It checks all 10 presets (keys 1-9 and 0) and one free angle reached by a left-button drag from
  Isometric SW, in orthographic and in perspective, which is 22 golden checks. For perspective,
  each preset is followed by `view.projection`; for orthographic, only the Perspective preset is.
  Before each check it waits until the animation stops and the viewport is no longer busy, then
  waits 3 more frames.
- The goldens are kept per tier because the window sizes differ:
  `tests/ui/golden/viewport_presets/a/*.png` (offscreen, 1060 x 518 pane) and `b/*.png`
  (Xvfb window). The harness exports `TERRANE_UI_TIER=a|b` for each run. Outside the harness,
  the script needs `TERRANE_UI_TIER` (and `TERRANE_SOFTWARE_FRAME_MS=35` to match the goldens).
  To re-bless: `TERRANE_BLESS=1 tests/ui/_harness/run.sh tests/ui/viewport_presets_golden.jsonl`.
- Verified: tier A passed 3 times and tier B passed 2 times in a row. A negative check, with one
  golden swapped for another view in a scratch copy, failed with
  "229857 of 549080 pixels differ" and wrote the `.actual.png`.
- Tests: `automation::golden::tests` (3) and
  `automation::runner::tests::golden_conditions_compare_the_pane_with_a_png` (missing golden,
  match, wait-until match, mismatch, tolerance, whole frame, missing pane, parse errors).
- The Rust golden test of the bridge (`gpu_camera_presets_and_a_free_angle_match_the_goldens`,
  22 goldens at 320 x 200) is unchanged. It still guards the renderer apart from the UI.
- The goldens take 6.4 MB (44 PNGs).

## 3. A1: a shortcut of a disabled action does nothing

- `crates/terrane-app-core/src/core.rs`: the key loop queues an action only when
  `dispatch::is_enabled` allows it, the same check that greys out its menu item. Ctrl+. with no
  build running, and Ctrl+Z with nothing to undo, are now silent.
- Test: `core::tests::a_shortcut_of_a_disabled_action_does_nothing`. It checks Ctrl+. (no
  "Cancel build" toast, nothing queued) and Ctrl+Z (no toast), and that an enabled shortcut
  (Ctrl+Alt+S, which hides the sidebar) still runs. The UI script `keyboard_only.jsonl` still
  passes.

## 4. GP1b: the robustness tests no longer need `--test-threads=1`

- `crates/terrane-gpu/tests/robust.rs`: every test first takes one shared lock (`serial()`,
  which still works after a test panics). Tests that use the shared executor get it through
  `shared()`, which clears faults, sets a long watchdog limit and lifts the pool cap first, so a
  failed earlier test cannot leak state into the next.
- `cargo test -p terrane-gpu --test robust` (default parallel test threads) passed 8 of 8 three
  times in a row. CI's `--test-threads=1` still works.

## Edits outside packages' usual owners

- A7 / A0 file `render_bridge.rs`.
- A1 file `core.rs`.
- A2 files: `automation/{mod,script,runner}.rs`, `runner/tests.rs`, the new `golden.rs`, and
  `tests/ui/_harness/run.sh`. In the harness: the `TERRANE_SOFTWARE_FRAME_MS` pin, the
  `TERRANE_UI_TIER` export, and two header comment lines.
- GP1b file `tests/robust.rs`.
- `Cargo.lock`: `png` added to terrane-app-core.

No contract changes.

## Known issues

- Two tier-A failures in the full harness run come from the other agent's in-progress welcome
  work, not from this batch: `open_fixture` and `verify_app_e2e` waited on
  `/panels/welcome/coach`.
- `viewport_edit_cancel` timed out once while the machine was loaded. It passed on two reruns
  (with the budget pinned and with it off).
- The start-up measurement blocks the first frame for a fraction of a second, once per process.
  It is not evaluation work, so the thread rules are kept. A persistent per-adapter cache on disk
  would remove even that; it is not done.

## Test commands

```
tools/agent-env.sh gaps headless -- cargo test -p terrane-app-core
tools/agent-env.sh gaps app -- cargo test -p terrane-app --features trial-nodes -- render_bridge
tools/agent-env.sh gaps gpu -- cargo test -p terrane-gpu --test robust
tests/ui/_harness/run.sh tests/ui/viewport_presets_golden.jsonl        # tiers A and B
```
