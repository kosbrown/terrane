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
- **Preserve volume** (Solve): scales every deposit so the total deposit equals the total wear
  (within 1e-4 over the simulated area). Off: what leaves the map is lost; the change of volume
  is reported as the statistic `volume_delta` (m³).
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
- **Mask depth** (Masks): wear or deposit depth that gives a full mask.
- **Seed**, **Simulation resolution**.

Inputs: height; optional hardness (mask, hard rock wears 5 times slower at 1), rain (mask,
weights the drainage area), area (mask, where erosion acts), loose (height: depth of loose
material, which wears up to 3 times faster), bedrock (height: the floor of the Input mode),
outlets (mask: cells above 0.5 are outlets where water and sediment leave the map, like the
map edge and the sea), masks (passed through). Outputs: the eroded height;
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

## Thermal Erosion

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

## Talus Apron

Cliffs steeper than the cliff angle shed debris that builds aprons at the talus angle below
them. Gentler rock does not change.

- **Iterations**, **Cliff angle**, **Talus angle**, **Detail steps**, **Weathering**,
  **Mask depth**, **Simulation resolution** as for Thermal Erosion.

Inputs: height, optional area and masks. Outputs: height, debris, masks.

## Debris Settle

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

## Cut Deepen

Running water cuts down without depositing, and the walls collapse back to the wall angle:
canyons and gullies.

- **Iterations**, **Erosion** (default 1.5), **Wall angle**, **Channel area**, **Incision**,
  **Mask depth**, **Seed**, **Simulation resolution**.

Inputs: height, optional hardness, rain, area, masks. Outputs: height, wear, flow, masks.

## Rill Lines

Water droplets cut thin rills down the slopes. Nothing is deposited.

- **Strength**, **Spacing**, **Steps** (4..32), **Rounds** (1..3), **Inertia**, **Seed**.

Outputs: height, `mask` (droplet path density), `flow_dir`.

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
- Debris Settle and Rill Lines are detail nodes: their result belongs to the request
  resolution, and above 64 m per pixel they pass the height through.
