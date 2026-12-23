# M3 gaps, round 1, batch 3: A11 HIG checklist rows 4 and 7

## Gaps closed

A11's handoff left two HIG checklist rows (docs/dev/hig-checklist.md) only partly checked:
row 4 "Context menus" for outputs and the viewport selection, and row 7 "New Window starts a
second process" (not re-run). Both are now covered by tests and checked in the real app.

### Row 4: output thumbnails (inspector, Node tab)

- `crates/panels/terrane-panel-inspector/src/node_tab.rs`: each output thumbnail has a context
  menu (`output_context_menu`): **View** (the same as a click or the eye button) and **Pin
  preview**, a check item that pins the preview to *that* output (the Graph menu's Pin preview,
  Ctrl+P, pins the node's first output) and unpins it when it is checked. Kit `context_menu`, so
  it opens on a right click, the Menu key and Shift+F10 on the focused thumbnail.
- Test: `cargo test -p terrane-panel-inspector --test inspector an_output_thumbnail` (mouse:
  View, Pin preview of the second output, check mark, unpin; keyboard: Shift+F10 focuses View,
  Enter views the output).

### Row 4: the viewport selection

- `crates/panels/terrane-panel-viewport/src/lib.rs`: while a node is selected the viewport's
  context menu adds a separator and the selection's commands `SELECTION_ITEMS` = Move, Rotate,
  Scale, Bypass, Pin preview, Delete (destructive). Labels come from the action table and keys
  from the default keymap, and every one is also in the menu bar (Terrain, Graph, Edit). A click
  queues the action by id.
- Keyboard: the viewport canvas has no Tab stop, so Shift+F10 / Menu could never open its menu.
  Now, when the viewport is the focused pane (F6, Next pane) and no widget has the keyboard, the
  chord focuses the canvas and opens the menu on its first item (`keyboard_menu_wanted`).
- `crates/terrane-ui-kit/src/widgets/context_menu.rs` (K1's file, smallest edit): the chord check
  is now the public `menu_chord_pressed(ui)`; `keyboard_requested` uses it (no behaviour change).
- Tests (`cargo test -p terrane-panel-viewport --lib`): `the_selection_items_name_real_actions_with_their_default_keys`,
  `a_right_click_offers_the_selection_commands_and_runs_them` (Bypass runs),
  `without_a_selection_the_menu_has_only_the_view_commands`,
  `shift_f10_opens_the_menu_from_the_keyboard_and_enter_runs_an_item` (F6 to the viewport,
  Shift+F10, arrows to Delete, Enter deletes the node).

### Row 4 in the real app

- New UI script `tests/ui/hig_context_menus.jsonl` (tiers A and B pass): viewport menu with the
  selection's commands, Bypass and undo; output menu Pin preview on Height (target port height),
  unpin, View on Debris (target port debris). Screenshots `viewport_selection_menu_<tier>` and
  `output_menu_<tier>` (looked at, tier B).

### Row 7: New Window as a second process

- `crates/terrane-app-core/src/dispatch.rs` (A1's file, small edit): `spawn_new_window` now calls
  `spawn_window(exe)`, which also starts a thread that waits for the child, so a closed second
  window no longer stays a zombie process until the first window exits. Test
  `dispatch::tests::new_window_starts_a_second_process_and_reports_a_failure` (a stand-in program
  writes its pid: a separate process ran; a missing program gives "A new window could not
  start: ...").
- Re-run in the real app (tier B, Xvfb): a script runs `file.new_window`; `pgrep` shows a second
  `terrane-app` without arguments; it opened its own window (root-window capture: the welcome
  sheet over an empty Untitled document) and was still running 15 s after the first process
  exited. Note for script authors: script waits run on a virtual clock, so a scripted parent
  exits at once and `xvfb-run` then closes the X server; the child dies with a winit X11
  "Connection" panic. That is the harness tearing down the display, not a New Window bug (two
  plain instances in one Xvfb both run); so the committed UI script does not spawn a window.

## Screenshots (looked at)

`/tmp/claude-0/s/877358074559/scratchpad/b3/m3-gaps-b3-viewport_selection_menu.png`,
`m3-gaps-b3-output_menu.png`, `m3-gaps-b3-output_pinned.png`,
`m3-gaps-b3-new_window_second_process.png` (same folder).

## Known issues (not fixed here)

- Escape that closes a context menu also reaches the app's Escape action, which clears the node
  selection (seen in the viewport). The kit's `context_menu` reads Escape without consuming it;
  the keymap runs too. Left as is: changing Escape routing is K1/K2's and would touch every menu.
- The viewport and output context menus are drawn very wide (up to the window's right edge):
  the kit menu items fill the popup's justified width. Pre-existing for the viewport menu.
- The Build tab's Output section lists Output nodes as check boxes; they are not selectable
  objects, so they got no context menu.

## Test commands

```
tools/agent-env.sh <you> headless -- cargo test -p terrane-panel-viewport --lib
tools/agent-env.sh <you> headless -- cargo test -p terrane-panel-inspector --test inspector
tools/agent-env.sh <you> headless -- cargo test -p terrane-app-core --lib -- dispatch::
tests/ui/_harness/run.sh tests/ui/hig_context_menus.jsonl
```
