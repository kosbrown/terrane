# Pack weather (N18)

Weathering colour: colour washed downhill by running water, mineral streaks on steep rock, and
salt rings and crusts in closed basins. Both nodes work on any colour map or imported image.

**Where it runs.** Both nodes run on the CPU only. Results do not depend on the thread count
(bit-equal for 1 and 4 threads) or on the tiling.

| Node | Type id | Locality | Inputs | Outputs |
|---|---|---|---|---|
| Pigment Transport | `weather.pigment_transport` | Global {512, 1024, 8192} | color, height, opt wear, deposit (masks) | color, pigment (mask) |
| Mineral Staining | `weather.mineral_staining` | Global {512, 1024, 8192} | height, opt color, source (mask) | color, stain (mask), salt (mask) |

Both nodes simulate at the simulation resolution S (`sim_res`, default 1024 pixels across the
world, at most the context resolution) over the world plus a 5 % margin. Both are steady state:
no time steps. Finer requests bring the result at S onto the request by joint bilateral
upsampling guided by the full-resolution height (Kopf et al. 2007): each fine pixel takes the
4 x 4 nearest S cells with cubic B-spline weights, times `1 / (1 + (dh / guide)^2)^2` where `dh`
is the height difference between the fine pixel and the S cell. So trails and streaks stay in
their valleys and do not bleed over ridges. "Height guide" (default 15 m) sets `guide`. Both
nodes are maskable (the framework blends the colour with the input colour by the mask).

## Pigment Transport

<!-- example: weather.pigment_transport -->
![Pigment Transport example](examples/weather.pigment_transport.png)

*Example (`assets/examples/weather.pigment_transport.terrane`): Water carries the colour of the rock down into the valleys.*
<!-- /example -->

Running water picks up colour where the ground wears away and lays it down downstream: on
flats, in lakes and where sediment settles. Red rock washes into a grey plain as red trails and
red lake floors. Use it after erosion with the `wear` and `deposit` masks of Hydraulic Erosion,
or alone on any colour map.

- **Pick-up** (Transport): share of the surface colour that water takes along where the wear
  is full (default 0.35).
- **Travel distance** (Transport): mean distance moved pigment travels on steep ground before
  it settles (default 800 m). Ten times shorter on full deposit and in lakes.
- **Settling slope** (Transport): without a `deposit` input, ground flatter than this counts as
  deposit; without a `wear` input, ground steeper than this picks up (default 8°).
- **Flow spread** (Transport): how the water divides among the lower neighbours.
  - *Adaptive* (default since M2.5, HR8): the MFD exponent of each cell follows its steepest
    downhill slope, `p = 1.1 + 8.9 min(tan slope, 1)` (Qin et al. 2007). Trails stay narrow on
    steep ground and fan out on flats.
  - *Fixed*: one exponent everywhere, Flow focus (the result before M2.5 bit for bit).
- **Flow focus** (Transport, shown with Flow spread Fixed): MFD exponent (default 1.1). Higher
  values give narrow trails.
- **Strength** (Look): how much the moved pigment covers the colour (default 1). 0 keeps the
  input colour.
- **Height guide**, **Simulation resolution** (Simulation).

Outputs: `color` (the input colour with the moved pigment on top; alpha is kept) and `pigment`
(the share of moved material at each pixel, 0..1). Statistic `pigment_lost_share`: the share
of picked-up material that left over the edge of the simulated area.

How it is computed (plan 3.18):

1. `prepare` at S: priority flood from the edges, D8 routing with integer flat routing, MFD
   weights (`ops::flow`; Freeman 1991 with the contour lengths of Quinn et al. 1991; with Flow
   spread Adaptive the exponent per cell of Qin, Zhu, Pei, Li, Zhou and Yang 2007, "An
   adaptive approach to selecting a flow-partition exponent for a multiple-flow-direction
   algorithm", IJGIS 21(4)), cells in topological order (every cell before the cells it
   feeds).
2. Every cell holds one unit of surface material with its colour. Water picks up the share
   `p = pickup * w` (w = wear, or steepness from the settling slope). The load arriving at a
   cell settles with the share `d = 1 - exp(-px (1 + 9 s) / travel)` (s = deposit, or flatness,
   and 1 in lakes). The rest and the cell's own pick-up flow on, split by the MFD weights.
3. Loads carry mass and colour mass in f64; the last receiver of a cell takes the remainder of
   the split, so colour mass is conserved exactly: `sum((1 - p) C + D) + lost = sum(C)`
   (relative error below 1e-12 in the tests).
4. A lake spreads what settles in it over its floor in proportion to the water depth (the flat
   routing inside a lake runs in parallel lines, which would show as hatching).
5. The visible colour is the mass-weighted mean of what lies there. The state keeps the share
   of moved material `a` and its mean colour `Cd`.
6. Every request: `a` and `Cd` are upsampled to the request, then `out = C (1 - k a) + k a Cd`
   (`k` = Strength). The input colour keeps all its own detail.

<!-- guide-tips -->
Tips:

- Connect a color map and the height.
- Connect Wear and Deposit of Hydraulic Erosion for a better result.
- Use it after Palette Map.
<!-- /guide-tips -->

<!-- guide-page -->
how: Water takes some color from the ground where it wears the ground away. It takes this color down the slope. It puts it down on flat ground, in lakes and along the streams.
effect pickup: A higher value moves more color down. The valleys then take the color of the high ground. With 0 nothing moves.
effect travel: A low value puts the color down near its start, so each small slope gets a thin trail. A high value takes it to the valleys and lakes. With a very high value, more color leaves the map.
effect settle_slope: Only when Wear or Deposit has no wire. A higher value moves less color, because less ground counts as steep. A low value gives stronger trails and lakes.
effect flow_spread: Adaptive keeps the trails thin on steep ground and wide on flat ground. Fixed uses the same width everywhere. The difference is small.
effect focus: Only when Flow spread is Fixed. A higher value makes the trails a little thinner. A lower value makes them wider.
effect strength: A lower value shows less of the moved color. With 0 the input color stays as it is. The Pigment mask does not change.
effect guide: Only when the view or the build is finer than Simulation resolution. A low value gives the trails sharp edges. A high value makes them soft and wide.
effect sim_res: The size of the grid for the water. A low value gives wide, coarse trails. A higher value gives thin trails and takes more time. 0 uses the setting of the build.
port color: The color map before the water moves it. It can also be an imported picture.
port height: The ground that leads the water down.
port wear: White where the water wears the ground away. Connect Wear of Hydraulic Erosion. Without it, steep ground gives the color.
port deposit: White where the water puts material down. Connect Deposit of Hydraulic Erosion. Without it, flat ground takes the color.
port fx.mask: Shows the moved color only where the mask is white. The Pigment output does not change.
port color: The color map with the moved color.
port pigment: White where much of the color came from higher ground.
when: Use it after erosion and after the first color node. Use it to join the rock color and the valley color in a natural way.
not: Do not use it when all ground has the same color, because you then see no change. Do not put it after Water Tint, because it then also moves the water color.
similar weather.mineral_staining: Adds a new color in thin lines.
similar color.color_layers: Puts a color where a mask is white. It does not follow the water.
look: The low ground takes some color of the rock above it. The Pigment output shows the trails best.
try pickup: 1
try travel: 100
<!-- /guide-page -->

## Mineral Staining

<!-- example: weather.mineral_staining -->
![Mineral Staining example](examples/weather.mineral_staining.png)

*Example (`assets/examples/weather.mineral_staining.terrane`): Iron streaks run down the steep faces below their sources.*
<!-- /example -->

Minerals seep out of steep rock and run down in streaks that fade with distance: rusty iron,
dark manganese, green copper, pale carbonate. Closed basins get salt: shoreline rings on their
slopes and a crust on flat floors.

- **Mineral** (Stain): Iron, Manganese, Copper, Carbonate or Custom.
- **Stain color** (Stain): colour of the stain when Mineral is Custom.
- **Amount** (Stain): how strongly the stain tints the colour (default 0.7).
- **Streak length** (Stain): distance down the slope over which a streak fades (default 250 m).
- **Streak spacing** (Stain): distance between streaks (default 40 m). A streak is about half as
  wide.
- **Coverage** (Sources): share of steep ground where minerals seep out (default 0.25).
- **Patch size** (Sources): size of the seeping patches (default 60 m).
- **Source slope** (Sources): minerals seep out only on slopes steeper than this (default 30°,
  soft by 5°).
- **Seed** (Sources): changes where the patches are.
- **Base color** (Look): ground colour when no colour is connected.
- **Salt** (Salt): how strongly salt shows (default 0.8). 0 turns salt off.
- **Salt color** (Salt): colour of rings and crust.
- **Ring spacing** (Salt): depth between two shoreline rings (default 2 m).
- **Rings** (Salt): rings below the shoreline before they fade (default 4).
- **Min basin depth** (Salt): shallower basins get no salt (default 2 m).
- **Min basin size** (Salt): basins smaller than a square of this side get no salt (default
  100 m).
- **Crust slope** (Salt): basin floors flatter than this get a crust (default 3°).
- **Height guide**, **Simulation resolution** (Simulation).

Inputs: height; optional color (else Base color) and source (a mask that limits where minerals
seep out). Outputs: `color`, `stain` (0..1) and `salt` (0..1).

How it is computed (plan 3.18):

1. Sources at S: value noise of period Patch size (3 octaves, octaves finer than two pixels
   left out) cut at the Coverage share, only on slopes steeper than Source slope, times the
   `source` mask.
2. Streaks at S: one line starts in every cell of a world lattice of Streak spacing (at a
   hashed point of the cell) where there is a source. It walks down the steepest descent
   (bilinear gradient, half-cell steps) and stamps `source * exp(-distance / length)` with a
   small tent; every cell keeps the largest value. Lines are straight on a plane at any angle,
   spread on ridges and gather in gullies. The lattice is in world metres, so the lines sit in
   the same place at every S.
3. Salt basins at S: priority flood from the edges; basins at least Min basin depth deep and Min
   basin size wide keep their spill level.
4. Every request: stain, spill level, basin flag and slope are upsampled to the request. The
   water depth `level - height` uses the full-resolution height, so the rings (bands every Ring
   spacing of depth) stay sharp at any resolution; where one pixel spans more than about half a
   ring they fade to their mean (no moiré). Flats and the floor below the last ring get crust.
   The colour is the input colour tinted by the stain colour (`Amount * stain`), then by the
   salt colour (`salt`).

<!-- guide-tips -->
Tips:

- Connect the height, and a color map to Color.
- Mineral sets the color of the stains.
- Use it after Palette Map.
<!-- /guide-tips -->

<!-- guide-page -->
how: Minerals come out of the rock at some places on steep ground. From each place, a colored line runs down the slope and becomes weaker. Hollows without a way out get white salt: rings at the edge and a crust on the floor.
effect preset: Selects the color of the lines. Iron is rust brown, Manganese is dark, Copper is green and Carbonate is pale. Custom uses Stain color. The lines stay at the same places.
effect stain_color: Only when Mineral is Custom. Gives the lines this color.
effect amount: A higher value makes the lines cover the ground color more. With 0 you see no lines. The Stain mask does not change.
effect streak_length: A higher value makes the lines longer and stronger at their end. A low value gives short, weak lines. Above 1,000 m the change is small.
effect streak_spacing: A low value gives many thin lines close together. A high value gives a few wide lines.
effect coverage: A higher value makes more places give minerals, so you see more lines. With 0 there are none.
effect patch_size: A low value spreads the lines over all steep ground. A high value puts them in a few groups, with clean rock between them.
effect source_slope: A lower value lets lines start also on gentle ground. A high value leaves lines only on the steepest walls. On soft hills it then removes all lines.
effect seed: Puts the lines at other places. A higher value is not better.
effect base_color: Only when Color has no wire. The color of all ground below the lines and the salt.
effect salt: A higher value makes the salt whiter. With 0 there is no salt.
effect salt_color: The color of the rings and of the crust.
effect ring_spacing: A low value puts the rings close together, and the hollow becomes one white area. A high value gives wide rings and a smaller crust.
effect rings: More rings show more of the old shore and leave a smaller white crust. With 1 almost all of the hollow is white.
effect min_depth: A higher value keeps salt only in the deep hollows.
effect min_size: A higher value removes the salt from the small hollows. Use it when you see too many white spots.
effect crust_slope: A higher value lets the crust also cover floors that are not flat. The change is small.
effect guide: Only when the view or the build is finer than Simulation resolution. A low value makes the lines follow the small shapes of the ground, with rough edges. A high value makes them soft.
effect sim_res: The size of the grid that finds the lines and the hollows. A higher value gives thinner lines and other small hollows, and takes more time. 0 uses the setting of the build.
port height: The ground. Its steep parts give the lines and its hollows give the salt.
port color: The color map that gets the lines. Usually this is Color of Palette Map.
port source: Lines start only where this mask is white. Without a wire they can start on all steep ground. It does not change the salt.
port fx.mask: Shows the new colors only where the mask is white. The Stain and Salt outputs do not change.
port color: The color map with the mineral lines and the salt.
port stain: White where the lines are. It becomes darker toward the end of each line.
port salt: White where salt lies.
when: Use it on rock walls, canyons and dry land. Put it after Palette Map and before the water.
not: Do not use it on soft hills, because there is no steep ground for the lines. Set Salt to 0 when lakes fill the hollows.
similar weather.pigment_transport: Moves the colors that are there. It does not add a new color.
similar color.color_layers: Adds a color where a mask is white, but it draws no lines.
look: Thin colored lines go down the steep walls. Some hollows are white.
try preset: copper
try coverage: 1
try salt: 0
<!-- /guide-page -->

## Speed

One thread, release build, ridged noise source coloured by Palette Map, measured on the 4-core
development machine (`cargo test -p terrane-pack-weather --release --test speed -- --ignored
--nocapture`). The Global nodes have no per-pixel guideline (rule 11 does not apply to them).

| Node | prepare + result at S = 512 | at S = 1024 | tile phase 4x above S = 256 |
|---|---:|---:|---:|
| Pigment Transport | 0.98 µs/px | 1.08 µs/px | 146 ns/px |
| Mineral Staining | 1.69 µs/px | 0.96 µs/px | 187 ns/px |

At S = 1024 one evaluation takes about 1.1 s on one thread for Pigment Transport and 1.0 s for
Mineral Staining (defaults). The streak pass of Mineral Staining grows with the number of lines
(world size / Streak spacing, squared) and their length.

"prepare + result at S" is per pixel of S and includes the request on the S grid. The tile
phase is per requested pixel of a 256 x 256 request 4x finer than S = 256 with the state
cached; it is the joint bilateral upsampling plus the per-pixel colour. Several threads divide
the tile phase nearly by the thread count; `prepare` of Pigment Transport is serial (routing
order), the streak lines of Mineral Staining are serial.

Criterion benches of the kernels: `cargo bench -p terrane-pack-weather --bench weather`.

## Limits

- Pigment travels along the routing at S. Trails finer than one S cell come only from the
  upsampling, which follows the fine height but adds no new channels.
- Lakes take what reaches them and spread it by water depth; a lake floor shows the mean colour
  of its catchment.
- Mineral Staining marks every closed basin deeper than Min basin depth: on eroded terrain with
  large filled lakes the whole lake floor turns into crust. Raise Min basin depth or Min basin
  size, or lower Salt, to keep salt to small basins.
- Streak lines are serial in `prepare`; at S = 8192 with a short Streak spacing this takes long.
- Refine levels use the state at S, not the engine's parent level (the parent covers only its
  own region).
- The `pigment` and `stain` masks change their fine values between simulation resolutions (thin
  lines get thinner); the colour output keeps its place (see `tests/nodes.rs`).
