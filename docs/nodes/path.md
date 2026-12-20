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
| Region Mask | `path.region_mask` | Pointwise | 15 ns/px (feather 100 m) | |
| Distance Field | `path.distance_field` | Pointwise | 67 ns/px (max distance 1 km) | grows with the max distance and the curve length near each pixel |
| Profile Sweep | `path.profile_sweep` | Pointwise | 55 ns/px (width 600 m) | maskable; grows with the width |
| Contour Surface | `path.contour_surface` | Global | 250 ms solve at S = 1024 | the solve grows with S squared; about 2.5 s at S = 4096 |
| Flatten Area | `path.flatten_area` | Pointwise | 39 ns/px (reach 600 m) | maskable; grows with the reach |

## Path

The curves you draw and edit with the Path tool in the viewport. Connect it to the other nodes
of this pack (and to Landform's Silhouette or Route Grade).

- **Curves**: the curves. Each knot has a width, a strength and an optional elevation.
- **Closed**: keep each curve as drawn, or make every curve open or closed.
- **Path** input (optional): more curves, added after your own.

## Path Resample

Puts knots at even distances along each curve. Use it before Path Offset, or to give a
hand-drawn curve regular knots.

- **Mode**: Spacing places knots a fixed distance apart; Count gives each curve a fixed number of
  knots.
- **Spacing**: the distance between knots in metres. The ends of open curves are kept, so the
  spacing is rounded to fit the curve length.
- **Count**: knots per curve.

Width, strength, elevation and the other knot values are interpolated along the curve. The
result is made of straight pieces (polylines). A closed curve keeps at least three knots.

## Path Offset

Makes curves parallel to the input curves, a set distance to the side. Use it for banks, road
edges or rings around an area.

- **Distance**: how far to move, in metres. Positive moves to the left of the drawing direction
  (inwards on a closed curve drawn anticlockwise).
- **Sides**: one moved curve, or one on each side (left first).
- **Scale by knot width**: multiply the distance by each knot's width.

Straight parts stay exactly the distance apart. At a corner the knot moves along the mean of
the two side directions, at most four times the distance. Loops that form on tight inner bends
are not removed.

## Region Mask

Turns closed curves into a mask: 1 inside, 0 outside. Open curves are ignored (a notice says so
when there is no closed curve). Where curves overlap, the even-odd rule applies: an area inside
two curves is outside (a ring inside a ring makes a hole).

- **Feather**: width of the soft edge inside the area, in metres. 0 gives a sharp edge (still
  smoothed over one pixel).
- **Grow**: moves the edge outwards (positive) or inwards (negative), in metres.
- **Invert**: gives the outside instead.

## Distance Field

The distance from every point to the nearest curve, in metres. A single knot counts as a point.

- **Max distance**: distances are capped here. Larger values are slower on long curves.
- **Signed**: negative inside closed curves.
- Outputs: **Distance** (metres) and **Falloff** (1 on the curve, 0 at the max distance, with a
  smooth step between).

## Profile Sweep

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

## Contour Surface

Builds the smoothest surface through contour curves (after Hnaidi et al. 2010). Give each curve's
knots an elevation, or let the curves rise by a fixed interval. A single knot makes a peak (or a
pit).

- **Base level**, **Interval**: curves without any knot elevation get `Base level + Interval x n`,
  where `n` counts those curves in order (0, 1, 2 ...).
- **Iterations**: smoothing steps per level. More steps give a smoother result and take longer.
- **Simulation resolution**: the grid of the solve across the world (0: the project setting).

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

## Flatten Area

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
