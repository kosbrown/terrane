# Map styles: design

Owner's request (2026-12-24): "i want to reach a final look of exported color image like attached
image. also add a quick template button for old map style coloring, an inverse black and
white/greyscale coloring (dark for land, light for water) like second attached image".

The numbers of the two reference pictures are in
[`reference-analysis.md`](reference-analysis.md). The pictures themselves are the owner's and
never enter the repository. This page says which nodes make each look, what is new, how the
final colour image is exported, how the one-click style buttons work, how the work is split into
lanes, and how the Match phase measures "looks like the reference".

## 0. What exists today (read from the code)

| Need | Today |
|---|---|
| Land colour from height, slope, flow | `color.palette_map`, Natural mode: eight swatch roles (rock, scree, soil, low and dense plants, sediment, sand, snow) weighted by altitude and Horn slope, mixed in Oklab; palette from the library (`assets/palettes/curated.json`, which already has Bathymetric deep, Shelf and land, Sepia survey, Contour paper, Olive hills). Halo 1 px. |
| Water colour by depth and type | `color.water_tint`: Beer-Lambert per channel over the base colour, presets per type (Clear, Alpine, Tropical, Deep ocean, Murky, Glacial milk, Peat brown), Shore Band and Foam. Pointwise. |
| Water masks and distances | `water.water_bodies`: `water_depth`, `water`, `lakes`, `sea`, `streams`, `water_type` (0 dry, 1 stream, 2 lake, 3 sea), `flow`, `shore_distance` (metres, negative in water, clamped to Shore band, at most 63 px). |
| Layering | `color.color_layers`: base + up to 16 layers with masks, 10 blend modes, opacity. |
| Flat or noise colours | `basic.noise` -> `color.palette_map` (Gradient mode, inline Colors); a flat colour is a Gradient with two equal stops. |
| Masks | `basic.mask_morphology` (Grow, Shrink, Open, Close, exact EDT, radius in metres), `basic.field_math`, `basic.mask_blend`, `basic.invert`, `basic.blur`. |
| Light | `render.light_bake`: sun + sky + bounce, radiance, 1.3 to 27 us/px; `datamaps.occlusion` (sky visibility), `datamaps.sun_shadow`. No cheap hillshade node: the hillshade of `carto.map_sheet` and of the viewport's topographic mode is internal. |
| Finished map | `carto.map_sheet`: five styles with hillshade, contours, labels, furniture; detail node. |
| Export of a colour image | An Output node with Port = Color writes the wired colour field: linear RGB clamped, sRGB-encoded, PNG/WebP/TIFF/EXR, at the build resolution (`terrane build`, app Build tab), tiled above the tile size. `terrane eval project --node <Output> --res N --out map.png` writes one PNG up to 16,384 px. **The export contains exactly what is wired**: shading or a light bake is in the image only when the colour chain has it. |
| File > Export... | `file.export` ("Export the viewed output.") routes to the panel id `files`, and no panel has that id: the menu item does nothing today. Lane UI gives it a real target (part D). |
| One-click patterns | `refine::plan` (chips that insert ready-wired nodes as one undo step), `generate::starter` / `replace_plan` (a recorded chain in a document setting, frames, one undo step), presets (`presets::plan_apply`). |

## A. The "Natural" look

Target (analysis section 1): dark depth-graded sea with a weak shelf band, bright saturated lakes,
quiet blue-green rivers of 1 - 2 px, olive and green land with tan dry lowland and pink-brown rock
only on steep high ground, a strong relief shade from the north-east (azimuth about 50 degrees)
with near-black shadow faces and darker valley floors, a fine tree-speckle grain on the land, no
coast outline.

### A.1 Node chain

`H` is the end of the height chain (the node that feeds the height Output). The style never
changes the height chain; it only reads `H`.

```
H ──► Water Bodies (WB, a branch; reused when the height chain already ends in one)
H ──► Palette Map  [Natural, palette "Natural Map Land", Range World heights,
                    Flow = WB.flow (or Hydraulic Erosion.flow when the chain has one)]   = LAND
LAND ─► Water Tint [Color = LAND, Water Depth = WB.water_depth, Water Type = WB.water_type,
                    Sea "Night Sea", Lakes "Bright Lake", Rivers "Clear", Clarity tuned]  = WET
H ──► Occlusion    [Preview radius about 2 % of the world width]                         = AO
H, WET, AO ─► Relief Shade (new) [Light From 50, Elevation 30, Strength 0.9,
                    Ambient 0.12, Occlusion 0.6, mask = land (Invert WB.sea)]             = LIT
Noise (fBm, period about 0.15 % of the world width, 3 octaves) ─► Palette Map
                    [Gradient, grey 0.42 .. 0.58]                                         = GRAIN
LIT, GRAIN ─► Color Layers [base LIT; layer GRAIN, Soft Light, opacity 0.35,
                    mask = land]                                                          = FINAL
FINAL ─► Output (Port Color, name "color")
```

Why each step:

- **Water Bodies on a branch**: the sea, lakes, streams, depth and flow are needed for colour
  only; the height Output keeps the user's height (the branch's own `height` output is not
  wired anywhere). When the chain already ends in Water Bodies (the Island kind of Generate
  heightmap), the planner reuses that node and adds no second one.
- **Palette Map, Natural**: already weights rock by slope and plants by altitude; the new
  palette gives it the reference colours (part A.2). The sea floor under the sea is painted too
  (sand and sediment roles), and Water Tint lets it show through only where the sea is shallow:
  this *is* the shelf band, from the real depth, not from a fake ring.
- **Water Tint** makes the depth-graded sea (light absorbed on the way down and up) and the
  bright lakes in one pointwise pass. Two new presets (A.2) give the reference's dark sea and
  bright lake. Rivers: the `streams` are type 1 with a small depth; the Clear preset gives the
  quiet blue-green line.
- **Relief Shade** (new node, A.3): the strong, cheap, north-east relief shade multiplied into the
  colour, with the Occlusion mask darkening valley floors. The node's framework mask keeps it
  off the sea (the reference sea has no relief shading; its clouds come from the depth).
- **Grain**: fine fBm in Soft Light gives the speckle of trees and bushes (target: lowland
  high-pass std close to the reference, part G). The period is in metres, so it keeps its size
  relative to the world at every export resolution.

A slower "physically lit" variant swaps Relief Shade + Occlusion for `render.light_bake`
(Bounces Off, sun azimuth 50, elevation 30, Brightness about 1.6) and keeps the rest. It adds
cast shadows and sky light but costs 1.3 to 6.6 us/px; it is an option of the style planner
(`lit: Shade | Bake`), default Shade.

Rivers in the reference are a little more visible than Water Tint's thin streams on a coarse
build may be. If the Match phase finds them too faint, the planner adds one Color Layers layer:
a flat blue-green (82,119,120) masked by `WB.streams` at opacity 0.7 (no new node).

Match round 3 result: the recipe draws the streams and, before the sea floor (so the sea hides
their ends), the larger rivers from `WB.flow` (Band Select from flow 0.2, as in Old map with a
higher limit). Lakes get one blue, sRGB (18,98,150), and a thin bright shore band
(37 - 42,140 - 146,224 - 232) from Value Lines inside `WB.lakes`, as the reference lakes are
darker away from the shore. Trees are separate small bumps in clumps: cellular dots capped at
a largest size (Field Math Max with the cells lowered by that size), a dark edge and a lighter
crown, the woods noise at a period of 1.5 % of the width.

### A.2 New data (additive, no existing result changes)

| Item | Where | Values (sRGB, from the analysis) |
|---|---|---|
| Palette **Natural Map Land** (`cur.natural-map-land`) | `assets/palettes/curated.json` (appended) | soil (136,130,76) lowland olive; low vegetation (119,122,49) grass green; dense vegetation (57,60,24) valley and forest green; sediment (113,105,85); sand (178,164,118) dry tan; scree (128,105,89); rock (157,137,118) pink-brown; snow (240,240,236) |
| Water Tint preset **Night Sea** (`night_sea`) | `water_tint.rs` `PRESETS` (appended option) | deep colour about sRGB (0,14,42), absorption so that 20 % of the deepest sea depth already reads as (1,28,62) |
| Water Tint preset **Bright Lake** (`bright_lake`) | same | deep colour about sRGB (37,140,224), high absorption (a lake reaches its colour within a few metres) |

The presets are new option values: existing documents keep their option ids, so their results
stay bit-equal and `impl_version` of Water Tint does not change. Lane NATURAL checks the tests
that count curated palettes or option lists and extends them.

### A.3 New node: Relief Shade (`render.relief_shade`)

A generic, cheap relief shade for any colour, reusable by every style (Natural strong, Old map
soft) and by users. Pack render (it already owns lighting; no new pack dependency).

| Port | Kind | Meaning |
|---|---|---|
| in `height` | Height | the terrain |
| in `color` (optional) | Color | the colour to shade; default a mid grey 0.5 (then the output is a grey hillshade) |
| in `occlusion` (optional) | Mask | sky visibility (for example `datamaps.occlusion`); darkens hollows |
| out `color` | Color | the shaded colour (primary; bypass passes `color` through) |
| out `shade` | Mask | the shade factor, 0 black .. 1 flat ground, values above 1 clamped to 1 in the mask |

| Setting | Id | Default | Meaning |
|---|---|---|---|
| Light From | `light_azimuth` | 315 | compass direction of the light |
| Elevation | `light_elevation` | 45 | height of the light above the horizon, 5 .. 90 degrees |
| Lights | `lights` | One | One, or Three (two softer lights 60 degrees to each side, as Map Sheet) |
| Exaggeration | `exaggeration` | 1 | multiplies the slopes for the shading only |
| Strength | `strength` | 0.7 | 0 keeps the colour, 1 the full shade |
| Ambient | `ambient` | 0.2 | the light that shadow faces still get |
| Highlight | `highlight` | 0.3 | how much lit faces are lightened above the flat colour (0 none) |
| Occlusion | `occlusion_strength` | 0.5 | how much the Occlusion input darkens |
| Shadow Color | `shadow_color` | black | colour multiplied in the shadows (a warm brown for an old map) |

Maths (per pixel, Horn gradient of `height` in metres, 1 px halo): `n` the unit normal with the
slope times Exaggeration; `l` the light vector; `k = max(0, n . l) / l_z` (1 on flat ground);
`s = ambient + (1 - ambient) * min(k, 1) + highlight * max(k - 1, 0)`; with Three lights the
weighted mean of `k` (1/4, 1/2, 1/4); `s *= mix(1, occlusion, occlusion_strength)`;
`out = color * mix(1, s, strength)` per channel, then shadows tinted:
`out = mix(out, out * shadow_color, (1 - min(s, 1)) * strength)` (with black this equals the
plain product). Only `fmath` functions; no randomness; Halo 1 px and maskable (`fx.mask`), so
it is bit-exact across tiles and thread counts. Expected cost about 20 ns/px.

Conformance: `check_pack` with the plan 2.3 rules (tiles, threads, resolution coherence: the
shade of a smooth surface is resolution-coherent because the gradient is in metres), unit tests
for flat ground (out = color exactly), a plane facing the light (s = 1 + highlight term), a plane
facing away (s = ambient), azimuth rotation symmetry, mask and bypass. New type id and label go
to `docs/names.md` as proposed; the contract is not touched (no new contract feature).

### A.4 Export of the final colour image

- The style planner wires FINAL into an Output node with Port = Color named `color` (it reuses
  the document's colour Output when there is one, else adds it), Format PNG, Depth u8, Layout
  Single. That is the "final colour image" of `terrane build` and of the app's Build tab, top
  down, one pixel per world pixel at the build resolution.
- **Resolution**: the analysis sizes (5 px stroke, 16 - 64 px shelf, 1 - 2 px rivers) are for
  2000 px. All widths in the styles are relative to the world (metres, or px of a 1024 px map
  like Map Sheet), so 2048, 4096 and 8192 px builds give the same look with more detail. The
  default export size is 2048 px; the sheet offers 1024, 2048, 4096, 8192 and the build
  resolution.
- **Export Color Image** (app action, part D): evaluates the colour Output's input on the whole
  world at the chosen size at Final quality on a worker thread (the pattern of
  `generate::evaluate_height` / `save_heightmap`) and writes one PNG atomically (8-bit sRGB, or
  16-bit). Command line equivalent, already available:
  `terrane eval project.terrane --node "<colour Output label>" --res 4096 --out map.png`.
  *Note of 2026-12-30:* the app now adds relief and waves to this image at first (**Show relief**,
  **Show waves**). The command line does not, so the two are equal only with both switches off or
  not available.
- The export includes the shade, occlusion and grain because they are in the chain. Light Bake
  is included only in the Bake variant.
- Lane NATURAL adds an end-to-end test: a small Island document with the Natural style, built at
  256 px through `terrane build` and through `terrane eval`, gives the same PNG bytes.

## B. The "Old Map" look (original design)

An original old-map look; no product's look is copied. Parchment ground, sepia and ink tones,
an ink coastline, light water with optional ripple lines along the coast, rivers in ink.

```
H ──► Water Bodies (WB, shared with the other styles)
Noise (fBm, period 12 % of the width, 4 octaves) ─► Palette Map [Gradient: parchment
      (236,224,196) .. (214,196,158)]                                                    = PAPER
Noise (fBm, period 0.2 % of the width) ─► Palette Map [Gradient grey 0.45 .. 0.55]       = FIBRE
H ──► Palette Map [Gradient by height, Range World heights: (214,192,146) at sea level,
      (190,160,112), (150,118,80), (112,84,58) at the top; Reverse off]                  = SEPIA
SEPIA ─► Relief Shade [Light From 315, Elevation 45, Lights Three, Strength 0.55,
      Ambient 0.35, Highlight 0.1, Shadow Color (92,64,40), mask = land]                 = LAND
WB.sea ∪ WB.lakes (Mask Blend, Max) = WATER
Value Lines (new) [Source Mask edge, mask WATER, Side Outside, First 1.2, Interval 1.6,
      Count 4, Width 0.6 (px of a 1024 map), Fade 0.6]                                   = RIPPLES
Value Lines [Source Mask edge, mask WATER, Side Both, Count 1, Width 1.4]                = COAST
Value Lines [Source Value, value H, Interval auto (world height / 12), Width 0.4,
      mask = land]                                                                       = CONTOURS (optional, off)
Color Layers [base PAPER;
      layer LAND,  Normal, mask = land;
      layer flat water tint (222,220,204), Multiply 0.5, mask WATER;
      layer flat ink (58,40,26), Normal 0.45, mask RIPPLES;
      layer flat ink, Normal 0.25, mask CONTOURS;
      layer flat ink, Normal 0.85, mask WB.streams;
      layer flat ink, Normal 1.0, mask COAST;
      layer FIBRE, Multiply 0.12]                                                         = FINAL
```

Notes: the paper is a little darker under the land than over the sea because LAND is darker than
PAPER; the water keeps the paper's blotches (a Multiply tint), so the sheet reads as one piece of
paper. Line widths are in px of a 1024 map, so 1.4 is about 2.7 px at 2000 px.

### B.1 New node: Value Lines (`carto.value_lines`)

A generic line mask: iso-lines of any value (contours on height, isotherms, depth lines) or lines
at fixed distances from the edge of a mask (coastlines, outlines, ripple lines). Pack carto
(it reuses the raster contour method of `contour.rs`).

| Port | Kind | Meaning |
|---|---|---|
| in `value` (optional) | Scalar (Height accepted) | the value whose iso-lines are drawn (Source Value) |
| in `mask` (optional) | Mask | the shape whose edge the lines follow (Source Mask edge); with Source Value it limits the lines to where the mask is white |
| out `lines` | Mask | 1 on a line, soft edge of one pixel |

| Setting | Id | Default | Meaning |
|---|---|---|---|
| Source | `source` | Value | Value (iso-lines) or Mask edge (distances from the edge at 0.5) |
| Side | `side` | Both | Mask edge: Both, Outside, Inside |
| Interval | `interval` | 50 | Value: in the value's unit; Mask edge: in px of a 1024 map |
| First | `first` | 0 | the first line (Value: offset; Mask edge: distance of the first line, 0 is the edge) |
| Count | `count` | 0 | how many lines (0 means no limit; Mask edge needs a limit, at most 16) |
| Width | `width` | 1 | line width, px of a 1024 map (never under 0.6 px) |
| Fade | `fade` | 0 | each further line is this much fainter (0 none, 1 the last line vanishes) |

Method: Source Value as Map Sheet's raster contours (the distance to the nearest line is the
value difference divided by the slope, in px). Source Mask edge: exact Euclidean distance to the
edge with `terrane_core::ops::distance` inside a halo of `first + count * interval + width`
(capped at 256 px), then the same line profile on that distance. Locality Halo; a "detail"
node like Map Sheet (lines do not average away when the resolution halves, so the resolution
coherence rule is waived as it is for Map Sheet; tile and thread rules apply in full).
Conformance through `check_pack`; tests: a straight edge gives lines at the asked distances on
both sides, a ramp gives evenly spaced contours, Count and Fade, bypass.

If `water.water_bodies`'s `shore_distance` counts streams as water, a coast ring from it would
outline the rivers too; Value Lines' own mask edge on `sea ∪ lakes` avoids that.

## C. The "Inverse Grey" look (matches the second reference)

Target (analysis section 2): grey only; land 30 - 66 multi-scale mottle (median 49); water
180 - 225 soft clouds (median 210, blotches 2 - 3 % of the width); coastline stroke about 130,
5 px at 2000 px with a 3 px inner glow; light rivers 130 - 155, 1 - 3 px; lakes as light fill
with the same stroke; no shading.

```
H ──► Water Bodies (WB)
WB.sea ∪ WB.lakes (Mask Blend, Max) = WATER
Noise (fBm, period 3 % of the width, 7 octaves, roughness 0.65) ─► Palette Map
      [Gradient grey sRGB 30 .. 49 .. 70]                                                = STONE
Noise (fBm, period 5 % of the width, 4 octaves, roughness 0.45) ─► Palette Map
      [Gradient grey sRGB 178 .. 210 .. 228]                                             = CLOUD
Value Lines [Mask edge, mask WATER, Side Both, Count 1, Width 2.6]                       = STROKE
Value Lines [Mask edge, mask WATER, Side Outside (the land side), First 1.5, Count 1,
      Width 1.6]  ─► Blur 1 px                                                           = GLOW
Mask Morphology [Grow, about 0.04 % of the width] on WB.streams                          = RIVERS
Color Layers [base STONE;
      layer CLOUD, Normal, mask WATER;
      layer flat grey 84, Normal 0.5, mask GLOW;
      layer flat grey 138, Normal 0.9, mask RIVERS;
      layer flat grey 130, Normal 1.0, mask STROKE]                                       = FINAL
```

The noise periods and grey stops come straight from the analysis (median, p5, p95 and the
autocorrelation at 8 and 32 px); the Match phase tunes them with the part G measures. The look
also works with any colours (for example a dark-blue land on light paper), because every colour is
a Gradient stop the user can edit.

## D. Quick style buttons

### D.1 Where

1. **Map style** chip row in the inspector, in three places:
   - the Generated heightmap section and the Refine section (next to the Refine chips, the place
     a new user already uses);
   - the inspector of a colour Output node (Port = Color) and of any node the planner made
     (the recorded style, like a generated chain).
   Chips: **Natural**, **Old Map**, **Inverse Grey**. The applied style shows as the selected
   chip (filled, with a check mark and the AccessKit "selected" state); the others stay plain.
2. **View > Map Style** submenu and the command palette: the same three entries
   (`view.map_style {kind}`), so a script and a keyboard user reach them.
3. **File > Export Color Image...** (`file.export_color_image`; `file.export` "Export..." gets
   this target too, so the existing menu item stops being a no-op). A sheet with Size (1024,
   2048, 4096, 8192, build resolution), Format (PNG 8-bit, PNG 16-bit), the file name and Export.
   It shows "Making the image..." with a Cancel button while it works, then a toast
   "Saved <file>." with Show in folder.

### D.2 What one click does

`map_style::plan(project, reg, kind, ctx) -> Result<StylePlan, String>`, one transaction with the
undo label "Apply map style" (the chip's name in the undo menu: "Undo Apply map style").

1. Finds `H`: the node that feeds the height Output (the chain end of `generate` or `refine`).
   No height Output: the chip is unavailable and its hover text says "Add a height output
   first.".
2. Finds or adds Water Bodies on a branch from `H` (reuses one already at the chain end, or one
   recorded by an earlier style).
3. Removes the nodes recorded by an earlier map style (the document setting `map.style`: kind,
   node ids, like `generate.heightmap`). Colour nodes the user made are **kept**: their wire into
   the colour Output is replaced, and they move into a frame "Earlier colors" so nothing is lost
   (undo restores the old wire too).
4. Adds the style's nodes in a frame titled "Map style: <kind>", one column per step, below the
   height chain (the `refine` layout constants), each with a short node note that says what it
   does (the Generate pattern, ASD-STE100 text).
5. Wires FINAL into the colour Output (adds one when missing, as the starter document does).
6. Records the style in `map.style`. The viewport shows the colour layer at once (the colour
   Output is the viewed output).

The height chain, the world and every non-colour Output are never changed. Applying the same
style again resets its nodes to the style's values (a "reset" of the look); applying another
style replaces the recorded nodes.

### D.3 Interface between the lanes

`crates/terrane-app-core/src/map_style/mod.rs` (lane UI) defines:

```rust
pub enum MapStyleKind { Natural, OldMap, InverseGrey }
/// What a recipe may read: the height end, the Water Bodies ports, the world.
pub struct StyleInputs { pub height: PortRef, pub water: WaterPorts, pub world: WorldInfo }
/// A recipe: nodes (positions relative to the frame), wires between them, wires from the
/// inputs, and the node and port that feeds the colour Output.
pub struct StyleChain { pub nodes: Vec<NodeDoc>, pub wires: Vec<StyleWire>, pub out: (usize, &'static str) }
```

and the recipes are plain functions `fn natural(i: &StyleInputs) -> StyleChain` in
`map_style/natural.rs` (lane NATURAL) and `old_map.rs`, `inverse_grey.rs` (lane STYLES). A
recipe reads only spec ids and parameter ids; a test per recipe checks every node type and
parameter exists in the registry with a valid value, so a renamed parameter fails a test, not a
user's click.

## E. Generic and reusable

- **Relief Shade** shades any colour from any height; useful for every look, for card previews
  and for users.
- **Value Lines** draws contours of any scalar, and outlines or ripple rings of any mask.
- The Water Tint presets and the palette are data any document can pick.
- The recipes are ordinary nodes the user can edit after one click; nothing is hidden in a
  special node. No style knows the reference geography.

## F. Lanes and file ownership

Rules for every lane: `docs/dev/agents.md` 3.1; the node contract is frozen (none of this needs
a contract change; if one appears, it goes through the contract change log as an additive row);
every new or changed node through `check_pack`; CPU path is the reference; `ops::par` and
`ops::fmath` only; no pack depends on another pack; existing defaults stay bit-equal (new looks
are new options, off by default); goldens are re-blessed only after looking at before and after;
each lane adds its own names to `docs/names.md` as **proposed** in its own `###` subsection under
a new section "Proposed names (map styles)" (the subsections in the order NATURAL, STYLES, UI so
the merges are simple appends); `cargo xtask names --strict` and the names tests pass.

| Lane | Owns (files) | Delivers |
|---|---|---|
| **NATURAL** | `crates/packs/terrane-pack-render/src/relief_shade.rs` (new), its registration in `terrane-pack-render/src/lib.rs`, its tests and bench; `crates/packs/terrane-pack-color/src/water_tint.rs` (two presets); `assets/palettes/curated.json` (one palette); `crates/terrane-app-core/src/map_style/natural.rs`; `docs/nodes/render.md` (Relief Shade section), `docs/nodes/color.md` (preset lines); `assets/examples/render.relief_shade.terrane` + its example picture; end-to-end export test in `crates/terrane-cli/tests/` (new file `map_style_export.rs`) | Part A, the export test, the Natural Match (G) |
| **STYLES** | `crates/packs/terrane-pack-carto/src/value_lines.rs` (new), its registration in `terrane-pack-carto/src/lib.rs`, tests, bench; `crates/terrane-app-core/src/map_style/old_map.rs`, `inverse_grey.rs`; `docs/nodes/carto.md` (Value Lines section); `assets/examples/carto.value_lines.terrane` + picture | Parts B and C, their Match (G) |
| **UI** | `crates/terrane-app-core/src/map_style/mod.rs` (planner, interface D.3, `map.style` record, frames), `crates/terrane-app-core/src/action.rs`, `menus.rs`, `dispatch.rs` (actions, View > Map Style, `file.export` target); `crates/panels/terrane-panel-inspector/src/map_style_section.rs` (new) and its call sites in `generated_section.rs` / `import_settings.rs` / the Output inspector; the Export Color Image sheet (new file in `crates/panels/terrane-panel-sidebar/src/`, next to the generate sheet) and its app-core worker (`map_style/export.rs`); UI scripts in `tests/ui/`; the tutorial step text if a lesson mentions the chips | Part D, names of the UI, HIG checklist |

Order: UI lands `map_style/mod.rs` with the interface and a stub recipe first (one small
commit), so NATURAL and STYLES write recipes against it in parallel; the new nodes do not depend
on UI at all. The Match phase runs after all three lanes merge.

## G. Match phase: measures and targets

`tools/map-styles/map_stats.py` measures a finished picture from its colours alone (no masks
from our side, so our render and the reference are measured the same way) and compares two
results:

```sh
python3 -I tools/map-styles/map_stats.py natural ours.png --json ours.json
python3 -I tools/map-styles/map_stats.py compare natural ours.json reference.json
```

The reference JSON files are made outside the repository from the owner's pictures; comparison
pictures (ours next to the reference) stay outside the repository too. Our test render: a
2048 px Island document (Generate heightmap, Island, followed by Hydraulic Erosion: the
reference has eroded mountains) with the style applied, exported with Export Color Image, scaled
to 2000 px for the measures.

| Look | Measure | Target |
|---|---|---|
| Natural | mean CIE76 distance of the relief-class mean colours (lowland, hills, mountains) | at most 6 |
| | median land L\* / 5th percentile land L\* (shadow depth) | within 4 / 5 |
| | median sea L\*; RMS of the sea L\* by coast-distance band (4 px to beyond 512 px) | within 2.5; at most 2 |
| | lake colour distance (CIE76) | at most 10 |
| | share of land darker than L\* 25 (shadow faces) | within 0.04 |
| | light azimuth from lit and shadow pairs | within 25 degrees |
| | lowland grain std (high-pass), as abs(log ratio) | at most 0.35 |
| | land share | within 0.10 (informative only, the geography differs) |
| Inverse | median land grey / median water grey | within 6 / 6 |
| | std of the land mottle / of the water clouds | within 4 / 4 |
| | water autocorrelation at 32 px / land autocorrelation at 8 px (the size of the pattern) | within 0.15 / 0.15 |
| | coastline stroke width / its grey | within 1.5 px / 12 |
| Old Map | no reference picture: a look review by the owner on the comparison sheet, plus the line widths (coast 2.5 - 3 px, ripples 1 - 1.5 px at 2000 px) and the paper lightness (L\* 80 - 90) measured | owner's approval |

The script runs on a reference against itself with every measure at 0 (checked when it was
written). A lane reports the table of `compare` in its notes; a measure that cannot reach its
target with the existing options is a finding for the owner (with the before/after pictures),
not a reason to change an existing node's defaults.
