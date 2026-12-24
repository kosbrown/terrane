# M4 guide: guided tutorial with 3 lessons

Design: `docs/dev/m4/guide-and-import-design.md`, part C (with D and E). Parts A and B (Import
heightmap command, Refine chips) are in `M4-guide-import.md`.

## 1. Status

Done. Commit "M4 guide: guided tutorial with 3 lessons" on `claude/m4-build`. The new labels,
lesson titles and ids are *proposed* rows in `docs/names.md` (Tutorials, Tutorial card,
Tutorial lessons, Tutorial entry points, Add Camera View); the user approves them before merge.

## 2. What was built

- `terrane-app-core::tutorial` (new):
  - `condition`: `Condition` (JSON `kind`, unknown kinds and fields refused): `manual`,
    `document_opened`, `node_added`, `node_exists`, `node_selected`, `param_changed`,
    `world_changed`, `node_viewed`, `camera_moved` (10 degrees of orbit or 20 % of zoom),
    `layer_is`, `layer_toggled`, `display_mode_is`, `tab_is`, `action_ran`, `build_finished`,
    `ui_shown`, `all`, `any`, `sequence`. `Facts` is what the app shows now; a condition
    holds against the facts at the start of its step (`holds(now, Some(base))`), so a change
    made before the step does not count.
  - `lesson`: `Lesson`, `Step`, `LessonTarget` (the script target syntax `label`/`role`/
    `pane`, a `pane`, or a `node_type`), `StepButton`, `validate` (counts, ASD-STE100 limits:
    1 to 4 sentences of at most 20 words, titles of at most 6 words; node types, parameters,
    templates, layers, display modes, action ids; button arguments parse).
  - `engine`: `Engine` (Next, Back, Skip, Close, Facts), auto-advance one second after a
    condition is met unless a card control has the keyboard focus; the last step waits for
    Finish.
  - `progress`: `Progress` in the prefs key `tutorial` (step id per lesson, done, `offer_seen`;
    the old `coach_marks_done` counts as seen); `resume_index` goes back to the nearest
    checkpoint when its condition no longer holds.
  - `LESSON_FILES`, `load(&Known) -> Lessons`.
- `AppState::action_log` (`ActionLog`, last 64 dispatched actions with their outcome; filled
  in `AppState::end_frame`, and by the script runner for the actions of `action` steps), for
  `action_ran`.
- Actions: `help.tutorials` "Tutorials..." (Help menu, after Keyboard shortcuts), hidden
  `help.start_lesson` (`lesson`, `from_start`), `tutorial.next`, `tutorial.back`,
  `tutorial.skip`, `tutorial.close`; all forwarded to the panel id `tutorial`.
- Sidebar crate: `TutorialInbox` (panel id `tutorial`), `tutorial_facts` (`FactsBuilder`,
  `resolve`), `tutorial_card` (`Tutorial` host: card, spotlight, arrow, probe
  `/panels/tutorial`), `tutorials_window` (Help > Tutorials...), `coach` rewritten as the
  first-run offer "New to Terrane?" (Start tutorial, Not now; still probed as
  `/panels/welcome/coach`), the Welcome sheet's "Take the tutorial" card.
- Shell: the Render window's empty state has **Add Camera View** (`render_sheet::add_camera`):
  one undo step that adds a Camera View right of the graph, wired to the shown height and its
  colour, Camera From = 3D View.
- Lessons: `assets/tutorials/first-terrain.json` (11 steps, 7 min),
  `import-and-refine.json` (12 steps, 9 min), `color-and-render.json` (10 steps, 7 min).

## 3. Deviations from the design

- The lesson files are built into the binary (`include_str!`), so no packaging change was
  needed; they are still plain JSON files in `assets/tutorials/`.
- A `sequence` condition kind was added: "off, then on again" cannot be written with `all`
  (a toggle compares with the start of the step).
- Lesson 2 saves before it builds (the build writes next to the saved document).
- Lesson 3 step "Aim the camera" asks for an orbit: Add Camera View already sets Camera From
  to 3D View, so the design's "set Camera From" step had nothing to do.
- The card is not in the F6 pane cycle; Tab reaches its controls.
- The probe `/panels/welcome/coach` stays (0 while the offer shows) so the existing scripts
  keep working; their "Skip tips" clicks are now "Not now".

## 4. Tests

- `cargo test -p terrane-app-core --lib tutorial` (22 tests: conditions, lessons, engine,
  progress, every lesson file valid).
- `cargo test -p terrane-app --lib panels` (`every_tutorial_lesson_is_valid_in_the_app`: the
  real registry, the template names and the display mode labels).
- `cargo test -p terrane-panel-sidebar --lib` (card placement, arrow, pulse, facts, window,
  offer) and `--test tutorial_ui` (offer, card target and placement, 24 pt targets, Escape
  without focus, both themes, close and Resume) and `--test sidebar_ui`.
- `cargo test -p terrane-panel-shell --lib render_sheet` (Add Camera View).
- UI scripts `tests/ui/tutorial_lesson1.jsonl`, `tutorial_lesson2.jsonl`,
  `tutorial_lesson3.jsonl` (each lesson to its end through the real UI; lesson 3 closes and
  resumes at step 4). Run with `TERRANE_CLI=<target>/debug/terrane` for the builds. All three
  pass in tier A and tier B, as do `hig_context_menus`, `keyboard_only`, `_harness/fresh_prefs`
  and `templates_open`.
- `cargo clippy -p terrane-app-core -p terrane-panel-sidebar -p terrane-panel-shell --tests --
  -D warnings` is clean for this package (at the time, `generate.rs` of the Generate heightmap
  package had two `explicit_auto_deref` warnings of its own).

## 5. Known issues and notes for the next package

- In tier A a double-click on an Output node card did not view it (Landform worked); lesson 1's
  script views the Output with `graph.view_node` after the double-click. Worth a look in the
  graph panel.
- The hit registry is one frame behind: a script that clicks a card control right after the
  step changes must wait a few frames (the card grows with the step).
- `tests/ui/viewport_underside.jsonl` now clicks "Not now" in place of "Skip tips" (not rerun
  here: it needs the GPU viewport run of its own package).
