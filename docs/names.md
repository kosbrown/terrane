# Terrane names for approval (gate G1)

Status: **waiting for the user's approval**. No node pack (N01 to N21) is built before you approve this list.

## How to approve

1. Read each table. Look for any name that you know from another terrain, 3D or game tool.
2. For each such name, write the name and a new name that you like. That name goes on the deny-list (`tools/names/deny.txt`), and a test then stops it from coming back.
3. Write "approved", with your changes if any. The status of each row then changes from *proposed* to *approved*.

The **label** is what you see in the app. The **type id** is the fixed internal id that is stored in project files. A label can change later without breaking projects; a type id cannot, so it is good to fix both now.

## Product and pack names

| Kind | Name | Status | Note |
|---|---|---|---|
| Product | Terrane | proposed | A geology word (a fault-bounded crustal block). Please check that no product you know uses it. |
| Command-line tool | terrane-cli (command `terrane`) | proposed | |
| Project file | `.terrane` | proposed | |
| Palette file | `.tpal.json` | proposed | |
| Pack | basic (N01) | proposed | |
| Pack | landform (N02) | proposed | |
| Pack | path (N03) | proposed | |
| Pack | route (N04) | proposed | |
| Pack | paint (N05) | proposed | |
| Pack | surface (N06) | proposed | |
| Pack | rock (N07) | proposed | |
| Pack | compose (N08) | proposed | |
| Pack | import (N09) | proposed | |
| Pack | form3d (N10) | proposed | |
| Pack | erosion (N11) | proposed | |
| Pack | water (N12) | proposed | |
| Pack | aeolian (N13) | proposed | |
| Pack | ice (N14) | proposed | |
| Pack | life (N15) | proposed | |
| Pack | datamaps (N16) | proposed | |
| Pack | color (N17) | proposed | |
| Pack | weather (N18) | proposed | |
| Pack | carto (N19) | proposed | |
| Pack | render (N20) | proposed | |
| Pack | climate (N21b (end phase M5)) | proposed | |

## Nodes by pack

### basic (N01)

| Label | Type id | Status |
|---|---|---|
| Noise | `basic.noise` | proposed |
| Constant | `basic.constant` | proposed |
| Field Math | `basic.field_math` | proposed |
| Mask Blend | `basic.mask_blend` | proposed |
| Remap | `basic.remap` | proposed |
| Clamp | `basic.clamp` | proposed |
| Invert | `basic.invert` | proposed |
| Band Select | `basic.band_select` | proposed |
| Convert | `basic.convert` | proposed |
| Blur | `basic.blur` | proposed |
| Output | `basic.output` | proposed |

### landform (N02)

| Label | Type id | Status |
|---|---|---|
| Landform | `landform.landform` | proposed |
| Plane | `landform.plane` | proposed |

### path (N03)

| Label | Type id | Status |
|---|---|---|
| Path | `path.path` | proposed |
| Path Resample | `path.path_resample` | proposed |
| Path Offset | `path.path_offset` | proposed |
| Region Mask | `path.region_mask` | proposed |
| Distance Field | `path.distance_field` | proposed |
| Profile Sweep | `path.profile_sweep` | proposed |
| Contour Surface | `path.contour_surface` | proposed |
| Flatten Area | `path.flatten_area` | proposed |

### route (N04)

| Label | Type id | Status |
|---|---|---|
| Route Grade | `route.route_grade` | proposed |

### paint (N05)

| Label | Type id | Status |
|---|---|---|
| Paint Mask | `paint.paint_mask` | proposed |
| Sketch Height | `paint.sketch_height` | proposed |

### surface (N06)

| Label | Type id | Status |
|---|---|---|
| Rock Layers | `surface.rock_layers` | proposed |
| Rock Joints | `surface.rock_joints` | proposed |
| Fine Detail | `surface.fine_detail` | proposed |
| Deposit Smooth | `surface.deposit_smooth` | proposed |
| Step Terraces | `surface.step_terraces` | proposed |
| Surface Style | `surface.surface_style` | proposed |

### rock (N07)

| Label | Type id | Status |
|---|---|---|
| Rock Masses | `rock.rock_masses` | proposed |
| Gully Carve | `rock.gully_carve` | proposed |

### compose (N08)

| Label | Type id | Status |
|---|---|---|
| Layer Stack | `compose.layer_stack` | proposed |
| Placement | `compose.placement` | proposed |
| Detail Transfer | `compose.detail_transfer` | proposed |

### import (N09)

| Label | Type id | Status |
|---|---|---|
| Import | `import.import` | proposed |

### form3d (N10)

| Label | Type id | Status |
|---|---|---|
| Volume Displace | `form3d.volume_displace` | proposed |
| Pattern | `form3d.pattern` | proposed |
| Sphere Noise | `form3d.sphere_noise` | proposed |
| Variant | `form3d.variant` | proposed |

### erosion (N11)

| Label | Type id | Status |
|---|---|---|
| Hydraulic Erosion | `erosion.hydraulic_erosion` | proposed |
| Thermal Erosion | `erosion.thermal_erosion` | proposed |
| Talus Apron | `erosion.talus_apron` | proposed |
| Debris Settle | `erosion.debris_settle` | proposed |
| Cut Deepen | `erosion.cut_deepen` | proposed |
| Rill Lines | `erosion.rill_lines` | proposed |

### water (N12)

| Label | Type id | Status |
|---|---|---|
| River Channel | `water.river_channel` | proposed |
| Water Bodies | `water.water_bodies` | proposed |

### aeolian (N13)

| Label | Type id | Status |
|---|---|---|
| Wind Sand | `aeolian.wind_sand` | proposed |
| Snow Cover | `aeolian.snow_cover` | proposed |

### ice (N14)

| Label | Type id | Status |
|---|---|---|
| Ice Flow | `ice.ice_flow` | proposed |
| Ice Carve | `ice.ice_carve` | proposed |
| Pack Ice | `ice.pack_ice` | proposed |

### life (N15)

| Label | Type id | Status |
|---|---|---|
| Fragment Scatter | `life.fragment_scatter` | proposed |
| Rock Scatter | `life.rock_scatter` | proposed |
| Plant Cover | `life.plant_cover` | proposed |
| Habitat Layers | `life.habitat_layers` | proposed |
| Mask Collector | `life.mask_collector` | proposed |
| Mask Split | `life.mask_split` | proposed |

### datamaps (N16)

| Label | Type id | Status |
|---|---|---|
| Slope | `datamaps.slope` | proposed |
| Curvature | `datamaps.curvature` | proposed |
| Occlusion | `datamaps.occlusion` | proposed |
| Sun Shadow | `datamaps.sun_shadow` | proposed |
| Sun Exposure | `datamaps.sun_exposure` | proposed |
| Soil Cover | `datamaps.soil_cover` | proposed |
| Direction Hue | `datamaps.direction_hue` | proposed |

### color (N17)

| Label | Type id | Status |
|---|---|---|
| Palette Map | `color.palette_map` | proposed |
| Lookup Map | `color.lookup_map` | proposed |
| Color Layers | `color.color_layers` | proposed |
| Photo Gradient | `color.photo_gradient` | proposed |
| Water Tint | `color.water_tint` | proposed |

### weather (N18)

| Label | Type id | Status |
|---|---|---|
| Pigment Transport | `weather.pigment_transport` | proposed |
| Mineral Staining | `weather.mineral_staining` | proposed |

### carto (N19)

| Label | Type id | Status |
|---|---|---|
| Map Sheet | `carto.map_sheet` | proposed |

### render (N20)

| Label | Type id | Status |
|---|---|---|
| Light Bake | `render.light_bake` | proposed |
| Camera View | `render.camera_view` | proposed |

### climate (N21b (end phase M5))

| Label | Type id | Status |
|---|---|---|
| Climate | `climate.climate` | proposed |
| Weather State | `climate.weather_state` | proposed |

## Option names inside nodes

| Where | Names | Status |
|---|---|---|
| Landform kinds | Peak, Range, Cone, Tableland, Gorge, Basin, Impact, Rolling, Isle, Scarp, Dome, Spire, Custom | proposed |
| Surface Style styles | Layered rock, Jointed rock, Weathered, Sediment-soft, Alpine, Desert rock | proposed |
| Rock presets | Sandstone-like, Limestone-like, Layered rock | proposed |
| Thermal Erosion modes | Talus, Collapse | proposed |
| Map Sheet styles | Topographic, Hypsometric, Ink, Nautical, Blueprint | proposed |
| Mineral Staining presets | Iron, Manganese, Copper, Carbonate | proposed |
| Palette Map mode | Natural mode | proposed |
| Node actions | Assist route, Flatten strokes, Expand, Make paths from SVG, Use viewport sun, Render | proposed |

## Templates

| Template | Status |
|---|---|
| Blank | proposed |
| Mountain Range | proposed |
| Canyon | proposed |
| Dune Field | proposed |
| River Valley | proposed |
| Island and Coast | proposed |
| Glacial Valley | proposed |
| Imported Heightmap | proposed |
| Rock Outcrop | proposed |
| Cliff Face | proposed |
| Layered Construction | proposed |
| Layered Erosion | proposed |
| Planet / Material Tile | proposed |
| Island with Climate (end phase) | proposed |

## Tools, views and panels

| Kind | Names | Status |
|---|---|---|
| Viewport tools | Navigate, Move, Path, Paint, Region | proposed |
| Paint modes | Paint, Erase, Raise, Ridge, Carve, Flatten | proposed |
| Editor views | Graph, Stack | proposed |
| Sidebar tabs | Nodes, Templates, Colors, Outline | proposed |
| Inspector tabs | Node, Build, View | proposed |
| Sheets and overlays | Welcome, Variations, Render, Reference overlay | proposed |
| Build profiles | Draft 1K, Preview 4K, Final 8K, Large 16K, Huge 64K, World 256K, Region x4 | proposed |
| Compute settings | Auto, CPU only, GPU preferred, Auto after benchmark | proposed |

## Note on the mockup

The mockup used a few short demo labels that are not node names in the plan: Mountain, Canyon, Ridge, Crater (these are **Landform** kinds), River Path (the plan's node is **River Channel** with a **Path** guide), Sea Level (part of **Water Bodies**), Road (the plan's node is **Route Grade**). Tell me if you prefer the shorter mockup labels.
