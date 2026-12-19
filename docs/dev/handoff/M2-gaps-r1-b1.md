# Handoff M2 gaps, round 1, batch 1 (V2, N07, N01)

Three definition-of-done gaps closed, one commit each:
"M2 gaps: keyboard_only script searches the trial nodes by full name",
"M2 gaps: rock presets in the Nodes tab", "M2 gaps: V2 renderer features in the app".

## 1. V2: the app uses the renderer features

Before, the renderer had the V2 features and goldens, but nothing in the app called them, the
three V2 display modes were "not available", and Water, Grid and Reference overlay in the View
tab were disabled.

**View tab** (`terrane-panel-viewport/src/view_tab.rs`, A7's file):
- `DisplayMode::available()` is true for every mode, so Mask overlay, Contour overlay and Flat 2D
  are in the View tab, the viewport's context menu and `set_mode`.
- Water, Grid and Reference overlay are enabled checkboxes with short hover texts.
- New `ViewOptions::tiling` ("Tiling preview", enabled only in Flat 2D; serde default false).

**Render bridge** (`terrane-app/src/render_bridge.rs`, A7's file):
- `view_settings` sets `ViewSettings.display`: `render_mode()` maps Mask overlay, Contour
  overlay and Flat 2D to the renderer's modes (the other modes stay as A7 drew them, so A7's
  goldens are unchanged); `display.water`, `display.reference`, and the tiling preview
  (`repeat` and `borders`, Flat 2D only).
- **Overlays from viewed outputs** (`Overlay`, `overlay_of(port, data, view)`,
  `RenderBridge::show_output`). When a height terrain is on screen, a viewed output that is not
  a terrain is drawn on it instead of replacing it:
  - points (`Data::Points`): discs, `PreparedPoints` built in a job (`set_prepared_points`);
  - paths (`Data::Paths`): flattened and draped lines (`path_lines`, `draw_lines`);
  - a water depth (port `water_depth`, or the `water_depth` map of a mask set) with View > Water
    on: `WaterMap` with the exaggeration applied, built in a job (`set_water_map`);
  - a mask (mask field, or the first mask of a mask set) in the Mask overlay mode
    (`set_overlay_mask_image`).
  Points and paths go when another output is shown. Water and the mask stay while the document
  revision is the same (view River Channel's `water_depth`, then its `height`: the water stays;
  an edit removes it). Water off removes it at once. Each overlay kind has a job serial, so a
  late job result of an older output is dropped. Without a height terrain on screen the old
  behaviour holds (flat coloured plane, or the message for points and paths). Tiles of an
  overlay output above 4096 are skipped; the whole rung arrives later.
- **Grid**: `grid_lines` drapes lines at a 1-2-5 step (`grid_step`, about 8 lines) over the
  terrain bounds; rebuilt when the bounds or the switch change. Grid and path lines share
  `draw_lines`.
- **Reference overlay**: the bridge reads A8's `viewport.reference` setting each frame, loads the
  image in a job (`load_reference`, at most 2048 px, files above A8's 256 MiB limit refused),
  and gives it to `set_reference` with A8's rectangle and opacity. A failing file is not tried
  again until its path changes.
- **Flat 2D picking**: `pick` maps the pixel with `FlatView::from_camera` and casts a ray
  straight down (`flat_ground` wraps into the terrain with the tiling preview, else `None`
  outside it).

**Viewport panel** (A8's and A7's files, small edits):
- `ViewportBackend::draws_reference()` (default `false`; the bridge returns true once the
  renderer has the image). `ReferenceOverlay::frame` then paints only the placement frame
  (`place`, split out of `frame` unchanged), so the image is not drawn twice. While the image
  loads, or for backends without it, A8's egui drape is used as before.

Tests: `view_tab::tests::{water_grid_and_reference_can_be_switched_on,
the_tiling_preview_works_only_in_flat_2d, modes_have_labels_and_availability}`,
`lib::tests::modes_labels_and_badges`; in terrane-app `render_bridge::tests::{
v2_options_map_onto_the_renderer, overlays_are_recognised, grid_paths_and_flat_ground,
a_reference_file_is_read_and_capped, gpu_v2_features_reach_the_viewport}`. The GPU test (lavapipe)
shows a terrain, then points (500 discs drawn, bounds unchanged, no message), paths (points gone,
line segments drawn), water (water nodes drawn, the image changes), the heights of the same
revision (water stays) and of a new revision (water gone, image back to the dry terrain), a mask
in Mask overlay (terrain stays, image changes), the grid on and off, Flat 2D picking (pivot under
the centre, nothing beside the terrain, a copy with the tiling preview, which changes the image),
and the reference image (drawn by the renderer, image changes; removed again).
`gpu_display_modes_change_the_image` skips Mask overlay (it looks like Lit without a mask).

## 2. N07: the rock presets reach the app

- `terrane-panel-sidebar/src/library.rs`: `NodePreset { id, label, help, category, nodes,
  build }`, `NodePresets` (in the extensions), `preset_score` / `search_presets`, and
  `plan_preset` (one undo step: the chain's `GraphPatch` placed right of the selection like
  `plan_insert`, its first node wired from the selected node with `auto_link`; refuses a preset
  with an uninstalled node type, a repeated id or no node). `insert_pos` is factored out of
  `plan_insert` (same behaviour).
- `nodes_tab.rs`: a "Presets" group at the end of the list, presets in the search results after
  the nodes, Enter or a double-click inserts (`insert_preset`, selects the chain's last node), a
  help card ("Preset", help text, "Adds: Rock Layers, Rock Joints"). The probe's `current` is
  `preset:<id>` for a preset.
- `terrane-app/src/panels.rs`: `node_presets()` turns `terrane_pack_rock::presets::PRESETS` into
  `NodePresets` (category `rock`; `RockPreset::patch_for`); `install_tabs` (both hosts) puts them
  into the extensions. terrane-app now depends on terrane-pack-rock (surgical Cargo.toml edit).
- Tests: `library::tests::presets_are_searched_and_planned`,
  `nodes_tab::tests::insert_preset_queues_one_step_and_selects_the_last_node`,
  `tests/sidebar_ui.rs::a_node_preset_is_found_and_inserted_from_the_keyboard` (types the name,
  Enter, two nodes in one undo step, wired from the selected node), and in terrane-app
  `panels::tests::the_rock_presets_reach_the_nodes_tab_and_insert` (the three approved labels,
  each inserts its Rock Layers -> Rock Joints chain with the full registry).

## 3. N01: keyboard_only.jsonl passes again

The A6 script typed "blur" and "place"; with pack basic the search ranks `basic.blur` first. The
script now types "trial blur" and "trial place" (the nodes it means). The search order is
unchanged (it ranks by label, which is right). `tests/ui/_harness/run.sh --tier both` passes
keyboard_only, transform_gizmo and viewport_navigate; `sidebar_ui` (tier A in the crate) passes.

## Deviations, not done

- **Mesh proxy** (`set_mesh_proxy`) is not wired: no M2 node or tool produces a mesh to show.
- **Gizmo lines**: A8's gizmo, curves, brush and region frame stay on the egui painter (A8's
  documented deviation); only the reference image moved into the renderer.
- A8's tools project with the 3D camera, so in Flat 2D their overlays do not line up with the
  map unless the camera looks straight down from the north (picking itself is right).
- A mask is draped only in the Mask overlay mode; in other modes a viewed mask is still the flat
  coloured plane. Switching to Mask overlay while the flat plane is on screen keeps the plane
  (there is no terrain under it); view a height first.
- A water depth shown as heights (Water off) is not a terrain for overlays; switching Water on
  then shows nothing until a height output is viewed again.

## Shared files and another agent's edits

`render_bridge.rs` and `Cargo.lock` had uncommitted edits of batch 2 (N16 default display:
`show_rung_of`, `prepare_scene_for`, `output_colors_for`). My commits contain only my changes:
the staged `render_bridge.rs` is HEAD plus my hunks (with a `show_rung_of(generation, res, port,
data)` of the same signature as batch 2's, so their remaining diff is only their display code);
the staged `Cargo.lock` only my `terrane-pack-rock` line. `show_rung` got
`#[cfg_attr(not(test), allow(dead_code))]` (the app shows rungs through `show_output` now).
Batch 2's `prepare_scene` is unused outside tests in their working copy (a clippy error for
`-p terrane-app` until they commit); not mine to change.

## Contract change requests

None (`ViewportBackend::draws_reference` is an additive default method of the panel's trait).

## Measured

On this machine (lavapipe): `gpu_v2_features_reach_the_viewport` 0.6 s; the 61 terrane-app unit
tests 16 s with 2 threads; UI scripts as before.

## Test commands

```sh
source tools/agent-env.sh M2-gaps headless
tcargo test -p terrane-panel-viewport -p terrane-panel-sidebar
tcargo clippy -p terrane-panel-viewport -p terrane-panel-sidebar --all-targets -- -D warnings
source tools/agent-env.sh M2-gaps app
tcargo test -p terrane-app --bin terrane-app -- --test-threads=2
tests/ui/_harness/run.sh --tier both tests/ui/keyboard_only.jsonl tests/ui/transform_gizmo.jsonl tests/ui/viewport_navigate.jsonl
```
