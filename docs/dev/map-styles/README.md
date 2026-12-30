# Map styles

![The three map styles on the demo archipelago, the Map style buttons and the export sheet](overview.png)

The picture shows the export sheet before **Show relief** and **Show waves** were added.

The owner asked for three things (2026-12-24):

1. An exported colour image with a finished, natural look (green land, relief shade, dark sea,
   bright lakes).
2. A quick button for an old map style.
3. A quick button for an inverse grey style: dark land, light water.

This page tells what was added, how to use it, which names it adds (approved by the owner on 2026-12-25), and the test results.
The design is in [`design.md`](design.md). The numbers of the reference pictures are in
[`reference-analysis.md`](reference-analysis.md). The reference pictures are the owner's. They
are not in the repository.

## What was added

| Part | What it does |
|---|---|
| Map style buttons | Three buttons: **Natural**, **Old map** and **Inverse grey**. One click gives the colour Output a finished map look. It is one undo step. The height chain does not change. |
| Where the buttons are | Inspector, section **Map style** (under Refine on an Import node or a generated chain, on a colour Output, and on each node of the applied style). Also the **Terrain** menu and the command palette (`terrain.map_style_natural`, `terrain.map_style_old_map`, `terrain.map_style_inverse_grey`). |
| Apply again | A click on a style replaces the nodes of the style that is applied. There are no duplicates. Colour nodes that you made stay in the graph, without wires, in the frame "Earlier colors". |
| Export color image | **File > Export color image...** (and the button in the Map style section). Size 1024, 2048, 4096 or 8192 px. PNG and WebP are 8-bit sRGB. EXR is linear half float. The image is the colour Output seen from the top, one pixel for each world pixel. **Show relief** (on at first) adds light and shade to the mountains. It also changes land colours: a Palette Map in the mode Natural that reads a height uses the range Land heights in the image, also when the document has Auto or World heights; Manual stays. The sea and the lakes get no shade. A map style, a Map Sheet, a Relief Shade and a Light Bake have their own shade, so the switch is not available with one that is not muted. **Show waves** (on at first) paints the sea, the lakes and the rivers with new blue colours, waves and foam. Old map, Inverse grey and a Map Sheet have their own water, so the switch is not available with them. The document does not change. |
| New node Relief Shade (`render.relief_shade`) | A fast map relief shade for any colour: light direction and elevation, one or three lights, strength, ambient, highlight, an optional occlusion input and a shadow colour. Halo 1 px, maskable. |
| New node Value Lines (`carto.value_lines`) | A line mask: lines of equal value (contours, depth lines), or lines at set distances from the edge of a mask (coast line, ripple lines). |
| Water Tint presets | Two new presets: **Night Sea** and **Bright Lake**. The old presets and the defaults do not change. |
| Palette | "Natural map land" (`cur.natural-map-land`). |
| Demo | `assets/examples/map-styles/archipelago.terrane` (and its `.tspec`): an archipelago made from existing nodes, with the Natural style. |
| Measure tool | `tools/map-styles/map_stats.py` measures a finished map picture from its colours. |

## How to use it

1. Open a document with a height Output. For example, use **File > Generate heightmap**, or
   open the demo archipelago.
2. Select a node of the chain (or the colour Output). The inspector shows **Map style**.
3. Click **Natural**, **Old map** or **Inverse grey**. The viewport shows the colours on the
   terrain. Press Ctrl+Z to go back to your colours.
4. Click **Export color image...**. Select the size and the format. Turn
   **Show relief** and **Show waves** off to keep the colours of the document, for example for a
   game engine or Blender. Then click **Export...**.

From the command line, `terrane build <file>` writes the colour Output with the other Outputs.
`terrane eval <file> --node <colour Output> --res <size> --out map.png` writes one PNG.
The command line never adds relief or waves: its image is the same as with both switches off.

## Names

All of these names are in [`docs/names.md`](../../names.md). The owner approved them on
2026-12-25 ("Approve both"); their status there is "approved". The names of **Show relief** and
**Show waves** came later and wait for approval.

- Nodes: **Relief Shade**, **Value Lines**.
- Relief Shade settings and ports: Light From, Elevation, Lights (One, Three), Exaggeration,
  Strength, Ambient, Highlight, Occlusion, Shadow Color; Color, Shade.
- Value Lines settings and ports: Source (Value, Mask edge), Side (Both, Outside, Inside),
  Interval, First, Count, Width, Softness, Edge Level, Fade; Value, Mask; Lines.
- Water Tint presets: **Night Sea**, **Bright Lake**.
- Palette: **Natural map land**.
- Examples: "Example: map styles, natural archipelago", "Example: carto.value_lines".
- Inspector: **Map style**; **Natural**, **Old map**, **Inverse grey**; **Applied**; "Color the
  whole map in one step. Undo brings back your colors."; "Add a height output first."; the hover
  texts of the three buttons; the undo step **Apply map style**; the frames "Map style:
  &lt;style&gt;" and **Earlier colors**; the note of the Water Bodies node that a style adds.
- Menu and palette: **Natural map style**, **Old map style**, **Inverse grey map style**.
- Export: **Export color image...**, **Export color image**, its line, **Size**, **Format**,
  "&lt;w&gt; x &lt;h&gt; pixels.", **Export...**, "Making the image...", "Saved &lt;file&gt;.",
  "Cannot export the image: &lt;reason&gt;", "There is no color output to export. Apply a map
  style first.", the default file name `<document>-color.png`.
- Export, added after 1.1.5 (status "proposed"): **Show relief**, "Shades the mountains and
  spreads the land colors. Turn it off for a game engine or Blender.", **Show waves**, "Paints
  the water with waves and foam. Turn it off for a game engine or Blender.", "Add Water Bodies
  first.", "These colors already have a finished look.". "Add a height output first." (approved
  for the Map style section) is also the reason under **Show relief**.
- Ids: `map.style`, `terrain.map_style_*`, `file.export_color_image`,
  `file.export_color_image_to`, `export_color`.

## Look measures

The demo archipelago, exported at 2000 px with the style buttons, measured with
`tools/map-styles/map_stats.py` against the numbers of the reference pictures. All measures are
in their limits (result MATCH for both).

Natural:

| Measure | Difference | Limit |
|---|---|---|
| Land share (the geography is different; for information only) | 0.089 | 0.10 |
| Mean colour distance of the relief classes (CIE76) | 3.21 | 6.0 |
| Median land lightness (L\*) | 1.17 | 4.0 |
| Shadow depth: 5th percentile land lightness (L\*) | 1.20 | 5.0 |
| Median sea lightness (L\*) | 0.12 | 2.5 |
| Sea lightness by coast distance, RMS (L\*) | 0.95 | 2.0 |
| Lake colour distance (CIE76) | 3.82 | 10.0 |
| Share of land darker than L\* 25 | 0.022 | 0.04 |
| Light direction (degrees) | 0 | 25 |
| Lowland grain, abs(log ratio) | 0.17 | 0.35 |

Inverse grey:

| Measure | Difference | Limit |
|---|---|---|
| Median land grey | 0.0 | 6 |
| Median water grey | 0.0 | 6 |
| Land mottle spread | 0.67 | 4 |
| Water cloud spread | 1.64 | 4 |
| Water cloud size (autocorrelation at 32 px) | 0.018 | 0.15 |
| Land mottle size (autocorrelation at 8 px) | 0.043 | 0.15 |
| Coast line width (px at 2000) | 0.0 | 1.5 |
| Coast line grey | 0.49 | 12 |

Old map has no reference picture. It needs a look review by the owner.

Differences that stay: the land of the demo is at a larger scale than the land of the first
reference picture, and the rivers of Natural are thin and quiet.

## Test results

All runs used the shared side targets with their locks, from this branch.

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | pass |
| `terrane-pack-render`, `terrane-pack-color`, `terrane-pack-carto` tests (with `check_pack`) | pass (34, 35, 38 lib tests) |
| `check_pack` in the full tier (`TERRANE_TIER=full`: determinism at 1, 2, 3, 4 and 7 threads) for render, color and carto | pass |
| `terrane-app-core` tests | pass (262; 2 look-review renders are ignored by default) |
| New test: undo and redo of each style keep the height chain; apply again leaves one style | pass |
| `terrane-panel-inspector`, `terrane-panel-sidebar` tests | pass |
| `terrane-nodes` tests (names) | pass |
| `terrane-cli` tests (with `map_style_export.rs`: `terrane build` and `terrane eval` give the same pixels) | pass |
| `cargo xtask names --strict` | names: ok |
| `cargo clippy ... --all-targets -- -D warnings` (changed crates, headless and app) | pass |
| UI scripts (tier A and tier B): map_styles, tutorial_lesson1..3, keyboard_only | pass in tier A and tier B (each script) |
| Tiles: `terrane build` of each style, 256 px tiles against one 1024 px tile (and 512 px tiles against one 2048 px tile for Inverse grey) | no difference at the tile borders inside the world; the tile corners were looked at. Some pixels in a band of about 20 px along the world border are different (see below) |
| `cargo check -p terrane-app` | pass |

## Known problems

- **World border in tiled builds.** A tiled build and a one-tile build of the same document give
  different pixels near the world border (mostly within 6 px, up to about 20 px for nodes with a
  large reach). Inside the world the tile borders are exact. Existing nodes (Mask Morphology,
  Slope) have the same problem when they read Water Bodies, so the cause is in the engine, not in
  the map styles. It is a separate task.
- **Name of the colour file.** The colour Output of the demo has the name "natural". After you
  apply Old map or Inverse grey, `terrane build` still writes `natural.png`.
