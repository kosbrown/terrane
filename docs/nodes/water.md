# Pack water (N12)

Rivers and standing water: a meandering river cut into the terrain, and lakes, sea, dam
reservoirs and streams filled into it.

**Where it runs.** Both nodes run on the CPU only. `prepare` runs once at the simulation
resolution S (`sim_res`) over the world plus a 5 % margin; the tile phase runs per tile at the
request resolution. Results do not depend on the thread count or on the tiling.

| Node | Type id | Locality | Outputs |
|---|---|---|---|
| River Channel | `water.river_channel` | Global {512, 1024, 8192} | height, water_depth, water, direction, floodplain, oxbows, wear, deposit, path, masks |
| Water Bodies | `water.water_bodies` | Global {512, 1024, 8192} | height, water_surface, water_depth, water, lakes, sea, streams, fresh_water, water_type, flow, shore_distance, lake_id, masks |

## River Channel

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

## Water Bodies

Fills the terrain with standing water: lakes in every hollow up to the level where they spill,
the sea below sea level at the map edge, reservoirs behind a dam, forced lakes inside lake
shapes, and streams where enough water collects.

Inputs:

- **Height**: the terrain.
- **Dam** (optional height): added to the terrain (for example a wall drawn with Region Mask).
  The lake behind it rises to the dam's lowest pass, and its overflow is traced downstream as
  a stream.
- **Rain** (optional mask): weights the drainage area of the streams.
- **Lake shapes** (optional path): each closed curve is a lake. Its level is the elevation of
  its knots when they have one, else the lowest terrain on the outline. The bed inside is cut
  to Lake shape depth below the level where the terrain is higher.

Settings:

- **Sea**: World sea level, Custom level, or No sea. Ground below the level and joined to the
  map edge is sea.
- **Sea level**: the sea level when Sea is set to Custom level.
- **Minimum depth**: hollows shallower than this stay dry.
- **Minimum area**: hollows smaller than this many square kilometres stay dry.
- **Lake shape depth**: depth of the lakes drawn with lake shapes.
- **Stream area**: drainage area in square kilometres where a stream starts.
- **Stream width**: width of a stream where it starts. Streams widen downstream.
- **Stream depth**: water depth of a stream where it starts.
- **Shore band**: shore distance is measured up to this far from the water line (at most
  63 pixels).
- **Simulation resolution**.

Outputs: `height` (the terrain with dam and lake shape beds); `water_surface` (the water level
where there is water, else the ground); `water_depth`; `water` (mask); `lakes`, `sea`,
`streams` and `fresh_water` (masks); `water_type` (0 dry, 1 stream, 2 lake, 3 sea); `flow`
(drainage map, 0..1); `shore_distance` (metres, negative in the water, positive on land,
clamped to the shore band); `lake_id` (body number + 1, 0 elsewhere); the mask set with the
water masks added.

How it works:

1. `prepare` at S: a priority flood (Barnes et al. 2014) with the map edge, the sea and the
   lake shapes as outlets gives every lake and its spill level. Lakes below the minimum depth
   or area are dropped. Rho8 routing and drainage area give the stream lines.
2. Tile phase: the coarse lakes are redrawn on the fine terrain by a constrained local flood.
   A fine pixel is lake water when it is near the coarse lake, below the lake level, does not
   lie where the ground drains away from the lake, and is joined to the lake's inner cells.
   Small lakes are lowered to the lowest fine pass on their rim. So a lake ends at its fine
   shore and a hollow behind a thin ridge stays dry. Connectivity is decided in fixed world
   blocks, so tiles equal the whole result.

Limits:

- A static fill: no flow over time, no evaporation.
- Streams are drawn as water, not carved into the ground.
- Lakes wider than 128 fine pixels keep the coarse level. Where their outflow valley is lower
  than that level on the fine terrain, a short straight edge can show at the outlet.
- A dam thinner than one simulation cell is smoothed away at S: the lake does not form.
- Above S at ratio 4 and more, only the final level runs the local flood; refine levels show
  the plain beds.

Speed (CLI, development build, 4 cores, fixture project): 1.2 s at 1024 px and 11.7 s at 4096
px including the noise terrain (S 256).
