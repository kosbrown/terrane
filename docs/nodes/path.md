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
