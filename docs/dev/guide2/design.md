# Guide 2: build a terrain from scratch, how nodes work, graph hints and the node guide (design)

Status: design only, no product code. Written 2026-12-24 for this request of the owner:
"can you add tutorial or suggestion tooltip how to build a terraine from scratch? which nodes
needs to be added, and how to connect them? detailed tutorial needed for how the nodes works".

Every new label is in section G with the status *proposed*. The owner approves them before the
merge (rule of `docs/names.md`). All user-facing text in this file follows ASD-STE100: short
sentences, one instruction per sentence, the imperative, sentence case.

The design has six parts:

- **A. Lesson 4, "Build a terrain from scratch".** From an empty document to a built terrain
  with erosion, water and color, in 24 steps.
- **B. Lesson 5, "How nodes work".** Ports, kinds, wires, masks, seeds, preview and build, the
  cache and the help, in 12 steps on a template.
- **C. Graph hints.** A "Start here" card on an empty graph, port tooltips with "Connect to:",
  "Add next" chips under a node with a free output, and the existing filtered list on a wire
  drop. One switch turns the hints off.
- **D. Node guide.** The existing Help > Node reference window grows into a guide: one page per
  node, with what it does, its ports, its main settings, its place in a chain, tips and an
  example. It is made from the node definitions, the chains table and `docs/nodes/*.md`.
- **E. Common chains.** One data file, `assets/guide/chains.json`, used by C and D. A test
  checks every entry against the node registry.
- **F. Files and lanes.** One small scaffold commit, then three build lanes with few shared
  files.

## 0. Today (facts this design builds on)

| Fact | Where |
|---|---|
| The tutorial engine runs lessons stored as JSON. A step has `id`, `title`, `body` (1 to 4 sentences, at most 20 words each), `target` + `look_for`, `done_when`, `skip_if`, `checkpoint` and one optional `button` (an action with arguments). The card always has Back, Next, Skip step and Close tutorial. | `crates/terrane-app-core/src/tutorial/lesson.rs`, `engine.rs`; `crates/panels/terrane-panel-sidebar/src/tutorial_card.rs` |
| A lesson has 6 to 12 steps (`lesson::STEPS`) and announces 5 to 10 minutes (`lesson::MINUTES`). The test of `tutorial/mod.rs` wants 20 to 30 minutes for all lessons. Lessons are built in with `include_str!` (`LESSON_FILES`). | `lesson.rs:19-21`, `mod.rs:26`, `mod.rs:84-101` |
| Condition kinds: `manual`, `document_opened`, `node_added`, `node_exists`, `node_missing`, `node_selected`, `param_changed`, `world_changed`, `document_saved`, `node_viewed`, `camera_moved`, `layer_is`, `layer_toggled`, `display_mode_is`, `tab_is`, `action_ran`, `build_finished`, `ui_shown`, `all`, `any`, `sequence`. There is **no condition on wires**: `Facts` has nodes, but no edges. | `condition.rs:36-100`, `condition.rs:131-174` |
| `document_opened` holds only when the new document has nodes, so it cannot detect File > New. `action_ran {"id": "file.new", "ok": true}` can. | `condition.rs:193-199` |
| Lesson targets: a label (role, pane), a pane, or the card of the first node of a type. A **port** cannot be a lesson target, but the graph registers each port in the HitRegistry as `in:<id>` and `out:<id>` (script target `{"node": 3, "port": "out:height"}`). | `lesson.rs:31-44`, `canvas.rs:2194` |
| File > New (`file.new`) opens `Document::new("Untitled")`: an empty graph, the default world. | `dispatch.rs:221-226`, `project/format.rs:275` |
| The graph: inputs are on the **left** edge of a card, outputs on the **right** edge. | `terrane-panel-graph/src/model.rs:27-29` |
| Port kinds: Height, Mask, Scalar, Vector2 ("Vector"), Color, Path, Points, Masks ("Mask set"). Colors: Height, Scalar and Vector share the height grey, Mask and Mask set green, Color orange, Path violet, Points amber. Shapes: circle (Height, Mask, Color), ring (Scalar), triangle (Vector), diamond (Path), square (Points), double ring (Mask set). The canvas shows a legend "Ports:" at the bottom left. | `terrane-core/src/data.rs:23`, `model.rs:127-166`, `terrane-ui-kit/src/tokens.rs:269-275`, `canvas.rs:1915` |
| Mask and Height connect to a Scalar input with no extra node. Other kinds that differ get a Convert node, which the graph inserts. A single input that has a wire gets the new wire in place of the old one. A variadic input takes many wires. A wire that makes a loop is refused. | `data.rs:70-79`, `ops.rs:147-175` |
| A wire dropped on empty canvas opens quick-add, **already filtered** to the nodes that fit the wire (`Pending::FromOutput`, `ops::addable`). The pick adds the node and the wire in one undo step (`ops::plan_add`). Part C.4 of the request is therefore done; C.4 below only ranks the common chains first. | `canvas.rs:946-960`, `quick_add.rs:81-93`, `ops.rs:405-445` |
| `ops::input_for` picks the input a dropped wire goes to: the primary input if it fits, else the first input of the same kind, else the first that fits with no Convert node. | `ops.rs:316-327` |
| Port tooltip today: "`<label>`: `<kind>` input" (or output). An empty graph shows "Press Tab or double-click to add a node". | `canvas.rs:1010-1068`, `canvas.rs:1961-1969` |
| Help > Node reference (`help.node_reference`) and F1 on a node (`graph.help`) open one window, made from the registry: a searchable list by category, and a page with the help text, inputs, outputs and parameters. | `terrane-panel-shell/src/help.rs` |
| `docs/nodes/<pack>.md` has one `## <Label>` section per node with an example picture block (`<!-- example: <type id> -->`). A test checks the picture link of every node. `assets/examples/<type id>.terrane` exists for 96 of the 96 product nodes. | `terrane-cli/src/cmd/examples.rs:421-435` |
| The node registry has 96 nodes in 20 packs (`terrane nodes`). | `crates/terrane-cli/src/cmd/nodes.rs` |
| The template Mountain Range is: Noise `height` -> Landform `base`; Landform -> Hydraulic Erosion -> Thermal Erosion -> Snow Cover (all `height` -> `height`); Snow Cover `height` -> Palette Map `value`; Hydraulic Erosion `flow` -> Palette Map `flow`; Snow Cover `height` -> Output (Write Height); Palette Map `color` -> Output (Write Color). Island and Coast puts Coastline Shaper and Water Bodies after the erosion and Water Tint after Palette Map (`water_depth`, `water_type`). | `assets/templates/mountain-range.terrane`, `island-and-coast.terrane` |
| The Refine chips of the Import node use the order Blur, Surface Style, Hydraulic Erosion, Thermal Erosion, Palette Map. `docs/nodes/erosion.md` says: use Hydraulic Erosion after the large landforms and before surface detail. | `docs/dev/m4/guide-and-import-design.md` B, `docs/nodes/erosion.md:37` |
| `graph.insert {type_id, pos?}` adds a node right of the selected node, with no wire. `graph.connect {edge}` needs node ids. | `action.rs:294`, `dispatch.rs:792-822` |
| The Water layer is off in a new view. With it on, the view draws the water depth of Water Bodies behind the viewed Output. | `view_tab.rs:178-203`, `docs/dev/m4/viewport-layers-design.md` 1.2 |
| The Output node writes one input; its parameter `port` (label "Write") picks Height, Mask, Color or Points. A new Output writes Height. | `terrane-pack-basic/src/output.rs:240-250` |
| `UiPrefs` has `theme`, `scale`, `reduce_motion`, `increase_contrast`, `accent`; no switch for hints. | `state/prefs.rs:63-73` |

### 0.1 Ports of the nodes in this design (from `terrane nodes`)

| Node | Type id | Inputs (kind, `?` = optional) | Outputs |
|---|---|---|---|
| Landform | `landform.landform` | `base` Height?, `silhouette` Path?, `profile_mask` Mask? | `height` Height, `mask` Mask, `distance` Scalar |
| Noise | `basic.noise` | none | `height` Height |
| Field Math | `basic.field_math` | `a` Height, `b` Scalar? | `height` Height |
| Layer Stack | `compose.layer_stack` | `base` Height?, `layers` Height (many), `layer_masks` Mask (many) | `height` Height, `coverage_0..7` Mask |
| Hydraulic Erosion | `erosion.hydraulic_erosion` | `height` Height, `hardness`, `rain`, `area`, `outlets`, `uplift` Mask?, `loose`, `bedrock` Height?, `masks` Mask set? | `height`, `flow` Mask, `flow_dir` Vector, `wear`, `deposit`, `sediment`, `soil_flow` Mask, `masks` |
| Thermal Erosion | `erosion.thermal_erosion` | `height` Height, `debris` Height?, `area`, `removal` Mask?, `masks`? | `height`, `debris` Height, `wear`, `soil_flow` Mask, `masks` |
| Water Bodies | `water.water_bodies` | `height` Height, `dam` Height?, `rain` Mask?, `lake_shapes` Path?, `flood_mask` Mask?, `masks`? | `height`, `water_surface`, `water_depth` Height, `water`, `lakes`, `sea`, `streams`, `fresh_water`, `flow` Mask, `water_type`, `shore_distance`, `lake_id` Scalar, `masks` |
| Palette Map | `color.palette_map` | `value` Scalar, `flow` Mask? | `color` Color |
| Water Tint | `color.water_tint` | `color` Color, `water_depth` Scalar, `water_type` Scalar? | `color` Color |
| Output | `basic.output` | `height` Height?, `mask` Mask?, `color` Color?, `points` Points?, `layers` Mask (many), `curves` Path (many) | `height`, `mask`, `color`, `points` |
| Slope | `datamaps.slope` | `height` Height | `mask` Mask, `slope` Scalar |

Parameters used by the lessons: Landform `kind` (Peak, Range, ...), `height`; Noise `amplitude`
(default 1500 m), `seed`; Layer Stack `layers` (one item per layer; item `mode` "Blend mode",
default Add); Water Bodies `sea` (World sea
level, Custom level, No sea), `sea_level`; Palette Map `mode` (Gradient, Natural mode); Output
`port` ("Write"); Thermal Erosion `iterations`.

## A. Lesson 4: "Build a terrain from scratch" (`assets/tutorials/from-scratch.json`)

### A.1 The chain it builds, and why

```
Landform --height--> Layer Stack (layers, slot 0)   Layer Stack --height--> Hydraulic Erosion
Noise ----height--> Layer Stack (layers, slot 1)   Hydraulic Erosion --height--> Thermal Erosion
                                           Thermal Erosion --height--> Water Bodies
Water Bodies --height--> Palette Map (value)      Hydraulic Erosion --flow--> Palette Map (flow)
Palette Map --color--> Water Tint (color)         Water Bodies --water_depth / water_type--> Water Tint
Water Bodies --height--> Output (Write Height)    Water Tint --color--> Output (Write Color)
```

- **Landform first.** It gives one clear shape (a peak, a range, an isle) at a known place and
  size, and a footprint mask. Noise alone gives the same texture everywhere and no main form.
  The templates also start from a Landform.
- **Noise second, put on the Landform with Layer Stack.** Both wires go into the one `layers`
  input: one input can take many wires, and each wire is one more layer (the first wire is the
  bottom layer). Each layer has its own blend mode; the default is Add, so the result is the
  landform with the hills added. Layer Stack is the node that takes the outputs of many nodes
  into one input, so the lesson teaches it in place of Field Math (owner request). Field Math
  stays the way to combine exactly two inputs (lesson 5 and the Node guide say so; Landform's
  own `base` input is a third way, used in the templates).
- **Hydraulic Erosion, then Thermal Erosion.** Water cuts the valleys first; then loose rock
  slides until the slopes are stable. This is the order of the templates, of the Refine chips and
  of `docs/nodes/erosion.md`.
- **Water Bodies after the erosion**, so the lakes and the sea fill the final ground.
- **Palette Map from the final height, with the erosion flow**, then **Water Tint** for the water
  colors. Two **Output** nodes: one writes the height, one writes the color.

### A.2 Engine changes this lesson needs

1. **Limits.** `lesson::STEPS` becomes `6..=24` and `lesson::MINUTES` becomes `5..=15`. The test
   in `tutorial/mod.rs` wants 40 to 55 minutes for the five lessons (7 + 9 + 7 + 15 + 10 = 48).
2. **New condition `edge_added`** (wires are what this lesson teaches):
   `{"kind": "edge_added", "from": {"type": "<type id>", "port": "<output id>"}, "to": {"type": "<type id>", "port": "<input id>"}}`.
   It holds when more wires match than at the baseline; without a baseline (resume) when one
   matches. `Facts` gets `edges: Vec<EdgeFact>` (from type, from port, to type, to port), built in
   `FactsBuilder::refresh_nodes` from the same cached document scan as the nodes. A wire through
   an inserted Convert node does not count (the lesson wires never need one). Validation checks
   that both types exist, that `from.port` is an output and `to.port` an input of them, and that
   the kinds connect with no Convert node (`PortKind::connect_to` is not `NeedsConvert`).
3. **New condition `param_is`**: `{"kind": "param_is", "type": "...", "param": "...", "value": <JSON>}`.
   It holds when a node of the type has this value. `value` is the plain value (`"custom"`,
   `"color"`, `200.0`, `true`), compared with the `v` of the stored parameter. A parameter that the
   node does not store has its default from the spec: the facts builder fills the default for
   every watched parameter. Validation checks the type, the parameter and, for an Enum, that the
   value is one of its option ids. `Condition::watched_params` lists `param_is` too.
4. **Port targets.** `LessonTarget::NodeType` gets an optional `port` (`"in:a"`, `"out:height"`,
   the HitRegistry name): `{"node_type": "basic.field_math", "port": "in:a"}`. The spotlight
   outlines the port of the first node of the type. Validation checks the port id against the
   spec. `look_for` names it in words.
5. **New hidden action `graph.connect_types`** (the step button "Do it for me"): arguments
   `from {type, port}`, `to {type, port}`, optional `add_to` (default false). It connects the
   first (lowest id) node of each type, in one undo step. With `add_to` and no node of the `to`
   type, it adds one 240 px right of the `from` node and wires it, in the same undo step. It
   refuses a missing type, a loop and kinds that need a Convert node, with a short sentence. Why:
   a keyboard or screen-reader user cannot drag a wire. With this button every wire step can be
   done without a pointer. The other steps already have a keyboard way (Tab quick-add, the
   inspector, menus, shortcuts).

### A.3 The steps (24 steps, about 15 minutes)

Notation: **T** target, **L** look_for, **D** done_when, **S** skip_if, **B** button, **C**
checkpoint. Node names in bodies are the approved labels; port names are the port labels that
the graph shows. Each body sentence has at most 20 words.

1. `new-document`, "Start an empty document". C.
   Body: "Open the File menu in the menu bar." / "Click New." / "If the app asks, save or discard your changes." / "The graph is empty now."
   D `{"kind": "action_ran", "id": "file.new", "ok": true}`.
2. `add-landform`, "Add a Landform node".
   Body: "Put the pointer on the graph." / "Press Tab to find a node." / "Type Landform and press Enter." / "A Landform makes one large shape, such as a peak or a range."
   T `{"pane": "editor"}`; L "The graph, below the 3D view."; D `node_added landform.landform`;
   S `node_exists landform.landform`; B "Do it for me" -> `graph.insert {"type_id": "landform.landform"}`.
3. `view-landform`, "View the Landform".
   Body: "Double-click the Landform node." / "The 3D view shows the result of the node that you view." / "A new node has its default values."
   T `{"node_type": "landform.landform"}`; L "The Landform node, in the graph."; D `node_viewed landform.landform`.
4. `landform-kind`, "Change the kind".
   Body: "Click the Landform node." / "In the inspector, set Kind to Range." / "Look at the 3D view."
   T `{"label": "Kind", "pane": "inspector"}`; L "Kind, at the top of the inspector."; D `param_changed landform.landform kind`.
5. `add-noise`, "Add a Noise node".
   Body: "Put the pointer on an empty part of the graph." / "Press Tab, type Noise and press Enter." / "Noise makes hills of many sizes."
   T `{"pane": "editor"}`; L "The graph, below the 3D view."; D `node_added basic.noise`;
   S `node_exists basic.noise`; B "Do it for me" -> `graph.insert {"type_id": "basic.noise"}`.
6. `noise-amplitude`, "Make the hills lower".
   Body: "Click the Noise node." / "Set Amplitude to about 300 m." / "Amplitude is the largest possible height of the noise. The real height difference is usually smaller."
   T `{"label": "Amplitude", "role": "slider", "pane": "inspector"}`; L "Amplitude, in the inspector."; D `param_changed basic.noise amplitude`.
7. `add-layer-stack`, "Add a Layer Stack node".
   Body: "Press Tab on an empty part of the graph." / "Type Layer Stack and press Enter." / "Layer Stack puts many shapes together, one layer on top of the other."
   T `{"pane": "editor"}`; L "The graph, below the 3D view."; D `node_added compose.layer_stack`;
   S `node_exists compose.layer_stack`; B "Do it for me" -> `graph.insert {"type_id": "compose.layer_stack"}`.
8. `wire-landform`, "Connect the Landform".
   Body: "Outputs are on the right side of a node, inputs on the left." / "Drag from Height on the right of Landform." / "Release the wire on Layers on the left of Layer Stack." / "The first wire is the bottom layer."
   T `{"node_type": "landform.landform", "port": "out:height"}`; L "Height, on the right side of the Landform node."
   D `edge_added landform.landform:height -> compose.layer_stack:layers`;
   B "Do it for me" -> `graph.connect_types {"from": {"type": "landform.landform", "port": "height"}, "to": {"type": "compose.layer_stack", "port": "layers"}}`.
9. `wire-noise`, "Connect the Noise".
   Body: "Drag from Height on the right of Noise." / "Release the wire on the same Layers input of Layer Stack." / "One input can take many wires." / "Each wire is one more layer."
   T `{"node_type": "compose.layer_stack", "port": "in:layers"}`; L "Layers, on the left side of the Layer Stack node."
   D `edge_added basic.noise:height -> compose.layer_stack:layers` (it counts the wires of this pair
   against the baseline, so the Landform wire already in `layers` does not count, and a second
   wire into the same input does); B "Do it for me" (same action, Noise `height` to Layer Stack
   `layers`). Into a variadic input, `graph.connect_types` and a drag on the graph both add the
   wire in the slot after the last one; the first wire stays.
10. `view-stack`, "View the layers". C.
    Body: "Double-click the Layer Stack node." / "The view shows the range with the hills added." / "In the inspector, each layer has a blend mode, and Add is the default." / "Max and Smooth max are other blend modes."
    T `{"node_type": "compose.layer_stack"}`; L "The Layer Stack node, in the graph."; D `node_viewed compose.layer_stack`.
    The inspector shows one row per wired layer ("Layer 1", "Layer 2", each with its blend menu),
    also while the stored layer list is shorter: a missing item uses the item defaults.
11. `hydraulic`, "Add water erosion".
    Body: "Drag from Height on the right of Layer Stack to an empty place." / "A list of nodes that fit the wire opens." / "Type Hydraulic and press Enter." / "Hydraulic Erosion cuts valleys where water runs."
    T `{"node_type": "compose.layer_stack", "port": "out:height"}`; L "Height, on the right side of the Layer Stack node."
    D `edge_added compose.layer_stack:height -> erosion.hydraulic_erosion:height`;
    B "Do it for me" -> `graph.connect_types {..., "add_to": true}`.
12. `thermal`, "Add rock slides".
    Body: "Drag from Height of Hydraulic Erosion to an empty place." / "Type Thermal and press Enter." / "Thermal Erosion lets loose rock slide until the slopes are stable." / "Use it after Hydraulic Erosion."
    T `{"node_type": "erosion.hydraulic_erosion", "port": "out:height"}`; L "Height, on the right side of the Hydraulic Erosion node."
    D `edge_added erosion.hydraulic_erosion:height -> erosion.thermal_erosion:height`; B "Do it for me" (`add_to`).
13. `water-bodies`, "Add water". C.
    Body: "Drag from Height of Thermal Erosion to an empty place." / "Type Water Bodies and press Enter." / "Water Bodies fills hollows with lakes and low ground at the edge with sea."
    T `{"node_type": "erosion.thermal_erosion", "port": "out:height"}`; L "Height, on the right side of the Thermal Erosion node."
    D `edge_added erosion.thermal_erosion:height -> water.water_bodies:height`; B "Do it for me" (`add_to`).
14. `sea-level`, "Raise the sea".
    Body: "Click the Water Bodies node." / "Set Sea to Custom level." / "Drag the Sea level slider up until low ground is under water."
    T `{"label": "Sea", "pane": "inspector"}`; L "Sea, in the inspector."
    D `sequence [param_is water.water_bodies sea "custom", param_changed water.water_bodies sea_level]`.
15. `palette-map`, "Add color".
    Body: "Drag from Height of Water Bodies to an empty place." / "Type Palette Map and press Enter." / "Palette Map turns heights into colors."
    T `{"node_type": "water.water_bodies", "port": "out:height"}`; L "Height, on the right side of the Water Bodies node."
    D `edge_added water.water_bodies:height -> color.palette_map:value`; B "Do it for me" (`add_to`).
16. `natural-colors`, "Use natural colors".
    Body: "Drag from Flow of Hydraulic Erosion to Flow of Palette Map." / "Click Palette Map and set Mode to Natural mode." / "Natural mode colors rock, grass, snow and stream beds."
    T `{"node_type": "color.palette_map", "port": "in:flow"}`; L "Flow, on the left side of the Palette Map node."
    D `all [edge_added erosion.hydraulic_erosion:flow -> color.palette_map:flow, param_is color.palette_map mode "natural"]`.
17. `water-tint`, "Color the water".
    Body: "Drag from Color of Palette Map to an empty place." / "Type Water Tint and press Enter." / "Water Tint colors rivers, lakes and the sea."
    T `{"node_type": "color.palette_map", "port": "out:color"}`; L "Color, on the right side of the Palette Map node."
    D `edge_added color.palette_map:color -> color.water_tint:color`; B "Do it for me" (`add_to`).
18. `water-depth`, "Connect the water depth".
    Body: "Drag from Water depth of Water Bodies to Water Depth of Water Tint." / "Drag from Water type of Water Bodies to Water Type of Water Tint." / "One output can send data to many inputs."
    T `{"node_type": "color.water_tint", "port": "in:water_depth"}`; L "Water Depth, on the left side of the Water Tint node."
    D `all [edge_added water.water_bodies:water_depth -> color.water_tint:water_depth, edge_added water.water_bodies:water_type -> color.water_tint:water_type]`.
19. `height-output`, "Mark the height for the build". C.
    Body: "Drag from Height of Water Bodies to an empty place." / "Type Output and press Enter." / "Build writes a file for each Output node."
    T `{"node_type": "water.water_bodies", "port": "out:height"}`; L "Height, on the right side of the Water Bodies node."
    D `edge_added water.water_bodies:height -> basic.output:height`; B "Do it for me" (`add_to`).
20. `color-output`, "Mark the color for the build".
    Body: "Drag from Color of Water Tint to an empty place." / "Type Output and press Enter." / "In the inspector, set Write to Color." / "Set Name to color."
    T `{"node_type": "color.water_tint", "port": "out:color"}`; L "Color, on the right side of the Water Tint node."
    D `all [edge_added color.water_tint:color -> basic.output:color, param_is basic.output port "color", param_is basic.output name "color"]`.
21. `view-output`, "View the result".
    Body: "Double-click the Output node with the height." / "The view shows the height with the color of the other Output."
    T `{"node_type": "basic.output"}`; L "An Output node, at the right end of the graph."; D `node_viewed basic.output`.
22. `water-layer`, "Show the water".
    Body: "Click Layers in the view header." / "Click Water to turn the water layer on." / "You can also press Alt+4 on the 3D view."
    T `{"label": "Layers", "pane": "viewport"}`; L "Layers, at the top of the 3D view."; D `layer_is water on`.
23. `save`, "Save your terrain".
    Body: "Press Ctrl+S." / "Type a name and click Save."
    D `document_saved`.
24. `build`, "Build the terrain".
    Body: "Click Build in the toolbar." / "Wait until the build is complete." / "Click Finish to end the lesson."
    T `{"label": "Build", "role": "button", "pane": "toolbar"}`; L "Build, at the right end of the toolbar."; D `build_finished`.

Lane LESSONS checks each word and key against the app when it writes the file: the Alt+4 key
of the Water layer (the layer order is Shape, Color, Light, Water, ...), the inspector label of
Water Bodies `sea` ("Sea") and of the Output `port` ("Write"), and the role names. A step whose
target the card cannot find still runs; the card then says "It is not on the screen now."

Summary of the lesson: "Make a terrain from an empty graph." / "Add nodes, connect them, add
erosion, water and color, and build it."

### A.4 UI script `tests/ui/tutorial_lesson4.jsonl`

Like `tutorial_lesson1.jsonl`: start the lesson with `help.start_lesson {"lesson": "from-scratch"}`,
do each step the way its card says (Tab and typing for the add steps, `drag` from
`{"node": N, "port": "out:height"}` to `{"node": M, "port": "in:layers"}` for the wires, a drag to
`{"pane": "editor", "uv": [0.8, 0.6]}` for a drop on empty canvas), and assert
`/panels/tutorial/step` and `/panels/tutorial/met` after each one. Node ids are known: a new
document starts at id 0 (Landform 0, Noise 1, Layer Stack 2). Some steps use "Do it for me"
instead, to test the button. Steps 8 and 9 drag both wires into the one `in:layers` port of
Layer Stack and assert two wires; then an undo and `graph.connect_types` add the second wire
again, and the script asserts two wires once more (the first one stays). Step 10 waits for the
inspector row "Layer 2 blend". Save into the run folder with `file.save_to`. Screenshots at
steps 9 and 10 (two wires into one Layers input), 16, 21 and 24, in the dark and the light
theme. Tier A and tier B, through `tests/ui/_harness/run.sh`.

## B. Lesson 5: "How nodes work" (`assets/tutorials/how-nodes-work.json`)

12 steps, about 10 minutes, on the template Mountain Range (it has every part the lesson shows).

1. `open`, "Open a template". C. Body: "Click Templates in the sidebar." / "Double-click Mountain Range."
   T `{"label": "Templates", "role": "tab"}`; D `document_opened "Mountain Range"`; S `node_exists landform.landform`.
2. `sides`, "Inputs and outputs".
   Body: "Inputs are on the left side of a node." / "Outputs are on the right side." / "A wire takes data from an output to an input." / "Data goes from left to right."
   T `{"node_type": "landform.landform", "port": "in:base"}`; L "Base, on the left side of the Landform node."; D `manual`.
3. `kinds`, "Kinds of data".
   Body: "The color and shape of a port show its kind of data." / "Put the pointer on a port to see its kind." / "The list at the bottom left of the graph shows the main kinds."
   T `{"pane": "editor"}`; L "The graph, below the 3D view."; D `manual`.
   (Kinds, as the hint card and the Node guide say them: Height, heights in metres; Mask, a value
   from 0 to 1, white is 1 and black is 0; Scalar, one number; Vector, a direction; Color; Path,
   lines such as roads and rivers; Points, such as trees and rocks; Mask set, many named masks.)
4. `flow`, "Follow the data".
   Body: "Double-click the Noise node." / "Then double-click the Landform node." / "The view shows the data at each point of the chain."
   T `{"node_type": "basic.noise"}`; D `sequence [node_viewed basic.noise, node_viewed landform.landform]`.
5. `many-wires`, "One output, many wires".
   Body: "Drag from Height of Landform to an empty place." / "Type Slope and press Enter." / "Landform now sends its height to two nodes." / "Field Math combines exactly two inputs, and Layer Stack combines many."
   T `{"node_type": "landform.landform", "port": "out:height"}`; D `edge_added landform.landform:height -> datamaps.slope:height`; B "Do it for me" (`add_to`).
6. `mask`, "Read a mask".
   Body: "Double-click the Slope node." / "A mask has a value from 0 to 1 at each point." / "White is 1: here, steep ground." / "Black is 0: here, flat ground."
   T `{"node_type": "datamaps.slope"}`; D `node_viewed datamaps.slope`.
7. `mask-use`, "Use a mask".
   Body: "Drag from Mask of Slope to Area of Thermal Erosion." / "Thermal Erosion now works only where the mask is white." / "An input takes one wire. A second wire adds a node that combines both." / "Layers of Layer Stack is an input that takes many wires."
   T `{"node_type": "erosion.thermal_erosion", "port": "in:area"}`; D `edge_added datamaps.slope:mask -> erosion.thermal_erosion:area`; B "Do it for me".
8. `seed`, "Change a seed".
   Body: "Click the Noise node." / "Change Seed in the inspector." / "The same seed always gives the same terrain, on each computer."
   T `{"label": "Seed", "pane": "inspector"}`; D `param_changed basic.noise seed`.
9. `output`, "Viewed node and Output".
   Body: "Double-click the Output node with the height." / "The view shows what the build writes." / "A node that you view is not written by the build."
   T `{"node_type": "basic.output"}`; D `node_viewed basic.output`.
10. `resolution`, "Preview and build".
    Body: "The 3D view uses a low resolution to stay fast." / "Build uses the full resolution." / "Click Build at the top of the inspector to see the size."
    T `{"label": "Build", "role": "segment", "pane": "inspector"}`; D `tab_is inspector build`.
11. `cache`, "Only changed nodes run".
    Body: "Click Thermal Erosion." / "Drag the Iterations slider." / "Only this node and the nodes after it run again." / "The nodes before it keep their result."
    T `{"label": "Iterations", "role": "slider", "pane": "inspector"}`; D `param_changed erosion.thermal_erosion iterations`.
12. `help`, "Read the help of a node".
    Body: "Select a node and press F1." / "The Node guide shows what the node does and how to connect it." / "Click Finish to end the lesson."
    D `action_ran graph.help`.

Summary: "Learn how ports, wires, masks and seeds work." / "Learn what the preview and the build do."

Script `tests/ui/tutorial_lesson5.jsonl` in the same way as A.4, plus a hover on a port and an
assert that the tooltip text has "Connect to:" (C.2).

## C. Graph hints

All four live in the graph panel crate. A new module `crates/panels/terrane-panel-graph/src/hints.rs`
holds the texts and the pure logic (what to suggest); `canvas.rs` only calls it. One switch turns
them off: **Help > Graph hints** (a check mark item, action `help.graph_hints`, pref
`ui.graph_hints`, default **on**; a missing key in an old prefs file also reads as on). With hints
off the graph is as it is today.

### C.1 "Start here" card (empty graph)

When the graph has no nodes and no quick-add is open, the canvas shows a card in its centre, in
place of the text "Press Tab or double-click to add a node":

- Title "Start here".
- Text "Add a first node to make a shape." / "Or press Tab to find any node."
- Buttons: **Add Landform** (default button), **Add Noise**, **Start the lesson** (runs
  `help.start_lesson {"lesson": "from-scratch"}`).

A node button runs `ops::plan_add(type, canvas centre, Pending::None)`: one undo step, the node is
selected. Real egui buttons in an `egui::Area` over the canvas: keyboard focus with Tab, AccessKit
names, 44 pt high, on the 8 pt grid (card padding 16, gap 8), theme tokens for light and dark.
The card is a HitRegistry popover "Start here" (scripts and the tutorial can find it).

### C.2 Port tooltip: kind, what it carries, "Connect to:"

`GraphPanel::tooltip` gets its text from `hints::port_tooltip(spec, side, port, kind, chains)`:

```
Height output. Heights in metres.
Connect to: Hydraulic Erosion, Field Math, Slope.
```

- Line 1: "`<port label>` input." or "... output.", then one sentence for the kind (G.2).
- For an input, a second sentence when it applies: "Optional." / "Takes many wires." /
  "Takes one wire." / "Takes Height and Mask wires too." (a Scalar input).
- Line 2, only with hints on: for an output "Connect to: <labels>."; for an input "Connect from:
  <labels>." At most 3 labels, from the chains table (E) for this node type and port, in file
  order. No line when the table has no entry.

The first line stays when hints are off (it is what the tooltip says today, in full sentences).

### C.3 "Add next" chips

> Changed on 2026-12-28. The chips are now one of the groups of suggestions under the selected
> card: "Connect from:", "Add next:", "Connect to:", or "Open Build tab" for an Output with a
> wire. The rules are in `terrane_app_core::wiring` (`Wiring::suggestions`), the layout in
> `suggest_area.rs` and the drawing in `canvas/suggest.rs` of the graph panel. The area is
> directly under the card and covers no other card: a row, or a column when a row has no place,
> or fewer groups and chips. Each node type has a next step (the defaults of the chains table).
> Dotted wires show the "Connect" suggestions. While a lesson runs, only "Add next:" shows, as
> written below.
>
> The first line of the area can be "Missing: <inputs>." with a button that adds the missing
> nodes (`canvas/missing.rs`). It belongs to Settings > Appearance > Add missing nodes, not to
> the hints, and it is the last thing that the area leaves out. While the graph has no Output,
> the last "Add next" chip is Output.

When hints are on, one node is selected, its first output has no wire, and the chains table has
entries for that output, a row of chips is drawn under its card: "Add next:" then up to 3 chips
with node labels ("Hydraulic Erosion", "Thermal Erosion", "Palette Map").

- A click runs a new `ops::plan_add_to(g, reg, type, pos, from, to_port)`: it adds the node
  240 px right of the selected node and connects `from` to the chain's input `to_port`, in one undo
  step (`plan_add` picks the input itself; the chain entry names it, so the wire goes where the
  table says). The new node is selected, so its own chips show next: a chain can be built with
  clicks only.
- The chips are egui buttons in screen space (they do not scale with the zoom), 28 pt high on a
  44 pt row, hidden below the zoom where card titles are drawn and while a gesture runs. AccessKit
  name "Add next: <label>". Keyboard: the chips are in the Tab order of the graph pane, and the
  same entries are in the card's context menu, in a submenu "Add next". The graph card menu has
  no key today; lane GRAPH adds the Menu key and Shift+F10 on the selected card, as the inspector
  thumbnails have (`node_tab.rs:996`).
- HitRegistry role button, label "Add next: <label>", pane `editor` (UI scripts and lessons).

### C.4 Wire drop on empty canvas

Already done: the list opens filtered to nodes that fit the wire, and the pick adds the node and
the wire in one undo step. Only one change: `quick_add::candidates` puts the chains-table
entries for the wire's port first (in file order) when the query is empty. When the user types,
the ranking is as today. In the quick-add list, **F1** opens the Node guide on the highlighted
node (D.3).

### C.5 Probe

> Added on 2026-12-28: `chips_place`, `connect`, `connect_chips` and `ghosts`; see
> `docs/names.md`, "Suggestions under the selected node".

`/panels/graph/hints`: `{"on": bool, "start_card": bool, "chips": [type ids], "tooltip": text or null}`.

## D. Node guide

### D.1 One window, not two

Help > Node reference already lists every node from the registry and opens with F1. The guide
**grows that window**; a second window would show the same nodes twice. The window keeps its
action ids (`help.node_reference`, `graph.help`) and its pane name. Its label becomes "Node
guide" (proposed in G; if the owner says no, it stays "Node reference" and only the content
changes).

### D.2 A page

Made by a pure function `guide::pages::page(spec, chains, docs) -> GuidePage` in
`terrane-app-core`, drawn by `help.rs`:

1. **Title** (node label), the pack and category, and a button **Open example** when
   `assets/examples/<type id>.terrane` is there (found like the templates folder:
   `$TERRANE_ASSETS/examples`, else the first `assets/examples` above the program). It runs
   `file.open_path` (the app asks to save changes first).
2. **What it does**: the `help` text of the node definition (2 to 4 sentences).
3. **Inputs** and **Outputs**: for each port, the port marker (same shape and color as in the
   graph), the label, the kind word, and for an input "required" or "optional" and "one wire" or
   "many wires". Below, the kind sentence of G.2.
4. **Main settings**: the first 6 parameters of the spec that are visible by default, with their
   help text. A disclosure **All settings** shows the rest (the list of today).
5. **In a chain**: "Comes after: <labels>." and "Goes before: <labels>.", from the chains table.
   Each label is a link that opens that node's page. "No common chain." when there is none.
6. **Tips**: the text between `<!-- guide-tips -->` and `<!-- /guide-tips -->` in the node's
   section of `docs/nodes/<pack>.md`, when there is one (1 to 4 sentences, ASD-STE100). Lane
   GUIDE writes tips for the 15 nodes of lessons 4 and 5 and of the chains table head; the other
   nodes get tips later.

The list on the left has the headings of the Nodes tab (since version 1.1.3 the function groups,
for example "Make ground", in its order), with its search, search words and Filter button. (Review: grouped by pack it showed pack ids
such as "aeolian", which the sidebar does not use.)

### D.3 Ways to open it

- Help > Node guide; F1 on a selected node (today).
- A "?" icon button (Icon::Help, AccessKit "Node guide for <label>") in the header of the
  inspector Node tab.
- A "?" icon button in the help card of the sidebar Nodes tab, for the row under the cursor.
- F1 in the quick-add list (C.4).

The three new ways open the window on a given type: `help.node_reference` gets an optional
argument `type_id` (`Action::NodeReference(Option<String>)`).

### D.4 Source and sync

Loaded at run time from data built into the program: the registry (specs), `chains.json` and
the 20 pages `docs/nodes/*.md` with `include_str!`, parsed once. No build script. Tests in
`guide/pages.rs`:

- every registered node type has a `## <label>` section in `docs/nodes/<pack>.md`;
- every page builds, with a non-empty "What it does";
- each tips block passes the ASD checks of the lessons (1 to 4 sentences, at most 20 words, a
  final period);
- every node of the chains table has a page.

## E. Common chains (`assets/guide/chains.json`)

```json
{
  "version": 1,
  "chains": [
    {"from": {"type": "landform.landform", "port": "height"},
     "to": {"type": "erosion.hydraulic_erosion", "port": "height"},
     "why": "Water cuts valleys into the shape."}
  ]
}
```

- Order is meaning: the first entries for a port are the first suggestions (C.2, C.3, C.4).
- `why` is one ASD sentence (at most 20 words, a final period). The Node guide shows it on hover
  of a "Comes after" or "Goes before" link.
- Loaded by `terrane_app_core::guide::chains` (`include_str!`), with `Chains::from(type, port)`
  and `Chains::to(type, port)`.
- Test `every_chain_fits_the_registry` (in `guide/chains.rs`): both types are registered, `from.port`
  is an output, `to.port` an input, the kinds connect with no Convert node, no entry is there
  twice, `why` passes the ASD checks. Test `the_lesson_chain_is_in_the_table`: every wire of
  lesson 4 is an entry.

First content (lane GRAPH completes it; every row uses real port ids from 0.1 and `terrane nodes`):

| From (type:port) | To (type:port) |
|---|---|
| landform.landform:height | erosion.hydraulic_erosion:height; basic.field_math:a; surface.surface_style:height; datamaps.slope:height; compose.layer_stack:layers |
| landform.landform:mask | basic.mask_blend:mask |
| basic.noise:height | landform.landform:base; basic.field_math:b; erosion.hydraulic_erosion:height; basic.remap:height; compose.layer_stack:layers |
| basic.field_math:height | erosion.hydraulic_erosion:height; basic.blur:height |
| basic.mask_blend:height | erosion.hydraulic_erosion:height |
| compose.layer_stack:height | erosion.hydraulic_erosion:height |
| import.import:height | basic.blur:height; erosion.hydraulic_erosion:height |
| basic.blur:height | surface.surface_style:height; erosion.hydraulic_erosion:height |
| surface.surface_style:height | erosion.hydraulic_erosion:height |
| erosion.hydraulic_erosion:height | erosion.thermal_erosion:height; water.coastline_shaper:height; water.water_bodies:height |
| erosion.hydraulic_erosion:flow | color.palette_map:flow |
| erosion.hydraulic_erosion:sediment | datamaps.soil_cover:sediment |
| erosion.thermal_erosion:height | water.water_bodies:height; aeolian.snow_cover:height; life.plant_cover:height; basic.output:height |
| water.coastline_shaper:height | water.water_bodies:height |
| water.water_bodies:height | color.palette_map:value; basic.output:height |
| water.water_bodies:water_depth | color.water_tint:water_depth |
| water.water_bodies:water_type | color.water_tint:water_type |
| aeolian.snow_cover:height | color.palette_map:value; basic.output:height |
| color.palette_map:color | color.water_tint:color; basic.output:color; render.light_bake:color |
| color.water_tint:color | basic.output:color |
| datamaps.slope:mask | erosion.thermal_erosion:area; basic.mask_blend:mask |
| basic.band_select:mask | basic.mask_blend:mask |
| paint.paint_mask:mask | basic.mask_blend:mask; erosion.hydraulic_erosion:area |
| path.path:path | path.region_mask:path; route.route_grade:route; water.river_channel:guide |
| path.region_mask:mask | basic.mask_blend:mask |
| life.plant_cover:points | basic.output:points |

## F. Files and lanes

### F.1 Commit S: scaffold (first, small, then frozen)

Made first, on its own, by the coordinator or by the first lane; the two other lanes start from
it. It holds every change to files that more than one lane needs:

| File | Change in S |
|---|---|
| `crates/terrane-app-core/src/action.rs` | `help.graph_hints` (toggle, Help menu), hidden `graph.connect_types` (arguments of A.2.5), `help.node_reference` with an optional `type_id` |
| `crates/terrane-app-core/src/dispatch.rs` | the `help.graph_hints` flip of the pref; the `graph.connect_types` handler (with its unit test) |
| `crates/terrane-app-core/src/menus.rs` | Help > Graph hints with its check mark, after Tutorials... |
| `crates/terrane-app-core/src/state/prefs.rs` | `UiPrefs::graph_hints: bool`, serde default `true` |
| `crates/terrane-app-core/src/lib.rs`, `src/guide/mod.rs` | `pub mod guide;` with `pub mod chains; pub mod pages;` and two stub files with their `//!` header |
| `assets/guide/chains.json` | the file with the lesson 4 wires only (lane GRAPH adds the rest) |
| `docs/names.md`, `crates/terrane-nodes/tests/names.rs` | the rows of G, one row per lane, and their `Target::App` entries in `OPTION_TARGETS` |

### F.2 Lane LESSONS (A, B)

| Files | |
|---|---|
| new | `assets/tutorials/from-scratch.json`, `assets/tutorials/how-nodes-work.json`, `tests/ui/tutorial_lesson4.jsonl`, `tests/ui/tutorial_lesson5.jsonl` |
| changed | `crates/terrane-app-core/src/tutorial/condition.rs` (`edge_added`, `param_is`, `Facts::edges`), `lesson.rs` (limits, port target, validation), `mod.rs` (`LESSON_FILES` + 2, the minutes test) |
| changed | `crates/panels/terrane-panel-sidebar/src/tutorial_facts.rs` (edges, defaults of watched parameters, port targets), `tutorial_card.rs` (spotlight on a port), `welcome.rs` (caption "Five lessons, about n min.") |
| tests | unit tests of the two kinds and the port target; `every_lesson_file_is_valid...` with five lessons; the two UI scripts in tier A and B |

### F.3 Lane GRAPH (C, E)

| Files | |
|---|---|
| new | `crates/panels/terrane-panel-graph/src/hints.rs`, `crates/panels/terrane-panel-graph/tests/graph_hints.rs` (kittest: card, chips, tooltip, light and dark), `tests/ui/graph_hints.jsonl` |
| changed | `crates/panels/terrane-panel-graph/src/canvas.rs` (call sites: card, tooltip, chips, "Add next" submenu, probe), `ops.rs` (`plan_add_to`), `quick_add.rs` (chains first, F1), `lib.rs` (`pub mod hints;`) |
| owns | `assets/guide/chains.json` (after S), `crates/terrane-app-core/src/guide/chains.rs` |

### F.4 Lane GUIDE (D)

| Files | |
|---|---|
| new | `tests/ui/node_guide.jsonl` |
| owns | `crates/terrane-app-core/src/guide/pages.rs` |
| changed | `crates/panels/terrane-panel-shell/src/help.rs` (page, pack groups, Open example, `type_id`), `crates/panels/terrane-panel-shell/tests/shell_windows.rs`, `crates/panels/terrane-panel-inspector/src/node_tab.rs` ("?" button), `crates/panels/terrane-panel-sidebar/src/nodes_tab.rs` ("?" in the help card), `docs/nodes/*.md` (tips blocks only) |

### F.5 Shared files and who owns them

| File | Owner | Others |
|---|---|---|
| everything in F.1 | commit S | no lane edits it after S; a lane that needs a change there asks the coordinator |
| `docs/names.md` | commit S | each lane may edit only its own row of G (one line each) |
| `assets/guide/chains.json`, `guide/chains.rs` | GRAPH | GUIDE and LESSONS only read them |
| `crates/panels/terrane-panel-sidebar/src/*` | LESSONS (`tutorial_*`, `welcome.rs`) | GUIDE edits only `nodes_tab.rs` |
| `crates/panels/terrane-panel-graph/src/*` | GRAPH | none |
| `crates/panels/terrane-panel-shell/src/help.rs` | GUIDE | none |
| `tests/ui/theme_light_dark.jsonl` | GUIDE (if the window label changes) | none |

Merge order: S, then GRAPH (chains complete), then LESSONS and GUIDE in any order. Each lane:
`cargo test` of its crates, clippy, `cargo xtask names`, the names test, its UI scripts in the
dark and the light theme, and a screenshot of each new surface for the review.

## G. Proposed labels (for `docs/names.md`)

Three rows of "Proposed option names", status *proposed*, each with `Target::App`.

### G.1 Row "Guide 2 lessons (new)"

Lesson titles **Build a terrain from scratch** (`from-scratch`) and **How nodes work**
(`how-nodes-work`); step titles as in A.3 and B; step button **Do it for me**; condition kinds
`edge_added`, `param_is`; lesson target key `port`; hidden action `graph.connect_types` (its
refusals "There is no <label> node.", "These ports need a Convert node.", "This wire makes a
loop."); Welcome caption "Five lessons, about n min." (was "Three short lessons, about n min.").

### G.2 Row "Guide 2 graph hints (new)"

Help menu item **Graph hints** (action `help.graph_hints`, pref `ui.graph_hints`); card **Start
here** with "Add a first node to make a shape.", "Or press Tab to find any node.", buttons **Add
Landform**, **Add Noise**, **Start the lesson**; tooltip words "<port> input.", "<port> output.",
"Optional.", "Takes many wires.", "Takes one wire.", "Takes Height and Mask wires too.",
**Connect to:**, **Connect from:**; chips **Add next:** and "Add next: <node>" (also the card
menu submenu **Add next**); probe `/panels/graph/hints`; the kind sentences:

| Kind | Sentence |
|---|---|
| Height | Heights in metres. |
| Mask | A value from 0 to 1 at each point. White is 1, black is 0. |
| Scalar | One number at each point. |
| Vector | A direction at each point. |
| Color | A color at each point. |
| Path | Lines and curves, such as roads and rivers. |
| Points | Single points, such as trees and rocks. |
| Mask set | Many named masks in one wire. |

### G.3 Row "Guide 2 node guide (new)"

Window and Help menu item **Node guide** (was "Node reference"; ids unchanged), search label
"Find in the node guide"; page headings **What it does**, **Inputs**, **Outputs**, **Main
settings**, **All settings**, **In a chain**, **Tips**; lines "Comes after: <nodes>.", "Goes
before: <nodes>.", "No common chain.", "required", "optional", "one wire", "many wires"; button
**Open example**; icon button "Node guide for <node>"; action argument `type_id` of
`help.node_reference`; data file `assets/guide/chains.json`; docs markers `<!-- guide-tips -->`,
`<!-- /guide-tips -->`.

## H. Open points for the owner

1. Approve the labels of G (or give other names).
2. "Node guide" in place of "Node reference": yes or no (D.1).
3. Lesson 4 has 24 steps (about 15 minutes). If that is too long, it can be split after step 13
   into "Shape and erosion" and "Water, color and build" (two lessons of 12 steps).
