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
