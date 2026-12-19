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
- **Mask depth** (Masks): wear or deposit depth that gives a full mask.
- **Seed**, **Simulation resolution**.

Inputs: height; optional hardness (mask, hard rock wears 5 times slower at 1), rain (mask,
weights the drainage area), area (mask, where erosion acts), loose (height: depth of loose
material, which wears up to 3 times faster), masks (passed through). Outputs: the eroded height;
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
   level, followed by 8 steps of slope relaxation per level.
2. Tile phase above S on a local pyramid at 4x and 1x the request pixel size: input plus the
   change at S (sampled with a cubic B-spline); deposits fill the fine hollows first and
   bury the detail as they thicken; channel beds keep no re-added detail (the 16x golden shows
   smooth river beds); 8 steps of guided incision along the routing; droplets with a soft
   brush (1x only); 8 steps of slope relaxation.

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

## Limits

- Rivers that cross a plain that a lake filled with sediment follow the flat routing of the
  flood and can cut straight diagonal grooves; on the fixture they are faint.
- Big closed basins stay lakes for many iterations; their area shows no flow.
- The tile phase rebuilds its local pyramid from the state at S and its own input (it does not
  read the engine's parent level, which has no halo).
- In the tile phase the mass of Thermal Erosion is exact only inside the integer kernel; the
  change at S is carried to the finer levels by interpolation.
- Debris Settle and Rill Lines are detail nodes: their result belongs to the request
  resolution, and above 64 m per pixel they pass the height through.
