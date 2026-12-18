# Terrane names for approval (gate G1)

Status: **approved by the user on 2026-12-18** (all names, no changes; the user's reply was "Approve all names", recorded in commit 2e39a4f). Gate G1 is open: node packs N01 to N21 can use these names.

Rule for later work: do not rename, add or remove a row without a new approval from the user. A new name is added with the status *proposed* until the user approves it.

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

### render (N20)

| Label | Type id | Status |
|---|---|---|
| Light Bake | `render.light_bake` | approved |
| Camera View | `render.camera_view` | approved |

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

## Note on the mockup

The mockup used a few short demo labels that are not node names in the plan: Mountain, Canyon, Ridge, Crater (these are **Landform** kinds), River Path (the plan's node is **River Channel** with a **Path** guide), Sea Level (part of **Water Bodies**), Road (the plan's node is **Route Grade**). Tell me if you prefer the shorter mockup labels.
