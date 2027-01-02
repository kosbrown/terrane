# Terrane names for approval (gate G1)

Status: **approved by the user on 2026-12-18** (all names, no changes; the user's reply was "Approve all names", recorded in commit 2e39a4f). Gate G1 is open: node packs N01 to N21 can use these names.

Rule for later work: do not rename, add or remove a row without a new approval from the user. A new name is added with the status *proposed* until the user approves it.

**2026-12-20:** new rows for the approved ideas of the Hesiod review are at the end of this file, in the section "Proposed names (gate HG2)". The user approved all of them on 2026-12-21 ("Approve all names"). Decision N1 of the same day is recorded there too.

## How to approve

1. Read each table. Look for any name that you know from another terrain, 3D or game tool.
2. For each such name, write the name and a new name that you like. That name goes on the deny-list (`tools/names/deny.txt`), and a test then stops it from coming back.
3. Write "approved", with your changes if any. The status of each row then changes from *proposed* to *approved*.

The **label** is what you see in the app. The **type id** is the fixed internal id that is stored in project files. A label can change later without breaking projects; a type id cannot, so it is good to fix both now.

## Product and pack names

| Kind | Name | Status | Note |
|---|---|---|---|
| Product | Terrane | approved | A geology word (a fault-bounded crustal block). Please check that no product you know uses it. |
| Command-line tool | terrane-cli (command `terrane`) | approved | |
| Project file | `.terrane` | approved | |
| Palette file | `.tpal.json` | approved | |
| Pack | basic (N01) | approved | |
| Pack | landform (N02) | approved | |
| Pack | path (N03) | approved | |
| Pack | route (N04) | approved | |
| Pack | paint (N05) | approved | |
| Pack | surface (N06) | approved | |
| Pack | rock (N07) | approved | |
| Pack | compose (N08) | approved | |
| Pack | import (N09) | approved | |
| Pack | form3d (N10) | approved | |
| Pack | erosion (N11) | approved | |
| Pack | water (N12) | approved | |
| Pack | aeolian (N13) | approved | |
| Pack | ice (N14) | approved | |
| Pack | life (N15) | approved | |
| Pack | datamaps (N16) | approved | |
| Pack | color (N17) | approved | |
| Pack | weather (N18) | approved | |
| Pack | carto (N19) | approved | |
| Pack | render (N20) | approved | |
| Pack | climate (N21b (end phase M5)) | approved | |
| Pack | resources (1.2.7) | approved | The heading "Resources" of the node list is approved. |

## Nodes by pack

### basic (N01)

| Label | Type id | Status |
|---|---|---|
| Noise | `basic.noise` | approved |
| Constant | `basic.constant` | approved |
| Field Math | `basic.field_math` | approved |
| Mask Blend | `basic.mask_blend` | approved |
| Mask Combine | `basic.combine_masks` | approved |
| Remap | `basic.remap` | approved |
| Clamp | `basic.clamp` | approved |
| Invert | `basic.invert` | approved |
| Band Select | `basic.band_select` | approved |
| Convert | `basic.convert` | approved |
| Blur | `basic.blur` | approved |
| Output | `basic.output` | approved |

### landform (N02)

| Label | Type id | Status |
|---|---|---|
| Landform | `landform.landform` | approved |
| Plane | `landform.plane` | approved |
| Volcano | `landform.volcano` | approved |
| Lava Flow | `landform.lava_flow` | approved |

### path (N03)

| Label | Type id | Status |
|---|---|---|
| Path | `path.path` | approved |
| Path Resample | `path.path_resample` | approved |
| Path Offset | `path.path_offset` | approved |
| Region Mask | `path.region_mask` | approved |
| Distance Field | `path.distance_field` | approved |
| Profile Sweep | `path.profile_sweep` | approved |
| Contour Surface | `path.contour_surface` | approved |
| Flatten Area | `path.flatten_area` | approved |

### route (N04)

| Label | Type id | Status |
|---|---|---|
| Route Grade | `route.route_grade` | approved |

### paint (N05)

| Label | Type id | Status |
|---|---|---|
| Paint Mask | `paint.paint_mask` | approved |
| Sketch Height | `paint.sketch_height` | approved |

### surface (N06)

| Label | Type id | Status |
|---|---|---|
| Rock Layers | `surface.rock_layers` | approved |
| Rock Joints | `surface.rock_joints` | approved |
| Fine Detail | `surface.fine_detail` | approved |
| Deposit Smooth | `surface.deposit_smooth` | approved |
| Step Terraces | `surface.step_terraces` | approved |
| Surface Style | `surface.surface_style` | approved |

### rock (N07)

| Label | Type id | Status |
|---|---|---|
| Rock Masses | `rock.rock_masses` | approved |
| Gully Carve | `rock.gully_carve` | approved |

### compose (N08)

| Label | Type id | Status |
|---|---|---|
| Layer Stack | `compose.layer_stack` | approved |
| Placement | `compose.placement` | approved |
| Detail Transfer | `compose.detail_transfer` | approved |

### import (N09)

| Label | Type id | Status |
|---|---|---|
| Import | `import.import` | approved |

### form3d (N10)

| Label | Type id | Status |
|---|---|---|
| Volume Displace | `form3d.volume_displace` | approved |
| Pattern | `form3d.pattern` | approved |
| Sphere Noise | `form3d.sphere_noise` | approved |
| Variant | `form3d.variant` | approved |

### erosion (N11)

| Label | Type id | Status |
|---|---|---|
| Hydraulic Erosion | `erosion.hydraulic_erosion` | approved |
| Thermal Erosion | `erosion.thermal_erosion` | approved |
| Talus Apron | `erosion.talus_apron` | approved |
| Debris Settle | `erosion.debris_settle` | approved |
| Cut Deepen | `erosion.cut_deepen` | approved |
| Rill Lines | `erosion.rill_lines` | approved |

### water (N12)

| Label | Type id | Status |
|---|---|---|
| River Channel | `water.river_channel` | approved |
| Water Bodies | `water.water_bodies` | approved |

### aeolian (N13)

| Label | Type id | Status |
|---|---|---|
| Wind Sand | `aeolian.wind_sand` | approved |
| Snow Cover | `aeolian.snow_cover` | approved |

### ice (N14)

| Label | Type id | Status |
|---|---|---|
| Ice Flow | `ice.ice_flow` | approved |
| Ice Carve | `ice.ice_carve` | approved |
| Pack Ice | `ice.pack_ice` | approved |

### life (N15)

| Label | Type id | Status |
|---|---|---|
| Fragment Scatter | `life.fragment_scatter` | approved |
| Rock Scatter | `life.rock_scatter` | approved |
| Plant Cover | `life.plant_cover` | approved |
| Habitat Layers | `life.habitat_layers` | approved |
| Mask Set Merge | `life.mask_collector` | approved |
| Mask Set Split | `life.mask_split` | approved |

### datamaps (N16)

| Label | Type id | Status |
|---|---|---|
| Slope | `datamaps.slope` | approved |
| Curvature | `datamaps.curvature` | approved |
| Occlusion | `datamaps.occlusion` | approved |
| Sun Shadow | `datamaps.sun_shadow` | approved |
| Sun Exposure | `datamaps.sun_exposure` | approved |
| Soil Cover | `datamaps.soil_cover` | approved |
| Direction Hue | `datamaps.direction_hue` | approved |

### color (N17)

| Label | Type id | Status |
|---|---|---|
| Palette Map | `color.palette_map` | approved |
| Lookup Map | `color.lookup_map` | approved |
| Color Layers | `color.color_layers` | approved |
| Photo Gradient | `color.photo_gradient` | approved |
| Water Tint | `color.water_tint` | approved |
| Lava Tint | `color.lava_tint` | approved |

### weather (N18)

| Label | Type id | Status |
|---|---|---|
| Pigment Transport | `weather.pigment_transport` | approved |
| Mineral Staining | `weather.mineral_staining` | approved |

### carto (N19)

| Label | Type id | Status |
|---|---|---|
| Map Sheet | `carto.map_sheet` | approved |
| Value Lines | `carto.value_lines` | approved |

### render (N20)

| Label | Type id | Status |
|---|---|---|
| Light Bake | `render.light_bake` | approved |
| Camera View | `render.camera_view` | approved |
| Relief Shade | `render.relief_shade` | approved |

### climate (N21b (end phase M5))

| Label | Type id | Status |
|---|---|---|
| Climate | `climate.climate` | approved |
| Weather State | `climate.weather_state` | approved |

### resources (1.2.7)

| Label | Type id | Status |
|---|---|---|
| Resource Map | `resources.resource_map` | approved |
| Mineral Deposits | `resources.mineral_deposits` | approved |
| Natural Ways | `resources.natural_ways` | approved |
| Settlements | `resources.settlements` | approved |

## Option names inside nodes

| Where | Names | Status |
|---|---|---|
| Landform kinds | Peak, Range, Cone, Tableland, Gorge, Basin, Impact, Rolling, Isle, Scarp, Dome, Spire, Custom | approved |
| Surface Style styles | Layered rock, Jointed rock, Weathered, Sediment-soft, Alpine, Desert rock | approved |
| Rock presets | Sandstone-like, Limestone-like, Layered rock | approved |
| Thermal Erosion modes | Talus, Collapse | approved |
| Map Sheet styles | Topographic, Hypsometric, Ink, Nautical, Blueprint | approved |
| Palette Map mode | Natural mode | approved |
| Node actions | Assist route, Flatten strokes, Expand, Make paths from SVG, Use viewport sun, Render | approved |

## Templates

| Template | Status |
|---|---|
| Blank | approved |
| Mountain Range | approved |
| Canyon | approved |
| Dune Field | approved |
| River Valley | approved |
| Island and Coast | approved |
| Glacial Valley | approved |
| Imported Heightmap | approved |
| Rock Outcrop | approved |
| Cliff Face | approved |
| Layered Construction | approved |
| Layered Erosion | approved |
| Planet / Material Tile | approved |
| Topographic Map | approved |
| 3D Picture | approved |
| Weather Map | approved |
| Life and Civilization | approved |
| First Village | approved |
| Volcano Island | approved |

## Tools, views and panels

| Kind | Names | Status |
|---|---|---|
| Viewport tools | Navigate, Move, Path, Paint, Region | approved |
| Paint modes | Paint, Erase, Raise, Ridge, Carve, Flatten | approved |
| Editor views | Graph, Stack | approved |
| Sidebar tabs | Nodes, Templates, Colors, Outline | approved |
| Inspector tabs | Node, Build, View | approved |
| Sheets and overlays | Welcome (from Help > Welcome; at start the About Terrane window shows, asked for by the owner on 2026-12-29), Variations, Render, Reference overlay | approved |
| Build profiles | Draft 1K, Preview 4K, Final 8K, Large 16K, Huge 64K, World 256K, Region x4 | approved |
| Compute settings | Auto, CPU only, GPU preferred, Auto after benchmark | approved |
| Build profile settings (A9, Build tab) | On GPU failure: Default, Recompute, Stop; Area: Whole terrain, Region | approved |
| Build tab seed variants (HL15) | Variants (field of the Output section); output folders variant-01, variant-02 ... | approved |

## Note on the mockup

The mockup used a few short demo labels that are not node names in the plan: Mountain, Canyon, Ridge, Crater (these are **Landform** kinds), River Path (the plan's node is **River Channel** with a **Path** guide), Sea Level (part of **Water Bodies**), Road (the plan's node is **Route Grade**). Tell me if you prefer the shorter mockup labels.

## Proposed names (gate HG2)

Status: **approved by the user on 2026-12-21** (all rows, no changes; the user's reply was "Approve all names"). Gate HG2 is open. Before that: These rows are for the new milestone M2.5 (packages HR2-HR14) and for the later packages HL1-HL31 (M3 to M5). They are not in the approved tables above. The build agents of M2.5 use these labels until you decide; a rename is cheap until the M2.5 merge. Approve the M2.5 rows before the M2.5 merge. You can approve the HL rows now or before each of those packages merges.

Each label is a plain description of what the node does. The review suggested Frequency Bands, Mask Morphology, Coastal Fetch, Path Roughen and Coastline Shaper; the other labels were chosen for this plan. No coined label of another tool is used. Please check them against the tools you know, as for G1. `cargo xtask names` (the deny-list scan) passes with these rows. The names test (`crates/terrane-nodes/tests/names.rs`) accepts a registered node or option with a proposed row; its strict check (`TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names`) fails while any node or option in use still has only a proposed row, and runs at the M2.5 merge. A short table of all proposed names for review is in `docs/dev/m25/names-for-approval.md`.

### Decision N1 (2026-12-20)

The user decided to keep the six approved labels that another free terrain tool also uses: Clamp (`basic.clamp`), Constant (`basic.constant`), Remap (`basic.remap`), Path (`path.path`), Path Resample (`path.path_resample`), Slope (`datamaps.slope`). They are generic words. The name of that tool is not added to `tools/names/deny.txt`, because the scan covers the docs and the review in `docs/research` names it.

### Proposed nodes

| Pack | Label | Type id | Package | Status |
|---|---|---|---|---|
| basic (N01) | Frequency Bands | `basic.frequency_bands` | HR2, M2.5 | approved |
| basic (N01) | Mask Morphology | `basic.mask_morphology` | HR3, M2.5 | approved |
| basic (N01) | Mask Regions | `basic.mask_regions` | HR3, M2.5 | approved |
| basic (N01) | Switch | `basic.switch` | HL14, M3 | approved |
| basic (N01) | Wire Point | `basic.wire_point` | HL14, M3 | approved |
| basic (N01) | Send | `basic.send` | HL14, M3 | approved |
| basic (N01) | Receive | `basic.receive` | HL14, M3 | approved |
| path (N03) | Path Roughen | `path.path_roughen` | HR11, M2.5 | approved |
| datamaps (N16) | Coastal Fetch | `datamaps.coastal_fetch` | HR5, M2.5 | approved |
| datamaps (N16) | Landform Classes | `datamaps.landform_classes` | HR6, M2.5 | approved |
| datamaps (N16) | Terrain Metrics | `datamaps.terrain_metrics` | HR6, M2.5 | approved |
| datamaps (N16) | Drainage Metrics | `datamaps.drainage_metrics` | HR6, M2.5 | approved |
| datamaps (N16) | Map Clusters | `datamaps.map_clusters` | HR6, M2.5 | approved |
| datamaps (N16) | Feature Select | `datamaps.feature_select` | HR13, M2.5 | approved |
| water (N12) | Coastline Shaper | `water.coastline_shaper` | HL3, M3 | approved |
| water (N12) | Water Flow | `water.water_flow` | HL30, M5 | approved |
| rock (N07) | Branching Gullies | `rock.branching_gullies` | HL7, M3 | approved |
| compose (N08) | Point Stamp | `compose.point_stamp` | HL9, M3 | approved |
| compose (N08) | Seamless Tile | `compose.seamless_tile` | HL20, M3 | approved |
| compose (N08) | Gradient Blend | `compose.gradient_blend` | HL21, M3 | approved |
| compose (N08) | Cliff Boost | `compose.cliff_boost` | HL21, M3 | approved |
| form3d (N10) | Terrain Resynthesis | `form3d.terrain_resynthesis` | HL26, M5 | approved |
| route (N04) | Road Network | `route.road_network` | HL29, M5 | approved |

### Proposed option names

| Where | Names | Package | Status |
|---|---|---|---|
| Landform kinds (new) | Cirque, Valley Head, Badlands, Plate Field, Basalt Columns | HR14, M2.5 | approved |
| Noise kinds (new) | Damped ridged, Damped turbulence, Exponential | HR12, M2.5 | approved |
| Noise cellular modes (new) | Exact edge | HR12, M2.5 | approved |
| Noise kinds (later) | Dendritic, Gabor, Phasor, Wavelet | HL8 and HL22, M3 | approved |
| Mask Morphology operations | Grow, Shrink, Open, Close, Top-hat (bright), Top-hat (dark) | HR3, M2.5 | approved |
| Mask Regions modes | Remove small areas, Keep largest areas, Skeleton, Centre distance | HR3, M2.5 | approved |
| Landform Classes classes | Flat, Peak, Ridge, Shoulder, Spur, Slope, Hollow, Footslope, Valley, Pit | HR6, M2.5 | approved |
| Terrain Metrics modes | Position index, Ruggedness index, Rugosity | HR6, M2.5 | approved |
| Drainage Metrics outputs | Wetness index, Valley width | HR6, M2.5 | approved |
| Feature Select modes | Valley, Blob, Facing slope, Seam, Soil and rock | HR13, M2.5 | approved |
| Path Roughen modes | Fractal, Meander | HR11, M2.5 | approved |
| Hydraulic Erosion bedrock modes | None, Input, From elevation and slope | HR9, M2.5 | approved |
| Water Bodies flood options | Fill basins, From point, Below level, Smooth over mask | HR10, M2.5 | approved |
| Flow spread options | Adaptive, Fixed | HR8, M2.5 | approved |
| Flow accumulation methods | Routed, Stochastic | HL6, M3 | approved |
| Hydraulic Erosion routing options | Single receiver, Random per iteration | HL5, M3 | approved |
| Coastline Shaper modes | Shore profile, Smooth shore | HL3, M3 | approved |
| Point Stamp shapes and blends | Crater, Cone, Dome, Island, Input; Max, Add | HL9, M3 | approved |
| Seamless Tile modes | Cross-fade, Best cut | HL20, M3 | approved |
| Output layouts (new) | Splat RGBA, Normal map, Adaptive mesh, USD scene | HL1, HL10, HL25 | approved |
| Output formats (new) | GLB mesh | HL10, M3 | approved |
| Tempestarium export (new) | `--sea-level`, `--latitude` (flags of `terrane export tempestarium`); files tempestarium-height.png, tempestarium-settings.txt, tempestarium-settings.json (named in plan 5.1) | X1, M4 | approved |
| Viewport layers (new) | Layers (header chip of the viewport, title of its pop-over, first section of the View tab); Shape, Color, Light, Points and curves (layer switches; Water, Mask overlay and Contour overlay are reused labels); Color from (chooser) and Automatic (its first item); captions "Color from <node>", "No color for this height", "Shape from <node>"; disabled hover texts "Shape: not in the Flat 2D display mode.", "Color: only in the Lit and Flat 2D display modes.", "Light: only in the Lit and Flat 2D display modes.", "Color: not with Map look.", "Light: not with Map look."; shortcuts Alt+1 ... Alt+7; project settings `viewport.view.layers`, `viewport.view.color_from` | M4 viewport layers (UI) | approved |
| Viewport layer actions (new) | Shape layer, Color layer, Light layer, Water layer, Points and curves layer, Mask overlay, Contour overlay (View menu and command palette); action ids `view.layer_shape`, `view.layer_color`, `view.layer_light`, `view.layer_water`, `view.layer_points`, `view.layer_mask`, `view.layer_contours`. The Display mode menu no longer lists Albedo, Mask overlay and Contour overlay (they stay valid file values) | M4 viewport layers (UI) | approved |
| Viewport layers review fixes (new) | "No color for this height" also as a header chip next to Layers, and at the end of the Layers chip value ("Shape, Light, Points and curves. No color for this height"); "Color from <node>" now names the node that makes the colour (Palette Map, Water Tint, Color Layers), not the Output; "Color from" items with the same name get the node id: "<node> (node <id>)" | M4 viewport layers (review fixes) | approved |
| Examples command (new) | `terrane examples render` (named in the plan) and its flags `--examples`, `--out`, `--res`, `--only`; document setting `examples.show`; files `assets/examples/<type id>.terrane` and `docs/nodes/examples/<type id>.png` | HL24, M4 | approved |
| Output USD scene options (new) | Up Axis (parameter); Z up, Y up (its options); Curves (variadic path input of Output) | HL25, M4 | approved |
| Output Tempestarium layout (new) | Tempestarium (option of Layout of Output; it writes the files of the Tempestarium export row) | X1, M4 | approved |
| Linux package (new) | `cargo xtask package` and its flags `--no-build`, `--out`, `--third-party`; archive `terrane-<version>-linux-<arch>.tar.gz`; `install.sh` (flag `--uninstall`); menu entry `terrane.desktop` (Name "Terrane", GenericName "Terrain Designer"); `Terrane-<version>-<arch>.AppImage` (first argument `terrane` runs the command-line tool); scripts `packaging/appimage.sh`, `packaging/test-clean.sh` | D1, M4 | approved |
| Explainer and video commands (new) | flags of `cargo xtask explainer`: `--out`, `--video` (values `embed`, `link`); flags of `cargo xtask video`: `--no-build`, `--out`, `--keep-raw`; files `terrane-explainer.html`, `terrane-demo.mp4`, `terrane-demo.webm` | D2, M4 | approved |
| Splat presets | Unity, Unreal, Godot (names of the target engines, used only to describe the file layout) | HL1, M3 | approved |
| Import heightmap command (new) | Import heightmap... (File menu item, relabel of `file.import`, was "Import..."; shortcut Ctrl+Shift+I); Import heightmap (title of its file browser and of its sheet); Import (the browser's confirm button); Height images, Meshes (its file filters); New document, Add to this document (the sheet's buttons); action id `file.import_path` (arguments `path`, `into`: new, add or ask); panel id `import`; prefs key `import_dir`; document setting `import.world_follows` | M4 guide (Import) | approved |
| Import settings (new) | Import settings (inspector section of the Import node); Pixel size (its field; Width, Depth, Low and High are reused labels); captions "Check the size and height of the terrain.", "The world height range follows Low and High.", "The world is shared with the other nodes."; notice line "Deband is on.", "Deband is on (Auto).", "Deband is off." | M4 guide (Import) | approved |
| Refine chips (new) | Refine (inspector section of the Import node); its chips use the approved node labels Blur, Surface Style, Hydraulic Erosion, Thermal Erosion, Palette Map; chip value Added; hover texts "Smooths noise and small steps in the file.", "Adds rock detail: layers, joints and wear.", "Cuts valleys and leaves fans where water runs.", "Lets loose rock slide until slopes are stable.", "Colours the terrain from height, slope and water flow." | M4 guide (Refine) | approved |
| Tutorials (new) | Tutorials... (Help menu item); Tutorials (its window); Start, Resume, Start again (row buttons); captions "Not started", "Step n of m", "Done", "About n min"; action ids `help.tutorials`, `help.start_lesson` (arguments `lesson`, `from_start`), `tutorial.next`, `tutorial.back`, `tutorial.skip`, `tutorial.close` (Next step, Previous step, Skip step, Close tutorial); panel id `tutorial`; prefs key `tutorial` | M4 guide (Tutorial) | approved |
| Tutorial card (new) | Tutorial (the card and its AccessKit group "Tutorial: <lesson>, step n of m"); Close tutorial; Back, Next, Skip step, Finish; "Step n of m"; "Look for:"; "Waiting for you", "Done"; hints "Show the inspector with <key>.", "Show the sidebar with <key>.", "Show the graph with <key>.", "It is not on the screen now."; toast "Lesson complete: <lesson>."; step button "Use the sample image" | M4 guide (Tutorial) | approved |
| Tutorial lessons (new) | First terrain (`first-terrain`), Import a heightmap and refine it (`import-and-refine`), Color and render (`color-and-render`); step titles as in `assets/tutorials/*.json` | M4 guide (Tutorial) | approved |
| Tutorial entry points (new) | Take the tutorial (Welcome card), "Three short lessons, about n min.", Start (its button); first-run offer New to Terrane? with "A short tutorial shows the main steps.", "It takes about n minutes.", Start tutorial, Not now (replaces the coach marks; old prefs key `coach_marks_done` counts as answered) | M4 guide (Tutorial) | approved |
| Add Camera View (new) | Add Camera View (button of the Render sheet's empty state and its undo step; hover text "Open a terrain with a height output first.") | M4 guide (Tutorial) | approved |
| Tutorial review fixes (new) | lesson step title "Find your picture" (lesson 3, was "Well done"); tutorial condition kind `document_saved`; probe key `card_stop` of `/panels/tutorial` (the card is the focused stop of the F6 cycle); toast "Finish the open import first." (an import request while the browser, a sheet or a read of another import is open) | M4 guide (Tutorial) | approved |
| Generate heightmap command (new) | Generate heightmap... (File menu item `file.generate`); Generate heightmap (Welcome sheet button, extra button of the Import heightmap browser, button of the Import node's empty state, title of its sheet and its undo step); Generate (the sheet's confirm button); Kind (its segmented control) with Hills, Mountains, Ridged range, Dunes, Island; Seed and New seed (field and button; Width, Depth and Height are reused labels); Preview of the heightmap (the sheet's thumbnail); captions "Make a terrain without a height image.", "Rolling hills over all of the world.", "A mountain range on low foothills.", "Sharp crests and narrow valleys.", "Sand dunes made by the wind on a flat floor.", "An island in the sea, with a beach."; hover text of New seed "Pick another seed for another terrain of the same kind."; toast "Cannot generate: <reason>"; frame Generate; action ids `file.generate`, `file.generate_heightmap` (arguments `kind`, `seed`, `width`, `depth`, `height`, `node`); panel id `generate`; document setting `generate.heightmap` | M4 guide (Generate) | approved |
| Generated heightmap (new) | Generated heightmap (inspector section of a generated chain); "<Kind>, seed <n>." (its line); New seed (its button and undo step); Save as heightmap... (its button and the action `file.save_heightmap`); Save as heightmap (title of its file browser), Save (its confirm button), PNG images (its filter); toasts "Saved <file>.", "Cannot save the heightmap: <reason>", "There is no generated heightmap to save."; action id `file.save_heightmap_to` (argument `path`); hover texts "Make another terrain of the same kind.", "Save the height as a 16-bit PNG that you can import again." | M4 guide (Generate) | approved |
| Import empty state (new) | "No height image yet.", "The height image cannot be read." (first line); "Choose a file, or generate a heightmap in its place." (second line); Choose file... (button; Generate heightmap is the row above); hover texts "Choose a height image for this Import node.", "Put generated hills, mountains, dunes or an island in place of this node." | M4 guide (Generate) | approved |
| Generate heightmap, review fixes (new) | High (the sheet's top-height field, was Height: the reused label of Import settings; the fields show their unit, "8192 m"); thumbnail states "Making preview..." (while it is computed, was "Preview") and "No preview" (it cannot be computed); toasts "<n> wire(s) from the Import node's Mask and Color were removed: the generated heightmap has no such output." and "Cannot generate: the Import node has a height image. Generate heightmap replaces an Import node without one."; node notes "Ridged foothills under the range." (Mountains), "The sea at the world's sea level, plus lakes inland." (Island's Water Bodies), "Sand colours from dark troughs to bright crests." (Dunes' Palette Map); the saved heightmap's sidecar `<file>.png.json` (keys `min`, `max`, `px_m`); probe key `saved/pixel_m`; tutorial condition kind `node_missing`; lesson 2 step texts "If you do not have an image, click Generate heightmap in that window.", "Select a kind and click Generate, or click Use the sample image.", "The 3D view shows your terrain with color.", "Blur removes noise and small steps from the surface." | M4 guide (Generate) | approved |
| Guide 2 graph hints (new) | Graph hints (Help menu item with a check mark, its help "Show tips and suggestions on the graph."; action `help.graph_hints`, pref `ui.graph_hints`); card Start here with "Add a first node to make a shape." and "Or press Tab to find any node."; buttons Add Landform, Add Noise (approved node labels after "Add"), Start the lesson; port tooltip words "<port> input.", "<port> output.", "Optional.", "Takes one wire.", "Takes many wires.", "Takes Height and Mask wires too.", Connect to:, Connect from: and the kind sentences "Heights in metres.", "A value from 0 to 1 at each point. White is 1, black is 0.", "One number at each point.", "A direction at each point.", "A color at each point.", "Lines and curves, such as roads and rivers.", "Single points, such as trees and rocks.", "Many named masks in one wire."; chips Add next: and "Add next: <node>" (also the card menu submenu Add next); probe `/panels/graph/hints` (keys `on`, `start_card`, `chips`, `tooltip`); data file `assets/guide/chains.json` (its `why` sentences) | Guide 2 (graph hints) | approved |
| Guide 2 lessons (new) | lesson titles Build a terrain from scratch (`from-scratch`) and How nodes work (`how-nodes-work`); their summaries "Make a terrain from an empty graph.", "Add nodes, connect them, add erosion, water and color, and build it.", "Learn how ports, wires, masks and seeds work.", "Learn what the preview and the build do."; step titles of lesson 4 Start an empty document, Add a Landform node, View the Landform, Change the kind, Add a Noise node, Make the hills lower, Add a Layer Stack node, Connect the Landform, Connect the Noise, View the layers, Add water erosion, Add rock slides, Add water, Raise the sea, Add color, Use natural colors, Color the water, Connect the water depth, Mark the height for the build, Mark the color for the build, View the result, Show the water, Save your terrain, Build the terrain; step titles of lesson 5 Open a template, Inputs and outputs, Kinds of data, Follow the data, One output, many wires, Read a mask, Use a mask, Change a seed, Viewed node and Output, Preview and build, Only changed nodes run, Read the help of a node; step button Do it for me (runs `graph.insert` or `graph.connect_types`); hidden action `graph.connect_types` (keys `from`, `to`, `add_to`) and its refusals "There is no <node> node.", "These ports need a Convert node.", "This wire makes a loop.", "The node type is not installed.", "The node type has no such port."; tutorial condition kinds `edge_added` (keys `from`, `to`, each with `type` and `port`) and `param_is` (keys `type`, `param`, `value`); lesson target key `port` (`in:<id>`, `out:<id>`) next to `node_type`; Welcome caption "Five lessons, about n min." (was "Three short lessons, about n min."); the end of the Output warning when another input of the Output has a wire: " Below Write in the inspector, click <port>." | Guide 2 (lessons) | approved |
| Map lessons (new) | Maps (group of the Tutorials window); lesson titles Make a topographic map (`topographic-map`), Make a 3D picture (`3d-picture`), Make a weather map (`weather-map`), Make a life and civilization map (`life-and-civilization`) and their summaries; parts of the lesson card "Nodes in this graph (<n>)", "Not in this graph"; words Needed, Optional, "Other choice: <node>"; buttons Try without it, Use it again, "Replace with <node>" (the first two are also undo steps); words above the graph cards Optional, Other choice; In map types (Node guide); tutorial condition kind `bypass_is` (keys `key`, `on`); optional `key` in the conditions `node_selected`, `node_viewed`, `param_changed`, `param_is` and in the target `node_type`; document setting `guide.graph` (keys `map`, `nodes`, `wires`); data files `assets/guide/map_types.json`, `assets/guide/map_notes.json` | Map lessons | approved |
| Generate heightmap kinds (new) | Six kinds after Island, with ids: Uniform (`uniform`), Continent (`continent`), Archipelago (`archipelago`), Atoll (`atoll`), World map (`world`; the label is not "World", which the app uses for the world settings), Equirectangular (`equirectangular`); their captions "Even relief over all of the world, with edges that join with no seam.", "A large land with mountains and lowlands, in the sea.", "Many islands of different sizes in the sea.", "A ring of low islands around a shallow lagoon, in a deep sea.", "Continents and islands in oceans, with east and west edges that join.", "A planet map in longitude and latitude, with east and west edges that join."; node notes "Even relief. Period sets the size of the hills, Amplitude their height.", "Joins the edges, so copies of the terrain fit side by side.", "The sea floor around the continent.", "The continent. Size and Height shape it; Seed gives another coast.", "The mountains of the continent. They stay on the land.", "The islands: the high points of the noise are above the sea.", "Lifts the middle, so the islands come together there.", "Keeps most islands low and makes the high ones into mountains.", "The deep sea floor.", "The reef ring. The curve makes the rim and the lagoon; Height puts the rim near the sea.", "The continents and oceans.", "Joins the edges, so the map wraps from east to west.", "Makes the coasts, the shelf and the mountains from the noise.", "Noise on a sphere: the map wraps and the poles are right."; the sheet's note "Use a world twice as wide as it is deep for true shapes."; probe keys `tiles` and `aspect_note` of `/panels/generate`. Change to the approved row "Generate heightmap command (new)": the Kind segmented control becomes a grid of tiles (kit Thumbnail, a picture of each kind), with the same Kind label | Generate kinds (owner request "add to the heightmap generator the next types") | approved |
| Workspace layout (new) | Viewport toolbar (a fixed bar above the 3D picture), Camera gizmo, Node library, Properties (the panel title of the inspector; the tabs Node, Build and View stay), Sun (menu of the viewport toolbar; the word of the View tab section), Mini map, Maximize viewport, Maximize graph, Show graph panel, Reset layout, All (filter pill), In graph, Open in Node Guide, Changed, "+<n> inputs, +<n> outputs"; reused: Favourites, Recent, Frame All, Render..., Display mode, Lit, Layers, Ortho, Persp, NW, N, NE, W, Top, E, SW, S, SE; action ids `view.graph_panel`, `view.maximize_viewport`, `view.maximize_graph`, `view.minimap`, `view.reset_layout` (shortcuts Ctrl+Alt+G, Ctrl+Alt+V, Ctrl+Alt+E, Ctrl+Alt+M, Ctrl+Alt+0); prefs key `ui.layout` (keys `version`, `library` with `width` and `state` open, rail or hidden, `properties` with `width` and `visible`, `graph` with `height_frac` and `visible`, `maximized` viewport or graph, `minimap`) | Workspace layout (spec section 11; owner reply "Approve layout", 2026-12-24) | approved |
| Workspace layout help texts (new) | command palette lines "Show or hide the node graph below the 3D view.", "Let the 3D view fill the centre, or restore the sizes.", "Let the node graph fill the centre, or restore the sizes.", "Show or hide the mini map of the node graph.", "Default panel sizes, with every panel shown."; AccessKit name of the document name in the menu bar "<name>, unsaved changes"; probe `/ui/layout` (keys `library`, `library_width`, `properties_width`, `graph_height`, `graph_visible`, `maximized`, `minimap`, `sheet`, `forced`, `saved`) | Workspace layout L1-L3; owner reply "Approve texts", 2026-12-25 | approved |
| Workspace layout cards and graph header (new) | card status word "Done" (was "OK"; the word of the Tutorials captions); the singular forms of the folded row "+1 input", "+1 output" (and "+<n> inputs" or "+<n> outputs" alone when the other side has none); status bar notice "New nodes have no card preview, because the graph has more than 40 nodes."; graph header buttons Tidy layout, Frame All, Mini map, Maximize graph (reused words; the button of `graph.tidy` uses the action title Tidy layout; each hover text is the label with the key caps Ctrl L, F, Ctrl Alt M, Ctrl Alt E); the AccessKit button of the folded row has the row text and the state expanded or not; probe keys `/panels/graph/open` (the cards with an open folded row), `/panels/graph/minimap`, `/panels/graph/legend` (`header` or `canvas`); HitRegistry values `open`, `folded` (disclosure role of the folded row) and "<n> cards" (thumbnail role of the mini map) | Workspace layout L5-L6; owner reply "approve" and "Both", 2026-12-26 | approved |
| Workspace layout library and properties (new) | Nodes tab: note of the Favourites pill with no favourites "No favourites yet. Click the star of a node to add it."; note of the Recent pill with no recent nodes "No recent nodes yet. Nodes you add appear here."; the pills All, Favourites and Recent are segments (HitRegistry role segment, selected state; AccessKit radio buttons) and a search looks only inside the chosen pill; the caption "Search" over the search field goes away; a node row shows its pack (the part of the type id before the dot, for example "erosion") at the right, or the tag "In graph"; the help card ends with the link "Open in Node Guide" and the key cap F1 (F1 in the search field or over the card opens the Node guide on the highlighted node), in place of its "?" button. Node tab: the link "Open in Node Guide" under the first two sentences of the help text, in place of the "?" button of the header (the hover text of both links stays "Node guide for <node>"); the full help text is the hover text of the two sentences and is no longer at the end of the tab; the toggle "Card preview" beside Presets (the word of the card menu item; one undo step "Card preview"); "Last run" and its time move to the line of the tags; a folded group header that has the name of an optional input without a wire shows "Not connected" when the group starts with a number; kit control Link (AccessKit role link, HitRegistry role button); probe keys `/panels/sidebar/nodes/filter` (`all`, `favourites`, `recent`), `/panels/sidebar/nodes/in_graph`, `/panels/inspector/help`, `/panels/inspector/card_preview`, `/panels/inspector/groups` (`name`, `open`, `trailing`) | Workspace layout L7-L8; owner reply "approve" and "Both", 2026-12-26 | approved |
| Normal map conventions | OpenGL (Y up), DirectX (Y down) | HL1, M3 | approved |
| Rock Layers modes (new) | Per block | HL27, M5 | approved |
| Node actions (new) | Save as preset, Apply preset, Replace with | HL2, HL13, M3 | approved |
| Node menu items (new) | Copy parameters, Paste parameters, Add note, Edit note (the menu shows Add note... and Edit note..., which open a field) | HL13, M3 | approved |
| Preset menu (new) | Presets (inspector button); Delete preset, Show folder (menu items; the menu shows Save as preset... and Delete preset..., which open a sheet); headings Built-in, Saved; built-in Noise presets Rolling hills, Sharp ridges, Branching valleys | HL2, M3 | approved |
| Node menu items (new) | Card preview; its modes Grey, Color ramp, Hillshade, Histogram, Slope and elevation | HL19, M3 | approved |
| Render node options (new) | Orbit, 3D View; Perspective, Orthographic; 1, 4, 16; Beauty Only, All Passes; Off, One, Two; Direction, Time of Day; PNG and EXR, PNG 16-bit, EXR | N20, M3 (Light Bake and Camera View; groups in order: Camera From, Projection, Samples, Passes, Bounces, Sun From (the same two labels as Sun Shadow), Format) | approved |
| Climate node labels (new) | Season (parameter) with Spring, Summer, Autumn, Winter, Whole year; Grid size, Prevailing wind, Full rain, Full snowfall, Day, Time of day, Map (parameters; Latitude, Wind, Wind from, Seed are reused labels); Wind options Auto, Set direction; Map options Rainfall, Snowfall, Temperature, Wind speed, Humidity, Cloud cover, Precipitation, Pressure; outputs Rainfall, Snowfall, Temperature, Wind speed, Wind direction, Humidity, Cloud cover, Rain mask, Snowfall mask, Map, Precipitation, Pressure, Snow on the ground; groups Place, Wind, Season, Masks, Map, Moment; statistics `land_share`, `wind_from_deg`, `land_temperature_c`, `land_rain_mask`, `land_snowfall_mask` | N21b, M5 | approved |
| Climate template (new) | Island with climate (template, file `assets/templates/island-with-climate.terrane`; its Output file name `climate`) | N21b, M5 | approved |
| Hydraulic Erosion droplet options (new) | Droplet flow (parameter) with Independent, Discharge and momentum (its options); River rounds (parameter) | HL23, M5 | approved |
| Live link to Blender (new) | Live link to Blender... (File menu item, action id `file.live_link`); Live link to Blender (its window; panel id and probe `live_link`); Watched folder, Local socket, Status (section headers); Export to a folder, Serve a local socket (switches); Folder (row; Choose folder... is reused) and the browser title "Live link: choose a folder"; Socket (row) with Unix socket, 127.0.0.1; Copy token (button); status lines "Update <n> sent: <w> x <h> pixels with colour, in <t> ms.", "Waiting for a height in the 3D view.", "The 3D view does not show a height, so nothing is sent.", "Listening on <address>. <n> clients."; prefs key `live_link`; files `terrane-live.json`, `terrane-live-<n>.height.f32`, `terrane-live-<n>.color.png` (watched folder, default `$XDG_DATA_HOME/terrane/live-link`), `live-link.json` (connection file in the config folder), `live-link.sock`; hello line `TERRANE-LIVE/1 <token>`, frame mark `TLF1`; thread names `terrane-live-link`, `terrane-live-accept`; Blender add-on Terrane Live Link (`tools/blender-addon/terrane_live_link`) with its sidebar tab Terrane, settings Source (Watched folder, Local socket), Folder, Connection file, Scale, Max vertices per side, buttons Connect, Disconnect, the object and material Terrane Terrain and the image Terrane Color | HL31, M5 | approved |
| Guide 2 node guide (new) | Node guide (window, Help menu item and its help "What each node does and how to connect it.", was "Node reference"; action ids `help.node_reference` and `graph.help` and pane `node_reference` unchanged); "Find in the node guide" (its search field); page headings What it does, Inputs, Outputs, Main settings, All settings (a disclosure), In a chain, Tips; lines "Comes after:", "Goes before:", "No common chain."; port words "required", "optional", "one wire", "many wires", "Takes Height and Mask wires too."; kind sentences "Heights in metres.", "A value from 0 to 1 at each point. White is 1, black is 0.", "One number at each point.", "A direction at each point.", "A color at each point.", "Lines and curves, such as roads and rivers.", "Single points, such as trees and rocks.", "Many named masks in one wire."; chain links "<node>: <output> to <input>"; Open example (button; hover text "Open a small project that uses this node."); "Node guide for <node>" (icon button "?" in the inspector Node tab header and in the help card of the Nodes tab); action argument `type_id` of `help.node_reference`; probe key `example` of `/panels/help`; docs markers `<!-- guide-tips -->`, `<!-- /guide-tips -->` and their heading "Tips:" in `docs/nodes/*.md` | Guide 2 (node guide) | approved |
| Natural Ways names (1.2.7) | Natural Ways, Easy Walking | plan 1.2.7 | approved |
| Settlements names (1.2.7) | Places, Buildings, Fields, Forest Left, Trade Links, People per km2; First farmers, Bronze, Iron; Settlements, Scarcest need; Keep places | plan 1.2.7 | approved |
| Resource Map names (1.2.7) | Natural Ways | plan 1.2.7 | approved |
| Tour of all nodes (new) | Tour of all nodes (row of the Tutorials window; "See every node in one graph.", "Start at any chapter.", "<n> of <m> nodes seen", Find a node); its 13 chapter names (`assets/tour/all-nodes.tour.json`); card buttons Before, After, Go closer, Skip chapter, Open full page; action id `help.tour` (argument `type_id`), probe `/panels/tutorial/tour`, prefs key `tour` | plan 1.1.3 part 6 | approved |
| Node page (new) | In this graph, Look for, How it works, Inputs and outputs, When to use it, When not to use it, Similar nodes (headings); Try <value>, Use default, Show in the tour (buttons); "Only when <condition>.", "Not described yet." | plan 1.1.3 part 6 | approved |
| Globe view (new) | Globe (View menu item, viewport toolbar button, View tab section and switch); action id `view.globe`, shortcut Alt+G, palette text "Wrap the terrain onto a globe."; Relief (View tab slider; Auto is reused); hint "Best with a 2:1 planet map"; disabled and toast texts "Globe: not in the Flat 2D display mode.", "<Tool>: not in the Globe view.", "Relief: set by Auto."; caption "Not in the Globe view." (under Shadows); gesture hints "Drag to turn the globe · Scroll to zoom · Double-click to go to a point"; camera caption "Camera: globe, longitude 30° E, latitude 20.0° N"; hover texts "Wraps the terrain onto a globe.", "Wraps the terrain onto a globe (Alt+G).", "Sets the relief so the heights take 3 % of the globe radius."; project settings `viewport.view.globe`, `viewport.view.globe_relief`, `viewport.globe_camera`; probe `/panels/viewport/globe` | Globe view | approved |
| Relief Shade lights (new) | Three (option of Lights, next to One, the approved Bounces label) | map styles NATURAL | approved |
| Water Tint presets (new) | Night Sea, Bright Lake | map styles NATURAL | approved |
| Value Lines options (new) | Value, Mask edge; Both, Outside, Inside | map styles STYLES (options of Source and of Side) | approved |
| Blender add-on in the package (new) | `share/terrane/blender/terrane_live_link-<version>.zip` (the add-on zip in the Linux package) and `licenses/blender-addon/LICENSE` (its licence text); the summary line of `cargo xtask package` "package: Blender add-on (GPL-3.0-or-later) <path>" | D1, release 1.0.0 | approved 2026-12-26 (owner: "Approve all 5") |

When you approve a row, its names move into the approved tables above (nodes into "Nodes by pack", options into "Option names inside nodes") with the status *approved*. A renamed row gets the new name; the old one can go on the deny-list.

## Proposed names (map styles)

Owner's request of 2026-12-24: a natural colour map, an old map style and an inverse grey style
(design: `docs/dev/map-styles/design.md`). Each lane adds its names here as *proposed*; the
machine-checked rows (node labels, option labels) are also in the tables above, where the names
test reads them.

**Approved by the user on 2026-12-25** (all rows of this section, no changes; the user's reply
was "Approve both", for the map styles names and the globe view names).

### Lane NATURAL

| Name | Where | Status |
|---|---|---|
| Relief Shade | node `render.relief_shade` (row in "render (N20)") | approved |
| Light From, Elevation, Lights, Exaggeration, Strength, Ambient, Highlight, Occlusion, Shadow Color; Color, Shade | settings and output ports of Relief Shade (Elevation, Strength, Occlusion and Color are reused labels) | approved |
| One, Three | options of Lights (row "Relief Shade lights (new)") | approved |
| Night Sea, Bright Lake | Water Tint presets (row "Water Tint presets (new)") | approved |
| Natural map land | curated palette `cur.natural-map-land` | approved |
| Example: map styles, natural archipelago | demo project `assets/examples/map-styles/archipelago.terrane` | approved |

### Lane STYLES

| Name | Where | Status |
|---|---|---|
| Value Lines | node `carto.value_lines` (row in "carto (N19)") | approved |
| Source, Side, Interval, First, Count, Width, Softness, Edge Level, Fade; Value, Mask; Lines | settings, input ports and output port of Value Lines (Interval, Count, Width, Fade, Value and Mask are reused labels) | approved |
| Value, Mask edge; Both, Outside, Inside | options of Source and of Side (row "Value Lines options (new)") | approved |
| Example: carto.value_lines | example project `assets/examples/carto.value_lines.terrane` | approved |

### UI

| Name | Where | Status |
|---|---|---|
| Map style; Natural, Old map, Inverse grey; Applied; "Color the whole map in one step. Undo brings back your colors."; "Add a height output first."; "Green land with relief shade, a dark sea and bright lakes.", "Sepia land on old paper, with ink lines along the coast.", "Dark grey land and light grey water, with a coast line."; Apply map style; "Map style: <style>", Earlier colors; "The sea, lakes and rivers for the map colours."; `map.style` | inspector section (under Refine, on a colour Output and on the nodes of the applied style); its chips; the chip value; its line; caption and disabled hover text; the chips' hover texts; undo step; graph frames; note of the Water Bodies node a style adds; document setting | approved |
| Natural map style, Old map style, Inverse grey map style; `terrain.map_style_natural`, `terrain.map_style_old_map`, `terrain.map_style_inverse_grey` | Terrain menu and command palette; their action ids | approved |
| Export color image..., Export color image; "Save the color output as one image, seen from the top."; Size (1024 px, 2048 px, 4096 px, 8192 px), Format (PNG, WebP, EXR); "<w> x <h> pixels."; Export..., Export, "<format> images"; "Making the image..."; "Saved <file>.", "Cannot export the image: <reason>", "There is no color output to export. Apply a map style first."; "Save the color output as one image file, seen from the top.", "There is no color output yet. Apply a map style first."; `<document>-color.png`; `file.export_color_image`, `file.export_color_image_to` (`path`, `size`, `format`); `export_color` | File menu item and button of the Map style section (File > Export... opens the same sheet); title of its sheet and save browser; its line; its segmented controls; its caption; the sheet's button, the browser's confirm button and filter; progress sheet (with Cancel); toasts; hover texts of the button; default file name; action ids and arguments; panel id | approved |

### Texts added after the first approval

**Approved by the user on 2026-12-26** (all three rows, no changes; the user's reply was
"approve", and "Both" to the question whether it covers the map styles words and the workspace
layout).

| Name | Where | Status |
|---|---|---|
| Map style guide tips (new) | Node guide tips of Value Lines: "Connect a height to Value for contour lines.", "Connect a water mask to Mask and set Source to Mask edge for a coastline.", "Connect Lines to a layer mask of Color Layers."; of Relief Shade: "Connect the final height, and a color map to Color.", "Connect Occlusion to darken the valleys.", "Connect a land mask to keep the sea flat." | approved |
| Map style menu help texts (new) | help texts of the Terrain menu and command palette entries: "Save the color output as one image file." (Export color image), "Color the map with green land, relief shade, a dark sea and bright lakes." (Natural map style), "Color the map with sepia land on old paper and ink lines." (Old map style), "Color the map with dark grey land and light grey water." (Inverse grey map style) | approved |
| Map style graph notes (new) | the node notes in the three style graphs that Apply map style adds: Natural 36 notes, Old map 13, Inverse grey 10 (for example "Strong relief shade with the light from the north-east.", "Sepia tones by height, from the coast to the top.", "Dark greys of the land.") | approved |

## File dialogs of the desktop

The owner asked for the file dialogs of the desktop on 2026-12-27 and approved the words of the
plan on the same day. The last row was approved after the test on the desktop ("bazzite test is
done, approved").

| Name | Where | Status |
|---|---|---|
| "The file dialog is open." (new) | line of the small sheet in the app while the file dialog of the desktop is open; the sheet has the title of the dialog and the button Cancel | approved |
| Choose folder... (approved label, new place) | button under Output folder in the Build tab | approved |
| "Choose the folder for the build files." (new) | hover text of that button | approved |
| Build: choose a folder (new) | title of its dialog, like "Render: choose a folder" | approved |
| Browse..., "Choose a picture", Pictures (texts of New from Image in 1.0, new place) | button beside Use in the Reference overlay card; title and file type of its dialog | approved |

## Update check

**Approved by the user on 2026-12-27** ("Approve update check"; the reasons in the last row: "Approve reasons").

| Name | Where | Status |
|---|---|---|
| "Terrane <version> is available. You have <version>."; Update, What is new, Later, Skip this version | toast of a newer version; its buttons | approved |
| "Downloading Terrane <version>: <n> %" | toast of the download (with the reused button Cancel) | approved |
| "Terrane <version> is installed. Restart to use it."; Restart | toast after the update; its button | approved |
| "The update failed: <reason>. Your version did not change." | toast | approved |
| Check for updates; `help.check_updates`; `update` | Help menu and command palette; action id; panel id | approved |
| "You have the newest version.", "Cannot check for updates: <reason>" | toasts of Help > Check for updates | approved |
| Check for updates (approved label, new place) | button under the version in the About Terrane window (asked for by the owner on 2026-12-27) | approved |
| Check for updates at start; "Asks GitHub for the newest version. Nothing about your projects is sent." | switch in Settings > Appearance; its line and the help text of the menu item | approved |
| Reasons: "the connection to GitHub failed", "GitHub answered with an error", "curl is not installed", "the download is damaged", "the new version does not start on this computer", "the files cannot be written"; for a full disk the words of the system | the <reason> of "The update failed" and "Cannot check for updates" | approved |

## Connect the inputs of a new node

**Approved by the user on 2026-12-27** ("Approve words and plan").

| Name | Where | Status |
|---|---|---|
| "Connected: <inputs>." (new) | message (toast and graph message) after an add that connects more than one input; <inputs> are the labels of the inputs, for example "Connected: Value, Flow." | approved |
| "Not connected: <inputs>." (new) | the same message, for the required inputs without a source, for example "Connected: A, Mask. Not connected: B." | approved |

## Suggestions under the selected node

**Approved by the user on 2026-12-27** ("Approve words and plan"). They use the switch
**Help > Graph hints**.

| Name | Where | Status |
|---|---|---|
| "Connect from:" (reused), "Add next:" (reused), "Connect to:" (reused) | captions of the rows of buttons under the card of the selected node | approved |
| `<node>, <port>` (new) | button of a wire to a card that is in the graph, for example "Hydraulic Erosion, Height"; a button that adds a node has the node label only | approved |
| `Connect to: <node>, <port>` / `Connect from: <node>, <port>` / `Connect from: <node>` (new) | accessible names and script labels of the buttons and menu items; "Add next: <node>" stays | approved |
| Connect to, Connect from (new) | submenus of the card menu, before Add next; their items have the text of the buttons | approved |
| Open Build tab (new) | button under an Output card with a wire, and item of its card menu; it opens the Build tab and starts no build | approved |

New keys of the probe `/panels/graph/hints`: `chips_place` (`row`, `column` or null), `connect`
(the wires that can be suggested for the node), `connect_chips` (the wires with a button) and
`ghosts` (the dotted wires on the screen). A wire is written `<node>:out:<port>><node>:in:<port>`;
a new node is written `+<type id>`. The key `chips` stays as it was: the type ids of Add next.

## Groups and filters of the node list

**Approved by the user with the plan of version 1.1.3.** The labels and help sentences of the
groups, graph types and uses are in `assets/guide/catalog.json`.

| Name | Where | Status |
|---|---|---|
| Make ground, Combine and edit, Erosion and rock, Water, weather and life, Masks and measures, Paths and roads, Color and light, Output and wires; Other (new) | headings of the Nodes tab and the Node guide, in place of the category headings; Other is for a node without an entry | approved |
| Topographic map, 3D picture, Weather map, Life and civilization map, Planet or tile (new) | menu Graph type | approved |
| Mountains and rock, Rivers and lakes, Coasts and islands, Deserts and canyons, Snow and ice, Plants, fields and roads, Imported terrain, Any terrain (new) | menu Used for | approved |
| Filter, Graph type, Function, Used for, Inputs and outputs, Input, Output, Needs, Nothing, Two or more inputs, Fits the selected node, Off, After, Before, Ready in this graph, Clear filters, "<n> nodes" (new) | Filter button and its popover | approved |
| "Select a node in the graph first.", "Each required input has a source in your graph.", "Nodes with this input", "Nodes with this output", "Search word: <word>" (new) | texts and hover texts of the popover | approved |
| "After <node>", "Before <node>", "After: no node", "Before: no node", "Input: <kind>", "Output: <kind>", "Needs: <kind>", "Remove filter <name>" (new) | chips and their accessible names | approved |
| Main nodes, Optional nodes, Usual next, Usual before, Other nodes that fit (new) | headings of a filtered list | approved |
| "No node matches", "Remove a filter to see more nodes.", "Enter adds the filter", "No filter has this name." (new) | empty list and the line under the search field | approved |
| "Needs: <inputs>.", "Needs: a Send node." (new) | help card of the Nodes tab | approved |
| Any; "1 node" (new) | first entry of each menu; the count for one node | approved |

Search words of the Nodes tab, the Node guide, quick-add and the stack: `map:`, `fn:`, `use:`,
`in:`, `out:`, `needs:`, `pack:`, `after:selected`, `before:selected`, `ready:yes`. A value is a
menu label in lower case with hyphens; its start is enough (`map:3d`). Action id
`library.filter` (argument `words`). Probe keys `/panels/sidebar/nodes/filters` and
`/panels/help/filters` (`words`, `count`, `chips`, `matches`, `open`, `menu`, `paused`).

## Words for a failed node

The user approved these words on 2026-12-27 ("Approve words and plan"). The texts are in
`crates/terrane-app-core/src/failure.rs`. The card line and the pop-up are in
`crates/panels/terrane-panel-graph/src/canvas/why.rs`. The action `graph.failure` is also in the
Graph menu, because the command palette lists the items of the menus. Probe key
`/panels/graph/failure` (`node`, `rows`, `fix`).

| Name | Where | Status |
|---|---|---|
| Why it failed | Pop-up title, card menu item, accessible name of the reason on the card, disclosure in the inspector, label of the action `graph.failure` | approved |
| Explain why the selected node has no result. | Help text of the action in the command palette | approved |
| What / Where / When / Why / How to fix | Row labels in the tooltip, the pop-up, the inspector and the copied text (the tooltip leaves out How to fix) | approved |
| `No <port> input` | Card line: a required input has no wire | approved |
| `Check <setting>` | Card line: a setting is not valid | approved |
| Not enough memory | Card line: memory limit | approved |
| File problem | Card line: file error | approved |
| Cannot compute | Card line: other failure | approved |
| Node fault | Card line: the node itself has a fault | approved |
| `<node> failed` | Card line of a blocked node; names the first node that failed | approved |
| `<node> has no result.` | What row, for failed and blocked nodes | approved |
| `<node>, input <port>` / `<node>, setting <setting>` / `<node>, before this node` | Where row. For large previews add: `tile at x <x>, y <y>` | approved |
| `<n> s ago, in the <res> px preview` (also min, h) | When row | approved |
| `The input <port> has no wire.` | Why row, inspector banner, Issues | approved |
| `The setting <setting> is not valid: <reason>.` | Why row, inspector banner, Issues | approved |
| `The node needs <n> GB, which is more than the free memory.` | Why row, inspector banner, Issues | approved |
| `The node has a fault: <message>.` | Why row, inspector banner, Issues | approved |
| `<node> failed, so this node has no result.` | Why row and banner of a blocked node | approved |
| `Connect a <kind> output to <port>.` | How to fix | approved |
| `Change <setting>, or reset the parameters.` | How to fix | approved |
| Use a lower preview resolution. | How to fix (memory) | approved |
| Make sure that the file exists and that you can open it. | How to fix (file) | approved |
| Change the settings or the inputs, then try again. | How to fix (other failure) | approved |
| Try again. If it fails again, copy the details and report the problem. | How to fix (node fault) | approved |
| `Repair <node> first.` | How to fix (blocked node) | approved |
| Try again / Reset parameters / `Select <node>` | Buttons in the pop-up and the inspector | approved |
| Copy details | Button in the pop-up and in the inspector | approved |
| Details copied. | Toast | approved |
| `The preview could not run: <reason>.` | Toast for an error that names no node | approved |

## Sea level side view

The user asked for the view and its line on 2026-12-28. It adds no visible words: the line shows
only the height and the percentile, for example `120 m · 35%`.

| Label | Where | Status |
|---|---|---|
| Sea level side view | Accessible name and script label of the view under Sea level | approved |

## Notices of version 1.1.3

The user approved the first two texts on 2026-12-28 ("Approve all for v1.1.3").

| Text | Where | Status |
|---|---|---|
| "Preserve volume lifts the ground by <n> m. Much material goes into the sea." | Notice of Hydraulic Erosion; the second sentence only when the ground reaches the sea level | approved |
| "Skirt has no effect when Mask has a wire." | Notice of Output | approved |
| "Index asks for wire <n> of More, which is empty; wire <m> is used" | Notice of Switch, as the notice for an index after the last wire | approved |

## Words of version 1.1.4

The user approved these words on 2026-12-29 ("Approve all words"). The words for a failed node,
for a dragged wire and for the debug mode have their own sections.

| Text | Where | Status |
|---|---|---|
| Deepest cut | Setting of River Channel; new nodes start with 30 m, a missing value is 0 | approved |
| "The river follows the ground and does not cut deeper than this, except where a guide crosses a high rim. 0 is the river of older projects." | Help of Deepest cut | approved |
| "The guide crosses a rim. The river cuts <n> m deeper than Deepest cut." | Notice of River Channel | approved |
| The Node Guide page of River Channel: the lines for Meander steps, Migration rate, Cutoffs, Graded profile, Deepest cut, the Water and Oxbows outputs, "Look for" and "Do not use it", and the note of its example | `docs/nodes/water.md`, `assets/examples` | approved |
| Rill depth: By pixel, In metres | Setting of Rill Lines; new nodes start with In metres, a missing value is By pixel | approved |
| "By pixel: large pixels give deeper rills. In metres: the depth changes much less with the pixel size, so a preview is nearer to the build." | Help of Rill depth | approved |
| "The world has another shape than this image, so the image is stretched." | Notice of Import | approved |
| Fit inside world | Button of that notice; the choice of the setting Fit | approved |
| "No mask has the name <name>. Selected is empty." | Notice of Mask Set Split | approved |
| "The button adds a new Path node and connects it to Route." | Node Guide: Assist route of Route Grade | approved |
| The lines of the debug report, the log and the crash file, for example "Memory: 733 MB now" | `crates/terrane-app-core/src/debug/` | approved |

The text of the progress squares of a preview (`crates/terrane-app-core/src/squares.rs`) was
approved with the final sketch of the squares:

| Text | Where | Status |
|---|---|---|
| "`<n>` of `<m>` nodes" (always "nodes") | Beside the squares while a preview calculates: finished nodes and all nodes that this preview runs | approved |
| Calculation progress | Setting in Settings > Appearance: the place of the squares | approved |
| Graph bar / Status bar | Choices of Calculation progress; Graph bar is the default | approved |
| "Where the squares of the nodes show while a preview or a build calculates." | Note under the setting | approved |

The words of the setting are constants of `ProgressPlace` in
`crates/terrane-app-core/src/state/prefs.rs`. The probe `/panels/settings` has `progress_place`
(`graph_bar` or `status_bar`).

## Salt water and fresh water

The owner approved the names of this section with `docs/dev/v127/approve.md` on 2026-12-31.

| Name | Where | Status |
|---|---|---|
| Salt water (new), Fresh water | outputs of Water Bodies | approved |
| Salt water, Fresh water (new use) | inputs and color settings of Palette Map and Photo Gradient | approved |
| Salt water (new use) | output of Mask Set Split | approved |
| Rainfall, Snowfall, Temperature (new use) | inputs of Water Bodies, as the outputs of Climate | approved |
| Salt lakes (new) | setting of Water Tint | approved |
| Salt lake (new) | choice of the setting Water Type of Water Tint | approved |
| Water (new use) | group of the water settings of Palette Map and Photo Gradient | approved |
| Water depth (new use) | input of Palette Map and Photo Gradient, as the output of Water Bodies | approved |
| Full depth (new) | setting of Palette Map and Photo Gradient | approved |
| Full Depth (new) | setting of Water Tint | approved |
| Depth Shading (new) | setting of Water Tint | approved |

## Missing nodes

The user approved these words on 2026-12-28 ("Approve all for v1.1.3"). The rules are in
`crates/terrane-app-core/src/wiring/missing.rs`, the line under the card in
`crates/panels/terrane-panel-graph/src/canvas/missing.rs`.

| Text | Where | Status |
|---|---|---|
| Add missing nodes | Graph menu, card menu, command palette, undo step; the action `graph.add_missing`; the setting in Settings > Appearance > Graph | approved |
| Adds and connects the nodes that the selected node needs. | Help text of the action | approved |
| "Added: <nodes>." | Message after the action; "Not connected: <inputs>." can follow it | approved |
| "No node can supply this input. Connect it yourself." | Refusal of the action | approved |
| "Select a node in the graph first." | Refusal of the action | approved |
| "Palette Map turns the slope into colors." | Reason in the chains table (`why`), tooltip of a suggestion | approved |
| "Missing: <inputs>." | Line under the card of a selected node that has an open required input | approved |
| Add `<node>` / Add `<n>` missing nodes / Connect | Main button of the line: one new node, more new nodes, or only wires | approved |
| "Adds <nodes>, and connects them." / "Connects <inputs> to nodes in the graph." | Tooltip of the button | approved |
| "Adds <node>, and connects it." | The same tooltip for one node | approved |
| "Missing: File." / "Path." / "Strokes." / "Channel." / "Towns." | The same line for what only the user can give (`content` in the chains table) | approved |
| "Choose file..." (reused) / "Edit in viewport" (reused) | Button of the line for a file, a path, towns or strokes | approved |
| "Missing: <inputs>. No node can supply this input. Connect it yourself." | The line when no node of the program fits | approved |
| Add `<node>` and missing nodes | Undo step of a new node with the setting Always | approved |
| Graph | Section in Settings > Appearance | approved |
| Ask / Always / Never | Choices of the setting Add missing nodes | approved |
| "A new node can need other nodes. Ask shows a button under its card." | Note under the setting | approved |
| "No ground is below the sea level. This node changes nothing." | Notice of Coastline Shaper, Coastal Fetch and Pack Ice on ground that is all above the sea level; of Water Bodies only when it also finds no water | approved |
| Image size | First row of Landform and Noise, World section, Build tab, undo step | approved |
| Width, px / Height, px | Fields of the image size | approved (picture of the plan) |
| "<n> m for each pixel" / "All nodes use this size." | Captions of the image size | approved |
| Presets (reused) | Menu of image sizes in the Build tab | approved |

New keys of the probe `/panels/graph/hints`: `missing` (the text of the line, or null) and
`missing_buttons` (the labels of its buttons, or null). While the pointer is on the button,
`ghosts` has the wires that it makes, each as `missing:<input>`. The probe `/panels/settings` has
`add_missing`.

## A wire on an input that has one

The user approved these words on 2026-12-28 ("Approve all for v1.1.3"). The rules are in
`crates/terrane-app-core/src/wiring/combine.rs`, the text at the pointer and the bar in
`crates/panels/terrane-panel-graph/src/canvas/combine.rs`.

| Text | Where | Status |
|---|---|---|
| Combine / Replace | The two choices under the card after a drop on a wired input; undo steps | approved |
| "Combine with `<node>`" / "Adds a layer to `<node>`" / "Replaces `<node>`" | Text at the pointer while you hold the wire over the input | approved |
| "Shift: replace" | Second line of that text | approved |
| "Adds a mask to `<node>`" | The same text for one more wire on Combine Masks or Mask Collector | approved |
| "Switch keeps both and shows one." | The same text when a Switch keeps the two sources | approved |
| Combine input | Submenu of the card menu: the wired inputs, and for each the outputs that can come to it | approved |
| "Joins two or more masks into one." | Help of Combine Masks | approved |
| Operation: Union, Overlap, Subtract, Average | Setting of Combine Masks | approved |
| "Union keeps all areas. Overlap keeps only the areas that all masks have. Subtract removes the other masks from the first one. Average takes the mean value." | Help of Operation | approved |
| "An input takes one wire. A second wire adds a node that combines both." | Step "Use a mask" of the lesson How nodes work | approved |
| "Combine Masks joins the steep areas with other masks." / "Combine Masks joins the area in the line with other masks." / "Mask Blend shows B in each area of the joined mask." | Reasons in the chains table (`why`), tooltips of suggestions | approved |
| "Connect an output to an input and keep the source that is there." | Help text of the hidden action `graph.combine` (keys `from`, `to`, `moved`, `choice`: `auto`, `combine` or `replace`) | approved |

New probe `/panels/graph/combine`: `bar` (`combine`, `replace` or null: the choice that is
present under the card), `node` (the card that has the bar) and `label` (the lines at the pointer).

## Relief in the color image

New names of the sheet "Export color image" and of Palette Map. The owner approved them before 1.1.6.
The texts are in `crates/panels/terrane-panel-sidebar/src/export_color.rs`,
`crates/terrane-app-core/src/map_style/mod.rs` and `crates/packs/terrane-pack-color/src/common.rs`.

| Name | Where | Status |
|---|---|---|
| Land heights | Choice of the setting Range of Palette Map | approved |
| Show relief | Check box of the sheet "Export color image" | approved |
| "Shades the mountains and spreads the land colors. Turn it off for a game engine or Blender." | Line below the check box | approved |
| "These colors already have a finished look." | The same line for a map style, for a Map Sheet and for colors with light in them: the check box is disabled | approved |
| "Add a height output first." | The same line when the project has no height output: the check box is disabled. The text is approved for the section Map style | approved |
| `relief` | Argument of `file.export_color_image_to` (true or false), key of the probe `/panels/export_color` and of its `last` | approved |

## Waves in the color image

More new names of the same sheet. The owner approved them before 1.1.6. The texts are in
`crates/panels/terrane-panel-sidebar/src/export_color.rs`, `crates/terrane-app-core/src/map_style/mod.rs`
and `crates/terrane-app-core/src/map_style/water_look.rs`.

| Name | Where | Status |
|---|---|---|
| Show waves | Check box of the sheet "Export color image" | approved |
| "Paints the water with waves and foam. Turn it off for a game engine or Blender." | Line below the check box | approved |
| "Add Water Bodies first." | The same line when the project has no water: the check box is disabled | approved |
| `waves` | Argument of `file.export_color_image_to` (true or false), key of the probe `/panels/export_color` and of its `last` | approved |
| "These colors already have a finished look." | The same line as for Show relief, for Old map, Inverse grey and a Map Sheet: the check box is disabled | approved |
| "Export the color image at once: `path`, optional `size`, `format`, `relief` and `waves`." | Help text of `file.export_color_image_to` | approved |

## Debug mode

The user approved these words with the plan of version 1.1.4. The texts are in
`crates/panels/terrane-panel-shell/src/debug.rs` and `crates/terrane-app-core/src/debug/`.

| Name | Where | Status |
|---|---|---|
| Debug mode; `help.debug_mode`; `ui.debug_mode` | Help menu item with a check mark, command palette; action id; pref | approved |
| "Show times, memory and errors, and write a log file." | Help text of Debug mode | approved |
| Debug; `debug` | Title of the window, button in the status bar; panel, pane and probe | approved |
| "Open the Debug window." | Tooltip of the button in the status bar | approved |
| Frame time: Last, Median, Slowest 10 % | Section and its rows | approved |
| Slowest nodes: Last preview, "No node has run yet." | Section, its row, its text without data | approved |
| Cache: Size, Entries, Hits, Removed (Misses is approved too, but has no use: nothing counts them) | Section and its rows | approved |
| Memory: Now, Highest, Limit for nodes | Section and its rows | approved |
| GPU: Display adapter, Compute adapter, Driver, GPU memory, Jobs, Device losses | Section and its rows | approved |
| Last errors, "No errors." | Section, its text without errors | approved |
| Copy report, Save report..., Show log folder | Buttons | approved |
| "Private names are removed. Read the report before you send it." | Line above the buttons | approved |
| "Report copied.", "Saved <file>.", "Cannot save the report: <reason>", "Cannot write the log file: <reason>" | Toasts; the last one one time for each run | approved |
| Save report, Text files, Save | Title, file type and button of the file dialog | approved |
| "Turn debug mode on for this run."; `--debug`; `TERRANE_DEBUG=1` | Help of the flag; the flag; the variable | approved |
| "Read this report before you send it: Terrane removes the private names that it knows, but one can remain." | First line of the report | approved |
| `<path>`, `<removed>` | In place of personal data in the log and the report | approved |
| `terrane.log`, `terrane.1.log`, `crash.log`, `terrane-debug-report.txt` | File names | approved |

Probe `/panels/debug`: `on`, `open`, `log_path_set`, `errors` (how many) and `slowest_node_type`, `check_running` and
`check_results` (how many).

## Volcano and lava

The owner asked for a volcano node and lava on 2026-12-30, and approved the names before 1.1.6. The rows of the three nodes are in "Nodes by pack".

| Name | Where | Status |
|---|---|---|
| Steep cone, Shield, Cinder cone, Caldera | Options of Shape of Volcano | approved |
| Shape, Placement, Size, Natural height, Height, Crater width, Crater depth, Breach, Breach direction, Gullies, Side cones, Detail, Seed | Settings of Volcano | approved |
| Height, Volcano, Crater | Outputs of Volcano (its input is Base) | approved |
| Flows, Length, Width, Thickness, Runny, Crater lake, Roughness, Seed, Simulation resolution | Settings of Lava Flow | approved |
| Vents; Lava, Heat, Lava thickness | Input and outputs of Lava Flow (Height is reused) | approved |
| Geometry, Crater, Surface; Flow, Surface, Simulation; Colors, Crust | Groups of the settings of Volcano; Lava Flow; Lava Tint | approved |
| Glow, Hot Color, Cool Color, Cracks, Crust Scale | Settings of Lava Tint | approved |
| Lava, Heat | Inputs of Lava Tint (Color is reused) | approved |
| "Lava Flow: the Vents mask is empty, so there is no lava."; "Lava Flow: Width is too small for this Length and Simulation resolution. The flows are N m wide." | Notices of Lava Flow | approved |

### Lava at water

The owner asked on 2027-01-01 that lava stops where it meets the water, and then that lakes do the
same in 1.2.9. The words are new.

| Text | Where | Status |
|---|---|---|
| Stop at water | Setting of Lava Flow (on or off; its id is `stop_at_sea`) | approved |
| Steam | Output of Lava Flow and input of Lava Tint (a mask) | approved |

## Lava in Water Bodies

The owner asked on 2026-12-30 that lava keeps the water away, and approved the names before 1.1.6.

| Name | Where | Status |
|---|---|---|
| Lava | Input of Water Bodies (a mask) | approved |
| "Water Bodies: the flood point (<x> m, <y> m) lies in a hollow with lava, so no lake fills. Move the point into a hollow." | Warning of Water Bodies with Flood = From point | approved |

## Resources and settlements (1.2.7)

The four nodes of the pack `resources` and the new inputs of Road Network. The page for the owner
with each number and each text is `docs/dev/v127/approve.md`; the owner approved it on 2026-12-31. The colors are in `docs/dev/v127/PLAN.md`.

| Name | Where | Status |
|---|---|---|
| Resource Map, Mineral Deposits, Settlements | Labels of the nodes | approved |
| Natural Ways | Label of the node | approved |
| Resources | Heading of the node list | approved |
| "Nodes that show what people need, and where they live." | Help of the heading | approved |
| Resources | Name of the category color, a berry pink | approved |
| Resources and settlements | Chapter of the Tour of all nodes | approved |
| Trade Links, Lakes and Rivers | Inputs of Road Network | approved |
| First Village | Template, file `assets/templates/first-village.terrane`; its frames Land, Water and plants, Resources, People, Map, Outputs; its notes | approved |
| Roads, Towns | Layers of Color Layers in First Village | approved |
| Boats | Layer of Color Layers in First Village | approved |
| Name | Setting of a layer of Color Layers | approved |
| Find a place for a village (`village-place`), "See what people need, where they settle and how villages grow." | Lesson, with its summary and its texts | approved |
| From ore to trade routes (`ore-to-trade`), "See where ore can be, how trade helps villages and where roads go." | Lesson, with its summary and its texts | approved |
| "This rock node gives simple towns: the map uses only its points.", "For towns where people can live, see the template First Village." | Lesson Make a life and civilization map, step Where are the towns | approved |
| "A simple way to place towns: each of its points is a town. Settlements places them where people can live." | Nodes in this graph, Life and civilization map | approved |
| Small tracks | Setting of Road Network | approved |
| Boat Routes | Output of Road Network | approved |

### Resource Map

| Name | Where | Status |
|---|---|---|
| Height, Mask set, Soil, Rainfall, Temperature, Mineral Places | Inputs | approved |
| Snowfall, Harbours and Passes, Natural Ways | Inputs | approved |
| Map, Water, Food, Firewood and Coal, Building Material, Land, Metals and Salt, Total, People, Resource Places, Mask set | Outputs | approved |
| Natural Ways | Outputs | approved |
| Show, Values, Reach, Farm slope, Building slope, Height above water, People on best fields, Temperature, Rainfall, Simulation resolution | Settings | approved |
| Total, Water, Food, Firewood and Coal, Building Material, Land, Metals and Salt, Natural Ways | Choices of Show | approved |
| Within reach, At the place | Choices of Values | approved |
| Rules, Climate, Simulation | Groups of the settings | approved |

### Mineral Deposits

| Name | Where | Status |
|---|---|---|
| Height, Mask set, Rainfall, Temperature, Area | Inputs | approved |
| Snowfall, Volcanic Rock | Inputs | approved |
| Map, Rock Kind, Clay, Stone, Peat, Coal, Copper, Tin, Iron, Salt, Resource Places, Mask set | Outputs | approved |
| Seed, Ore amount, Follow terrain, Patch size, Clay, Stone, Peat | Settings | approved |
| Rock, Ground | Groups of the settings | approved |

### Natural Ways

| Name | Where | Status |
|---|---|---|
| Height, Mask set, Rainfall, Exposure | Inputs | approved |
| Snowfall, Temperature | Inputs | approved |
| Map, Harbours, Passes, Boat Rivers, Resource Places, Mask set | Outputs | approved |
| Natural Ways, Easy Walking | Outputs | approved |
| Harbours, Passes, Boat river | Settings | approved |

### Settlements

| Name | Where | Status |
|---|---|---|
| Height, Mask set, Mineral Places, Area | Inputs | approved |
| Map, Mask set | Outputs | approved |
| Places, Buildings, Fields, Forest Left, Trade Links, People per km2, Town Layer | Outputs | approved |
| Years, Seed | Settings | approved |
| First places, Growth, Smallest distance, Start level, Trade, Outside trade, Places come from, My places, Show, Draw as, Draw towns | Settings | approved |
| First farmers, Bronze, Iron | Choices of Start level | approved |
| Gatherers, Early machines | Choices of Start level | approved |
| Settlements, Scarcest need | Choices of Show | approved |
| History, My places only | Choices of Places come from | approved |
| Houses and fields, Dots | Choices of Draw as | approved |
| X, Y, Kind, People | Columns of My places | approved |
| By itself, Hamlet, Village, Town, City, Deleted | Choices of Kind in My places | approved |
| Growth, Level, Trade, Places, Map | Groups of the settings | approved |
| Keep places | Button | approved |
| Edit settlements | Button of the Inspector that starts the tool Places | approved |
| Edit settlements | Also above the list My places, and in the menu of a right click in the 3D view | approved |
| Add settlement here, Edit settlement | Menu of a right click in the 3D view | approved |
| Turn, New look | Field and button in the card of a place | approved |
| "Turn the settlement", "Size of the settlement" | Names of the two handles on the ring of a place, for screen readers | approved |
| "Edit settlements, My places" | Name of the button above the list, for screen readers | approved |
| Turn settlement, Change size, New look | Names of the steps in Undo | approved |
| Turn, Look | Columns of My places that the list does not show; messages can name them | approved |
| "X 13,000 m", "Y 1,900 m", "Height 412 m" | Caption of the 3D view, for the ground under the pointer | approved |
| Places (`tool.places`, key T), "Add, move and delete villages, towns and cities." | Tool of the 3D view, its bar and its card; all words are in `docs/dev/v127/approve.md`, part 2 | approved |
| Hamlet, Village, Town, City, Ruin | Sizes of the places | approved |

### Notices

| Name | Where | Status |
|---|---|---|
| "Rain: one value everywhere. Connect Climate for a better map." | Resource Map | approved |
| "Trees: one value everywhere. Connect Plant Cover for a better map." (changed in 1.2.8, see the last section) | Resource Map | approved |
| "Water: estimated. Connect Water Bodies for a better map." | Resource Map | approved |
| "No land, so no ore." | Mineral Deposits | approved |
| "Ore amount is 0. The map has no ore." | Mineral Deposits | approved |
| "No ore on this map. This is normal for a small map. Raise Ore amount to {x}." | Mineral Deposits | approved |
| "This map has no rock for ore. Try another Seed." | Mineral Deposits | approved |
| "Too many places. Ore amount {x} is used." | Mineral Deposits | approved |
| "No land, so nobody can live here." | Settlements | approved |
| "No place is good enough. {Water} is missing." | Settlements | approved |
| "Resources: estimated from the height. Connect Mask set of Resource Map to Mask set for a better result." | Settlements | approved |
| "Each place stands for about {n} villages, because the world is large." | Settlements | approved |
| "The limit of {2000} places is reached." | Settlements | approved |
| "No metal here, so people stay at First farmers. Raise Outside trade, or raise Ore amount in Mineral Deposits." | Settlements | approved |
| "No good ground for fields here, so people stay at Gatherers." | Settlements | approved |
| "No coal here, so people lose their machines. Raise Ore amount in Mineral Deposits, or start at Iron." | Settlements | approved |
| "{n} of My places are in water or outside the world. They are not used." | Settlements | approved |
| "My places is empty. Put a place on the map, or set Places come from to History." | Settlements | approved |
| "{n} of My places have more people than their land can feed." | Settlements | approved |
| "{n} points are not towns, so they get no road." | Road Network | approved |
| "Rock and ore do not fit together. Connect Mask set of Mineral Deposits too." | Resource Map | approved |
| "No ore places. Connect Resource Places of Resource Map to Mineral Places." | Settlements | approved |

### Reasons beside suggested wires

| Name | Where | Status |
|---|---|---|
| "Water and trees decide where people can live." | Water Bodies or Plant Cover to a new node | approved |
| "The next node gets all masks." | Mineral Deposits to Natural Ways | approved |
| "Easy ways make a place better." | Natural Ways to Resource Map | approved |
| "People settle where the map is good." | Resource Map to Settlements | approved |
| "People can use the ore near them." | Resource Places to Mineral Places | approved |
| "Harbours and passes help trade." | Natural Ways places to Resource Map | approved |
| "A volcano has volcanic rock." | Volcano to Mineral Deposits | approved |
| "Deep soil gives good fields." | Soil Cover to Resource Map | approved |
| "Calm shore makes a good harbour." | Coastal Fetch to Natural Ways | approved |
| "Roads connect the places." | Settlements to Road Network | approved |
| "Roads go around lakes." | Water Bodies to Road Network | approved |

### Template and lessons

| Name | Where | Status |
|---|---|---|
| Volcano Island | Template; its Output file name is `color` | approved |
| Make a volcano | Lesson (`volcano`); its texts are in `docs/dev/v127/approve.md`, part 10 | approved |
| Make a color map | Lesson (`color-map`); its texts are in `docs/dev/v127/approve.md`, part 10 | approved |
| "Nine lessons, about n min." | Caption on the Welcome sheet (before: "Five lessons, about n min.") | approved |

## Build safety

| Name | Where | Status |
|---|---|---|
| "Not enough memory. This build needs {12.0 GiB}, and {9.0 GiB} is free. {node} needs the most. Close other programs, or use a smaller size." | Build tab, error banner and message | approved |
| Use image width {4096} px | Build tab, button below that banner | approved |
| Use context resolution {2048} px | Build tab, button below that banner | approved |
| Building (start), (plan), (prepare), (tiles), (files) | Build tab, the step of a build | approved |
| "{node} runs now. {3} of {21} nodes are ready." | Build tab, below the progress bar | approved |
| "The simulations run first. The tiles come after them." | Build tab, below the progress bar | approved |
| "{0} of {16} tiles. Elapsed {1:02}, remaining {12:00}." | Build tab, below the progress bar | approved |
| "Cancel: the build stops" | Build tab, progress bar after Cancel | approved |
| "The computer had only {0.9 GiB} of free memory left. Close other programs, or build a smaller image." | Build tab and command line, a build that stops | approved |
| "Not enough memory: {2048} px needs {5.1 GiB}, and {3.0 GiB} is free. The preview stays at {1024} px." | Message in the window | approved |
| "The computer has too little free memory. The preview stays at {1024} px." | Message in the window | approved |
| "not enough memory: this build needs {12.0 GiB}, and {9.0 GiB} is free. {node} needs the most. This fits: --res {4096} or --context-res {2048}. To build anyway, use --force." | Command line | approved |
| "Memory check: must have {n MiB}, free {n MiB}" | Command line, `terrane plan` | approved |
| "build: {node} ({3} of {21} nodes are ready)" | Command line, `terrane build` | approved |

## Words of version 1.2.8: debug mode

The texts are in `crates/panels/terrane-panel-shell/src/debug.rs`,
`crates/terrane-core/src/perf_check.rs` and `crates/terrane-app-core/src/debug/`.

| Name | Where | Status |
|---|---|---|
| Performance check | Section of the Debug window and of the debug report | approved |
| "Fixed projects show how fast this computer is. Your project stays as it is. Do not work in Terrane until the check ends." | Line above the buttons of the section | approved |
| "Wait until the build ends." | The same line while a build runs; the buttons are disabled | approved |
| Noise and landform, Erosion, Water and plants, Settlements and roads, Everything | Names of the checks: buttons, titles of the tables | approved |
| Run all, Cancel | Buttons | approved |
| "<check>, <n> px", "<n> of <m> nodes" | The line while a check runs | approved |
| Node, Total, Highest memory, CPU, GPU | Rows and columns of a table | approved |
| "<n> px: Not enough free memory.", "<n> px: Cancelled.", "<n> px: Left out: the size before took more than 1 min.", "<n> px: Failed: <reason>." | Below a table | approved |
| "Terrane did not end correctly the last time. A report is in the log folder. It stays on this computer." | Message at the start, with the button Show log folder | approved |
| "The build ended without a result. A report is in the log folder. It stays on this computer." | Message after a build that a signal or a crash ended, with the button Show log folder | approved |
| `running-<number>.json`, `terrane-crash-report-<time>-<number>.txt` | File names in the log folder | approved |
| The lines of the crash report, for example "The last run ended without a clean end.", "This report stays on this computer. Terrane does not send it.", "Likely cause: too little memory. Only 0.3 GB of 31.0 GB was free.", "What ran: Preview 1024 px, 5 of 12 nodes" | `crates/terrane-app-core/src/debug/last_run.rs` | approved |
| `--check`; "Run the performance check of debug mode in place of a project: the name of one check, or `all`. Prints a table on stderr and JSON on stdout." | Flag of `terrane bench` and its help | approved |
| "no check `<name>`: use all, <names>" | Error of `terrane bench --check` | approved |

## The mark of a node that no Output uses (version 1.2.8)

The mark is a dashed line in the warning color
around the card. It is a hint and is not in the Issues list. `no_output.rs` of the graph panel
has the rules.

| Name | Where | Status |
|---|---|---|
| "No Output" | Small label on the dashed line | approved |
| "This node does not reach an Output. The build does not use it." | Help text in the tooltip of the card | approved |

## Auto connect and clearer connections (version 1.2.8)

The rules and the sentences are in
`crates/terrane-app-core/src/wiring/check.rs` and in the lists `chains` and `wrong` of
`assets/guide/chains.json`.

### The command

| Name | Where | Status |
|---|---|---|
| Auto connect (`graph.auto_connect`, key Ctrl+Shift+L) | Graph menu, card menu, menu of the empty graph, command palette, undo step | approved |
| "Connects open inputs and repairs wrong wires: of the selected nodes, or of all nodes." | Help of the command | approved |
| "Connected {n} wires, changed {n}, removed {n}.", "Connected 1 wire.", "No wires changed." | Title of the card that the command shows over the graph, or a message when no graph is on the screen | approved |
| Close | Button of that card | approved |

### Lines of the card

| Text | When | Status |
|---|---|---|
| "Connected {Mask set} of {Water Bodies} to {Mask set} of {Plant Cover}." | A new wire | approved |
| "Changed {Flow} of {Palette Map}: now {Flow} of {Water Bodies}, before {Flow} of {Hydraulic Erosion}." | Another source | approved |
| "Disconnected {Water} of {Water Bodies} from {Wetness} of {Plant Cover}." | A wire that goes | approved |
| "This is the last ground before the node." | Reason of a new wire for the height | approved |
| "The output and the input belong together." | Reason of a new wire for two ports with the same name | approved |
| "{Flow} of {Hydraulic Erosion} is from before {Volcano} changed the ground." | Reason | approved |
| "Without this wire, {Soil Cover} looks at the new ground." | Reason, after the sentence above, for a wire that goes | approved |
| "Before, nothing used the result of {Water Tint}." | Reason, after the sentence of the table | approved |
| "{Mask set} of {Plant Cover} has all masks of {Water Bodies} too." | Reason | approved |
| "Water is not wet ground. Without this wire, flat ground is wet." | Reason: Wetness of Plant Cover and Habitat Layers | approved |
| "Plants are not soil." | Reason: Soil of Resource Map | approved |
| "Mask set has this map already, so it counted two times." | Reason: Area of Settlements | approved |
| "Settlements needs the map of Resource Map. Without it, the resources are only estimated." | Reason: Mask set of Settlements | approved |
| "The sea is not fresh water." | Reason: Fresh water of Palette Map and Photo Gradient | approved |
| "Water has the sea too, so the sea got the wrong color." | Reason, the same input | approved |
| "Water has the lakes too, so the lakes got the wrong color." | Reason: Salt water of Palette Map and Photo Gradient | approved |
| "Lakes and rivers are not salt water." | Reason, the same input | approved |
| "The surface is the level of the water, not its depth." | Reason: Water depth of Water Tint, Palette Map and Photo Gradient | approved |
| "The height of the ground is not the depth of the water." | Reason: Water Depth of Water Tint | approved |
| "Water says where the water is, not how deep it is." | Reason: Water Depth of Water Tint | approved |
| "This input is for waves, not for the sun." | Reason: Exposure of Natural Ways | approved |
| "{Color} of {Water Tint} is not connected. Connect Color of Palette Map to Color." | An open input without a clear source | approved |
| "{Palette Map} uses {Hydraulic Erosion}, which is before {Volcano}. So {Palette Map} does not show the new ground. Put {Volcano} before {Hydraulic Erosion}." | Only the user can change this | approved |
| "Nothing uses the result of {Mask Collector}. Connect it, or delete the node." | Only the user can change this | approved |

### Reasons beside suggested wires

| Name | Where | Status |
|---|---|---|
| "Plants grow well near lakes and rivers." | Water Bodies to Plant Cover | approved |
| "The ground with its water is the lowest color layer." | Water Tint to Color Layers | approved |
| "The villages go on top of the ground colors." | Settlements to Color Layers | approved |

### Tooltips, messages and notices

| Text | Where | Status |
|---|---|---|
| "{Lava} input. {Where the lava is.} Takes one wire." and below it "Connect {Lava} of {Lava Flow}." or "Connect it to {Height} of {Water Bodies} or {Value} of {Palette Map}." | Tooltip of a port: the sentences of the Node Guide, else the entries of the chains table (before: "Connect from: Lava Flow.") | approved |
| "Not connected: {Color}. Connect {Color} of {Palette Map} to {Color}." | Message after an added node | approved |
| "Connect {Color} of {Palette Map} to {Color}." | How to fix, in "Why it failed" (before: "Connect a Color output to Color.") | approved |
| "Connects {Height} of {Landform} to {Height}." | Tooltip of the button Connect under a card | approved |
| "Trees: one value everywhere. Connect Mask set of Plant Cover to Mask set for a better map." | Notice of Resource Map (before: "Connect Plant Cover for a better map.") | approved |
| "Points: too many plants for this world. Set Spacing to {16} m or more." ("rocks" for Fragment Scatter and Rock Scatter) | Notice of Plant Cover, Habitat Layers, Fragment Scatter and Rock Scatter | approved |
| "Points: this world is too large for {plants} as points." | The same nodes, when no Spacing is enough | approved |
| The new "Connect" sentences of the ports Mask set, Soil, Mineral Places, Area, Wetness, Fresh water and Flow | `docs/nodes/resources.md`, `life.md`, `color.md` | approved |

## Graph colors

| Name | Where | Status |
|---|---|---|
| Graph colors | Setting in Settings > Appearance, section Graph: the colors of the graph and of the progress squares | approved |
| Standard / Neon | Choices of Graph colors; Standard is the default | approved |
| "Neon shows the graph and the calculation progress in bright colors on a dark background." | Note under the setting | approved |

The words are constants of `GraphColors` in `crates/terrane-ui-kit/src/tokens.rs`. The preferences
and the probe `/panels/settings` have `graph_colors` (`standard` or `neon`).

## The memory for a build (version 1.2.8)

The texts are in `crates/panels/terrane-panel-build/src/tab.rs` and `state.rs`. They show from the
click on Build until the build process starts.

| Text | Where | Status |
|---|---|---|
| "Building (memory)" | Build tab, the first step of a build, on the progress bar | approved |
| "The app gives memory to the build. This can take some seconds." | Build tab, below that bar | approved |
| "The preview and the cards continue when the build ends." | Build tab, below the progress bar of each step | approved |
| "Build cancelled." | Message after Cancel in the first step | approved |

## Masks that go from node to node (1.2.8)

| Text | Where | Status |
|---|---|---|
| "Mask set of {Mineral Deposits, Natural Ways}: now from {Plant Cover}." | Message after an added node that goes between the masks and the next nodes | approved |
| "{Snow Cover} gets no masks from {Water Bodies}. {Volcano} makes a new ground, and the old masks do not fit it." | Card of Auto connect, a notice | approved |

## Build report (after 1.2.8)

The texts are in `crates/panels/terrane-panel-build/src/report.rs`, `crates/panels/terrane-panel-shell/src/debug.rs` and
`crates/terrane-app-core/src/debug/build_report/`.

| Text | Where | Status |
|---|---|---|
| Build report | Part of the Build tab; "Terrane build report" is the first line of the file | approved |
| Time; Memory now; Most memory, build; Most memory, app; Lowest free memory | Facts in that part | approved |
| Memory over time; Build, App, Still free; "Top: 64.0 GiB, all memory" | The graph, its key and its top | approved |
| Steps: Start, Plan, "Prepare, first tile", Tiles, Files | List in that part and table in the file | approved |
| Slowest nodes; "39 s in 3 runs", "3 s, not ready"; "Nodes, first to last tile" | List in that part; the last one when only that time is known | approved |
| "Likely cause: ...", the sentence what to do, "Stopped at: ..." | That part and the file, after a stop | approved |
| Copy report, Save report... | Buttons (the words of the Debug window) | approved |
| Open report folder | Button, also in the message at the start | approved |
| "Report copied.", "Report saved.", "Cannot save the report: ..." | Messages | approved |
| Earlier builds; "No earlier builds.", "Reading..."; "Complete, 1 Jan 23:57" | List in that part | approved |
| Running, Complete, Cancelled, Did not start, Stopped, Failed, Stopped from outside, Terrane stopped | Results in that list | approved |
| "Terrane stopped during the last build. There is a report about it. Terrane does not send it." | Message at the start | approved |
| "The build ended without a result. For a problem, send the report in the log folder: it has all facts. Terrane does not send it." | Message with debug mode on | approved |
| "Build stopped: the system or another program asked the build to stop"; "Build failed: the system or another program stopped it (SIGKILL, 9)" | Messages of the Build tab | approved |
| In short, Result, Most memory, At the end, Settings, "Plan: expected and real", "Nodes, the slowest first", Events, Files, Last lines of the build | Headings and facts of the file | approved |
| Expected; Real, Until now, Until the stop; Least memory, Memory limit, Compute in the build | Table of the plan in the file | approved |
| At, Build, App, Free, Swap, Wait, Working | Columns of the memory in the file | approved |
| `builds`, `terrane-build-<time>-<process>.txt` and `.jsonl`, `terrane-build-report.txt` | Folder next to `logs`, and the files | approved |

Probe `/panels/build` has `build/report`: `result`, `samples`, `steps`, `highest_bytes` and `cause`.
