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

<!-- guide-page -->
how: The node moves each point of the ground along the direction that the ground faces. Flat ground moves up and down. A steep wall moves to the side. A noise or a pattern decides how far. Then the node keeps only the top surface.
effect source: 3D noise gives irregular bumps. Pattern gives a regular surface, such as cells or bricks, and stronger relief.
effect amplitude: A higher value makes larger bumps and hollows. A very high value makes a wild, torn wall. 0 changes nothing.
effect scale: Only when Source is 3D noise. A low value gives many small bumps. A high value gives a few wide bends, and the wall stays almost smooth.
effect octaves: Only when Source is 3D noise. 1 gives soft, round bumps. More layers add small detail and make the large bumps a little weaker. Above 3 you see little change.
effect roughness: Only when Source is 3D noise, with more than one octave. A low value gives smooth, large bumps. A high value gives many small, sharp ones.
effect pattern: Only when Source is Pattern. Changes the shape on the surface: bricks, planks, rings, cells, six-sided cells, stripes, round studs or a woven surface.
effect pattern_size: Only when Source is Pattern. A higher value makes all parts of the pattern larger. When the parts are too small for the pixels, you see only noise.
effect count: Only when Source is Pattern. A higher value puts more and smaller parts in each tile. 1 gives one large part for each tile.
effect smoothing: You see little change up to 40 m. A very high value removes most of the bumps on a wall.
effect steep_only: 1 changes only steep slopes, and flat ground stays clean. 0 puts the same bumps on all ground.
effect seed: Gives other bumps. With a pattern the change is clear for cells and planks, and small for the other patterns.
port height: The ground with the walls to change.
port fx.mask: The surface moves only where the mask is white. Black areas keep their shape.
port height: The ground with bumps on the walls.
port overhang: White where the moved wall hangs over the ground below it. It is often fully black. White comes with a high Amplitude or with a pattern.
when: Use it after a Landform with a steep wall, when the wall looks too smooth. Set Steep only to 1.
not: Do not use it to make caves. The ground keeps only one height at each place. For small bumps on all ground, use Fine Detail.
similar surface.fine_detail: Adds small bumps that go only up and down.
similar surface.rock_joints: Breaks the rock into blocks with cracks.
look: The steep walls have bumps and hollows. The flat ground is the same as before.
try amplitude: 80
try source: pattern
try steep_only: 0
<!-- /guide-page -->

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

<!-- guide-page -->
how: The node draws one square tile of blocks and repeats it over the world. Each block is high and the joints between the blocks are low. The tiles join without a seam.
effect pattern: Changes the kind of blocks. Masonry, Wood planks and Hex tiles cover the ground with flat blocks. Cells and cracks gives stones with cracks. Studs and Wood rings give round shapes. Stripes gives bands, and Weave gives crossed strands.
effect tile_size: A higher value makes all blocks larger. The height of the blocks stays the same, so the edges look gentler.
effect count: A higher value gives more and smaller blocks. Masonry and Weave use only even numbers: 3 gives the same result as 4.
effect depth: A higher value makes the blocks higher above the joints. The edges become steeper.
effect base: Moves the full pattern up or down. The shapes do not change.
effect groove: A higher value makes wider joints and smaller blocks. With 0 the blocks touch. It changes nothing for Studs.
effect bevel: A higher value makes the block edges wider and rounder. With 0 the edges are sharp and the tops are flat. It changes nothing for Studs.
effect jitter: With 0 all blocks have the same height. With 1 some blocks are very low and others are high.
effect roughness: A higher value adds small bumps to the blocks and the joints. With 0 the surfaces are smooth.
effect seed: Gives other block heights. For Cells and cracks, the stones also change their shape. A higher value is not better.
port height: The pattern as ground, in metres.
port pattern: The pattern as a mask. The joints are black and the tops are light.
port joints: White in the joints, black on the tops. A wider joint gives more white.
when: Use it for walls, floors, paving or a town area. Use Joints as a mask to put color into the joints. Use small blocks only with enough pixels: about 10 for each block.
not: Do not use it for natural ground. The repeat is easy to see. Do not use it to make cracks in existing rock. Rock Joints does that.
similar surface.rock_joints: Cuts joints into ground that you have already.
similar compose.seamless_tile: Makes a tile from a terrain that you have.
look: Rows of equal blocks with low joints between them. The pattern repeats.
try pattern: hex
try tile_size: 4096
try depth: 40
<!-- /guide-page -->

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

<!-- guide-page -->
how: The node makes noise on a ball. Then it unrolls the ball to a flat map that fills the world. In this way, the left and right edges join without a seam. Near the north and south edges, the shapes look wider.
effect mode: Smooth gives soft hills. Ridged gives sharp ridges and higher ground. Billow gives round hills and lower ground.
effect period: A higher value makes larger shapes and gentler slopes. A lower value makes many small hills.
effect octaves: With 1 you see only broad, smooth shapes. More layers add small detail. Above 7 the change is very small.
effect gain: A low value gives smooth ground. A high value gives many small, steep bumps. With 0 only the largest shapes stay.
effect lacunarity: A higher value makes each layer much finer, so the ground becomes rougher. A low value gives softer ground.
effect warp: Bends the shapes. A higher value gives long, twisted folds. With 0 there is no bend.
effect amplitude: A higher value makes higher hills and steeper slopes. The real hills use only a part of it: 900 m with Smooth gave a height difference of about 250 m.
effect base: Moves all of the ground up or down. The shapes do not change.
effect seed: Gives another version of the same kind of shape. A higher value is not better.
port height: The ground of the planet map, in metres.
port mask: The same shapes as a mask. Low ground is dark, high ground is light.
when: Use it for a map of a full planet. Use it when the left and right edges must join. Use a world that is two times as wide as it is tall.
not: Do not use it for the ground of a small area. Noise has more kinds of shapes. It does not join the top and bottom edges. Seamless Tile makes a tile for all sides.
similar basic.noise: Makes noise on a flat map. It has more kinds, but its edges do not join.
similar compose.seamless_tile: Makes all sides of a finished terrain join.
look: The shapes at the left edge continue at the right edge.
try mode: ridged
try period: 1000
try gain: 0.8
<!-- /guide-page -->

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

<!-- guide-page -->
how: The node divides the ground into large shapes and small detail. It bends the large shapes a little. Then it takes the small detail from other places near by and puts it back.
effect warp: A higher value moves and bends the large shapes more. 2,000 m makes twisted ridges. With 0 the large shapes stay at their place.
effect warp_scale: A low value gives many small bends. A high value moves wide areas together. The change is small when Layout warp is low.
effect layout_scale: A low value keeps more of the ground as it is and moves only the smallest bumps. A high value also moves ridges, so the large shapes break up.
effect shift: With 0 each place keeps its own detail. A higher value takes the detail from farther away. The strength of the detail stays about the same.
effect cell: A low value gives small pieces, and the ground looks busy. A high value moves larger pieces of detail together.
effect blend: With 0 you can see hard lines between the pieces. A higher value hides the lines but makes the detail softer.
effect detail: With 0 the detail goes away and the ground is smooth. With 2 the bumps are two times as strong.
effect seed: Gives another variant. A higher value is not better.
port height: The ground that you want to change.
port fx.mask: Shows the variant only where the mask is white. In the black areas the ground stays as it is.
port height: The variant.
when: Use it to make a second version of an imported or drawn terrain. Use it to hide that you used the same picture two times.
not: Do not use it on Noise or Landform to get another version. Change their Seed. Do not use it to move mountains far. Terrain Resynthesis does that.
similar form3d.terrain_resynthesis: Puts the mountains at other places. It is much slower.
similar compose.placement: Moves, turns or scales the full terrain without other changes.
look: The large ridges stay near their place, but the small bumps are different.
try warp: 2000
try detail: 0
try shift: 0
<!-- /guide-page -->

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

<!-- guide-page -->
how: The node cuts square pieces from the input. It puts them down in rows and selects pieces that fit their neighbors. Then it joins them where they differ least. The result is a new terrain with the same kind of shapes.
effect patch: A low value mixes the terrain more, and you can see long rows of small pieces. A high value keeps large mountains whole.
effect overlap: A low value gives steeper steps at the joins. A high value gives softer joins. Each value also gives another arrangement.
effect feather: A higher value makes the joins softer. You see it mainly when Smooth Joins is off.
effect variety: Lets the node use pieces that fit less well. Each value gives another arrangement. In the tests, the joins stayed equally good.
effect height_matching: With 0 the heights stay in the range of the input. With 1 the pieces move up and down much more. The result can then be far lower or higher than the input.
effect smooth_joins: On bends the pieces so that they meet. Off leaves small, steep steps along the joins, but it is faster.
effect candidates: More places take more time. With very few places, the joins are a little steeper. Each value also gives another arrangement.
effect source_size: With 100 the pieces come from all of the input. A lower value takes them from one part only. The same shapes then come back many times.
effect source_x: Only when Source Size is less than 100. A higher value takes the pieces from a place farther east.
effect source_y: Only when Source Size is less than 100. A higher value takes the pieces from a place farther north.
effect seed: Gives another arrangement of the same pieces. A higher value is not better.
effect sim_res: A higher value takes much more time. It fits the pieces with more detail and gives another arrangement. The fine detail of the ground stays about the same. 0 uses the setting of the build.
port height: The terrain that gives the pieces, for example from Import.
port height: The new terrain.
when: Use it to make more terrain from one good height picture. Use it to get another version of a real place.
not: Do not use it when you must keep the places of the mountains. Variant keeps them. Do not use it on ground with only one mountain: the pieces repeat and you can see it.
similar form3d.variant: Keeps the large layout and changes the detail. It is much faster.
similar basic.noise: Makes new ground without a source picture.
look: The mountains look like those of the input, but they are at other places.
try seed: 3
try patch: 25
try height_matching: 1
<!-- /guide-page -->

## New variations

The "new variations" action of the app (`core::variation::propose`, terrane-core) gives new
seeds to the selected nodes and jitters the settings that allow it. In this pack those are the
sizes, amplitudes and strengths of every node.
