# Tutorials and Import heightmap (M4 guide)

This folder shows the guided tutorial and the import of a heightmap. The text uses ASD-STE100
Simplified Technical English.

- `overview.png`: one sheet with the main screens.
- `lesson2.mp4`: a screen video of lesson 2, "Import a heightmap and refine it".
- `generate-heightmap.md`: the Generate heightmap command (for users without a height image).

![Overview](overview.png)

## Start a tutorial

1. Open Help in the menu bar.
2. Click Tutorials...
3. Find the lesson in the list.
4. Click Start, Resume or Start again.

You can also start a tutorial from the Welcome sheet (Help > Welcome). Click Start on the card
"Take the tutorial". At the first start, the card "New to Terrane?" also opens when you close
About Terrane. Click Start tutorial.

The tutorial card shows one step at a time. Do the step in the app. The card goes to the next
step when the step is complete. An accent outline and an arrow show the control to use. The
line "Look for:" also gives its name and its location.

- Click Skip step to go to the next step without the action.
- Click Back to do the previous step again.
- Click Close tutorial to stop. The app keeps your step. Click Resume to continue.
- Press F6 to move the keyboard focus to the card. Press Esc in the card to close it.

## Import a heightmap

1. Open File in the menu bar.
2. Click Import heightmap... (or press Ctrl+Shift+I).
3. Select your height image.
4. Click Import.
5. If a document is open, select New document or Add to this document.

You can also drag a height image onto the window. The app reads PNG (8-bit and 16-bit), TIFF,
EXR, JPEG, WebP, raw r16 and r32 files, and SVG.

After the import, the inspector shows Import settings for the Import node. Set Pixel size to
set the size of the terrain. Set Low and High to set the height range.

## Refine the surface

1. Click the Import node in the graph.
2. Find Refine in the inspector.
3. Click a chip to add its node after the Import node.

The chips are Blur, Surface Style, Hydraulic Erosion, Thermal Erosion and Palette Map. The app
puts each node at the correct position in the chain. A chip shows Added when its node is in
the graph. Press Ctrl+Z to remove the node again.

## Lessons

| Lesson | Time | Steps | Content |
|---|---|---|---|
| First terrain | About 7 min | 11 | Open a template, turn and zoom the view, change a value, add a node, undo, build. |
| Import a heightmap and refine it | About 9 min | 12 | Import a height image (or use the sample image), set the size and the height, add Blur, Hydraulic Erosion and Surface Style, change the colors, save, build. |
| Color and render | About 7 min | 10 | Choose a palette, change the display mode, turn the light off and on, add a camera, make a picture. |

The lesson files are in `assets/tutorials/`.

## Names that wait for approval

These rows of `docs/names.md` have the status *proposed*:

- **Tutorial review fixes**: step title "Find your picture"; condition kind `document_saved`;
  probe key `card_stop`; toast "Finish the open import first."
- **Generate heightmap, review fixes**: the field High of the Generate heightmap sheet; the
  preview states "Making preview..." and "No preview"; the toasts about removed wires and
  about an Import node with a height image; three node notes; the sidecar `<file>.png.json`;
  probe key `saved/pixel_m`; condition kind `node_missing`; four lesson 2 step texts.

All other names of the tutorial and of Import heightmap are approved.

## Known limits

- Pixel size changes the world of the full document. All nodes use the same world.
- Two sentences of lesson 2, step 1, have two instructions each.
- Lesson 2 does not show Thermal Erosion, Undo of a chip or Add to this document.
- The first view of an imported terrain can be grey for a short time. The color comes a little
  after the height.
- The app reads the facts of a file again for each new path. It keeps them only for the session.

## Tests

`tests/ui/import_heightmap.jsonl` and `tests/ui/tutorial_lesson1.jsonl`, `tutorial_lesson2.jsonl`,
`tutorial_lesson3.jsonl` run through the real UI in tier A and tier B:

```sh
TERRANE_CLI=target/debug/terrane tests/ui/_harness/run.sh --tier both \
    tests/ui/import_heightmap.jsonl tests/ui/tutorial_lesson1.jsonl \
    tests/ui/tutorial_lesson2.jsonl tests/ui/tutorial_lesson3.jsonl
```
