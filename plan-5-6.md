# Tasks 5 and 6: final rules (win over merge/result.json where they differ)
## 5. Combine
Base design: merge/result.json `d.design`, table merge/table.json. Corrections after the check:
1. A node that adds a new shape on its input (Landform, Profile Sweep, Point Stamp) is NOT a version of the same ground. Two such branches from one ground combine with Smooth max (Layer Stack), so both mountains stay. The half mix is only for nodes that change the ground (erosion, blur...).
2. A color with its own transparency (Plant Cover, Rock Scatter, Fragment Scatter) counts as a color with its own mask: Opacity 1, no mask wire. If it is the OLD source, the full color becomes Base and the partial color the layer above it.
3. Later-step walk: through Placement, Convert and Seamless Tile follow the input of the same kind and id as the output.
4. Feature Select "Height B" replaces by default (like River Channel Reference).
5. Shift while dropping always means Replace. The text "Shift: combine" is not used. When the drop replaces by default, the bar offers Combine.
6. In a lesson, a drop replaces only when the current step waits for a wire into that input; else it combines.
7. Evaluation tests need a lowest visible difference, not "more than zero". For Switch say that it keeps both and shows one.
8. New node Combine Masks (basic.combine_masks). Combine Paths and Combine Points: later.
9. Engine: empty slots of a many-wire input keep their number (part 1 of plan.md).
## 6. Image size
One value for the project: Width x Height in px. Shown (a) in the inspector of Landform and Noise as the first row "Image size", (b) in the World section with nothing selected, (c) in the Build tab in place of the fixed Resolution list (the list stays as presets in a menu). Range 16 to 262,144 px for each side. Caption: "<n> m for each pixel" and, on the nodes, "All nodes use this size."
Rule: world width in metres stays; depth = width * H/W; build resolution = W. One undo step. World Width/Depth in metres stay editable and change the metres for each pixel; a changed shape changes Height px. The document keeps the size (profiles today keep only the width). Preview resolution is separate and does not change. Large sizes show the time, memory and disk of the build plan before the build (exists).
Tests: 800x600, 8000x16000 (plan only), 1x aspect limits, old documents, imported heightmap (its shape is kept: a changed shape shows the present aspect notice), templates, lesson graphs, undo.
