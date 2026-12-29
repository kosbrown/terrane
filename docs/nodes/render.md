# Pack render (N20)

The render nodes light the terrain and turn it into pictures. **Light Bake** bakes the light
of the sun and the sky into colour maps on the terrain grid (a lit texture). **Relief Shade**
is a fast map hillshade for any colour map. **Camera View** is a camera: it passes its inputs
through unchanged and, with its action **Render**, writes a picture of the terrain and its
passes as 16-bit PNG and 32-bit float EXR files. Light Bake and Camera View use the CPU
kernels of terrane-light (packages L1 and L2; plan 2.6 and 3.20). The command line runs a
camera with `terrane render`; `terrane palette extract` makes palette files from pictures.

Neither node path traces: direct sun with soft shadows from a sun sweep, sky light from a
single-scattering sky table and the horizon scan's sky visibility, and one or two bounces of
light between slopes gathered by a second horizon march.

## Light Bake (`render.light_bake`)

<!-- example: render.light_bake -->
![Light Bake example](examples/render.light_bake.png)

*Example (`assets/examples/render.light_bake.terrane`): Sun, sky and one bounce baked onto the natural colours.*
<!-- /example -->

Bakes sun, sky and reflected light into colour maps. Locality: Halo (up to 256 px plus the
bounce radius, derived from metres) and the whole-world context field `height` (far field, as
Occlusion and Sun Shadow): a tile matches the whole image at the same context resolution within
4/255 (rule 3b).

| Port | Kind | Meaning |
|---|---|---|
| in `height` | Height | the terrain |
| in `color` (optional) | Color | surface colour (linear albedo); default a mid grey of 0.3 |
| out `combined` | Color | direct + sky + bounce (the primary output; bypass passes `color` through) |
| out `direct` | Color | sunlight reflected by the surface |
| out `sky` | Color | skylight reflected by the surface |
| out `bounce` | Color | light reflected once (or twice) between slopes |
| out `shadow` | Mask | lit fraction of the sun: 1 full sun, 0 shadow |
| out `ao` (Occlusion) | Mask | sky visibility |
| out `normal` | Color | surface normal as a normal-map colour `0.5 + 0.5 n` (x east, y north, z up) |

Values are linear radiance: `albedo / pi x irradiance`. With Brightness 1 the sun outside the
atmosphere has the irradiance pi, so a white surface facing a high sun reflects about 1 (less
the air's absorption); the values can be used like colours.

| Setting | Id | Meaning |
|---|---|---|
| Sun From | `sun_from` | Direction (azimuth, elevation) or Time of Day (latitude, day, solar time) |
| Azimuth, Elevation | `azimuth`, `elevation` | compass direction of the sun; height above the horizon (-10 ... 90 degrees) |
| Latitude, Day of Year, Time | `latitude`, `day`, `hour` | the sun from place and time |
| Softness | `softness` | angular radius of the sun disc (soft shadow edges) |
| Radius | `radius` | how far each point looks for terrain that hides the sky, metres |
| Bounces | `bounces` | Off, One (default), Two |
| Bounce Radius | `bounce_radius` | how far reflected light travels, metres (at most 64 px) |
| Brightness | `brightness` | multiplies all light |

Quality: Draft and Preview compute the sky visibility and the bounce at half resolution with
depth-aware upsampling; Final at full resolution. The parameter and output ids are stable (GP8
may attach a GPU kernel later); `impl_version` rises on any change of the result.

<!-- guide-tips -->
Tips:

- Connect the final height, and a color map to Color.
- Use Combined as a lit texture.
- Use Shadow and Occlusion as masks.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node puts the light of the sun and the sky on the colors. Mountains throw shadows on other ground. Slopes also send some light to each other. Combined is the sum of all this light.
effect sun_from: Direction uses Azimuth and Elevation. Time of Day finds the sun from Latitude, Day of Year and Time.
effect azimuth: Only when Sun From is Direction. Changes the side that the sun comes from. 90 is east, 180 is south and 300 is north-west.
effect elevation: Only when Sun From is Direction. A low sun gives long shadows, warm light and a dark picture. A high sun gives a bright picture with almost no shadows. Below 0 the picture is black.
effect latitude: Only when Sun From is Time of Day. Moves the place on the earth. In June, a place in the south has a low sun and long shadows.
effect day: Only when Sun From is Time of Day. In the north, a winter day such as 355 gives a low sun, long shadows and a dark picture.
effect hour: Only when Sun From is Time of Day. The light is brightest at 12. In the morning it comes from the east and in the evening from the west. At night the picture is black.
effect softness: A higher value makes the edges of the shadows softer. You see it best with a low sun and steep ground. With a high sun there is almost no change.
effect radius: A higher value makes wide valleys a little darker. You see it best in the Occlusion output. In Combined the change is very small.
effect bounces: Off removes the light that slopes send to each other, so shadows become a little darker. Two is almost the same as One and takes more time.
effect bounce_radius: Only when Bounces is not Off. A low value makes the light between slopes weaker. The change is very small.
effect brightness: Makes all light stronger or weaker. 2 gives twice as much light. The Shadow, Occlusion and Normal outputs do not change.
port height: The ground that makes the shadows. Use the final height.
port color: The colors that get the light. Without a wire the ground is gray.
port combined: The colors with all light and shadows. This is the usual output.
port direct: Only the light of the sun. The shadows are black.
port sky: Only the blue light of the sky. It is dark.
port bounce: Only the light that slopes send to each other. It is very dark.
port shadow: White in the sun and black in the shadow.
port ao: White on open ground and dark in deep valleys. Connect it to Occlusion of Relief Shade.
port normal: The direction of the ground as a color. Flat ground is light blue.
when: Use it to make a picture from above with sun and shadows. Use Shadow and Occlusion as masks for color.
not: Do not use Combined in a program that adds its own light, because you then see the shadows twice. Do not use it only for a map. Relief Shade is faster.
similar render.relief_shade: Interchangeable for a map. It is much faster, but it has no real shadows.
similar render.camera_view: Uses the same light, but makes a picture from a camera.
similar datamaps.sun_shadow: Gives only the shadow as a mask.
look: The sides toward the sun are bright. Dark shadows lie behind the steep mountains.
try elevation: 15
try azimuth: 120
try brightness: 2
<!-- /guide-page -->

## Relief Shade (`render.relief_shade`)

<!-- example: render.relief_shade -->
![Relief Shade example](examples/render.relief_shade.png)

*Example (`assets/examples/render.relief_shade.terrane`): A map relief shade from the north-west over the natural colours.*
<!-- /example -->

Shades a colour map by the relief, as on a printed map: slopes turned away from the light get
darker, slopes turned to it get lighter. It is a map hillshade, not a light simulation: no cast
shadows and no sky light (use Light Bake for those), but it costs about as much as a colour
node, so it fits every preview and every export. Without a colour it gives a grey hillshade.
Locality: Halo of 1 px (the 3 x 3 gradient window); maskable (connect a land mask to keep the
sea flat).

| Port | Kind | Meaning |
|---|---|---|
| in `height` | Height | the terrain |
| in `color` (optional) | Color | the colour to shade; default a mid grey of 0.5 |
| in `occlusion` (optional) | Mask | sky visibility (for example Occlusion); darkens hollows and valley floors |
| out `color` | Color | the shaded colour (the primary output; bypass passes `color` through) |
| out `shade` | Mask | the shade: 0 black, 1 flat ground (lit faces above 1 are clamped to 1) |

| Setting | Id | Default | Meaning |
|---|---|---|---|
| Light From | `light_azimuth` | 315 | compass direction the light comes from (0 north, 90 east) |
| Elevation | `light_elevation` | 45 | height of the light above the horizon, 5 ... 90 degrees |
| Lights | `lights` | One | One, or Three: two softer lights 60 degrees to each side |
| Exaggeration | `exaggeration` | 1 | multiplies the slopes for the shade only |
| Strength | `strength` | 0.7 | 0 keeps the colour, 1 applies the full shade |
| Ambient | `ambient` | 0.2 | the light that faces turned away from the light still get |
| Highlight | `highlight` | 0.3 | how much faces turned to the light get lighter than flat ground |
| Occlusion | `occlusion_strength` | 0.5 | how much the Occlusion input darkens |
| Shadow Color | `shadow_color` | black | the colour of the shadows (a warm brown gives a printed look) |

How it is computed: the Horn gradient of the height (metres per metre, times Exaggeration)
gives the unit normal `n`; the light vector is `l = (sin A cos E, cos A cos E, sin E)` for
azimuth `A` and elevation `E`. One light gives `k = max(0, n . l) / l_z`, which is exactly 1 on
flat ground; Three lights give the mean of `k` at `A - 60`, `A`, `A + 60` with weights 1/4, 1/2,
1/4. The shade is `s = ambient + (1 - ambient) min(k, 1) + highlight max(k - 1, 0)`, times
`lerp(1, occlusion, Occlusion)` when the Occlusion input is connected. The light a pixel
misses takes the Shadow Color: per channel `m = s + (1 - min(s, 1)) shadow` and
`out = color (1 + Strength (m - 1))`; with a black Shadow Color this is the plain product
`color lerp(1, s, Strength)`. Flat ground keeps its colour bit for bit; alpha is kept. The
gradient is in metres, so a smooth terrain gets the same shade at every resolution; tiles and
thread counts give the same bits.

<!-- guide-tips -->
Tips:

- Connect the final height, and a color map to Color.
- Connect Occlusion to darken the valleys.
- Connect a land mask to keep the sea flat.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node looks at the direction of each slope. Slopes toward the light become lighter and slopes away from it become darker. Flat ground keeps its color. No mountain throws a shadow on other ground.
effect light_azimuth: Changes the side that the light comes from. 315 is north-west, as on most maps. With light from the south-east, valleys can look like ridges.
effect light_elevation: A low light gives strong contrast with large dark areas. With 90 the light comes from above, and all slopes become a little darker.
effect lights: Three adds two weaker lights from the sides. The dark sides become lighter, and you see more shape in them. The change is small.
effect exaggeration: A higher value makes the shading stronger, as if the slopes were steeper. The height does not change. With 0 you see no shading.
effect strength: A lower value keeps more of the input color. With 0 the color does not change. The Shade mask does not change.
effect ambient: A higher value makes the dark sides lighter. With 0 the darkest sides become black.
effect highlight: A higher value makes the slopes toward the light lighter. With 0 they keep the color of flat ground. The Shade mask does not change.
effect occlusion_strength: It works only when Occlusion has a wire. A higher value makes the hollows and valleys darker.
effect shadow_color: Gives the shadows a color. Brown makes them warmer and a little lighter. White removes almost all of the shadow.
port height: The ground that gives the shading. Use the final height.
port color: The color map to shade. Without a wire you see gray ground.
port occlusion: Dark in the hollows and white on open ground. Connect the output of the Occlusion node.
port fx.mask: Shades only the white areas of the mask. Use a land mask to keep the sea flat.
port color: The color map with the shading.
port shade: The shading as a mask. White is flat ground or ground toward the light. Dark is ground away from the light.
when: Use it at the end of a map or a color picture, to show the shape of the ground. It is fast.
not: Do not use it when you want real shadows. Light Bake does that. Do not use it before a program that adds its own light.
similar render.light_bake: Interchangeable for a picture from above. It adds real shadows and sky light, and is slower.
similar carto.map_sheet: Has its own shading. You do not need the two together.
look: The slopes on the south-east side are darker than those on the north-west side.
try exaggeration: 4
try light_azimuth: 135
try light_elevation: 20
<!-- /guide-page -->

## Camera View (`render.camera_view`)

<!-- example: render.camera_view -->
![Camera View example](examples/render.camera_view.png)

*Example (`assets/examples/render.camera_view.terrane`): A camera over the island; the picture shows the colour it passes on (Render makes the camera picture).*
<!-- /example -->

A camera. Its evaluation passes `height` and `color` through (Pointwise; without a colour input
the colour output is the default grey). The action **Render** bakes the light of the whole
terrain, ray-marches the picture and writes it. The action reads its inputs at 2048 px across
the world (8 m pixels on a 16 km world), and at 1024 px when no side of the picture is longer
than 1280 px: this takes about a quarter of the memory. `terrane render --res` chooses another
resolution.

| Port | Kind | Meaning |
|---|---|---|
| in `height` | Height | the terrain (passed through) |
| in `color` (optional) | Color | surface colour (passed through; the albedo of the render) |
| in `water` (Water depth, optional) | Height | water depth in metres (for example Water Bodies' `water_depth`) |
| in `points` (optional) | Points | points to mark in the `points` pass (plants, fragments) |
| out `height`, `color` | Height, Color | the inputs, unchanged |

| Group | Setting | Id | Meaning |
|---|---|---|---|
| Camera | Camera From | `camera_from` | Orbit (the settings below) or 3D View (the app's 3D view camera; the command line uses the orbit) |
| | Projection | `projection` | Perspective or Orthographic |
| | View From | `view_azimuth` | compass direction from the target to the camera |
| | View Elevation | `view_elevation` | camera height above the target in degrees (90 looks down) |
| | Distance | `distance` | camera distance in terrain widths; Orthographic: picture width in terrain widths |
| | Target East, Target North | `target_x`, `target_y` | where the camera looks, 0 ... 1 across the terrain (on the ground) |
| | Field of View | `fov` | vertical angle of a perspective camera |
| Sun, Light | as Light Bake | | sun, sky radius, bounces, bounce radius |
| Air | Haze | `haze` | aerial perspective: 1 real air, larger values for small terrains, 0 off |
| | Fog | `fog` | ground fog density per kilometre of view, 0 off |
| | Fog Height, Fog Thickness | `fog_height`, `fog_thickness` | height of that density above the lowest point; height over which it thins out by e |
| | Light Shafts | `light_shafts` | marches the fog in 32 steps with terrain shadows (rays of light) |
| Image | Width, Height | `width`, `height` | 16 ... 8192 pixels |
| | Samples | `samples` | 1, 4 (default, rotated grid) or 16 (4 x 4 N-rooks) rays per pixel |
| | Exposure | `exposure` | brightness of the PNG pictures in stops |
| | Passes | `passes` | Beauty Only, or All Passes |
| | Format | `format` | PNG and EXR (default), PNG 16-bit, EXR |

Action **Use viewport sun** copies the 3D view's sun into the sun settings.

### Files of a render

`render_<pass>.png` and `render_<pass>.exr` in the chosen folder. Passes: `beauty`, and with All
Passes `albedo`, `direct`, `sky`, `bounce`, `shadow`, `ao`, `fog`, `depth`, `normal`, `water`
and, with points connected, `points`. The EXR keeps the values (linear light `R G B`, masks
`Y`, depth `Z` in metres, infinite for the sky, normal `R G B` = x y z). The PNG is for viewing:

| Pass | PNG 16-bit |
|---|---|
| beauty | exposure, filmic curve (Narkowicz's ACES fit), sRGB |
| direct, sky, bounce, fog | exposure, clipped at 1, sRGB |
| albedo | sRGB |
| normal | `0.5 + 0.5 n` |
| shadow, ao, water, points | 0 ... 1 grey |
| depth | distance / largest terrain distance; sky white |

For a terrain hit without water, `beauty = (direct + sky + bounce) x transmittance + fog`.

<!-- guide-tips -->
Tips:

- Connect the final height and the final color.
- Connect Water depth of Water Bodies to Water depth to show the water.
- Use the Render command to write the pictures.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node is a camera. In the graph it passes the height and the color on and changes nothing. You see the settings only in the picture that the button Render writes.
effect camera_from: Orbit uses the settings below. 3D View uses the camera of the 3D view when you render in the app. The command line always uses Orbit.
effect projection: Perspective looks like a photo: far ground is smaller. Orthographic shows near and far ground at the same size, as a model from above.
effect view_azimuth: Only when Camera From is Orbit. The side where the camera stands. 0 is north of the terrain, 90 is east and 180 is south.
effect view_elevation: Only when Camera From is Orbit. A low value looks along the ground and shows the sky. 90 looks straight down.
effect distance: Only when Camera From is Orbit. A lower value makes the terrain larger in the picture. A high value makes it small.
effect target_x: Only when Camera From is Orbit. Moves the point where the camera looks. 0 is the west edge and 1 is the east edge.
effect target_y: Only when Camera From is Orbit. Moves the point where the camera looks. 0 is the south edge and 1 is the north edge.
effect fov: Only when Projection is Perspective. A low value shows a small part and makes it large. A high value shows more sky and makes the terrain small.
effect sun_from: Direction uses Azimuth and Elevation. Time of Day finds the sun from Latitude, Day of Year and Time.
effect azimuth: Only when Sun From is Direction. Changes the side that the sun comes from, and which slopes are dark.
effect elevation: Only when Sun From is Direction. A low sun gives a dark picture with an orange sky. A high sun gives bright, clear colors.
effect latitude: Only when Sun From is Time of Day. Moves the place on the earth, so the sun is higher or lower.
effect day: Only when Sun From is Time of Day. A winter day in the north gives a low sun and warm, dark light.
effect hour: Only when Sun From is Time of Day. The sun is highest at 12. Early and late hours give light from the side.
effect softness: A higher value makes the edges of the shadows softer. You see it only with a low sun and steep mountains.
effect radius: A low value makes deep valleys a little lighter. On gentle ground you see no change.
effect bounces: Off makes the shadows in steep valleys a little darker. Two is almost the same as One. On gentle ground you see no change.
effect bounce_radius: Only when Bounces is not Off. How far the light goes between slopes. The change is very small.
effect haze: A higher value makes the ground blue and pale. A value of 8 makes a small terrain look large. A very high value hides it. With 0 the colors are clear and dark.
effect fog: A higher value makes the fog thicker, first on the low ground and in the background. With 0 there is no fog.
effect fog_height: Only when Fog is more than 0. A higher value lifts the fog, and then only the tops are clear.
effect fog_thickness: Only when Fog is more than 0. A low value keeps the fog in a flat layer on the low ground. A high value hides also the tops.
effect light_shafts: Only when Fog is more than 0. On lets mountains throw shadows into the fog. You see it only with a low sun and high mountains. It takes more time.
effect width: The width of the picture in pixels. A wide picture shows more ground on the left and right.
effect height: The height of the picture in pixels. A higher picture shows the terrain larger, and cuts it at the sides when it is narrow.
effect samples: More rays make the edges smoother and take more time. You see it only on the outline of the ground.
effect exposure: A higher value makes the PNG picture brighter, and a lower value makes it darker. The EXR file does not change.
effect passes: Beauty Only writes one picture. All Passes also writes the light, the shadow, the depth and other parts as their own files.
effect format: Selects the file types: PNG, EXR or the two together. Use PNG to look at the picture. Use EXR for exact values.
port height: The ground in the picture. Use the final height.
port color: The color of the ground. Without a wire the ground is gray.
port water: The depth of the water, in metres. Connect Water depth of Water Bodies. Water surface is not correct, because the camera then puts water on the land.
port points: Plants or rocks. They do not show in the main picture. All Passes writes them as a separate picture.
port height: The same height as the input.
port color: The same color as the input.
when: Use it for a picture of the finished terrain from the side.
not: Do not use it to change the terrain. Do not give it colors from Light Bake, because the camera adds its own light.
similar render.light_bake: Makes a picture straight from above, for use in the graph.
similar render.relief_shade: Adds a simple shading for a map.
look: The preview shows only the color. Click Render to see the picture from the camera.
try view_azimuth: 90
try distance: 0.6
try haze: 8
<!-- /guide-page -->

## Command line

```sh
terrane render project.terrane [--node "Camera View"] [--out DIR] [--res 2048] \
    [--width W] [--height H] [--samples 1|4|16] [--passes beauty|all] [--threads N]
terrane palette extract photo.jpg [more images] [--out DIR] [--colors 6] \
    [--method kmeans|quantiles] [--seed 0] [--name NAME]
```

`terrane render` evaluates the camera's inputs on the whole world at `--res`, runs Render and
prints a JSON summary (files, seconds for inputs, bake and render). `terrane palette extract`
writes one `<stem>.tpal.json` per image: its colours clustered in Oklab (k-means++ or lightness
quantiles), darkest first, with a gradient through them. The same image and options give the
same file. A `.tpal.json` file dropped on the app is added to the palette library.

## Speed and memory

Light Bake on 1024 x 1024 pixels of 16 m with the whole-world context field, default settings
(sky radius 1500 m, bounce radius 500 m = 32 px), test build (optimised, with debug info), best
of 2. **Measured while other agents built on the same 4 cores (load 8 to 11)**, so the 4-thread
figures are pessimistic (`cargo test -p terrane-pack-render --test speed -- --ignored --nocapture`).

| Case | 1 thread ns/px | 4 threads ns/px |
|---|---:|---:|
| Light Bake, Preview, one bounce | 6643 | 5056 |
| Light Bake, Final, one bounce | 27438 | 14458 |
| Light Bake, Preview, bounces off | 2403 | 1258 |
| Light Bake, Preview, two bounces | 14029 | 6458 |

The bounce gather is the expensive part (16 azimuths over the bounce radius per pixel); with
Bounces Off the bake costs about Occlusion plus Sun Shadow.

Camera View, Render action, 960 x 540 picture of a 1024 x 1024 terrain, 4 threads (same load):

| Case | bake | ray-march | total with files |
|---|---:|---:|---:|
| perspective, 4 samples | 12.1 s | 0.8 s | 13.1 s |
| 4 samples, fog with light shafts | 10.6 s | 2.9 s | 13.6 s |
| 16 samples, all passes | 10.4 s | 2.2 s | 13.1 s |

Peak memory of the speed test process (bakes and three renders): 0.72 GB. `terrane render` of
the canyon fixture at `--res 1024` (release build): inputs 9-13 s, bake 10-25 s, ray-march
0.7 s (960 x 540, 4 samples) to 17 s (fog shafts, 50 degree view down the canyon). The Render
action bakes at Final quality (full-resolution sky visibility and bounce).

## Limits

- The Render action bakes the whole terrain at its input resolution without tiles; the bake's
  far field stops at the terrain's border.
- Memory of a render is about 4 bytes x channels x pixels per pass: an 8192 x 8192 beauty pass
  is 0.8 GB, all passes about 6.7 GB. Large renders with All Passes need a large machine.
- Water has no ripples; water pixels have no direct, sky, bounce or albedo values.
- Points are drawn as discs (radius = point scale in metres, at least 0.75 px) hidden by the
  terrain in front of them.
