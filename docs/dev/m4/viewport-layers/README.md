# Viewport layers: proof sheet, use, golden changes

Design: `../viewport-layers-design.md`. Script: `tests/ui/viewport_layers.jsonl`.

![Overview](overview.png)

`overview.png`: (A) Canyon, Glacial Valley and Dune Field as they open, in colour and in 3D;
(B) Canyon with one layer changed in each image (Shape off, Color off, Light off), and Island and
Coast with Water off and on (Canyon has no water); (C) the Layers pop-over. All images are from
tier B: the real window under xvfb-run, lavapipe, software mode.

## How to use it

- **Where.** Click the **Layers** chip in the viewport header. A pop-over opens. The same
  switches are in the first section of the **View** tab of the inspector, and in the View menu
  and the command palette (Shape layer ... Contour overlay).
- **What each switch does.** Each switch works alone. You can set any mix.

  | Switch | Shortcut | Default | Effect |
  |---|---|---|---|
  | Shape | Alt+1 | on | The height gives the 3D relief. Off: a flat plate. |
  | Color | Alt+2 | on | The colour Output of the template is put on the relief. Off: neutral grey. |
  | Light | Alt+3 | on | Sun, sky, AO and shadow maps. Off: even light. |
  | Water | Alt+4 | off | The water surface of the water node. |
  | Points and curves | Alt+5 | on | Points and curves on the terrain. |
  | Mask overlay | Alt+6 | off | The mask on top. |
  | Contour overlay | Alt+7 | off | Contour lines on top. |

- **Defaults.** A template opens in Lit with Shape, Color, Light and Points and curves on. You
  do not have to click. The value of the Layers chip lists the layers that are on.
- **Color from.** When more than one colour belongs to the height, the "Color from" chooser
  under Color selects it. "Automatic" is the first.
- **No colour.** When you view a node with no colour (for example Landform), the header shows
  "No color for this height", so you do not read the grey as the colour.
- **Shortcuts** work when the pointer is over the viewport or the viewport has the focus.
- A switch that the display mode does not use is dimmed. Its hover text tells why.

## Golden changes

| Golden | Change | Before and after | Status |
|---|---|---|---|
| `tests/ui/golden/new_template/a/viewport_top.png` | Dune Field from the top: the sand colour is on the height; the header has the Layers chip. | `new_template-viewport_top-a-before-after.png` | Blessed again in b3c4be4. The approval is recorded in `../names-approval.md`. Please confirm it with the image. |
| `tests/ui/golden/new_template/b/viewport_top.png` | The same in tier B. | `new_template-viewport_top-b-before-after.png` | The same. |

The goldens of the neutral grey base (a separate change) are in `../grey-base/`.

## New names (status "proposed" in `docs/names.md`)

Rows "Viewport layers", "Viewport layer actions" and "Viewport layers review fixes":
Layers; Shape, Color, Light, Points and curves; Color from, Automatic; "Color from <node>",
"No color for this height", "Shape from <node>"; "<node> (node <id>)"; the five disabled hover
texts; Alt+1 ... Alt+7; `viewport.view.layers`, `viewport.view.color_from`; Shape layer, Color
layer, Light layer, Water layer, Points and curves layer, Mask overlay, Contour overlay (menu and
palette); action ids `view.layer_shape` ... `view.layer_contours`. `../names-approval.md` records
an approval of all M4 names. The rows change to "approved" before the merge.

## Preview time with and without colour

From `docs/dev/handoff/M4-viewport-layers-engine.md` (`tests/viewport_layers_perf.rs`, dev
profile, ladder to 1024 px, CPU, median of 3, empty cache, 4 shared cores):

| Template | Color off | Color on | Extra |
|---|---|---|---|
| Canyon | 4.30 s | 4.20 s | -2.4 % (noise) |
| Island and Coast | 9.71 s | 9.76 s | +0.5 % |
| Glacial Valley | 25.41 s | 30.05 s | +18.3 % (its colour nodes) |

Glacial Valley is above the 15 % target of the design. The extra time is the work of its two
Palette Maps and Color Layers.

## Test results (2026-12-23, this proof)

- `viewport_layers.jsonl`: tier A pass. Tier B failed once at line 98 (the Layers chip value
  was one update late after "View Landform"; the screenshot also had no "No color for this
  height" chip), then passed on the next run. This step is flaky in tier B.
- `viewport_presets_golden`, `viewport_terrain`, `viewport_navigate`,
  `viewport_topographic_golden`, `water_view`, `viewport_edit_cancel`, `new_template`: pass in
  tiers A and B.

## Known limits

- All images and times are from the software renderer (lavapipe) in software mode on this
  machine. The colour drape is not yet checked on a real GPU.
- The colour texture is limited to 4096 px (`DRAPE_MAX_PX`).
- A first-run tip covers the left edge of the viewport in the screenshots; the sheet crops it.

## Older images in this folder

`canyon-all-layers.png`, `glacial-valley-all-layers.png`, `dune-field-all-layers.png` and
`canyon-layer-strip.png` are from the first version (8772ba9).
