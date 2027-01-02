# Pack aeolian (N13)

Wind and snow: dunes from blowing sand, and a snow cover that collects in hollows, slides off
steep slopes and melts on warm, sunny slopes.

**Where it runs.** Everything runs on the CPU. Results do not depend on the thread count
(bit-equal for 1 and 4 threads) or on the tiling (tiles equal the whole result bit for bit).

| Node | Type id | Locality | Outputs |
|---|---|---|---|
| Wind Sand | `aeolian.wind_sand` | Global {512, 1024, 2048} | height, sand_depth, bedrock, shadow, slip_face, masks |
| Snow Cover | `aeolian.snow_cover` | Global {512, 1024, 8192} | height, snow_depth, snow, melt_water, avalanche_deposit, masks |

Both nodes simulate at the simulation resolution S (`sim_res`, default 1024 pixels across the
world, at most the context resolution) over the world plus a 5 % margin. Finer requests run a
tile phase that adds detail above S.

## Wind Sand

<!-- example: aeolian.wind_sand -->
![Wind Sand example](examples/aeolian.wind_sand.png)

*Example (`assets/examples/aeolian.wind_sand.terrane`): Wind from the west builds dunes on a flat desert floor.*
<!-- /example -->

Wind moves sand over the ground and builds dunes across the wind. Sand jumps downwind, settles
behind crests and slides down the steep lee side. The amount of sand stays about
the same.

- **Wind from** (Wind): direction the wind comes from, degrees clockwise from north. 270 is a
  west wind; the dunes then face east.
- **Iterations** (Wind): sweeps of the wind. More sweeps give larger, more regular dunes.
- **Hop length** (Wind): how far a grain jumps in one hop. Longer hops give wider dunes.
- **Catch on sand**, **Catch on bare ground** (Wind): chance that a hopping grain stops on sand
  or on bare ground. Catching more on sand than on bare ground makes dunes grow.
- **Shadow angle** (Wind): below this angle behind a crest the wind is still and every grain
  stops.
- **Seed** (Wind): changes the random hops and the ripple pattern.
- **Sand depth** (Sand): even layer of sand spread over the ground before the wind starts.
  Added to the `sand` input.
- **Slip angle** (Sand): steepest slope dry sand keeps (33° by default).
- **Ripple height**, **Ripple spacing** (Ripples): small ripples across the wind. Ripples show
  only where a pixel is smaller than about a quarter of the spacing; they fade out on coarser
  pixels, on thin sand and on slip faces.
- **Mask depth** (Masks): sand depth that gives a full sand mask.
- **Simulation resolution**.

Inputs: height (the ground under the sand); optional sand (height: depth of sand already
there), collect (mask: places that catch sand, such as vegetation), block (mask: walls the
sand cannot pass), masks (passed through). Outputs: ground plus sand; `sand_depth` (m);
`bedrock` (the ground without sand); `shadow` (still zones behind crests); `slip_face` (steep
lee sides at the slip angle); the mask set with `sand` and `sand_depth` added.

How it is computed (plan 3.13):

1. `prepare` at S: the ground and the sand are resampled onto a grid aligned with the wind
   (one row per wind line). The cell size is S, or a third of the hop length when that is
   coarser (a hop is then always 3 cells; the inputs are low-passed first).
2. The sand is cut into whole slabs (each 0.2 x the model cell size thick, so a slab has the
   same shape at every resolution); slabs are counted as integers, so none is made or lost. Werner's slab model (Werner 1995) runs per sweep: pick a cell, lift a
   slab, hop it downwind, land with the shadow, sand or bare chance (raised by `collect`);
   `block` stops hops and keeps slabs. Each row wraps around (the field is periodic along the
   wind). The shadow follows the crest line at the shadow angle. After each sweep, and 64 times
   at the end, slabs slide down to the slip angle.
3. The slabs go back to the world grid; a light diffusion of one model cell rounds the slab
   steps; the sand is rescaled so its volume over the inside cells equals the starting volume
   exactly (statistics `sand_volume_m3`, `slabs`, `model_cell_m`).
4. Tile phase (finer than S): the sand depth is upsampled (cubic B-spline), 16 avalanche steps
   run at the tile resolution, the slip face is found, and world-anchored ripples are added.
   The halo is 20 pixels.

Speed (4 cores, shared machine, release build): `prepare` 2.5 s at S 512 and 10 s at S 1024
(16 km world, 300 sweeps); tile phase about 340 ns per pixel (1024² at 4 x S in 0.35 s).

Limits:

- The slab model is serial in its avalanche step and costs about 10 s at S 1024; S 2048 is
  slow (estimate: around 40 s, not measured).
- Sand leaves a row on one side and comes back on the other (periodic rows); sand does not
  leave the world.
- Crest orientation is perpendicular to the wind within about 15° (measured 3° to 13° on
  random sand); faint streaks along the wind can remain on thin sand.

<!-- guide-tips -->
Tips:

- Use it on flat or gentle ground, such as a desert basin.
- Wind from sets the direction that the wind comes from.
- Use Sand depth to color the sand.
- Connect a mask to Block to keep the sand out of an area.
<!-- /guide-tips -->

<!-- guide-page -->
how: The wind takes sand from the ground and puts it down again a short way ahead. Behind a high place the wind is weak, so more sand stays there. In this way small piles become dunes.
effect wind_from: The direction that the wind comes from. The dunes stand across the wind, so they turn with this value.
effect sand_depth: A higher value makes high, long dunes and covers the ground. With a very low value you see almost no dunes.
effect iterations: A low value makes many small, close waves. A higher value makes few large dunes with bare ground between them, and takes more time.
effect hop_length: How far the sand jumps. A low value makes small, close dunes. A high value makes wide, soft hills with much space between them.
effect catch_sand: A low value makes higher dunes with more bare ground between them. A high value makes lower dunes that are closer together.
effect catch_bare: The change is smaller than with the other settings. A low value leaves more bare ground between the dunes.
effect shadow_angle: A low value makes a long quiet area behind each dune, so there are fewer and longer dunes. A high value makes only low, soft waves.
effect slip_angle: A low value makes low, soft hills, because the sand slides away. A high value makes steeper dunes.
effect ripple_height: Makes small waves on the dunes higher. You see them only when Ripple spacing is larger than about 4 pixels.
effect ripple_spacing: The distance between the small waves. Use a higher value on a large world, because small waves do not show there.
effect mask_depth: Changes only the sand mask in Mask set. A low value also makes thin sand white.
effect seed: Gives other dunes of the same kind. A higher value is not better.
effect sim_res: Gives other dunes of about the same size. A higher value makes finer edges and takes more time. 0 uses the setting of the build.
port height: The ground under the sand. Low, soft hills are best.
port sand: The depth of sand that is there before the wind starts, in metres. The node adds it to Sand depth.
port collect: Places that hold sand, for example plants. In the test, white areas had about 3 times more sand than the other ground.
port block: Walls that stop the sand. The sand collects at them.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the dunes on it.
port sand_depth: The depth of the sand in metres. It is 0 on bare ground.
port bedrock: The ground without the sand.
port shadow: White on the quiet ground behind the dunes.
port slip_face: White on the steep sides of the dunes.
port masks: The mask set with the sand mask and the sand depth.
when: Use it for a desert or for sand behind a beach. Use Noise with a low Amplitude below it.
not: Do not use it to change high mountains: the dunes are much lower than they are. To put sand only on the low ground, use Mask Blend after it.
similar surface.surface_style: Gives the ground a complete surface look in one node.
similar aeolian.snow_cover: Puts snow on high ground. The wind does not move it.
look: Long dunes stand across the wind. One side is gentle and the other side is steep.
try wind_from: 0
try sand_depth: 40
try iterations: 50
<!-- /guide-page -->

## Snow Cover

<!-- example: aeolian.snow_cover -->
![Snow Cover example](examples/aeolian.snow_cover.png)

*Example (`assets/examples/aeolian.snow_cover.terrane`): Snow above 900 m; it gathers in hollows and slides off the steep faces.*
<!-- /example -->

Covers the terrain with snow. Snow falls above the snow line, collects in hollows, slides off
slopes that are too steep and melts on warm, sunny slopes.

- **Snowfall** (Deposit): snow depth on flat ground well above the snow line.
- **Snow line** (Deposit): height where half of the snowfall stays.
- **Transition** (Deposit): height band over which the snow fades out below the snow line.
- **Slope limit** (Deposit): steepest slope snow keeps. Steeper snow slides down.
- **Concavity**, **Concavity scale** (Deposit): hollows collect up to 3 times the snowfall and
  ridges keep less (Fearing 2000). Three scales are summed: the given one, half and a quarter.
- **Iterations** (Slide): sliding steps at S.
- **Temperature**, **Melt days**, **Aspect**, **Sun azimuth** (Melt): degree-day melt
  (0.012 m per degree and day). The temperature is at the snow line and rises by 6.5 °C per
  km downhill. Slopes that face the sun melt up to `1 + Aspect` times faster.
- **Softness** (Shape): rounds the snow cover over this distance. The amount of snow stays the
  same.
- **Detail steps** (Shape): sliding steps on fine pixels above S (0 to 12). 0 adds no detail.
- **Mask depth** (Masks): snow depth that gives a full snow mask.
- **Simulation resolution**.

Inputs: height; optional snowfall (mask: scales the snowfall), area (mask: where snow falls),
masks (passed through). Outputs: ground plus snow; `snow_depth` (m); `snow` (mask);
`melt_water` (m of melted snow); `avalanche_deposit` (mask of snow that slid and came to
rest); the mask set with `snow` and `snow_depth` added.

How it is computed (plan 3.13):

1. `prepare` at S: deposit from altitude, slope and multi-scale concavity.
2. Run-out: snow on slopes steeper than the limit follows the steepest descent and stops where
   the ground is flatter than 0.6 of the limit (`avalanche_deposit`).
3. Layered relaxation: snow above the slope limit moves to lower neighbours (antisymmetric
   pairwise exchange, so no snow is made or lost).
4. Melt (degree-day with an aspect term); the melted depth is `melt_water`.
5. Softness: diffusion of the snow layer, held back across steep steps of the ground. Its
   exchange is antisymmetric, so the volume is kept to float rounding.
6. Tile phase (finer than S, final level only): the snow depth is upsampled (cubic B-spline);
   `Detail steps` sliding and softening steps run on the fine pixels. The halo is
   `2 x Detail + 3` pixels (at most 27).

Speed (4 cores, release): `prepare` 0.34 s at S 512 and 1.8 s at S 1024; tile phase about
200 ns per pixel.

Limits:

- Snow does not build cornices and is not moved by wind.
- The melt is a single season with a fixed temperature; there is no refreezing.

<!-- guide-tips -->
Tips:

- Connect the final height, after the erosion nodes.
- Connect Height to Value of Palette Map to show the snow in the colors.
- Use the Snow mask to limit other nodes to snowy ground.
- Increase Snow line to keep the snow on the high peaks only.
<!-- /guide-tips -->

<!-- guide-page -->
how: Snow falls on the high ground. More snow stays in hollows and less on ridges. Snow slides down from steep slopes, and it melts on the warm, low ground.
effect snowfall: A higher value makes deeper snow. The area with snow becomes only a little larger.
effect snow_line: A higher value leaves snow only on the highest ground. A low value covers almost all of the map.
effect transition: A low value makes a clear line between snow and no snow. A high value makes a wide, soft change, and some snow also lies lower down.
effect slope_limit: A higher value keeps snow on steeper ground, so more of the mountain is white. A low value leaves more bare rock.
effect concavity: 0 gives more even snow. A higher value puts more snow in the hollows and leaves the ridges bare.
effect concavity_scale: The size of the hollows that collect snow. A low value uses only small hollows. A high value uses large valleys, and in the test less of the map was white.
effect iterations: You see almost no change with normal snow. With very deep snow, a higher value lets the snow slide farther.
effect temperature: A higher value melts more snow. It melts first on the low ground. Below 0 there is less melting, and at -5 there was none in the test.
effect melt_days: 0 turns off the melting. More days melt more snow on the low ground. When Temperature is 0 or less, the change is small.
effect aspect: You see it only when snow melts. A higher value melts more snow on the slopes that face the sun. The change is small.
effect sun_azimuth: You see it only when snow melts and Aspect is more than 0. It moves the melting to other slopes. 180 is a sun in the south.
effect softness: 0 leaves the snow in small, deep spots with bare ground between them. A higher value spreads the snow into a smooth cover. The amount of snow stays the same.
effect detail: Only when the view or the build is finer than Simulation resolution. It moves the snow a little on fine slopes. The change is small.
effect mask_depth: Changes only the Snow and Avalanche deposit masks. A low value also makes thin snow white. A high value shows only deep snow.
effect sim_res: A higher value puts the snow into finer hollows and takes much more time. The snow also becomes a little thinner. 0 uses the setting of the build.
port height: The final ground, after the erosion.
port snowfall: Makes less snow where the mask is dark. White gives all of the snow. Connect Snowfall mask of Climate.
port area: Where snow can fall. Black parts get no snow.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the snow on it.
port snow_depth: The depth of the snow in metres.
port snow: White where the snow is deep. Use it to color the snow white.
port melt_water: The depth of the snow that melted, in metres.
port avalanche_deposit: White where snow slid down and stopped.
port masks: The mask set with the snow mask and the snow depth.
when: Use it for high mountains or a winter picture. Put it after the last erosion node, and use the Snow mask for the color.
not: Do not use it before the erosion, because rain then cuts the snow. Do not use it when you only want a white color on the tops: Band Select and Color Layers are faster.
similar ice.ice_flow: Makes thick ice that fills the valleys.
similar basic.band_select: Selects the high ground, but puts nothing on it.
look: The high ground is white and the steep rock faces stay bare. The change stops near the Snow line.
try snow_line: 500
try temperature: 10
try slope_limit: 25
<!-- /guide-page -->

## Conformance

Both nodes pass the conformance harness (quick tier), including rule 3b (context 1/4 and 1/16).
Rule 4 (coherence) is skipped by the harness for Global nodes; the tests in
`crates/packs/terrane-pack-aeolian/tests/nodes.rs` check tiles against the whole result instead.

Example project: `tests/fixtures/m2/N13.terrane`.

```sh
terrane eval tests/fixtures/m2/N13.terrane --node "Wind Sand" --res 1024 --out /tmp/sand.png
terrane eval tests/fixtures/m2/N13.terrane --node "Snow Cover" --port snow --res 1024 --out /tmp/snow.png
```
