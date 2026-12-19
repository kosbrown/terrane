# M1 gaps, round 2, batch 1

Two definition-of-done gaps are closed. Each has a test. Commits: `M1 gaps: ...` (3 commits).

## 1. A6 / A2: every UI script run starts from fresh prefs

Cause: `tests/ui/_harness/run.sh` exported one `XDG_CONFIG_HOME` (and state and data folders)
under `OUT/` for every script and both tiers. Since round 1 batch 2 the app reads and writes
`prefs.json` there. After the first run that ended the coach marks, `coach_marks_done: true`,
favourites and recents leaked into every later run. So `keyboard_only`, `open_fixture` and
`verify_app_e2e` failed whenever another script ran before them.

Fix (`tests/ui/_harness/run.sh`, owned by A2; a small edit):
- New helper `fresh_xdg DIR`. `run_script` declares `local -x XDG_STATE_HOME XDG_CONFIG_HOME
  XDG_DATA_HOME` and points them at empty folders `OUT/<script>/<tier>/xdg-{state,config,data}`.
  The prefs, autosaves and recents of a run therefore stay in that run's artefact folder, where
  you can inspect them after the run. The `--self-test` recordings (`rec_dir`, `rec_pipe`) also get
  their own folders. The global export under `OUT/xdg-*` stays only as a fallback, so nothing
  ever writes to the user's own folders.
- New harness script `tests/ui/_harness/fresh_prefs.jsonl`. It waits for the Welcome sheet,
  presses Enter, waits for coach mark 0, presses Escape and waits until the coach marks end.
  Ending them writes `coach_marks_done` to that run's prefs.
- Test: `run.sh --self-test` now has the check "tier A/B: every run starts with fresh prefs"
  (`fresh_twice`). It runs `fresh_prefs.jsonl`, checks that this run's own `prefs.json` exists
  and records `coach_marks_done: true`, checks that nothing was written to the shared
  `OUT/xdg-config`, and then runs the script a second time. With shared prefs, the second run
  would time out waiting for coach mark 0. Without `--self-test`, `fresh_prefs.jsonl` runs like
  any other script, because every `*.jsonl` under `tests/ui/` is run.

## 2. A7: viewport_edit_cancel was flaky in tier A

Cause: this was a real bug, not machine load. The failure dump of the earlier run shows the
viewport showing generation 3 at 4096 px, with the 8K fill of generation 3 stuck at 2 of 16
tiles and `jobs: 0`, while the edit's request had long finished. `terrain.preview_res`
changes the resolution cap, and `EngineBridge::ensure_session` then starts a new
`PreviewSession`, whose generation count starts again at 1. The viewport's `RenderBridge::show_rung`
drops a rung when `(fill.generation, fill.res) > (generation, res)`. That rule treats a rung as
older than the fill. So the edit's rungs, which carried generation 1 or 2 from the new session,
were taken as older than the fill of generation 3 and never shown. The fill never ended and
`/panels/viewport/busy` stayed true. Whether the bug struck depended on how many requests each
session had seen, which depends on frame timing. So it looked like load.

Fix (`crates/terrane-app-core/src/engine_bridge.rs`, A3's file):
`EngineBridge` keeps `gen_base` (set to the highest generation handed out, `gen_issued`, whenever
a new session starts) and adds it to every session generation it hands out:
`request_preview`'s return value, `PreviewResult::generation` and `PreviewTile::generation`.
`in_flight` stays in the session's own count, for matching events. Generations the bridge hands
out now only grow over the bridge's life. This is documented on `request_preview`. No contract
or public signature changed.

- Test: `engine_bridge::tests::generations_keep_growing_across_sessions` makes requests at cap
  512, then 256, then 512 again, and checks that the generations increase strictly and that
  `latest()` carries them. It fails without the fix (checked).
- `wait idle` still covers only the engine, jobs and queued actions, not the viewport's busy
  flag. The script waits for that flag explicitly (line 15), which is the right check: the flag
  turns false within about 1 s after idle now.

## Results on this machine

- `TERRANE_PACKAGE=M1-gaps-r2-b1 tests/ui/_harness/run.sh --out <S>/all` (every script, tiers
  A and B): 28 of 28 runs ok, exit 0. `viewport_edit_cancel` line 15: 584 ms (A), 1123 ms (B).
- `run.sh --self-test tests/ui/_harness/fresh_prefs.jsonl`: all checks ok, including both
  "every run starts with fresh prefs" checks.
- `viewport_edit_cancel` tier A alone, 3 runs in a row: 3 of 3 ok.
- `cargo test -p terrane-app-core`: all pass; clippy `-D warnings` and rustfmt clean.

## Known issues

None new.

## Test commands

```
tools/agent-env.sh <you> headless -- cargo test -p terrane-app-core --lib engine_bridge
tests/ui/_harness/run.sh --self-test tests/ui/_harness/fresh_prefs.jsonl
tests/ui/_harness/run.sh            # every script, both tiers
```
