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
- **Generate heightmap sheet**: Kind (Hills, Mountains, Ridged range, Dunes, Island) with a one
  line caption, a live shaded thumbnail ("Preview of the heightmap", computed on a worker),
  Width, Depth and Height (the Import defaults: 8192 m x 8192 m, 800 m), Seed and "New seed".
  Enter is Generate, Escape is Cancel. A new document asks "Discard changes?" first, as Import
  does.
- **Generated heightmap** (inspector section of every node of a generated chain): "<Kind>, seed
  <n>.", "New seed" (one undo step that sets every seed of the chain), "Save as heightmap..."
  and the Refine chips, which insert after the chain as they do after an Import node.
- **Save as heightmap...**: a 16-bit PNG of the chain's end (or of the last Refine node after it)
  at the final quality, normalised to the world's height range, at world / 8 m pixels (1024 px
  for the default world, 256 to 4096 px). Import of that file with the defaults gives the same
  world and the same Low and High.

## Kinds (existing nodes only)

| Kind | Chain |
|------|-------|
| Hills | Noise (fbm) |
| Ridged range | Noise (ridged) |
| Mountains | Noise (fbm, low) -> Landform (range) on `base` |
| Island | Noise (low) -> Landform (isle) on `base`; water level at 10 % of the height |
| Dunes | Noise (low) -> Wind and Sand |

Every chain node gets the seed `seed + index`. The document setting `generate.heightmap`
records the kind, the seed and the chain's node ids, so the inspector can show its section and
the Refine chips start at the chain's end. A new document also gets Palette Map and the height
and colour Outputs, so the 3D view shows the terrain with colour at once.

## Replace an Import node

"Generate heightmap" on an Import node removes that node and adds the chain at its place, in
one transaction (one undo step, "Generate heightmap"): the edges from the node's `height` and
`mask` outputs move to the chain's end, so Refine nodes and the height Output stay connected; a
free height Output is wired if there is none; the world size and height are set from the sheet.
The node is replaced, not bypassed: a bypassed Import node without a file only confuses, and
undo gives it back.

## Scripts

`file.generate_heightmap` (`kind`, optional `seed`, `width`, `depth`, `height`, `node`) and
`file.save_heightmap_to` (`path`) do the same without the sheets. Probe: `/panels/generate`
(`sheet`, `target`, `kind`, `seed`, `size`, `high`, `thumb`, `discarding`, `saving`, `last`,
`saved`); the inspector adds `import_empty` and `generated`. UI script:
`tests/ui/generate_heightmap.jsonl` (tier A and B).

## Screenshots (tier B, from `tests/ui/generate_heightmap.jsonl`)

- `generate-sheet-dark.png`, `generate-sheet-light.png`: the sheet, Mountains, seed 22465.
- `generate-mountains-dark.png`, `generate-mountains-light.png`: the new document in the 3D view
  with colour (Palette Map), the inspector's Generated heightmap section.
- `generate-mountains-refined-dark.png`: Hydraulic Erosion added with its Refine chip.
- `generate-reimported-dark.png`: the saved 16-bit PNG imported again: 1024 x 1024 px, 8 m
  pixels, 8192 m, Low 0 m, High 800 m, the same terrain.
- `generate-empty-import-dark.png`: an Import node without a file.

## Tutorial, lesson 2 (import-and-refine)

The guided tutorial was not committed while this work ran, so its lesson file is not changed
here. The change it needs: in `assets/tutorials/import-and-refine.json`, step `import`, the
alternative for a user without a height image. Text in ASD-STE100:

```json
{
  "id": "generate",
  "title": "No heightmap? Generate one",
  "body": [
    "If you do not have a height image, you can make one.",
    "Click Generate heightmap in the Import heightmap window.",
    "Select a kind, for example Mountains.",
    "Click New seed to get a different terrain.",
    "Click Generate."
  ],
  "target": {"label": "Generate heightmap", "role": "button"},
  "look_for": "Generate heightmap, at the bottom of the Import heightmap window.",
  "optional": true,
  "done_when": {"kind": "node_added", "type": "basic.noise"}
}
```

The later steps of the lesson use Refine and the 3D view; they work on a generated chain too,
but the steps "Set the size" and "Set the height" point at Import settings, which a generated
chain does not have. Their alternative for a generated chain: "Type a new value in Height in
the Generate heightmap window." `tests/ui/tutorial_lesson2.jsonl` then gets a branch that clicks
"Generate heightmap" in the browser, "Generate", and checks that the step is done.
