# Viewport layers: design (M4)

Status: design only, no product code. Written 2026-12-23 for the user request "when a template is
selected, the output must show a full 3D environment with the colour on" and "the layers must be
toggleable next to each other to see the coloured 3D view". It answers review question 14
(`docs/review/request.md`). The approved mockup (`docs/mockup/screens-1.png`, "Pinned: Palette
Map") already shows a colour node draped on the 3D terrain.

## 0. Today

- The viewport shows one target port per rung (`AppState::preview_target`: pinned, else viewed,
  else `default_target`). A height shows as 3D relief with the neutral albedo
  (`ViewSettings::albedo`). A colour, mask or scalar shows as a flat plate (`render_bridge::classify`
  -> `Shown::Flat`).
- All 12 templates have two Output nodes: one with `height` wired, one with `color` wired. The
  default target is the height Output, so a template opens without colour.
- HA1 water already uses the pattern we need: `PreviewRequest::also` asks for more outputs of
  the **same node** in the same evaluation. Colour comes from **another node** (Palette Map,
  Water Tint, Color Layers), so `also` is not enough.
- The renderer already has everything that the layers need: colour pages (`set_color_page`,
  `Rgba8UnormSrgb`), even light (`mode_lighting` for Albedo), `display.mask_always`,
  `display.contours.always`, `display.points`, the water pass. **terrane-view needs no change.**

## 1. Pairing: which colour goes with which height

### 1.1 Terms

- **Terrain port of a height `H`**: when `H` is the `height` port of a node tagged `output`
  and its `height` input is wired, the source port of that wire; else `H`. (An Output only
  passes its input through.)
- **Shape of a colour `C`**: walk upstream from `C`. At a node reached through output port `p`:
  a node tagged `output` continues through its input with the id `p`; a node with
  `spec.primary = (i, _)` continues through input `i`; any other node continues through its
  first wired input in spec order. Stop at the first wire whose source port kind is `Height`.
  The shape is that source port, mapped through "terrain port". No such wire: no shape.
- A colour `C` **belongs to** a height `H` when `shape(C) == terrain(H)` (node and port).

Check against the templates: Canyon, Dune Field, Mountain Range, Rock Outcrop, Cliff Face, the two
Layered templates (Palette Map `value` <- the terrain node), Glacial Valley (Color Layers `base` ->
Palette Map `value` <- Snow Cover), Island and Coast, River Valley, Imported Heightmap (Water Tint
`color` -> Palette Map `value` <- Water Bodies). All 12 pair their colour Output with their height
Output. Planet / Material Tile: the colour belongs to the sphere height only (see 1.4).

### 1.2 Rules

Pure functions in a new module `terrane_app_core::view_pair` (no evaluation, unit-tested):

```rust
pub struct ViewPair { pub shape: Option<PortRef>, pub color: Option<PortRef>,
                      pub water: Option<PortRef>, pub color_choices: Vec<PortRef> }
pub fn pair_for(g: &GraphDoc, reg: &Registry, target: &PortRef, color_from: Option<NodeId>) -> ViewPair;
```

1. **Target is a height.** `shape = target`. Colour candidates = every colour port that belongs to
   the target. Order: colour Outputs (`output`-tagged node, `color` input wired, port `color`)
   in topological order; only when there is none, the other colour nodes, nearest downstream of
   the terrain port first (graph distance, then node id). `color` = the candidate of node
   `color_from` when it is a candidate, else the first. `color_choices` = the candidates of the
   first group (the chooser lists them when there are 2 or more).
2. **Target is a colour.** `color = target`. `shape` = the height Output whose terrain port is
   `shape(target)`, else `shape(target)` itself, else the document's height default target
   (`default_target` restricted to `Height`), else none (flat plate, as today).
3. **Any other target** (mask, scalar, points, paths, masks): no pairing; today's behaviour.
4. **Water** (with the Water layer on): HA1 `water_outputs` of the target node, else of the
   terrain port's node. In the templates this is Water Bodies behind the height Output. It costs no
   node run: the terrain node is upstream of the target already.

### 1.3 Edge cases

| Case | Result |
|---|---|
| No colour in the document, or none belongs to the height | No colour. The Layers pop-over shows the caption "No color for this height". The Color toggle keeps its value. |
| Several colour Outputs belong to the height | Chooser "Color from" in the Layers pop-over. Default: first in topological order. The choice is view state (`ViewOptions::color_from`, a node id); a deleted or unpaired node falls back to Automatic. |
| Colour on another grid | The planner already resamples a node with a resolution override onto the request region, so a direct rung gives the colour on the height's grid. A tiled rung (above 4096) carries no colour; the bridge keeps the colour of the last direct rung, and the render bridge resamples it onto each GPU level with `resample_adapter::adapt_field(.., Upsample::Smooth, None)` (`box_down` when the factor is an integer going down). |
| Colour upstream of the viewed height (a colour that a height is made from) | Never paired: its shape is upstream of the height, so rule 1 cannot match it. |
| Intermediate height (for example Landform in Canyon) | The template colour is made from a later height, so it does not belong. No colour; the caption says so. This is correct: a colour from another shape would mislead. |
| Pinned node | `preview_target` already returns the pin; pairing runs on the pinned target. Viewing another node does not change the pair. |
| Colour chain fails | The height rung still arrives; the colour is absent for that rung; the node shows its error as today. A failed colour never fails the height. |
| Colour layer off, or the display mode does not use colour (Section 2.3) | No colour is asked for (no cost). Toggling it on asks again; the height is a cache hit. |
| Viewed colour, Shape off | The shape is still evaluated (it carries the tiles and the picker) and drawn flat: today's colour plate. |

### 1.4 Default target

`default_target` gets one more preference, after "tagged `output` with its shown input wired":
prefer a height Output that has a colour that belongs to it. This changes only Planet / Material
Tile: it opens on the sphere height (with colour) instead of the tile height (no colour). The
user must accept this change (it is visible). All other templates keep their target.

### 1.5 Evaluation: one plan, several roots

```
 UI thread                     coordinator thread                     UI thread
 ---------                     ------------------                     ---------
 AppState::preview_target
   |  view_pair::pair_for
   v
 EngineBridge::request_preview
   PreviewRequest {            for each rung <= 4096:
     target:  shape ---------> Engine::evaluate_with_companions(        PreviewResult {
     also:    [water_depth]       target, also, companions=[colour])      data: height,
     companions: [colour] }      one Plan, roots = target + colour  -->   also: water,
                                 shared steps run once, one cancel        companions: colour }
                               rung > 4096: tiled target only               |
                                 (tiles stream as today)                    v
                                                               RenderBridge: Scene{height, drape}
                                                               -> height pages + colour pages
```

- **terrane-core (additive).** `Plan` gets `roots: Vec<(StepId, String)>` (empty = today).
  `Engine::evaluate_with_companions(g, target, also, companions: &[PortRef], region, opts, cancel)
  -> (EvalOutcome, Vec<(String, Data)>, Vec<(PortRef, Result<Data, EvalError>)>)`. The planner
  calls `node_at` for each companion with the same region; `by_key` shares the common steps.
  `pull_pass` already takes several targets. `fuse` never fuses a root step away;
  `release_consumed_inputs` keeps root slots. `evaluate_with_also` becomes a call with no
  companions, so every existing caller gives the same bits. `PreviewRequest` gets
  `companions: Vec<PortRef>` and `PreviewEvent::Rung` gets `companions: Vec<(PortRef, Data)>`.
  This is the evaluator, not the node contract; no node changes, so no `impl_version` raise.
- **One evaluation, cache reuse.** Each node runs at most once per rung (risk 42 of the plan).
  A companion with a Halo node (Palette Map) asks for the shared height on a larger region. The
  planner then does not plan the height chain again: the companion reads the target's step,
  cropped or mirrored out to that region (`AdaptMode::MirrorExtend`, review fix). The target is planned as
  without companions (same bits); only the colour within its halo of the edge reads mirrored
  heights.
  A colour Output toggled on later finds the height chain in the cache, so only the colour chain
  runs.
- **Rungs and cap.** Companions come with every direct rung up to `DRAPE_MAX_PX = 4096` (the
  software-mode texture cap). The drag ladder (up to 512) carries them too.
- **Cancel.** Companions share the request's token; a new request cancels both. The bridge drops
  companions of an older generation with the rung.
- **Status.** `request_preview` marks the upstream of the shape and of the colour as Computing.
  The Computing chip and node states stay correct.
- **Cost (estimate, to measure in 5.5).** Palette Map is 94 ns/px declared (Q1b). At 1024 px that
  is about 0.1 s; at 4096 px about 1.6 s on one thread. Erosion chains of the templates take
  much longer. Memory: a 4096 colour field is 256 MiB in f32 (128 MiB in the f16 colour cache)
  plus 64 MiB of RGBA8 pages; it is charged to the budget like the viewport textures. If the
  perf check shows more than 15 % on the top rung, `DRAPE_MAX_PX` goes down to 2048.

## 2. Layers

### 2.1 State

`ViewOptions` (view_tab.rs) gets one field, `layers: ViewLayers`, and `color_from: Option<u64>`.
Both have serde defaults, so old documents load.

| Layer | Field | Default | Effect | Renderer knob (render bridge) |
|---|---|---|---|---|
| Shape | `layers.shape` | on | Off: the terrain is flat (exaggeration 0 in the prepare job) | none new |
| Color | `layers.color` | on | Drape the paired colour. Off or no colour: the neutral albedo | colour pages, `ColorSource::Output` |
| Light | `layers.light` | on | Sun, sky, AO and shadow maps. Off: even light, no light-map jobs | `mode_lighting` (Albedo branch), `light_maps_for` -> (false, false) |
| Water | `water` (existing field, kept for old files) | off | Water surface (HA1 + pairing rule 4) | `display.water` |
| Points and curves | `layers.points` | on | Points as discs, paths as draped lines | `display.points`, line drawing |
| Mask overlay | `layers.mask` | off | A viewed mask is drawn over the terrain on screen | `display.mask_always`, `overlay_of` |
| Contour overlay | `layers.contours` | off | Contour lines on the terrain | `display.contours.always` |

`AO` and `Shadows` stay as sub-options of Light (View tab, Sun section).

### 2.2 Relation to DisplayMode

`DisplayMode` stays the "how to shade" choice; the label "Display mode" stays. Three modes were
really layer combinations, so the menu drops them:

| Old mode (file value) | Loads as |
|---|---|
| `lit` | Lit, layers unchanged |
| `albedo` | Lit + Light off |
| `mask_overlay` | Lit + Mask overlay on |
| `contour_overlay` | Lit + Contour overlay on |

The enum keeps all 12 variants for serde and `from_label` (scripts that pick "Albedo" still
work through the same mapping). `ViewOptions::clamped` does the mapping once.
`DisplayMode::MENU` lists 9: Lit, Height ramp, Topographic, Slope, AO, Shadow, Normal,
LOD levels, Flat 2D. The context menu and the View tab use `MENU`.

### 2.3 Which layer applies in which mode

| Mode | Shape | Color | Light | Water, Points, Mask, Contours |
|---|---|---|---|---|
| Lit | yes | yes | yes | yes |
| Flat 2D | no (flat) | yes (no with Map look) | yes (no with Map look) | yes |
| Height ramp, Slope, Normal, Topographic | yes | no (the mode colours) | no (the mode shades) | yes |
| AO, Shadow, LOD levels | yes | no | no | yes |

A layer that does not apply is shown disabled with its value kept, and a disabled hover text,
for example "Color: only in the Lit and Flat 2D display modes." Lit with all layers on is the
old Lit plus the colour.

### 2.4 Control

A "Layers" chip in the viewport header, after the display mode chip (same `overlay::chips`
row, same `popover` helper as the View pop-over). The View tab gets a "Layers" section at the
top with the same widget (`view_tab::layers_ui`, one function for both); the Water checkbox
moves into it.

```
 [Viewing: Output] [Lit] [Layers] [Orthographic]   Computing...
                          |
                          v
                 +--------------------------------------+
                 | Layers                               |
                 | [x] Shape                     Alt+1  |
                 | [x] Color                     Alt+2  |
                 |     Color from  [ Output    v ]      |  only with 2+ choices
                 |     Color from Palette Map           |  caption (secondary text)
                 | [x] Light                     Alt+3  |
                 | [ ] Water                     Alt+4  |
                 | [x] Points and curves         Alt+5  |
                 | [ ] Mask overlay              Alt+6  |
                 | [ ] Contour overlay           Alt+7  |
                 +--------------------------------------+
```

- Rows are 28 px checkboxes (targets at least 24 x 24); the check mark and the label carry the
  state, never colour alone. AccessKit: the chip is a button "Layers" with the value of the
  layers that are on ("Shape, Color, Light"); each row is a checkbox with its label; disabled
  rows report disabled. Tokens only, so both themes work.
- **Shortcuts.** Alt+1 ... Alt+7 over the viewport or when it is the focused pane, the same scope
  as the camera digits (`keys_active`). Plain digits stay camera presets. Each layer is also an
  action (`view.layer_shape`, `view.layer_color`, `view.layer_light`, `view.layer_water`,
  `view.layer_points`, `view.layer_mask`, `view.layer_contours`) with a checked item in
  View > Layers and an entry in the command palette, so the keymap can rebind it.
- **Storage.** View state in the document (`viewport.view` in the project settings, as the
  camera and the display mode today): not a graph edit, no undo step, the document does not
  become dirty. Reason: the look belongs to the terrain (a water scene is checked with Water on, a
  colour study with Light off), and the camera already works this way. No new pref.
- **Probes** (`/panels/viewport/...`): `view/layers/{shape,color,light,points,mask,contours}`,
  `view/water`, `view/color_from`; `pair` = `{shape, color, water, choices}` (node ids and ports,
  `null` when absent); `backend/color_res` (resolution of the colour on screen, `null` without),
  `backend/color_pages`.

## 3. Default: a template opens coloured in 3D

- `ViewLayers::default()` = Shape, Color, Light, Points and curves on; Mask overlay,
  Contour overlay off. Water is on too since 1.2.7. Display mode Lit.
- `ViewportPanel::sync_document` today keeps the old document's view when the new document has
  no saved view. It must reset to `ViewOptions::default()` then. Templates have no saved view,
  so every template opens on Lit + Shape + Color + Light with zero clicks.
- With 1.2 and 1.4, all 12 templates show their colour Output draped on their height Output.

## 4. Names (all new labels are *proposed* rows in `docs/names.md`, added by the UI agent)

| Label | Where | New or reused |
|---|---|---|
| Layers | header chip, pop-over title, View tab section, View menu group | new (also the name of the Output `layers` input and the Layer List; different place, same plain word) |
| Shape | toggle | new |
| Color | toggle | new (same spelling as the Output port "Color" and the "Colors" tab) |
| Light | toggle | new |
| Water | toggle | reused (View tab) |
| Points and curves | toggle | new |
| Mask overlay, Contour overlay | toggles | reused (old display mode labels) |
| Color from | chooser | new |
| Automatic | chooser item | new |
| "Color from <node>", "No color for this height", "Shape from <node>" | captions | new |
| "Color: only in the Lit and Flat 2D display modes." and the same for Shape and Light | disabled hover texts | new |
| Alt+1 ... Alt+7 | shortcuts | new |

Lit, Height ramp, Topographic, Slope, AO, Shadow, Normal, LOD levels, Flat 2D and Display mode are
unchanged. Albedo stays a valid file value but leaves the menu.

## 5. Tests and proof

### 5.1 Unit tests
- `view_pair`: one test per rule and per row of 1.3, on small graphs and on all 12 templates
  (`assets/templates/*.terrane`): each pairs its colour Output with its height Output; Planet
  pairs the sphere only; Landform in Canyon has no colour; colour upstream is never paired;
  `color_from` picks and falls back.
- terrane-core: a plan with a companion runs every shared step once; `fuse` keeps a root; a
  failing companion leaves the target `Ok`; the target bits are equal with and without companions
  (CPU reference, 1 and 4 threads); cancel stops both.
- `view_tab`: serde of old JSON (`{"mode":"albedo"}` -> Lit + Light off, and the other two
  mappings); `MENU` has 9 modes; defaults; `clamped` keeps layers.
- render bridge: `color_source` and `light_maps_for` per layer and mode (table 2.3); drape
  resample onto a finer level; Shape off gives a flat scene.

### 5.2 Engine bridge test
`color_comes_with_the_height_from_one_evaluation_per_rung` (beside the HA1 water test): a graph
Source -> Colorize -> Output(color) and Source -> Output(height), counting node evaluations.
With Color on: every rung carries the colour, Source and Colorize run once per rung. Viewing
Colorize gives the Source height as the shape. Color off: no companion, `set_color_wanted`
returns true once and then false. Cancel: no companion of an old generation arrives.

### 5.3 Kittests (viewport panel)
Each toggle by click and by Alt+digit flips its field and its probe; plain digits still move
the camera; disabled rows in Height ramp do not change; the Layers chip opens the pop-over;
`HitRegistry::undersized_targets()` is empty; the chooser shows only with 2+ choices; a new
document resets the view; light and dark themes draw.

### 5.4 UI script `tests/ui/viewport_layers.jsonl` (tiers A and B)
For Canyon, Island and Coast, and Glacial Valley (Palette Map, Water Tint, Color Layers): open
from the Templates tab; wait idle; assert mode Lit, `layers/{shape,color,light}` true,
`pair/color` = the colour Output, `backend/color_res` >= 256; screenshot. Then (Canyon only)
toggle each layer in the pop-over, assert its probe and screenshot it; view Palette Map and
assert a 3D shape (`height_range` not flat, `pair/shape` = the height Output's terrain port).
Planet / Material Tile: open and assert colour on.

### 5.5 Goldens and perf
- Goldens: the coloured default changes the existing viewport goldens that show a template or a
  fixture with a colour Output (at least `new_template` "preview from the top"; check
  `water_view`, `viewport_terrain`, `viewport_topographic_golden`, `viewport_presets_golden`).
  Before any bless: render before and after, put the pairs side by side in
  `docs/dev/m4/viewport-layers/`, look at each, and re-bless only the expected changes. New
  goldens for `viewport_layers` are written once, looked at, then kept. The Mesa version goes in
  the manifest as usual.
- Perf (under `flock /tmp/terrane-bigeval.lock`, `--test-threads=2`): an ignored test in
  app-core runs the preview of the 3 templates at caps 1024 and 4096, Color on and off, 3 runs
  each, and writes the median top-rung time and the peak budget use to
  `docs/perf/m4/viewport-layers.md`. Pass: at most 15 % slower with Color on; else lower
  `DRAPE_MAX_PX` (1.5).

## 6. Work split

1. **Engine agent:** terrane-core companions (1.5), `view_pair` (1.2, 1.4), engine bridge
   (`set_color_wanted`, `PreviewResult::companions`, keep the colour of the last direct rung),
   tests 5.1 (core, pair) and 5.2. `view_pair.rs` needs one module line in app-core `lib.rs`
   (an I0 request, agents.md section 1).
2. **UI agent** (after 1 lands): `ViewLayers` and the mode mapping, the Layers chip, pop-over and
   View tab section, actions, menu and keys, `sync_document` reset, probes, render bridge
   knobs and drape, names rows, tests 5.1 (view_tab, render bridge), 5.3, 5.4, goldens and perf
   (5.5).
