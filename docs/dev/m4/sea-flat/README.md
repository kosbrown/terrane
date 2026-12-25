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
- Rivers keep their sloping surface. A wet texel whose surface differs from that of a wet
  neighbour by more than a few f32 steps (`STANDING_TOLERANCE`) is sloping water. The step is
  that of the larger of the surface and the depth: the depth of a sea (level minus ground, in
  f32) has the step of the depth, so a low sea over a deep floor is still one level (test
  `a_low_sea_over_a_deep_floor_is_flat`: a sea 1.3 m above zero over a floor about 1100 m deep). It holds its
  depth, not its surface, and a second flag bit marks it. Its water stands on the terrain: the
  vertex height is the mesh height plus the depth, and the depth alone decides where it shows,
  as before the fix. A quad that mixes the two kinds blends them (a river mouth).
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

## Rivers far from the camera

The first version of the fix drew all water at the surface height and cut it with the sampled
terrain. Far from the camera the mesh and the sampled terrain are averages over a valley, so they
are higher than a narrow river on its floor: the river went below them and did not show. Test:
`a_narrow_river_in_a_valley_shows_far_from_the_camera` (a river 80 m wide and 1.5 m deep in a V
valley, looked at up the valley). Water pixels of the views:

| View | Before the sea fix | Sea fix only | Sea fix and sloping water |
| --- | --- | --- | --- |
| Mid distance | 1766, no gaps | 1591, 12 rows without river | 1766, no gaps |
| Far | 186, no gaps | 23, 6 rows without river | 186, no gaps |

The sea and the lakes did not change (`water_surface.rs` gives the same numbers, the goldens did
not change).

## Files

- `before-after.png`: the sheet (lit view and error map of each view, before and after).
- `before-*.png`, `after-*.png`: the single views and their error maps (white: at the level, red:
  above, blue: below, full colour at 20 m).
- `river-before-after.png`, `river-far-enlarged.png`: the river views before the sea fix, with
  the sea fix only, and with sloping water.
- `golden-v2_water_persp.png`, `golden-v2_water_iso.png`: the two re-blessed terrane-view V2
  goldens (old, new, changed pixels in red). Only coast pixels change.

## Known limits

- Where two bodies at different levels are very near (a thin ridge between a lake and the sea),
  a coarse triangle that crosses the line between their extended levels is not flat.
- At a river mouth the sea texels next to the river are sloping water, so the sea is not
  exactly flat there (about one texel). A lake surface of Flood "Smooth over mask" is sloping
  water too, so it stands on the mesh as before the fix.
- The water image of an 8192 px world takes about 3 s on one thread (a job, off the UI thread).
  The job keeps four images of the texel size (surface, depth, kind, distance to the water):
  about 180 MB for a 4096 x 4096 px image, against 67 MB for the image itself.
- At far LOD the terrain mesh can be lower than the sampled terrain height near the coast. There
  a thin band of mesh below the level shows without water.
- The CPU reference renderer (`terrane-light` camera_render) did not change. It draws the water at
  full resolution as height plus depth, so its sea was flat already.
