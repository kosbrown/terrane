# Pack datamaps (N16)

Data map nodes read a height field and make masks and maps from it: how steep, how bent, how
much sky or sun a place sees, where soil lies, which way the ground faces, how exposed a
coast is to waves, which landform a place is, how rough it is, where water collects, which
pixels are alike over several maps, and where one kind of feature (valley floors, bumps, slopes
facing a point, the seam of a blend, soil or rock) lies. Their outputs
feed colouring, scattering and masks. All nodes run on the CPU; the CPU result is the
reference. Occlusion also has a GPU kernel (GP5), which matches the CPU result within 2/255.

Speeds are for 1024 x 1024 pixels of 16 m, default settings, measured in the test build
(optimised, with debug info) on the 4-core development machine
(`cargo test -p terrane-pack-datamaps --test speed -- --ignored --nocapture`).

| Node | Type id | Locality | 1 thread ns/px | 4 threads ns/px |
|---|---|---|---:|---:|
| Slope (Scale 0) | `datamaps.slope` | Halo (1 px + blur) | 16 | 11 |
| Slope (Scale 100 m) | | | 27 | 15 |
| Curvature (Scale 50 m) | `datamaps.curvature` | Halo (1 px + blur) | 21 | 11 |
| Curvature, Scales 3 / 4 (HR13) | | Halo (1 px + blur of the largest scale) | 50 / 80 | |
| Occlusion, Preview | `datamaps.occlusion` | Halo (up to 256 px) + context | 1598 | 426 |
| Occlusion, Final | | | 6330 | 1621 |
| Occlusion, Final, Radius 5000 m | | | 7456 | 1984 |
| Sun Shadow | `datamaps.sun_shadow` | Halo (up to 256 px) + context | 343 | 111 |
| Sun Exposure (12 samples) | `datamaps.sun_exposure` | Halo (up to 256 px) + context | 2674 | 979 |
| Sun Exposure, Shadows off | | Halo (1 px) | 27 | 12 |
| Soil Cover | `datamaps.soil_cover` | Halo (1 px + blur) | 31 | 12 |
| Direction Hue (from height) | `datamaps.direction_hue` | Halo (1 px) | 39 | 13 |
| Coastal Fetch (16 directions, 10 km, half the map water) | `datamaps.coastal_fetch` | Halo (up to 256 px) + context | 4894 | 1542 |
| Coastal Fetch, 8 directions | | | 2151 | 822 |
| Coastal Fetch, 32 directions | | | 7800 | 2835 |
| Coastal Fetch, Wind Direction on | | | 1215 | 540 |
| Coastal Fetch, Max Fetch 2 km | | | 2882 | 1119 |
| Landform Classes (Radius 600 m, Scale 100 m) | `datamaps.landform_classes` | Halo (radius + blur) | 1224 | |
| Landform Classes, 128 steps a direction | | | 4252 | |
| Terrain Metrics, Position index (Radius 300 m) | `datamaps.terrain_metrics` | Halo (radius) | 75 | |
| Terrain Metrics, Position index, Radius 2000 m | | | 784 | |
| Terrain Metrics, Ruggedness index (300 m) | | Halo (radius + blur) | 59 | |
| Terrain Metrics, Rugosity (300 m) | | | 116 | |
| Feature Select, Valley (Radius 150 m, 3 scales) | `datamaps.feature_select` | Halo (3 x largest scale + 1 px) | 110 | |
| Feature Select, Soil and rock (150 m, 3 scales) | | | 108 | |
| Feature Select, Blob (150 m) | | Halo (3 x radius + 1 px) | 19 | |
| Feature Select, Facing slope (150 m) | | | 30 | |
| Feature Select, Seam | | Halo (none) | pointwise, not measured | |

Occlusion is the slow node: it scans 16 (or 32) directions around each pixel. Sun Exposure with
shadows runs one shadow sweep per sample, so it costs about Samples x Sun Shadow / 1.5.
At 1024 px the CLI builds Occlusion in about 4.3 s, Sun Exposure in 2.8 s and Sun Shadow in
1.3 s (4 threads, including the terrain). Coastal Fetch costs about 0.3 us per ray and water
pixel (land pixels are nearly free), so its cost grows with Directions and with the share of
water; with Wind Direction on, only the rays within 45 degrees of the wind are cast. The CLI
builds it at 1024 px in about 4 s (no wind) and 1.4 s (wind). The HR6 nodes were measured
single-threaded only (`cargo test -p terrane-pack-datamaps --test metrics -- --ignored
speed_table --nocapture`; the HR13 rows with `hr13_speed_table`). Landform Classes costs about 4 ns per sample (8 directions x steps) plus the
smoothing; the position index grows with the radius (two reads per disc row). The two Global
nodes pay mostly in `prepare` at S: Drainage Metrics with the fixture terrain takes 1.2 s at
S = 1024 and about 4.5 s at S = 2048 (the CLI at 1024 px with the default context 4096, 4
threads); Map Clusters with terrain and slope 1.0 s and 1.5 s. Their tile phase is cheap
(about 15-25 ns/px). Coastal Fetch speeds:
`cargo test -p terrane-pack-datamaps --test far_field -- --ignored coastal_fetch_speed --nocapture`
(measured while another build ran on the machine, so they are on the slow side).

## Slope

<!-- example: datamaps.slope -->
![Slope example](examples/datamaps.slope.png)

*Example (`assets/examples/datamaps.slope.terrane`): Slope from flat (black) to 45 degrees and more (white).*
<!-- /example -->

Shows how steep the ground is.

- **Scale**: blurs the height by this many metres before measuring. 0 is off.
- **Low**, **High**: the mask is 0 at the Low angle and 1 at the High angle, in degrees.

Outputs: **Mask** (0..1) and **Slope** (the angle in degrees). The slope uses the 3 x 3 Horn
method (`ops::gradient`).

<!-- guide-tips -->
Tips:

- Use the mask to limit a node to steep or flat ground.
- Connect Mask to Area of Thermal Erosion to erode only steep slopes.
- Low and High set the slopes that become 0 and 1.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node compares the height of each point with the points next to it. A large difference is a steep slope. Steep ground becomes bright and flat ground becomes dark.
effect scale: Makes the ground smooth before the node measures it. A higher value ignores small bumps. The measured slopes are then gentler, so the mask becomes darker.
effect low: A higher value makes more of the gentle ground fully black. It changes only the Mask output.
effect high: A lower value makes more of the ground fully white. A higher value makes the mask darker. When it is not above Low, the mask has a hard edge at Low.
port height: The ground that the node measures.
port mask: White on steep ground and black on flat ground.
port slope: The slope of each point in degrees. Low and High do not change it.
when: Use it to put rock on steep ground. Use it to make erosion work only on the cliffs.
not: Do not use it to select only the slopes between two limits. Band Select does that. Do not connect the Slope output to a mask input. All ground of 1 degree or more is then white.
similar basic.band_select: Selects the slopes between two limits.
similar datamaps.curvature: Shows crests and hollows, not steepness.
look: The mountain sides are white and the flat ground is black.
try high: 60
try low: 25
try scale: 500
<!-- /guide-page -->

## Curvature

<!-- example: datamaps.curvature -->
![Curvature example](examples/datamaps.curvature.png)

*Example (`assets/examples/datamaps.curvature.terrane`): Curvature: concave valleys bright, convex ridges dark.*
<!-- /example -->

Shows how the ground bends. Hollows and valleys are concave. Crests and ridges are convex.

- **Kind**: General measures the bend in every direction. Profile measures it down the slope.
  Plan measures it across the slope.
- **Scale**: blurs the height first, in metres. Default 50 m. Without it the map shows
  every small bump.
- **Show**: Both shows crests dark and hollows bright around a middle grey. Convex shows only
  crests. Concave shows only hollows.
- **Bend Radius**: a bend this tight (radius in metres) gives a full mask. Default 150 m.
- **Scales** (HR13): measures the bend at 1 to 4 sizes (Scale, 2 x, 4 x, 8 x Scale) and
  averages them, each weighted by its size (`curvature_i * 2^i`: the scale-normalised
  curvature, so a large and a small feature of the same shape weigh alike; Koenderink and van
  Doorn 1992, "Surface shape and curvature scales"). Large and small features then show
  together. Default 1: the one-scale result, bit for bit as before (checked against goldens
  blessed before the change). With Scale 0 there is only one scale.

Outputs: **Mask** and **Curvature** (in 1/m, positive in hollows; with several scales in 1/m at
the first scale). The value comes from the Zevenbergen and Thorne fit (`ops::gradient`).
**Stencil** (M2.5 terrain verification, `impl_version` 2): the fit samples the smoothed ground
one pixel apart up to a smoothing of 16 pixels and Scale / 8 apart above (`stencil_px`). With
a one-pixel stencil, the f32 rounding of a wide blur was as large as the curvature at fine
pixels (a 150 m smoothing at 3.5 m pixels gave salt-and-pepper masks); the smoothed ground has
no detail below the Scale, so the wider stencil loses nothing (within 2 % on a bowl, against
33 % with one pixel). Results below 16 pixels of smoothing are unchanged, bit for bit.
Halo: the blur of the largest scale (3 x Scale x 2^(Scales - 1)) plus the stencil of that
scale (one pixel up to 16 pixels of smoothing). Cost: one blur
and one 3 x 3 pass per scale (about 13, 50 and 80 ns/px for 1, 3 and 4 scales at Scale 50 m).

<!-- guide-tips -->
Tips:

- Use the mask to find hollows, valleys, crests or ridges.
- Use Show to select concave ground, convex ground or both.
- Use the mask to color crests, or to limit a node to valleys.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node measures how the ground bends at each point. A crest bends down on its sides. A hollow bends up on its sides. The tighter the bend, the stronger the mask.
effect kind: General measures the bend in all directions. Profile measures it only down the slope, and Plan measures it only across the slope. Each one makes other lines bright and dark.
effect scale: Makes the ground smooth before the node measures it. A higher value shows only the large crests and hollows, and the mask becomes weaker. At 0 each small bump shows.
effect select: Both shows crests dark, hollows bright and flat ground gray. Convex shows only the crests in white. Concave shows only the hollows in white.
effect radius: A higher value also shows gentle bends, so more of the map is black or white. A lower value shows only the sharpest bends. It changes only the Mask output.
effect scales: A higher value also measures larger shapes. Small lines become weaker and large ridges and valleys become clearer. It uses more sizes only when Scale is above 0.
port height: The ground that the node measures.
port mask: Shows the crests, the hollows or both. Show decides which.
port curvature: The bend as a number. It is positive in hollows and negative on crests.
when: Use it to put light color on ridges or dark color in hollows. Use it to find the places where soil collects.
not: Do not use it to find steep ground. Slope does that. Do not use it on ground with noise when Scale is 0.
similar datamaps.feature_select: Selects the full valley floor, not only the bend.
similar datamaps.occlusion: Makes deep valleys and the feet of cliffs dark.
look: The crests of the mountains are white.
try select: concave
try radius: 300
try scales: 4
<!-- /guide-page -->

## Occlusion

<!-- example: datamaps.occlusion -->
![Occlusion example](examples/datamaps.occlusion.png)

*Example (`assets/examples/datamaps.occlusion.terrane`): Sky seen from each place: open ridges bright, deep valleys dark.*
<!-- /example -->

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

With GPU compute on, Occlusion can run on the graphics card: the same scan in the same steps
and directions, within 2/255 of the CPU result (on the software Vulkan driver of the test
machine it gave the same values). The pyramids are still built on the CPU. When the card
cannot take the job, the node runs on the CPU and the app shows one notice.

<!-- guide-tips -->
Tips:

- Use the mask to make valleys and the feet of cliffs darker in a color map.
- Use it after Invert to put moss or soil in hollows.
- Increase Radius to find larger hollows.
<!-- /guide-tips -->

<!-- guide-page -->
how: Each point looks around in all directions. Hills near it hide a part of the sky. The mask is white where the point sees all of the sky, and dark where it sees less.
effect radius: How far each point looks. A low value makes only small, narrow hollows dark. A high value also makes wide valleys darker. A value below the size of one pixel gives a white mask.
effect more_directions: On looks in more directions and takes more time. In the example you do not see the change.
effect contrast: A higher value makes the dark places darker. White places stay white. A value below 1 makes the mask paler.
port height: The ground to measure.
port mask: White on tops and open ground, darker in valleys and below cliffs.
when: Use it to make the valleys of a color map darker. Use it to find protected hollows, for example for moss or soil.
not: Do not use it for the shadow of the sun. Sun Shadow does that. Do not use it to find only valley floors. Feature Select gives a clearer mask.
similar datamaps.curvature: Shows how the ground bends. It looks only at a small area.
similar datamaps.sun_shadow: Shows the shadow of the sun at one time.
similar render.light_bake: Makes light and shadow in color for a finished picture.
look: The tops are white. The narrow valleys are gray.
try contrast: 3
try radius: 4000
<!-- /guide-page -->

## Sun Shadow

<!-- example: datamaps.sun_shadow -->
![Sun Shadow example](examples/datamaps.sun_shadow.png)

*Example (`assets/examples/datamaps.sun_shadow.terrane`): Light and cast shadows of an afternoon sun from the west-north-west, 25 degrees high.*
<!-- /example -->

Shows where the terrain lies in the shadow of other terrain.

- **Sun From**: Direction uses Azimuth and Elevation. Time of Day uses Latitude, Day of Year and Time.
- **Azimuth**, **Elevation**: where the sun is, in degrees (0 = north, 90 = east).
- **Latitude**, **Day of Year**, **Time**: the place, the day of the year and the local solar time in hours.
- **Softness**: the size of the sun disc in degrees. Larger values give softer shadow edges.

Outputs: **Lit** (1 in sun, 0 in shadow) and **Direct Light** (Lit times the angle of the sun on
the slope). Shadows from far hills come from the coarse context field, like Occlusion.

Action **Use viewport sun**: copies the sun of the 3D view into the node (Sun From becomes
Direction).

<!-- guide-tips -->
Tips:

- Set Sun From to Direction or Time of Day.
- Use the Lit mask to make the shadows darker in a color map.
- Direct Light also makes slopes that face away from the sun darker.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node puts the sun at one place in the sky. From each point it looks to the sun. When a hill is between them, the point is in the shadow.
effect sun_from: Direction uses Azimuth and Elevation. Time of day uses Latitude, Day of Year and Time. Then the node finds the place of the sun itself.
effect azimuth: Only when Sun From is Direction. Turns the sun around the map. 90 is east and 270 is west. The shadows fall to the other side.
effect elevation: Only when Sun From is Direction. A low sun makes long shadows. With 60 there was no shadow in the example. Below 0 all ground is dark.
effect latitude: Only when Sun From is Time of day. Moves the place to the north or the south. This changes the height and the direction of the sun.
effect day: Only when Sun From is Time of day. A winter day has a low sun and long shadows. A summer day has a high sun and few shadows.
effect hour: Only when Sun From is Time of day. 12 gives the shortest shadows. Early morning and evening give long shadows. At night all ground is dark.
effect softness: A higher value makes the edges of the shadows softer. 0 gives hard edges. The change is small.
port height: The ground that gets the light and makes the shadows.
port mask: White in the sun and black in the shadow of another hill. The edge is gray.
port light: The light on each slope. Slopes that face the sun are bright, and slopes that face away are dark. Shadows are black.
when: Use it to put the shadows of one time into a color map. Use it to see which valleys are dark in the evening.
not: Do not use it for the sun of a full day. Sun Exposure does that. Do not add it to a picture that already has light and shadows, for example from Camera View.
similar datamaps.sun_exposure: Adds the sun of a full day.
similar render.relief_shade: Makes the gray light of a printed map.
similar render.light_bake: Makes sun and sky light in color.
look: Long black shadows lie behind the mountains, on the side away from the sun.
try elevation: 5
try azimuth: 120
try sun_from: time
<!-- /guide-page -->

## Sun Exposure

<!-- example: datamaps.sun_exposure -->
![Sun Exposure example](examples/datamaps.sun_exposure.png)

*Example (`assets/examples/datamaps.sun_exposure.terrane`): Hours of sun on midsummer day at 45 degrees north.*
<!-- /example -->

Shows how much direct sun each place gets in one day.

- **Latitude**, **Day of Year**: the place and the day of the year.
- **Samples**: how many sun positions over the day. More is smoother and slower. Very few samples
  give too much light.
- **Shadows**: when on, other hills cast shadows. Off is much faster.
- **Softness**: the sun disc size, as in Sun Shadow.

Outputs: **Exposure** (0..1, the share of the day's sun the place gets, 1 for flat open
ground facing the sun all day) and **Hours** (hours of direct sun).

<!-- guide-tips -->
Tips:

- Set Latitude and Day of Year for the place and the season.
- Use the mask to put plants on sunny slopes or snow on shaded slopes.
- The Hours output gives the hours of direct sun.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node moves the sun over the terrain for one day. At each step it finds the light on each slope and the shadows of the hills. Then it adds all steps.
effect latitude: A higher value is nearer to the north pole. In summer the days become longer, but the sun is lower and gives less light. A negative value is in the south, where day 172 is winter.
effect day: Changes the season. 172 is summer in the north and gives long days. 355 is winter: the days are short, and slopes that face north can get no sun.
effect samples: How many times the node looks at the sun. A low value gives large steps in the hours, and the light can be too high. A high value is more exact and takes more time.
effect shadows: On lets hills put shadows on other ground, so the valleys get fewer hours. Off is faster. Then only the direction and the slope of the ground count.
effect softness: A higher value makes softer edges between more and fewer hours. The change is small. You need Shadows on.
port height: The ground for the sun.
port mask: White gets much sun and dark gets little. It is almost never fully white, because the sun is not always above the ground.
port hours: The hours of direct sun on that day.
when: Use it to put plants on sunny slopes, or snow on slopes in the shade. Use it to compare summer and winter.
not: Do not use it for the light of one moment. Sun Shadow does that and is faster. Do not use it for clouds or temperature. Climate gives those.
similar datamaps.sun_shadow: Shows sun and shadow at one time of the day.
similar climate.climate: Gives rain, snow and temperature through the year.
look: Tops get many hours of sun. Deep valleys and steep slopes get fewer.
try day: 355
try latitude: 20
try shadows: false
<!-- /guide-page -->

## Soil Cover

<!-- example: datamaps.soil_cover -->
![Soil Cover example](examples/datamaps.soil_cover.png)

*Example (`assets/examples/datamaps.soil_cover.terrane`): Where soil stays: on gentle slopes and in hollows.*
<!-- /example -->

Estimates where loose soil lies: on gentle slopes, in hollows and along water courses. Steep
rock and sharp crests stay bare.

- **Max Slope**: no soil above this angle. Soil fades out from half of it.
- **Scale**: blurs the height before measuring, in metres.
- **Base Cover**: the cover on flat, plain ground.
- **Hollows**: how much hollows add (and crests take away).
- **Bend Radius**: the bend that counts as a full hollow, in metres. Larger values make the effect
  stronger.
- **Flow**: how much a wired flow mask adds along water courses.
- **Full Value**: a wired flow, sediment or soil flow value this large counts as full.

Inputs: **Height**, and optional **Flow**, **Sediment** and **Soil Flow** masks. A wired
Sediment or Soil Flow map replaces the estimate (the larger of the two is used); the
settings for slope and hollows then have no effect. Bypassed, the node passes the Sediment input through.

<!-- guide-tips -->
Tips:

- Connect Sediment of Hydraulic Erosion to Sediment.
- Without these wires, the node estimates the soil from the shape of the ground.
- Use the mask to color soil and plants.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node makes a mask of the ground with soil. Without a soil map, it looks at the shape of the ground. Gentle ground and hollows become bright, and steep ground and crests become dark. A wire on Sediment or Soil Flow replaces this with the map from that wire.
effect max_slope: Only when Sediment and Soil Flow have no wire. A lower value removes the soil from more slopes. A higher value also puts soil on steep ground.
effect scale: Only when Sediment and Soil Flow have no wire. A higher value ignores small bumps and hollows. A very high value makes almost all ground the same gray. 0 shows each small shape.
effect base: Only when Sediment and Soil Flow have no wire. A higher value makes all ground that is not steep brighter.
effect concavity: Only when Sediment and Soil Flow have no wire. A higher value makes the hollows brighter and the crests darker. At 0 only the slope decides.
effect radius: Only when Sediment and Soil Flow have no wire. A higher value also counts the gentle hollows and crests, so the difference between them becomes stronger. A lower value makes it weaker.
effect flow_weight: Only when Flow has a wire, and Sediment and Soil Flow have none. A higher value makes the ground along the water brighter. 0 ignores the water.
effect full: Only when Flow, Sediment or Soil Flow has a wire. A lower value makes weak parts of that map brighter. It does not change ground where the map is black.
port height: The ground for the slope and the hollows. The node does not use its shape when Sediment or Soil Flow has a wire.
port flow: White where much water flows. The node adds soil there. It has no effect when Sediment or Soil Flow has a wire.
port sediment: White where the water carries much material. This map replaces the estimate. Steep ground can then also be white.
port soil_flow: White where loose ground moved. This map replaces the estimate. When Sediment also has a wire, the higher value counts.
port mask: White where much soil is, and black where there is none.
when: Use it for the color of soil and for the places of plants. Leave Sediment and Soil Flow open when you want to set the result with the slope and the hollows.
not: Do not use it to change the ground, because it only makes a mask. Do not use it to select one slope or one height band. Band Select is easier.
similar datamaps.slope: Shows only how steep the ground is.
similar datamaps.curvature: Shows only the hollows or the crests.
similar basic.band_select: Selects the ground between two slopes or two heights.
look: With a wire on Sediment, the mask is bright along the ways of the water. Without it, the hollows are bright and the steep sides are black.
try full: 0.2
<!-- /guide-page -->

## Direction Hue

<!-- example: datamaps.direction_hue -->
![Direction Hue example](examples/datamaps.direction_hue.png)

*Example (`assets/examples/datamaps.direction_hue.terrane`): The flow direction of Rill Lines as colour: the hue is the direction.*
<!-- /example -->

Shows a direction map as colour. The hue gives the direction, the strength gives the length.

- **Full Length**: a vector this long gets full colour.
- **Fade Short**: short vectors fade to grey.

Inputs: **Direction** (a vector map, for example flow direction) or **Height** (then the colour
shows which way the ground faces downhill). With no input the node shows grey and a warning.
The colours have the same lightness in every direction (Oklch), so no direction looks brighter.

<!-- guide-tips -->
Tips:

- Connect Flow direction of Hydraulic Erosion to Direction to see where water flows.
- Connect a height to see which way the ground faces.
- Use it to examine data, not as a final color.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node gives each direction its own color. It reads the direction from the wire on Direction. Without this wire, it uses the way down the slope of Height.
effect full: The length that gets the full color. A higher value makes the picture paler. A lower value gives stronger colors on gentle slopes. When Fade Short is off, it changes nothing.
effect fade: On makes short directions and gentle slopes pale. Off shows each direction in full color, so you also see gentle ground.
port vector: A map of directions, for example Flow direction of Hydraulic Erosion.
port height: The ground. The node uses it only when Direction has no wire. Then the color shows the way down the slope.
port color: The directions as colors. Use it to look at data.
when: Use it to see where the water of an erosion node flows. Use it to see which slopes face the same way.
not: Do not use it as the final color of a terrain. The colors have no meaning for rock or plants. Do not leave the two inputs open, because the picture is then gray.
similar datamaps.slope: Shows how steep the ground is, but not the direction.
similar datamaps.sun_exposure: Shows which slopes get much sun.
look: All slopes that go the same way have the same color.
try fade: false
<!-- /guide-page -->

## Coastal Fetch

<!-- example: datamaps.coastal_fetch -->
![Coastal Fetch example](examples/datamaps.coastal_fetch.png)

*Example (`assets/examples/datamaps.coastal_fetch.terrane`): How far open water reaches each shore: long fetch is bright.*
<!-- /example -->

Measures how far the wind can blow over open water to each point of a coast: the **fetch**,
which sets how big the waves get. High values mark open, wave-exposed coast and open water;
low values mark sheltered bays, lagoons and water behind islands. Use it for beach width,
cliff erosion, sand, foam and colour along the shore.

- **Directions**: how many rays each water point casts, evenly spread around the compass
  (8 to 32, default 16). More rays give smoother maps behind small islands and take longer.
- **Max Fetch**: the longest distance over open water that counts, in metres (default
  10 km). A ray that meets no land counts this much. The exposure is the fetch divided by it.
- **Wind Direction**: weights the rays around one wind direction (the effective fetch). Off,
  the node takes the plain mean of all directions.
- **Wind From**: the compass direction the wind comes from (0 north, 90 east, 180 south,
  270 west; default 270). Shores that face the wind across open water get the highest values;
  water in the lee of land is low.
- **Shore Band**: land within this distance of the water takes the value of the nearest
  water point, in metres (default 200 m), so beaches and cliffs can read the map. 0 leaves all
  land at 0. On fine grids the band is at most 64 pixels wide.

Inputs: **Height**, and an optional **Water** mask. Water is where the Water mask is at least
0.5; without it, water is the ground below the world's sea level (the node gives a notice when no
ground is). Outputs: **Fetch** (metres;
0 on land outside the shore band) and **Exposure** (Fetch / Max Fetch, 0 to 1). Bypassed, the
node passes the Water mask through as the exposure.

Method: the effective fetch of the US Army Corps of Engineers Shore Protection Manual (1984).
Each water point walks its rays outwards until they meet land or the maximum fetch. With a wind
direction, the result is the cosine-weighted mean of the rays within 45 degrees of the wind,
`sum(F cos a) / sum(cos a)`; without one, the mean of all rays. (The manual's worksheet weights
by `cos^2 a` over `cos a`, which gives less than the fetch on open water; this node keeps a true
weighted mean, so open water reaches the maximum.) The ray set is turned a little from pixel to
pixel in a 4 x 4 pattern and averaged over the water around each point, so 16 rays act like
256 and an island casts a soft fan of shelter, not sharp lines. A ray walks a pyramid of the
land map and skips whole blocks of open water at once; it never skips a land pixel. Near each
point the walk reads the full-resolution map (up to 256 pixels); farther out it reads the coarse
copy of the whole world (the context field), as Occlusion does. A ray that leaves the known
world counts as open water to the maximum fetch.

Limits: rays are straight; the node does not bend waves around headlands (no refraction or
diffraction) and does not look at water depth. A one-pixel rock still blocks its rays. Where a
ray meets land just beyond the full-resolution reach, the coarse coastline decides, which can
show as faint arcs about 256 pixels from a coast. The node runs on the CPU only.

<!-- guide-tips -->
Tips:

- Connect a height with a sea or a lake.
- Connect Exposure to Exposure of Coastline Shaper to make wide beaches on open coast.
- Connect the Water mask of Water Bodies to Water.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node looks from each water point in many directions. It measures how far the open water goes until it meets land. The land beside the water takes the value of the nearest water point.
effect directions: You see almost no change. With 8 or 32 directions the distances in the test changed by less than 1 %.
effect max_fetch: The longest distance that counts. A low value makes more of the coast and the water white. Use a low value for a small world, for example 1,000 m.
effect use_wind: Off uses all directions, so the water is bright all around an island. On uses one wind direction. The coast that faces the wind becomes white and the other side becomes dark.
effect wind_from: Only when Wind Direction is on. Moves the white side of the island to the side where the wind comes from. 0 is north, 90 is east.
effect shore_band: How far the values go onto the land. 0 leaves all land black. A high value gives wide strips on the land.
port height: The ground with the coast. Ground below the sea level of the world is water.
port water: Shows where water is. Without a wire, the node uses the sea level of the world. A lake above the sea level counts only with this wire.
port fetch: The distance over open water, in metres. Land outside the Shore Band is 0.
port exposure: The same as a mask: white at open coasts, dark in bays.
when: Use it before Coastline Shaper, to make wide beaches on the open coast. Use it to put foam, sand or another color on the coast that gets large waves.
not: Do not use it on ground without a sea or a lake: all of the map is then black. It does not change the ground.
similar water.coastline_shaper: Makes the beach. It can read the Exposure of this node.
similar path.distance_field: Measures the distance to a line that you draw. It does not look at water or wind.
look: The coast with open water in front of it is bright. The bays are darker.
try use_wind: true
try max_fetch: 1000
<!-- /guide-page -->

## Landform Classes

<!-- example: datamaps.landform_classes -->
![Landform Classes example](examples/datamaps.landform_classes.png)

*Example (`assets/examples/datamaps.landform_classes.terrane`): Classes from peak to pit; each class is one grey level.*
<!-- /example -->

Puts every pixel in one of ten landform classes, so a graph can treat ridges, valleys, slopes
and hollows differently (rock on ridges, soil in hollows, trees on footslopes).

| Class number | Class | What it is |
|---:|---|---|
| 1 | Flat | Level ground |
| 2 | Peak | Lower ground all around |
| 3 | Ridge | Lower ground on both sides, level along it |
| 4 | Shoulder | The convex top edge of a slope |
| 5 | Spur | A convex nose sticking out of a slope |
| 6 | Slope | Ground that rises on one side and falls on the other |
| 7 | Hollow | A concave bay cut into a slope |
| 8 | Footslope | The concave bottom edge of a slope |
| 9 | Valley | Higher ground on both sides, level along it |
| 10 | Pit | Higher ground all around |

- **Scale**: the ground is first smoothed over this distance (Gaussian sigma in metres,
  default 100 m), so bumps of a few pixels do not decide the class and the classes stay in
  place when the resolution changes. 0 uses every pixel.
- **Search Radius**: how far the ground is looked at from each pixel, in metres (default
  600 m). Landforms of about twice this size are found; smaller bumps are part of them.
- **Flatness**: ground that rises or falls by less than this angle counts as level, in degrees
  (default 1). Larger values give more Flat and Slope pixels.

Input: **Height**. Outputs: **Class** (the class number 1 to 10; resampled as nearest, so class
numbers are never blended) and **Mask set** (one 0/1 mask per class, keys `user.flat`,
`user.peak`, `user.ridge`, `user.shoulder`, `user.spur`, `user.slope`, `user.hollow`,
`user.footslope`, `user.valley`, `user.pit`).

Method: geomorphons (Jasiewicz and Stepinski 2013, Geomorphology 182). From each pixel the
ground is followed along the eight grid directions up to the search radius. In each direction
the highest and the lowest elevation angle are taken; their mean above the flatness angle makes
the direction "higher", below minus the flatness angle "lower", else "level". (The paper
compares the sum of the two angles with the threshold; the mean is used here so that Flatness
is a slope angle: a plane steeper than it is never Flat.) The numbers of higher and lower
directions pick the class from the paper's table. Halo: the search radius plus the reach of the
smoothing.

Limits: at most 128 steps are taken along a direction (1 pixel, then evenly spread to the
radius), so with a large radius on a fine grid a narrow peak between two steps can be missed.
The class is decided per pixel: class edges move by up to a pixel between resolutions (13 % of
the pixels of the fixture change class from 256 to 512 px with the defaults; 40 % without
smoothing). CPU only.

<!-- guide-tips -->
Tips:

- Use the Mask set output to limit nodes to one class, for example ridges.
- Search Radius sets the size of the landforms that the node finds.
- Connect Class to Value of Palette Map to see all classes in one map.
<!-- /guide-tips -->

<!-- guide-page -->
how: Each point looks in eight directions. It sees if the ground there is higher, lower or level. This pattern gives one of ten types: Flat, Peak, Ridge, Shoulder, Spur, Slope, Hollow, Footslope, Valley or Pit.
effect scale: A higher value first makes the ground smoother. Small ridges, valleys and pits disappear, and more ground becomes Slope. With 0 you get many small areas.
effect radius: How far each point looks. A higher value finds more ground as ridge and valley, and less as Slope. A low value finds only small and near shapes.
effect flatness: A higher value counts gentle ground as level. Then more ground becomes Flat, Shoulder and Footslope. With 15 most ground in the example was Flat.
port height: The ground to look at.
port class: The number of the type, from 1 for Flat to 10 for Pit. Connect it to Palette Map to see all types.
port masks: One mask for each type, for example user.ridge and user.valley. Connect it to Mask Set Split and write the name in Key.
when: Use it to treat ridges, slopes and valleys in different ways. For example, put rock on ridges and soil in hollows.
not: Do not use it when you need only one type. Feature Select or Curvature is easier. Do not use the class number as a height or as a mask.
similar datamaps.terrain_metrics: Gives a number for high and low ground, not a type.
similar datamaps.feature_select: Finds one kind of shape as a mask.
similar datamaps.map_clusters: Makes groups from two or three maps, without names.
look: Each color is one type. The ridges and the valleys are thin lines.
try flatness: 5
try radius: 300
<!-- /guide-page -->

## Terrain Metrics

<!-- example: datamaps.terrain_metrics -->
![Terrain Metrics example](examples/datamaps.terrain_metrics.png)

*Example (`assets/examples/datamaps.terrain_metrics.terrane`): Position index: above the surroundings bright, below dark.*
<!-- /example -->

Three classic measures of the ground around each pixel, all at the scale of the Radius.

- **Mode**:
  - **Position index** (topographic position index, Weiss 2001): the height of the pixel minus
    the mean height of the disc of the radius around it, in metres. Positive on hills and
    ridges, negative in valleys, 0 on any plane, slope or not.
  - **Ruggedness index** (terrain ruggedness index, Riley, DeGloria and Elliot 1999): how much
    the height changes from the pixel to its eight neighbours, `sqrt(sum (z_k - z_0)^2)`, in
    metres. 0 on level ground; on a plane of gradient g it is `sqrt 6 |g| r`.
  - **Rugosity** (surface ratio, Jenness 2004): the true area of the ground over its flat area,
    from the eight triangles between the pixel and its neighbours. 1 on level ground,
    `1 / cos(slope)` on a plane, higher on rough ground.
- **Radius**: the size of the neighbourhood in metres (default 300 m): the disc of the
  position index, the distance to the eight neighbours of the other two (the diagonal
  neighbours are at the radius along both axes, as in the 3 x 3 window of the papers).

Input: **Height**. Output: **Metric** (metres, or a ratio for rugosity).

Method notes: the papers use the 3 x 3 window; here the neighbours lie at the radius and are
read bilinearly between pixels, so a value keeps its meaning at every resolution. Single pixels
at a distance alias fine detail into a checker pattern, so for the ruggedness index and
rugosity the ground is first smoothed by a Gaussian of half the radius (a plane stays a plane).
The disc mean of the position index sums prefix sums of each row (two reads per disc row).
Halo: the radius (plus the reach of the smoothing). CPU only.

<!-- guide-tips -->
Tips:

- Set Mode to the measure that you want.
- Radius sets the size of the area around each point.
- Connect Metric to Value of Palette Map to see it.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node compares each point with the ground around it. Mode selects what it measures. The result is a number for each point, not a new height.
effect mode: Position index shows tops as positive and valleys as negative. Ruggedness index shows how much the height changes near the point. Rugosity shows how much larger the real surface is than flat ground.
effect radius: The size of the area around each point. With Position index, a high value finds large mountains and valleys, and a low value finds small bumps. With Ruggedness index, a higher value gives higher numbers. With Rugosity, it gives numbers nearer to 1.
port height: The ground to measure.
port metric: The number for each point. The first two modes give metres. Rugosity gives 1 on flat ground and more on steep or rough ground. Connect it to Palette Map to see it.
when: Use it to find ridges and valleys of one size. Use it to find rough ground, for example for rock color.
not: Do not use it as a height. Do not use it when you need only the slope. Slope is easier.
similar datamaps.slope: Shows how steep the ground is.
similar datamaps.curvature: Shows hollows and ridges as masks.
similar datamaps.landform_classes: Gives each point a type, such as ridge or valley.
look: Tops and ridges are bright. Valleys are dark.
try radius: 2000
try mode: ruggedness_index
<!-- /guide-page -->

## Drainage Metrics

<!-- example: datamaps.drainage_metrics -->
![Drainage Metrics example](examples/datamaps.drainage_metrics.png)

*Example (`assets/examples/datamaps.drainage_metrics.terrane`): Wetness index: wet valley floors bright, dry ridges dark.*
<!-- /example -->

Where water collects and how wide the valleys are. Global: the water that reaches a pixel
depends on its whole catchment, so the flow is found once on the whole world at the simulation
resolution S (the project's context resolution, at most 2048 px across the world).

- **Depth**: the valley width is measured this many metres above the valley floor (default
  30 m).
- **Max Width**: the widest valley that is measured, in metres (default 3000 m). Where no higher
  ground is found within half of it (the highest tops, wide plains), the width is this value.
- **Simulation resolution**: grid size across the world for the flow and the widths (0 = the
  build setting).
- **Flow spread**: how water divides among the lower neighbours (it changes only the Wetness
  index).
  - *Adaptive* (default, HR8): the exponent of the multiple-flow split follows the steepest
    downhill slope of each cell, `p = 1.1 + 8.9 min(tan slope, 1)` (Qin et al. 2007). On steep
    ground the flow keeps to the steepest way down, so wet lines in gullies are sharp; on flat
    ground it spreads widely.
  - *Fixed*: exponent 1.1 everywhere (Freeman 1991; the result of this node before HR8).
- **Flow accumulation** (M3, HL6): how the upslope area adds up the water (it changes only the
  Wetness index).
  - *Routed* (default): exact accumulation in topological order; the result before M3.
  - *Stochastic*: the mean of random walks along the same multiple-flow split
    (`ops::flow::stochastic`, after McDonald and Cordonnier 2026, ACM TOG 45(4)); on average
    the same area, with grainy, braided wet lines that change with the seed. Slower (about 3 s
    at S = 1024).

Input: **Height**. Outputs:

- **Wetness index** (topographic wetness index, Beven and Kirkby 1979): `ln(a / tan b)`, with
  `a` the area that drains through the pixel per metre of contour (m) and `b` the local slope.
  High in valley floors, hollows and basins where much water arrives on gentle ground; low on
  ridges and steep slopes. Typical values 2 to 20.
- **Valley width**: twice the distance from the pixel to the nearest ground that is higher by
  the Depth, searched in 16 directions, in metres. On a valley floor it is the width of the
  valley at that depth; on a hillside it is small, since the slope above is close; on the
  highest tops and on wide plains it is the Max Width.

Method: at S the depressions of the height are filled (priority flood, water leaves at the
world edges), the flow is routed with multiple flow directions (Freeman 1991; Flow spread
Adaptive takes the exponent of each cell from its steepest downslope gradient, Qin, Zhu, Pei,
Li, Zhou and Yang 2007, "An adaptive approach to selecting a flow-partition exponent for a
multiple-flow-direction algorithm", IJGIS 21(4); Fixed uses 1.1) and accumulated. A filled depression takes the largest area of its cells everywhere: the routing
across a filled flat is an artefact of the fill, and all the water of the basin reaches it. In
each tile the node samples `ln a` and the width from S (bilinear) and takes the slope from the
full-resolution height (Horn gradient), so slopes keep their detail; `tan b` is at least 0.001,
so flat ground and filled basins stay finite and wet.

Limits: valleys and ridges narrower than one S pixel are not seen by the flow or the width. In
terrain with large closed basins (ridged noise, for example) the filled basins are wide areas
of high wetness. The width is a step of the search (S pixels, or longer steps beyond 256 steps).
CPU only.

<!-- guide-tips -->
Tips:

- Use Wetness index to put plants or soil where water collects.
- Use Valley width to find wide valley floors.
- Connect an output to Value of Palette Map to see it.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node lets rain run down the ground and counts the water at each point. Much water on gentle ground gives a high wetness. For the valley width it looks around for ground that is higher by the Depth.
effect depth: Changes only Valley width. A low value finds the small, narrow valleys. A high value measures between the large mountains, so the numbers are much higher.
effect max_width: Changes only Valley width. The highest number that the node gives. Plains and the highest tops get this number. The narrow valleys stay almost the same.
effect sim_res: A higher value finds thinner wet lines and narrower valleys, and takes more time. A low value gives wide, coarse shapes. 0 uses the setting of the build.
effect flow_spread: Changes only Wetness index, and only a little. Adaptive gives thinner wet lines on steep ground. Fixed spreads them more.
effect flow_accumulation: Changes only Wetness index, and only a little. Stochastic gives wet lines with small grains.
port height: The ground that the node measures.
port wetness: A number for each place. It was about 3 to 19 in the test. High numbers are wet valley floors, low numbers are dry tops and steep slopes.
port valley_width: The width of the valley at each place, in metres.
when: Use Wetness index to put plants or soil on wet ground. Use Valley width to find wide valley floors for a river, a road or fields.
not: Do not use it to make lakes or streams: Water Bodies does that. It does not change the ground.
similar water.water_bodies: Its Flow mask shows the streams.
similar datamaps.terrain_metrics: Measures other values of the ground shape.
similar datamaps.soil_cover: Selects the ground with soil.
look: The valley floors are bright and the tops are dark. The lines of water join as the branches of a tree.
try sim_res: 64
<!-- /guide-page -->

## Map Clusters

<!-- example: datamaps.map_clusters -->
![Map Clusters example](examples/datamaps.map_clusters.png)

*Example (`assets/examples/datamaps.map_clusters.terrane`): Four clusters of height and slope.*
<!-- /example -->

Groups the pixels into classes by the values of two or three maps (k-means), so pixels that are
alike in all of them fall in one class: for example height and slope into "low and gentle",
"high and steep" and the steps between, for colouring or masks.

- **Classes**: how many classes, 2 to 8 (default 4).
- **Seed**: another start of the grouping; the classes can then differ a little.
- **Simulation resolution**: grid size across the world on which the class centres are found
  (0 = the build setting, at most 2048 px across the world).

Inputs: **Map A**, **Map B** and optional **Map C** (any scalar maps: heights, masks, slope in
degrees...). Outputs: **Class** (1 to k; class 1 has the lowest Map A, then by Map B and Map C;
resampled as nearest) and **Mask set** (one 0/1 mask per class, keys `user.cluster_1` to
`user.cluster_<k>`). Bypassed, the node passes Map A through.

Method: at S each map is scaled to 0..1 by its lowest and highest value (so maps of different
units weigh alike), then k-means++ seeding (Arthur and Vassilvitskii 2007) with numbers hashed
from the seed picks the start centres, and up to 30 Lloyd rounds (Lloyd 1982) move them to the
means of their pixels (ties go to the lower class; the sums are in a fixed order, so every
thread count gives the same centres). In each tile every full-resolution pixel joins the
nearest centre, so the class edges are as sharp as the maps.

Limits: the edges follow the inputs, so a noisy input (a raw slope map) gives speckled classes
that change with the resolution; smooth such inputs first (Slope's Scale). k-means finds a good
grouping, not always the best one; a change of S, the seed or the inputs can move the centres.
CPU only.

<!-- guide-tips -->
Tips:

- Connect two maps, for example a height to Map A and a slope to Map B.
- Classes sets how many classes the node makes.
- Use the Mask set output to color or limit each class.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node reads two or three maps at each point. Points with almost the same values go into one group. The node finds the groups itself. Group 1 has the lowest values of Map A.
effect clusters: How many groups the node makes. A low value gives a few large areas. A high value divides the terrain into more parts.
effect seed: Starts the search in another way. With few groups you see almost no change. With 8 groups many borders and group numbers can change.
effect sim_res: How many points the node uses to find the groups. A low value is faster, but the borders move. The final edges are always sharp. 0 uses the setting of the build.
port a: The first map, for example a height. It also sets the order of the group numbers.
port b: The second map, for example the slope.
port c: A third map, for example the hours of sun. You do not need it.
port class: The number of the group, from 1 up. Connect it to Palette Map to see the groups.
port masks: One mask for each group, with the names user.cluster_1, user.cluster_2 and so on. Mask Set Split can take one out.
when: Use it to divide the terrain into areas that belong together. For example, find low and wet, or high and sunny ground.
not: Do not use it when you know the limits. Band Select is easier. Do not use a rough map, because the groups then get many small spots. Make the map smooth first.
similar datamaps.landform_classes: Has ten fixed types with names.
similar color.lookup_map: Colors the terrain from two maps without groups.
similar basic.band_select: Selects one area with limits that you set.
look: Each color is one group. Ground of the same kind has the same color at many places.
try clusters: 8
<!-- /guide-page -->

## Feature Select

<!-- example: datamaps.feature_select -->
![Feature Select example](examples/datamaps.feature_select.png)

*Example (`assets/examples/datamaps.feature_select.terrane`): Selects the valleys.*
<!-- /example -->

Selects one kind of terrain feature as a mask (0..1). Every mode but Seam first smooths the
height by Gaussians of the Radius (and larger), so it sees features of about that size and
larger. "Normalised curvature" below is the general curvature (the Laplacian, positive where
the ground is concave) times the Gaussian sigma it was measured at: a bend without units
(height change over the size of the feature, per size), the same for a small and a large
feature of the same shape, so one Threshold works at every Radius.

- **Mode**:
  - **Valley**: concave and gentle ground (valley floors). The normalised curvature is
    averaged over the scales Radius x 1, 2, 4, 8 (Scales of them; the multi-scale curvature of
    Koenderink and van Doorn 1992, shared with Curvature's Scales). Mask
    `smoothstep(0, Threshold, bend) x gentle`.
  - **Blob**: round bumps of about the Radius (or pits, with Dark Blobs): the scale-normalised
    Laplacian of Gaussian (Lindeberg 1998, "Feature detection with automatic scale
    selection"), `Radius^2 x Laplacian`, divided by the Radius. It is strongest at the centre
    of a bump whose size (standard deviation) is the Radius. Mask
    `smoothstep(0, Threshold, -Radius x Laplacian)`.
  - **Facing slope**: slopes whose downhill direction points toward the Reference Point (the
    inner walls of a crater around it) or, with Facing Away, away from it (the flanks of an
    island). Mask `max(0, cos a) x smoothstep(0, Min Slope, slope)`, `a` the angle between the
    downhill direction and the direction to the point.
  - **Seam**: where Height and Height B are within the Tolerance of each other, for example
    the two inputs of a blend: `1 - smoothstep(0, Tolerance, |a - b|)`. Pointwise. Without
    Height B the mask is 0 and the node shows a notice.
  - **Soil and rock**: 1 (soil) on concave, straight and gentle ground, 0 (rock) on convex or
    steep ground: `smoothstep(-Threshold, 0, bend) x gentle`, bend as for Valley.
- **Radius** (not Seam): size of the features in metres, the Gaussian sigma of the first scale.
  Default 150 m.
- **Scales** (Valley, Soil and rock): 1 to 4 sizes, default 3.
- **Threshold** (Valley, Blob, Soil and rock): the normalised bend of a full mask, default 0.05
  (5 m over 100 m). Raise it for strong relief (Blob on mountains: 0.2-0.3).
- **Max Slope** (Valley, Soil and rock): `gentle` is 1 below half of it and 0 at it, default 25
  degrees.
- **Dark Blobs** (Blob): pits instead of bumps.
- **Reference Point** (Facing slope): as a fraction of the world, default the centre (0.5, 0.5).
- **Facing Away** (Facing slope); **Min Slope** (Facing slope): flatter ground fades out,
  default 5 degrees.
- **Tolerance** (Seam): metres, default 20.

Inputs: **Height**, **Height B** (optional, Seam only). Output: **Mask**. The slope of the gentle
factor and of Facing slope is measured on the ground smoothed by the Radius.

Halo: 3 x the largest Gaussian sigma plus one pixel (Radius x 2^(Scales - 1) for Valley and Soil
and rock, the Radius for Blob and Facing slope); for Valley, Blob and Soil and rock the pixel
becomes the curvature stencil of that sigma (sigma / 8 above 16 pixels; see Curvature, "Stencil":
`impl_version` 2 removes the salt-and-pepper noise of these masks at fine pixels); none for Seam. Cost: one Gaussian blur and one
3 x 3 pass per scale, plus one blur for the slope (110 ns/px for Valley at the defaults on 16 m
pixels, 19 for Blob, 30 for Facing slope, Seam is pointwise; `NodeCost` 120).

Limits: a mask of features narrower than a few pixels changes with the resolution, as any thin
mask does: keep the Radius at 2 pixels or more, and the Seam band (Tolerance over the slope of
`a - b`) a few pixels wide. With these, the 256 px mask matches the 512 px one within an RMS of
0.02 for every mode (`tests/metrics.rs`, `feature_masks_agree_across_resolutions`; measured
0.004-0.018). Strong relief saturates Blob and Valley at the default Threshold. Large radii with
4 scales need a large halo (8 x 3 x Radius): the evaluator then computes the node on a coarser
level. CPU only.

<!-- guide-tips -->
Tips:

- Set Mode to the feature that you want, for example Valley or Blob.
- Connect the mask to an Area input to limit a node to that feature.
- Facing slope uses the Reference Point.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node makes the ground smooth, so that small bumps do not count. Then it looks for one kind of shape. White shows where the ground has this shape.
effect mode: Valley selects low, gentle valley floors. Blob selects round bumps or pits. Facing slope selects the slopes that face a point. Seam selects where two heights are almost equal. Soil and rock makes soil white and rock black.
effect radius: Only when Mode is not Seam. A higher value selects fewer and larger areas. A low value shows many small spots.
effect scales: Only when Mode is Valley or Soil and rock. A higher value also finds wide valleys. Small spots join to larger areas.
effect threshold: Only when Mode is Valley, Blob or Soil and rock. For Valley and Blob, a higher value needs a stronger bend, so the mask becomes darker. For Soil and rock, a higher value adds more soil on ground that bends a little.
effect max_slope: Only when Mode is Valley or Soil and rock. A higher value also selects steeper ground. A low value keeps only the flattest ground.
effect dark: Only when Mode is Blob. Off selects bumps. On selects pits and hollows.
effect point: Only when Mode is Facing slope. Moves the point that the slopes face. Other slopes then become white.
effect away: Only when Mode is Facing slope. Off selects slopes that face the point. On selects slopes that face away from the point.
effect min_slope: Only when Mode is Facing slope. A higher value makes the gentle slopes darker. Only steep slopes stay bright.
effect tolerance: Only when Mode is Seam. A higher value makes the white line along the seam wider.
port height: The ground in which the node looks for shapes.
port b: The second height for Seam. The other modes do not use it. Seam without this wire gives a black mask and a notice.
port mask: White where the ground has the selected shape. In Soil and rock, white is soil.
when: Use Valley for grass and trees on valley floors. Use Soil and rock to give two materials their places. Use Seam to hide the join of two heights.
not: Do not use it to select ground by height. Band Select does that. Do not use it to find rivers. Water Flow does that.
similar datamaps.curvature: Shows each bend, also on steep ground.
similar datamaps.landform_classes: Gives each point one of ten names, such as Ridge or Valley.
similar basic.band_select: Selects by height or slope only.
look: The valley floors and other low, gentle ground are white.
try mode: soil_and_rock
try radius: 1000
try max_slope: 10
<!-- /guide-page -->

## Default display gradients

`terrane_pack_datamaps::display::display_for(output_id)` gives the default display of standard
outputs: a gradient for `sediment`, `soil_flow`, `wear`, `deposit`, `debris`, `snow_depth`,
`flow`, `slope`, `curvature`, `occlusion`, `shadow`, `exposure` and `soil`, and the Direction Hue
colours for `flow_dir`. Other outputs have no default.

## Far field and accuracy

Occlusion, Sun Shadow, Sun Exposure and Coastal Fetch look far. They read the full height inside a halo
(up to 256 px, at most 8 km) and the coarse context field beyond. Tiles and the whole world
match exactly at a given context size. The table compares the 1024 px world built with a
coarse context against the full-resolution result (`tests/far_field.rs`):

| Node | Context 256 px: rms / max | Context 64 px: rms / max |
|---|---|---|
| Occlusion | 0.0001 / 0.0006 | 0.0003 / 0.0020 |
| Sun Shadow (Lit, sun 8 deg) | 0.017 / 0.90 | 0.043 / 1.0 |
| Sun Exposure | 0.003 / 0.14 | 0.008 / 0.15 |
| Coastal Fetch, Exposure (Max Fetch 12 km) | 0.0016 / 0.014 | 0.0043 / 0.035 |
| Coastal Fetch, Exposure, wind from the west | 0.0026 / 0.037 | 0.0072 / 0.068 |

Sun Shadow can differ by a whole step at single pixels on shadow edges from far hills: the
coarse heights move the edge by a few pixels. Low suns show this most.
