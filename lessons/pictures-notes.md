# Pictures of the 3D lesson and the weather lesson, third version (after the review)

Program: terrane 1.1.2, CPU. Only node types that exist. Final graphs: `render3d.terrane`, `weather.terrane` (and `.tspec`). `sim_res` is not stored. Test copies used simulation 1,024, the default of the app. All lines that changed: `render3d.diff`, `weather.diff`.
The base for the changes is `tut/plan-work/graphs` (with the corrections of plan.md 5.2), so both Outputs of the 3D graph still read Water Bodies and Color Layers.

## Files
- `render3d-1280x720.png`: what the app writes with Render (inputs 2,048 px, simulation 1,024). `render3d-large-2560x1440.png`: simulation 2,048.
- `weather-clouds-1024.png`, `weather-climate-1024.png`, and `-large-2048.png` of each.
- `before-after.png`.
- `check-3d-optional-nodes.png`: without snow, without crags, without water, without erosion, without bounces, complete.
- `check-3d-sun-and-haze.png`: complete; Elevation 10; Elevation 10 and Haze 3 (final graph).
- `check-weather-seeds-and-settings.png`: row 1: Seed 0 to 3. Row 2: Day 70; without Blur; without Landform; without relief shade (Map Sheet bypassed). Row 3: rainfall; wind from 90 degrees; Temperature.
- `review-second-to-third.png`: left the second version, right the final one.

## 3D picture (12 nodes, as before)
| Fault | Cause | Change |
|---|---|---|
| Sky gray-green | The sky model has only one scattering of light, so the air at the horizon is gray-green. A low sun makes it stronger. Haze does not act on the sky | Sun Elevation 28 -> 36, Azimuth 235 -> 262. Fog 0.014, Fog Thickness 2,500 m: a thin white layer also in front of the sky. Exposure 0.7 -> 1.2 |
| Lake not clear | Shallow water over green ground, camera high | Lower land (base 150 -> 60 m, sea level 400 -> 330 m). Camera low: View Elevation 12 -> 1.8. The mountains now show in the water |
| Flat composition | The range filled the whole land | Range footprint 0.9 -> 0.55 deep, moved to 3,200 m north, height 1,800 -> 2,200 m, sharper crests. Camera View From 176, Distance 0.7, Field of View 25, Target North 0.67. Islands in front, lake, wall, snow |
| Brown spots on the snow | Slope Limit 40 and Concavity 0.7 remove the snow from crests | Slope Limit 66, Concavity 0.25, Snowfall 6 m, Snow Line 1,150 m. All tops now have snow |
| Rock looks like wax | Thermal Erosion makes smooth slopes. More pixels did not help (1,536 px looked the same) | Thermal Erosion is out, Fine Detail is in: Ridged, scale 420 m, amplitude 60 m, only above 450 m |
| Colors | - | Palette "cur.alpine-dawn" (built in), Stream Strength 1.5, Rock Slope 55, Tree Line 0.42 |
| Render needs much memory | Three simulations stood one after the other | Water Bodies, ground color and snow color now read Fine Detail, not Snow Cover or Water Bodies |

Why each node is there: Noise = low ground and bays. Landform = the mountains. Hydraulic Erosion = valleys. Fine Detail = crags. Snow Cover = where the snow lies. Water Bodies = the lake. Palette Map 1 = ground color. Palette Map 2 = snow color. Color Layers = snow on the ground. Camera View = the picture. Two Outputs = files.

### Changed rows for plan.md 5.3 and 5.4
- Remove: Thermal Erosion optional. Add: **Fine Detail optional**, `without: bypass`, checked: run (without it the rock is smooth).
- Not in this graph, add: Thermal Erosion, not needed. "It makes smooth slopes. This picture needs crags." Checked: run.
- All other roles stay. Bypass tested with pictures: Color Layers (no snow), Water Bodies (green plain; flat steps on the old lake floor are visible), Hydraulic Erosion, Fine Detail.
- The key `slopes` is now `crags`. The keys of all other nodes stay.
- All lesson steps stay valid. Tested: Elevation 10 gives long warm shadows, Haze 3 is clear to see.

## Weather (11 -> 15 nodes)
| Fault | Cause | Change |
|---|---|---|
| Straight stripes, hard edges | The Cloud cover output itself has them. 12 seeds and days were tried: each one has a hard edge at the coast. A softer ramp alone cannot help | New: Convert (mask to 0..1) and Blur 14 km |
| No cloud shapes | One cell of the weather grid is 2 to 4 km | New: Noise (70 km, 9 octaves, warp 22 km) and Field Math Add |
| Clouds look like paint | One white | Ramp: transparent, gray, white |
| Map is one straight strip | The range was longer than the world | Range size 175 km, 2,200 m high, 0.7 deep, turned to 70 degrees; Climate Wind Strength 1.8; Noise seed 11, more land. Brighter sea and land |

Weather State still decides where clouds are: Seed 0 to 3 give four clearly different pictures. Its Grid is 100 (the default), not 200, because Blur removes the difference.
Honest text for the lesson: "Weather State says where the clouds are. The noise gives them their small shapes."

Not good enough: Grow/Shrink with a feather in place of Convert and Blur (one node less) gives round spots. Cloud cover without Blur gives white spots on the mountains.

### Changed rows for plan.md 5.3
- Convert **needed** (Blur and Field Math take heights, not masks).
- Blur **optional**, `without: bypass`, checked: run (hard edges).
- Noise 2 (key `puffs`) **needed** for cloud shapes. Its wire goes to the required input A of Field Math.
- Field Math **needed**.
- "Cloud colors" now reads Field Math, not Weather State. All other roles stay. The two Noise nodes stand in frames with their own titles, by the rule of 5.2.
- Lesson steps stay valid. The number of nodes in the summary changes to 15.
- Temperature in step 4 is almost one orange color, also with wide mountains. This comes from the Climate node, not from this graph.

## Times and memory
4 cores, another build at the same time (load 8 to 12), so times are high.
| Work | Before | After |
|---|---|---|
| 3D color, 512 px | 14.2 s, 2.3 GB | 15.0 s, 1.0 GB |
| Render, 1,280 x 720, inputs 1,024 | 29 s (960 x 540) | 48 s; 32 to 40 s with less load |
| **Render as in the app, inputs 2,048** | not finished: stopped at 9.9 GB | **126 to 162 s, 6.7 to 7.4 GB**; third version 70 s and 6.8 GB with less load |
| Large 2,560 x 1,440, simulation 2,048 | - | 176 s, 5.0 GB; third version 108 s, 5.0 GB |
| Clouds, 512 / 1,024 / 2,048 px | 3.1 s / - / - | 2.9 / 6.4 / 13.9 s |
| Climate map, 512 / 1,024 / 2,048 px | 11.1 s / - / - | 14.0 / 11.0 / 15.4 s |

## Review (third version)
The files gave the same pictures as the second version: both weather maps pixel by pixel; the 3D picture by eye only, because it was repeated with inputs of 1,024 px.
| Fault found | Change |
|---|---|
| 3D: the two main tops were bare and brown | Slope Limit 56 -> 66, Concavity 0.3 -> 0.25 |
| 3D: land in front dark and flat | Palette cur.highland-summer -> cur.alpine-dawn, Stream Strength 0.4 -> 1.5 (small light streams) |
| 3D: air at the horizon a little gray-green | Fog 0.01 -> 0.014. More fog makes the sky gray |
| Weather: Wind From 90 gave almost the same map, so lesson step 5 showed nothing | Climate Wind Strength 1.8 (1 is normal), range 3,000 -> 2,200 m, depth 0.5 -> 0.7, rotation 65 -> 70. The wet side now moves from the west slope to the east slope |

No node, wire, key or note text changed. Repeated on the final graphs by bypass: Color Layers, Fine Detail, Water Bodies, Hydraulic Erosion (3D, 960 x 540, inputs 1,024 px); Blur, Landform, second Map Sheet (weather, 1,024 px). The nodes marked needed were not removed one by one.

## Open
1. The app always renders with inputs of 2,048 px (`RENDER_INPUT_RES` in camera_view.rs). The picture takes about 2 to 3 minutes here and about 7 GB. This is too much for a computer with 8 GB. The graph cannot change this. Inputs of 1,024 px need 1.4 to 2.2 GB and look almost the same at 1,280 x 720. A setting or a lower value for small pictures needs the code lane. Without it, step 4 must say that the picture takes some minutes.
2. The large picture shows a few thin dark lines in the lake below the dark wall. They come from flat steps in the lake floor. They do not show at 1,280 x 720.
3. Elevation 10 makes the sky olive yellow. This comes from the sky model, not from this graph.
4. The app window was not used. The command line made all pictures.
