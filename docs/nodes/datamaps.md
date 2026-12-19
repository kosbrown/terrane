# Pack datamaps (N16)

Data map nodes read a height field and make masks and maps from it: how steep, how bent, how
much sky or sun a place sees, where soil lies, and which way the ground faces. Their outputs
feed colouring, scattering and masks. All nodes run on the CPU; the CPU result is the
reference. Occlusion gets a GPU kernel later (GP5), which must match the CPU result.

Speeds are for 1024 x 1024 pixels of 16 m, default settings, measured in the test build
(optimised, with debug info) on the 4-core development machine
(`cargo test -p terrane-pack-datamaps --test speed -- --ignored --nocapture`).

| Node | Type id | Locality | 1 thread ns/px | 4 threads ns/px |
|---|---|---|---:|---:|
| Slope (Scale 0) | `datamaps.slope` | Halo (1 px + blur) | 16 | 11 |
| Slope (Scale 100 m) | | | 27 | 15 |
| Curvature (Scale 50 m) | `datamaps.curvature` | Halo (1 px + blur) | 21 | 11 |
| Occlusion, Preview | `datamaps.occlusion` | Halo (up to 256 px) + context | 1598 | 426 |
| Occlusion, Final | | | 6330 | 1621 |
| Occlusion, Final, Radius 5000 m | | | 7456 | 1984 |
| Sun Shadow | `datamaps.sun_shadow` | Halo (up to 256 px) + context | 343 | 111 |
| Sun Exposure (12 samples) | `datamaps.sun_exposure` | Halo (up to 256 px) + context | 2674 | 979 |
| Sun Exposure, Shadows off | | Halo (1 px) | 27 | 12 |
| Soil Cover | `datamaps.soil_cover` | Halo (1 px + blur) | 31 | 12 |
| Direction Hue (from height) | `datamaps.direction_hue` | Halo (1 px) | 39 | 13 |

Occlusion is the slow node: it scans 16 (or 32) directions around each pixel. Sun Exposure with
shadows runs one shadow sweep per sample, so it costs about Samples x Sun Shadow / 1.5.
At 1024 px the CLI builds Occlusion in about 4.3 s, Sun Exposure in 2.8 s and Sun Shadow in
1.3 s (4 threads, including the terrain).

## Slope

Shows how steep the ground is.

- **Scale**: blurs the height by this many metres before measuring. 0 is off.
- **Low**, **High**: the mask is 0 at the Low angle and 1 at the High angle, in degrees.

Outputs: **Mask** (0..1) and **Slope** (the angle in degrees). The slope uses the 3 x 3 Horn
method (`ops::gradient`).

## Curvature

Shows how the ground bends. Hollows and valleys are concave. Crests and ridges are convex.

- **Kind**: General measures the bend in every direction. Profile measures it down the slope.
  Plan measures it across the slope.
- **Scale**: blurs the height first, in metres. Default 50 m. Without it the map shows
  every small bump.
- **Show**: Both shows crests dark and hollows bright around a middle grey. Convex shows only
  crests. Concave shows only hollows.
- **Bend Radius**: a bend this tight (radius in metres) gives a full mask. Default 150 m.

Outputs: **Mask** and **Curvature** (in 1/m, positive in hollows). The value comes from the
Zevenbergen and Thorne fit (`ops::gradient`).

## Occlusion

Shows how much of the sky each point sees. Open ground and peaks are bright. Valleys, pits and
the feet of cliffs are dark.

- **Radius**: how far each point looks for hills, in metres. Default 1500 m.
- **More Directions**: 32 directions near each point instead of 16. Smoother, slower.
- **Contrast**: raises the result to this power. Above 1 darkens the dark places more.

Output: **Occlusion** (1 = open sky). The node uses the horizon scan of `terrane-light`.
Near each point it reads the full-resolution height. Farther out it reads a coarse copy of the
whole world (the context field), so a far hill darkens a valley even when the view shows only
a small part of the world. The setting ids stay fixed for the GPU kernel (GP5); any change of
the result raises the node's version.

## Sun Shadow

Shows where the terrain lies in the shadow of other terrain.

- **Sun From**: Direction uses Azimuth and Elevation. Time of Day uses Latitude, Day of Year and Time.
- **Azimuth**, **Elevation**: where the sun is, in degrees (0 = north, 90 = east).
- **Latitude**, **Day of Year**, **Time**: the place, the day of the year and the local solar time in hours.
- **Softness**: the size of the sun disc in degrees. Larger values give softer shadow edges.

Outputs: **Lit** (1 in sun, 0 in shadow) and **Direct Light** (Lit times the angle of the sun on
the slope). Shadows from far hills come from the coarse context field, like Occlusion.

Action **Use viewport sun**: copies the sun of the 3D view into the node (Sun From becomes
Direction).

## Sun Exposure

Shows how much direct sun each place gets in one day.

- **Latitude**, **Day of Year**: the place and the day of the year.
- **Samples**: how many sun positions over the day. More is smoother and slower.
- **Shadows**: when on, other hills cast shadows. Off is much faster.
- **Softness**: the sun disc size, as in Sun Shadow.

Outputs: **Exposure** (0..1, the share of the day's sun the place gets, 1 for flat open
ground facing the sun all day) and **Hours** (hours of direct sun).

## Soil Cover

Estimates where loose soil lies: on gentle slopes, in hollows and along water courses. Steep
rock and sharp crests stay bare.

- **Max Slope**: no soil above this angle. Soil fades out from half of it.
- **Scale**: blurs the height before measuring, in metres.
- **Base Cover**: the cover on flat, plain ground.
- **Hollows**: how much hollows add (and crests take away).
- **Bend Radius**: the bend that counts as a full hollow, in metres.
- **Flow**: how much a wired flow mask adds along water courses.
- **Full Value**: a wired flow, sediment or soil flow value this large counts as full.

Inputs: **Height**, and optional **Flow**, **Sediment** and **Soil Flow** masks. A wired
Sediment or Soil Flow map replaces the estimate (the larger of the two is used); the slope
limit still applies. Bypassed, the node passes the Sediment input through.

## Direction Hue

Shows a direction map as colour. The hue gives the direction, the strength gives the length.

- **Full Length**: a vector this long gets full colour.
- **Fade Short**: short vectors fade to grey.

Inputs: **Direction** (a vector map, for example flow direction) or **Height** (then the colour
shows which way the ground faces downhill). With no input the node shows grey and a warning.
The colours have the same lightness in every direction (Oklch), so no direction looks brighter.

## Default display gradients

`terrane_pack_datamaps::display::display_for(output_id)` gives the default display of standard
outputs: a gradient for `sediment`, `soil_flow`, `wear`, `deposit`, `debris`, `snow_depth`,
`flow`, `slope`, `curvature`, `occlusion`, `shadow`, `exposure` and `soil`, and the Direction Hue
colours for `flow_dir`. Other outputs have no default.

## Far field and accuracy

Occlusion, Sun Shadow and Sun Exposure look far. They read the full height inside a halo
(up to 256 px, at most 8 km) and the coarse context field beyond. Tiles and the whole world
match exactly at a given context size. The table compares the 1024 px world built with a
coarse context against the full-resolution result (`tests/far_field.rs`):

| Node | Context 256 px: rms / max | Context 64 px: rms / max |
|---|---|---|
| Occlusion | 0.0001 / 0.0006 | 0.0003 / 0.0020 |
| Sun Shadow (Lit, sun 8 deg) | 0.017 / 0.90 | 0.043 / 1.0 |
| Sun Exposure | 0.003 / 0.14 | 0.008 / 0.15 |

Sun Shadow can differ by a whole step at single pixels on shadow edges from far hills: the
coarse heights move the edge by a few pixels. Low suns show this most.
