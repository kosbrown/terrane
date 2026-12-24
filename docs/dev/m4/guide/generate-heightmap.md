# Generate heightmap (M4 guide)

User request: "if heightmap not imported, have a button to generate one".

## What the user sees

- **Welcome sheet**: "Generate heightmap" next to "Import heightmap".
- **Import heightmap browser**: an extra button "Generate heightmap" left of Cancel. It closes the
  browser and opens the Generate heightmap sheet (additive `BrowserOutcome::Alternative`).
- **File menu**: "Generate heightmap..." (`file.generate`) after "Import heightmap...".
- **Import node without a file** (or whose file cannot be read): the inspector shows an empty
  state, "No height image yet." / "The height image cannot be read.", with the buttons
  "Choose file..." (the node's own file browser) and "Generate heightmap" (the sheet; Generate
  puts the generated chain in the node's place).
- **Generate heightmap sheet**: Kind (Hills, Mountains, Ridged range, Dunes, Island; the
  selected kind has the accent fill) with a one line caption, a live shaded thumbnail ("Preview
  of the heightmap", computed on a worker; "Making preview..." until it is there), Width, Depth
  and High with the unit in the field (the Import defaults: 8192 m x 8192 m, 800 m; High is the
  label of Import settings), Seed and "New seed". The focus starts on Generate, so Enter and
  Space generate; Escape is Cancel. In its first frames a sheet takes the focus back from a
  card that appears at the same time (the tutorial offer after the first Welcome). Generate runs `file.generate_heightmap` with the sheet's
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
(`sheet`, `target`, `kind`, `seed`, `size`, `high`, `thumb`, `discarding`, `saving`, `last`,
`saved` with `pixel_m`); the inspector adds `import_empty` and `generated`. UI script:
`tests/ui/generate_heightmap.jsonl` (tier A and B).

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
