# Generate heightmap (M4 guide)

User request: "if heightmap not imported, have a button to generate one".

## What the user sees

- **Welcome sheet** (Help > Welcome): "Generate heightmap" next to "Import heightmap".
- **Import heightmap browser**: an extra button "Generate heightmap" left of Cancel. It closes the
  browser and opens the Generate heightmap sheet (additive `BrowserOutcome::Alternative`).
- **File menu**: "Generate heightmap..." (`file.generate`) after "Import heightmap...".
- **Import node without a file** (or whose file cannot be read): the inspector shows an empty
  state, "No height image yet." / "The height image cannot be read.", with the buttons
  "Choose file..." (the node's own file browser) and "Generate heightmap" (the sheet; Generate
  puts the generated chain in the node's place).
- **Generate heightmap sheet**: Kind, a grid of eleven tiles in four columns (Hills, Mountains,
  Ridged range, Dunes, Island, Uniform, Continent, Archipelago, Atoll, World map,
  Equirectangular; each tile a picture of the kind, made once per app session on a worker, one
  at a time after the big preview; the selected tile has the accent border; Tab reaches every
  tile and Space picks it) with a one line caption, a live shaded thumbnail ("Preview of the
  heightmap", computed on a worker; "Making preview..." until it is there; the sea in
  blue-grey; a 2:1 world keeps its shape), Width, Depth
  and High with the unit in the field (the Import defaults: 8192 m x 8192 m, 800 m; High is the
  label of Import settings), Seed and "New seed". The focus starts on Generate, so Enter and
  Space generate; Escape is Cancel. In its first frames a sheet takes the focus back from a
  card that appears at the same time (the tutorial offer of the first start). Generate runs `file.generate_heightmap` with the sheet's
  values. A new document asks "Discard changes?" first, as Import does.
- **Generated heightmap** (inspector section of every node of a generated chain): "<Kind>, seed
  <n>.", "New seed" (one undo step that sets every seed of that chain), "Save as heightmap..."
  and the Refine chips, which insert after the chain as they do after an Import node. A document
  can hold several generated chains; each keeps its section.
- **Save as heightmap...**: a 16-bit PNG of the chain's end (or of the last Refine node after it;
  the chain of the selection, else the newest) at the final quality, normalised to the world's
  height range, and its sidecar `<file>.png.json` (`min`, `max`, `px_m`, the keys of a raw
  file's sidecar). The pixel is 8 m (1024 px for the default world), doubled until the longer
  edge has at most 4096 px. Import heightmap reads the sidecar, so the file imports again with
  the same world (any size and shape; within one pixel when an edge is not a whole number of
  pixels) and the same Low and High; without the sidecar an 8 m file still gives the same
  world.

## Kinds (existing nodes only)

| Kind | Chain |
|------|-------|
| Hills | Noise (fbm) |
| Ridged range | Noise (ridged) |
| Mountains | Noise (ridged foothills, 25 % of High) -> Landform (range, turned 30 degrees, long and narrow) on `base`; the summits reach about High, above the snow line |
| Island | Noise (sea floor) -> Landform (isle, ragged outline turned by the seed) on `base` -> Water Bodies; sea level at 10 % of High, the Water layer on |
| Dunes | Noise (low) -> Wind and Sand; Palette Map with the Dune Field template's sand ramp |
| Uniform | Noise (fbm, period 0.2 of the shorter edge) -> Seamless Tile (Cross-fade, 20 % border); no sea, no central shape, the four edges join |
| Continent | Noise (sea floor) -> Landform (isle, Plateau profile, ragged coast turned by the seed) -> Landform (range on the continent's Mask as its Profile mask, so it stays on the land, moved to one side) -> Water Bodies; sea level at 12 % of High |
| Archipelago | Noise (fbm, period 0.09 of the edge) -> Landform (low wide dome, added) -> Remap (land-and-sea curve) -> Water Bodies; sea level at 25 % of High |
| Atoll | Noise (deep floor) -> Landform (isle, custom ring profile; the rim about 2 % of High above the sea, the lagoon below it, the Isle's detail breaks the rim into islets) -> Water Bodies; sea level at 60 % of High |
| World map (id `world`) | Noise (fbm with warp, period 0.28 of the shorter edge) -> Seamless Tile (15 % border) -> Remap (land-and-sea curve) -> Water Bodies; about 30 % land, sea level at 30 % of High |
| Equirectangular | Sphere Noise (period 0.1 of the width) -> Remap (land-and-sea curve) -> Water Bodies; about 30 % land, sea level at 30 % of High |

The design of the last six is `docs/dev/gen-kinds/design.md`. No node and no node option is new.

- **Sea level.** The kinds with a sea set the world's sea level: Island keeps its M4 rule (only
  in a document without a sea), the five new sea kinds always set theirs, also into an open
  document, because their shape is built around it. After a generation the Water layer is on
  for every kind with a sea.
- **The land-and-sea curve** (Archipelago, World map, Equirectangular) is a Remap curve through
  the coast point: the sea level is exactly its share of High, and the coast is where the raw
  noise crosses the kind's calibrated coast constant.
- **World map wraps east-west and also north-south**: Seamless Tile joins both axes, so the map
  is a torus. A flat world map has no poles to keep. The map wraps exactly because the Remap is
  pointwise and Water Bodies passes the height through.
- **Equirectangular** is noise read on a sphere: the east and west edges join exactly and the
  top and bottom rows are the poles. True shapes need a world twice as wide as it is deep.
  Picking World map or Equirectangular in the sheet sets Depth to Width / 2 once (Width becomes
  2048 m first when Width / 2 would be under the smallest edge); the user can change it again,
  and picking another kind keeps the size. Equirectangular on another shape still works
  (stretched); the sheet then shows the caption "Use a world twice as wide as it is deep for
  true shapes." with the warning icon (not an alert). `file.generate_heightmap` without `width`
  and `depth` makes a new map document of 8192 m x 4096 m.
- **Refine after a map kind**: erosion and the other neighbourhood nodes do not wrap, so a
  refined World map or Equirectangular loses its exact seam.

Every chain node gets the seed `seed + index`. The document setting `generate.heightmap`
records the kind, the seed and the chain's node ids, so the inspector can show its section and
the Refine chips start at the chain's end. A new document also gets Palette Map and the height
and colour Outputs, so the 3D view shows the terrain with colour at once.

## Replace an Import node

"Generate heightmap" on an Import node without a usable file removes that node and adds the
chain at its place, in one transaction (one undo step, "Generate heightmap", applied at once so
the new node ids are right): the edges from the node's `height` output move to the chain's end,
so Refine nodes and the height Output stay connected; a free height Output is wired if there is
none. The Import node's `mask` (image coverage) and `color` have no counterpart in a height
chain (a Landform's Mask is its footprint, which means something else): their wires go, and a
toast says how many. The world takes the sheet's size and High; a Low below 0 m and the sea
level of the document stay (an Island in a document without a sea sets its own). Only an Import
node can be replaced; the script action refuses an Import node whose file works. The node is
replaced, not bypassed: a bypassed Import node without a file only confuses, and undo gives it
back.

## Scripts

`file.generate_heightmap` (`kind`, optional `seed`, `width`, `depth`, `height`, `node`) and
`file.save_heightmap_to` (`path`) do the same without the sheets. Probe: `/panels/generate`
(`sheet`, `target`, `kind`, `seed`, `size`, `high`, `thumb`, `tiles` (kind pictures ready, 0
to 11), `aspect_note`, `discarding`, `saving`, `last`, `saved` with `pixel_m`); the inspector
adds `import_empty` and `generated`. UI scripts: `tests/ui/generate_heightmap.jsonl` and
`tests/ui/generate_kinds.jsonl` (tier A and B).

## Screenshots (tier B, from `tests/ui/generate_heightmap.jsonl`)

- `generate-sheet-dark.png`, `generate-sheet-light.png`: the sheet, Mountains, seed 22465.
- `generate-mountains-dark.png`, `generate-mountains-light.png`: the new document in the 3D view
  with colour (Palette Map), the inspector's Generated heightmap section. Before the review fix
  (`generate-mountains-before-dark.png`) the summits reached 479 m of 800 m, all green.
- `generate-mountains-refined-dark.png`: Hydraulic Erosion added with its Refine chip.
- `generate-reimported-dark.png`: the saved 16-bit PNG imported again: 1024 x 1024 px, 8 m
  pixels, 8192 m, Low 0 m, High 800 m, the same terrain.
- `generate-dunes-dark.png`: Dunes with the sand ramp.
- `generate-island-dark.png`, `generate-island-light.png`: an Island with its sea.
- `generate-empty-import-dark.png`: an Import node without a file.

## Tutorial, lesson 2 (import-and-refine)

Step `import` offers the generated path: "If you do not have an image, click Generate heightmap
in that window." and "Select a kind and click Generate, or click Use the sample image."; it is
done when an Import node is added or `file.generate_heightmap` ran. The steps `size` and
`height` (Import settings) have `skip_if` `node_missing import.import` (a new condition kind):
a generated terrain set its size and High in the sheet and has no Import settings. Step `look`
says "your terrain", step `blur` "the surface", so both paths read right.
