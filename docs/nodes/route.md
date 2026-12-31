# Pack route (N04)

Roads along curves. Road Network grows roads that link towns. Route Grade takes a height field and route curves (from a Path node), works
out a smooth road profile that never gets steeper than the max grade, and cuts and fills the
terrain to build the road. Its action Assist route finds an easy way across the terrain between
two knots. The node runs on the CPU; the CPU result is the reference.

Speeds are for the whole default world (16 km) with a 19 km road and a 13 km ring road at the
default settings (`cargo bench -p terrane-pack-route --bench route`, bench profile: optimised,
with debug assertions; another build shared the 4 cores). The guideline (plan 2.3, rule 11) is
100 ns per pixel per core for point-by-point nodes.

| Node | Type id | Locality | Speed (1 core) | Notes |
|---|---|---|---|---|
| Route Grade | `route.route_grade` | Pointwise (reads the whole-world height too) | 88 ns/px at 512 x 512, 74 ns/px at 2048 x 2048; the profile solve 1.3 ms per request | maskable; grows with Max influence and the length of road near each pixel |
| Assist route (action) | - | - | 0.32 s on the 1024 grid (two knots 9 km apart) | grows with the distance between the knots |
| Road Network | `route.road_network` | Vector (reads the whole-world height) | 64 towns on 16 km: 41 ms (Search grid 256), 105 ms (512), 419 ms (1024), Road reuse 0.1 | grows with the number of built links and the search grid, not with the pixels |

## Route Grade

<!-- example: route.route_grade -->
![Route Grade example](examples/route.route_grade.png)

*Example (`assets/examples/route.route_grade.terrane`): A road over the hills: graded, with cuts and fills.*
<!-- /example -->

Builds a road along the route curves. It smooths the road profile, keeps it under the max grade,
and cuts and fills the terrain with banks and a ditch. Knot elevations are kept as fixed heights.

Inputs: **Height** (the terrain) and **Route** (curves, usually from a Path node). Outputs:
**Height** (the terrain with the road), **Surface** (mask of the road surface), **Shoulder**
(mask of the shoulders), **Cut** and **Fill** (masks of the earthwork: 1 where it is 0.5 m deep
or more), **Route** (the centre line as a polyline whose knots carry the solved road heights).

How it works:

1. Each curve becomes a centre line (straight pieces within 0.1 m). Sharp corners are rounded.
2. Stations are placed along the line, at every knot and at most one coarse pixel apart (at most
   25 m). The terrain height at each station is read from the whole-world height.
3. The road height follows the terrain (or a straight grade, see Follow terrain), is smoothed,
   and is then limited to the max grade. This is done five times. Knots with an elevation keep
   it exactly.
4. Across the road the surface falls from the centre by the crossfall. Beyond the shoulder the
   terrain is cut down to the cut slope (with a ditch at its foot) or filled up to the fill slope.
   Terrain that lies between the two slopes is kept.
5. Further than Max influence from the centre line the terrain is never changed, bit for bit.

Road settings:

- **Width**: width of the road surface in metres.
- **Shoulder**: width of the flat strip on each side of the road, in metres.
- **Crossfall**: how much the road falls from its centre to each side, in percent (a crown).

Profile settings:

- **Max grade**: the steepest the road may climb or fall along its length, in percent. The solved
  road never exceeds it. If two knot elevations need a steeper grade, the road between them takes
  the grade they need and a warning names it.
- **Smooth length**: bumps in the terrain shorter than this are smoothed out of the road, in
  metres. 0 turns smoothing off.
- **Follow terrain**: 1 lets the road follow the terrain. 0 makes a straight grade between the
  knot elevations and the ends of the road.
- **Corner radius**: sharp corners of the route (a turn of more than 5 degrees at one point) are
  rounded with this radius, in metres. A short piece next to a corner makes the radius smaller.
  The first knot of a closed route is not rounded.

Earthwork settings:

- **Cut slope**: slope of the bank where the road cuts into the terrain, in degrees.
- **Fill slope**: slope of the embankment where the road is built up, in degrees.
- **Ditch depth** and **Ditch width**: a V-shaped ditch beside the road where it runs in a cut.
- **Max influence**: the terrain further than this from the road centre is never changed, in
  metres. Over the last tenth of this distance the earthwork fades back into the terrain. Larger
  values are slower.

Assist route settings (used only by the action): **Curve**, **From knot** and **To knot** (1 is
the first).

Knot values that Route Grade reads:

- **Elevation** (optional): a fixed road height at that knot (a pin). Pins are met within 1 cm.
- **Attribute 1** (`attrs[0]`) of 0.5 or more: the span from this knot to the next has **no
  earthwork**. The road lies on the ground there (the height is unchanged, the Surface and
  Shoulder masks are still drawn). Where earthwork starts again the road can meet the ground with
  a step, like a bridge end.

Limits:

- Where two roads come close, each pixel belongs to the nearest centre line; there are no
  junctions, bridges or tunnels.
- On the inner side of a tight bend the nearest centre-line point jumps, which can show as a
  crease in the banks.
- The road ends with a round cap.
- The profile uses the whole-world height at the context resolution, so the road heights do not
  change when you zoom the preview.

### Action: Assist route

Finds an easy way across the terrain between the From and To knots of the chosen curve and puts
editable knots along it. The knots between From and To are replaced; the others stay. The result
is a new set of curves (the app keeps it in a Path node).

It searches the 1024 grid of the input height with 16 neighbours per cell. Gentle ground is
cheap; ground steeper than Max grade is very costly; water (below sea level) is costly; sharp
turns cost extra. The path is then simplified to a few knots with smooth handles. The search
window is the box around the two knots grown by half their distance.

<!-- guide-tips -->
Tips:

- Draw the road with a Path node and connect it to Route.
- Max grade sets the steepest slope of the road.
- Use the Surface mask to color the road.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node puts a road on the ground along each line. It makes the road smooth and not too steep. Where the ground is higher, it cuts into the ground. Where the ground is lower, it fills the ground. Banks join the road to the land.
effect width: A higher value makes a wider road. More ground is cut and filled.
effect shoulder: A higher value makes a wider strip at each side of the road. More ground is cut. The Surface mask does not change.
effect crossfall: A higher value makes the sides of the road lower than its centre. The road becomes like a low roof. With 0 the road is flat from side to side.
effect max_grade: A low value makes the road less steep, so it cuts and fills more ground. A value above the real slope of the road changes nothing.
effect smooth_length: A high value makes the road go more evenly over the bumps, with deeper cuts and higher banks. With 0 the road follows small bumps.
effect follow: With 1 the road follows the ground and cuts little. With 0 the road goes in a straight slope from end to end. Then the cuts become very deep. In the example they were up to 34 m.
effect corner_round: A higher value makes sharp corners of the road rounder. It changes nothing on a line that is already smooth.
effect cut_slope: A low value makes a wide, gentle bank above the road. A high value makes a narrow, steep bank.
effect fill_slope: A low value makes a wide, gentle bank below the road. A high value makes a narrow, steep bank.
effect ditch_depth: A higher value makes a deeper ditch at the side of the road where it cuts into the ground. 0 gives no ditch. You see it only in a near view.
effect ditch_width: A higher value makes a wider ditch and moves the bank away from the road. With 0 the bank starts at the road.
effect max_influence: The ground does not change farther from the road than this. It matters only for deep cuts and high banks. A low value then stops the bank early and makes a steep step.
effect assist_curve: Only for the Assist route button. It selects the line, when the route has more than one. The button adds a new Path node and connects it to Route.
effect assist_from: Only for the Assist route button. The new way starts at this point of the line. The ground does not change before you use the button.
effect assist_to: Only for the Assist route button. The new way ends at this point of the line. The ground does not change before you use the button.
port height: The ground for the road.
port route: The lines of the roads. Connect Path, or Roads of Road Network.
port fx.mask: The ground changes only where the mask is white. The Surface, Shoulder, Cut and Fill masks still show the full road.
port height: The ground with the road in it.
port surface: White on the road. Use it to color the road.
port shoulder: White on the strips at the two sides of the road.
port cut: White where the node took ground away. It is fully white from a depth of 0.5 m.
port fill: White where the node added ground. It is fully white from a depth of 0.5 m.
port route_out: The line of the road with its new heights. Connect it to another node that uses lines.
when: Use it after Path or Road Network, to build roads that fit into the ground. Use the Surface mask to color the roads.
not: Do not use it for a river. River Channel does that. Do not expect bridges or tunnels. Do not look for a narrow road in a far view. It is smaller than one pixel there.
similar path.profile_sweep: Puts a shape that you draw along a line, for example a wall or a ditch.
similar path.flatten_area: Makes the ground flat inside a closed line.
look: Go closer. The road is a smooth strip, with a bank where it cuts into a hill.
try width: 60
try follow: 0
try max_grade: 3
<!-- /guide-page -->

## Road Network

<!-- example: route.road_network -->
![Road Network example](examples/route.road_network.png)

*Example (`assets/examples/route.road_network.terrane`): Roads link nine towns over the hills. The big towns are linked first; the roads of the small towns join them.*
<!-- /example -->

Grows a road network that links towns. Big towns are linked first; a new road is not built when
the roads already give a short enough way, and new roads join and follow old ones. The roads
avoid steep ground and water. Connect the Roads to Route Grade to build them into the terrain.
More towns can give shorter roads, because other links are then built first.

With Settlements it makes trade routes.

![Trade routes on an island](examples/trade_routes.png)

*The example of Settlements (`assets/examples/resources.settlements.terrane`) also has a Road
Network. It makes these roads.*

Inputs, all optional:

- **Towns** (points): each point is a town. Its size is the number of people when the points come
  from Settlements, else the scale of the point. Ruins get no road. Ore, springs, harbours and
  passes are not towns; a notice gives their number.
- **Height**: the terrain. Without it the ground is flat.
- **Trade Links** (curves): the links between places from Settlements. Then roads follow these
  links. Links by boat get a boat route and no road. At first only the main routes are there; see Small tracks.
- **Lakes and Rivers** (mask, from Water of Water Bodies): roads go around lakes and cross rivers
  seldom. Boats use this water. Without it, they use the ground below the sea level.

Outputs: **Boat Routes** (curves on the water, for the links by boat; see below) and **Roads** (curves from junction to junction, with smooth handles). Towns can also be drawn
in the viewport with **Drawn towns**: every knot is a town and its width is the town size. Towns
outside the world are not linked (a warning gives their number). Of more than 1000 towns only the
1000 largest are linked, or the 2000 largest with Trade Links.

How it works (Molinero and Hernando 2020; Galin et al. 2010 and 2011):

1. Each town tries to link to its nearest towns (Neighbours). The links of the shortest tree
   that joins all towns are always tried too, so every town is connected in the end.
2. The links are sorted by importance: the product of the two town sizes over the squared
   distance. The most important link comes first; equal links are ordered by a fixed hash.
3. For each link, the node measures the way along the roads already built. If it is at most
   Detour longer than the straight line, no new road is built.
4. Otherwise a least-cost search on the search grid finds the new road. Gentle ground is cheap,
   ground steeper than Max grade and water are costly, sharp turns cost extra (the costs of
   Assist route). A step along an existing road costs only Road reuse times as much, so new
   roads join the old roads and follow them. Roads that cross always meet in a junction.
5. The roads are cut into curves at junctions and towns, simplified to a few knots and given
   smooth handles. A road ends exactly at its town.

Trade routes:

1. With Trade Links, the links come from that input and not from the nearest towns. The oldest
   links are built first, in groups of 50 years; in a group the most important link is first.
2. With Lakes and Rivers, a lake costs as much as the sea: 20 times the length. A new bridge over
   a river that is 2 m wide or more costs as much as 200 m of level road. A road that is there
   has its bridge.
3. With Trade Links, or with the number of people, each road knows its traffic: for each link that
   uses it, the product of the two town sizes over the length of the way. The width of a road is
   2 m below 5 % of the largest traffic, 4 m below 30 %, and else 6 m.

Only with Trade Links:

- The largest tenth of the towns, at most 100, also trade with each other over all roads. So long
  main roads appear.
- The roads go in 16 directions and get round lines. A round line does not go into water or onto
  steeper ground.
- A new road that is more than 3 times as long as the straight way is built last. It is not built
  when the other roads give a way of at most 2 times its length.

Main routes (Trade Links has a wire, and Small tracks is off):

1. The node first builds all roads as above. So it knows how much trade each place has.
2. It selects the most important places by people and trade, also trade by boat: about 8 on a world
   of 16 km and about 22 on 200 km. No two of them are side by side, and each part of the land gets
   one. When there are not more places than that, all of them get a road. On many separate islands
   or lakes, the best ones each get one way between two places.
   Places that you put on the map follow the same rule: a large town usually gets a main route, but
   a hamlet needs Small tracks.
3. The shortest net joins these places. A few more roads come where the way round is too long: 1.6
   times with the first value of Detour.
4. A new road near a main route joins it. Main routes can be two times as steep as Max grade, as
   for pack animals. They cross rivers up to 3 cells of the search grid wide.
5. The busiest main routes are 6 m wide and the others 4 m. A village without a road is no fault and
   gives no notice.

Boat routes (Trade Links has a wire with links by boat):

1. Boats use the sea, lakes and wide rivers. A river is wide enough from 1/500 of the longer side
   of the map: 33 m on 16 km and 400 m on 200 km. It is never less than 10 m.
2. A route begins and ends at the shore nearest to its place, at most 5 % of the side of the map
   away. The walks to the shore are together shorter than the straight way. The two places must
   have the same water, and a boat does not cross land, also not a strip that is thinner than a cell of
   the search grid. If not, the link has no route.
   The statistics give the number of these links (`boat_links_without_water`).
3. Water near the shore costs up to 3 times as much, so the routes keep away from the coast.
4. The rest is as for the roads: routes share their ways, Small tracks shows all of them, and the
   traffic sets the width of the line. The statistics of the roads do not count them.

In the 3D view, the Water layer covers lines on the water. Turn Water off to see them.

Settings:

- **Drawn towns**: towns drawn in the viewport (see above).
- **Neighbours**: each town tries to link to this many nearest towns (1 to 8). It has no effect
  when Trade Links has a wire.
- **Detour**: a link is not built when the roads already give a way that is at most this much
  longer than the straight line, in percent. Larger values give fewer roads.
- **Road reuse**: cost of travel on an existing road, compared with building a new one (0.05 to
  1). Smaller values make new roads join and follow the old ones. At 1 with Detour 0 every link
  gets its own road.
- **Max grade**: roads avoid ground steeper than this along their length, in percent.
- **Small tracks**: also shows the roads to all villages. Off: only the main routes between important
  places. It works when Trade Links has a wire.
- **Search grid**: the roads are found on a grid of this many cells across the world (64 to
  1024). Larger values follow the terrain more closely and are slower. Use 1024 for a world of
  200 km.

Limits:

- The roads follow the cells of the search grid, so they wind a little more than a surveyed
  road; Route Grade smooths the profile, not the plan.
- The roads are found on the whole-world height at the context resolution. A preview at a lower
  resolution can give slightly different roads than the final build. The places of Settlements do
  not change. A larger build can show more small lakes than the preview.
  So a boat can then take another way, for example round the other side of an island.
- A small town can get two short roads to the same main road when the way over the first
  junction is a long detour (the model builds what the detour rule asks for).
- There are no tunnels, and no bridge is built into the terrain: water and steep ground are only
  costly, not forbidden.

<!-- guide-tips -->
Tips:

- Connect points to Towns, or draw the towns with Drawn towns.
- Connect Roads to Route of Route Grade to build the roads into the terrain.
- A larger Detour gives fewer roads.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node links the towns, and large and near towns come first. It finds an easy way that goes around steep ground and water. A new road uses an old road when that is cheaper. The result is lines. Route Grade makes the road surface from them.
effect drawn_towns: Each point that you draw is a town. The width of the point is the size of the town. Each new town gets a road, and the other roads can then take another way. More towns do not always give longer roads. Without towns there are no roads.
effect neighbours: A low value gives fewer links. In the example, 1 gave almost the same roads as 3. With 8 the roads became almost two times longer. All towns stay connected.
effect detour: A higher value gives fewer roads, because a longer way over old roads is good enough. A low value lets the node build more short ways. In the example, 0 and 30 gave the same roads.
effect reuse: A low value makes new roads join the old ones. With 1 each link can get its own road, and many roads run side by side. In the example the roads became almost three times longer.
effect max_grade: A low value makes long roads with many bends around steep ground. A high value lets the roads go more directly over the hills. With 2 the roads were almost three times longer than with 20.
effect grid_res: A low value gives rough roads that can miss a good way. A high value follows the ground better and takes more time. The ways can change.
port towns: Points that are towns. The size of a point is the size of the town. You can use it together with Drawn towns.
port height: The ground for the roads. Without a wire the ground is flat, and the roads are almost straight.
effect small_tracks: Without it only the main routes between important places are there. With it each village gets its road, and the map is full of roads. It works only with Trade Links.
port trade_links: The links between places, from Settlements. Then the node makes trade routes, and Neighbours has no effect.
port lakes_and_rivers: The lakes and rivers, from Water of Water Bodies. Roads go around lakes and cross rivers seldom.
port roads: The lines of the roads. Connect them to Route of Route Grade.
port boat_routes: The ways of boats between places, on the sea, on lakes and on wide rivers. They need Trade Links. Do not connect them to Route Grade.
when: Use it to connect many towns without drawing each road. Use it before Route Grade.
not: Do not use it for one road with a fixed way. Draw that road with Path. Do not expect a change of the ground, because this node only makes lines.
similar path.path: You draw each line yourself.
similar route.route_grade: Makes the road surface in the ground from these lines.
look: The roads go around the mountains, and small roads join the main roads.
try max_grade: 20
try reuse: 1
try neighbours: 8
<!-- /guide-page -->
