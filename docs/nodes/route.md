# Pack route (N04)

Roads along curves. Route Grade takes a height field and route curves (from a Path node), works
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
