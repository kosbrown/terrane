# Pack form3d (N10)

Shapes that come from 3D thinking: a surface pushed around in 3D with overhangs, tileable
material patterns, noise wrapped around a planet, and variants of a fixed height field, also
rebuilt from its own patches.

**Where it runs.** All five nodes run on the CPU. Results do not depend on the thread count or
on the tiling. Every random choice is tied to world positions, so a tile of a region gives the
same result as the same part of the whole region.

| Node | Type id | Locality | Inputs | Outputs |
|---|---|---|---|---|
| Volume Displace | `form3d.volume_displace` | Halo | height | height, overhang |
| Pattern | `form3d.pattern` | Pointwise | - | height, pattern, joints |
| Sphere Noise | `form3d.sphere_noise` | Pointwise | - | height, mask |
| Variant | `form3d.variant` | Pull | height | height |
| Terrain Resynthesis | `form3d.terrain_resynthesis` | Global | height | height |

## Volume Displace

<!-- example: form3d.volume_displace -->
![Volume Displace example](examples/form3d.volume_displace.png)

*Example (`assets/examples/form3d.volume_displace.terrane`): Pushes a scarp's wall sideways so it bulges.*
<!-- /example -->

Moves the surface in 3D and keeps the top surface as seen from above. Flat ground moves up and
down. Steep slopes move sideways, so cliffs get bulges, hollows and small overhangs.

How it works:

1. Each pixel centre is a point of a triangle mesh.
2. The surface direction (normal) is taken from a blurred copy of the height (**Normal
   smoothing**), so the moves follow the large shape, not every bump.
3. Each point moves along its normal by **Amplitude** times a value between -1 and 1. The value
   comes from a 3D noise read at the point's 3D position, or from a pattern seen from three
   sides (triplanar).
4. The moved triangles are drawn from above. Where several layers cover a pixel, the highest
   one wins.

Settings:

- **Source**: 3D noise, or a pattern.
- **Amplitude**: the largest move in metres (default 12 m). 0 gives the input back.
- **Scale**, **Octaves**, **Roughness** (3D noise): size of the largest noise features
  (default 80 m), number of noise layers (default 3), and strength of the finer layers.
- **Pattern**, **Pattern size**, **Count** (pattern): the pattern kind (see Pattern), the size
  of one tile in metres, and the cells across a tile.
- **Normal smoothing**: blur radius for the surface direction, in metres (default 8 m).
- **Steep only**: 1 moves only steep slopes and cliffs; 0 moves flat ground as much as cliffs
  (default 0.5).
- **Seed**: picks another random noise.

Outputs: **height**, and **overhang**: 0 where the surface does not fold, up to 1 where the
top layer hangs over a lower layer by a quarter of the amplitude or more.

Limits: only the top surface is stored; caves under an overhang are lost. Every pixel is
always covered (the mesh reaches beyond the request by the largest move plus two pixels).
Where the moves change faster than the slope (large amplitude, or a sharp pattern on a cliff),
the surface folds many times; the edges of these folds follow the mesh and can show small steps
at the pixel scale.

Speed: about 1.2 µs per pixel and core with the 3D noise, about 4 µs with a pattern (three
pattern reads per point). The halo is the amplitude plus three times the normal smoothing.

<!-- guide-tips -->
Tips:

- Use it on cliffs and steep slopes to add bulges and hollows.
- Steep slopes move to the side, and flat ground moves up and down.
- Use the Overhang mask to see where the surface folds.
<!-- /guide-tips -->

## Pattern

<!-- example: form3d.pattern -->
![Pattern example](examples/form3d.pattern.png)

*Example (`assets/examples/form3d.pattern.terrane`): Masonry: blocks with grooves and bevelled edges.*
<!-- /example -->

Makes a tileable material pattern: the same tile repeats with no seam.

Kinds:

- **Masonry**: bricks in a running bond. Rows are rounded up to an even number.
- **Wood planks**: rows of boards, two boards per row, with wood grain.
- **Wood rings**: round log ends with growth rings.
- **Cells and cracks**: irregular stones or dried mud cells with cracks between them.
- **Hex tiles**: hexagonal tiles.
- **Stripes**: parallel raised bands.
- **Studs**: round domes on a grid.
- **Weave**: strands going over and under each other. The count is rounded up to an even
  number.

Settings:

- **Tile size**: size of one repeat tile in metres (default 2,048 m). Two points one tile apart
  get exactly the same value.
- **Count**: cells across one tile (default 8).
- **Depth**: height of the cells above the joints (default 20 m). **Base**: height of the
  joints (default 0 m).
- **Joint width**: width of the joints as a part of a cell (default 0.08).
- **Bevel**: width of the rounded edges as a part of a cell (default 0.25).
- **Height variation**: how much the cell heights differ (default 0.3).
- **Roughness**: fine bumps as a part of the depth (default 0.1). They repeat with the tile.
- **Seed**: other random heights and shapes.

Outputs: **height** (base + depth times the pattern, plus roughness), **pattern** (0 in the
joints, 1 on top) and **joints** (1 in the joints and on the rounded edges).

Limits: the edges are sharp. Use at least about 10 pixels per cell; with fewer, the joints
alias, and a coarse preview differs from the full-resolution result near the joints.

Speed: about 200-400 ns per pixel and core (Masonry, Stripes and Studs are the cheapest; Cells
and Hex tiles search neighbouring cells).

<!-- guide-tips -->
Tips:

- Use it for materials such as walls, floors and paving.
- Set Pattern first, then set Tile size and Count.
- The pattern repeats with no seam.
<!-- /guide-tips -->

## Sphere Noise

<!-- example: form3d.sphere_noise -->
![Sphere Noise example](examples/form3d.sphere_noise.png)

*Example (`assets/examples/form3d.sphere_noise.terrane`): Noise on a sphere, unrolled: the map wraps left to right without a seam.*
<!-- /example -->

Makes a planet map: noise on a sphere, unrolled into a longitude-latitude map that fills the
world. The west edge of the world is longitude -180°, the east edge +180°, the south edge the
south pole and the north edge the north pole. Use a world twice as wide as it is tall for true
shapes; other shapes stretch the map.

The left and right edges join with no seam: a point one world width further east is the same
point on the sphere. The poles show no pinch either, because the noise is read in 3D on the
sphere. Near the poles the map stretches the shapes sideways, as every longitude-latitude map
does.

Settings:

- **Kind**: smooth hills, sharp ridges, or round billows.
- **Feature size**: size of the largest features in metres, measured at the equator (the
  sphere's circumference is the world width). Default 4,000 m.
- **Octaves**, **Roughness**, **Detail step**: number of noise layers (default 7), strength of
  each finer layer (0.5), and how much finer each layer is (2).
- **Warp**: bends the noise by a second 3D noise, in metres (default 0, off).
- **Height**, **Base**: the largest possible height difference (default 1,500 m; the real
  difference is usually smaller) and the middle height (default 1,000 m).
- **Seed**: another random planet.

Outputs: **height** and **mask** (the noise from 0 to 1).

Speed: about 1 µs per pixel and core with 7 octaves, about 2.5 times that with warp (rule 11
guideline set to 3 µs).

<!-- guide-tips -->
Tips:

- Use a world that is two times as wide as it is tall.
- The left and right edges join, so the map can go around a globe.
- Connect the height to the erosion and color nodes, as with Noise.
<!-- /guide-tips -->

## Variant

<!-- example: form3d.variant -->
![Variant example](examples/form3d.variant.png)

*Example (`assets/examples/form3d.variant.terrane`): Moves and reshuffles small pieces of the ridges: same character, new layout.*
<!-- /example -->

Makes a variant of a fixed height field, for example an imported or painted one. Its large
shapes are pushed around and its fine detail is taken from other places, so the result looks
like the same kind of terrain but is not a copy.

How it works:

1. The input is split into a **layout** (a blur with radius **Layout size**) and a **detail**
   (the input minus the layout).
2. The layout is warped by a smooth noise (**Layout warp**, **Warp size**).
3. The world is cut into square patches (**Patch size**). Each patch takes its detail from a
   random place up to **Detail shift** metres away. The detail is moved by whole pixels, so it
   stays sharp. Neighbouring patches cross-fade over the **Blend** width.
4. Output = warped layout + **Detail strength** times the new detail.

With Layout warp 0 and Detail shift 0 the output equals the input.

Settings: Layout warp (default 150 m), Warp size (1,500 m), Layout size (120 m), Detail shift
(400 m), Patch size (600 m), Blend (0.5), Detail strength (1), Seed.

Limits: the input is read up to the largest warp or shift beyond the request. A detail patch
copied from a very different place (a ridge into a valley) can show a faint change of texture
at the cross-fade. A layout size above 48 pixels uses a coarse copy of the input for the blur.

Speed: about 1.1 µs per pixel and core with the defaults at 4 m pixels.

<!-- guide-tips -->
Tips:

- Connect a fixed height, for example from Import.
- Change Seed to get a different variant.
- Set Layout warp and Detail shift to 0 to get the input again.
<!-- /guide-tips -->

## Terrain Resynthesis

<!-- example: form3d.terrain_resynthesis -->
![Terrain Resynthesis example](examples/form3d.terrain_resynthesis.png)

*Example (`assets/examples/form3d.terrain_resynthesis.terrane`): Rebuilds the imported heightmap from its own patches: the same landforms, rearranged.*
<!-- /example -->

Builds a new terrain from patches of the input terrain, for example a real DEM (image
quilting: Efros and Freeman 2001; for terrain, Guerin et al. 2016). With the whole input as the
source the terrain is reshuffled. With a smaller **Source Size** that part is expanded over the
world.

How it works:

1. The world is covered by a grid of square patches (**Patch Size**) that overlap their
   neighbours (**Overlap**).
2. In a fixed order (rows from south to north, west to east in a row) each patch takes the
   place of the source whose overlap fits the patches already placed best. About
   **Candidates** places are tried, the best are refined, and a hashed pick among those within
   **Variety** of the best gives variety. A place that only continues the neighbour's source
   is not used, so the result is a new arrangement, not the input in large moved pieces.
   **Height Matching** moves the patch up or down by a part of the mean difference.
3. The patch joins the old ones along the path through the overlap where they differ least
   (minimum-error cut), softened by **Feather**.
4. **Smooth Joins** (on by default) bends each patch smoothly so that it meets the terrain
   already placed, and joins its large shapes across the whole overlap. No step remains along
   the cut.

The patches are chosen once at the simulation resolution S. Every view and tile then copies
the chosen source patches at its own resolution, so the fine detail of the input comes
through. A different **Seed** gives another arrangement.

Settings: Patch Size (12.5 % of the world width), Overlap (25 % of the patch), Feather (20 % of
the overlap), Variety (0.1), Height Matching (0.5), Smooth Joins (on), Candidates (1,024),
Source Size (100 %), Source Centre X and Y (50 %), Seed, Simulation resolution.

Limits: the patches are not turned or mirrored. The source is read in full for each request,
at most 4,096 pixels across; finer views interpolate it. Outside the world the output repeats
the nearest world edge. With Height Matching above 0 or Smooth Joins on, heights can leave the
input's range by a small amount. A source with few distinct landforms gives repeated shapes.
Views finer than S choose the patches from a supersampled copy of the input (the rule for all
Global nodes), so where two sources fit a patch almost equally well, the patch can take the
other one, and the patches after it can follow: views coarser and finer than S can show partly
different arrangements. A join is at least one S pixel wide in a view finer
than S, also with Feather 0.

Speed: with the defaults, about 10 to 16 s to choose and join the patches at S = 1,024 (2 to
4 s with Smooth Joins off), once per change of the input or the settings; then about 0.18 µs
per pixel and core for each view. At S = 4,096 a run takes most of a minute and about 1.5 GB.
At one layout, a half-resolution view is the full one box-filtered.

<!-- guide-tips -->
Tips:

- Connect a real heightmap, for example from Import.
- Change Seed to get another arrangement of the same landforms.
- Set Source Size below 100 % to spread one part over the world.
<!-- /guide-tips -->

## New variations

The "new variations" action of the app (`core::variation::propose`, terrane-core) gives new
seeds to the selected nodes and jitters the settings that allow it. In this pack those are the
sizes, amplitudes and strengths of every node.
