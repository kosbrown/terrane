# Pack compose (N08)

Nodes that put terrains together: stack layers, move a field, and move detail from one terrain
onto another. All nodes run on the CPU; the CPU result is the reference.

| Node | Type id | Locality | Speed (1 thread, test build) | Notes |
|---|---|---|---|---|
| Layer Stack | `compose.layer_stack` | Pull | about 90 ns/px per layer (125 with 8 layers) | outputs `height`, `coverage_0..7` |
| Placement | `compose.placement` | Pull | about 60 ns/px per connected input (bicubic), 35 bilinear, 30 nearest | inputs `height`, `mask`, `scalar`, `color` |
| Detail Transfer | `compose.detail_transfer` | Halo | 65 ns/px plain, 210 with Match amplitude or Slope adapt, 650 at a 30 px detail scale | keeps the target volume in Add mode |

Speeds: 1024 x 1024 pixels of 16 m on the 4-core development machine, one thread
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

Builds a terrain from layers. Connect a **Base** (optional, zero when empty) and any number of
**Layers**. Each layer can have a mask in **Layer masks** (same slot number). The list
**Layers** has one entry per layer; the first entry is the bottom layer. Slots without an entry
use the entry defaults.

Per layer:

- **Name**: only a label.
- **Visible**: off skips the layer. **Solo**: when any layer is solo, only solo layers are used.
- **Blend mode**: **Add** raises, **Subtract** cuts, **Max** keeps the higher, **Min** the lower,
  **Replace** puts the layer on top, **Multiply** scales the height below by the layer value.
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

## Placement

Moves, turns and scales a field. Connect a **Height**, a **Mask**, a **Scalar** map or a **Color**
map (any of them); each comes out placed the same way on the output of the same name. Outputs
without a connected input are zero (the height output is then the z offset).

- **Transform**, **Edge**, **Filter**: see above.
- **Z scale**, **Z offset**: the height output is `coverage * z_scale * height + z_offset`.
  Masks are kept in 0..1.

## Detail Transfer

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
