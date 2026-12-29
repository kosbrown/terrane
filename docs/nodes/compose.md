# Pack compose (N08)

Nodes that put terrains together: stack layers, move a field, move detail from one terrain
onto another, stamp shapes at many points, make a field tile, join two terrains by their slopes
and turn steep ground into cliffs. All nodes run on the CPU; the CPU result is the reference.

| Node | Type id | Locality | Speed (1 thread, test build) | Notes |
|---|---|---|---|---|
| Layer Stack | `compose.layer_stack` | Pull | about 90 ns/px per layer (125 with 8 layers) | outputs `height`, `coverage_0..7` |
| Placement | `compose.placement` | Pull | about 60 ns/px per connected input (bicubic), 35 bilinear, 30 nearest | inputs `height`, `mask`, `scalar`, `color` |
| Detail Transfer | `compose.detail_transfer` | Halo | 65 ns/px plain, 210 with Match amplitude or Slope adapt, 650 at a 30 px detail scale | keeps the target volume in Add mode |
| Point Stamp | `compose.point_stamp` | Pull | at most about 50 ns/px with the fixture's stamps (release CLI, 1 thread, 2048 px, PNG writing included) | inputs `height`, `points`, `path`, `shape` |
| Seamless Tile | `compose.seamless_tile` | Global | about 50 ns/px tile phase (release, ramp input in memory); `prepare` at S = 1024 about 30 ms; reads the input on up to 4 x the request area | inputs `height`, `mask`, `scalar`, `color`; the output repeats with the world size |
| Gradient Blend | `compose.gradient_blend` | Global | mostly the `prepare` solve: about 0.4 s at S = 1024, 1.5 s at S = 2048 (4 threads); the tile phase is three reads, two bilinear lookups and a mix per pixel | inputs `a`, `b`, `mask`; no step at the seam |
| Cliff Boost | `compose.cliff_boost` | Global | 0.37 s for the whole node at 1024 px with S = 1024 (release CLI bench, 4 threads), mostly the `prepare` solve (0.8 s at S = 2048) | maskable; keeps the mean height |

Speeds: 1024 x 1024 pixels of 16 m on the 4-core development machine, one thread (Gradient
Blend and Cliff Boost: as stated in their rows)
(`cargo test -p terrane-pack-compose --test speed -- --ignored --nocapture`). The nodes are not
point-by-point, so the 100 ns/px guideline of rule 11 does not apply; the figures above are their
documented cost.

## Shared: transform, edge and filter

Layer Stack layers and Placement use the same transform. It scales, then turns
(counter-clockwise, degrees), then moves (metres). It turns and scales about the world centre,
like the Landform placement and the Move tool.

- **Edge**: what to show where the moved field leaves the world. **Extend** reads the source
  there (noise and other generators simply continue). **Clamp** repeats the edge pixels.
  **Mirror** reflects the world at its edges. **Wrap** repeats the whole world. **Cut** ends the
  field at the world edge (zero, or no layer), with a soft one-pixel border.
- **Filter**: **Bicubic** is smooth, **Bilinear** is softer and faster, **Nearest** keeps hard
  pixel steps (for id maps).

How it is computed: every output pixel centre `p` reads the source at
`q = c + S^-1 R(-a) (p - c - t)` (`c` the world centre), in f64 from the pixel's integer world
index, so tiles give the same result as one whole image. The edge modes act on the integer
source pixel indices, so the node knows in advance which source region it reads and declares
exactly that region (`input_regions`).

Limits:

- A shrunk source (scale below 1) is read on a coarser level, `2^n <= 1 / scale`, so one output
  pixel covers at most about two source pixels. The smallest scale is 0.001.
- Above 8K: a moved layer of a Layer Stack, and a turned or scaled Placement with Mirror or
  Wrap, read their source at most at 8K (8192 pixels across the world). In tiled builds a
  footprint wider than 4 tile rows is also read from a world field at 8K (plan 2.5).

## Layer Stack

<!-- example: compose.layer_stack -->
![Layer Stack example](examples/compose.layer_stack.png)

*Example (`assets/examples/compose.layer_stack.terrane`): Three layers: hills, a peak (Max) and a mesa (Smooth max), each placed by hand.*
<!-- /example -->

Builds a terrain from layers. Connect a **Base** (optional, zero when empty) and any number of
**Layers**. Each layer can have a mask in **Layer masks** (same slot number). The list
**Layers** has one entry per layer; the first entry is the bottom layer. Slots without an entry
use the entry defaults. When a slot is empty, the slots after it do not move: each layer keeps its
entry, its mask and its Coverage output.

Per layer:

- **Name**: only a label.
- **Visible**: off skips the layer. **Solo**: when any layer is solo, only solo layers are used.
- **Blend mode**: **Add** raises, **Subtract** cuts, **Max** keeps the higher, **Min** the lower,
  **Replace** puts the layer on top, **Multiply** scales the height below by the layer value
  (it uses the metres of the layer as a factor, so use a very small Z scale).
  **Smooth max** and **Smooth min** round the seam over **Smoothness** metres.
- **Opacity**: how much of the layer is used.
- **Transform**, **Edge**: where the layer and its mask go (see above). The mask moves with its
  layer.
- **Z scale**, **Z offset**: the layer height is `z_scale * height + z_offset`.

The node setting **Filter** applies to all layers.

Each layer is blended in by `a = opacity * mask * coverage` (coverage is below 1 only near a Cut
edge): `v = v + (blend(v, layer) - v) * a`. **Coverage 1 ... 8** (`coverage_0..7`) give this `a`
for the first eight layers (0 for a skipped or missing layer); use them to paint or colour by
layer.

All layers are read on one level and one region per input (the contract has one region per
variadic input): the bounding box of all used layers, at the level of the smallest scale of any
used layer. A strongly shrunk layer therefore makes all layers of the stack read coarser; put it
through a Placement node first if that matters.

<!-- guide-tips -->
Tips:

- Connect one wire to Layers for each layer, from the bottom layer up.
- Use Layer Stack to combine many inputs, and Field Math for exactly two.
- Connect a mask for each layer to Layer masks to limit where it is used.
- Use the Coverage outputs to color each layer that has a mask.
<!-- /guide-tips -->

## Placement

<!-- example: compose.placement -->
![Placement example](examples/compose.placement.png)

*Example (`assets/examples/compose.placement.terrane`): Turns a peak by 30 degrees, shrinks it and moves it to the north-east.*
<!-- /example -->

Moves, turns and scales a field. Connect a **Height**, a **Mask**, a **Scalar** map or a **Color**
map (any of them); each comes out placed the same way on the output of the same name. Outputs
without a connected input are zero (the height output is then the z offset).

- **Transform**, **Edge**, **Filter**: see above.
- **Z scale**, **Z offset**: the height output is `coverage * z_scale * height + z_offset`.
  Masks are kept in 0..1.

<!-- guide-tips -->
Tips:

- Use it to move, turn or scale a height, a mask or a color map.
- Connect all the fields that must move together, so that they stay aligned.
- Z scale and Z offset change only heights.
<!-- /guide-tips -->

## Detail Transfer

<!-- example: compose.detail_transfer -->
![Detail Transfer example](examples/compose.detail_transfer.png)

*Example (`assets/examples/compose.detail_transfer.terrane`): Puts the fine detail of ridged noise onto a smooth dome.*
<!-- /example -->

Moves the small detail of a **Source** terrain onto a **Target** terrain. The large shapes of the
target stay.

- **Detail scale**: size of the detail to move, in metres. Shapes smaller than this count as
  detail.
- **Mode**: **Add** puts the source detail on top of the target. **Replace** first takes away the
  target's own detail (the target is low-passed at the detail scale).
- **Gain**: strength of the moved detail.
- **Match amplitude**: at 1 the moved detail takes the strength of the target's own detail at
  each place; at 0 it keeps the source strength.
- **Slope adapt**: more detail where the target is steeper than its surroundings, less where it
  is flatter.

How it is computed (plan 3.8), with `LP` the Gaussian low-pass of the detail scale and `LP2` the
one of twice the detail scale:

```text
D_s = S - LP(S)
a   = 1 + match_amplitude * (amp(T) / amp(S) - 1)      amp(X) = sqrt(LP2((X - LP(X))^2)), ratio at most 16
M   = max(0, a * (1 + slope_adapt * (slope(T) - LP2(slope(T)))))
D'  = M * D_s - LP(M * D_s)
Add: out = T + gain * D'          Replace: out = LP(T) + gain * D'
```

`D'` is high-passed again after the modulation, so its integral is zero: **Add keeps the target
volume for every setting**. Over a finite area only detail within about three detail scales of
the border can move volume across it.

Reach (halo): `2 r + r2 + 1` pixels with `r = ceil(3 * scale / px)` and `r2` the same for twice
the scale; `2 r` when Match amplitude and Slope adapt are 0. Above 512 pixels the node runs on a
coarser grid and its change is added back onto the full-resolution target (`DeltaOf(target)`).

<!-- guide-tips -->
Tips:

- Connect the terrain with the large shapes to Target.
- Connect the terrain with the detail that you want to Source.
- Detail scale sets the largest size of detail that moves.
<!-- /guide-tips -->

## Point Stamp

<!-- example: compose.point_stamp -->
![Point Stamp example](examples/compose.point_stamp.png)

*Example (`assets/examples/compose.point_stamp.terrane`): Stamps craters about 1.5 km apart onto rolling ground.*
<!-- /example -->

Stamps a shape at many points: a crater field, a chain of islands, a field of cones, or any
height you connect to **Shape**. The stamps go on top of the **Height** input (0 when nothing
is connected).

Where the stamps go:

- **Points** connected: one stamp per point. The point's scale multiplies the radius and the
  height (so the shape keeps its proportions), and its yaw turns an Input shape. Fragment Scatter
  gives its fragment size in metres as the scale, so use a small Radius with it.
- **Path** connected: one stamp every **Spacing** metres along each curve, from its start.
- Both connected: both sets of stamps.
- Neither connected: the node scatters its own points, at least **Spacing** apart (the shared
  hash-grid Poisson scatter of `ops::scatter`, after Bridson 2007).

Path and scatter stamps get a size between `1 - Size variation` and 1 of full size, from a hash
of the stamp (**Seed** changes it).

Parameters:

- **Shape**: **Crater** is a bowl with a raised rim at half the radius and a blanket of ejecta
  that thins out to the full radius. **Cone** (`1 - t`), **Dome** (`1 - t^2`) and **Island**
  (`(1 - t^2)^3`, flat shores and a round top) are hills; `t` is the distance from the centre
  over the radius. **Input** stamps the **Shape** input (see below).
- **Blend**: **Max** keeps the highest raise and the deepest cut of all stamps at a place
  (`max(0, s) + min(0, s)` over the stamps); the order of the points never matters, and two
  stamps meet in a crease. **Add** sums the stamps, so overlapping hills grow together smoothly;
  they are added in a fixed order (by a hash of the stamp centre), so the order of the points
  does not matter here either.
- **Radius**: radius of a stamp of scale 1, in metres. The size of each point multiplies Radius and
  Height. Points from Plant Cover have sizes in metres, so use very small values with them.
- **Height**: top of a hill, or the depth from the rim crest to the floor of a crater, for scale
  1 (not shown for Input). Negative values turn the shape upside down (a crater becomes a
  ring-walled mound, a cone a pit).
- **Spacing**: stamp distance along a path and the smallest distance of the own scatter.
- **Size variation**, **Seed**: see above.
- **Source** (Input only): centre of the part of the Shape input that is stamped, in metres
  from the world centre.

The crater follows the shape of fresh simple craters: the rim stands 0.18 of the depth above the
ground (Pike 1977: rim height about 0.036 D, depth about 0.196 D) and the ejecta thins with
`(r / R)^-3` (McGetchin, Settle and Head 1973). A natural crater's rim diameter is about 5 times its
depth; with the rim at half the Radius, that is a Radius of about 5 x Height.

**Input shape.** The Shape input is read in a disc of **Radius** around the **Source** point and
copied onto every stamp, moved to the point, turned by its yaw and scaled by its scale (the
values too are multiplied by the scale). The outer 30 % of the disc fades to 0, so a stamp never
leaves a step at its edge. The window is read on a level of at most 1024 pixels across, so a
very fine request reads the shape somewhat coarser.

Reach: the base height is read on the request region only; the Shape input on its source window,
which does not depend on the request. Points and paths are whole-world data, and the own scatter
is tile-invariant, so tiles give the same bits as the whole. A request may meet at most about a
million stamps; a clear error asks for a larger Spacing or a smaller Radius beyond that.

<!-- guide-tips -->
Tips:

- Connect points to Points, or a curve to Path, to place the stamps.
- With no points and no curve, the node puts the stamps evenly.
- Connect a height to Shape to stamp your own shape.
<!-- /guide-tips -->

## Seamless Tile

<!-- example: compose.seamless_tile -->
![Seamless Tile example](examples/compose.seamless_tile.png)

*Example (`assets/examples/compose.seamless_tile.terrane`): Cross-fades the borders so the height tiles without a seam.*
<!-- /example -->

Makes a field tile: the result repeats in x and y without a seam, so copies of it can be laid
side by side (a texture, a game tile, a terrain that wraps round). Connect a **Height**, a
**Mask**, a **Scalar** map or a **Color** map; every connected field is tiled with the same
join. The join is found on the height, or on the first connected field when no height is
connected.

How it works. The node uses four versions of the field: the field itself, and the field moved
by half the world in x, in y, and in both (what leaves at one edge comes back at the other).
A moved version runs on smoothly across the world edge and has its seam in the middle of the
world instead. Near the left and right edges the node uses the x-moved versions, near the bottom
and top edges the y-moved ones, and in the middle the field itself. So the result at the right
edge continues exactly into the result at the left edge, and the middle is unchanged.

- **Mode**: **Cross-fade** blends the moved and the unmoved field smoothly across the whole
  border band (a straight join; where the two differ a lot, the band looks softer and a little
  flatter). **Best cut** joins them along the path where they differ least, found by dynamic
  programming over the band, after Efros and Freeman 2001 ("Image Quilting for Texture
  Synthesis and Transfer", SIGGRAPH). The path closes round the edge (it ends where it starts),
  so the corners tile too. The join is softened over **Feather** on both sides of the path.
- **Border Width (%)**: width of the band at every edge in which the field is changed, in per
  cent of the world width (left and right edges) or height (bottom and top edges); 2 to 45.
  Wider bands hide the join better but change more of the field.
- **Feather (%)** (Best cut only): half the width of the soft join across the cut, in per cent
  of the border width.
- **Simulation resolution**: grid on which the cut is found (0: the build setting).

The outer 5 % of every band uses the moved field alone, so the pixels at an edge carry nothing
of the unmoved field, whose values jump across the edge. The output depends only on the world
pixel modulo the world size: a request beyond the world edge shows the next copy, with the same
bits (the period is the world size rounded to whole pixels at the request resolution).

Reach: Global. The cut is found once at the simulation resolution, so its course is no finer
than one pixel of that grid; the blend itself works at full resolution. Each request reads the
input at the request region and at the region moved by half the world (at most four pieces per
axis, so at most four times the request area); tiles give the same bits as the whole.

<!-- guide-tips -->
Tips:

- Use it as the last height node when the terrain must repeat with no seam.
- Connect the height, the masks and the colors together, so that they tile in the same way.
- Use Best cut when the cross-fade looks soft.
<!-- /guide-tips -->

## Gradient Blend

<!-- example: compose.gradient_blend -->
![Gradient Blend example](examples/compose.gradient_blend.png)

*Example (`assets/examples/compose.gradient_blend.terrane`): Blends hills into ridges across a mask without a visible seam.*
<!-- /example -->

Merges two terrains so that the slopes run on across the seam. Connect **A** (the terrain you
keep), **B** (the terrain you set in) and a **Mask**. Where the mask is 0 you get A; where it is
1 you get the shape of B, but raised or lowered smoothly so that it meets A at the same height
and with the same slope. A plain Mask Blend of two terrains of different height leaves a wall at
the mask edge; Gradient Blend leaves none. Use it to set a mountain from one terrain into the
valleys of another, or to join two scans.

- **Simulation resolution**: grid on which the slopes are joined (0: the build setting).

How it works. Poisson image editing (Perez, Gangnet and Blake 2003, "Poisson Image Editing",
SIGGRAPH): the result is the surface whose slopes come closest to the slopes of A where the mask
is 0, of B where it is 1, and of a mix in between. Where the mask is 0 (on areas at least three
simulation pixels wide) the result is held at A. The node solves for a smooth correction of the
plain blend at the simulation resolution with a multigrid solver (`ops::laplace`). At full
resolution, the large shapes come from that solve and the detail finer than one simulation pixel
is blended by the mask itself, so a hard mask leaves no step either. Without any area where the
mask is 0, the whole terrain follows the mixed slopes and keeps the mean height of the plain
blend.

Reach: Global. Far from the mask, where the mask is 0, the result is A exactly. B changes
everywhere the mask is above 0: a large height difference between A and B is spread over the
whole masked area (a mountain set into a valley sinks so that its foot meets the valley floor).
The seam follows the mask at full resolution; the correction is as smooth as the simulation grid.

<!-- guide-tips -->
Tips:

- Connect the base terrain to A and the terrain to put in to B.
- Use a soft mask, for example the Mask output of Landform.
- Use it in place of Mask Blend when you see a step at the edge of the mask.
<!-- /guide-tips -->

## Cliff Boost

<!-- example: compose.cliff_boost -->
![Cliff Boost example](examples/compose.cliff_boost.png)

*Example (`assets/examples/compose.cliff_boost.terrane`): Makes slopes steeper than 25 degrees steeper still.*
<!-- /example -->

Makes steep slopes steeper and rebuilds the terrain from them, so that steep ground becomes
real cliffs: the top of a cliff rises and its foot sinks, while gentle ground keeps its shape.
The mean height of the terrain stays the same. The node is maskable (Mask and Strength of the
shared mask group).

- **Slope threshold**: slopes at least this steep, in degrees, are multiplied by the gain.
- **Gain**: 2 doubles the rise per metre of the steep slopes; below 1 makes them gentler.
- **Softness**: the gain fades in over this many degrees below the threshold, so the top and the
  foot of a cliff are rounded instead of creased (0: a hard edge).
- **Simulation resolution**: grid on which the slopes are measured and the terrain is rebuilt.

How it works. The gradient of the terrain is changed (every slope above the threshold times the
gain) and the terrain is rebuilt as the surface whose gradient comes closest to the changed one,
by a Poisson solve after Perez, Gangnet and Blake 2003, at the simulation resolution
(`ops::laplace`, multigrid). The correction is added to the terrain at full resolution, so its
fine detail is kept. On a cliff that runs straight the slope rises by the gain exactly; where
steep slopes curve round (a cone, a crater) the changed slopes cannot all be met at once and the
result is the closest surface.

Reach: Global. The slopes are measured at the simulation resolution: a cliff narrower than a few
simulation pixels is seen less steep than it is and gets less gain.

<!-- guide-tips -->
Tips:

- Use it before erosion to make cliffs that the erosion can wear down.
- Slope threshold sets which slopes become steeper.
- Gentle ground keeps its shape.
<!-- /guide-tips -->

