# M4 viewport layers, UI half: handoff

Design: `docs/dev/m4/viewport-layers-design.md` (sections 2, 3, 4, 5.1, 5.3, 5.4, 5.5). Engine
half: `docs/dev/handoff/M4-viewport-layers-engine.md`.

## 1. Status

Done. Commit "M4 viewport layers: colour drape and layer toggles". A template now opens as a
coloured 3D view with zero clicks: Lit, with the Shape, Color, Light and Points and curves layers
on, and the colour Output draped on the height Output. The layers switch on their own and
combine. The new labels are *proposed* rows in `docs/names.md`: the user must approve them before
the merge.

## 2. What was built

- **terrane-app-core**
  - `action::ViewLayer` (Shape, Color, Light, Water, Points, Mask, Contours) with `label`,
    `action_id`, `key`, `on_by_default`, `from_action_id`.
  - `Action::ToggleLayer(ViewLayer)`, ids `view.layer_shape` ... `view.layer_contours` (View
    menu, command palette, scripts). The dispatcher forwards them to the viewport.
  - Keymap: Alt+1 ... Alt+7, scope `Pane("viewport")` (over the viewport or when it is the
    focused pane). A chord with Ctrl or Alt in a pane scope now also acts while a widget has the
    keyboard (egui counts a focused button as "wants keyboard"; a chord never types).
  - Menus: the View menu has a layer group with check marks, read from the saved view
    (`menus::VIEWPORT_VIEW_KEY` = `viewport.view`).
- **terrane-panel-viewport**
  - `view_tab::ViewLayers` and `ViewOptions::{layers, color_from}` (serde defaults: old files
    load). `ViewOptions::clamped` maps the old modes: `albedo` -> Lit + Light off,
    `mask_overlay` -> Lit + Mask overlay on, `contour_overlay` -> Lit + Contour overlay on.
  - `DisplayMode::MENU` (9 modes); the enum keeps its 12 variants for files and `from_label`.
  - `ViewOptions::{layer, set_layer, layer_disabled_reason, layer_shown, shown_exaggeration,
    layers_text}` (design table 2.3).
  - `view_tab::layers_ui(ui, &mut ViewOptions, &LayersInfo) -> bool`: one function for the Layers
    pop-over and the View tab's new top section "Layers" (the Water switch moved into it).
    28 px rows, key caps, "Color from" chooser with 2 or more colours, captions.
  - `LayersInfo` (choices and captions from the last preview request), put into `AppCtx::ext`
    every frame for the inspector's View tab.
  - Header chip "Layers" after the display mode chip (AccessKit value and probe value: the
    layers that are on, "Shape, Color, Light, Points and curves").
  - `ViewportPanel::want_color`: `EngineBridge::set_color_wanted(Color layer shown)` and
    `set_color_from`; asks for a new preview when that changes what is shown.
  - `sync_document` resets to `ViewOptions::default()` when the new document has no saved view.
  - Probes: `view/layers/*`, `view/water`, `view/color_from` (in `view`), `pair` =
    `{shape, color, water, choices}`, `backend/color_res`, `backend/color_pages`.
  - `BackendStatus::{color_res, color_pages}`.
- **terrane-app (render bridge)**
  - `RenderBridge::set_drape(Option<&Data>)`: the colour to drape on the next height rung;
    `take_rung` sets it from `PreviewResult::color()`.
  - `prepare_scene_draped(shown, port, drape, caps, k)`; `drape_onto(color, region)` resamples
    a colour of another grid (`adapt_field(.., Upsample::Smooth, None)`); `Scene::draped`.
  - Color off hides a drape at once (no new rung needed); a flat output keeps its own colours.
  - Shape off: exaggeration 0 in the prepare job (`ViewOptions::shown_exaggeration`).
  - Light off: `even_light`, `mode_lighting(base, &ViewOptions)`, `light_maps_for` -> no maps.
  - Points and curves: `display.points` and the path lines; Mask overlay: `display.mask_always`
    and a viewed mask becomes an overlay; Contour overlay: `display.contours.always`.

## 3. How to use it

```rust
let mut v = ViewOptions::default();          // Lit, Shape + Color + Light + Points on
v.set_layer(ViewLayer::Light, false);        // even light, colour kept
app.queue(Action::ToggleLayer(ViewLayer::Contours));   // or Alt+7 over the viewport
```

Scripts: `{"click": {"label": "Layers", "role": "button"}}`, then
`{"click": {"label": "Color", "role": "toggle"}}`; or `{"action": "view.layer_color"}`.

## 4. Deviations from the design

- The menu group is a flat group in the View menu, not a "View > Layers" submenu (the menu model
  has no submenus). Its labels say the word "layer" so that they read clearly in a flat menu:
  "Shape layer", "Color layer", "Light layer", "Water layer", "Points and curves layer" (Mask
  overlay and Contour overlay as they are). Proposed in `docs/names.md`.
- Two more disabled hover texts for Flat 2D: "Shape: not in the Flat 2D display mode." and
  "Color: not with Map look." / "Light: not with Map look." (proposed).
- The pop-over has the section title "Layers" (same word as the chip).
- No golden for `viewport_layers.jsonl`: it asserts probes and saves screenshots. The
  screenshots are in `docs/dev/m4/viewport-layers/`.
- Perf (5.5) was measured by the engine half (`tests/viewport_layers_perf.rs`); not repeated.

## 5. Contract change requests

None. No node changes, so no `impl_version` raise.

## 6. Edits outside the owned files

- `crates/terrane-app-core/src/action.rs`, `dispatch.rs`, `keymap.rs`, `menus.rs` (A1):
  the layer actions, their keys, the menu group and its check marks; the pane-scope rule for
  chords (section 2).
- `crates/terrane-app/src/render_bridge.rs` (A7): the drape and the layer knobs.

## 7. Known issues

- **Golden change to approve:** `tests/ui/golden/new_template/{a,b}/viewport_top.png` (Dune Field
  from the top) now shows the sand colour and the Layers chip; `new_template.jsonl` fails at
  line 39 until it is blessed again. Not re-blessed: before and after images and the bless
  command are in `docs/dev/m4/viewport-layers/README.md`. The other viewport scripts
  (`viewport_presets_golden`, `viewport_terrain`, `viewport_navigate`,
  `viewport_topographic_golden`, `water_view`, `viewport_edit_cancel`) pass in tiers A and B.
- **Names to approve:** two proposed rows in `docs/names.md` ("Viewport layers",
  "Viewport layer actions").

- Cost of the colour: see the engine handoff (Palette Map is a Halo node; +42 % to +100 % at
  1024 px). A decision for the coordinator is still open there.
- Shape off keeps the camera framing of the 3D terrain (the flat terrain shows lower in the
  image).
- Default target change of the engine half (Planet / Material Tile opens on the sphere) is
  visible and needs the user's acceptance.

## 8. Test commands

```sh
tools/agent-env.sh M4VL headless -- cargo test -p terrane-app-core -p terrane-panel-viewport --lib -- --test-threads=2
tools/agent-env.sh M4VL app -- cargo test -p terrane-app --features trial-nodes --bin terrane-app render_bridge -- --test-threads=1
flock /tmp/terrane-bigeval.lock tests/ui/_harness/run.sh --tier both tests/ui/viewport_layers.jsonl
```

Expected: all pass.
