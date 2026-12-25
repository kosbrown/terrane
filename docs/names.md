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

## Nodes by pack

### basic (N01)

| Label | Type id | Status |
|---|---|---|
| Noise | `basic.noise` | approved |
| Constant | `basic.constant` | approved |
| Field Math | `basic.field_math` | approved |
| Mask Blend | `basic.mask_blend` | approved |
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
| Mask Collector | `life.mask_collector` | approved |
| Mask Split | `life.mask_split` | approved |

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

### weather (N18)

| Label | Type id | Status |
|---|---|---|
| Pigment Transport | `weather.pigment_transport` | approved |
| Mineral Staining | `weather.mineral_staining` | approved |

### carto (N19)

| Label | Type id | Status |
|---|---|---|
| Map Sheet | `carto.map_sheet` | approved |
| Value Lines | `carto.value_lines` | proposed 2026-12-24 (map styles, lane STYLES), awaiting approval |

### render (N20)

| Label | Type id | Status |
|---|---|---|
| Light Bake | `render.light_bake` | approved |
| Camera View | `render.camera_view` | approved |
| Relief Shade | `render.relief_shade` | proposed 2026-12-24 (map styles, lane NATURAL), awaiting approval |

### climate (N21b (end phase M5))

| Label | Type id | Status |
|---|---|---|
| Climate | `climate.climate` | approved |
| Weather State | `climate.weather_state` | approved |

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

## Tools, views and panels

| Kind | Names | Status |
|---|---|---|
| Viewport tools | Navigate, Move, Path, Paint, Region | approved |
| Paint modes | Paint, Erase, Raise, Ridge, Carve, Flatten | approved |
| Editor views | Graph, Stack | approved |
| Sidebar tabs | Nodes, Templates, Colors, Outline | approved |
| Inspector tabs | Node, Build, View | approved |
| Sheets and overlays | Welcome, Variations, Render, Reference overlay | approved |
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
| Normal map conventions | OpenGL (Y up), DirectX (Y down) | HL1, M3 | approved |
| Rock Layers modes (new) | Per block | HL27, M5 | approved |
| Node actions (new) | Save as preset, Apply preset, Replace with | HL2, HL13, M3 | approved |
| Node menu items (new) | Copy parameters, Paste parameters, Add note, Edit note (the menu shows Add note... and Edit note..., which open a field) | HL13, M3 | approved |
| Preset menu (new) | Presets (inspector button); Delete preset, Show folder (menu items; the menu shows Save as preset... and Delete preset..., which open a sheet); headings Built-in, Saved; built-in Noise presets Rolling hills, Sharp ridges, Branching valleys | HL2, M3 | approved |
| Node menu items (new) | Card preview; its modes Grey, Color ramp, Hillshade, Histogram, Slope and elevation | HL19, M3 | approved |
| Render node options (new) | Orbit, 3D View; Perspective, Orthographic; 1, 4, 16; Beauty Only, All Passes; Off, One, Two; Direction, Time of Day; PNG and EXR, PNG 16-bit, EXR | N20, M3 (Light Bake and Camera View; groups in order: Camera From, Projection, Samples, Passes, Bounces, Sun From (the same two labels as Sun Shadow), Format) | approved |
| Relief Shade lights (new) | Three (option of Lights, next to One, the approved Bounces label) | map styles NATURAL | proposed 2026-12-24, awaiting approval |
| Water Tint presets (new) | Night Sea, Bright Lake | map styles NATURAL | proposed 2026-12-24, awaiting approval |
| Value Lines options (new) | Value, Mask edge; Both, Outside, Inside | map styles STYLES (options of Source and of Side) | proposed 2026-12-24, awaiting approval |

When you approve a row, its names move into the approved tables above (nodes into "Nodes by pack", options into "Option names inside nodes") with the status *approved*. A renamed row gets the new name; the old one can go on the deny-list.

## Proposed names (map styles)

Owner's request of 2026-12-24: a natural colour map, an old map style and an inverse grey style
(design: `docs/dev/map-styles/design.md`). Each lane adds its names here as *proposed*; the
machine-checked rows (node labels, option labels) are also in the tables above, where the names
test reads them.

### Lane NATURAL

| Name | Where | Status |
|---|---|---|
| Relief Shade | node `render.relief_shade` (row in "render (N20)") | proposed 2026-12-24, awaiting approval |
| Light From, Elevation, Lights, Exaggeration, Strength, Ambient, Highlight, Occlusion, Shadow Color; Color, Shade | settings and output ports of Relief Shade (Elevation, Strength, Occlusion and Color are reused labels) | proposed 2026-12-24, awaiting approval |
| One, Three | options of Lights (row "Relief Shade lights (new)") | proposed 2026-12-24, awaiting approval |
| Night Sea, Bright Lake | Water Tint presets (row "Water Tint presets (new)") | proposed 2026-12-24, awaiting approval |
| Natural map land | curated palette `cur.natural-map-land` | proposed 2026-12-24, awaiting approval |
| Example: map styles, natural archipelago | demo project `assets/examples/map-styles/archipelago.terrane` | proposed 2026-12-24, awaiting approval |

### Lane STYLES

| Name | Where | Status |
|---|---|---|
| Value Lines | node `carto.value_lines` (row in "carto (N19)") | proposed 2026-12-24, awaiting approval |
| Source, Side, Interval, First, Count, Width, Softness, Edge Level, Fade; Value, Mask; Lines | settings, input ports and output port of Value Lines (Interval, Count, Width, Fade, Value and Mask are reused labels) | proposed 2026-12-24, awaiting approval |
| Value, Mask edge; Both, Outside, Inside | options of Source and of Side (row "Value Lines options (new)") | proposed 2026-12-24, awaiting approval |
| Example: carto.value_lines | example project `assets/examples/carto.value_lines.terrane` | proposed 2026-12-24, awaiting approval |

### UI

| Name | Where | Status |
|---|---|---|
| Map style; Natural, Old map, Inverse grey; Applied; "Color the whole map in one step. Undo brings back your colors."; "Add a height output first."; "Green land with relief shade, a dark sea and bright lakes.", "Sepia land on old paper, with ink lines along the coast.", "Dark grey land and light grey water, with a coast line."; Apply map style; "Map style: <style>", Earlier colors; "The sea, lakes and rivers for the map colours."; `map.style` | inspector section (under Refine, on a colour Output and on the nodes of the applied style); its chips; the chip value; its line; caption and disabled hover text; the chips' hover texts; undo step; graph frames; note of the Water Bodies node a style adds; document setting | proposed 2026-12-24, awaiting approval |
| Natural map style, Old map style, Inverse grey map style; `terrain.map_style_natural`, `terrain.map_style_old_map`, `terrain.map_style_inverse_grey` | Terrain menu and command palette; their action ids | proposed 2026-12-24, awaiting approval |
| Export color image..., Export color image; "Save the color output as one image, seen from the top."; Size (1024 px, 2048 px, 4096 px, 8192 px), Format (PNG, WebP, EXR); "<w> x <h> pixels."; Export..., Export, "<format> images"; "Making the image..."; "Saved <file>.", "Cannot export the image: <reason>", "There is no color output to export. Apply a map style first."; "Save the color output as one image file, seen from the top.", "There is no color output yet. Apply a map style first."; `<document>-color.png`; `file.export_color_image`, `file.export_color_image_to` (`path`, `size`, `format`); `export_color` | File menu item and button of the Map style section (File > Export... opens the same sheet); title of its sheet and save browser; its line; its segmented controls; its caption; the sheet's button, the browser's confirm button and filter; progress sheet (with Cancel); toasts; hover texts of the button; default file name; action ids and arguments; panel id | proposed 2026-12-24, awaiting approval |
