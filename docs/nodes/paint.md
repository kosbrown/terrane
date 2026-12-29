# Pack paint (N05)

Masks and heights you paint in the viewport with the Paint tool. Both nodes keep your strokes as
a list (a line with a radius, a hardness, a value and an opacity), not as pixels, so they stay
sharp at every resolution. All nodes run on the CPU; the CPU result is the reference.

A stroke changes the value under it by its op. Its effect fades from the centre line to the
radius; the hardness is the inner part with the full effect. Later strokes paint over earlier
ones.

| Tool | Stroke op | What it does |
|---|---|---|
| Paint | Paint | moves the mask towards the stroke value |
| Erase | Erase | moves back towards nothing painted (Sketch Height: the input or base) |
| Raise | Add | adds the value (metres) |
| Ridge | MaxWith | lifts the ground to at least the value (metres) |
| Carve | Subtract | removes the value (metres) |
| Flatten | FlattenTo | moves the ground towards the value (metres) |

Speeds are for the whole default world at 512 x 512 pixels of 32 m with a painting session of 40
strokes (60 points each, 3-6 km long, radius 250-1,450 m)
(`cargo bench -p terrane-pack-paint --bench paint`, test profile of the benches: optimised,
with debug assertions; measured on a shared 4-core machine under load, so the numbers are
upper bounds). The guideline (plan 2.3, rule 11) is 100 ns per pixel per core for point-by-point
nodes.

| Node | Type id | Locality | Speed (1 core) | Notes |
|---|---|---|---|---|
| Paint Mask | `paint.paint_mask` | Pointwise | 490 ns/px (no feather), 510 (300 m), 590 (3 km) | tag `paint-mask`; action Flatten strokes |
| Sketch Height | `paint.sketch_height` | Pointwise | 510 ns/px (naturalize 0), 520 (0.5) | maskable |

**Documented cost (rule 11).** Both nodes cost about (strokes over a pixel) x (segments of
those strokes within their radius) distance tests per pixel, so wide strokes drawn with many
points cost most. The bench layer is a heavy case (on average about 1.6 strokes over every
pixel, each with 20-35 points within its radius); a few strokes cost 10-50 ns per pixel (the harness measured 45 and 53 ns per pixel for
the test layers of 9 strokes). Pixels far from every stroke cost almost nothing. When a layer
gets slow, use Flatten strokes (Paint Mask).

## Paint Mask

<!-- example: paint.paint_mask -->
![Paint Mask example](examples/paint.paint_mask.png)

*Example (`assets/examples/paint.paint_mask.terrane`): A painted mask (forest strokes), feathered by 300 m.*
<!-- /example -->

A mask you paint with the Paint tool. Use it to limit any masked node to an area: the
"Paint..." entry of a mask input adds this node and starts the Paint tool.

- **Strokes**: the strokes you paint (Paint and Erase; values 0 to 1).
- **Feather** (metres): softens the edge. It is the width over which a straight edge goes from
  10 % to 90 %. 0 keeps the strokes as painted.
- **Invert**: gives the unpainted area instead.
- **Flatten resolution**: pixels across the world used by Flatten strokes.

**Flatten strokes** (button): turns the strokes into a raster at the flatten resolution and
removes them. Use it when a layer has very many strokes. At that resolution the mask does not
change at all; at other resolutions the raster is sampled smoothly. You can paint more strokes
on top afterwards. One undo step.

<!-- guide-tips -->
Tips:

- Select the node, then paint in the 3D view with the Paint tool.
- Connect Mask to the Area input of a node to limit it.
- Strokes stay sharp at each resolution.
<!-- /guide-tips -->

<!-- guide-page -->
how: You paint an area on the ground with the Paint tool. The painted area becomes white. The node keeps your strokes, so they stay sharp in a large build.
effect strokes: The strokes that you paint. More strokes add more white area, and Erase makes it black again. With no strokes the full mask is black.
effect feather: A higher value makes the edge wider and softer. A narrow stroke then also becomes gray in its middle. 0 keeps the strokes as you painted them.
effect invert: On makes the painted area black and all other ground white.
effect bake_res: The size that the button Flatten strokes uses. The mask does not change until you use this button.
port mask: White where you painted. Connect it to the Mask or Area input of another node.
when: Use it when you want to select an exact place by hand. Use it to make erosion, color or plants work in one area only.
not: Do not use it for areas that must follow the ground after a change. Band Select and Slope find these areas again.
similar basic.band_select: Selects an area by height or slope. You do not paint.
similar path.region_mask: Makes a mask from a closed line.
similar paint.sketch_height: You paint heights, not a mask.
look: Three painted strokes with a soft edge.
try feather: 2000
try invert: true
<!-- /guide-page -->

## Sketch Height

<!-- example: paint.sketch_height -->
![Sketch Height example](examples/paint.sketch_height.png)

*Example (`assets/examples/paint.sketch_height.terrane`): A mountain range sketched with a few strokes, then made natural.*
<!-- /example -->

Draw mountains, ridges, valleys and flats. Connect a height to paint on it, or leave the input
empty to start from a flat base.

- **Height** input (optional): the ground to start from.
- **Strokes**: the strokes you draw with Raise, Ridge, Carve and Flatten. Values are metres.
- **Base height** (metres): the start height without an input.
- **Profile**: the shape across a stroke. Smooth is soft; Sharp gives sharp crests and V-shaped
  cuts; Round gives broad round tops. Every profile meets the ground smoothly at the radius.
- **Naturalize**: adds natural ridges and gullies to what you drew. The more a place was raised
  or carved, the stronger the detail; ground you did not touch and flattened areas stay as they
  are.
- **Detail size** (metres): the size of the largest naturalize ridges.
- **Seed**: another naturalize pattern.

Where a Ridge stroke meets ground of about its own height, the two blend smoothly (no crease).

<!-- guide-tips -->
Tips:

- Select the node, then draw in the 3D view with the Paint tool.
- Connect a height to Height to draw on it.
- Increase Naturalize to make the shapes look less drawn.
<!-- /guide-tips -->

<!-- guide-page -->
how: You draw strokes with the Paint tool. Each stroke raises, cuts or levels the ground around it. Naturalize then adds ridges to the places that you changed.
effect strokes: The strokes that you draw. Without strokes the ground does not change. Without a Height wire it is then flat.
effect base: Only when Height has no wire. Moves the ground around the strokes up or down. The tops of Ridge strokes stay at the height that you drew.
effect profile: Changes the shape across a stroke. Sharp gives narrow crests. Smooth gives wider, softer ridges. Round gives the broadest tops, and it moves the most ground.
effect naturalize: A higher value adds stronger ridges and gullies to the strokes. With 0 the shapes stay smooth and look drawn. Ground without strokes does not change.
effect detail_size: Only when Naturalize is more than 0. A low value gives many small, steep bumps. A high value gives a few large ones.
effect seed: Only when Naturalize is more than 0. Gives another pattern of ridges on the same strokes. A higher value is not better.
port height: The ground that you draw on. Without a wire you start from flat ground at Base height.
port fx.mask: Shows the strokes only where the mask is white. In the black areas you get the Height input. It works only when Height has a wire.
port height: The ground with your strokes.
when: Use it when you want a ridge or a valley at one exact place. Use it to add one shape to a finished ground.
not: Do not use it for the full terrain of a large map. Noise and Landform need less work. Do not use it to select an area. Paint Mask does that.
similar landform.landform: Makes one large shape from settings, without drawing.
similar path.profile_sweep: Makes a ridge or a cut along a path. You can move the path later.
similar paint.paint_mask: You draw a mask, not a height.
look: The ridges that you drew stand on the ground. Their sides have small ridges.
try profile: round
try naturalize: 1
try detail_size: 150
<!-- /guide-page -->
