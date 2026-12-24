# Flat water bodies: the sea and the lakes at one level

Owner report: "if sea level is raised, it should be a smooth layer". It was not smooth.

## Cause

The water pass (`crates/terrane-view/src/water.rs`, `shaders/water.wgsl`) drew the CDLOD nodes a
second time. The height of each water vertex was the height of the terrain mesh at that vertex
plus the water depth from a separate depth image:

    z = cdlod_surface(v, node).z + water_depth(xy)

The mesh height comes from the LOD level of the node (coarser far from the camera, mixed in the
morph zones). The depth comes from the true heights at the resolution of the depth image. The two
do not agree, so a "flat" sea followed the LOD errors of the mesh: stripes up to 47 m high at
exaggeration 1 and 115 m at exaggeration 3 in a low oblique view. At the coast the bilinear depth
mixed wet and dry texels, so the edge was ragged.

## Fix

- The water image now holds the **surface height** (ground plus depth, in drawn units), not the
  depth. `WaterMap::new` computes it on the CPU from the depth and the ground under it, at the
  pixels of the depth. For a sea or a flooded lake this is one value.
- A texel of a downsampled image takes the mean surface of its **wet pixels only**, so a coast
  texel keeps the level of its body.
- Dry texels take the surface of the nearest wet texel (two chamfer passes). A triangle that
  crosses the coast then stays at the level of the body too.
- The vertex shader sets `z = surface(xy)`. It does not use the mesh height. The bilinear
  interpolation of one constant value is that value, at every LOD.
- The fragment shader computes the depth as the surface minus the terrain height that the
  terrain pass samples at the pixel (`height_lod`, not the coarse mesh height). It discards pixels
  shallower than the minimum depth, so the true terrain cuts the coast.
- Water is only allowed on wet texels and on a ring of 2 texels around them. The flag is the
  lowest mantissa bit of each texel, so the image stays one `R32Float` (the same memory). Ground
  below the level of a lake but outside it (behind a ridge) stays dry.
- Rivers keep their sloping surface: ground plus depth is smooth along them.
- The app (`crates/terrane-app/src/render_bridge.rs`) gives the ground to the water job: the
  height that the depth came with (the same rung), or else the terrain on screen. The vertical
  exaggeration applies to both.
- New test probe (`DisplaySettings::water_probe`): the water pass writes the f32 height of each
  water pixel. Two renders give all 32 bits. `tests/water_surface.rs` uses it.

## Numbers

Test: `crates/terrane-view/tests/water_surface.rs`. Rolling test terrain of 1024 x 1024 px of
16 m, sea at 50 % of the height range, 640 x 400 px, no MSAA, lavapipe. Error = drawn surface
height minus sea level (times the exaggeration) over all water pixels.

| View | Before: min / max / std | After: min / max / std |
| --- | --- | --- |
| Low oblique, exaggeration 1 | -12.01 m / +47.09 m / 2.29 m | -0.31 mm / +0.31 mm / 0.08 mm |
| Low oblique, exaggeration 3 | -9.40 m / +115.33 m / 9.28 m | -1.22 mm / +0.73 mm / 0.28 mm |
| Coast close-up, exaggeration 1 | -0.03 m / +19.81 m / 0.49 m | -0.24 mm / +0.24 mm / 0.06 mm |
| Coast close-up, exaggeration 3 | -0.08 m / +60.15 m / 2.03 m | -1.22 mm / +0.73 mm / 0.26 mm |

After the fix the error is a few f32 steps of the level (the rasteriser interpolates the height
of each pixel). The test limit is 1e-6 of the height range (2.2 mm and 6.6 mm).

## Files

- `before-after.png`: the sheet (lit view and error map of each view, before and after).
- `before-*.png`, `after-*.png`: the single views and their error maps (white: at the level, red:
  above, blue: below, full colour at 20 m).
- `golden-v2_water_persp.png`, `golden-v2_water_iso.png`: the two re-blessed terrane-view V2
  goldens (old, new, changed pixels in red). Only coast pixels change.

## Known limits

- Where two bodies at different levels are very near (a thin ridge between a lake and the sea),
  a coarse triangle that crosses the line between their extended levels is not flat.
- At far LOD the terrain mesh can be lower than the sampled terrain height near the coast. There
  a thin band of mesh below the level shows without water.
- The CPU reference renderer (`terrane-light` camera_render) did not change. It draws the water at
  full resolution as height plus depth, so its sea was flat already.
