# Plan: tutorials, node filters and missing nodes (version 1.1.3)

Status: design. No Terrane code is written. New words are not approved. All paths of code are below the repository root. `tut/` is tut.

## 0. Short version

- One place for each node fact. The tutorials, the filters, the Node guide and the planner read the same data.
- Task 4 first: it helps with each new node. Then the filters, then the four map lessons, then the tour of all nodes, then the long texts.
- No second lesson system and no second panel. The tour and the map lessons use the lesson card and the Node guide window that the app has now. The approved walkthrough later uses the same page part, texts and planner.
- All steps go into pull request 42 for 1.1.3 as small parts (section 9).
- Tasks 5 (combine) and 6 (image size) are also in 1.1.3. They have their own design. This plan only says where they connect (section 8).

## 1. One home for each fact

| Fact | Home | Read by |
|---|---|---|
| Name, "What it does", ports, kinds, required, settings, help, defaults, visible_when | Node definition (`NodeSpec`) | all |
| How it works, setting effects, port sentences, when, when not, similar, look for | `docs/nodes/<pack>.md`, new marked block `guide-page` | Node guide, tour, walkthrough, docs |
| Tips | same file, present block `guide-tips` | same |
| Usual wires, usual sources, start values, wiring rules | `assets/guide/chains.json` | auto connect, suggestions, planner, After and Before filters, "In a chain" |
| Function, use, graph types, role in each map type | `assets/guide/catalog.json` (one file, also for the four graphs) | library, Node guide, lesson card |
| Role of a node in the tour | note of the node in the tour project | tour |
| Chapter order of the tour | `assets/tour/all-nodes.tour.json` | tour |
| Lesson steps | `assets/tutorials/*.json` | lesson engine |

The two designs had two files with graph roles (catalog.json and graph-types.json). They disagreed: Map Sheet was not in the weather and civilization types, and Fragment Scatter was not in civilization, but the lesson graphs use them. There is now one file. "Main node" is not written by hand for the four types: a node is main when the lesson graph of that type uses it (Import is also main, as the other choice for Noise). Only "Planet or tile", which has no lesson, has a list.

Derived, never written: input and output kinds, "Needs", After, Before, Ready, the node count (103 in this branch; never write the number in a text).

## 2. Repairs that come first (part 1)

1. **Color Layers moves its masks when one mask wire is missing.** FOUND NOW, tested. The node text says that mask i is slot i, "1 when empty". The code uses `ctx.fields("layer_masks").to_vec()`, a list without the empty slots. When you remove the mask of layer 2, each later mask moves one layer down and the last layer covers all of the map. In the civilization graph the full map got the road color. Repair: the evaluator gives the slot numbers with the fields (for example `ctx.slots(id) -> &[u32]`), and Color Layers uses them for both `layers` and `layer_masks`. Read Layer Stack (`layers`, `layer_masks`) and the Layers input of Output for the same fault. Test: 3 layers, masks in slots 0 and 2, layer 2 has no mask. Task 5 needs this repair too.
2. **Water Tint after a height gets that height as Water Depth.** Repair with `only`, section 3.
3. **An Output added after a color, mask or points output still writes Height.** Set `port` to the connected input in each add path.
4. **Mask Blend and Gradient Blend: the mask comes from the wrong node.** Repair with `follow`, section 3.
5. Hydraulic Erosion, Preserve volume: on an island peaks grow to 3,484 m, because most of the material goes into the sea. Give a notice when the correction lifts the ground more than 10 % of its height range. No change of old results.
6. Output: a notice when Skirt is on and Mask has a wire (it does nothing then).
7. Output: a build with only a Points output stops with "scratch store: manifest: no layers". Known fault, repair it here.
8. Output: check format and depth, and tile names without x and y, before the calculation starts.
9. Do not add a Range to Convert now. The way "Convert to Height, then Band Select" works. This is a separate suggestion.

## 3. Task 4: missing nodes (parts 2 and 3)

### 3.1 Table keys in chains.json
Draft with all corrections: `tut/plan-work/table_extra.json`. The format version stays 1 and all keys have a serde default.

- `chains`: 28 new rows. Add `Slope.slope -> Palette Map.value` first in the list for Slope.slope, because a row replaces the kind defaults of its output.
- `sources` (usual source for an input kind): Height: Landform, Noise. Scalar: Landform. Mask: Slope, Band Select. Color: Palette Map. Path: Path. Points: Plant Cover. **Masks: Water Bodies, then Snow Cover** (Snow Cover did not finish in 100 s with its default grid; Water Bodies did in 33 s on a busy machine). Vector: Rill Lines.
- `needs_one`: Output, Convert, Placement, Seamless Tile, Layer Stack, Color Layers, Direction Hue, Value Lines, Mask Collector. They have no required input but make nothing alone.
- `never_add`: Import, Paint Mask, Sketch Height.
- `only`: **only** `color.water_tint.water_depth` and `color.water_tint.water_type`. The two Masks inputs are removed from this list: they made the planner refuse 17 of 19 nodes with a Masks output.
- `follow` (new): `basic.mask_blend.mask` follows `b`, `compose.gradient_blend.mask` follows `b`.
- `set`: start values of ADDED nodes only (open, closed or ring path; isle at -300 m for the four coast nodes; Landform 2,500 m for Ice Flow and Snow Cover; base level 450 m for Mask Blend; Noise amplitude 100 m for Wind Sand). Store path shapes as fractions of the world.
- `content`: nodes that need something from the user: Import (File), Path (Path), Paint Mask and Sketch Height (Strokes), Receive (Channel), **Road Network (Towns)**.

### 3.2 Rules
New file `crates/terrane-app-core/src/wiring/missing.rs`, pure, no UI types:
`Wiring::missing_plan(node, start) -> Option<MissingPlan { nodes, wires, set, unclear: Vec<port> }>`.

1. Run the present auto connect. Its wires win.
2. Needs = required inputs without a wire, or the first `needs_one` input when the node has no wire at all. Leave out hidden inputs (`open_inputs`): Receive needs a Send, not a wire.
3. For each need, try outputs in the graph in this order:
   a. the selected node, when one of its outputs has exactly the kind of the input (Mask, Path, Color, Masks, Points, Vector). For Masks also a side output counts;
   b. a pair of the table, or the same label;
   c. for the first ground input: the last terrain;
   d. the main output of any node with exactly the kind of the input. The last node of a line wins (Path Roughen before Path). For Masks each output counts;
   e. a type from `sources`; for a second Scalar input the last terrain, if the node does not read that terrain already.
4. Else add a node: table rows that end at this input, then `sources`. The needs of the new node go into the same list.
5. Take the fewest new nodes, then the order of the table, then the lower cost for each pixel.
6. Run auto connect once on each new node.

Guards:
- `only` inputs take a table pair or the same label (so Water Flow and Mask Split "Water depth" count). A new node for them comes only from table rows, never from `sources`. Apply this in `first_link`, `clear_source` and the planner. **Do not put it in `rank()`**: `first_input` uses `rank()`, and a wire that the user pulls must always work.
- A second terrain input never takes another stage of the terrain that the node already reads. For an existing graph, a height from the middle of a line is never a source for such an input.
- `follow`: when B has no source, auto connect leaves Mask open. When B has a source with a table row to Mask, the mask comes from that same node. The mask never comes from the node behind A.
- At most 4 new nodes, 3 in one line. No loop, no Convert, no replaced wire, no change to a present node.
- **Unclear**: two sources with the same best cost for one input. Then the plan has no wire for it and the line shows "Connect from:" chips. Always also asks.

Tested in a Python copy of the rules (`tut/plan-work/sim2.py`, `pairs.py`, `props.py`; plans only, not the Rust code):
- 21,218 plans: each of 103 selected types x 103 added types, beside a terrain, with and without a wire on the selected node. All have a plan, at most one new node, 0 broken rules. The checks were: `only` respected, a selected exact kind is used, the mask follows B, no loop.
- 2,605 plans on random graphs: 0 broken.
- The cases of the check are now right: Region Mask, Paint Mask and Curvature are used, Path Roughen wins over Path, Water Flow feeds Water Tint, two paths or two palettes or two terrains are "unclear".
- Results of the first simulation (309 evaluated graphs) stay valid except Mask Split and Mask Collector. Evaluate these two again with Water Bodies in part 2.

### 3.3 What the user sees
Setting "Add missing nodes": Ask (default), Always, Never. Place: Settings > Appearance, new section Graph.

**Ask.** First line under the selected card: `Missing: Color, Water Depth.  [Add 3 missing nodes]`. One node: "Add Landform". All sources present: "Connect". Hover or focus shows outlines of the new cards and dotted wires. One click makes one undo step "Add missing nodes". New cards go to the left, one column for each level, in free places. The view moves to show them. The first node stays selected.
- The line belongs to the setting Ask, not to Help > Graph hints. With hints off it still shows.
- It is the last group that `suggest_area.rs` removes. When there is no place under the card, move the view (as after an add now). When this is not possible, put the button into the message "Not connected: ...". In all other cases that part of the message is not shown, because the line says it.
- The line is a function of the graph: it comes back when you select an incomplete card again.

**Always.** The node and its missing nodes come in one undo step. A loose node (click on empty canvas) in a graph with nodes stays loose and shows the line. This keeps the owner's earlier decision.

**Never.** As now. The command `graph.add_missing` is in the card menu and the command palette in all three settings. No default shortcut.

Ways to add:
| Way | Behaviour |
|---|---|
| Library Enter, double-click, drag; quick-add; wire drop; insert on a wire; suggestion chips; stack | First wire is fixed. The planner fills the rest. Same line |
| Preset | Only the first node of the chain can miss an input |
| Replace a node | Never automatic, line only |
| Paste, template, Generate, open file | Never automatic |
| `graph.insert` | No change. Optional argument `add_missing: true` |
| Lesson or walkthrough runs | No line, nothing automatic (present guard `app.ui.lesson_running`) |

**Ready to use.** When the graph has no Output, "Output" is one of the three "Add next:" chips. It is not added by itself. For nodes with `content` the line says what the user must give: "Missing: File." with "Choose file...", and for Road Network "Missing: Towns." with a button that opens its Drawn towns tool. A coast node (Coastline Shaper, Pack Ice, Coastal Fetch, Water Bodies with a sea) on ground that is all above the sea level gives the notice "No ground is below the sea level. This node changes nothing." through the present node notice (`ctx.warn`, as Water Bodies has now). Water Bodies gives it only when Sea is on and it finds no water at all.

Data for the ghost cards and the placement: `place_missing(graph, plan) -> positions` in app-core. The walkthrough and the graph templates use the same function.

Keep a plan until the graph revision changes. Target: below one frame at 200 nodes.

Tests: the 103 x 103 test and the random test in Rust with the checks above; a snapshot of the added nodes for each type; `each Masks producer, then Mask Split: one wire, no new node`; card at the lower edge; hints off; all ways to add; lessons with Always; one Undo.

## 4. Task 3: categories and filters (parts 4 and 5)

Data: `tut/plan-work/library/catalog.json` (made from `table.txt`; check with `check.py`). Corrections against the first draft:
- Climate is also for the topographic and 3D types, Weather State also for 3D. Snow Cover also for topographic.
- Occlusion is also for weather and civilization. Occlusion and Sun Shadow are only "mask". Direction Hue is only "color". Value Lines is "mask", then "color". Road Network is only "path". Photo Gradient has the use "any".
- Map Sheet is also for weather and civilization. Fragment Scatter is also for civilization.
- All 13 templates, 4 lesson graphs and 7 walkthrough workflows now fit in at least one graph type (tested).

Function groups (8) take the place of the 20 headings: Make ground; Combine and edit; Erosion and rock; Water, weather and life; Masks and measures; Paths and roads; Color and light; Output and wires. **Favourites, Recent (5) and Presets stay where they are now.**

UI: a Filter button beside the search field (its number stays inside the 28 pt button; the mockup cut it). A popover with:
- Graph type, Function, Used for (menus with counts);
- closed part "Inputs and outputs": Input, Output, Needs. **Needs** is the dependency filter: Nothing, Height, Mask, Color, Path, Points, Two or more inputs. It comes from the required inputs and `needs_one`;
- "Fits the selected node": Off, After, Before;
- "Ready in this graph";
- `<n> nodes`, Clear filters.
Chips show the active filters. All filters must match. Filters stay while the app is open, not after a new start. They pause during a lesson. Focus, Escape and Backspace as in the first design. Controls are 28 pt as in the rest of this sidebar; the space around them also reacts. This is below the 44 pt rule and equal to the present pills.

Rules, corrected:
- **After**: "Usual next" = `Chains::next` for each output, in file order, with the kind defaults, the same as the "Add next" chips. An insert uses the port pair of the entry. "Other nodes that fit" = only nodes for which `first_link(selected, node)` gives a wire. Thus each listed node gets a wire. Open the second group when the first is empty.
- **Before**: the same in the other direction, only for a free input. When the main input has a wire, insert on that wire.
- **Ready** = `missing_plan` adds no node and leaves no need. One rule with task 4. Detail Transfer, Map Clusters, Mask Blend and Gradient Blend thus need two sources, and Receive needs a Send.
- Receive has no Height in "Input", and its card says "Needs: a Send node."

Search words: `in: out: needs: fn: map: use: pack: after:selected before:selected ready:yes`. Values are the menu labels in lower case with hyphens, and the start of a label is enough:
- fn: make-ground, combine, erosion, water, masks, paths, color, output
- map: topographic, 3d, weather, civilization, planet
- use: mountains, rivers, coast, desert, snow, plants, imported, any
- in, out: height, mask, scalar, color, path, points, mask-set, vector; needs: also nothing, two
In the library a full word becomes a chip. In quick-add it stays text in the field, so Backspace removes it. Quick-add has no Filter button.

Code: `guide/catalog.rs` (parse, check), `guide/find.rs` (filter, words, counts, one score function for the library, quick-add and Node guide), `terrane-panel-sidebar/src/library_filter.rs` (popover and chips, public; the shell crate already depends on the sidebar crate). Action `library.filter`, probe `/panels/sidebar/nodes/filters`.

Before part 4: draw an open menu with counts, "Life and civilization map" cut with "...", chips on two lines and the disabled row.

Tests: each registered node has an entry; a color node gives a Color, a mask node gives a Mask, Scalar, Mask set or Vector (exception: Value Lines); each template and lesson graph fits in one type; each node of a lesson graph is in its own type; each listed After node gets a wire on insert; Ready for the five nodes above; one ranking in three places; keyboard only; lessons with an active filter.

## 5. Task 2: four map lessons (parts 6 and 7)

Corrected graphs: `tut/plan-work/graphs/*.tspec`. They become four templates in a group Maps: Topographic Map, 3D Picture, Weather Map, Life and Civilization. Update `TEMPLATE_NAMES` (17), the list in `crates/terrane-nodes/tests/templates.rs` and docs/names.md.

### 5.1 Data in catalog.json
```json
{"id":"topographic","label":"Topographic map","template":"Topographic Map","lesson":"topographic-map",
 "nodes":[{"key":"smooth","type":"basic.blur","role":"optional","why":"Makes the contour lines calm.",
           "without":{"do":"bypass"},"checked":"run"}],
 "left_out":[{"type":"render.relief_shade","kind":"overlap","why":"Map Sheet has its own relief shade.","checked":"run"}]}
```
- `role`: needed, optional. `choices` (a node can have both a role and choices):
  `{"use":"node","type":...,"text":...}` shows "Replace with <node>" only when no wire is lost and the node needs no file;
  `{"use":"setting","key":"roads","param":"drawn_towns","text":...}` and `{"use":"output","key":"grade","port":"surface","text":...}` show text and a link that selects the node, no Replace button.
- `without`: `bypass` | `disconnect` (removes the output wires of the node) | `reconnect` with the wires to remove and to add. Each is one undo step.
- `kind` of left_out: overlap, not_needed, harmful.
- `checked`: run, code, no. A reason with "no" must be tested before it ships (list in section 10).
- The template maker writes key -> node id into the document setting `guide.graph`.

### 5.2 Corrections of the graphs and tables
| Graph | Correction | Test |
|---|---|---|
| Topographic | Water Bodies is Optional with `reconnect`: Hydraulic Erosion Height -> Blur, remove Water. Bypass removes the full map | Run: map without blue, contours good |
| Topographic | The first view is plain terrain, because Map Sheet reads the Blur height. Step 2 is thus "Double-click Map Sheet" | Code (view_pair.rs) |
| 3D | The height Output reads Water Bodies and the color Output reads Color Layers, not Camera View. The terrain then opens with its color | Code |
| 3D | Camera From stays Orbit. New text, not the text of "Color and render" | Code |
| Civilization | Ground colors read Route Grade Height, so the map belongs to the height Output and shows at the start | Code; picture good |
| Civilization | Lowland 15 to 90 m, falloff 10 m, and Max Grade 14 %. The tangled road on the mountain and the town in the lake are gone | Run: `tut/plan-work/civ2.png`, right |
| Civilization | Both Band Selects are Optional with `disconnect`. Lowland: towns then also go into the mountains (run). Flat: fields then also on slopes (run with the slope limit at 90 degrees). A real disconnect of Flat needs repair 1 | Run |
| All | Each repeated type stands in its own titled frame. A step says "In the frame Towns, click ..." | - |
| Catalog | Relief Shade and Value Lines are optional in Topographic, marked "Map Sheet does this" | Run |

Time for the final map at 512 px with simulation 1,024 (the default of the app), 3 threads, machine partly busy: topographic 9 s, civilization 8 s, 3D color 13 s, weather 2 s. The long waits in the check come from the stored value 0, which uses the build setting of the command line. No special low setting is necessary. The Camera View render is not measured.

### 5.3 Role tables (corrected)
**Topographic (8 nodes).** Noise needed (choice: Import). Landform optional. Hydraulic Erosion optional, recommended. Water Bodies optional (reconnect). Blur optional. Map Sheet needed. Output color needed. Output height optional. Not in this graph: Palette Map into Colour (overlap), Relief Shade (overlap), Value Lines + Relief Shade + Color Layers + three Palette Maps (overlap; use them when you need your own line colors), Water Tint (overlap), Thermal Erosion (not needed: 0.14 m average change, contours are 40 m apart), Snow Cover, Surface Style, Fine Detail (not needed).

**3D picture (12).** Noise needed (choice: Import). Landform needed. Hydraulic Erosion and Thermal Erosion optional. Snow Cover optional (choice: setting Snow Line of Palette Map). Snow color and Color Layers optional, only with Snow Cover. Water Bodies optional. Ground color needed. Camera View needed. Two Outputs optional. Not in this graph: Light Bake (harmful before Camera View: the light is there two times), Relief Shade, Sun Shadow, Occlusion (harmful or overlap, to test), Water Tint (overlap), Map Sheet (not needed).

**Weather (11).** Noise needed (choice: Import with a world of 200 km or more). Landform optional. Climate needed for the rain map. Weather State needed for the clouds; NOT interchangeable with Climate. Map Sheet of the rain map optional. Land and sea colors needed. Map Sheet without lines optional (choice: Relief Shade, to test). Cloud colors and Color Layers needed. Two Outputs needed. Not in this graph: Water Bodies, Water Tint (overlap), Hydraulic Erosion, Snow Cover (not needed here).

**Life and civilization (24).** Noise needed. Landform, Hydraulic Erosion optional. Water Bodies needed. Lowland, Flat optional (disconnect). Fragment Scatter needed, stand-in for towns (choices: Drawn towns of Road Network; Habitat Layers points). Road Network needed. Route Grade optional. Point Stamp and land use colors needed for fields. Plant Cover needed for life (choice: Habitat Layers, no color). Ground colors needed. Road distance needed (choice: Surface of Route Grade). Path needed for a border. Path Roughen, Region Mask, border distance optional. Two flat Palette Maps needed. Color Layers needed. Map Sheet optional. Output map needed, Output height optional. Not in this graph: plant mask near towns (makes a brown ring), Rock Scatter (overlap), Flatten Area (needs a drawing for each town), Mask Collector, Mask Split (not needed).
"Optional" for Region Mask and the border distance uses `disconnect` of the color layer: set the layer to not visible. Use `{"do":"hide_layer","layer":2}` (and 3).

### 5.4 Lesson steps (corrected)
Conditions exist in condition.rs. New: optional `key` in targets and in node_selected, node_viewed, param_changed, param_is. `bypass_is {key,on}` is new.

**Topographic.** 1 Open the map (document_opened). 2 See the map: double-click Map Sheet (node_viewed). 3 Contour Interval 100 m (param_changed). 4 Style Hypsometric, then your choice (param_is). 5 Follow the water: double-click Water Bodies (node_viewed). 6 Go back to the map: double-click Map Sheet (node_viewed). 7 Try it without Blur: Ctrl+E on Blur, look, Ctrl+E again (bypass_is on, then off; Map Sheet stays in view, because a selection does not change the view). 8 Why Water surface: click Blur. 9 Nodes you do not need (manual). 10 Export SVG (action_ran). 11 Build.
The sea chart step is removed. It needs a different world height, two wires and two settings. It ships as one tip in docs/nodes/carto.md: "For depth colors in a sea chart, connect Height and Fresh water, not Water surface and Water." It can be a template later.

**3D picture.** 1 Open. 2 See the colored ground, turn the view (camera_moved). 3 Click Camera View. "The camera has its own angle. The 3D view does not change it." 4 Make the first picture: Render. 5 Elevation 10 degrees. "This changes only the picture." 6 Haze 3. 7 Render again and compare. 8 Water: click Water Bodies, read Water depth. 9 Double-click Color Layers. 10 Try it without the snow: Ctrl+E two times (Color Layers stays in view). 11 Do not light it twice (left-out list). 12 Finish. Picture work before the thumbnail: see section 10.

**Weather.** 1 Open. 2 A large world. 3 One year of rain: double-click Climate. 4 Map = Temperature, then Rainfall. 5 Wind From 90 degrees. 6 Double-click the first Map Sheet. 7 Click Weather State. 8 Double-click Color Layers. 9 Seed: other clouds. 10 Climate or Weather State? 11 This map has no color legend: "Terrane has no legend for these colors yet. On land, brown means little rain, green means more, and blue means the most." These are the colors in the test picture. 12 Build.

**Civilization.** 1 Open. 2 The land: double-click Water Bodies. 3 See the map: double-click Map Sheet. 4 The life: click Plant Cover (select only, because its view is a gray mask). 5 Biome = Boreal; look at the map. 6 Where are the towns? 7 Seed: move the towns. 8 The roads. 9 Detour 100 %. 10 Fields and houses: "The circles are a simple stand-in for fields and houses." 11 Draw the border. 12 Double-click Color Layers. 13 Hide one layer. 14 Not in this graph. 15 Build.

Check each node_viewed step with `output_of` and `pair_for` in a test. In all step texts, a view must show the thing that the text names.

### 5.5 UI
Lesson card: closed parts "Nodes in this graph (n)" and "Not in this graph". Rows are 44 pt. Optional row: "Try without it" / "Use it again". Node card caption "Optional" or "Other choice" only while a map lesson runs. Node guide block "In map types". Tutorials window: group Maps. The total-minutes test (40 to 55) stays for the five present lessons; Maps gets its own range.

Tests: role data (each node one entry, each sentence at most 20 words); each `without` plan at 64 px: output is not empty AND the subject is there (contour or color range above 0, town points above 0, road count above 0); each Replace button loses no wire; first view of each template has a color or the lesson opens it in step 2; mouse and keyboard scripts; captions go away.

## 6. Task 1: tour of all nodes (parts 8 to 11)

### 6.1 Node pages (part 8)
`docs/nodes/<pack>.md`, after the tips:
```
<!-- guide-page -->
how: ...
effect seed: ...
port height: ...
port fx.mask: ...
when: ...
not: ...
similar basic.blur: ...
look: ...
try radius: 200
<!-- /guide-page -->
```
Parser and new fields in `guide/pages.rs`. Shared texts are a named list in one docs block (`shared sim_res_solve`), used by name, never by setting id alone.
- `sim_res` has 11 different help texts on 21 nodes. The shared effect is only for the 10 nodes with "Pixels across the world for the large-scale solve". Ice Carve and Ice Flow share one. The 9 others need their own text. Strength: no shared text.
- Each node with `maskable` has the port fx.mask (20 nodes). The page and the test include it. `terrane nodes` must also give fx.mask and visible_when.
- Missing text shows as "Not described yet." below the help text. It never shows the help text as an effect.
- The five sample pages (`tut/nodes/pages.json`) are the model. Correct them: Blur needs fx.mask; Output Format Try = tiff, not exr (16-bit stops the build); Tiles Try also sets Tile size 64 in one undo step; Color on Write only with a Color wire; River rounds Try 4, not 5; name the changed override in each check of Hydraulic Erosion.
- Walkthrough texts of 40 nodes (124 effects, 257 port sentences) move into these blocks. The walkthrough reads them there.

The page widget goes into the sidebar crate (`guide_page.rs`), because the shell crate can use it there. Order: What it does, In this graph (tour only), Look for, at most 3 main settings with effect and "Try <value>"; "Use default" only after a change. Closed parts: All settings, How it works, Inputs and outputs, When to use it (with when not, similar nodes and tips).

### 6.2 Project (part 9)
Use `all-nodes-103.terrane`. Put it into `assets/tour/`, not `assets/templates/`: the template grid shows each unknown file of that folder. `Project::load_on` and `into_document` keep the stored strokes of the .assets folder (read in the code); test Save As after a load.

Corrections:
- Node 63 Hydraulic Erosion: Simulation resolution 128 and override 512. Tested: Droplets, Incision, Channel area and Droplet flow then change 27 % to 100 % of the pixels (5 to 14 s). Before, they changed nothing.
- Remove the override of Fragment Scatter and Route Grade. Rule and test: the size setting of a node is at least 2 pixels of its override. River Channel (60 m) also fails this rule at 256 px (64 m): use 1,024 px for it or a width of 150 m.
- River Channel cuts 752 m into the ridge. Other seeds and settings do not repair it (9 seeds: 375 m to 398 m). A Path on its input Guide does. Tested with a short line down a slope: 0.1 km2 is cut deeper than 20 m (before 25 km2). Draw a guide from about 300 m height down to the sea, with the values Valley 200 m, Floodplain 100 m. Accept when less than 0.5 km2 is cut deeper than 20 m.
- Wind Sand note: "Builds sand dunes. This is an example." It does not put sand only on low ground.
- 15 nodes feed nothing. Connect Occlusion to Relief Shade and Curvature to a mask of Color Layers, if the build stays good. The note of each other one says: "This is an example. It usually feeds <node>." The node comes from chains.json.
- Compare each note with a measured change (node against bypass) and correct it. The script of the check is in `tut/nodescheck/`.

### 6.3 Tour in the app (part 9)
- Row "Tour of all nodes" in Help > Tutorials, chapter list, search field "Find a node".
- One step = one node. It shows in the **present lesson card** with the short page and the button "Open full page" (Node guide on that node). It does not wait for the walkthrough panel. When that panel exists, the same widget goes there.
- New prefs entry `prefs.extra["tour"] = {"version":1,"seen":[type ids],"last":type id,"file":path or null}` with its own type `guide/tour.rs`. The lesson Progress has one step for each lesson and cannot do this. Chapter state and "<n> of <m> nodes seen" come from `seen`. Resume opens `file`, or a new copy, and goes to `last`, else the first node not seen.
- Before and After: view the node behind the main input, and the node itself. "Go closer" only for Fine Detail, Rock Scatter, Fragment Scatter and Rock Joints.
- 13 chapters are generated lessons without a time limit. They are not in the total-minutes test.

Tests: each registered type once in the tour; each page complete, or in a list that only gets shorter; the list is EMPTY before the tag (decision 2); each Try value in the unchanged tour project gives a legal value, no failed build and a changed output; override rule; search, close, resume, new node type; all 13 chapters by keyboard; build time limit.

### 6.4 Texts (parts 10 and 11)
103 nodes, 844 settings. About 580 setting effects and about 290 port sentences are to write, plus when and when not. Each effect needs a real run with a low and a high value. The effect says what changes at the node. For the final map, the page also says "You see it in: <output>" when the node is on the main line; test this for the main-line nodes with the final height and color.

## 7. Walkthrough and the approved open work

| Work | Double work removed | When |
|---|---|---|
| Walkthrough PR 1 | "Function that puts nodes into the graph" = planner placement (part 2). Node texts = docs blocks (part 8) | after 1.1.3 |
| Walkthrough PR 2, 3 | Inputs and outputs, Try, Use default = page widget. Add and connect = planner | after 1.1.3 |
| Walkthrough last screen | Link "Make a map from this terrain" to the four lessons | with walkthrough PR 4 |
| PR 6 dragged wire fits | Put `fit_map(from)` in wiring.rs, with loop and kind checks. After filter and task 5 use the same `rank` and `first_input`. PR 6 only paints | first after 1.1.3 |
| PR 7 failure on the card | For a missing input, the fix button of the pop-up runs `graph.add_missing`. The card keeps the approved short reason, the line under it has the button. No third text: the message "Not connected" is not shown then | after PR 6 |
| PR 8 debug mode | No shared UI. It logs the new action ids without arguments | independent |

## 8. Connection to tasks 5 and 6 (own designs)
- Task 5: the combine rule for an input also belongs in chains.json, because it is wiring data. The adder of nodes, placement, ghost cards and undo of part 2 are the same. A drop on an input with a wire is task 5; an input without a wire is task 4. Repair 1 is necessary for both. "Before" on a filled Color or Mask input can later use task 5.
- Task 6: the image size is one project value. The lesson and tour projects must keep their own size. The tour rule "2 pixels" uses the world width.

## 9. Parts and order
The owner expects one pull request, number 42, for 1.1.3. Open it as a draft with part 1. The other parts are commits on its branch, each with green tests, in this order. Do not open other pull requests to main for them.

| Part | Content | Needs | Size |
|---|---|---|---|
| 1 | Repairs (section 2) | - | small to medium |
| 2 | chains.json keys, planner, `graph.add_missing`, all-pairs tests | 1 | medium |
| 3 | Missing line, Ask, Always, Never, content line, sea notice, Output chip | 2 | medium |
| 4 | catalog.json, one search, 8 groups, Filter button and chips | - (after 3 for less conflict) | medium to large |
| 5 | After, Before, Ready, Needs; Node guide filters; `library.filter` | 2, 4 | medium |
| 6 | Four map templates, roles, "In map types" | 1, 4 | medium |
| 7 | Node keys in lessons, four lessons, role lists, sea chart tip | 6 | medium |
| 8 | Page block, parser, page widget, 5 sample pages, walkthrough texts of 40 nodes | - | medium |
| 9 | Tour project and tour | 8 | medium |
| 10 | Texts chapters 1 to 6 | 8 | large, text |
| 11 | Texts chapters 7 to 13 | 8 | large, text |
| 12 | Release: tasks 5 and 6 are in, `packaging/set-version.sh 1.1.3`, changelog 1.1.3, full checks, "ready to tag" | all | small |

Task 5 fits after part 3. Task 6 is independent.

## 10. Open problems and tests that are still necessary
- 3D picture: lake not clear, brown spots on the snow tops, gray-green sky with bands. Move the camera or make the lake deeper, correct the snow, find the cause of the sky. The picture is a gate for part 6. Not solved here.
- Cloud picture: straight stripes and hard edges. Try at least 3 seeds, a softer ramp (transparent up to 0.5) and other days. If they stay, the lesson must say that this is the result of the node grid. Not solved here.
- Civilization: circles are cut by the coast. The lesson says that they are a stand-in. Roads can cross water.
- Not run yet: Relief Shade, Sun Shadow and Occlusion before Camera View; Water Tint before Map Sheet; Snow Cover, Surface Style, Fine Detail in the topographic graph; Relief Shade in the weather graph; Import for Noise; Drawn towns; Export SVG of this graph.
- App window: nothing was clicked. The first view of the graphs follows from the code.
- The planner is a Python copy of the rules, not Rust.
- New node ideas, not in 1.1.3: Settlements, Path to Points, Territories, Land Use, Map Labels and legend, Flat Color, Wind arrows.

## 11. Decisions of the owner
1. Missing nodes: Ask as default, with Always and Never. Recommended: yes.
2. Does 1.1.3 wait until each setting of each node has its text? Recommended: yes, because the request says "each setting". The other way: tag after part 9 and add the texts in 1.1.4.
3. Approval of the long texts: approve the five sample pages as the model, then read one chapter at a time. Recommended: yes.
4. Eight function groups in place of the 20 headings in the library and the Node guide. Favourites, Recent and Presets stay. Recommended: yes.
5. A fifth graph type "Planet or tile". Recommended: yes.
6. Added nodes get start values (a first path, an isle for coast nodes, a high mountain for ice). Recommended: yes.
7. The civilization lesson uses stand-ins for towns and fields and says so. Real nodes come later. Recommended: yes.
8. The tour uses the present lesson card and Node guide now, not the walkthrough panel. Recommended: yes.

Defaults from earlier decisions, no question: loose nodes stay loose; no dialog; filters are off at each start; no Output without a click; no shortcut.

## 12. New words for approval
**Missing nodes:** "Missing: <inputs>." / "Add <node>" / "Add <n> missing nodes" / "Connect" (in the app) / "Adds <nodes>, and connects them." / "Connects <inputs> to nodes in the graph." / "Add missing nodes" / "Adds and connects the nodes that the selected node needs." / "Add <node> and missing nodes" / "Added: <nodes>." / "Ask", "Always", "Never" / "A new node can need other nodes. Ask shows a button under its card." / "Graph" (section) / "No node can supply this input. Connect it yourself." / "Missing: File.", "Path.", "Strokes.", "Channel.", "Towns." / "No ground is below the sea level. This node changes nothing."
**Repairs:** "Skirt has no effect when Mask has a wire." / "Preserve volume lifts the ground by <n> m. Much material goes into the sea." 
**Filters:** Filter; Graph type; Function; Used for; Inputs and outputs; Input; Output; Needs; Nothing; Two or more inputs; Fits the selected node; Off; After; Before; Select a node in the graph first.; Ready in this graph; Each required input has a source in your graph.; <n> nodes; Clear filters; After <node>; Before <node>; After: no node; Before: no node; Remove filter <name>; Main nodes; Optional nodes; Usual next; Usual before; Other nodes that fit; Other; No node matches; Remove a filter to see more nodes.; Nodes with this input; Nodes with this output; Enter adds the filter; No filter has this name.; Search word: <word>; Needs: <inputs>.; Needs: a Send node.
Groups, graph types and uses: section 4 and catalog.json (label and help). Graph type label is "3D picture", the same word as the lesson.
Search words: section 4.
**Map lessons:** Maps; Make a topographic map; Make a 3D picture; Make a weather map; Make a life and civilization map; Topographic Map, 3D Picture, Weather Map, Life and Civilization; the four summaries of the first design; Nodes in this graph (<n>); Not in this graph; Needed; Optional; Other choice: <node>; Try without it; Use it again; Replace with <node>; In map types; Map Sheet does this; step texts of section 5.4; reasons of section 5.3; notes in the four .tspec files.
**Tour:** Tour of all nodes; See every node in one graph. Start at any chapter.; <n> of <m> nodes seen; Find a node; 13 chapter titles; In this graph; How it works; When to use it; When not to use it; Similar nodes; Only when <condition>.; Go closer; Skip chapter; Show in the tour; Open full page; Not described yet.; You see it in: <output>.; This tour uses a small size, so that each step is fast. Your own terrain can have more detail.; shared effect texts; 126 notes.
Short texts already approved for the walkthrough: Try <value>, Use default, Before, After.
