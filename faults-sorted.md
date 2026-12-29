# App faults, sorted

Source: `faults.md`, 91 entries. The id is the section and the number of the entry in it: A1-A19 (ext/A), C1-C14, E1-E12, G1-G10, B1-B7, D1-D15, F1-F9, P1-P5 (pages.md).
Line numbers are for commit a4b82af. The code lane has changes that are not committed, so lines in its files have moved. `packs/` = `crates/packs/`, `core/` = `crates/terrane-core/src/`.
Read in the code; the cases marked **run** were also run with program 1.1.2 at 128 px. No repair was built or tested, and no golden test was run.
**Checked a second time** (second agent, program 1.1.2, CPU, 128 to 512 px): marks **run 2**. Corrections of that check are in the tables; the list of them is in part 7.
**NEW WORD** = visible text that needs approval. All of them are together in part 5.

## 1. Repairs for 1.1.3

Order in each group: data loss and wrong results, then wrong text, then missing notice, then settings without effect.

### 1.1 Build and export (core/src/build) - most important

| Id | Verdict, severity | Place | Smallest repair | Risk |
|---|---|---|---|---|
| G3 | real, DATA LOSS (**run 2**: 16-bit and 32-bit float both give exit 0 and a file with one channel; 8-bit and Tiles are correct) | `core/build/export.rs:753-782`, `write_in_memory`: color is handled only for `(Tiff, U8)` | Color TIFF always writes `Samples::Rgba8`, as color PNG does. Put `(Tiff, _) if port == Color` before the other TIFF arms. In the docs, basic.md:822 "TIFF (8-bit)" stays correct. | New builds give a color file, not a gray one. Heights and masks do not change. |
| G8 | real, DATA LOSS (**run 2**: single files and Tiles; also with the default Name, where both write `terrain.png`) | `core/build/plan.rs:383-407`, beside `one_tempestarium_output` | Refuse the plan when two outputs write the same file. Compare all file names with extension (sidecars, splat files and tiles too), not only Name. Compare without upper and lower case: `a.png` and `A.png` are one file on Windows and macOS. Compare only the outputs that this build writes. PNG and RAW with one name stay legal (also 16-bit and 32-bit RAW, **run 2**). **NEW WORD** N1. | An old project with this fault now stops. It lost a file before. This is a common case: two Outputs with an empty Name are enough. None of the 178 projects in the repository and neither tour project has the fault (checked). The Build tab already has the approved caption "Outputs with the same Name can write over each other's files. Give each output its own Name." (`terrane-panel-build/src/tab.rs:38`); the command line has nothing. If the owner does not want a stop, use this sentence as a plan notice; then N1 is not necessary. |
| G4 | real, DATA LOSS (**run 2**). Single: stops and leaves a partial file. **Tiles: exit 0, no notice, and each file has only one channel** (8,192 bytes for 64 x 64 pixels); this is worse than the single file | `core/build/export.rs:626` `write_raster`, `:719` `write_raw_tiles`; also `tile_format` | Refuse in the plan, in the new `check_raster` of the code lane and for tiles. Use the text that Output already has: "Color cannot be written as RAW." | A tile build of such an old project now stops. Its files had no usable color. |
| **G11 (new)** | real, wrong file (**run 2**: exit 0, no notice) | `core/build/export.rs`, `check_settings`: `Single if is_mesh() => Ok(())`; `write_mesh` reads channel 0 of the first layer | Write = Color or Mask with Format OBJ (or PLY mesh) writes a mesh from the red channel or the mask, 0 to 1 m high. Refuse in the plan when a mesh does not write Height, with the existing text "Color cannot be written as OBJ mesh." / "Mask cannot be written as OBJ mesh." | An old project with this set-up stops. No repository project has it. |
| G6 | real, wrong file (**run 2**: exit 0; empty picture for Mask and Height, flat normal map, CSV with only the header line for Points) | `core/build/plan.rs`, `planned_output`; the text is in `packs/terrane-pack-basic/src/output.rs:855-866` | Add a notice to the plan with the existing text "Output writes Mask but nothing is connected there." Use the full existing text with its second sentence ("Below Write in the inspector, click Height."). Include Points and the normal map. A build does not evaluate the Output node, so its own notice cannot appear. | None. Files do not change. |
| G7 | real in 1.1.2 (**run 2**); **done by the code lane** | `core/build/export_splat.rs:412`, `check_splat` | Nothing. `check_splat` refuses an Output without layers and the plan now calls it: "Splat RGBA needs at least one mask wired into Layers". | None. |
| G2 | real | - | Done by the code lane (points-only build). | - |
| G5 | real, partly done | `docs/nodes/basic.md:820-826` | The code lane refuses wrong depth, format and tile names early. WebP for a height and a name with a space still build. Correct the docs (T1); do not refuse them, because old projects would stop. | None. |

**For the code lane:** one gap is open in its present changes. `check_raster` accepts TIFF + Color with 16-bit or 32-bit float (correct only after the G3 repair) and RAW + Color. `check_tile_set` accepts RAW + Color, and the mesh arm of `check_settings` accepts every port (G11). The second gap of the first version of this list (Splat RGBA without wires) does not exist: see G7. Read in the diff, not run.

### 1.2 Masks outside 0 to 1 (core/src/eval)

| Id | Verdict, severity | Place | Smallest repair | Risk |
|---|---|---|---|---|
| F1 | real, WRONG RESULT (**run 2**: Landform mask with override 128 seen at 512: -0.13 to 1.13; without the override 0 to 1) | `core/eval/resample_adapter.rs:40-67`, `adapt_field` | After the resample (also after `upsample` with `DeltaOf`), cut a field of `FieldKind::Mask` to 0..1. This one place covers the normal and tiled evaluation, parent levels and mask sets (the tiled path calls `adapt_data`). **Also necessary:** `build_key` in `core/build/plan.rs` has no version of the rule. A build that 1.1.2 started and 1.1.3 continues with `--resume` would mix old and new tiles. Add a mark to the key when a node has a resolution of its own, as `has_empty_slot` does. | Changes only values outside 0..1, but also what later nodes make from them. **Can change goldens and old projects** where a mask is enlarged. The risk is smaller than it looks: the mask blend already cuts its mask to 0..1 (`mask_blend.rs:71`), and no example, template or fixture project has a resolution of its own, only the tour. The nodes with their own Simulation resolution stay in 0..1 (**run 2**: all 17 mask outputs of Hydraulic, Thermal, Cut Deepen, Water Bodies and Snow Cover at 128, seen at 512). The evaluation cache is only in memory, so no old entries exist. Run all goldens on CPU and GPU anyway. If many change, ask the owner. |

F2 (negative canopy height) has the same cause but another field kind; see "later". Color has a very small overshoot too (**run 2**: up to 1.001); it is cut when a file is written, so no repair.

### 1.3 Tour project (`tut/nodes/all-nodes-103.terrane`, moves to `assets/tour/`)

No risk for old projects. Test each change with a run of the tour.

| Id | Node | Correction |
|---|---|---|
| G1 | 121 Camera View | Wrong picture. Wire `water` from 75 `water_depth`, not `water_surface`. |
| E11 | 74 River Channel | Draw the Guide path and set the widths of plan.md 6.2. The deep cut without a guide: see "later". |
| D7 | 68 Rill Lines | Lower Strength from 2.0 (it cuts about 34 m at 64 m pixels). Better: view it finer. |
| D4 | 69 Soil Cover | Remove the Sediment wire and keep Flow. The settings then work. Note: "Selects the ground with soil. It uses the water map of the erosion." |
| D15 | 67 Debris Settle | Do not use Loose depth as Try value, because Loose has a wire. |
| D9 | 67, 68 | At 256 px the pixel is exactly at the 64 m limit. Never use a coarser view. |
| C1 | 59 Fine Detail | Scale 60 m becomes 200 m, or view it at 1,024 px. |
| A19 | 7 Pattern | Use a larger Tile Size or fewer cells. A joint must be at least 2 pixels wide. |
| E4 | 88 Ice Flow | Crevasse spacing must be at least 5 pixels of the view to show fully (none below 2.5 pixels). |
| E12 | 5 Import | Move `all-nodes.files/heightmap.png` with the project. |
| P4 | 110 Mineral Staining | Already has Simulation resolution 256. If the step is slow, use 128. |
| P5 | Output, Layout | Try value Tiles needs Tile Size 64 as well, or use another Try value. |
| A16 | 10 Terrain Resynthesis | Already 256 and 256. No change. |
| plan 6.2 | 63, 96, 98 | Override 512 and Simulation resolution 128 for node 63; remove the overrides of 96 and 98. |

### 1.4 Wrong help and docs (text only)

No result changes. Risk: none for projects. The exact new sentences are in part 5 (T numbers). When a help text changes, look for the same sentence in the pages and docs. The example captions are in three places that must stay equal: the docs, the note in the `.terrane` file, and `assets/examples/src/examples.py`.

| Id | Place | What is wrong | Text |
|---|---|---|---|
| A2 | `packs/terrane-pack-basic/src/noise.rs:284`; `docs/nodes/basic.md:94-95` | Edge gives valleys, not ridges | T2 |
| A3 | `noise.rs:~305`; basic.md:99; `packs/terrane-pack-form3d/src/sphere.rs:68`; form3d.md:152 | Amplitude is a limit, not the real difference | T3, T4 |
| A18 | `noise.rs:212`; basic.md:70 | Simplex is also steeper | T5 |
| A4 | `packs/terrane-pack-landform/src/landform.rs:133` | Tops can stay lower | T6 |
| A5 | `landform.rs:284`; landform.md:81-82 | Skirt: modes where it does nothing | T7 |
| A6 | `landform.rs:144` and `:304` | Base level and Conform need conditions. Also hide Conform in Add (1.6) | T8, T9 |
| A8 | `packs/terrane-pack-compose/src/layer_stack.rs:211-212`; compose.md:93 | Coverage is not "where the layer is used". The approved walkthrough sentence has the same fault | T10, T11 |
| A9 | `layer_stack.rs`, help of Blend mode | Multiply is metres x metres. Design, but not explained | T12 |
| A11 | `packs/terrane-pack-import/src/import.rs:213-216` | Bicubic can pass Low and High | T13 |
| A14 | `import.rs:109` (Channel), `:124` (Levels) and mesh settings | Say which file kind uses the setting | T14 |
| A15 | `import.rs:185-190` | With Stretch, a mesh is fitted again | T15 |
| C2 | `packs/terrane-pack-rock/src/masses.rs:90` | Rocks can be lower than Height | T16 |
| C3 | `packs/terrane-pack-surface/src/deposit_smooth.rs:66`; surface.md:190-191 | A large Radius also changes steep ground | T17 |
| C4 | `packs/terrane-pack-rock/src/gully.rs:121`, `branching_gullies.rs:140`; rock.md:118,184 | A large Flow scale can remove gullies | T18 |
| C5 | `docs/nodes/surface.md:85-86`; rock.md | Riser, Hardness, Cracks and Block id ignore Mask | T19 |
| C7 | `docs/nodes/form3d.md:24`; `form3d.volume_displace.terrane:53`; `examples.py:485` | The example does not overhang | T20 |
| C8 | `surface.md:85` | layer_id is a layer number (`rock_layers.rs:29`) | T19 |
| C9 | `docs/nodes/path.md:59` | Closed is a list | T21 |
| E2 | `crates/terrane-nodes-climate/src/climate.rs:124-126`, `weather_state.rs:121-122`, notice `common.rs:180`; climate.md:14-15 | "almost one climate" is wrong for rain. Weather State not measured | T22, T23 |
| E3 | `crates/terrane-nodes-climate/src/common.rs:127` | Seed also changes the yearly amount | T24 |
| E5 | `packs/terrane-pack-aeolian/src/sand.rs:119-121`; aeolian.md:27 | The model keeps the sand (`slab.rs:660`); the enlarged map varies | T25 |
| B1 | `docs/nodes/datamaps.md:92`; `datamaps.curvature.terrane:61`; `examples.py:387` | Caption is the opposite of the result | T26 |
| B3 | `packs/terrane-pack-compose/src/point_stamp.rs`, help of Radius | Point size multiplies Radius and Height | T27 |
| D1 | `packs/terrane-pack-datamaps/src/soil_cover.rs:55`; datamaps.md:235 | Wrong direction: larger is stronger | T28 |
| D2 | `datamaps.md:240-241` | The slope limit does not apply with a wire | T29 |
| D3 | `soil_cover.rs:63` (node help) | Settings do nothing with a wire | T30 |
| D5 | `datamaps.md:246`; also the reason in `assets/guide/chains.json:29` and the walkthrough sentence | Deposit shows where material lies, Sediment shows the flow | T31 |
| D6 | `packs/terrane-pack-erosion/src/droplet_nodes.rs:97` | Depth depends on the pixel size | T32 |
| D8 | `droplet_nodes.rs:59` | Above 1 only the depth limit grows | T33 |
| D10 | `docs/nodes/erosion.md:439` | Soil flow shows where the drops ran | T34 |
| D11 | `docs/nodes/erosion.md:353`; `erosion.thermal_erosion.terrane:61`; `examples.py:462` | 33 degrees is not reached | T35 |
| F4 | `packs/terrane-pack-life/src/cover.rs` node helps (876, 908) and Habitat Layers | Snow, sand and water in Masks do not remove plants | T36 |
| F5 | `packs/terrane-pack-life/src/masks.rs:83` | Legal names are not given | T37 |
| F8 | `datamaps.md:161` | Occlusion is bright on open ground, so the tip needs Invert. The output name stays (design) | T38 |
| F9 | `packs/terrane-pack-datamaps/src/sun_exposure.rs:40` | Few samples give too much light | T39 |
| P1 | `packs/terrane-pack-datamaps/src/drainage_metrics.rs:86`; datamaps.md:448-449, 475-476 | Not every peak gets Max Width | T40 |
| P2 | `packs/terrane-pack-route/src/network.rs:159` | More towns can give shorter roads (correct behavior) | T41 |
| P3 | Help: `mask_regions.rs:124`, `cliff_boost.rs:114`, `gradient_blend.rs:83`, `seamless_tile.rs:139`, `drainage_metrics.rs:96`, `map_clusters.rs:90`, `contour.rs:93`, `resynthesis.rs:197`. Docs: basic.md:681, compose.md:269,304, datamaps.md:451,516, path.md:279 | Two names for one thing | "the project setting" becomes "the build setting" |

### 1.5 Missing notices

Notices do not change results.

| Id | Place | Repair | Risk |
|---|---|---|---|
| B2 | `packs/terrane-pack-compose/src/point_stamp.rs:435-441` (**run**: no stamps, no notice) | `ctx.warn` when Shape is Input and `shape` is None. **NEW WORD** N2 | None. |
| D9 | `packs/terrane-pack-erosion/src/droplet_nodes.rs:239` and `:288` | `ctx.warn` when the pixel is larger than 64 m. **NEW WORD** N3 | Also appears in coarse previews. |
| A1 | `core/eval/engine.rs:1538-1567`, `apply_mask_blend` | When a mask has a wire and the primary input has none, add a warning. **NEW WORD** N4 | No template, example or tour node has only a mask wire (checked). |
| D14 | `packs/terrane-pack-erosion/src/thermal.rs:258` | `ctx.warn` when Talus angle is above Cliff angle. **NEW WORD** N5 | None. |

### 1.6 Settings shown without effect

Only the inspector changes; stored values and results stay. `Cond` in `core/params.rs:116-164` sees only other settings, so only these cases are possible now.

| Id | Place | Condition |
|---|---|---|
| A10 | `packs/terrane-pack-form3d/src/pattern.rs:428,431` | Joint width and Bevel: Pattern is not Studs |
| A6 | `landform.rs:295` | Conform: Mode is not Add |
| E8 | `packs/terrane-pack-water/src/bodies.rs:120-128` | Sea level: Sea is Custom level |
| D13 | `thermal.rs:80` and `:71` | Direction: Anisotropy above 0. Weathering: Mode is Talus **and Erode bedrock is on**. **run 2**: 0.000 m otherwise. Only for Thermal Erosion: Weathering of Talus Apron always works |
| D13 | `packs/terrane-pack-erosion/src/hydraulic.rs:219` | River rounds: Droplet flow is "Discharge and momentum" (id `rivers`) and Droplets above 0 (**run 2**: 0.000 m with Droplets 0) |
| D13 | `hydraulic.rs:272` | Critical slope: Creep above 0 |
| D13 | `hydraulic.rs:293,298,304` | Soil depth, Soil rise, Cliff angle: Bedrock is "From elevation and slope" (id `auto`) |

All conditions of this table are confirmed (**run 2**: 0.000 m change when hidden, for each setting).

Check that lessons, guide pages and UI tests do not point to a setting that is now hidden.

## 2. Later

| Id | Verdict | Place | Reason |
|---|---|---|---|
| E1 | real, WRONG RESULT (34,194 mm rain), **but the first diagnosis was wrong** | `crates/terrane-climate` (rain on slopes), not only the terrain input | The cause is not the small world. **run 2**, one mountain at latitude 0, highest yearly rain at 16 km / 200 km world width: 500 m high 3,008 / 2,781 mm; 1,000 m 6,179 / 5,561 mm; 2,500 m 21,770 / 17,370 mm. A real 200 km world is almost as wrong, and the rain grows with the height. So a scale for small worlds does not repair it; the model needs a limit for rain on high, steep ground. This changes all climate results. No data loss. First in line after 1.1.3. |
| F2 | real, wrong result (**run 2**: -1.44 m with resolution override 128 seen at 512) | `packs/terrane-pack-life/src/cover.rs:885,1184`; same enlargement as F1 | A Scalar may be negative, so a general cut is wrong. It needs its own enlargement rule. Can go with F1 if the goldens stay equal. |
| A11 | real | `packs/terrane-pack-import/src/raster.rs:492` | Cutting Bicubic to the image range changes imported terrains. Help text now (T13). |
| A12 | real, missing notice | `import.rs:410-416` | Needs a rule for "the file has real metres"; values above 1 alone do not prove it. |
| A7 (settings part), A14, B5, D3, D13 (Removal rate, Uplift rate, Duration), C13 | real, setting without effect | `core/params.rs:116-164` | Hiding by wire or file kind needs a new condition type and changes in the inspector. Help text now. |
| E11 | real | `packs/terrane-pack-water`, River Channel | A repair of the course without a guide changes rivers in old projects. |
| C14 | real, looks bad | `packs/terrane-pack-rock/src/branching_gullies.rs` | A repair changes the terrain. |
| C5, C6, E6, F6 | design, could be better | `rock_layers.rs:620-632`; Mask outputs of Profile Sweep, Flatten Area, Pack Ice, Route Grade | The mask blend changes only the main output. Blending the others changes colors of old projects. |
| C10, C11 | design | Profile Sweep defaults | New defaults change projects that did not store the value. |
| D6 | real | `droplet_nodes.rs` | Depth without pixel size needs a new rule and changes all rills. |
| E4 | real, missing notice | `packs/terrane-pack-ice/src/flow.rs:484-488` | Crevasses are on at the default, so a notice would come in almost every preview. Decide on a rule first. |
| F3 | design; notice exists (**run** by the writer) | `packs/terrane-pack-life/src/plants.rs:485-500`, `scatter.rs:23` | The limit protects memory. A Spacing that follows the world changes results. |
| F5 | real | `masks.rs`, key check | A half-typed name should give a notice, not an error. Needs a test of the mask set rules. |
| F7 | real, read only; no data loss (the route is kept in the new node, one undo step) | `crates/terrane-app-core/src/node_actions.rs:241-275` | The new Path node has no wire. Connecting it, or changing the wired Path, is a new app action with undo. Not tested in the app. |
| A16 | real, slow | `packs/terrane-pack-form3d/src/resynthesis.rs` | Lower defaults change results. One run of the example at Simulation resolution 1,024 took 5 s here, so the 43 to 58 s are not confirmed. |

**Data loss in this table: none found.** All data-loss faults of the 91 are in 1.1. E1, F2 and A11 give wrong values, but the user's work and files stay.

## 3. Not a fault, or design

| Id | Verdict | Reason |
|---|---|---|
| A7 | not a fault (**run**) | The program prints "Custom path needs a closed path on the Silhouette input; using Ellipse." (`landform.rs:1030`). |
| A13 | not a fault (**run**) | It prints "No file chosen: the height is Low everywhere." |
| E9 | not a fault | The program gives a clear warning. |
| A17 | design | A small Source Size repeats. The help of Height Matching already warns about the range. |
| B6 | design | Multiply of two heights is metres x metres. The page explains it. |
| C12 | design | Max keeps the higher surface; no change is correct. |
| C13 | design | The help already says when the lines give the heights. |
| E7 | design | Smoothing band 0 has no width, so Shoreline is black (`coastline.rs:617-618`). |
| E10, D12, G9 | design | The effect is small, but it exists. |
| G10 | not an app fault | An old work file. Make it again with the new program. |
| B4 | not a fault (**run 2**) | Rock Scatter gives 0 points on that ground (its setting Talus needs steep cliffs, and the example ground is gentle). Point Stamp works with its points on other ground: 3,528 points changed the ground by up to 679 m. |
| P4 | not confirmed | The example took 0.8 s at Simulation resolution 1,024 here, and 21.9 s with the default. The setting 0 uses the build setting, which is larger. Tour value set. |

## 4. Unclear

| Id | What is missing |
|---|---|
| B7 | Simulation resolution has a small real effect in Cross-fade (the cuts are found on that grid). Keep it visible. |

## 5. New words for approval

### Notices
- N1 (G8): "Two Outputs write the file <file>. Give each Output its own Name."
- N2 (B2): "Shape is Input, but nothing is connected to Shape."
- N3 (D9): "No effect: one pixel is <n> m wide, and this node needs 64 m or less."
- N4 (A1): "Mask has no effect, because <input> has no wire."
- N5 (D14): "Talus angle is above Cliff angle, so it is used for both."

### Help and docs texts
"Add" = put it after the present text. "Replace" = it takes the place of the wrong sentence.

- T1 basic.md, replace "(and the build refuses them)": "The build refuses the ones that it cannot write. It still writes a height as WebP and a name with a space."
- T2 replace the two sentences: "Second nearest gives broad, low hills with folds. Edge gives valleys along the cell borders."
- T3 Noise Amplitude, replace: "The largest possible height of the noise, in metres. The real height difference is usually smaller."
- T4 Sphere Noise Height, replace: "The largest possible height difference, in metres. The real difference is usually smaller."
- T5 replace: "Simplex has fewer grid lines, and smaller and steeper hills."
- T6 add: "The highest point can be lower than this."
- T7 add: "It has no effect on the height in Add, Max and Smooth max, but it always changes the Mask."
- T8 Base level, add: "With a base, it has no effect in Add mode."
- T9 Conform, add: "It needs a wire on Base."
- T10 replace: "The Coverage outputs give the strength of each of the first eight layers: its opacity, its mask and its Cut edge."
- T11 tip, replace: "Use the Coverage outputs to color each layer that has a mask."
- T12 add: "Multiply uses the metres of the layer as a factor, so use a very small Z scale."
- T13 add: "Bicubic can go a little below Low and above High."
- T14 Channel, Levels, Deband and SVG resolution, add: "Only for images." Mesh settings, add: "Only for meshes."
- T15 add: "With Stretch to world, a mesh is fitted again, so Move and the vertical Scale have no effect."
- T16 replace: "Largest height of the rock masses above the ground, in metres. Narrow rocks stay lower."
- T17 add: "A large Radius also changes steeper ground."
- T18 add: "A very large value can remove gullies, because the smoothed slope is then below Min slope."
- T19 surface.md, replace: "`layer_id` (the number of the layer; it can be negative)". Add: "Mask and Strength change only the height, not the other outputs." For Rock Joints: "Mask changes only the height, not Cracks and Block id."
- T20 caption: remove "and overhangs".
- T21 replace: "Set Closed to All closed to make closed areas."
- T22 Climate, replace: "A terrain under 200 km wide is read as 200 km wide. Near high mountains, the rain can be much too high." (Changed: this is true for every world size, see E1. The notice at `common.rs:180` has the same wrong "almost one climate"; correct it too: "... Under 200 km the model reads it as a map 200 km wide. ...")
- T23 Weather State, replace: "A terrain under 200 km wide is read as 200 km wide."
- T24 replace: "Changes the series of lows and highs that cross the map, and with it the amount of rain in the year."
- T25 replace: "The amount of sand stays about the same."
- T26 caption: "Curvature: concave valleys bright, convex ridges dark."
- T27 add: "The size of each point multiplies Radius and Height. Points from Plant Cover have sizes in metres, so use very small values with them."
- T28 replace: "Larger values make the effect stronger." In datamaps.md:235 add the same sentence.
- T29 replace: "the settings for slope and hollows then have no effect."
- T30 add: "Then only Full Value has an effect."
- T31 tip, replace: "Connect Deposit of Hydraulic Erosion to Sediment to put soil where the water left material." **Not only text:** the wire in `chains.json:29` must then also start at `deposit`, so the suggested wire changes. **run 2**, mean soil with a Sediment / Deposit / no wire: 0.45 / 0.07 / 0.50 (Noise fBm), 0.61 / 0.16 / 0.32 (Ridged). Deposit gives soil only in few places. The owner must see this; without his decision, correct only "for a better result" and keep the wire.
- T32 add: "Large pixels give deeper rills, so a preview and a build can differ."
- T33 add: "Above 1, only the largest possible depth grows, so gentle ground changes little."
- T34 replace: "Use Soil flow to color the paths of the water drops."
- T35 caption, replace "to the talus angle of 33 degrees" with "towards the talus angle of 33 degrees".
- T36 add: "Snow, sand and water in Masks are only passed on. Connect them to their own inputs to remove plants."
- T37 replace: "The key to take out of the set: a standard key, or user. and a name, for example user.species.oak."
- T38 replace: "Use it after Invert to put moss or soil in hollows."
- T39 add: "Very few samples give too much light."
- T40 replace the last sentence: "Where no higher ground is found within half of it (the highest tops, wide plains), the width is this value."
- T41 add: "More towns can give shorter roads, because other links are then built first."
- P3 "the project setting" becomes "the build setting".

T7 and T8 are confirmed for Peak (**run 2**: 0.000 m in Add; Base level moves the height by its full value in Max and Replace). faults.md: Tableland changed by under 0.3 m in Add.

## 6. Order of work
1. Part 1.1 (G3, G4 with Tiles, G11, G8, G6), then 1.3 G1.
2. Part 1.2, with all goldens. It is the only 1.1.3 repair that can change old terrains.
3. Parts 1.4 to 1.6 after the words are approved. Part 1.6 needs no new words.
4. The rest of part 1.3 with the tour.

## 7. Corrections of the second check
- Worse than written: Color as RAW in Tiles is written with only one channel, with no message. Color as 32-bit float TIFF is gray too.
- New: G11, a mesh from Color or Mask.
- Not a gap: Splat RGBA without wires. The code lane already refuses it.
- Incomplete: F1 needs a mark in the build key. G8 must ignore upper and lower case. Weathering and River rounds have a second condition.
- Wrong diagnosis: E1 (not caused by the small world).
- Solved: B4 (no fault).
- Text with an effect on wires: T31.
- Confirmed by run: G3, G4, G6, G7, G8, F1, F2, A1 (0.000 m, no notice; Strength also has no effect without the input), all of 1.6 (A6, A10, D13, E8), T7, T8.
- Not run again: the other help texts of 1.4 (each cited place was read or is as written by the first agent), F7, the tour corrections.
