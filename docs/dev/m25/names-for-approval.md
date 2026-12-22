# Names for approval (gate HG2, M2.5)

**Approved by the user on 2026-12-21: all names, no changes ("Approve all names"). Gate HG2 is open.**

All rows below have the status *proposed 2026-12-20, awaiting approval* in `docs/names.md` (section "Proposed names (gate HG2)"). None of them is approved yet. The build agents of M2.5 use them from the start; a rename is cheap until the M2.5 merge.

**What I need from you:** for the M2.5 rows (first two tables), write "approved", or give the names you want changed and the new names. The later rows (HL, M3 to M5) can be approved now or before each of those packages merges. Look for any name you know from another terrain, 3D or game tool.

The *label* is what you see in the app. The *type id* is stored in project files and cannot change after the merge.

## M2.5 nodes

| Label | Type id | Package | Meaning |
|---|---|---|---|
| Frequency Bands | `basic.frequency_bands` | HR2 | Splits the height into scale bands (a Laplacian pyramid) and gives each band its own weight, like an equalizer. |
| Mask Morphology | `basic.mask_morphology` | HR3 | Grows, shrinks, opens or closes a mask by a radius in metres. |
| Mask Regions | `basic.mask_regions` | HR3 | Works on the connected areas of a mask: remove small ones, keep the largest, skeleton, distance to the centre. |
| Path Roughen | `path.path_roughen` | HR11 | Makes a path line rougher (fractal) or makes it bend (meander). |
| Coastal Fetch | `datamaps.coastal_fetch` | HR5 | For water cells: how far open water reaches before land (wave exposure of the coast). |
| Landform Classes | `datamaps.landform_classes` | HR6 | Puts each cell in one of 10 terrain classes (peak, ridge, valley, ...). |
| Terrain Metrics | `datamaps.terrain_metrics` | HR6 | Local terrain measures: position index, ruggedness index, rugosity. |
| Drainage Metrics | `datamaps.drainage_metrics` | HR6 | Wetness index and valley width from the flow. |
| Map Clusters | `datamaps.map_clusters` | HR6 | Groups cells into a few classes by several input maps together (clustering). |
| Feature Select | `datamaps.feature_select` | HR13 | Makes a mask of a feature: valleys, blobs, slopes facing a point, blend seams, soil against rock. |

## M2.5 option names

| Where | Names | Package | Meaning |
|---|---|---|---|
| Landform kinds (new) | Cirque, Valley Head, Badlands, Plate Field, Basalt Columns | HR14 | Five new kinds of the Landform node. |
| Noise kinds (new) | Damped ridged, Damped turbulence, Exponential | HR12 | New kinds of the Noise node (smoother valleys, sharper ridges; more natural slopes). |
| Noise cellular modes (new) | Exact edge | HR12 | Cellular noise: the true distance to the nearest cell edge. |
| Mask Morphology operations | Grow, Shrink, Open, Close, Top-hat (bright), Top-hat (dark) | HR3 | The operations of Mask Morphology. |
| Mask Regions modes | Remove small areas, Keep largest areas, Skeleton, Centre distance | HR3 | The modes of Mask Regions. |
| Landform Classes classes | Flat, Peak, Ridge, Shoulder, Spur, Slope, Hollow, Footslope, Valley, Pit | HR6 | The 10 classes (output names and legend). |
| Terrain Metrics modes | Position index, Ruggedness index, Rugosity | HR6 | The measures of Terrain Metrics. |
| Drainage Metrics outputs | Wetness index, Valley width | HR6 | The outputs of Drainage Metrics. |
| Feature Select modes | Valley, Blob, Facing slope, Seam, Soil and rock | HR13 | The modes of Feature Select. |
| Path Roughen modes | Fractal, Meander | HR11 | The modes of Path Roughen. |
| Hydraulic Erosion bedrock modes | None, Input, From elevation and slope | HR9 | Where the hard rock floor comes from: none, a wired input, or computed. |
| Water Bodies flood options | Fill basins, From point, Below level, Smooth over mask | HR10 | How Water Bodies floods the terrain. |
| Flow spread options | Adaptive, Fixed | HR8 | How widely flow spreads to lower neighbours: by the local slope, or a fixed amount (the old result). |

## Later nodes (M3 to M5)

| Label | Type id | Package | Meaning |
|---|---|---|---|
| Switch | `basic.switch` | HL14, M3 | Picks one of several inputs. |
| Wire Point | `basic.wire_point` | HL14, M3 | A dot on a wire to route it neatly. |
| Send | `basic.send` | HL14, M3 | Sends a value to Receive nodes by a channel name (hidden link). |
| Receive | `basic.receive` | HL14, M3 | Receives the value of a Send node. |
| Coastline Shaper | `water.coastline_shaper` | HL3, M3 | Shapes a beach or cliff profile along the shore. |
| Water Flow | `water.water_flow` | HL30, M5 | Simulates shallow surface water over time (depth, velocity). |
| Branching Gullies | `rock.branching_gullies` | HL7, M3 | Adds branching erosion gullies as a fast filter, with no simulation. |
| Point Stamp | `compose.point_stamp` | HL9, M3 | Stamps a shape (crater, cone, ...) at points or along a path. |
| Seamless Tile | `compose.seamless_tile` | HL20, M3 | Makes any field tile seamlessly. |
| Gradient Blend | `compose.gradient_blend` | HL21, M3 | Merges two terrains so that their slopes match at the seam. |
| Cliff Boost | `compose.cliff_boost` | HL21, M3 | Makes steep slopes steeper, into real cliffs. |
| Terrain Resynthesis | `form3d.terrain_resynthesis` | HL26, M5 | Expands or reshuffles a real elevation map from its own patches. |
| Road Network | `route.road_network` | HL29, M5 | Grows a road network that links towns. |

## Later option names (M3 to M5)

| Where | Names | Package | Meaning |
|---|---|---|---|
| Noise kinds (later) | Dendritic, Gabor, Phasor, Wavelet | HL8, HL22 | More Noise kinds (branching valleys, oriented stripes, band-limited noise). |
| Flow accumulation methods | Routed, Stochastic | HL6 | How flow is summed: along routes (today) or with random particles. |
| Hydraulic Erosion routing options | Single receiver, Random per iteration | HL5 | How the stream solve picks the downhill neighbour. |
| Coastline Shaper modes | Shore profile, Smooth shore | HL3 | The modes of Coastline Shaper. |
| Point Stamp shapes and blends | Crater, Cone, Dome, Island, Input; Max, Add | HL9 | The stamp shapes, and how stamps combine. |
| Seamless Tile modes | Cross-fade, Best cut | HL20 | The modes of Seamless Tile. |
| Output layouts (new) | Splat RGBA, Normal map, Adaptive mesh, USD scene | HL1, HL10, HL25 | New file layouts of the Output node. |
| Splat presets | Unity, Unreal, Godot | HL1 | Names of the target engines, used only to describe the splat file layout. |
| Normal map conventions | OpenGL (Y up), DirectX (Y down) | HL1 | The green channel direction of a normal map. |
| Rock Layers modes (new) | Per block | HL27 | Rock strata with their own offset and tilt in each block. |
| Node actions (new) | Save as preset, Apply preset, Replace with | HL2, HL13 | Commands on a node's card: presets and changing the node type. |

## Decision N1 (already made, 2026-12-20)

The six approved labels that another free terrain tool also uses stay: Clamp, Constant, Remap, Path, Path Resample, Slope.

## After you approve

The rows move into the approved tables of `docs/names.md` with the status *approved* (renamed rows get the new name in code, docs and `docs/names.md`). At the M2.5 merge the strict check `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` must pass: it fails while any node or option in use still has only a proposed row.
