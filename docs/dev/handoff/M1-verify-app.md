# Handoff M1 verify app (adversarial verifier, lens "app")

Checked in the real binary (`terrane-app`, tier A `--offscreen` and tier B window under
`xvfb-run`, lavapipe/llvmpipe) through A2's automation: Welcome, new terrain from the Blank
template, trial nodes from the library (search, Enter, drag onto the editor and onto the
viewport), a wire dragged in the graph, an inspector slider, undo and redo (keys and spam),
Save dialog, Save As, reopen, Stack view, library search, every default shortcut, light theme,
UI zoom, broken and missing files, an unwritable save path, odd text (CJK, emoji, `../`, 500+
characters) in the search and the document name, slider drags interleaved with undo while the
preview evaluates.

At the start the binary had only the A0 shell and the viewport (graph, stack, inspector and
sidebar were not registered). The registration landed concurrently in "M1 verify look: register
the M1 panels in the app" (`panels.rs`), so it is not counted here.

## Fixed (each with a test)

| Commit | Defect | Files (owner) |
|---|---|---|
| Escape that ends text editing | egui drops a text field's focus on Escape before the panels run, so the keymap saw "not typing" and also ran `edit.escape`: Escape in the node search (or graph quick-add) cleared the graph selection. Test `core::tests::escape_that_ends_text_editing_keeps_the_selection`. | `terrane-app-core/src/core.rs` (A0/A1) |
| slider value field | `SliderField` sized the track for a 64 px field, but "200.0 m" lays out ~75 px: the row overflowed every frame, the inspector grew to its 420 px maximum and spilled 11 px past the window's right edge. The field now measures its text. Test `slider_field::tests::a_long_value_with_a_unit_stays_inside_its_column`. | `terrane-ui-kit/src/widgets/slider_field.rs` (K2) |
| Ctrl+digit | The viewport's 0-9 presets read the frame's modifier state; a Ctrl+2 whose Ctrl press and release land in one frame (every script key step; a quick tap on a slow software frame) also animated the camera to a preset. Now judged by the key event's modifiers. Test `tests::a_quick_ctrl_digit_does_not_turn_the_camera`. | `terrane-panel-viewport/src/lib.rs` (A7) |
| failed Save As | `save_to` renamed the document before the write and kept the name when it failed (title "x" with the old path). The name now changes only after a successful save. Test `dispatch::tests::a_failed_save_as_keeps_the_name_and_path`. | `terrane-app-core/src/dispatch.rs` (A1) |
| script click on a new dialog | A new modal's first pass is egui's invisible sizing pass, whose buttons register as disabled; "wait until label, click" failed with "is disabled" in both tiers. Disabled targets now get the same retry frames as missing ones. Test `automation::runner::tests::a_click_waits_for_a_new_dialog_to_be_enabled`. | `terrane-app-core/src/automation/runner.rs` (A2) |
| missing glyph | `--offscreen` inherited egui_kittest's `MissingGlyphPolicy::Panic`: typing or opening text with a CJK character or emoji aborted the app. Now `Tofu` as in the window. Test `kittest_host::tests::text_without_a_glyph_draws_a_box_instead_of_panicking`. | `terrane-app/src/kittest_host.rs` (A0/A2) |
| Ctrl+A in a text field | Ctrl+A is a global chord, so in the Document name field it also selected every node; the inspector switched to its multi view and the typed text was lost. Ctrl+A is now left to text fields like copy/cut/paste. Test in `keymap::tests`. | `terrane-app-core/src/keymap.rs` (A1/I0) |

New UI script: `tests/ui/verify_app_e2e.jsonl` (the whole first-use flow; passes in tiers A and B
with `tests/ui/_harness/run.sh`). Every script under `tests/ui` passes in tier A.

## Not fixed (reported)

- A keyboard shortcut of a disabled action still runs it: Ctrl+. with no build shows "Cancel
  build: Not available yet." (menus grey it out; the keymap does not ask `is_enabled`).
- `wait idle` ignores the viewport's own `busy` probe (light maps, page uploads): a script that
  screenshots after `wait idle` can catch "light maps..." still computing (A2 known issue).
- "Cannot save: /path/x.assets: ..." names the assets folder for a failed save of `x.terrane`.
- No CJK font: CJK and emoji draw as boxes (window and offscreen).
- The compass "Top" button has the red north tick drawn over its label.
- Only the Blank template exists (the other 12 are D3, M4).

## Edits outside owned files

All listed in the table (owners in brackets); no contract change.

## Test command

```sh
tools/agent-env.sh verify-app headless -- cargo test -j 3 -p terrane-app-core -p terrane-ui-kit -p terrane-panel-viewport
tools/agent-env.sh verify-app app -- cargo test -j 3 -p terrane-app --features trial-nodes
TERRANE_PACKAGE=verify-app tests/ui/_harness/run.sh tests/ui/verify_app_e2e.jsonl   # tiers A + B
```
