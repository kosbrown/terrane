# Visual review request (gate R1)

Plan decision 11: you, the user, look once at the contact sheets below, after the UI suite (Q3).
Your remarks give one round of tuning: each pack owner turns them into a request file and changes
the node, the palette or the template once. Nothing on these sheets is signed off until you say so
in [`result.md`](result.md).

**Time needed:** about 20 minutes for the nine sheets.

**Where to write:** in [`result.md`](result.md), under "Remarks", one line per remark with the
sheet name and the tile number, for example `landforms 5: the Gorge walls are too straight`. Or
answer the numbered questions below by number. At the end, set the status to `signed off` or
`open points` (both end the gate; open points become tuning requests).

## How the sheets were made

All sheets come from the real code of the M3 merge plus M4 so far (release CLI and debug app of
2026-12-23), made by [`src/sheets.py`](src/sheets.py) (`python3 docs/review/src/sheets.py`, about
30 minutes on this machine under load) and the app script `tests/ui/review_ui.jsonl`. Every scene
is a small graph with default settings except where the sheet's subtitle says otherwise. Renders
are Camera View pictures (768 x 480, 4 samples) of a 1024 px evaluation, scaled down to the
tile.

What this machine could not do, so the sheets do not show it:

- **Erosion is solved at the simulation resolution, 1024 here** (Draft 1K). The CLI's own default
  is 4096, and the Mountain Range chain does not fit in memory at 4096 on this machine (15 GB;
  see `docs/dev/m3-report.md` section 10). Finer erosion detail at 4K and 8K is not on any sheet.
- **No GPU.** All pictures are CPU results (the bit-exact reference). The app screenshots use
  llvmpipe under Xvfb, so the 3D preview has the software triangle budget and no anti-aliasing.
- **Sky light is weak** in the renders (about 3 % of direct; known L2 issue), so shadows read dark
  and blue-grey. Judge the shapes and colours, not the shadow brightness.

## The sheets

| # | Sheet | What it shows |
|---|---|---|
| 1 | [`landforms.webp`](sheets/landforms.webp) | The 18 Landform kinds on the same ground, 8 km world |
| 2 | [`surface-styles.webp`](sheets/surface-styles.webp) | The 6 Surface Style styles on one hill, render and close hillshade |
| 3 | [`erosion-scales.webp`](sheets/erosion-scales.webp) | Hydraulic and Thermal Erosion on 2, 16 and 64 km worlds |
| 4 | [`palettes-curated.png`](sheets/palettes-curated.png) | The 134 curated palettes as ramps |
| 5 | [`palettes-natural.webp`](sheets/palettes-natural.webp) | Palette Map Natural mode with 24 generated and 8 curated palettes |
| 6 | [`biomes.webp`](sheets/biomes.webp) | The 6 Plant Cover biome presets on one valley |
| 7 | [`templates.webp`](sheets/templates.webp) | The thumbnails of the 12 template documents |
| 8 | [`ui-dark.webp`](sheets/ui-dark.webp) | Five app screens, dark theme (full size in [`sheets/ui/`](sheets/ui/)) |
| 9 | [`ui-light.webp`](sheets/ui-light.webp) | The same five screens, light theme |

## What to look at

- **Believable shape at a glance.** Would a terrain artist recognise each landform kind and each
  surface style by its name? Is any one too regular, too noisy or broken?
- **Scale.** The same erosion settings on 2, 16 and 64 km worlds: do valleys and fans look right
  for the size, or does the small world look like a large one shrunk?
- **Colour.** Are the curated palettes distinct and useful; do the generated archetypes look like
  their names in Natural mode; are any too saturated, too dark or muddy?
- **Templates.** Is each a good starting point that already looks like its name?
- **The app** (Apple HIG: clear hierarchy, readable text, even spacing, both themes equal).

## Questions

Landforms (sheet 1)

1. Gorge (tile 5) is a straight slot with vertical walls and a flat floor that runs off the world
   edge. Keep, or soften the walls and bend its course by default?
2. Cirque and Valley Head (13, 14) sit on raised ground in this scene and come out snow-white
   because the colour follows height. Are their shapes right (a bowl open on one side)?
3. Rolling (8) and Custom (18) are small and soft next to the others. Should Rolling be larger by
   default, and should Custom start from a more telling profile?
4. Plate Field and Basalt Columns (16, 17): are the plate and column sizes believable at this scale?

Surface styles (sheet 2)

5. Jointed rock, Weathered, Alpine and Desert rock also crack the flat ground around the hill (top
   row, dark blocky ground). Should the default Slope range leave flat ground alone?
6. Layered rock and Sediment-soft make strong terraces in the hillshade. Is the default Scale
   (40 m) right, or should the default be finer?

Erosion (sheet 3)

7. Does the 2 km world look like a hillside (gullies and small fans) or like a shrunken mountain
   range? Is the 64 km world too smooth (the solve is at 1024 px, 64 m per pixel there)?
8. Is the Thermal Erosion step (third column) visible enough at its defaults?

Colour (sheets 4 and 5)

9. Are there curated palettes you would drop or rename (sheet 4)?
10. In Natural mode, do the generated archetypes match their names? Low flat ground comes out
    green-olive for almost every archetype, Sand sea, Salt pan and Lava field included; only the
    rock and scree colours change much. Should the archetype's sand or soil colour win on dry
    flat ground for the desert-like archetypes?

Biomes (sheet 6)

11. Do the six Plant Cover presets read as different climates? Temperate, Tropical and
    Mediterranean look alike in colour. The density maps (bottom row) are 0 on the whole range
    flank at 300-1300 m for every biome, and where there are no plants the colour output is
    near black (the dark flank in the renders), so it needs a ground colour under it. Too sparse
    on slopes? Should the colour output show the ground where there are no plants?

Templates (sheet 7)

12. Which templates do not look like their names? (D3 noted: Rock Outcrop reads as a mesa with
    trees rather than a crag; Cliff Face is seen from below; the Planet's land is mostly one green.)

App (sheets 8 and 9)

13. The Welcome sheet and the Templates tab still show an icon instead of the template thumbnail.
    Is that acceptable for v1, or must the thumbnails show?
14. When the viewed node is a colour node (Palette Map, colour Output) the 3D preview shows a flat
    plate; viewing a height node shows the shape without colour. Should the preview drape the
    colour of the document's colour Output over the viewed height?
15. Build tab: both Output toggles read "Output" (they should name the file, `height` and
    `colour`), and Memory budget shows 0.00 GiB at fresh settings. Agree these are bugs to fix?
16. Is anything in the light theme harder to read than in the dark one (small port labels in the
    graph at 63 % zoom, grey secondary text)?
17. Anything else you would change before delivery?
