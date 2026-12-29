# Pack erosion (N11)

Erosion by running water and by gravity: valleys and deposits from a stream-power simulation,
scree and debris aprons below steep rock, deep cuts, droplet rills, and washed debris.

**Where it runs.** The `prepare` step of Hydraulic Erosion, Cut Deepen, Thermal Erosion and
Talus Apron, and every droplet step (Hydraulic Erosion's tile phase, Debris Settle, Rill
Lines) run on the CPU only. GP4b attaches a GPU kernel to the tile phase of Thermal Erosion
only; the CPU result is the reference. The GPU kernel only helps on preview rungs and builds
finer than S: rungs at or below S do not use it (there is no detail step to run there). Results do not depend on the thread count (bit-equal for
1 and 4 threads) or on the tiling.

| Node | Type id | Locality | Outputs |
|---|---|---|---|
| Hydraulic Erosion | `erosion.hydraulic_erosion` | Global {512, 1024, 8192} | height, flow, flow_dir, wear, deposit, sediment, soil_flow, masks |
| Thermal Erosion | `erosion.thermal_erosion` | Global {512, 1024, 8192} | height, debris, wear, soil_flow, masks |
| Talus Apron | `erosion.talus_apron` | Global {512, 1024, 8192} | height, debris, masks |
| Debris Settle | `erosion.debris_settle` | Halo, detail | height, debris, soil_flow |
| Cut Deepen | `erosion.cut_deepen` | Global {512, 1024, 8192} | height, wear, flow, masks |
| Rill Lines | `erosion.rill_lines` | Halo, detail | height, mask, flow_dir |

The four Global nodes simulate at the simulation resolution S (`sim_res`, default 1024 pixels
across the world, at most the context resolution) over the world plus a 5 % margin. Finer
requests run a tile phase that adds detail above S. Debris Settle and Rill Lines work at the
request resolution; at pixels coarser than 64 m they pass the height through (the droplets would
be finer than a pixel).

## Hydraulic Erosion

<!-- example: erosion.hydraulic_erosion -->
![Hydraulic Erosion example](examples/erosion.hydraulic_erosion.png)

*Example (`assets/examples/erosion.hydraulic_erosion.terrane`): Water carves branching valleys and drops sediment in the lows.*
<!-- /example -->

Running water cuts valleys and drops sediment where it slows down: in lakes, on plains and at
the foot of slopes. Use it after the large landforms and before surface detail.

- **Iterations** (Solve): erosion steps at S. More steps cut deeper valleys.
- **Erosion** (Solve): how fast water cuts (`K dt` = 0.015 x Erosion per step).
- **Deposition** (Solve): how much of the arriving sediment settles. 0 carries everything
  out of the map. Lakes always fill with what reaches them.
- **Talus angle** (Solve): steepest slope loose ground keeps; steeper slopes slide.
- **Channel area** (Detail): drainage area in km² where a channel starts. Channel beds keep
  no added detail above S.
- **Incision** (Detail): strength of the fine channel cutting above S.
- **Droplets** (Detail): amount of droplet rills above S. 0 is off.
- **Droplet flow** (Detail, option id `droplet_flow`): how the droplets above S move.
  **Independent** (default): every droplet finds its own way. **Discharge and momentum**:
  droplets leave their water and direction in maps that later droplets follow, so they gather
  into rivers that wear wider where more water flows. Slower; needs Droplets above 0. See
  "Droplets with discharge and momentum maps" below.
- **River rounds** (Detail, 1 to 5, default 4): Discharge and momentum only: rounds of
  droplets that build up the river maps. More rounds give clearer rivers, a larger halo and a
  longer run.
- **Routing** (Solve, option id `routing`): how water finds its way down in the solve.
  **Single receiver** (default): every cell drains to its steepest neighbour (Rho8).
  **Random per iteration**: in every solve step each cell drains to one lower neighbour picked
  at random, steeper neighbours more often, so the rivers follow multiple-flow routing on
  average and wander less straight along the pixel grid. See "Random receivers per iteration"
  below.
- **Preserve volume** (Solve): scales every deposit so the total deposit equals the total wear
  (within 1e-4 over the simulated area). Off: what leaves the map is lost; the change of volume
  is reported as the statistic `volume_delta` (m³). On an island most of the material goes into
  the sea, so the little that stays on land becomes high peaks. The node gives a notice when this
  setting lifts the ground by more than 10 % of the height range of the input.
- **Creep** (Solve): soil creep between the channels, the coefficient `K` in m² per year
  (0 = off, the default; slider 0 to 0.05 in steps of 0.0005, typed values up to 100). One solve step stands for 10,000 years
  of creep. It rounds the hilltops and keeps the hillsides straight below the critical slope.
  See "Hillslope creep" below.
- **Critical slope** (Solve): the angle `Sc` (default 35°, used between 1° and 85°) that
  creeping soil cannot pass: near it the creep grows very fast.
- **Bedrock** (Bedrock, option id `bedrock_mode`): a floor that no erosion cuts below;
  deposits may cover it. **None** (default): no floor. **Input**: the Bedrock input.
  **From elevation and slope**: the height minus a soil depth (below), with no soil on cliffs,
  so cliffs stay. See "Bedrock floor and painted outlets" below.
- **Soil depth** (Bedrock): From elevation and slope: the erodible soil depth at sea level on
  gentle slopes (default 10 m).
- **Soil rise** (Bedrock): From elevation and slope: extra soil depth in metres for every
  1000 m above sea level (default 10).
- **Cliff angle** (Bedrock): From elevation and slope: slopes this steep have no soil (bare
  rock); the soil thins over the 10° below it (default 45°).
- **Uplift rate** (Uplift): how fast the land rises where the Uplift input is 1, in metres
  per year (default 0.001 = 1 mm per year; 0 to 0.1). Used only with the Uplift input.
- **Duration** (Uplift): years of uplift over the whole solve (default 1,000,000; 1000 to
  100 million). The total uplift is Uplift rate x Duration (default 1000 m). See "Tectonic
  uplift" below.
- **Mask depth** (Masks): wear or deposit depth that gives a full mask.
- **Seed**, **Simulation resolution**.

Inputs: height; optional hardness (mask, hard rock wears 5 times slower at 1), rain (mask,
weights the drainage area), area (mask, where erosion acts), loose (height: depth of loose
material, which wears up to 3 times faster), bedrock (height: the floor of the Input mode),
outlets (mask: cells above 0.5 are outlets where water and sediment leave the map, like the
map edge and the sea), uplift (mask: where the land rises, 0..1), masks (passed through). Outputs: the eroded height;
`flow` (drainage mask, 0 below 10^4 m² to 1 at a sixteenth of the world area), `flow_dir`
(unit vectors of the routing), `wear` and `deposit` masks, `sediment` (sediment flux mask),
`soil_flow` (material moved by the slope relaxation, m), and the mask set with `wear`,
`deposit` and `flow` added.

How it is computed (plan 2.5, 3.11):

1. `prepare` at S: stream power with deposition on a pyramid from the base level of at most
   512 pixels up to S, the receivers of each finer level inherited from the level below
   (hierarchical routing, `ops::flow`), so the main drainage is the same network at every S.
   Each step: priority-flood and Rho8 routing (base level), drainage area, implicit stream
   power (Braun and Willett 2013, `n = 1`, `m = 0.5`), then deposition of `G Qs / A` of the
   arriving sediment (Davy and Lague 2009, Yuan et al. 2019), lakes filling up to their spill
   level; with Creep above 0, the steps of nonlinear hillslope creep (below); followed by 8
   steps of slope relaxation per level.
2. Tile phase above S on a local pyramid at 4x and 1x the request pixel size: input plus the
   change at S (sampled with a cubic B-spline); deposits fill the fine hollows first and
   bury the detail as they thicken; channel beds keep no re-added detail (the 16x golden shows
   smooth river beds); 8 steps of guided incision along the routing; droplets with a soft
   brush (1x only); 8 steps of slope relaxation.

### Bedrock floor and painted outlets (HR9)

Own design (no paper): a floor under the erosion and outlets painted by hand.

- **Floor.** Every cell has the floor `min(bedrock, input height)`: the bedrock never lifts the
  ground, and where it lies at or above the input the ground does not erode at all. No step
  cuts a cell below its floor: the stream-power step clamps `h = max(h, floor)` per cell, the
  start of every finer level of the solve is clamped, and the creep and the slope relaxation
  move nothing out of a cell at its floor (bare rock) and clamp after every step. In the tile
  phase above S the floor is rebuilt at every local level (the Bedrock input box-averaged like
  the height, or the automatic bedrock of that level's input) and the result is clamped after
  the incision, the droplets and every relaxation step. Deposits may cover the floor. The
  clamp after a relaxation or creep step adds back what a cell sent beyond its loose layer, so
  the volume grows a little (see `volume_delta`; Preserve volume still rescales the deposits).
- **From elevation and slope.** The bedrock is `height - soil`, with
  `soil = (Soil depth + Soil rise * max(height - sea level, 0) / 1000) * (1 - smoothstep)`,
  where the smoothstep goes from 0 at 10° below the Cliff angle to 1 at the Cliff angle. The
  slope takes per axis the steeper of the two one-sided differences, so the rim and the foot of
  a cliff are bare rock too (with the central difference the rim kept soil and a 65° test cliff
  lost 2.1°; with the steeper difference it loses 0.3°). In `prepare` the bedrock comes from
  the input at S; above S from the input of each level (a 3 x 3 neighbourhood, so tiles agree).
- **Outlets.** Cells of the Outlets mask above 0.5 (area-averaged onto each level of the
  solve) join the map edge and the sea as outlets of the priority-flood and of the creep:
  closed basins that reach them drain instead of filling with sediment. Outlet cells are not
  eroded; what reaches them leaves the map (statistic `exported_m3`).
- **Old projects.** With Bedrock None and no Outlets input every result is the same bits as
  before (the goldens `river_detail_16x` and `hydraulic_creep` are unchanged), so the
  `impl_version` stays 2. With None, a connected Bedrock input is ignored with a warning;
  with Input and nothing connected the node warns and uses no floor.
- **Checks** (`tests/nodes.rs`): with bedrock = input - 10 m no cell drops more than 10 m, at
  S and 4x finer (without the floor up to 370 m); a 65° test cliff keeps its mean slope within
  0.4° in the automatic mode at S and 4x finer (without the floor it falls to 35° to 39°); a
  closed bowl drains into a painted outlet disc (flow mask 1.0 next to it, 0.0 without);
  1 and 4 threads give the same bits; rules 2, 3a and 3b of the harness pass with the
  automatic mode and with the Input mode plus outlets in set 0 (test wrappers), and the pack
  conformance draws the mode in its random sets with every input connected.
- **Fixture** `tests/fixtures/m25/HR9.terrane`: the HR4 terrain with 1800 m ridged mountains
  at S = 1024, 80 iterations at erosion 2.5: "Hydraulic Erosion" (plain), "With Bedrock"
  (automatic: largest drop 31.8 m against at most 32.4 m of soil, 481.7 m without; 26,127
  input pixels steeper than 50° stay above 48° against 8,653 without), "With Floor" (Bedrock
  10 m below the input: largest drop 10.0 m) and "With Outlets" (the ground below 1000 m
  painted as outlets: the mean change there is +2.1 m against +229 m of lake sediment
  without). Goldens `tests/golden/hydraulic_bedrock/height` and
  `tests/golden/hydraulic_outlets/height` (+ hillshades), centre crops at S.

### Tectonic uplift (HL4)

Paint where the land rises; the ridges and valleys come out of the solve. The solve is the
implicit stream-power equation with uplift of Braun and Willett (2013, Geomorphology 180-181,
with `n = 1`), the uplift-driven terrain idea of Cordonnier et al. (2016, Computer
Graphics Forum 35(2)) and Schott et al. (2023, ACM TOG 42(5)):

    h_i' = (h_i + U dt + F h_r') / (1 + F),   F = K dt A^m / d

- **How**: every solve step first raises each cell by `U dt` = Uplift input x Uplift rate x
  Duration / (number of solve steps of all levels), then routes, erodes and deposits as
  before. The mask is area-averaged onto each level of the solve. The outlets (the map edge,
  the sea and the painted outlets) are the base level: they do not rise. The bedrock floor
  (HR9) stays where it was: the uplifted ground above it is erodible.
- **Steady state**: with uniform uplift each cell settles where `U dt = F (h_i - h_r)`, the
  slope-area relation `S = (U / K)^(1/n) A^(-m/n)` with `K = K dt / dt`. Steep, narrow
  ridges come from fast uplift or weak erosion; raise Erosion to keep the mountains lower.
- **Masks**: Wear, Deposit, Preserve volume and the deposit detail of the tile phase measure
  the change against the input plus the uplift, so the uplift is not a deposit. The statistic
  `uplift_m3` reports the uplifted volume; `volume_delta` still is output minus input.
- **Model time**: Duration only sets the uplift per step; the erosion per step stays
  `K dt` = 0.015 x Erosion, and the creep keeps its own 10,000 years per step.
- **Old projects**: without the Uplift input (any rate and duration), and with the input but
  rate 0, every result is the same bits as before (goldens unchanged, `impl_version` stays 2).
- **Checks**: on a 48 x 48 catchment under uniform uplift (1500 steps, `stream::tests`) the
  median slope of every drainage-area class (1 to 256 cells) lies within 0.01 % of the
  relation, the fitted exponent of `ln S` over `ln A` is -0.5000, and 2114 of 2116 cells are
  within 5 % (two divide cells alternate between two Rho8 receivers of nearly equal slope and
  cycle around the relation, within 10 %); a painted ridge rises over two levels; 1 and 4
  threads give the same bits, also in the tile phase 4x above S (`tests/nodes.rs`); the pack
  conformance (rules 1 to 11, 3b included) connects every optional input, so the Uplift input
  too.
- **Fixture and golden**: `tests/fixtures/m3/HL4.terrane`: a low rolling plain (114 to
  149 m) and a ridge-shaped uplift mask ("Ridge", a band of one-octave ridged noise standing
  in for a painted mask), at S = 1024 with 80 iterations at erosion 2.5, without ("Hydraulic
  Erosion") and with uplift 1 mm per year for 1 million years ("With Uplift"). Under the full
  mask the land rises by 917 m on average (323 to 1000 m: valleys cut into it), the plain away
  from the mask changes by a median of 0.7 m, and dendritic valleys run off both flanks of the
  range. Golden `tests/golden/hydraulic_uplift/height` (+ hillshade), a centre crop at S.

### Random receivers per iteration (HL5)

Single-receiver routing sends all water of a cell to one neighbour, so a river on an even slope
runs in long straight lines along the eight grid directions. With **Routing** set to **Random
per iteration** every step of the solve draws a new random receiver for each cell, after
Schott, Paris, Fournier, Guerin and Galin (2023, ACM TOG 42(5), "Large-scale terrain
authoring through interactive erosion simulation"):

- **How**: each step floods the heights as before; then every cell with lower neighbours on
  the filled surface takes one of them at random, neighbour `k` with the probability
  `w_k / sum w`, `w_k = tan_k^p L_k` (the multiple-flow weights of Freeman 1991 with the
  contour lengths `L` of Quinn et al. 1991, `p` = 1.1). Flat cells and outlets keep their
  receiver. Each choice is independent of the water arriving at the cell, so the expected
  drainage area of a step is exactly the multiple-flow (MFD) accumulation: over the steps the
  valleys follow MFD routing, while each single step is still a tree for the implicit
  stream-power and deposition passes.
- **Levels and stable structure**: the last step of every level routes as Single receiver
  (Rho8 at the base level, inherited receivers above), so the network handed to the finer
  levels and to the outputs keeps the stable structure of plan 2.5 (the same main drainage at
  S = 1024 and 4096). On the finer levels the random choice stays inside the corridor of the
  inherited routing (the cell's own parent cell and that cell's receiver); free choices there
  cut channels across the parent network, which the inherited routing of the last step then
  reads as lakes (seen in a first version: large dark areas in the Flow output).
- **Random numbers**: a hash of the node seed, the level, the step and the world cell of the
  level's lattice (which refines the base-level world cell), so they do not depend on the
  prepare region, the tile or the thread count. The random number is per level cell, not per
  base-level cell: one number for a whole 8 x 8 block would make the choices of the block
  correlated.
- **Old projects**: Single receiver is the default and runs no new code: the old goldens pass
  unchanged; `impl_version` stays 2.
- **Checks** (`stream::tests`, `tests/nodes.rs`): on a cone (31 px) the mean drainage area of
  32,000 random draws is within 2.5 % of the MFD accumulation in every cell (the error falls
  like `1 / sqrt(draws)`: 9.1 % at 4000 on a 41 px cone); on a tilted bumpy plane the straight
  runs of the channels shrink (one level: mean 2.38 to 2.14 cells, runs of 8 cells or more
  27 to 14; four levels: mean 3.20 to 3.01, runs of 4 or more 28 % to 26 %); 1 and 4 threads
  give the same bits (solve and tile phase 4x above S); rules 2, 3a and 3b (tiled = whole)
  pass with Random per iteration as the default.
- **Fixture**: `tests/fixtures/m3/HL5.terrane`: ridged mountains (as in the N11 checks) at
  S = 1024 with 60 iterations at erosion 2, with Single receiver ("Hydraulic Erosion") and with
  Random per iteration ("Random Receivers"). The difference is subtle: Rho8 already breaks most
  grid-aligned runs, and the random steps mostly soften the long straight grooves (fewer
  parallel diagonal cuts, a little more winding channels); the network is the same.

### Droplets with discharge and momentum maps (HL23)

With **Droplet flow** set to **Discharge and momentum**, the droplet step of the tile phase
(1x level, above S) keeps two maps over its rounds: a **discharge map** (the water that passed
each pixel) and a **momentum map** (the mean direction of that water). The method follows the
particle hydrology of Nicholas McDonald's articles (2020 and 2023), as generally published:
particles couple to the persistent mean flow, so rivers form, widen and meander. The articles
(nickmcd.me) were not reachable while this was built and soillib was not read; the details
below are our own design.

- **How the maps act on a droplet** (`droplets::run_rivers`): with the discharge share `q`
  (0..1) at the droplet, its inertia rises from 0.3 to 0.7 (rivers lose less of their
  direction), the mean flow pushes it on when it moves the same way (transfer 0.5), its
  capacity is `1 + 2 q` times higher, and its brush radius grows from 2.5 to 5 pixels (channel
  width grows with the discharge, the hydraulic geometry of Leopold and Maddock 1953). At the
  end of its short path a droplet leaves only `1 - q` of its load: a river carries the rest on
  downstream (that share leaves the tile phase, so the option does not keep the volume).
- **Where the maps start**: a tile sees only a short part of a long river, and a droplet walks
  only 12 pixels. So the maps start from the solve: the share is the Flow mask of the solve and
  the momentum its flow direction times the share. The droplets add their own share,
  `q = 1 - (1 - q_seed)(1 - q_own)`, with `q_own = W / (W + 4)` for the remembered droplet
  water `W`.
- **Rounds** (Jacobi): all droplets of a round read the surface and the maps of the round
  before. After the round the maps take half of the round's own water and direction
  (`W = W + 0.5 (W_round - W)`). Every sum is added in the fixed block order, so the result
  has the same bits for every thread count and every tile.
- **Halo**: a result depends on droplets up to `rounds x 2 x (2 x 12 + 4 + 2 x 5) + 2` pixels
  away (two passes per round, the widest brush). The tile phase halo is 170, 246, 322, 398 and
  474 px for 1 to 5 rounds; River rounds stops at 5, the most rounds whose halo stays within
  the evaluator's 512 px halo bound (6 rounds would need 550 px). A test checks both sides,
  and rules 2, 3a and 3b (tiled = whole) pass at 5 rounds.
- **Old projects**: Independent is the default and runs the old code: the old goldens pass
  unchanged; `impl_version` stays 2.
- **Checks** (`droplets::tests`, `tests/nodes.rs`): on a test valley whose seed discharge
  grows downstream, the bed cut into the floor is 7.8 px wide upstream and 15.7 px downstream
  (Independent droplets: 3.2 and 3.8 px); 1 and 4 threads give the same bits; a tile with
  exactly the halo of 5 rounds gives the bits of the whole.
- **Fixture and golden**: `tests/fixtures/m5/HL23.terrane`: ridged mountains (as in the N11
  checks) at S = 256 with 40 iterations at erosion 2 and Droplets 1, with Independent droplets
  ("Hydraulic Erosion") and with Discharge and momentum ("Rivers"), looked at 4x finer than S.
  Golden `tests/golden/hydraulic_rivers/height` (+ hillshade), a 256 px centre crop. Measured
  bed width (pixels cut at least 0.25 m below the node without droplets, across the flow
  direction, per Flow mask bin):

  | Flow mask | 0.2 to 0.4 | 0.4 to 0.6 | 0.6 to 0.8 | 0.8 to 1 |
  |---|---:|---:|---:|---:|
  | Discharge and momentum | 19.7 px | 21.7 px | 25.2 px | 25.5 px |
  | Independent | 9.8 px | 10.8 px | 13.7 px | 16.1 px |

  The beds widen downstream with both options (the valley floors of the solve widen too); with
  Discharge and momentum they are about twice as wide and the droplets cut a connected
  network of river beds into the slopes.

### Hillslope creep (HR4)

A second slope law between the channels: the nonlinear creep law of Roering, Kirchner and
Dietrich (1999, Water Resources Research 35(3)) and Roering et al. (2001, Geology 29(2)). The
soil flux per unit width is

    q = K S / (1 - (S / Sc)^2),   S / Sc capped at 0.99

On gentle ground the flux is proportional to the slope, so hilltops become convex (rounded);
toward the critical slope `Sc` the flux grows very fast, so hillsides steepen toward `Sc` and
stay straight. It is not Debris Settle: there the flux falls on steep ground, the opposite law.

- **Where**: in every solve step at every level, after the stream power and the deposition,
  on the cells whose drainage area is below **Channel area** (hillslopes). A face between a
  hillslope cell and a channel cell carries soil into the channel; channels do not creep among
  themselves. The sea and the map edge are outlets: they keep their height and take what
  creeps into them (statistic `creep_exported_m3`). The area mask scales the creep.
- **How**: explicit steps in flux form on the faces of the pixel grid, so the volume is kept
  except at the outlets (f64 sums: the volume change equals the export within 1e-9). The face
  gradient uses the difference across the face and the mean cross difference of its two
  cells. Each face moves `c (h_i - h_j)` with `c = min(K dt / px^2 / (1 - r^2), 1/8)`: the
  cap keeps every step stable and free of new highs and lows for any data. All faces of a step
  use the heights before the step, so the result does not depend on the thread count or the
  tiling.
- **Steps**: per solve step `n = min(32, ceil(K * 10000 / (px^2 * 0.02)))` equal steps, from
  `K` and the pixel size only. When 32 steps are too few (strong creep on small pixels), the
  node warns "the creep is too strong for this pixel size and runs slower than asked": the
  creep then saturates.
- **Checks**: a 1D hillslope under steady base-level lowering reaches the analytic steady
  profile of Roering 1999 (within 0.02 % of the relief, slopes below `Sc`); the volume change
  equals the export; 1 and 4 threads give the same bits; rule 3b of the harness passes with
  creep on; with Creep 0 every result is the same bits as before (the goldens are unchanged).
- **Fixture and golden**: `tests/fixtures/m25/HR4.terrane` (700 m ridged mountains with
  rolling hills, 80 iterations at erosion 2.5, with and without creep 0.003 at 35°) and the
  golden `tests/golden/hydraulic_creep/height` (+ hillshade): rounded ridges and spurs between
  the valleys; the hatched grooves of the plain solve on the filled plains mostly disappear.
- **Choosing K**: the creep moves soil over about `sqrt(K * 10000 * steps of the solve)`
  metres. On the default 16 km world at S = 1024, 0.002 to 0.01 gives rounded hills between
  the valleys; much more smooths everything. Creep is a law of soil-mantled hills: on input
  much steeper than the critical slope (high ridged mountains) even a small K smooths whole
  mountain sides, because every slope above `Sc` creeps at the capped (fast) rate. Raise the
  critical slope there, or keep the creep for hills.

<!-- guide-tips -->
Tips:

- Use it after the large landforms and before surface detail.
- Connect Height to Thermal Erosion next.
- Connect Flow to Flow of Palette Map to color the stream beds.
- More Iterations give deeper valleys, but the node takes more time.
<!-- /guide-tips -->

## Thermal Erosion

<!-- example: erosion.thermal_erosion -->
![Thermal Erosion example](examples/erosion.thermal_erosion.png)

*Example (`assets/examples/erosion.thermal_erosion.terrane`): Steep slopes crumble towards the talus angle of 33 degrees.*
<!-- /example -->

Steep rock breaks into debris that slides down until it rests at the talus angle. Rock and
debris are kept as two layers in integer quanta of 1/65536 m, so no material is lost or made
(except where the removal mask takes debris away; that amount is counted).

- **Iterations** (Solve): all of them run in `prepare` at S.
- **Talus angle** (Solve): steepest slope of the debris.
- **Detail steps** (Detail): steps at each finer level above S (pyramid 1/4, 1/2, 1 of the
  request, `align_px` 4). 0 adds no detail.
- **Mode** (Solve): Talus: steep rock weathers slowly into debris. Collapse: the whole excess
  falls at once. Only rock that stands out of its own debris weathers: rock buried under
  debris is protected.
- **Erode bedrock** (Solve): off: only the debris input moves.
- **Weathering**, **Rate** (Solve): how fast steep rock turns into debris (Talus mode) and the
  share of the extra slope that moves per step.
- **Anisotropy**, **Direction** (Direction): how much the material prefers one direction
  (degrees clockwise from north).
- **Removal rate** (Solve): share of the debris taken away per step where the removal mask
  is full.
- **Mask depth** (Masks), **Simulation resolution**.

Inputs: height; optional debris (height: loose depth at the start), area and removal (masks),
masks. Outputs: height, debris (depth), wear mask, soil_flow, and the mask set with `debris`
and `debris_depth`. The parameter ids are stable; `impl_version` rises with any change of the
result (GP4b).

<!-- guide-tips -->
Tips:

- Use it after Hydraulic Erosion.
- Talus angle sets the steepest slope that loose rock can stay on.
- Connect a mask to Area to erode one area only, for example steep ground from Slope.
<!-- /guide-tips -->

## Talus Apron

<!-- example: erosion.talus_apron -->
![Talus Apron example](examples/erosion.talus_apron.png)

*Example (`assets/examples/erosion.talus_apron.terrane`): Debris aprons at the foot of the cliffs of a tableland.*
<!-- /example -->

Cliffs steeper than the cliff angle shed debris that builds aprons at the talus angle below
them. Gentler rock does not change.

- **Iterations**, **Cliff angle**, **Talus angle**, **Detail steps**, **Weathering**,
  **Mask depth**, **Simulation resolution** as for Thermal Erosion.

Inputs: height, optional area and masks. Outputs: height, debris, masks.

<!-- guide-tips -->
Tips:

- Use it after a node that makes cliffs, such as Cliff Boost or Rock Layers.
- Cliff angle sets which slopes shed debris.
- Use the Debris output to color the scree.
<!-- /guide-tips -->

## Debris Settle

<!-- example: erosion.debris_settle -->
![Debris Settle example](examples/erosion.debris_settle.png)

*Example (`assets/examples/erosion.debris_settle.terrane`): Loose debris rolls down and settles at the foot of the slopes.*
<!-- /example -->

Water droplets wash loose material down the slopes and drop it where they slow. The rock below
does not change, and the material is kept (only droplets that leave the work region lose their
load, which happens only in the halo).

- **Loose depth**: depth of loose material everywhere when the loose input is not connected.
- **Spacing**: mean distance between droplet starts in pixels.
- **Steps** (4..32), **Rounds** (1..3): how far a droplet runs and how many rounds see the
  result of the round before.
- **Pickup**, **Drop**, **Inertia**, **Seed**.

Inputs: height, optional loose (height: loose depth, for example Thermal Erosion's debris).
Outputs: height, debris (loose depth after), soil_flow.

<!-- guide-tips -->
Tips:

- Connect Debris of Thermal Erosion to Loose.
- Water moves only the loose material, and the rock below does not change.
- Use Soil flow to color the paths of the water drops.
<!-- /guide-tips -->

## Cut Deepen

<!-- example: erosion.cut_deepen -->
![Cut Deepen example](examples/erosion.cut_deepen.png)

*Example (`assets/examples/erosion.cut_deepen.terrane`): Cuts the stream channels deeper into the ridges.*
<!-- /example -->

Running water cuts down without depositing, and the walls collapse back to the wall angle:
canyons and gullies.

- **Iterations**, **Erosion** (default 1.5), **Wall angle**, **Channel area**, **Incision**,
  **Mask depth**, **Seed**, **Simulation resolution**.

Inputs: height, optional hardness, rain, area, masks. Outputs: height, wear, flow, masks.

<!-- guide-tips -->
Tips:

- Use it to make canyons and gorges.
- Use it after the large shapes.
- Wall angle sets the steepest angle of the canyon walls.
<!-- /guide-tips -->

## Rill Lines

<!-- example: erosion.rill_lines -->
![Rill Lines example](examples/erosion.rill_lines.png)

*Example (`assets/examples/erosion.rill_lines.terrane`): Fine rills run down every slope.*
<!-- /example -->

Water droplets cut thin rills down the slopes. Nothing is deposited. Large pixels give deeper
rills, so a preview and a build can differ.

- **Strength**: how deep the rills cut. Above 1, only the largest possible depth grows, so gentle
  ground changes little.
- **Spacing**, **Steps** (4..32), **Rounds** (1..3), **Inertia**, **Seed**.

Outputs: height, `mask` (droplet path density), `flow_dir`.

<!-- guide-tips -->
Tips:

- Use it on smooth slopes to add thin rills.
- Use it after Hydraulic Erosion for fine detail.
- Use the Rill mask to color the rills.
<!-- /guide-tips -->

## Droplets

All droplet steps share one kernel (`droplets.rs`, after Beyer 2015). A droplet starts in a
world cell chosen by hash (about one per Spacing² cells), follows the bilinear gradient with
inertia, picks up material while it is faster than its load and drops it where it slows down
or climbs. It works over a soft brush (radius 2.5 pixels in Hydraulic Erosion, 2 in Debris
Settle, 1.5 in Rill Lines) and never cuts a pixel below the point it moves to. All droplets of a
round read the same surface, so a round runs twice: the first pass finds how much every pixel
would get, and the second pass limits a pixel's deposit to its lowest neighbour (plus 0.03 pixel
sizes) and its cut to half the way down to it; a droplet keeps what a pixel does not take. This
review of the droplet softness removed the pits, single-pixel mounds and pillars the plain
bilinear version made.

## Speed

One thread, release build, ridged noise source, measured on the 4-core development machine
(`cargo test -p terrane-pack-erosion --release --test speed -- --ignored --nocapture`).
The Global nodes have no per-pixel guideline (rule 11 does not apply to them).

| Node | prepare + result at S = 512 | at S = 1024 | tile phase 4x above S |
|---|---:|---:|---:|
| Hydraulic Erosion | 9.3 µs/px | 5.4 µs/px | 9.5 µs/px |
| Thermal Erosion (80 iterations) | 8.7 µs/px | 9.2 µs/px | 1.4 µs/px |
| Talus Apron (100 iterations) | 8.2 µs/px | 9.4 µs/px | 1.2 µs/px |
| Cut Deepen | 9.0 µs/px | 5.2 µs/px | 2.0 µs/px |

"prepare + result at S" is per pixel of S (1024 x 1024 at S = 1024 takes about 5.6 s on one
thread for Hydraulic Erosion); at S = 1024 the stream solve runs most iterations on the
512 base level, so it is cheaper per pixel. The tile phase is per requested pixel of a
256 x 256 request including its halo (Hydraulic Erosion: about 160 px of halo for the
incision, droplet and relaxation steps). Thermal Erosion grows linearly with Iterations.

| Node | 512 x 512 request at 16 m |
|---|---:|
| Debris Settle (defaults) | 16 µs/px |
| Rill Lines (defaults) | 22 µs/px |

The droplet nodes are the slowest per pixel: their halo is large (about 230 px for Debris
Settle) and every round runs twice (see Droplets). The times include the ridged noise source
on the halo region. Several threads divide these times nearly by the thread count.

Hillslope creep (HR4) costs about 35 ns per cell and creep step on one thread (release), on
top of the solve: on the HR4 fixture (S = 1024, 80 iterations) creep 0.003 adds about 6 s
(about 6 µs per pixel of S; the node takes about 16 s without creep, one thread, including the
noise sources), creep 0.3 (32 steps per solve step, saturated) adds about 45 s. Creep 0 costs
nothing.

Bedrock floor and outlets (HR9) add per-pixel work only: one clamp per cell and step, the
automatic bedrock (a 3 x 3 slope per cell and level), and the relaxation and creep run one
step at a time with a weight per cell. On the HR9 fixture (S = 1024, 80 iterations, one
thread, release CLI, machine shared with another agent at load 7): plain 16.0 s, automatic
bedrock 15.0 s, bedrock input 12.6 s, outlets 18.0 s for the whole 1024 x 1024 world (about
12 to 17 µs per pixel of S including the noise sources). The differences come from the solve
itself (a floor shortens the cuts and the routing work; more outlets change the flood), not
from the floor: the clamp costs well under 1 % of a step. At 2048 px (tile phase 2x above S,
4 threads): plain 22.3 s, automatic 20.3 s, input 15.8 s. None costs nothing.

Tectonic uplift (HL4) adds one addition per cell and step: on the HL4 fixture (S = 1024, 80
iterations, one thread, release CLI, load 5) "Hydraulic Erosion" 22.7 s and "With Uplift"
21.8 s for the whole world including the noise sources; peak memory 258 MB (4 threads). No
Uplift input costs nothing.

Random receivers (HL5) add a random draw per cell and step (one hash and up to eight
powers): on the HL5 fixture (S = 1024, 60 iterations, whole 1024 world including the noise
source, one thread, release CLI, load 2 to 4 from other agents) "Hydraulic Erosion" 11.5 s
and "Random Receivers" 20.1 s, peak memory 216 and 219 MB. Single receiver costs nothing.

## Limits

- Rivers that cross a plain that a lake filled with sediment follow the flat routing of the
  flood and can cut straight diagonal grooves; on the fixture they are faint.
- Big closed basins stay lakes for many iterations; their area shows no flow.
- The tile phase rebuilds its local pyramid from the state at S and its own input (it does not
  read the engine's parent level, which has no halo).
- In the tile phase the mass of Thermal Erosion is exact only inside the integer kernel; the
  change at S is carried to the finer levels by interpolation.
- Hillslope creep runs only in the solve at S: the tile phase above S carries its change but
  adds no creep of its own. The creep's model time (10,000 years per solve step) is a fixed
  convention, not tied to the Erosion strength. At most 32 creep steps per solve step: strong
  creep on small pixels saturates (with a warning). Slopes steeper than the critical slope that
  the channels cut faster than the creep can carry stay steeper (the talus relaxation still
  limits them). On the lake plains the flat routing still leaves a few straight-edged rims.
- Bedrock floor (HR9): a floor keeps closed basins closed (rivers cannot cut through a rim
  below the floor), so lakes stay and fill with sediment; their flat plains show the straight
  diagonal grooves of the flat routing named above (the fixture shows them in the same places
  as the plain node). The clamp after a relaxation or creep step adds a little volume. The
  floor of the automatic mode follows the input's slope at each resolution, so it is a little
  different at S and above S. Outlet cells do not erode; a little sediment can settle on them.
- Tectonic uplift (HL4): the uplift runs only in the solve at S; the tile phase above S
  carries its change. Outlets (edge, sea, painted) do not rise, so uplift painted over the sea
  keeps the sea floor in place. A range much narrower than its height steepens to the talus
  angle on its flanks (the relaxation limits it). The two time scales (Duration for the
  uplift, 10,000 years per step for the creep) are independent. A few divide cells cycle
  between two receivers instead of settling (see Checks).
- Random receivers (HL5): the effect is modest after Rho8 routing and limited to the solve at
  S; the finer levels choose only inside the inherited corridor. The flat routing of lake
  plains is unchanged, so its straight diagonal grooves stay. The random steps cost about
  75 % more time on the fixture (8.6 s of 20.1 s at S = 1024, one thread).
- Droplets with discharge and momentum maps (HL23): the maps live only inside one request
  (with its halo) and start from the solve's flow; droplets walk only 12 pixels, so the rivers
  of the option widen and bend the channels of the solve but do not cut new long valleys, and
  meanders stay small. Sediment fills closed hollows faster than with Independent droplets
  (lakes of the detail level fill up to their rim). The share of the load that rivers carry on
  downstream leaves the tile phase, so the volume is not kept. River rounds is at most 5 (halo
  bound).
- Debris Settle and Rill Lines are detail nodes: their result belongs to the request
  resolution, and above 64 m per pixel they pass the height through.
