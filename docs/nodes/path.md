# Pack path (N03)

Curves and the fields made from them. You draw curves with the Path tool in the viewport (on a
Path node). The other nodes turn curves into masks, distances, swept ridges and channels, a
surface through contour lines, or a flat area with a bank. All nodes run on the CPU; the CPU
result is the reference.

Each knot of a curve has three values that other nodes read:

- **Width**: a factor (default 1) on the width of a Profile Sweep and on the distance of Path
  Offset with "Scale by knot width".
- **Strength**: a factor (default 1) on the height of a Profile Sweep.
- **Elevation** (optional, metres): the centre line of a Profile Sweep, the height of a contour
  for Contour Surface, and the level of Flatten Area with "Per knot". A knot without an
  elevation takes the elevations of its neighbours along the curve.

All distances are measured to the curves flattened to straight pieces within 0.1 m. The
nearest-point search is `terrane_core::ops::sdf` (segments in a uniform grid, 3 x 3 cell test)
with a per-block list of nearby segments for whole images; both give the same values, so tiles
equal the whole image bit for bit.

Speeds are for one CPU core on the whole default world at 512 x 512 pixels of 32 m, with a 16 km
smooth curve and a 3 km ring (`cargo bench -p terrane-pack-path --bench path`, test profile of
the benches: optimised, with debug assertions). The guideline (plan 2.3, rule 11) is 100 ns per
pixel per core for point-by-point nodes.

| Node | Type id | Locality | Speed (1 core) | Notes |
|---|---|---|---|---|
| Path | `path.path` | Vector | - | the curves you draw |
| Path Resample | `path.path_resample` | Vector | - | even knot spacing |
| Path Offset | `path.path_offset` | Vector | - | parallel curves |
| Path Roughen | `path.path_roughen` | Vector | 1.4 ms per 16 km curve (Fractal default) | no per-pixel cost; grows with the points made (about 2 us per point) |
| Region Mask | `path.region_mask` | Pointwise | 15 ns/px (feather 100 m) | |
| Distance Field | `path.distance_field` | Pointwise | 67 ns/px (max distance 1 km) | grows with the max distance and the curve length near each pixel |
| Profile Sweep | `path.profile_sweep` | Pointwise | 55 ns/px (width 600 m) | maskable; grows with the width |
| Contour Surface | `path.contour_surface` | Global | 250 ms solve at S = 1024 | the solve grows with S squared; about 2.5 s at S = 4096 |
| Flatten Area | `path.flatten_area` | Pointwise | 39 ns/px (reach 600 m) | maskable; grows with the reach |

## Path

<!-- example: path.path -->
![Path example](examples/path.path.png)

*Example (`assets/examples/path.path.terrane`): Two curves drawn by hand: an open trail and a closed loop.*
<!-- /example -->

The curves you draw and edit with the Path tool in the viewport. Connect it to the other nodes
of this pack (and to Landform's Silhouette or Route Grade).

- **Curves**: the curves. Each knot has a width, a strength and an optional elevation.
- **Closed**: keep each curve as drawn, or make every curve open or closed.
- **Path** input (optional): more curves, added after your own.

<!-- guide-tips -->
Tips:

- Select the node, then draw curves in the 3D view.
- Connect it to Region Mask, Distance Field, Profile Sweep, Contour Surface or Flatten Area.
- Set Closed to All closed to make closed areas.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node keeps the lines that you draw in the 3D view. A line is a row of points with straight or curved parts between them. Each point also has a width, a strength and an optional height. Other nodes read these values.
effect paths: Holds your lines. When you move, add or remove a point, all nodes after this one change. The width of a point makes a shape of Profile Sweep wider there. The strength makes it higher.
effect closed: As drawn keeps each line as you made it. All open removes the last part that joins the end to the start. Region Mask then gives an empty mask. All closed joins the two ends of each line, so an open line also becomes an area.
port path: More lines from another node. You do not need it. They come after your own lines.
port path: All lines, for a node that uses them.
when: Use it when you want to decide the place of a river, a ridge, a road or an area. Use closed lines for areas and contour lines.
not: Do not use it when you want to paint a soft area by hand. Paint Mask does that. A Path alone does not change the ground. Another node must read it.
similar paint.paint_mask: You paint an area with a brush. You do not draw its edge.
similar paint.sketch_height: You draw ridges and valleys, and the node makes the ground itself.
look: Lines with points on them. They have no height until another node uses them.
try closed: open
<!-- /guide-page -->

## Path Resample

<!-- example: path.path_resample -->
![Path Resample example](examples/path.path_resample.png)

*Example (`assets/examples/path.path_resample.terrane`): Knots every 600 m along the curve.*
<!-- /example -->

Puts knots at even distances along each curve. Use it before Path Offset, or to give a
hand-drawn curve regular knots.

- **Mode**: Spacing places knots a fixed distance apart; Count gives each curve a fixed number of
  knots.
- **Spacing**: the distance between knots in metres. The ends of open curves are kept, so the
  spacing is rounded to fit the curve length.
- **Count**: knots per curve.

Width, strength, elevation and the other knot values are interpolated along the curve. The
result is made of straight pieces (polylines). A closed curve keeps at least three knots.

<!-- guide-tips -->
Tips:

- Use it on drawn curves to put the knots at regular distances.
- Use it before Path Offset.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node walks along each line and puts new points at equal distances. The width, the strength and the height of the old points change evenly between them.
effect mode: Spacing puts a point after each fixed distance. Count gives each line the same number of points, short or long.
effect spacing: Only when Mode is Spacing. A lower value gives more points, and the line keeps its shape. A higher value gives few points and cuts the corners.
effect count: Only when Mode is Count. A higher number keeps the shape of the line better. A low number makes a simple line with long straight parts.
port path: The lines that get new points.
port path: The same lines with points at equal distances.
when: Use it before Path Offset, when the points of a drawn line are not regular. Use a large distance to make a line simpler.
not: Do not use it to make a line more natural. Path Roughen does that. You do not need it before Region Mask or Distance Field.
similar path.path_roughen: Also adds points, but moves them to the side.
look: The line stays at the same place. Only its points move.
try spacing: 300
try mode: count
<!-- /guide-page -->

## Path Offset

<!-- example: path.path_offset -->
![Path Offset example](examples/path.path_offset.png)

*Example (`assets/examples/path.path_offset.terrane`): Two parallel curves 400 m to each side of a trail.*
<!-- /example -->

Makes curves parallel to the input curves, a set distance to the side. Use it for banks, road
edges or rings around an area.

- **Distance**: how far to move, in metres. Positive moves to the left of the drawing direction
  (inwards on a closed curve drawn anticlockwise).
- **Sides**: one moved curve, or one on each side (left first).
- **Scale by knot width**: multiply the distance by each knot's width.

Straight parts stay exactly the distance apart. At a corner the knot moves along the mean of
the two side directions, at most four times the distance. Loops that form on tight inner bends
are not removed.

<!-- guide-tips -->
Tips:

- Use it for banks, road edges or rings around an area.
- Distance sets how far the new curves are from the input curves.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node makes a copy of each line. It moves each point of the copy to the side, at a right angle to the line. At a corner the point moves a little farther, so that the straight parts keep their distance.
effect distance: A higher value puts the new line farther away. A positive value moves it to the left of the drawing direction. A negative value moves it to the right. With Both sides the sign changes nothing that you see.
effect sides: One side gives one new line. Both sides gives two lines, one on each side. The first line is not in the result.
effect scale_by_width: On moves wide points farther than narrow points, so the two lines are not parallel. It changes nothing when all points have the width 1.
port path: The line to copy.
port path: Only the new lines.
when: Use it for the banks of a river, the edges of a road or a second ring around an area.
not: Do not use a large distance on a line with tight bends. The new line then crosses itself. For a soft area around a line, use Distance Field.
similar path.distance_field: Selects the ground near a line. It makes no new line.
look: One new line on each side of the valley, always at about the same distance.
try distance: 200
<!-- /guide-page -->

## Path Roughen

<!-- example: path.path_roughen -->
![Path Roughen example](examples/path.path_roughen.png)

*Example (`assets/examples/path.path_roughen.terrane`): A straight line made to meander like a river.*
<!-- /example -->

Makes curves look natural. Fractal adds jagged detail at every scale (rocky shores, ridges,
rough tracks). Meander adds smooth bends (rivers, trails). Use it on a drawn river, road or shore
before Profile Sweep, Distance Field or Region Mask. Added in M2.5 (HR11).

- **Mode**: Fractal or Meander.
- **Roughness** (Fractal, 0 to 1): how far new points move sideways. Each level moves them
  roughness times as far as the level before: 0.5 is equally rough at every scale, less is
  smoother in the small, more is wilder. 0 gives the input unchanged.
- **Levels** (Fractal, 1 to 8): how often every segment is split in two. Each level doubles the
  points.
- **Spacing** (Fractal, metres): the length of the segments before the first level; the largest
  bumps are about this long.
- **Wavelength** (Meander, metres): the length of one full left-and-right swing.
- **Amplitude** (Meander, metres): how far a bend moves sideways. 0 gives the input unchanged.
- **Variation** (Meander, 0 to 1): how much the length and the size of the bends change from bend
  to bend.
- **Seed**: another pattern.
- Output: **Path**, the roughened curves (straight pieces).

How it works. Fractal is the midpoint displacement of Fournier, Fussell and Carpenter (1982). The
curve is first sampled at its knots and every Spacing metres along it (a sample closer than a
quarter spacing to a knot is left out; the knots are always kept). At every level a new point goes
into the middle of every segment: it starts on the input curve at the middle of the arc (so a
smooth curve keeps its shape) plus the mean shift of the two segment ends, and moves across the
segment by roughness^level x L x h, where L is the length of the first sample segment it comes
from and h a random value between -1 and 1. Meander splits the curve into bends of about half a
wavelength (lengths vary by up to 0.8 x Variation) and moves the points of each bend sideways
along a half sine, left and right in turn, with an amplitude that varies by up to 0.8 x
Variation. The bends fade in over the first and out over the last wavelength.

Every random value is keyed on the distance along the curve from its start, the curve's number
in the set and the seed. So when you edit the end of a curve, its start keeps exactly the same
shape. The ends of open curves never move. Width, strength, elevation and the other knot values
are interpolated along the curve to the new points.

The curves never cross themselves: every new point or bend is tested against the rest of the
curve, and one that would cross or touch it is halved, up to 4 times; if it still crosses, that
piece stays as it was. A curve that already crosses itself stays smooth where its parts cross.
Different curves of one set may still cross each other.

Cost and limits: no per-pixel cost (it runs once per curve set). A 16 km curve takes about
1.4 ms with the Fractal defaults (2,241 points) and 0.4 ms with the Meander defaults; 50 m
spacing and 8 levels (84,225 points) about 0.2 s, one core. A curve gets at most 200,000 points:
a longer curve gets fewer levels (Fractal) or longer bends (Meander). The meander is a sideways
sine, not a river simulation: it does not make cut-off loops or ox-bows.

<!-- guide-tips -->
Tips:

- Use Meander for rivers, and Fractal for shores and rough edges.
- Use it before Profile Sweep or Distance Field.
- The ends of the curves do not move.
<!-- /guide-tips -->

<!-- guide-page -->
how: Fractal splits each part of the line in two, again and again. Each new point moves a little to the side. Meander moves the line left and right in soft bends. The two ends of an open line stay at their places.
effect mode: Fractal gives a rough, jagged line, as a rocky shore. Meander gives soft bends, as a river.
effect roughness: Only when Mode is Fractal. A low value gives an almost straight line. A high value gives a wild line: with 0.8 the test line became almost six times as long. 0 changes nothing.
effect levels: Only when Mode is Fractal. More levels add smaller bends. The line does not go farther to the side. A high value makes thousands of points.
effect spacing: Only when Mode is Fractal. A higher value makes larger bumps that go farther to the side. A low value keeps the line close to the drawn line.
effect wavelength: Only when Mode is Meander. A higher value makes fewer and longer bends. A lower value makes many bends close together.
effect amplitude: Only when Mode is Meander. A higher value makes wider bends and a longer line. 0 changes nothing.
effect variation: Only when Mode is Meander. With 0 all bends are almost the same. With 1 some bends are short and others are long and wide.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
port path: The line that you want to change.
port path: The line with bends. It does not cross itself.
when: Use it after Path, when you want a natural river or shore from a few points. Put it before Profile Sweep or Distance Field.
not: Do not use it for the edge of a building area or a straight road. Do not use it when the line must stay exactly where you drew it.
similar path.path_resample: Gives regular points, but adds no bends.
look: The straight line now has bends. Its two ends did not move.
try amplitude: 800
try wavelength: 1200
<!-- /guide-page -->

## Region Mask

<!-- example: path.region_mask -->
![Region Mask example](examples/path.region_mask.png)

*Example (`assets/examples/path.region_mask.terrane`): The inside of a closed loop as a mask, feathered by 150 m.*
<!-- /example -->

Turns closed curves into a mask: 1 inside, 0 outside. Open curves are ignored (a notice says so
when there is no closed curve). Where curves overlap, the even-odd rule applies: an area inside
two curves is outside (a ring inside a ring makes a hole).

- **Feather**: width of the soft edge inside the area, in metres. 0 gives a sharp edge (still
  smoothed over one pixel).
- **Grow**: moves the edge outwards (positive) or inwards (negative), in metres.
- **Invert**: gives the outside instead.

<!-- guide-tips -->
Tips:

- Connect closed curves from a Path node.
- Open curves do not make a mask.
- Increase Feather to make the edge soft.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node finds the ground inside each closed line and makes it white. All other ground is black. Where two areas cover each other, the common part is black.
effect feather: A higher value makes a wide soft edge. The soft edge lies inside the line, so the full white area becomes smaller. 0 gives a sharp edge.
effect grow: A higher value moves the edge outward and makes the area larger. A value below 0 makes it smaller.
effect invert: On changes white and black. The mask then selects the outside.
port path: The closed lines. The node ignores open lines.
port mask: White inside the lines.
when: Use it to put forest, rock or color in an area with an exact edge. Connect it to a Mask input.
not: Do not use it for a soft, free area. Paint Mask is easier. Do not use it for areas that depend on height or slope. Band Select does that.
similar paint.paint_mask: You paint the area by hand.
similar basic.band_select: Selects ground by height or slope.
similar path.distance_field: Selects the ground near the line, not inside it.
look: One white area with the shape of the drawn line.
try feather: 400
try invert: true
<!-- /guide-page -->

## Distance Field

<!-- example: path.distance_field -->
![Distance Field example](examples/path.distance_field.png)

*Example (`assets/examples/path.distance_field.terrane`): Distance to a winding curve, up to 1 km.*
<!-- /example -->

The distance from every point to the nearest curve, in metres. A single knot counts as a point.

- **Max distance**: distances are capped here. Larger values are slower on long curves.
- **Signed**: negative inside closed curves.
- Outputs: **Distance** (metres) and **Falloff** (1 on the curve, 0 at the max distance, with a
  smooth step between).

<!-- guide-tips -->
Tips:

- Connect a Path.
- Use Falloff as a mask near the curve, for example for river banks.
- Max distance sets where Falloff becomes 0.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node measures the distance from each point of the ground to the nearest line. Distances above Max distance all get the same value.
effect max_distance: A higher value makes the bright band of Falloff wider. In Distance, more of the map gets its real distance. It also takes more time.
effect signed: Only for closed lines. On gives values below 0 inside the area. Falloff does not change.
port path: The lines to measure from.
port distance: The distance to the nearest line, in metres.
port falloff: White on the line and black at Max distance, with a soft change between.
when: Use Falloff to put sand, trees or color near a river or a road. Use Distance when a node needs the metres.
not: Do not use it to select the inside of an area. Region Mask does that. It needs a drawn line. It cannot measure from a shore in the ground.
similar path.region_mask: Selects the full inside of a closed line.
similar basic.mask_morphology: Makes a mask wider that you already have.
look: A soft white band follows each line.
try max_distance: 1500
<!-- /guide-page -->

## Profile Sweep

<!-- example: path.profile_sweep -->
![Profile Sweep example](examples/path.profile_sweep.png)

*Example (`assets/examples/path.profile_sweep.terrane`): Sweeps a round ridge 200 m high along a curve over the hills.*
<!-- /example -->

Sweeps a cross-section along curves to make ridges, dykes, levees, embankments or channels.

For a point at distance `d` from the nearest curve point: `u = d / w`, with the width
`w = Width x knot width`; the height of the section is `H = Height x knot strength`, and the
swept value is `z + H x c(u)` inside the sweep (`u < 1`), where `c` is the cross-section and `z`
the knot elevation (or Level). Knot values are interpolated along the curve.

- **Cross-section**: Ridge (smooth bump), Round (half circle), Flat top, V, or Custom curve (left
  end = centre line, right end = edge; up = the share of the height).
- **Width**, **Height**: half width and height in metres. A negative height cuts a channel.
- **Level**: the centre line elevation where no knot has an elevation (not used by Add).
- **End caps** (open curves): Round, Flat (cut square at the end knots), or Taper (cut square, and
  the width shrinks to nothing over **Taper length** at each end).
- **Blend**: Add puts the section on top of the base (`base + H c`, elevations not used); Max and
  Min keep the higher or lower of base and sweep; Smooth max blends the two over **Smoothness**
  metres; Replace puts the sweep in place of the base. Outside the sweep the base is unchanged.
- Inputs: **Base** (optional height, 0 when not connected) and **Path**. Outputs: **Height** and
  **Mask** (the area of the sweep).

Where a curve bends sharply, the inner side shows a crease where the nearest point jumps from one
part of the curve to another. Use a wider bend or a smaller width to avoid it.

<!-- guide-tips -->
Tips:

- Draw a curve with a Path node and connect it to Path.
- Connect a height to Base to put the shape on the terrain.
- Cross-section sets the shape across the curve.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node measures how far each point of the ground is from the line. From this distance it reads the height in a side view, the cross-section. Then it joins this shape with the base. The width and the strength of each point change the shape along the line.
effect shape: Changes the side view. Ridge has soft edges. Round is broad with steep edges. Flat top has a level top. V has straight sides and a sharp top. Custom uses your curve.
effect profile: Only when Cross-section is Custom curve. The left end is the line, and the right end is the edge. The curve at the start is low at the line and high at the edge. It makes a groove between two walls. A curve that is high at the left makes a ridge.
effect width: A higher value makes a wider shape with gentler sides. It is the distance from the line to one edge, so the full shape is two times as wide.
effect height: A higher value makes a taller shape with steeper sides. A value below 0 cuts a valley.
effect level: Only when Blend is not Add. Sets the height of the line when its points have no height. With Max you see the shape only where it is higher than the ground. With Min you see it only where it is lower.
effect caps: Only for open lines. Round gives round ends. Flat cuts the ends off straight. Taper makes the ends narrow.
effect taper: Only when End caps is Taper. A higher value makes long, pointed ends. A value smaller than Width still looks cut off.
effect mode: Add puts the shape on the ground and follows its hills. Max keeps the higher surface. Min keeps the lower surface, for a cut. Smooth max is Max with a soft seam. Replace shows only the shape, often with a wall at its edge.
effect smooth: Only when Blend is Smooth max. A higher value gives a wider, softer seam, and lifts the ground near the seam.
port base: The ground that gets the shape. Without a wire the shape stands on flat ground at 0 m.
port path: The line that the shape follows.
port fx.mask: The shape shows only where the mask is white. Black areas keep the base.
port height: The ground with the ridge or the valley.
port mask: White where the shape is. Use it for color or for a different surface. The mask at Mask does not cut this output.
when: Use it to make one ridge, dam or valley at a place that you choose. Use Add to follow the hills. Use Replace for a wall or a dam with an exact height.
not: Do not use it for a natural river that must flow down. River Channel does that. Do not use it for a full mountain. Landform is better.
similar water.river_channel: Cuts a river bed and its valley.
similar route.route_grade: Makes the ground level under a road.
similar path.contour_surface: Also makes ground from lines, but fills the ground between them.
look: A ridge or a valley that follows the line.
try width: 600
try height: 300
try shape: v
<!-- /guide-page -->

## Contour Surface

<!-- example: path.contour_surface -->
![Contour Surface example](examples/path.contour_surface.png)

*Example (`assets/examples/path.contour_surface.terrane`): The smoothest surface through three contour loops at 200, 500 and 800 m.*
<!-- /example -->

Builds the smoothest surface through contour curves (after Hnaidi et al. 2010). Give each curve's
knots an elevation, or let the curves rise by a fixed interval. A single knot makes a peak (or a
pit).

- **Base level**, **Interval**: curves without any knot elevation get `Base level + Interval x n`,
  where `n` counts those curves in order (0, 1, 2 ...).
- **Iterations**: smoothing steps per level. More steps give a smoother result and take longer.
- **Simulation resolution**: the grid of the solve across the world (0: the build setting).

How it works: the surface between the curves solves the Laplace equation. The solve runs once on
the whole world (plus 5 %) at the simulation resolution S, on a pyramid of grids (each half the
size of the one below, down to about 8 cells). On every grid the cells on a curve are held at the
curve's elevation. The coarsest grid is solved to the end; each finer grid starts from the coarser
result and is smoothed by Iterations steps (more on coarse grids). Outside the outermost curve the
surface stays level (no slope across the world edge). Each image then samples this solution and
puts the curves back exactly: within one S cell of a curve the height blends to the curve's
elevation.

Look and limits: the surface has a slight crease at every contour (the slope changes there), and a
single-knot peak is sharp (the surface rises steeply in the last cells). The plan's test: a cone
of height 1,000 m rebuilt from 20 circular contours and its summit knot stays within 0.96 % (max)
and 0.25 % (RMS) of its height. The solve takes about 250 ms at S = 1024 and about 2.5 s at
S = 4096 on 4 cores.

<!-- guide-tips -->
Tips:

- Draw contour curves with a Path node and connect them to Contours.
- Give each curve an elevation, or set Interval.
- A single knot makes a peak.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node reads the height of each line. Then it fills the ground between the lines with a smooth surface that goes through all of them. Outside the outer line the ground stays level.
effect base_level: Only when the points of the lines have no height. Moves all of the shape up or down. The first line gets this height.
effect interval: Only when the points of the lines have no height. Each next line is higher by this value, so a higher value makes a taller and steeper hill. A value below 0 makes a hole. 0 gives flat ground.
effect iterations: You see almost no change. A low value moves the ground by less than 1 m on average. A very high value makes the node much slower.
effect sim_res: A low value makes a rough surface near the lines, and a small hill can lose tens of metres. A higher value gives cleaner slopes and takes more time.
port contours: The lines that the ground goes through. The order of the lines decides the heights when the points have no height. One single point makes a peak.
port height: The ground through the lines.
when: Use it to copy the contour lines of a paper map. Use it to make a hill with an exact height at an exact place.
not: Do not use it for a natural mountain with ridges. Landform and Sketch Height do that. Its slopes are smooth, so add rock or erosion after it.
similar paint.sketch_height: Makes ground from drawn ridges and valleys.
similar landform.landform: Makes a mountain from a size and a height. You draw nothing.
look: A smooth hill with a small bend in the slope at each line. The top inside the last line is flat.
try sim_res: 64
<!-- /guide-page -->

## Flatten Area

<!-- example: path.flatten_area -->
![Flatten Area example](examples/path.flatten_area.png)

*Example (`assets/examples/path.flatten_area.terrane`): Levels a building pad into the hills, with banks.*
<!-- /example -->

Flattens the area inside closed curves to one level, with a bank around it. Use it for terraces,
lakes, building pads or fields.

- **Level from**: Absolute uses **Level**. Boundary mean uses the mean height along the curves
  (read from the whole-world coarse height, so every tile gets the same level). Per knot blends the
  knot elevations across the area (inverse distance weights), which gives a sloping terrace.
- **Offset**: added to the level (for example -15 m for a lake below its shore).
- **Feather**: width of the soft foot of the bank outside the edge, in metres.
- **Bank slope**: the steepest slope of the bank in degrees. The ground outside is cut or filled
  only where it is steeper than this towards the area. 90 leaves the ground as it is.
- **Reach**: how far the bank may reach outside the edge, in metres. Over the last quarter of the
  reach the result fades back to the ground, so a bank that is not finished there ends steeply.
- Outputs: **Height** and **Mask** (1 inside, 0 beyond the feather).

<!-- guide-tips -->
Tips:

- Draw closed curves with a Path node and connect them to Area.
- Use it for building pads, fields or lakes.
- Bank slope sets the slope around the flat area.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node makes all ground inside the closed line level. Around the area it makes a bank, so that the level ground meets the hills. Farther away the ground does not change.
effect level_from: Boundary mean uses the average height of the ground along the line, so you need little cut and fill. Absolute uses the value of Level. Per knot uses the heights of the points, so the area can slope.
effect level: Only when Level from is Absolute, or when it is Per knot and no point has a height. A higher value lifts the area. A level far above or below the ground makes high banks.
effect offset: Moves the level up or down. A value below 0 makes a basin, for example for a lake. A value above 0 makes a raised platform.
effect feather: A higher value makes a wide, soft foot around the area, so the flat ground looks larger. The Mask output also gets a wider soft edge. With 0 the bank starts at the line.
effect bank: A low value makes a wide, gentle bank. A high value makes a narrow, steep bank. 90 makes no bank, so a wall can stay at the edge.
effect reach: Only when the bank is long: a gentle Bank slope or a high step. A low value stops the bank early and leaves a steep end. Above the length of the bank it changes nothing.
port height: The ground that gets the flat area.
port area: The closed line around the area. An open line does nothing.
port fx.mask: The ground becomes flat only where the mask is white. Black areas keep their shape.
port height: The ground with the flat area.
port mask: White inside the area, with a soft edge as wide as Feather. The mask at Mask does not cut this output.
when: Use it for a town, a field, an airfield or the bed of a lake.
not: Do not use it for a road. Route Grade does that. Do not use it for terraces on all slopes. Step Terraces does that.
similar route.route_grade: Makes the ground level along a road.
similar surface.step_terraces: Makes many flat steps on all slopes.
look: One level area in the hills, with a smooth bank around it.
try offset: -50
try bank: 10
<!-- /guide-page -->
