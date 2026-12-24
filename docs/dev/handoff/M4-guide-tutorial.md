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

## 6. Review fixes ("M4 guide: review fixes")

Three reviewers ran the lessons in tier B. What changed:

- **"Change a value" steps passed with no change** (all three lessons). The facts carried only
  the current step's parameters; a step that moved on by itself handed its facts to the next
  step as the baseline, so the next step's parameter went from "missing" to a value and counted
  as a change. `FactsBuilder::build` now takes the lesson and carries the parameters of every
  step; the engine also takes a new baseline when the facts watch other parameters than the
  baseline (no missing value is ever a change). Tests: `engine::a_change_step_after_an_
  automatic_advance_waits_for_a_real_change`, `tutorial_facts::the_facts_of_any_step_carry_the_
  params_of_the_later_steps`; every lesson script now waits 150 frames on such a step and checks
  that it is not met.
- **Double-click on an Output card** (lesson 1 step 7). Cause: egui counts a click within 0.3 s
  of a double-click on another card as a triple click, so the second double-click never came as
  one. The graph views the card on a double or triple click, also near a port. Test
  `graph_panel::a_double_click_right_after_one_on_another_card_views_that_card` (fails without
  the fix). The lesson 1 script no longer calls `graph.view_node`.
- **Import browser footer**: the file type has its own row; "Show hidden files" sits left of the
  buttons. Test `file_browser::the_footer_controls_do_not_overlap_...`. Save focuses the name
  field with the name before the extension selected, and Enter in it saves.
- **Resume of "First terrain"**: the card knows the template of the open document
  (`Opener::current`: the template only while its document is still open) and uses it for the
  resume facts. The lesson 1 script closes the card at step 5 and resumes at step 5.
- **Save step**: new condition kind `document_saved` (the document is in a file with no unsaved
  changes); Save with a path logs `file.save`, so `action_ran file.save_to` was not reached.
- **Back** goes to the nearest earlier step whose `skip_if` does not hold; with none, Back does
  nothing (no save, no announcement).
- **Progress version**: a place saved by another `version` of a lesson starts it again; a done
  lesson stays done. Lesson 2 is version 2 (its size and save steps changed).
- **Repaint**: the card asks for frames only for the pulse, the automatic advance
  (`Engine::advance_in`) and a 0.5 s poll while a lesson waits; the probes are cloned only to
  start a lesson.
- **Keyboard**: Escape uses the focus of the last frame (egui drops the focus on Escape before
  widgets run). The card is a stop of the F6 cycle between the inspector and the sidebar (probe
  `card_stop`). Next, Skip and Back pressed from the keyboard keep the focus on the card's main
  button. The offer gives "Start tutorial" the focus when it appears (so Tab stays in it and
  does not reach the graph's quick add), takes Escape only with that focus, and is an AccessKit
  group with a polite live region. Test `tutorial_ui::the_offer_and_the_card_work_from_the_
  keyboard`. The lessons name the keyboard ways that exist (number keys, Alt+2, Alt+3) and say
  "Without a mouse, select Skip step." where there is none (zoom).
- **Import flow**: one import at a time (a request while the browser, a sheet or a read is open
  gets the toast "Finish the open import first."); an add waits until no action is queued before
  it, so its planned node ids stay free. Adding a file with a world sidecar keeps its metres.
  The probe reads a PNG's header only. `FactsCache` checks a known file's time and length every
  2 s and reads it again when they changed (errors included).
- **Lesson 2**: Pixel size in place of Width (Width alone stretched the terrain); the chip steps
  pass when their node exists (clicking ahead no longer gets stuck); the blur step says that
  Refine shows with the Import node selected; the colour step says to press F on the graph.
- **Lesson 3**: Add Camera View keeps the 3D view on the coloured terrain it showed; the last
  step is "Find your picture" ("Wait until the render is complete.").
- **Layout**: the card and the offer keep clear of the 3D view's tool bar and caption line
  (`BOTTOM_RESERVE`); the arrow is drawn only to targets in the 3D view; the Tutorials window
  wraps a lesson's summary left of its button.
- **Scripts**: every wait for the next step has a 60 s timeout (a loaded tier B ran at 6 frames
  per second, and the 1 s advance takes 60 script frames).
- **ASD-STE100**: one instruction per sentence, no "look around", no "Well done", quotes around
  text to type, no vague "Stop at a good angle".

Not done here (other agents' uncommitted work in the same files): the Generate heightmap
workflow's lesson 2 sentences "Select your height image and click Import." and "Select a kind
and click Generate, or click Use the sample image." have two instructions each; the ask sheet
can focus "New document" once its `Sheet::focus_default` is committed (its comment now says
that Enter on the first focus cancels). Lesson 2 does not show Undo of a chip, Thermal Erosion
or "Add to this document". The 1 s automatic advance that once stayed at "Done" was not
reproduced; the card now asks for a frame at the moment of the advance. The grey first view of
an imported starter (the colour layer arrives a little after the height) is the viewport's
order of work, not the tutorial's; the starter's Palette Map and colour Output are there.
