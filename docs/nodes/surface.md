# Pack surface (N06)

Small-scale rock and soil surfaces: rock layers, joints and blocks, fine detail, smoothing by
loose material, and terraces. Surface Style puts several of them together in one node.

**Where it runs.** Every node runs on the CPU. Results do not depend on the thread count or
on the tiling. Every node works at the pixel size of the request: the patterns are fixed to
world positions, and detail finer than a pixel fades out instead of turning into noise.

| Node | Type id | Locality | Outputs |
|---|---|---|---|
| Rock Layers | `surface.rock_layers` | Pull | height, layer_id, riser, hardness |
| Rock Joints | `surface.rock_joints` | Pull | height, cracks, block_id |
| Fine Detail | `surface.fine_detail` | Pull, detail | height |
| Deposit Smooth | `surface.deposit_smooth` | Pull | height |
| Step Terraces | `surface.step_terraces` | Pull | height |
| Surface Style | `surface.surface_style` | Pull | height |

Every node has a `height` input and an optional `mask` input. The mask says where the node
acts (1 full, 0 not at all). An unconnected mask means everywhere.

## The volume rule

Surface nodes move material around. They do not add or remove it on the large scale. Each
node works like this (plan 3.6, `ops::volume`):

1. It makes a new height `F(h)` from the input height `h`.
2. The change is `d = mask x strength x range weight x (F(h) - h)`.
3. The output is `h + d - lowpass(d)`. The low-pass is a Gaussian of the Keep scale. So the
   average height over areas of about the Keep scale stays as it was.

When the Keep scale is at most 48 pixels the Gaussian is exact. Above that the low-pass is
computed on a coarser level of the pyramid ("coarse path"). On the coarse path the change is
computed 4 times finer than that level and averaged onto it, so patterns near the coarse pixel
size do not alias.

Measured error of the kept average (largest difference of the low-passed output and input,
divided by the mean of |d|): exact path below 1e-6, coarse path below 6e-3. Bounds of the
tests: 1e-4 and 1e-2.

### Settings every node has

- **Strength** (Volume): how much of the change is applied. 0 leaves the height as it is.
  Up to 2.
- **Keep scale** (Volume): the average height is kept over areas of about this size, in
  metres (default 500 m). Smaller values keep it more locally.
- **Slope range** and **Slope feather**: only ground with a slope in this range (degrees)
  changes. The feather is the soft edge (default 5°).
- **Altitude range** and **Altitude feather**: only ground with a height in this range
  (metres) changes. The feather is the soft edge (default 100 m).

## Rock Layers

<!-- example: surface.rock_layers -->
![Rock Layers example](examples/surface.rock_layers.png)

*Example (`assets/examples/surface.rock_layers.terrane`): Hard and soft layers make ledges on the slopes.*
<!-- /example -->

Flat-lying or tilted rock layers. Hard layers form steep steps (risers). Soft layers form
gentle slopes between them.

- **Thickness**: average thickness of one layer (default 30 m).
- **Variation**: how much the layers differ in thickness (0..1, default 0.5).
- **Hard ratio**: share of hard layers (default 0.4).
- **Riser**: how steep the risers of the hard layers are (default 0.7).
- **Tilt** and **Dip direction**: how steeply the layers dip (default 4°) and the compass
  direction they dip towards (default 90°, east).
- **Fold amount** and **Fold scale**: how far the layers bend up and down (default 40 m) and
  the size of the folds (default 3,000 m).
- **Distortion**: small wiggles of the layer edges (default 6 m).
- **Seed**.
- **Per block** (Blocks; off by default): cuts the ground into blocks. Each block moves and
  tilts its own layers, so the layers jump at the block edges, as at faults. When it is off,
  the result is the same as before this option was added.
  - **Block size**: the average width of one block (default 800 m).
  - **Block offset**: how far each block moves its layers up or down at most (default 60 m).
  - **Block tilt**: the largest extra tilt of the layers in one block (default 5°).

![Rock Layers, Per block off and on](../dev/m5/hl27-per-block.png)

*Left: Per block off (default). Right: Per block on, blocks of 400 m. The layers break at the
block edges.*

Outputs: the height; `layer_id` (the number of the layer; it can be negative);
`riser` (mask, 1 on the steep edges of hard layers); `hardness` (0.2 soft to 0.8 hard).
Mask and Strength change only the height, not the other outputs.

How it works: each point gets a strata height `s = h + tilt + folds + distortion`. The layer
boundaries are at irregular steps of `s`. Inside each layer the height is pulled towards the
layer's terrace level by a symmetric curve, steep for hard layers and soft for soft layers.
Where layers are thinner than a few pixels the effect fades out. `hardness` is averaged over
the layers a pixel spans, so it stays the same at every resolution.

Per block: the blocks are the cells of a Voronoi pattern (cellular noise). Each block adds its
own offset and its own tilt plane to `s`. Each block gets them from a hash of the block. Where a
block is smaller than about three pixels, the offsets and tilts fade out. A pixel on a block
edge takes `hardness` from the two blocks by the part of the pixel each block covers. The
volume rule keeps the average height, as in the default mode.

<!-- guide-tips -->
Tips:

- Use it to make benches and cliffs of layered rock.
- Connect Hardness to Hardness of Hydraulic Erosion, so that hard layers erode less.
- Tilt and Fold amount bend the layers.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node puts layers of hard and soft rock through the ground. Where a hard layer comes out, it makes a steep step. Between the steps the ground becomes almost flat. Then the node puts the average height back.
effect thickness: A higher value makes few, high steps. A lower value makes many small steps. Layers thinner than a few pixels show almost nothing.
effect variation: With 0 all layers have the same thickness. A higher value mixes thin and thick layers, so the steps are not regular.
effect hard_ratio: A higher value makes more steep steps and flatter ground between them. With 0 there are only soft waves on the slope.
effect riser: A higher value makes steeper steps and flatter benches. 0 removes the steps fully.
effect tilt: 0 keeps the steps level around a hill. A high value makes long, almost parallel steps that also cross flat ground.
effect dip_direction: Only when Tilt is more than 0. Turns the direction in which the layers go down.
effect fold_amount: A higher value bends the layers up and down, so a step climbs and falls along a slope. 0 keeps them straight.
effect fold_scale: Only when Fold amount is more than 0. A low value gives many small bends. A high value gives a few wide ones.
effect distortion: A higher value makes the step edges uneven and rough. With 0 the edges are clean.
effect seed: Gives other layers. The steps come at other heights.
effect per_block: On breaks the ground into blocks with straight edges. The steps do not meet at the edges, as at a fault.
effect block_size: Only when Per block is on. A lower value makes more and smaller blocks.
effect block_offset: Only when Per block is on. A higher value moves the layers of each block farther up or down. The steps then meet less well at the edges.
effect block_tilt: Only when Per block is on. A higher value gives each block its own direction of steps.
effect strength: 0 leaves the ground as it is. 0.3 gives weak steps. Above 1 the steps are higher than normal.
effect keep_scale: With thin layers you see almost no change. With thick layers a low value makes the steps lower and keeps the ground nearer to its old height.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the layers. On flat ground you see little.
port mask: The steps show only where the mask is white.
port height: The ground with steps.
port layer_id: The number of the layer at each place. Use it to give each layer its own color.
port riser: White on the steep steps of the hard layers. The Mask input does not cut this output.
port hardness: Bright on hard layers and dark on soft layers. Connect it to Hardness of an erosion node. The Mask input does not cut this output.
when: Use it for canyons, table mountains and cliffs with benches. Put it before Hydraulic Erosion, and use its Hardness there.
not: Do not use it for regular steps, such as rice fields. Step Terraces does that. Do not use it last, after erosion, when you want soft slopes.
similar surface.step_terraces: Makes equal steps. It has no hard and soft layers.
similar surface.surface_style: Makes layers, joints and soft material in one node.
similar compose.cliff_boost: Makes slopes steeper, but adds no layers.
look: Steps run around the hills, with flat benches between them.
try thickness: 150
try tilt: 15
try per_block: true
<!-- /guide-page -->

## Rock Joints

<!-- example: surface.rock_joints -->
![Rock Joints example](examples/surface.rock_joints.png)

*Example (`assets/examples/surface.rock_joints.terrane`): Two sets of joints split the rock into blocks.*
<!-- /example -->

Sets of cracks that cut the rock into blocks. The blocks are raised, lowered and tilted a
little against each other.

- **Sets**: number of joint directions, 2 or 3 (default 2).
- **Direction**: direction of the first set (default 30°).
- **Set angle**: angle between one set and the next (default 70°).
- **Spacing**: average distance between joints (default 50 m).
- **Stretch**: how long the joints run before they step aside, as a multiple of the spacing
  (default 3).
- **Jitter**: how irregular the pattern is (default 0.8). 0 gives an even grid.
- **Crack width** and **Crack depth**: the open cracks (default 3 m wide, 4 m deep).
- **Block offset** and **Block tilt**: how far blocks move up or down (default 3 m) and their
  largest tilt (default 3°).
- **Seed**.

Outputs: the height; `cracks` (mask, crack coverage of the pixel); `block_id` (0..1, a value
per block, nearest-neighbour when scaled). Mask changes only the height, not Cracks and Block id.

How it works: each set is a cellular pattern in a stretched and turned grid. The cracks are
the cell borders. A crack narrower than a pixel is spread over the pixel with the same area,
so the mean depth is the same at every resolution. When widened cracks would merge, the
crack depth turns into its mean over the area. Block offsets and tilts fade when the spacing
is below a few pixels.

<!-- guide-tips -->
Tips:

- Use it on rock to make blocks and cracks.
- Spacing sets the distance between the joints.
- Use the Cracks mask to color the cracks.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node draws two or three directions of cracks on the ground. The cracks cut the rock into blocks. Then each block moves a little up or down and tilts. The average height stays the same.
effect sets: 2 gives blocks with four sides. 3 adds a third direction of cracks, so the blocks are smaller and more pointed.
effect direction: Turns the full pattern of cracks.
effect set_angle: 90 gives almost square blocks. A low value gives long, narrow, slanted blocks.
effect spacing: A higher value makes larger blocks and fewer cracks. A low value makes a fine, rough surface.
effect stretch: A higher value makes long, straight cracks and larger height differences. 1 makes small blocks with short sides.
effect jitter: 0 gives a regular pattern. A higher value makes the blocks less equal.
effect crack_width: Only when Crack depth is more than 0. A higher value makes wide, soft cracks. When they are too wide, they run together. With 0 there are no cracks, only blocks.
effect crack_depth: Only when Crack width is more than 0. A higher value makes deep, dark cracks and a much rougher surface. 0 removes the cracks.
effect block_offset: A higher value makes large steps between the blocks. With 0 the blocks have the same level, but can still tilt.
effect block_tilt: A higher value turns the blocks to all sides, so the ground looks broken. With 0 they follow the slope.
effect seed: Gives another pattern of cracks. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives weak cracks. Above 1 the cracks are deeper and the steps are higher than normal.
effect keep_scale: With small blocks you see almost no change. With large, uneven blocks a low value makes their height differences smaller.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the cracks.
port mask: The cracks and blocks show only where the mask is white.
port height: The ground with blocks and cracks.
port cracks: White on the cracks. Use it to color them dark. The Mask input does not cut this output.
port block_id: One gray value for each block. Use it to give the blocks different colors.
when: Use it for bare rock, cliffs and rock floors that you see from near. Use a slope mask, so that only steep rock breaks.
not: Do not use it on soft hills, sand or grass. Do not use it when a pixel is larger than the blocks. You then see nothing or only noise.
similar surface.rock_layers: Cuts along level layers, not along standing cracks.
similar surface.surface_style: Has ready styles with joints.
look: Go closer. Lines cut the rock into blocks of different heights.
try block_tilt: 10
try sets: 3
<!-- /guide-page -->

## Fine Detail

<!-- example: surface.fine_detail -->
![Fine Detail example](examples/surface.fine_detail.png)

*Example (`assets/examples/surface.fine_detail.terrane`): Adds fine ridged detail to a smooth hill.*
<!-- /example -->

Small bumps or sharp little crests on the ground.

- **Kind**: Smooth (rounded bumps) or Ridged (sharp crests).
- **Scale**: size of the largest detail (default 25 m). Smaller detail is added down to the
  pixel size.
- **Amplitude**: height of the detail (default 1.5 m).
- **Roughness**: how strong the small detail is against the large (default 0.5).
- **Slope scale**: how much more detail steep ground gets than flat ground (default 0.7).
- **Seed**.

Detail smaller than 2 pixels is left out. When Scale is below 2 pixels the node changes
nothing.

<!-- guide-tips -->
Tips:

- Use it near the end of the height chain.
- Increase Slope scale to put more detail on steep ground.
- The average height is kept.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node adds small waves to the ground. It starts with the size in Scale and adds smaller ones down to the size of a pixel. Steep ground can get more of them. The average height stays the same.
effect kind: Smooth gives round, weak bumps. Ridged gives small sharp crests, and the ground looks rougher.
effect scale: A higher value makes wider bumps. A low value makes the ground rough and grainy. When Scale is smaller than two pixels, you see no detail.
effect amplitude: A higher value makes higher bumps. They reach only about half of this value above and below the ground, and less on flat ground.
effect roughness: A higher value makes the small bumps stronger and the large ones weaker. With a low value you see mostly bumps of one size.
effect slope_scale: 0 puts the same detail on all ground. With 1 flat ground stays almost smooth, and only slopes get detail.
effect seed: Gives other bumps of the same kind. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives weak bumps. Above 1 the bumps are higher than normal.
effect keep_scale: You see almost no change, because the bumps are small.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the detail.
port mask: Detail comes only where the mask is white.
port height: The ground with small bumps.
when: Use it as one of the last height nodes, for ground that you see from near. Use a high build resolution, so that the small bumps show.
not: Do not use it to make hills. Noise does that. Do not put it before the erosion nodes. Put it after them.
similar basic.noise: Makes the large hills, and can also be a detail layer.
similar surface.surface_style: Adds a full rock surface, not only bumps.
look: Go closer. The ground has small bumps. From far away you see almost no change.
try scale: 200
try amplitude: 12
try slope_scale: 0
<!-- /guide-page -->

## Deposit Smooth

<!-- example: surface.deposit_smooth -->
![Deposit Smooth example](examples/surface.deposit_smooth.png)

*Example (`assets/examples/surface.deposit_smooth.terrane`): Smooths the gentle slopes where sediment would settle; steep rock stays rough.*
<!-- /example -->

Loose material fills the hollows and rounds the bumps on gentle ground. Steep ground keeps
its shape.

- **Radius**: how far material spreads (default 40 m). Bumps and hollows smaller than this
  are smoothed.
- **Slope limit**: ground steeper than this keeps its shape (default 32°). The smoothing
  fades out over the 10° below it. A large Radius also changes steeper ground.

How it works: diffusion in flux form, so material only moves from one pixel to the next and
the total stays the same (to float rounding). Large radii use a box pyramid: the coarse
levels diffuse first and the change is added back level by level with a conservative
upsampling. Every pyramid level is aligned to the world grid, so tiles agree.

<!-- guide-tips -->
Tips:

- Use it after erosion to fill small hollows on gentle ground.
- Slope limit sets the slope above which the ground does not change.
- The volume stays the same.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node lets material move from bumps into hollows, as loose earth does. It does this only on gentle ground. Steep ground keeps its shape. No material is lost.
effect radius: A higher value removes larger bumps and fills larger hollows. A very high value also makes steep ground lower and more gentle.
effect slope_limit: A higher value also makes steeper ground smooth. A low value keeps more of the ground rough.
effect strength: 0 leaves the ground as it is. 0.3 gives a weak effect. Above 1 it goes too far and makes new, reversed bumps.
effect keep_scale: You see little change. A low value moves less material and keeps the large hills nearer to their old height.
effect slope_range: Only ground with a slope in this range changes. The node reads the slope of each small bump, so the edge of the area is uneven.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that you want to make smooth.
port mask: The ground becomes smooth only where the mask is white.
port height: The ground with smooth, gentle parts and rough, steep parts.
when: Use it after rock nodes or erosion, to get smooth valley floors. Use it where soil or sand must lie.
not: Do not use it to make all ground soft. Blur does that. Do not use a very large radius when the high rock must stay.
similar basic.blur: Makes all ground smooth, also the cliffs.
similar erosion.debris_settle: Lets loose material roll down and stop at the foot of a slope.
look: The gentle ground is clean. The steep rock still has its detail.
try radius: 300
try slope_limit: 50
<!-- /guide-page -->

## Step Terraces

<!-- example: surface.step_terraces -->
![Step Terraces example](examples/surface.step_terraces.png)

*Example (`assets/examples/surface.step_terraces.terrane`): Terraces 20 m high with sharp edges.*
<!-- /example -->

Flat treads and steep risers at regular height steps, like terraced hillsides or stepped
sediment.

- **Step height**: height of one step (default 20 m).
- **Sharpness**: how flat the treads and how steep the risers are (default 0.7). 0 leaves the
  slope as it is.
- **Offset**: moves every level up or down.
- **Level noise** and **Noise scale**: how far the terrace edges wander up and down (default
  4 m) and the size of that wandering (default 800 m).
- **Seed**.

Where steps are closer than a few pixels the effect fades out.

<!-- guide-tips -->
Tips:

- Use it on slopes to make flat steps.
- Step height sets the height of each step.
- Connect a mask to make terraces in one area only.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node divides the height into equal steps. It makes the ground flat at each step and steep between two steps. A noise moves the edges a little, so that they look natural. The average height stays the same.
effect step: A higher value makes few, high steps with broad flat parts. A low value makes many small ones. Steps closer than a few pixels disappear.
effect sharpness: 0 leaves the slope as it is. A higher value makes flatter steps with steeper sides. Above 0.7 the change is small.
effect offset: Moves all steps up or down, so the edges lie at other places. A move of one full Step height gives the same result as 0.
effect level_noise: With 0 the edges follow one height exactly. A higher value makes them go up and down along the slope.
effect noise_scale: Only when Level noise is more than 0. A low value makes short, rough waves in the edges. A high value makes long, calm bends.
effect seed: Only when Level noise is more than 0. Gives other bends in the edges. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives weak steps. Above 1 the flat parts start to slope the wrong way.
effect keep_scale: With small steps you see almost no change. With high steps a low value keeps the ground nearer to its old height.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the steps.
port mask: Steps come only where the mask is white.
port height: The ground with flat steps.
when: Use it for rice fields, open mines and stepped hills. Use a mask to put the steps on one slope only.
not: Do not use it for natural rock with hard and soft layers. Rock Layers does that. Do not use it for one flat place. Flatten Area does that.
similar surface.rock_layers: Makes uneven steps with tilt and folds.
similar path.flatten_area: Makes one area flat, inside a line.
look: The slopes are now stairs with flat steps.
try step: 200
try level_noise: 40
<!-- /guide-page -->

## Surface Style

<!-- example: surface.surface_style -->
![Surface Style example](examples/surface.surface_style.png)

*Example (`assets/examples/surface.surface_style.terrane`): The Desert rock style: layers, joints and weathering in one node.*
<!-- /example -->

One node for a ready-made rock surface. It runs a short chain of the nodes above. With `s` =
Scale and `a` = Age:

| Style | Chain |
|---|---|
| Layered rock | Rock Layers (thickness s) -> Deposit Smooth (radius s (0.3 + 1.5 a)) -> Fine Detail |
| Jointed rock | Rock Joints (spacing 1.5 s) -> Fine Detail |
| Weathered | Rock Joints (three sets, spacing 1.2 s) -> Deposit Smooth (radius s (0.4 + 1.6 a)) -> Fine Detail |
| Sediment-soft | Step Terraces (step 0.4 s, soft) -> Deposit Smooth (radius s (0.8 + 2 a)) -> Fine Detail |
| Alpine | Rock Joints (spacing 2 s, long joints, tilted blocks) -> Fine Detail (ridged) |
| Desert rock | Rock Layers (thickness 0.8 s) -> Rock Joints (spacing 3 s) -> Deposit Smooth (radius s (0.2 + a)) |

- **Style**: one of the six styles.
- **Scale**: size of the main features (default 40 m).
- **Age**: older surfaces are softer (default 0.3). Edges wear down and loose material fills
  the hollows.
- **Seed**, and the settings every node has. They go to every stage.

**Expand** (action): replaces the node with its chain of separate nodes. The result is the
same, to the bit. Use it to change one stage of a style.

<!-- guide-tips -->
Tips:

- Use it after the large shapes and before Hydraulic Erosion.
- Set Style to the rock that you want.
- Use Expand to see the nodes that it stands for.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node runs a short chain of surface nodes with ready values. Style decides which nodes it uses, such as Rock Layers, Rock Joints and Deposit Smooth. The Expand button puts these nodes in the graph.
effect style: Changes the kind of rock. Layered rock gives steps. Jointed rock gives blocks and cracks. Weathered gives small, worn blocks. Sediment-soft gives low, soft steps. Alpine gives large, tilted blocks and is the roughest. Desert rock gives steps with cracks.
effect scale: A higher value makes larger layers and blocks, and a stronger change. A low value makes many small ones.
effect age: A higher value makes softer steps and blocks in Layered rock, Weathered and Sediment-soft. In Desert rock the cracks disappear, but the high steps stay. It changes nothing in Jointed rock, and almost nothing in Alpine.
effect seed: Gives other layers and cracks. A higher value is not better.
effect strength: 0 leaves the ground as it is. 0.3 gives a weak rock surface. Above 1 the steps and blocks are stronger than normal.
effect keep_scale: You see little change. A low value keeps the ground nearer to its old height, so the steps are a little lower.
effect slope_range: Only ground with a slope in this range changes. 20 to 90 keeps gentle ground as it is.
effect slope_feather: Only when Slope range is not 0 to 90. A higher value lets the change fade out far outside the range. 0 gives a hard edge.
effect altitude_range: Only ground with a height in this range changes. The other heights keep their shape.
effect altitude_feather: Only when Altitude range does not contain all heights. A higher value lets the change also show far outside the range. 0 gives a hard edge.
port height: The ground that gets the rock surface.
port mask: The rock surface shows only where the mask is white.
port height: The ground with the rock surface.
when: Use it when you want rock quickly and do not want to set many values. Put it after the large shapes and before Hydraulic Erosion.
not: Do not use it when you need the Hardness, Riser or Cracks mask. Use Rock Layers or Rock Joints for that. Do not put it after Rock Layers. The two sets of steps then mix.
similar surface.rock_layers: Only the layers, with more settings.
similar surface.rock_joints: Only the blocks and cracks, with more settings.
similar surface.step_terraces: Only regular steps.
look: The full ground has a rock surface: steps, blocks or cracks.
try style: alpine
try scale: 80
try age: 1
<!-- /guide-page -->

## Speeds

Measured on a 4-core machine shared with other builds, so the numbers vary by about 30 %.

Bench (`cargo bench -p terrane-pack-surface --bench surface`), a 256 x 256 request of 4 m
pixels, ns per output pixel:

| Node | Exact path (Keep 120 m) | Coarse path (Keep 500 m) |
|---|---|---|
| Rock Layers | 340 | 2,000 |
| Rock Joints | 730 | 4,300 |
| Fine Detail | 90 | 500 |
| Deposit Smooth | 300 | 1,100 |
| Step Terraces | 180 | 900 |
| Surface Style | 1,100 to 5,000 | 11,000 to 52,000 |

Whole request of 1024 x 1024 pixels (4 m) through the CLI with the default Keep scale,
including the terrain: Rock Layers 0.9 s, Rock Joints 1.7 s, Fine Detail 0.5 s, Deposit
Smooth 0.6 s, Step Terraces 1.0 s; Surface Style 2.9 s (Sediment-soft) to 8.2 s (Weathered).

## Limits

- The coarse path computes the change over the request grown by three Keep scales. Small
  requests with a large Keep scale cost much more per pixel than large ones (see the table).
  A smaller Keep scale is faster.
- The `layer_id` and `block_id` maps are ids: they do not average between resolutions.
- Crack lines narrower than a pixel show as a faint coverage value in `cracks`.
