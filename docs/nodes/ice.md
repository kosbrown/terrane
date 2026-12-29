# Pack ice (N14)

Glaciers, glacial valleys and pack ice: ice that grows above the snow line and flows down
the valleys, ice that carves V-shaped valleys into U-shaped troughs, and floes on open water.

This is a reduced first version (plan decision 20). What is left out is listed under
**Limits** for each node.

**Where it runs.** Everything runs on the CPU. Results do not depend on the thread count or
on the tiling (tiles equal the whole result).

| Node | Type id | Locality | Outputs |
|---|---|---|---|
| Ice Flow | `ice.ice_flow` | Global {256, 256, 512} | height, ice_depth, ice, speed, crevasses, masks |
| Ice Carve | `ice.ice_carve` | Global {256, 256, 512} | height, wear, flow_depth, coverage, deposit, masks |
| Pack Ice | `ice.pack_ice` | Pointwise | height, ice, ice_depth, plate_id, masks |

Ice Flow and Ice Carve simulate at the simulation resolution S (`sim_res`, default 256
pixels across the world, at most 512 and at most the context resolution) over the world plus
a 5 % margin. Finer requests run a tile phase that adds detail above S.

## Ice Flow

<!-- example: ice.ice_flow -->
![Ice Flow example](examples/ice.ice_flow.png)

*Example (`assets/examples/ice.ice_flow.terrane`): Ice above 1200 m flows down the valleys; shown is where ice lies.*
<!-- /example -->

Grows glaciers on the terrain and lets them flow. Ice builds up above the equilibrium line,
flows downhill and melts below the line. The result is the terrain with the ice on top.

- **Equilibrium line** (Climate): height where the glacier gains as much ice as it loses.
  Above it, ice builds up.
- **Balance gradient** (Climate): metres of ice gained or lost per year for every 100 m
  above or below the line.
- **Max accumulation** (Climate): most ice that builds up per year, high above the line.
- **Years** (Climate): how long the glaciers grow and flow. Big glaciers need several
  hundred years.
- **Ice softness** (Flow): how easily the ice deforms; 1 is ice at melting point. Softer ice
  gives thinner, longer glaciers.
- **Sliding** (Flow): speed of sliding on the bed, as a share of the speed of the ice
  surface from deformation.
- **Crevasse strain**, **Crevasse spacing**, **Crevasse depth**, **Seed** (Crevasses): where
  the ice stretches faster than the strain per year, it cracks. Cracks are spaced and cut as
  deep as set. The seed changes the pattern.
- **Mask depth** (Masks): ice thickness that gives a full ice mask.
- **Simulation resolution**.

Inputs: height (the bed); optional accumulation (mask: where snow collects; scales the ice
gained above the line), masks (passed through). Outputs: bed plus ice; `ice_depth` (m); `ice`
(mask); `speed` (surface speed, m per year); `crevasses` (mask); the mask set with `ice` and
`ice_depth` added.

How it is computed (plan 3.14):

1. `prepare` at S: the shallow ice approximation (Hutter 1983) with Glen's law, n = 3, and
   sliding. The diffusivity `D = 2 A (rho g)^3 (1/5 + f/4) H^5 |grad s|^2` is found on the cell
   corners (Mahaffy 1976); fluxes between cells use it; a limiter keeps the ice thickness from
   going below zero. The mass balance is `gradient * (s - ELA)`, at most `max_accumulation`
   and at least -12 m per year, scaled by the accumulation map. No snow stays on ground
   steeper than about 25 to 40 degrees.
2. Time steps are local: each cell steps with its own stable step (at most 0.25 years),
   found from the largest diffusivity around it. The steady state is right (the balance
   equals the flux divergence); the transient is not exact and mass is not kept exactly.
   (The solver itself also has a global time step, which the Halfar test below uses.)
3. From the final ice: surface velocity, sliding speed, and the largest extensional strain
   rate with its axis.
4. Tile phase (pointwise, no halo): the ice surface at S is upsampled with a cubic B-spline
   and laid over the fine bed, so fine hollows fill and fine knobs stick through thin ice.
   The ice fades out over its last metres at the margin. Crevasses: where the strain rate
   passes the threshold, stripes across the axis of extension (sparse Gabor kernels on a
   world lattice) are cut into the ice surface. They fade out when the spacing is less than
   about 4 pixels.

Check: the Halfar similarity solution (Halfar 1981; Bueler et al. 2005, test B: a dome
3600 m thick and 750 km wide, run for 10 000 years) is matched within 0.03 % at the centre
and 0.06 % on average (`src/sia.rs`, test `halfar_dome_within_five_percent`).

Speed: see the table at the end.

Limits:

- The shallow ice approximation has no drag from the valley sides and no longitudinal
  stress. Speeds peak in the middle of valleys; steep icefalls are too fast.
- Local time steps: the glaciers reach the right steady state, but how fast they grow is
  only roughly right, and ice is not conserved exactly.
- No ice temperature, no subglacial water, no isostasy, no calving.
- The structure of the ice comes from S (at most 512 pixels across the world). Small
  glaciers narrower than a few S cells are coarse.

<!-- guide-tips -->
Tips:

- Set Equilibrium line below the peaks to grow glaciers.
- Use the Ice mask and Ice depth to color the ice.
- The Crevasses mask shows where the ice breaks open.
<!-- /guide-tips -->

<!-- guide-page -->
how: Snow becomes ice above the Equilibrium line. The ice moves down the valleys and melts below the line. The node lets this go on for some hundred years and then shows the ice.
effect ela: A lower value makes much more ice, and it fills the valleys. A higher value leaves small glaciers near the tops.
effect balance_gradient: A higher value makes more ice above the line and melts more below it. A low value makes thin ice.
effect max_accumulation: A higher value makes thicker ice on the high ground. A low value makes thin ice and leaves more rock free.
effect years: More years make thicker ice that goes farther down. With 50 years you see only thin ice. More years also take more time.
effect softness: A higher value makes the ice faster and thinner. A low value makes slow, thick ice that covers more ground.
effect sliding: A higher value makes the ice faster and a little thinner. The change is small.
effect crevasse_strain: Only the cracks change. A low value makes more cracks. A high value leaves only a few.
effect crevasse_spacing: The distance between the cracks. You see cracks only when this value is larger than about 4 pixels. Use a higher value on a large world.
effect crevasse_depth: A higher value makes deeper cracks in the ice. 0 leaves the ice smooth. The Crevasses mask does not change.
effect seed: Moves the cracks to other places. The ice stays the same.
effect mask_depth: Changes only the Ice mask. A higher value shows only the thick ice as white.
effect sim_res: Changes the result much. A low value makes thick, wide ice. A higher value makes thinner ice in narrow valleys and takes more time. 0 uses the setting of the build.
port height: Mountains with valleys.
port accumulation: Where snow becomes ice. Dark areas make less ice.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the ice on it.
port ice_depth: The thickness of the ice in metres.
port ice: White where the ice is thick.
port speed: The speed of the ice in metres for each year. It is highest on steep ground.
port crevasses: White where the ice has cracks. It is black when the cracks are too small for the pixels.
port masks: The mask set with the ice mask and the ice depth.
when: Use it to put glaciers into high valleys. Use it after Ice Carve, because the ice then lies in valleys that fit. Use the Ice mask for the color.
not: Do not use it for a thin white cover: Snow Cover does that. Do not use it when all ground is below the Equilibrium line, because then no ice grows.
similar ice.ice_carve: Cuts the valleys, and leaves no ice.
similar aeolian.snow_cover: Puts thin snow on the high ground.
similar ice.pack_ice: Puts ice plates on water.
look: Smooth ice fills the high valleys. The sharp tops stand above it.
try ela: 500
try years: 50
<!-- /guide-page -->

## Ice Carve

<!-- example: ice.ice_carve -->
![Ice Carve example](examples/ice.ice_carve.png)

*Example (`assets/examples/ice.ice_carve.terrane`): Glaciers carve U-shaped valleys into the ridges.*
<!-- /example -->

Carves glacial valleys. Ice grows and flows in rounds (epochs); after each round the ice
cuts the rock where it slides. V-shaped valleys become wide U-shaped troughs, with moraines
around the ice.

- **Epochs** (Glaciation): rounds of ice flow and erosion. More rounds cut deeper, wider
  valleys.
- **Years** (Glaciation): how long the ice flows in each round before the rock is cut.
- **Coverage** (Glaciation): share of the terrain above the equilibrium line, where ice
  builds up.
- **Flow depth** (Glaciation): typical ice thickness. Thicker ice fills wider valleys. Ice
  much thinner than the valleys are deep only cuts a notch in their floors.
- **Downcutting** (Erosion): metres of rock cut in one round under thick ice that slides at
  the glacier's typical speed. Faster ice cuts more.
- **Rock hardness** (Erosion): harder rock is cut more slowly. The hardness input makes rock
  up to 4 times harder.
- **Widen** (Erosion): makes the ice slide as one block over about this width, so valleys
  get wide, flat floors.
- **Moraine** (Erosion): share of the cut rock laid down as moraines around the ice, mostly at
  the snouts.
- **Polish** (Erosion): how much of the fine roughness the ice grinds away where it cut the
  rock.
- **Mask depth** (Masks): depth of cut rock, of moraine or of ice that gives a full mask.
- **Simulation resolution**.

Inputs: height; optional hardness (mask), accumulation (mask), masks. Outputs: the carved
height; `wear` (mask of the cut depth); `flow_depth` (ice thickness of the last round, m);
`coverage` (ice mask of the last round); `deposit` (moraine mask); the mask set with `ice`,
`ice_depth`, `wear` and `deposit` added.

How it is computed (plan 3.14):

1. `prepare` at S: the equilibrium line is put at the height above which the share
   `coverage` of the terrain lies. The ice is made stiffer or softer so it is about
   `flow_depth` thick (temperate ice is about 150 m).
2. Each epoch: the Ice Flow kernel runs for `years` (sliding 1.0, continuing from the ice of
   the round before). Then the rock is cut:
   - The sliding speed is averaged inside the ice over `widen` (thickness weighted). This
     stands in for the side drag the shallow ice model lacks: the ice slides as a plug.
   - The cut is `downcutting * u / u_ref / hardness * p(d) * (0.3 + wall)`. `u_ref` is the
     thickness-weighted mean sliding speed, so the cut does not depend on the ice stiffness
     (`u / u_ref` is capped at 2). `p(d)` grows with the depth `d` of the rock below the ice
     surface nearby (abrasion grows with the pressure on the bed, Hallet 1979). `wall` grows
     with the height of the rock above the floor of the trough (the lowest ice-covered bed
     within `widen`), but never beyond the ice depth. So walls under the ice are cut back
     toward the floor, and the cut fades out at the ice edge: the V becomes a U.
   - One round cuts at most 3 x `downcutting` and a quarter of the ice depth.
   - A share `moraine` of the cut rock is laid in a ring just outside the ice, mostly below
     the equilibrium line. The rest leaves with the melt water.
3. Tile phase (pointwise, no halo): the change of the bed at S (cubic B-spline) is added to
   the fine input. Where the ice cut the rock, the fine bumps of the input are ground away
   (`polish`).

Check: a V-shaped valley 400 m deep (walls at 35°) filled by ice about 300 m thick becomes
U-shaped. The power-law exponent `b` of the cross section `z = a |x|^b` goes from 0.99 to
2.2 at S 128 and to 1.6 at S 256 (Harbor 1992 measured 1.5 to 2.5 on glacial troughs; test
`v_valley_becomes_u_shaped` in `tests/nodes.rs`, which needs more than 1.5).

Limits:

- The widening of troughs is a geometric stand-in (plug flow plus a wall term), not a
  solved model of side drag and wall abrasion.
- No quarrying law, no subglacial water, no isostasy, no climate cycles inside an epoch.
- Ice much thinner than the valleys are deep cuts a notch, not a U (Flow depth 150 m in a
  400 m valley gives `b` about 0.7 to 1.1).
- Ridges overrun by the ice are cut too; small benches can form at the old ridge line.
- New valleys come only from the solve at S (at most 512 pixels across the world).

<!-- guide-tips -->
Tips:

- Use it on mountains to make wide valleys with a U shape.
- Epochs sets how many times the glaciers grow and melt.
- The result is the land after the ice is gone.
<!-- /guide-tips -->

<!-- guide-page -->
how: Ice grows on the high ground and moves down the valleys. Where it moves, it cuts the rock. This happens in some rounds, and then the ice goes away.
effect epochs: More rounds cut deeper valleys with steeper walls, and take more time. With 1 the ground changes much less.
effect years: A longer time lets the ice go farther down, so more of the ground is cut. A short time cuts only the high ground.
effect coverage: A higher value puts ice on more of the map, and more of the ground is cut. A low value cuts only near the highest tops.
effect flow_depth: A higher value makes thicker ice that covers more ground and cuts wider areas. Thin ice cuts only small lines.
effect downcutting: A higher value cuts deeper and makes steeper walls. A low value leaves the ground almost as it was.
effect rock_hardness: A higher value makes hard rock, so the ice cuts less. A low value cuts more.
effect widen: A higher value makes much wider valleys and cuts more of the ground. The change from 0 to 150 is small.
effect moraine: 0 takes all cut rock away. A higher value leaves more of it as hills beside the ice and at the ends of the valleys.
effect polish: Only when the view or the build is finer than Simulation resolution. A higher value makes the cut rock smoother. 0 keeps all small bumps.
effect mask_depth: Changes only the masks. A low value makes more of Wear and Deposit white. A high value shows only the deepest cuts.
effect sim_res: Changes the result much. A low value makes softer ground and puts ice on more of the map. A higher value makes thinner ice and takes more time. 0 uses the setting of the build.
port height: Mountains with valleys.
port hardness: White is hard rock. The ice cuts less there.
port accumulation: Where snow becomes ice. Dark areas make less ice.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground after the ice is gone.
port wear: White where the ice cut the rock.
port flow_depth: The thickness of the ice in the last round, in metres.
port coverage: White where ice was in the last round.
port deposit: White where the ice left loose rock.
port masks: The mask set with the ice, wear and deposit masks.
when: Use it on high mountains, to make old glacier valleys. Put it after Hydraulic Erosion, because the ice needs valleys to follow.
not: Do not use it for low hills or a desert. Do not use it when you want to see the ice: it leaves only the ground. Use Ice Flow for the ice.
similar ice.ice_flow: Shows the ice, and does not cut the rock.
similar erosion.hydraulic_erosion: Cuts narrow valleys with water.
similar erosion.cut_deepen: Makes present valleys deeper.
look: The high valleys are deeper and their walls are steeper. Low hills of loose rock lie beside them.
try epochs: 1
try downcutting: 120
try widen: 600
<!-- /guide-page -->

## Pack Ice

<!-- example: ice.pack_ice -->
![Pack Ice example](examples/ice.pack_ice.png)

*Example (`assets/examples/ice.pack_ice.terrane`): Plates of floating ice on the sea around an island.*
<!-- /example -->

Covers open water with ice floes. Plates are small and dense near the shore and large out
on deep water. Procedural and pointwise: it costs about the same at every resolution.

- **Use sea level** (Water): on, floes float at the world's sea level, and the node gives a
  notice when no ground is below it. Off, at the water level below.
- **Water level** (Water): height of the water surface the floes float on (shown when Use
  sea level is off).
- **Coverage** (Floes): share of the plates that are there. 1 closes the pack.
- **Plate size** (Floes): size of the large plates in open water.
- **Shore size** (Floes): size of the small plates near the shore.
- **Shore depth** (Floes): water depth over which the plates grow from the shore size to the
  plate size.
- **Gap** (Floes): width of the open water between plates.
- **Freeboard** (Shape): height of the ice above the water.
- **Roughness** (Shape): how much plates differ in height and tilt.
- **Seed** (Floes): changes the pattern of the plates.

Inputs: height; optional area (mask: where floes may be), masks. Outputs: the height with
the floes on the water; `ice` (mask); `ice_depth` (m; ice thickness, 10 x the height above
the water); `plate_id` (a value in 0..1 per plate, nearest upsampling); the mask set with
`ice` and `ice_depth` added.

How it is computed (plan 3.14): water is where the height is below the water level. Floes
are cells of a hashed Voronoi pattern (3 x 3 neighbours, jittered sites) on a world lattice.
The lattice size doubles level by level from `shore_size` in shallow water up to
`plate_size` where the water is `shore_depth` deep; a smooth hashed wobble moves the borders
between the size zones. Each plate is there or not by a hash and `coverage`; it floats with a
hashed thickness and tilt, rounded at its rim. The gap is measured as the distance to the
Voronoi bisector and antialiased over one pixel.

Limits:

- "Near the shore" means "in shallow water": the water depth stands in for the distance to
  the shore. A steep coast with deep water close in has large plates right at the shore.
- No drift, no pressure ridges, no rafting; plates do not follow the coastline.
- Plates in the band between two size levels can be cut by the zone border.

<!-- guide-tips -->
Tips:

- Connect a height with a sea or a lake.
- Turn on Use sea level to use the sea level of the world.
- Land does not change.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node finds all ground that is below the water level. There it puts flat ice plates on the water. The depth of the water decides the size of each plate.
effect use_sea_level: On uses the sea level of the world. Off uses the Water level of this node.
effect water_level: Only when Use sea level is off. A higher value puts the ice higher, and more of the low ground gets ice.
effect coverage: A higher value makes more plates. With 1 only the lines between the plates stay open. With 0.2 a few single plates float on the water.
effect plate_size: A higher value makes larger plates in deep water. A low value makes many small plates.
effect shore_size: The size of the plates in shallow water. You see it best near the shore. It also changes the pattern of all other plates.
effect shore_depth: A higher value brings the small plates farther out into the sea. A low value leaves small plates only at the shore.
effect gap: A higher value makes wider open lines between the plates. 0 closes them almost fully.
effect freeboard: A higher value lifts the ice higher above the water and makes the ice thicker. The pattern stays the same.
effect roughness: 0 makes all plates equally high and flat. A higher value makes plates of different height, with a small tilt.
effect seed: Gives another pattern of plates. A higher value is not better.
port height: Ground with a sea or a lake.
port area: Where ice can be. Black areas stay open water.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port fx.mask: Shows the ice in Height only where the mask is white. The Ice mask does not change. Use Area when the color must fit.
port height: The same ground with the ice on the water. Between the plates you see the ground below the water.
port ice: White on the ice plates. Use it for a white or blue color.
port ice_depth: The thickness of the ice in metres. It is about 10 times the height above the water.
port plate_id: Another number for each plate, from 0 to 1. Use it to give each plate its own gray or blue.
port masks: The mask set with the ice mask and the ice depth.
when: Use it for a cold sea or a frozen lake. Put it near the end, after Coastline Shaper and Snow Cover.
not: Do not use it for ice on mountains: Ice Flow does that. It does nothing on a map without water. The plates are hard to see when they are smaller than a few pixels.
similar ice.ice_flow: Makes glaciers on the land.
similar aeolian.snow_cover: Puts snow on the land, not on the water.
look: The sea is full of plates with thin dark lines between them. The land does not change.
try coverage: 1
try plate_size: 200
try gap: 30
<!-- /guide-page -->

## Speed

Measured with `cargo test -p terrane-pack-ice --test speed -- --ignored --nocapture` (the
workspace test profile is optimized; 4 cores, shared machine; 16 km world, default params, a
ridged mountain bed; tile phase on a 1024 x 1024 request at 4 x S).

| Node | `prepare` at S 256 | `prepare` at S 512 | Tile phase (1024², wall) |
|---|---|---|---|
| Ice Flow | 1.9 s | 4.9 s | 80 to 170 ns per pixel |
| Ice Carve (4 epochs) | 5.0 s | 13 s | 100 to 120 ns per pixel |
| Pack Ice | (pointwise) | | 82 ns per pixel |

Pack Ice on one thread: about 24 ns per pixel (conformance rule 11).

Bench: `cargo bench -p terrane-pack-ice --bench ice` (`sia_run_128`, `pack_ice_512`).
