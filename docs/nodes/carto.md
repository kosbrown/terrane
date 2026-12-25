# Pack carto (N19)

The carto pack turns a height map into a finished map. It has one node, **Map Sheet**. It runs
on the CPU; the CPU result is the reference.

| Node | Type id | Locality | Ports (in -> out) |
|---|---|---|---|
| Map Sheet | `carto.map_sheet` | Halo (1 px) + context `height` | `height`, Colour (opt), Water (opt) -> `color` |

Speed (1024 x 1024 pixels of 16 m, default settings, test build, 4-core development machine):
about 92 ns per pixel on one thread (conformance rule 11, bound 400) and 43 to 46 ms for the
whole 1024 px sheet on 4 threads in every style (`cargo bench --profile dev -p
terrane-pack-carto --bench carto -- --quick`). The SVG export traces and simplifies 2048 x 2048
pixels at 50 m contours in about 0.32 s; the whole action from the CLI (inputs evaluated at
2048 px) took 1.2 s on the fixture project.

## Map Sheet

<!-- example: carto.map_sheet -->
![Map Sheet example](examples/carto.map_sheet.png)

*Example (`assets/examples/carto.map_sheet.terrane`): A topographic sheet: contours every 50 m, hillshade, scale bar and north arrow.*
<!-- /example -->

Turns a height map into a map: elevation colours, hillshade, contour lines with height labels,
water, a grid, a scale bar and a north arrow.

- **Style**: the look of the map.
  - Topographic: soft green-to-brown colours by height, brown contours, blue water.
  - Hypsometric: strong colour bands by height, one band per contour.
  - Ink: black lines on white paper, light shading.
  - Nautical: plain buff land, sea coloured by depth (shallow blue to deep white), blue depth
    lines, black coastline.
  - Blueprint: white lines on blue.
- **Contour Interval**: the height between two contour lines, in metres.
- **Index Every**: every n-th contour is a thicker index contour. Labels sit on index contours.
  0 means none.
- **Contours**: turns the contour lines on or off.
- **Line Width**: the width of contour lines, in pixels of a 1024 px map.
- **Hillshade**: how strongly slopes are shaded. 0 is a flat map.
- **Exaggeration**: makes slopes look steeper in the shading.
- **Light From**: where the main light comes from, in degrees clockwise from north. Two softer
  lights come from 60 degrees to each side, so slopes facing away from the light still show.
- **Sea**: ground below the world's sea level is sea, coloured by depth, with a coastline.
- **Labels**: writes heights on the index contours.
- **Text Size**: the height of the text, in pixels of a 1024 px map.
- **Label Spacing**: about how far apart labels are, in pixels of a 1024 px map.
- **Grid**, **Grid Spacing**: grid lines every so many metres (0 picks a round number, about
  five lines across).
- **Scale Bar**: a scale bar in the lower left corner.
- **North Arrow**: a north arrow in the upper right corner.
- **SVG Size**, **Simplify**: settings of Export SVG (below).

Inputs:

- **Height** (required).
- **Colour** (optional): replaces the style's height colours. Shading, lines and labels are
  drawn on top. When the node is bypassed, this colour passes through.
- **Water** (optional): a mask shown as water, with an outline at 0.5.

Output: **Color**.

### Sizes

Line width, text size and label spacing are in pixels of a map 1,024 pixels across. A bigger
map scales them: at 4,096 pixels, lines and text are four times as many pixels. So the map
looks the same at every resolution. Lines are never thinner than 0.6 px; text smaller than
4 px is left out.

### How it is drawn

Each pixel is computed from its own 3 x 3 neighbourhood (one pixel of halo):

1. The base colour: sea by depth below sea level, else the wired colour, or the style's colour
   by height (over the world's height range, from sea level up) mixed over the paper.
2. Water from the water mask.
3. Hillshade on land: three lights at 45 degrees elevation, 60 degrees apart (weights 1/4,
   1/2, 1/4). Flat ground keeps its colour.
4. Grid lines.
5. **Raster contours**: the distance to the nearest contour is the height difference divided
   by the slope, in pixels. Lines get one pixel of soft edge. Where contours crowd closer than
   three line widths the plain ones fade out; index contours are twice as wide and fade later.
   Under the sea they are depth lines.
6. The coastline and the water edge the same way.

Then the labels and the scale bar and north arrow are drawn on top.

**Labels.** The world is cut into squares of Label Spacing. Each square gets at most one label
near its centre: from there the node walks along the slope to the nearest index contour. A
label is left out where index contours are closer than two text heights, where it would leave
the world, or where it would touch the scale bar or north arrow. Text runs along the contour,
reads left to right, has a halo in the paper colour, and the contour lines stop under it. The
labels are placed from the whole-world height (the context field), so every tile of a build
gets the same labels.

The font is a small built-in line font with the digits, minus sign, point, "k", "m" and "N".

### Export SVG

The action **Export SVG** writes `map-sheet.svg` into a folder you choose. It evaluates the
inputs at 2,048 pixels across the world, then:

- traces the contours with marching squares on the pixel centres (a saddle cell is split by
  the mean of its corners),
- stitches the pieces into lines: each line is either a closed loop or ends on the border of
  the map, never in the middle,
- simplifies them (Douglas-Peucker; **Simplify** is the tolerance in SVG pixels; ends of open
  lines are kept),
- writes paper, grid, plain, index and depth contours, water edges, the coastline, the height
  labels (the same placement rule as the picture), the scale bar and the north arrow, each in
  its own group (`<g id="contours">`, `index-contours`, `depth-contours`, `water`, `coast`,
  `labels`, `furniture`). North is up; the longer side is **SVG Size** pixels (256 to 8,192).

The SVG has no hillshade or colour fill; it is the line work of the map.

From the command line:

```sh
terrane eval project.terrane --action "<node label>:export_svg" --out DIR
```

### Notes

- Map Sheet is a "detail" node: thin lines and text do not average away when the resolution
  halves, so the resolution coherence rule does not apply to it.
- A tile of a build equals the same pixels of the whole map, bit for bit.

<!-- guide-tips -->
Tips:

- Connect the final height to Height.
- Connect a color map to Colour and a water mask to Water.
- Use Export SVG to write the map as vector lines.
<!-- /guide-tips -->
