# Pack water (N12)

Rivers and standing water: a meandering river cut into the terrain, and lakes, sea, dam
reservoirs and streams filled into it.

**Where it runs.** All nodes run on the CPU only. River Channel, Water Bodies and Water Flow are Global: `prepare` runs once at the simulation
resolution S (`sim_res`) over the world plus a 5 % margin; the tile phase runs per tile at the
request resolution. Results do not depend on the thread count or on the tiling.

| Node | Type id | Locality | Outputs |
|---|---|---|---|
| River Channel | `water.river_channel` | Global {512, 1024, 8192} | height, water_depth, water, direction, floodplain, oxbows, wear, deposit, path, masks |
| Water Bodies | `water.water_bodies` | Global {512, 1024, 8192} | height, water_surface, water_depth, water, lakes, sea, streams, fresh_water, salt_water, water_type, flow, shore_distance, lake_id, masks |
| Coastline Shaper | `water.coastline_shaper` | Halo (the profile's reach, at most 256 px) | height, shoreline, beach |
| Water Flow | `water.water_flow` | Global {128, 256, 4096} | water_surface, water_depth, velocity, water, wetted, masks |

## River Channel

<!-- example: water.river_channel -->
![River Channel example](examples/water.river_channel.png)

*Example (`assets/examples/water.river_channel.terrane`): A river that follows the valley, with lakes in the hollows; shown is the water mask.*
<!-- /example -->

Cuts one river (or one per guide curve) into the terrain. The river grows bends, the bends
grow into loops, and loops that touch are cut off and left as oxbow lakes. Around the river
lies a flat floodplain that blends back into the terrain.

Inputs:

- **Height**: the terrain.
- **Guide** (optional path): each open curve is one river. Without a guide the river follows
  the main valley of the terrain (the stream with the largest drainage area).
- **Reference** (optional height): the river levels are read from this terrain instead.
- **Hardness** (optional mask): hard rock (1) slows the bends down to a tenth and keeps more of
  the terrain on the valley sides.
- **Masks** (optional): passed through, with `water`, `water_depth`, `fresh_water`, `wear` and
  `deposit` added.

Settings:

- **Width**: width of the river at the water line.
- **Depth**: depth of the river in the middle of the bed.
- **Outer bank shift**: how far the deepest part moves to the outer side of a bend.
- **Meander steps**: steps of bend growth. More steps give bigger loops and more cutoffs.
  0 keeps the river on its start line.
- **Migration rate**: how far a bend moves in one step (in river widths).
- **Belt width**: the river stays inside a band of this width around its start line. Bends
  slow down near the edge of the band. 0 has no limit.
- **Initial wander**: size of the first small bends, in river widths.
- **Cutoffs**: loops that touch are cut off and left as oxbow lakes.
- **Bank height**: height of the floodplain above the water.
- **Floodplain width**: width of the flat ground on each side of the river (measured from
  the farthest loop).
- **Valley blend**: distance over which the floodplain blends back into the terrain.
- **Graded profile**: 0 follows the lowest terrain along the river. 1 cuts a smooth concave
  profile from source to mouth.
- **Deepest cut**: the river follows the ground and does not cut deeper than this, except where a
  guide crosses a high rim. 0 is the river of older projects. Above 0, Graded profile has no
  effect, hollows on the way become lakes, and loops that are cut off leave no oxbow lakes. When
  the water of a lake can run into a lower lake beside it, the lake stands only as high as the
  pass between them, and the river then cuts a little deeper after the lake. A new node starts
  with 30 m, 400 meander steps and a belt of 500 m.
- **Mask depth**: cut or fill depth that gives a full wear or deposit mask.
- **Seed**, **Simulation resolution**.

Outputs: the new height; `water_depth` (metres); `water` (mask, 1 at 0.5 m depth);
`direction` (unit flow direction along the river, 0 elsewhere); `floodplain` (mask);
`oxbows` (mask of the cut-off loops); `wear` and `deposit` (cut and fill against the input,
over Mask depth); `path` (the final centrelines, knots carry the water level); the mask set.

How it works:

1. `prepare` at S: the start line (guide curve or main valley) is oriented downhill. The bends
   grow by the Howard and Knutson (1984) model: each point moves sideways by its curvature plus
   a weighted sum of the curvature upstream. Where two far-apart points of the line come
   closer than one river width, the loop between them is cut off and becomes an oxbow.
   The levels come from the valley axis (the smoothed start line): the terrain along it,
   smoothed, made to fall downstream and blended to a concave profile. The floodplain level
   and its width are stored per axis point; the water level is the floodplain level minus the
   bank height.
2. Tile phase: per pixel, the nearest river point gives a parabolic bed (deepest on the outer
   side of a bend), banks up to the floodplain, the flat floodplain, and a blend to the
   terrain. Each pixel is independent, so tiles equal the whole result.

Limits:

- One channel per guide curve, no braiding, no tributaries.
- The first part of a river stays straighter than the rest: bends grow as they travel
  downstream.
- On steep terrain the floodplain cuts deep into the hills; the valley sides are then steep.
- Up to 16 guide curves; at most 3000 meander steps.

Speed (CLI, development build, 4 cores, fixture project): 2.1 s at 1024 px and 13.5 s at
4096 px including the noise terrain; `prepare` (S 512, 1400 meander steps) takes about 1.4 s.
With Deepest cut 30 the node takes the same time as with 0 (release build, 2 threads: 1.4 s at
S 1024, 5 s at 2048, 24 s at 4096).

<!-- guide-tips -->
Tips:

- Draw a guide curve with a Path node and connect it to Guide.
- With no guide, the river follows the main valley.
- Connect Water depth to Water Tint to color the river.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node first makes a start line. This is your Guide, or the main valley of the ground. Then it lets the bends of the line grow in many small steps. Last, it cuts the bed, the banks and the flat ground beside the river.
effect seed: Gives other bends in the same valley. A higher value is not better.
effect width: A higher value makes a wider river with few, large bends. A low value makes a narrow river with many small bends. The flat ground beside the river also changes.
effect depth: A higher value makes a deeper river. The course and the floodplain stay the same.
effect asymmetry: The change is very small: less than 0.5 m in a river of 5 m depth. A higher value moves the deepest part to the outer side of a bend.
effect meander_steps: A higher value makes larger bends. 0 keeps the river near its start line.
effect migration: How fast the bends grow. With 0 the bends stay small.
effect belt: Lower values keep the river near its start line, so the bends stay small. A higher value lets the bends go farther to the side.
effect wander: You see only small changes in the bends. With 0 the river has almost the same bends.
effect cutoffs: Works only when Deepest cut is 0. On: bends that touch are cut off and stay as old bends with water.
effect bank_height: A higher value puts the water deeper below the flat ground, so the banks are higher. The river stays at the same place.
effect floodplain: A higher value makes more flat ground beside the river and cuts more of the hills. 0 leaves only the ground that the bends need.
effect valley: A low value makes steep walls beside the flat ground. A high value makes long, gentle valley sides and changes much more of the ground.
effect grade: Works only when Deepest cut is 0. 0 follows the ground along the river. 1 makes one smooth slope from the start to the end.
effect max_cut: A low value usually gives larger lakes, because the river cuts less of the high ground. A high value lets the river cut deeper. 0 gives the river of older projects.
effect mask_depth: Changes only the Wear and Deposit masks. A higher value makes them darker. Use a high value to see where the cut is deepest.
effect sim_res: The size of the grid that finds the main valley and the bends. Another value gives other bends. 0 uses the setting of the build.
port height: Ground with a wide, gentle valley.
port guide: The course of the river. Each open line is one river. Without a wire, the river follows the main valley.
port reference: The river reads this ground and not Height, to find its valley and its levels. Its course can change.
port hardness: White is hard rock. It keeps the bends small and leaves more of the hills.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the river bed and its flat ground.
port water_depth: The depth of the river in metres. It is 0 on dry ground.
port water: The river and its lakes as a mask.
port direction: The direction of the water at each place in the river.
port floodplain: White on the flat ground beside the river, with a soft edge.
port oxbows: The old bends that the river left. Empty when Deepest cut is above 0.
port wear: White where the node cut the ground.
port deposit: White where the node filled low ground.
port path: The final line of each river. You can use it as a Path.
port masks: The mask set with water, wear and deposit.
when: Use it to put one large river with bends into a wide, gentle valley. Use a Path at Guide when the river must go to an exact place.
not: Do not use it for many small streams. Water Bodies draws them.
similar water.water_bodies: Finds lakes and streams, and does not cut a river.
similar erosion.hydraulic_erosion: Cuts many valleys with rain. It makes no wide river bed.
similar path.profile_sweep: Cuts one shape along a line. The line does not get bends.
look: A river with bends follows the low ground. Hollows on its way are lakes.
try meander_steps: 0
try floodplain: 1000
try width: 150
<!-- /guide-page -->

## Water Bodies

<!-- example: water.water_bodies -->
![Water Bodies example](examples/water.water_bodies.png)

*Example (`assets/examples/water.water_bodies.terrane`): Lakes in the basins and streams along the valleys.*
<!-- /example -->

Fills the terrain with standing water: lakes in every hollow up to the level where they spill,
the sea below sea level at the map edge, reservoirs behind a dam, forced lakes inside lake
shapes, and streams where enough water collects. The **Flood** setting picks other ways to
place the standing water: only the hollow under one point, all ground below a level, or a
smooth water surface over a painted mask.

Inputs:

- **Height**: the terrain.
- **Dam** (optional height): added to the terrain (for example a wall drawn with Region Mask).
  The lake behind it rises to the dam's lowest pass, and its overflow is traced downstream as
  a stream.
- **Rain** (optional mask): weights the drainage area of the streams.
- **Lake shapes** (optional path): each closed curve is a lake. Its level is the elevation of
  its knots when they have one, else the lowest terrain on the outline. The bed inside is cut
  to Lake shape depth below the level where the terrain is higher.
- **Flood mask** (optional mask): the area of Flood = Smooth over mask (values of 0.5 and
  more are inside).
- **Rainfall**, **Snowfall**, **Temperature** (optional): the outputs of Climate for the whole year
  (mm in a year, degrees C). With Rainfall and Temperature the node finds the salt lakes, see below.
- **Lava** (optional mask, for example Lava of Lava Flow): values of 0.5 and more are lava. The
  Height must already have the lava on it. A new Water Bodies after a Lava Flow connects this input
  by itself, and so does the Water Bodies node that a map style adds. A muted Lava Flow does not
  count.
  - This input takes one mask, and the automatic wire takes only the nearest Lava Flow. When there
    is more than one, join their Lava outputs with Combine Masks and connect the result here. Lava
    Flow nodes on two branches that join get no automatic wire.
  - The mask must lie where the lava lies in Height. A node that moves the ground, such as a moved
    Placement or a Seamless Tile, gets no automatic wire. Lead the lava through its Mask input, and
    connect its Mask output here.
  - No lake and no stream lies on lava.
  - A hollow with lava at its deepest point or on half of its area stays dry: a crater with a lava
    lake gets no ring of water around the lava, no water on it, and no stream over the rim. This
    is also so when the lava lake is small and lies far below the rim.
  - A hollow on an island in a lava lake stays dry, for example the small crater in the middle of a
    caldera.
  - Another lake that a flow only touches, or that lies behind a dam of lava, keeps its level and
    its water beside the lava. A crater with no lava lake is such a lake, also when the end of a
    flow lies in it: raise Crater lake of the Lava Flow node to make it dry.
  - With Stop at water on, Lava Flow already ends the lava at the water of the lakes. Connect Water
    Bodies directly after it, so that both find the same level.
  - A stream that reaches lava ends at its edge and does not come out on the other side.
  - The sea covers lava that stays below the sea level: this lava is sea bed. Lava that rises
    above the sea level is land.
  - The rules are the same for all Flood options, for lakes behind a dam and for lake shapes. A
    lake shape that is half lava makes no lake.
  - Without this input the results are the same as before, bit for bit.

Settings:

- **Sea**: World sea level, Custom level, or No sea. Ground below the level and joined to the
  map edge is sea. With a sea level, the node gives a notice when it finds no water at all.
- **Sea level**: the sea level when Sea is set to Custom level.
- **Flood**: which ground holds standing water besides the sea and the lake shapes.
  - *Fill basins* (default): every hollow fills up to its lowest pass (the behaviour before
    M2.5; same results bit for bit).
  - *From point*: only the hollow under the Flood point fills, up to its lowest pass, whatever
    its depth and area. A point on a slope, on a pass, in the sea or outside the world fills
    nothing, and the node shows a warning.
  - *Below level*: all ground below the Flood level is water (one flat lake surface at that
    level). With Only joined to the edge, only the low ground joined to the map edge is water;
    enclosed hollows below the level stay dry.
  - *Smooth over mask*: inside the Flood mask the water surface is a smooth (Laplace) surface
    spanned by the ground on the mask's border; there is water where this surface is above the
    ground. Use it to lay a calm lake over rough ground: paint the lake's area roughly, and the
    shore is where the surface meets the ground.
- **Flood point** (From point): the point whose hollow fills, in world metres (x, y). It is
  set in the parameter panel, or moved on the ground with the viewport's Move tool (select
  Water Bodies, press W, drag the centre square or an axis; one drag is one undo step). The
  Move tool offers the point only while Flood is From point.
- **Flood level** (Below level): ground below this height is water.
- **Only joined to the edge** (Below level): see above.
- **Minimum depth** (Fill basins): hollows shallower than this stay dry.
- **Minimum area** (Fill basins): hollows smaller than this many square kilometres stay dry.
- **Lake shape depth**: depth of the lakes drawn with lake shapes.
- **Stream area**: drainage area in square kilometres where a stream starts.
- **Stream width**: width of a stream where it starts. Streams widen downstream.
- **Stream depth**: water depth of a stream where it starts.
- **Flow spread**: how water divides among the lower neighbours in the `flow` map (it changes
  only that output and the `flow` mask of the mask set).
  - *Adaptive* (default since M2.5, HR8): the exponent of the multiple-flow split follows the
    steepest downhill slope of each cell, `p = 1.1 + 8.9 min(tan slope, 1)` (Qin et al. 2007).
    On steep ground the flow keeps to the steepest way down and the flow lines are sharp; on
    flat ground it spreads widely.
  - *Fixed*: exponent 1.1 everywhere (Freeman 1991), the result before M2.5 bit for bit.
- **Flow accumulation** (M3, HL6): how the `flow` map adds up the water from upslope.
  - *Routed* (default): every cell passes its water on exactly along the multiple-flow split,
    in topological order; the result before M3 bit for bit.
  - *Stochastic*: random walks along the same split (`ops::flow::stochastic`, after McDonald
    and Cordonnier 2026, "Stochastic Geomorphological Transport for Terrain Erosion
    Simulation", ACM TOG 45(4)). Walks start in every block of the simulation grid (4 x 4
    pixels, or 1/256 of the grid side when that is larger; 4 walks per block, the start cell
    picked by rain weight), step to one lower neighbour picked with the split's probabilities,
    and deposit their water on every cell they pass. The sum divided by the walk count has the
    Routed map as its mean; the map is grainy and braided and changes with the seed. Slower
    than Routed: the work grows with the length of the flow paths (about 3 s at S = 1024,
    under a minute at S = 4096).
- **Shore band**: shore distance is measured up to this far from the water line (at most
  63 pixels).
- **Simulation resolution**.

**Salt water and fresh water.** The sea is salt water. Lakes and streams are fresh, except salt
lakes. A lake is a salt lake when more water evaporates from it in a year than flows into it: then
no stream leaves it, and the salt stays. The evaporation limit is `L = 300 + 25 T + 0.05 T^3` mm,
and the runoff of the land is the precipitation `P` less `P / sqrt(0.9 + (P / L)^2)` (Turc 1954).
The water of a salt lake does not flow on: the streams below it start again from nothing.
(The `flow` map does not change.) Reduced: a salt lake keeps the
size of the filled hollow, and the part of its valley outside the map is not known. Lakes drawn
with Lake shapes and the lakes of Below level and Smooth over mask are always fresh.

Outputs: `height` (the terrain with dam and lake shape beds); `water_surface` (the water level
where there is water, else the ground); `water_depth`; `water` (mask); `lakes`, `sea`,
`streams`, `fresh_water` and `salt_water` (masks); `water_type` (0 dry, 1 stream, 2 lake, 3 sea,
4 salt lake); `flow`
(drainage map, 0..1); `shore_distance` (metres, negative in the water, positive on land,
clamped to the shore band); `lake_id` (body number + 1, 0 elsewhere); the mask set with the
water masks added.

How it works:

1. `prepare` at S: a priority flood (Barnes et al. 2014) with the map edge, the sea and the
   lake shapes as outlets gives every lake and its spill level. Fill basins keeps the lakes
   that pass the minimum depth and area; From point keeps only the lake of the cell under the
   point (a seed lookup in the flood's lake labels). Below level joined to the edge labels the
   cells below the level that are 8-connected to the map edge (a seed fill from the edge, like
   the sea) as one water body. Smooth over mask solves Laplace's equation on the mask cells,
   with the ground outside the mask fixed (`ops::laplace`: geometric multigrid V-cycles with a
   red-black Gauss-Seidel smoother, Brandt 1977; Briggs, Henson and McCormick 2000), to a
   millimetre-scale tolerance (5 mm). The fixed cells next to the mask take the lowest ground of
   their 3 x 3 cells, so on a sloping border the surface stays below the ground at the mask
   edge and the shore lies inside the mask. Rho8 routing and drainage area give the stream
   lines. The `flow` map is a multiple-flow-direction accumulation (Freeman 1991, contour
   lengths of Quinn et al. 1991; with Flow spread Adaptive the exponent per cell of Qin, Zhu,
   Pei, Li, Zhou and Yang 2007, "An adaptive approach to selecting a flow-partition exponent
   for a multiple-flow-direction algorithm", IJGIS 21(4)), shown as `ln(1 + a / threshold)`
   normalised to 0..1.
2. Tile phase: the coarse lakes are redrawn on the fine terrain by a constrained local flood.
   A fine pixel is lake water when it is near the coarse lake, below the lake level, does not
   lie where the ground drains away from the lake, and is joined to the lake's inner cells.
   Small lakes are lowered to the lowest fine pass on their rim. So a lake ends at its fine
   shore and a hollow behind a thin ridge stays dry. Connectivity is decided in fixed world
   blocks, so tiles equal the whole result. Below level (not joined) is decided per pixel
   (fine ground below the level), and Smooth over mask per pixel too (fine mask at least 0.5
   and the bilinear Laplace surface above the fine ground).

With **Lava**, `prepare` looks at each hollow of the priority flood (Below level and Smooth over
mask: at each pool of their water). The hollow stays dry when its lowest lava is not higher than
its lowest ground (up to 0.1 m): lava that collects in a crater is level and covers the lowest
ground, but the end of a flow stands on the floor of a lake and is higher than the ground beside
it (with Stop at water of Lava Flow on, the Lava mask ends at the water, so this is for lava with that
setting off or from another node). The hollow also stays dry when at least half of its cells are lava. This count takes in the
lava cells that touch it from its water level up to 5 m above it: a lava lake at the level of the
rim belongs to its crater, but a flow that runs on downhill from the pass does not. Last, a hollow stays dry
on ground that lava closes in on all sides, when 80 % of the lava at this shore is level (up to
5 m from its middle height): an island in a lava lake, not the ground between two flows that split
and join on a slope. No rain falls
in a dry hollow, so no stream starts in it. A second priority flood has as outlets all lava outside the lakes, and the ground of each dry hollow
up to the middle height of its lava. The streams and the `flow` map follow this second surface.
The tile phase takes the water from each pixel with lava, but not the sea.

Limits:

- A static fill: no flow over time, no evaporation.
- Streams are drawn as water, not carved into the ground.
- Lakes wider than 128 fine pixels keep the coarse level. Where their outflow valley is lower
  than that level on the fine terrain, a short straight edge can show at the outlet.
- A dam thinner than one simulation cell is smoothed away at S: the lake does not form.
- Above S at ratio 4 and more, only the final level runs the local flood; refine levels show
  the plain beds.
- From point picks the hollow at S: a hollow smaller than one simulation cell cannot be
  chosen, and a point near a lake's shore can fall on the dry cell next to it.
- Smooth over mask solves at S: the surface is smooth at the scale of a simulation cell. Where
  the ground inside the mask edge is lower than the lowered border (a ditch crossing the mask
  edge), the water ends at the mask edge with a small step (at most about 2 m in the fixture
  project, on a few pixels).
- Below level joined to the edge is joined at S: low ground joined to the edge only through a
  channel narrower than a simulation cell counts as enclosed.
- With Lava, a strip of lava that is narrower than one simulation cell does not stop a stream: the
  stream has a gap there. A lava lake smaller than one cell does not dry its crater.
- Where lava below the level of a lake lies in the lake, the water stands beside it with a step. Lava
  Flow with Stop at water on ends the lava at the water, at the start values of this node. Only in a
  picture finer than the simulation can a few pixels of lava lie lower than the water of a small pond.
  With Below level joined to the edge, low ground in an open crater gets water like at a coast.

Speed (CLI, development build, 4 cores, fixture project): 1.2 s at 1024 px and 11.7 s at 4096
px including the noise terrain (S 256).

Flood options (release CLI, 4 cores, `tests/fixtures/m25/HR10.terrane`, S 256, including the
noise terrain; `water_depth`):

| Flood | 1024 px | 4096 px |
|---|---|---|
| Fill basins | 0.50 s | 7.1 s |
| From point | 0.36 s | 5.2 s |
| Below level | 0.33 s | 5.1 s |
| Below level, joined to the edge | 0.35 s | 6.1 s |
| Smooth over mask (mask about 5 % of the map) | 0.51 s | 6.3 s |

The flood options cost no more than Fill basins: the tile phase is the same constrained flood
or a pointwise test, so the declared cost (400 ns per pixel, 16 layers) is unchanged. The
Laplace solve
of Smooth over mask runs once at S, over the mask cells: with S 1024 the whole node took 1.2 s
at 1024 px (Fill basins 1.5 s). It needs about 3 extra layers at S (values, a scratch copy and
the right-hand side, plus a quarter for the coarser levels).

<!-- guide-tips -->
Tips:

- Use it after the erosion nodes.
- Set Sea to Custom level, then set Sea level to make a sea.
- Connect Rainfall, Snowfall and Temperature of Climate to find the salt lakes of dry land.
- Turn on the Water layer of the 3D view, or connect Water Tint, to see the water.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node fills each hollow until the water can flow out at the lowest place. Low ground at the map edge that is below the sea level becomes sea. Then it follows the rain down and draws a stream where enough water comes together.
effect sea: World sea level uses the level of the project. Custom level uses the Sea level of this node. No sea removes the sea, and only lakes and streams stay.
effect sea_level: Only when Sea is Custom level. A higher value puts more land below the sea. Low ground without a way to the map edge does not become sea.
effect flood: Fill basins fills all hollows. From point fills one hollow. Below level puts water on all ground below Flood level. Smooth over mask makes a lake inside the Flood mask.
effect flood_point: Only when Flood is From point. Selects the hollow that gets water. A point on a slope or on a top gives no lake.
effect flood_level: Only when Flood is Below level. A higher value puts more ground under water.
effect flood_edge: Only when Flood is Below level. On: only low ground that joins the map edge gets water. A closed hollow in the middle of the map stays dry.
effect min_depth: Only when Flood is Fill basins. A higher value removes the shallow lakes. The deep lakes stay the same.
effect min_area: Only when Flood is Fill basins. A higher value removes the small lakes. 0 also shows very small ones.
effect shape_depth: Only with a wire at Lake shapes. A higher value makes the drawn lakes deeper. Their edge stays the same.
effect stream_area: A low value makes many streams, also small ones. A high value leaves only the largest streams.
effect stream_width: A higher value makes wider streams that you see more clearly. In a view of the whole terrain, thin streams are hard to see.
effect stream_depth: A higher value makes the streams deeper in Water depth. The masks do not change.
effect flow_spread: Changes only the Flow mask, and only a little. Adaptive gives thinner lines on steep ground. Fixed spreads the lines more.
effect flow_accumulation: Changes only the Flow mask, and only a little. Stochastic gives a mask with small grains.
effect shore_band: Changes only Shore distance. A higher value measures farther from the shore. The water does not change.
effect sim_res: The size of the grid that finds the water. The large lakes stay almost the same. Small lakes and thin streams change. A higher value takes more time, and 0 uses the setting of the build.
port height: The final ground, after the erosion.
port dam: A wall in metres that the node adds to the ground. The lake behind it becomes larger.
port rain: Changes only the streams and the Flow mask. Dark areas give less water to them. The lakes do not change.
port lake_shapes: Each closed line becomes a lake. The node cuts the high ground inside it.
port flood_mask: The area of the lake. It works only when Flood is Smooth over mask.
port rainfall: The rain of the year from Climate. With Temperature, the node finds the salt lakes. Without a wire, all lakes are fresh.
port snowfall: The snow of the year from Climate. It adds water to the rain. Connect it when the land is cold.
port temperature: The mean temperature of the year from Climate. Warm air takes more water from a lake.
port lava: Where lava lies. Connect Lava of Lava Flow. No lake or stream lies on it, and a crater with a lava lake stays dry. The sea covers lava that is below its level.
port masks: A mask set from an earlier node. The node adds its own masks to it.
port height: The ground with the dam and the beds of drawn lakes. The water is not in this height.
port water_surface: The level of the water, and the ground where it is dry.
port water_depth: The depth of the water in metres. It is 0 on dry ground.
port water: All water: streams, lakes and sea.
port lakes: Only the lakes.
port sea: Only the sea.
port streams: Only the streams, as thin lines.
port fresh_water: Lakes and streams, without the sea and without salt lakes.
port salt_water: The sea and the salt lakes.
port water_type: A number for each kind: 0 dry, 1 stream, 2 lake, 3 sea, 4 salt lake.
port flow: Shows the lines where the rain comes together, also under the lakes.
port shore_distance: The distance to the shore in metres. It is below 0 in the water.
port lake_id: One number for each lake.
port masks: The mask set with the water masks.
when: Use it near the end, after the erosion and the coast. Connect Water depth and Water type to Water Tint to color the water.
not: Do not use it to cut a river: it only shows where water lies. Do not use it for water that moves for a short time. Water Flow does that.
similar water.river_channel: Cuts one river with bends into the ground.
similar water.water_flow: Shows moving water after a time of rain. It takes more time.
similar datamaps.drainage_metrics: Shows wet ground. It makes no lakes.
look: The hollows are lakes and the low ground at the edge is sea. Thin streams go down to them.
try flood: level
try sea: none
try stream_area: 0.2
<!-- /guide-page -->

## Coastline Shaper

<!-- example: water.coastline_shaper -->
![Coastline Shaper example](examples/water.coastline_shaper.png)

*Example (`assets/examples/water.coastline_shaper.terrane`): Gives the island a shoreface, a beach berm and a shelf.*
<!-- /example -->

Shapes the coast where land meets water (HL3, M3). **Shore profile** carves a natural beach:
a sea bed that deepens like a sandy shore, a shelf beyond it, a dry beach (berm) and a scarp
behind it. Land higher than the scarp (a cliff) is set back behind the beach and keeps its own
height. **Smooth shore** only smooths the ground in a band along the waterline.

Inputs:

- **Height**: the terrain.
- **Water** (optional mask): values of 0.5 and more are water. Without it, water is the ground
  below the world sea level. The profile is always measured from the world sea level. The node
  gives a notice when Water has no wire and no ground is below the sea level: then it changes
  nothing.
- **Exposure** (optional mask, for example the exposure of Coastal Fetch): widens the
  shoreface and the berm on open coast.

Outputs: **Height**; **Shoreline**, a soft line along the waterline (1 at the waterline, 0 at
half the smoothing band on either side); **Beach**, the sand of the profile (1 on the berm,
fading over the scarp and across the shoreface) or, in Smooth shore, the weight of the
smoothing.

Settings:

- **Mode**: *Shore profile* (default) or *Smooth shore*.
- **Shore slope**: the mean slope of the sea bed across the shoreface. The bed follows the
  equilibrium beach profile of Dean (1977), depth `h = A y^(2/3)` at distance `y` from the
  waterline, with `A = shore slope * shoreface width^(1/3)`: steep at the waterline, flatter
  further out. 0.02 is a sandy beach (A about 0.13 m^(1/3) at 300 m).
- **Shoreface width**: how far out the bed follows Dean's profile.
- **Shelf slope** and **Shelf width**: beyond the shoreface the bed goes on down with the
  shelf slope and blends from it back into the original sea bed over the shelf width plus the
  smoothing band (a smoothstep weight), so shallower and deeper sea beds both join without a
  step.
- **Berm width** and **Berm height**: the dry beach rises linearly from the waterline to the
  berm height at the berm width.
- **Scarp height** and **Scarp width**: behind the berm the ground rises by the scarp height
  over the scarp width (a smooth step). Beyond the scarp the profile keeps rising at the
  scarp's mean slope; land above it is cut back to it, so a cliff stands behind the beach and
  rises to its own height (the shore retreat idea of Bruun 1954: the profile moves landward,
  its shape kept). The scarp only cuts: on land lower than the berm the berm slopes down to
  the land over the smoothing band, and nothing is built up.
- **Smoothing band**: Shore profile: the profile fades into the original ground over this
  width beyond the shelf, the berm and the scarp. Smooth shore: the ground is smoothed
  (Gaussian, sigma half the band) with a weight falling from 1 at the waterline to 0 at this
  distance.
- **Exposure widening**: with an exposure map, the shoreface and the berm are
  `1 + widening * exposure` times wider (1 doubles them on fully exposed coast). The depth law
  stays, so a wider shoreface also reaches deeper.

Method: the banded signed Euclidean distance to the waterline (`ops::distance`, the shore
distance of Water Bodies) gives every pixel its distance from the shore in metres; the profile
is a function of that distance, so it is the same at every resolution and in every tile (tiles
equal the whole bit for bit). Within the shoreface, the berm and the scarp the result is the
profile exactly.

Limits: the reach (the wider side at full exposure plus the smoothing band) is capped at 256
pixels so the halo holds; on finer grids all widths shrink in proportion and the node warns
nothing (the depth law stays). The profile is measured from the world sea level, also with a
water mask (a lake's shore at another level gets the sea's profile). The distance is to the
nearest water pixel, so narrow inlets and small islands get overlapping profiles.

<!-- guide-tips -->
Tips:

- Use it after the erosion and before Water Bodies.
- Connect Exposure of Coastal Fetch to make wide beaches on open coast.
- Set Mode to Smooth shore to smooth only the ground near the waterline.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node finds the line where the water meets the land. Then it measures the distance of each point to this line. Shore profile uses this distance to make a sea bed, a beach and a step behind the beach.
effect mode: Shore profile makes a beach and a shallow sea bed. Smooth shore only makes the ground near the water softer. It makes no beach, and the change is small.
effect shore_slope: Only when Mode is Shore profile. A higher value makes the sea bed near the shore deeper and steeper. You see it below the water.
effect shoreface_width: Only when Mode is Shore profile. A higher value makes the shallow water much wider. The Beach mask goes farther into the sea.
effect shelf_slope: Only when Mode is Shore profile. The change is small. A higher value makes the sea bed behind the shallow water a few metres deeper.
effect shelf_width: Only when Mode is Shore profile. A higher value makes a wide, flat sea bed around the land. 0 makes the sea bed drop steeply behind the shallow water.
effect berm_width: Only when Mode is Shore profile. Width of the dry beach. A higher value makes a wider beach and cuts more of the land behind it. 0 leaves no dry beach.
effect berm_height: Only when Mode is Shore profile. A higher value makes the back of the beach higher, so the beach goes up more. 0 makes a flat beach.
effect scarp_height: Only when Mode is Shore profile. Height of the step behind the beach. A higher value makes a clearer step. You see it only near the beach.
effect scarp_width: Only when Mode is Shore profile. A low value makes a sharp step. A high value makes a gentle slope and cuts more of the land behind the beach.
effect smoothing_band: A higher value makes a softer change between the new coast and the old ground. It also makes the Shoreline mask wider. With 0 the Shoreline mask is empty.
effect exposure_widening: Only when Mode is Shore profile, and only with a wire at Exposure. A higher value makes the beach and the shallow water wider on open coast. 0 gives all coasts the same width.
port height: Ground with a coast.
port water: Shows where the water is. Without a wire, water is the ground below the sea level of the world.
port exposure: Makes the beach wider where the mask is white. Connect Exposure of Coastal Fetch.
port height: The ground with the new coast.
port shoreline: A thin, soft line at the edge of the water.
port beach: White on the dry beach. It becomes darker into the sea.
when: Use it after the erosion and before Water Bodies, when the land goes into the sea without a beach.
not: Do not use it for a lake above the sea level. The node always measures the beach from the sea level of the world. Do not use it for ground without a sea.
similar water.water_bodies: Puts water on the ground. It does not make a beach.
similar path.flatten_area: Makes flat ground in an area that you draw.
look: The land has a light beach, and the sea near it is shallow and smooth.
try shoreface_width: 1000
try shelf_width: 3000
try mode: smooth
<!-- /guide-page -->

## Water Flow

<!-- example: water.water_flow -->
![Water Flow example](examples/water.water_flow.png)

*Example (`assets/examples/water.water_flow.terrane`): An hour of heavy rain: the water runs into streams and fills the hollows.*
<!-- /example -->

Lets water flow over the terrain for a set time (HL30, M5). Rain and the starting water run
downhill, fill hollows, join into streams, and leave the map at open edges or run into the
sea. The node gives the water depth and velocity at the end of the run and a mask of every
place the water reached. Water Bodies finds where water rests; Water Flow shows water on its
way, for example sheet flow on slopes, flash floods and a dam break.

Inputs:

- **Height**: the terrain.
- **Rain** (optional mask): scales the rain rate per pixel (for example rain only on the
  mountains).
- **Water** (optional mask): where the water starts. The start depth is Initial depth times
  the mask. Without it, the start depth is Initial depth everywhere.

Outputs:

- **Water surface**: the terrain plus the water depth (with Bypass, the terrain).
- **Water depth**: in metres, at the end of the run.
- **Velocity**: east and north speed of the water in m/s at the end of the run.
- **Water**: the water depth as a mask: 1 at Wet depth and deeper.
- **Wetted**: the highest depth of the whole run as a mask: every place the water reached,
  also where it has drained away again (flood marks, wet sand, debris lines).
- **Masks**: the mask set with `water` and `water_depth`.

Settings:

- **Duration**: simulated time in seconds (default 1800 s). Longer runs let the water travel
  further and settle in the hollows.
- **Rain rate**: rain in millimetres per hour (default 50, a cloudburst).
- **Initial depth**: water depth at the start in metres (default 0).
- **Infiltration**: water that soaks into the ground, in millimetres per hour.
- **Roughness**: Manning's roughness `n` of the ground (default 0.035, a natural stream bed;
  0.01 smooth rock, 0.1 dense brush). Rough ground slows the water.
- **Open edges**: on (default), water leaves the map at its edges; off, the edges are walls.
- **Sea at sea level**: on (default), the ground below the world sea level is sea; the sea
  keeps its level and takes the water that reaches it.
- **Wet depth**: the depth that gives a full Water and Wetted mask (default 0.05 m).
- **Simulation resolution** (`sim_res`): pixels across the world of the solve (default 256).
  0 uses the build or preview setting, which is often S 1024 or more: such a run takes most of
  an hour or longer (see Speed below).

Method: the virtual pipe model (O'Brien and Hodgins 1995; Mei, Decaudin and Hu 2007; Stava et
al. 2008) on a staggered grid. Every cell holds a water depth; each pair of side-by-side cells
is joined by a pipe whose velocity the water-level difference accelerates, with the pipe's
cross-section equal to the water depth at the face (the local inertial form of Bates, Horritt
and Fewtrell 2010). The node adds the momentum-conservative upwind advection of Stelling and
Duinmeijer (2003), so a flood front on dry ground moves at the right speed, and Manning
friction (implicit at the new velocity, so the steady flow has Manning's velocity for every
time step). A pipe carries the upwind water above its sill;
when the outflows of a cell are more than its water, they are scaled down together (Mei et al.
2007), so depths never go below zero. The time step follows the Courant condition (Courant
number 0.4, at most 30 s); no water is faster than 30 m/s. The state is kept in double
precision: without rain, infiltration, sea and open edges the volume of water stays the same
to about 1e-15 relative. Every cell and pipe is computed from the state at the start of a pass,
in fixed chunks of rows, so the result has the same bits for every thread count. The tile
phase samples the result at S (bilinear when finer, area average when coarser), so tiles equal
the whole result.

Checks (unit tests, `crates/packs/terrane-pack-water/src/pipes.rs`): volume kept within 1e-6
relative (measured 2e-16 after 5000 steps on a bumpy terrain); the budget of rain,
infiltration, sea and edges explains the change of volume; a still lake stays still; a dam
break on a dry bed matches the solution of Ritter (1892): the depth at the dam is 4/9 of the
start depth, and the depth contours at 1 % and 0.1 % of the start depth move at the Ritter
speed within 10 % (measured -1.4 % and -8.2 %); same bits at 1, 2, 4 and 7 threads.

Speed (CLI release build, 4 cores shared with other builds, hills of the example on an 8 km
world, 50 mm/h, result at 512 px): S 128, 1800 s: 0.7 s; S 256, 1800 s: 4.0 s; S 512, 1800 s:
118 s (the hollows fill to 4 m, so the steps are short). The solver itself: about 210 ns per
cell and step on one thread, 80 ns on four (water everywhere). Memory: about 16 values of 8
bytes per cell of S (S 512: 87 MB peak for the whole CLI run).

Limits: the result is the state after the duration, not a steady state; short runs leave
water on the slopes. Fine detail below the simulation resolution is not simulated: at a finer
request the depth is interpolated, so shores are as soft as one cell of S. The run time grows
with the cube of S (more cells and shorter steps); keep S low for long durations. Deep water
makes the time step short (the wave speed is `sqrt(g h)`).

<!-- guide-tips -->
Tips:

- Use it after the erosion nodes.
- Duration sets how far the water travels.
- Keep Simulation resolution low, because the run time grows fast with it.
<!-- /guide-tips -->

<!-- guide-page -->
how: Rain falls on the ground for a set time. The water runs to lower ground, comes together in lines and stays in the hollows. You see the water at the end of this time.
effect duration: A longer time puts more water in the hollows and the streams. With a short time you see only a thin film on the slopes. A long time also takes more time to calculate.
effect rain_rate: A higher value gives deeper water and more white in the mask. With 0 and no water at the start, the ground stays dry.
effect initial_depth: Puts water on the ground before the rain starts. A higher value makes larger and deeper lakes. All ground that had water is white in Wetted.
effect infiltration: Water that goes into the ground. A higher value leaves less water. When it is the same as Rain rate, the ground stays dry.
effect roughness: A higher value makes the water slower, so more water stays on the slopes. A low value makes fast water that goes into the hollows sooner.
effect open_edges: On: water leaves the map at its edges. Off: it stays, so the hollows near the edges hold more water. The change is small when the water runs to the middle of the map.
effect sea: On: ground below the sea level of the world is full of water. Off: this ground starts dry and gets only rain.
effect wet_depth: Changes only the masks. A low value also shows thin water, so much of the map becomes white. A high value shows only the deep water.
effect sim_res: A higher value shows thinner streams, but the time grows very fast. In the test, 256 took about 9 times as long as 128. A low value gives round, coarse spots of water.
port height: The ground that the water runs over. Use it after the erosion.
port rain: Where the rain falls. Black areas get no rain.
port water: Where water is at the start. It works only when Initial depth is more than 0.
port water_surface: The level of the water, and the ground where it is dry.
port water_depth: The depth of the water in metres, at the end of the time.
port velocity: The speed and the direction of the water at each place.
port water: Where water is at the start. It works only when Initial depth is more than 0.
port wetted: White on all ground that the water reached, also when it is dry again.
port masks: The mask set with the water mask and the water depth.
when: Use it to show a storm, a flood or wet ground after rain. Connect Rain mask of Climate to Rain to use your own weather.
not: Do not use it to make lakes that stay: Water Bodies is much faster. Do not use a high Simulation resolution, because it can take more than an hour. It does not cut the ground.
similar water.water_bodies: Finds lakes, sea and streams that stay.
similar erosion.hydraulic_erosion: Lets water cut the ground.
similar datamaps.drainage_metrics: Shows which ground stays wet.
look: Many small spots and lines of water lie in the hollows. The tops are almost dry.
try wet_depth: 0.02
try rain_rate: 10
<!-- /guide-page -->

