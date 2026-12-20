# Pack basic (N01)

The basic building blocks: a noise source, simple arithmetic on fields, masks from height or
slope, a blur, a band equalizer (Frequency Bands), the Convert node the graph inserts between kinds, and the Output node that marks
what a build writes. All nodes run on the CPU; the CPU result is the reference. Noise and Blur
get GPU kernels later (GP3, GP4a), which must match the CPU result.

Speeds are for one CPU core, 1024 x 1024 pixels of 16 m, measured on the 4-core development
machine (`cargo test -p terrane-pack-basic --test speed -- --ignored --nocapture`). "Release" is
an optimised build without debug assertions; "test build" is the dev profile the quick tests use.
The guideline (plan 2.3, rule 11) is 100 ns per pixel per core for point-by-point nodes.

| Node | Type id | Locality | Speed (release) | Notes |
|---|---|---|---|---|
| Noise | `basic.noise` | Pointwise | 54 ns/px defaults | can be slower, see below |
| Constant | `basic.constant` | Pointwise | about 2 ns/px | |
| Field Math | `basic.field_math` | Pointwise | about 3 ns/px | maskable |
| Mask Blend | `basic.mask_blend` | Pointwise | about 3 ns/px | |
| Remap | `basic.remap` | Pointwise | about 3 ns/px | maskable |
| Clamp | `basic.clamp` | Pointwise | about 2 ns/px | maskable |
| Invert | `basic.invert` | Pointwise | about 2 ns/px | maskable |
| Band Select | `basic.band_select` | Halo (1 px by slope) | about 10 ns/px | |
| Convert | `basic.convert` | Pointwise | about 4 ns/px per output | tag `convert` |
| Blur | `basic.blur` | Halo (3 x radius) | 10 ns/px at 6 px radius, 57 ns/px at 48 px | grows with the radius |
| Output | `basic.output` | Pointwise | about 4 ns/px | tag `output` |
| Frequency Bands | `basic.frequency_bands` | Pull | about 100 ns/px, 6 changed bands; 11 ns/px one band | M2.5 (HR2); label awaiting approval |

## Noise

Makes a height field from noise. Use it as the start of most terrains. The pattern is fixed to
world positions, so it does not move when you change the resolution or build in tiles.

- **Kind**: fBm gives rolling hills. Ridged gives sharp crests. Billow gives round hills and
  sharp valleys. Cellular gives cells around random points.
- **Basis** (not for Cellular): the noise inside each octave. Gradient is smooth, Value is
  blockier, Simplex has fewer grid lines.
- **Period**: size of the largest features in metres.
- **Octaves**, **Lacunarity**, **Roughness** (not for Cellular): how many layers of detail, how
  much smaller each layer is, and how strong it is.
- **Cell Value**, **Jitter** (Cellular only): Nearest gives pits that rise away from each point,
  Second nearest gives domes, Edge gives ridges along the cell borders. Jitter 0 gives a grid.
- **Warp**: bends the pattern by up to this many metres. 0 is off.
- **Amplitude**, **Base**: the height from the lowest to the highest point, and the height of
  the lowest point. The result lies between Base and Base + Amplitude.

How it is computed (the reference for the GPU kernel): the world position of each pixel centre
in fixed point (`terrane_core::noise`), optionally warped (`noise::warp`, 4 gradient octaves at
the same period), then the fractal sum `noise::fbm` (about -1..1) mapped to `u = 0.5 n + 0.5`, or
the cellular distance `noise::cellular` (F1, 0.625 F2 or F2 - F1, each at most 1); the height is
`base + amplitude * u`. Details in the module docs of `crates/packs/terrane-pack-basic/src/noise.rs`.

**Cost.** The defaults (fBm, gradient, 8 octaves) take about 54 ns per pixel in release builds.
The cost grows with the octave count and with Warp, and depends on the basis:

| Setting | Release | Test build |
|---|---:|---:|
| defaults (gradient, 8 octaves) | 54 | 179 |
| 6 octaves | 38 | 127 |
| 16 octaves | **188** | 430 |
| value basis, 8 octaves | 40 | 42 |
| simplex basis, 8 octaves | 87 | 310 |
| ridged or billow, 8 octaves | 54 | 179 |
| cellular, period 4000 m | 45 | 41 |
| cellular, period 200 m | 86 | 82 |
| fBm with Warp | **124** | 366 |
| cellular with Warp | 100 | 223 |

So more than about 12 gradient octaves, simplex sums at small pixel sizes, and any Warp go above
the 100 ns guideline. The test build is about 3x slower for the gradient and simplex bases,
because terrane-core keeps overflow checks there; the node's conformance bound is 250 ns in test
builds and 100 ns in release builds.

## Constant

Gives the same value everywhere: a flat height (metres) and a flat mask (0 to 1). Use it as a
base or as a value for Field Math.

## Field Math

Combines two fields point by point: Add, Subtract, Multiply, Max, Min, Smooth Max, Smooth Min,
Average or Difference (the size of A minus B). B accepts a height, a mask or a scalar; without B
the node uses B Value. Smooth Max and Smooth Min round the seam where A and B meet; Smoothness is
the width of that seam in metres (`ops::smooth`). The result can be painted in with the mask.

## Mask Blend

Mixes two heights with a mask: A where the mask is 0, B where it is 1, a smooth mix in between.
Strength scales the mask; Invert Mask swaps the parts.

## Remap

Moves the heights from Input Low..Input High to Output Low..Output High, through a curve. With
Clamp on, the result stays between Output Low and Output High; with Clamp off, heights outside
the input range continue along the straight line through the curve's ends.

## Clamp

Keeps heights between Low and High. Smoothness rounds the edges of the cut (0 is sharp). Use it
to cut flat tops or to fill deep holes.

## Invert

Turns heights upside down. Around World height range swaps the lowest and highest height of the
world; Around Pivot height mirrors the heights at the pivot.

## Band Select

Makes a mask of the places whose height (metres) or slope (degrees) lies between Low and High:
1 inside the band, 0 outside, with a soft edge Falloff wide. Invert selects everything outside.
By slope it reads one pixel around each pixel (Horn gradient).

## Convert

Turns one kind of field into another: height, mask, scalar or colour. The graph adds it for you
when you connect two kinds that do not fit. A mask becomes a height across the world height range
(or a custom range); a height becomes a mask the same way; a colour becomes its brightness; a
height or mask becomes a grey colour. When several inputs are connected the first of height,
mask, scalar, colour is used. Without an input every output is zero and the node says so.

## Blur

Smooths the heights with a Gaussian blur. Radius is the standard deviation in metres; the blur
reaches about three times as far. Small radii remove noise; large radii keep only the broad
shapes. The cost grows with the radius (about 10 ns per pixel at a radius of 6 pixels, 57 ns at
48 pixels). When the reach is more than 512 pixels the program blurs a coarser copy and scales it
up, and says so. The result can be painted in with the mask.

## Frequency Bands

A band equalizer for heights. The node splits the height into up to 8 bands of detail, from fine
to coarse, and gives each band its own weight: boost the big shapes, soften the middle detail or
sharpen the fine detail in one node. The label and type id are proposed in `docs/names.md`
(2026-12-20) and wait for the user's approval.

**Method.** A Laplacian pyramid (Burt and Adelson 1983, "The Laplacian Pyramid as a Compact Image
Code") that is not decimated and whose scales are fixed in world metres, so a band looks the same
in every tile and at every preview resolution. With the Gaussian low-pass `LP_k` of standard
deviation `sigma_k = Finest Scale x 2^k` metres and `LP_-1` = the input:

```text
band_k = LP_(k-1) - LP_k              band 1 (k = 0) holds the detail finer than Finest Scale
rest   = LP_(n-1)                     the broad shape coarser than the last band; never changed
out    = in + mask x sum((w_k - 1) x band_k)
```

With every weight at 1 the output has exactly the input's bits. A low-pass is only computed when
a band next to it has a weight other than 1, so unchanged bands cost nothing.

| Parameter | Id | Range | Meaning |
|---|---|---|---|
| Finest Scale | `base_scale` | 1 to 5,000 m (default 50) | the scale between band 1 and band 2; each further band is twice as coarse |
| Bands | `bands` | 1 to 8 (default 6) | how many bands; what is coarser than the last band stays as it is |
| Band 1 ... Band 8 | `band_1` ... `band_8` | 0 to 3 (default 1) | weight of the band: 0 removes it, 1 keeps it, above 1 boosts it |

Inputs: **Height**, **Mask** (optional; fades the change in, 1 where there is no mask).
Outputs: **Height**, **Removed** (a Scalar in metres: input minus result; negative where the
node added height).

Examples (the goldens, Finest Scale 128 m on the default world): big shapes `1, 1, 1, 1.3, 1.8,
2.2`; soft middle `1, 1, 0.3, 0.2, 0.4, 1`; sharp detail `2.6, 2.0, 1.4, 1, 1, 1`.

**Tiles and resolution (Pull).** A low-pass of up to 48 pixels at the request's pixel size is the
exact Gaussian (it reads 3 sigma around the request). A coarser one reads a world-aligned coarse
level of the input, blurs it there by 24 to 48 coarse pixels and scales it up with Catmull-Rom, as
the volume rule of the surface nodes does (plan 3.6). Tiles equal the whole: at 4,096 px in
2,048 px tiles the result was bit-equal in the test.

**Cost.** CPU only (no GPU kernel in M2.5). The cost grows with the number of changed bands and
with the size of the exact low-passes: one thread on 1024 x 1024 pixels of 16 m (test build, packs at opt-level 3) took 11 ns per pixel with only band 1 changed, 92 ns with six bands from 16 m changed (all exact), 100 ns with six bands from 50 m (two from coarse levels) and 112 ns with eight bands. The worst case is a band whose low-pass is just under 48 pixels (about 57 ns for that band alone, as for Blur). Memory: one field per computed low-pass plus the
input grown by the largest exact halo (up to 144 px on each side).

**Limits.** The bands of a Gaussian pyramid overlap with their neighbours: a weight on one band
also changes the next finer and the next coarser band a little (in the spectral test a weight of 2
on one band changes the power two bands away by less than 20 %). Weights far above 1 on the
finest band make pixel noise sharper too. A Finest Scale below about one pixel leaves band 1
nearly empty at that preview resolution.

## Output

Marks a result for the build and sets how it is written. In the graph it passes its inputs
through unchanged. Its settings (`terrane_pack_basic::output::ExportSettings`):

| Setting | Id | Values |
|---|---|---|
| Write | `port` | Height, Mask, Color, Points |
| Name | `name` | base file name; empty means `terrain` |
| Format | `format` | PNG, WebP, TIFF, OpenEXR, RAW, OBJ mesh, PLY mesh, CSV points, PLY points |
| Depth | `depth` | 8-bit, 16-bit, 16-bit float, 32-bit float |
| Layout | `layout` | Single file, Tiles |
| Tile Size | `tile_size` | 16 to 16384 pixels (2^n + 1 sizes work with Shared Edge) |
| Shared Edge | `shared_edge` | tiles repeat their border row and column |
| Rows Go North | `y_up` | tile rows counted from the south |
| Naming | `naming` | tokens `{name} {channel} {x} {y} {row} {col} {lod}`; empty means `{name}` or `{name}_{x}_{y}` for tiles |
| Height Scale | `normalization` | World height range, Measured range |
| Skirt | `skirt` | walls around a mesh down to its lowest point |

Combinations that cannot be written are shown as notices (and the build refuses them): WebP and
CSV/PLY points for heights, meshes for anything but heights, points only as CSV or PLY points,
colours only as PNG, WebP, TIFF (8-bit) or OpenEXR, depths a format cannot hold (PNG 8/16-bit,
TIFF 8/16/32-bit float, OpenEXR 16/32-bit float, RAW 16-bit or 32-bit float), tiles of meshes or
points, tile names without `{x}` and `{y}` (or `{row}` and `{col}`), folders or unknown tokens in
the naming pattern, and names with other characters than letters, digits, `-`, `_` and `.`.
