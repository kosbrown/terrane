# Pack rock (N07)

Large rock forms: faceted rock masses that stand out of the ground, gullies cut down the
slopes, and three rock presets for the Rock Layers and Rock Joints nodes of the surface pack.

**Where it runs.** All nodes run on the CPU. Results do not depend on the thread count or on
the tiling. The patterns are fixed to world positions, so a tile of a region gives the same
result as the same part of the whole region.

| Node | Type id | Locality | Inputs | Outputs |
|---|---|---|---|---|
| Rock Masses | `rock.rock_masses` | Pull | height, mask (optional) | height, rock |
| Gully Carve | `rock.gully_carve` | Pull | height, mask (optional) | height, gullies |
| Branching Gullies | `rock.branching_gullies` | Pull | height, mask (optional) | height, gullies |

## Rock Masses

<!-- example: rock.rock_masses -->
![Rock Masses example](examples/rock.rock_masses.png)

*Example (`assets/examples/rock.rock_masses.terrane`): Faceted rock masses stand out of a gentle slope.*
<!-- /example -->

Places large rock masses with flat, faceted sides on the ground. They sit on a loose grid,
lean with the slope and merge smoothly where they touch. This node adds material: the
average height goes up.

How it works:

1. The world is cut into square cells (the **Spacing**). A cell holds a rock mass when a
   random number of the cell is below **Density** times the mask at the rock's centre. The
   centre moves randomly inside the cell.
2. The ground height and slope under each centre are read from a coarse copy of the input
   height (pixels of at most a quarter of the spacing, aligned to the world). Every tile and
   every request reads the same coarse pixels, so a rock mass is the same everywhere.
3. A rock mass is a convex solid: several flat walls around it (the **Facets**) and a flat top
   that can tilt. Its base sits a little below the ground (**Sink**) and leans with the ground
   (**Follow slope**).
4. All rock masses and the ground are joined with a smooth maximum (**Blend**). The output is
   never lower than the input.

Settings:

- **Spacing**: size of the grid cells, in metres (default 300 m). Each cell holds at most one
  rock mass.
- **Density**: share of the cells that hold a rock mass (0..1, default 0.5). The mask scales
  it.
- **Size**: radius of a rock mass as a part of the spacing (default 0.4).
- **Height**: largest height of the rock masses above the ground (default 60 m). Narrow rocks stay
  lower.
- **Height variation**: how much the heights differ (0..1, default 0.5).
- **Facets**: number of flat sides (4..12, default 7).
- **Wall angle**: steepness of the sides (default 65°; each wall is up to 20° less steep).
- **Top tilt**: largest tilt of the top surface (default 10°).
- **Follow slope**: how much a rock mass leans with the ground under it (0..1, default 0.6).
- **Sink**: how deep the base sits below the ground, as a part of the height (default 0.3).
- **Blend**: width of the smooth join between rock masses and with the ground (default 8 m).
- **Roughness**: height of small bumps on the rock surface (default 2 m).
- **Seed**: picks another random layout.

Outputs: **height**, and **rock** (1 on the rock masses where they stand above the ground,
with a soft edge of about half a rock radius; 0 elsewhere).

Limits: the walls of a rock mass stop half its height below the ground under its centre. On
ground steeper than the wall angle with **Follow slope** near 0, the lower end of a wall can
show as a small step.

<!-- guide-tips -->
Tips:

- Use it to put large rocks on the ground.
- Connect a mask to put rocks in one area only.
- Use the Rock mask to color the rock.
<!-- /guide-tips -->

## Gully Carve

<!-- example: rock.gully_carve -->
![Gully Carve example](examples/rock.gully_carve.png)

*Example (`assets/examples/rock.gully_carve.terrane`): Parallel gullies run down the steep slopes.*
<!-- /example -->

Cuts gullies and small rills down the slopes. The gullies follow the downslope direction and
fade out on flat ground. The material is spread back nearby, so the average height is kept.

How it works:

1. The input height is smoothed (**Flow scale**); its slope gives the downslope direction and
   the steepness.
2. A noise is stretched along the slope (**Stretch** times the **Spacing**). It is sampled in
   the two nearest of 16 fixed directions and the two are blended by the angle, so the gullies
   follow curving slopes. A gully lies where the noise crosses zero (**Width**,
   **Sharpness**). **Rills** add finer sets of smaller gullies. **Meander** bends them
   sideways.
3. Gullies start on ground steeper than **Min slope** and reach full depth over
   **Slope feather** degrees.
4. The cut goes through the volume rule (`ops::volume`, as in the surface pack): the change is
   `d = mask x strength x (cut height - height)`, and the output is `height + d - lowpass(d)`
   with a Gaussian of the **Keep scale**. The average height over areas of about the keep
   scale stays as it was, also with a painted mask.

When gullies are closer together than about 3 pixels they fade out. The cut is measured from
the average gully profile, so a faded gully set leaves the height as it was, and near and far
views agree.

Settings:

- **Depth**: depth of the main gullies (default 8 m).
- **Spacing**: distance between gullies (default 120 m).
- **Stretch**: length of the gullies along the slope, as a multiple of the spacing (default 5).
- **Width**: width of a gully as a part of the spacing (default 0.25).
- **Sharpness**: shape of the cut, round (low) to sharp V (high) (default 1.5).
- **Rills**: number of finer gully sets (0..3, default 1). Each is 2.5 times closer and 0.4
  times as deep as the one before.
- **Meander**: how much the gullies bend sideways (0..1, default 0.3).
- **Min slope** and **Slope feather**: gullies start above this slope and grow to full depth
  over the feather (defaults 8° and 8°).
- **Flow scale**: smoothing used to find the downslope direction (default 150 m). Larger
  values give straighter gullies. A very large value can remove gullies, because the smoothed slope
  is then below Min slope.
- **Seed**: picks another random pattern.
- **Strength** (Volume): how much of the change is applied (0..2, default 1).
- **Keep scale** (Volume): the removed material is put back over areas of about this size
  (default 400 m).

Outputs: **height**, and **gullies** (the gully pattern, 0..1, times the slope weight and the
mask; where the gullies fade out it shows their average).

Measured error of the kept average (|mean change| / mean |d| on a compact hill, with and
without a painted disc mask): exact path below 1e-7, coarse path below 5e-3. Bounds of the
tests: 1e-4 and 1e-2.

<!-- guide-tips -->
Tips:

- Use it on slopes to cut gullies and rills.
- Min slope stops the gullies on flat ground.
- The average height is kept.
<!-- /guide-tips -->

## Branching Gullies

<!-- example: rock.branching_gullies -->
![Branching Gullies example](examples/rock.branching_gullies.png)

*Example (`assets/examples/rock.branching_gullies.terrane`): Branching gullies cut into the slopes of a dome.*
<!-- /example -->

Cuts branching gullies into the slopes at several sizes (package HL7). Each finer set of
gullies follows the slopes of the larger ones, so the small gullies branch off the big ones
like eroded hillsides. Fast, without a simulation; the average height is not kept exactly (use
Gully Carve for one set of gullies with the volume rule).

How it works:

1. The input height is smoothed (**Flow scale**); its slope is the start of the *accumulated
   slope*.
2. For each of the **Octaves**, from the largest gullies (**Spacing**, **Depth**) to finer
   ones (half the spacing, **Roughness** times the depth each), a stripe pattern is laid
   along the accumulated slope. The stripes are *phasor noise* (Tricard et al. 2019): many
   small random wave patches, summed so that the stripes keep an even contrast and end or
   fork smoothly. **Stretch** sets how far a stripe runs straight down the slope.
3. The stripe profile (**Sharpness**: 1 gives even V valleys and ridges, higher values
   narrow valleys between round ridges) has an average of zero, so the average height stays
   about the same.
4. Half of the slope of each set is added to the accumulated slope. The next, finer set
   therefore runs down the walls of the coarser gullies and joins them at an angle: the
   gullies branch.
5. Gullies start on ground steeper than **Min slope** and reach full depth over
   **Slope feather** degrees, measured on the accumulated slope. The mask scales the cut.

A set whose spacing is below about 3 pixels fades out; as its average is zero, near and far
views agree.

Settings:

- **Depth**: depth of the largest gullies (default 20 m).
- **Spacing**: distance between the largest gullies (default 400 m).
- **Octaves**: number of gully sets (1..8, default 4).
- **Roughness**: depth of each finer set as a part of the one before (default 0.5).
- **Stretch**: how far a gully runs straight before it bends or ends, as a multiple of its
  spacing (1..6, default 3).
- **Sharpness**: shape of the cut (1..4, default 1.5).
- **Min slope** and **Slope feather**: defaults 4° and 8°.
- **Flow scale**: smoothing used to find the downslope direction (default 300 m). A very large
  value can remove gullies, because the smoothed slope is then below Min slope.
- **Seed**: picks another random pattern.

Outputs: **height**, and **gullies** (how deep the cut is below the average, 0..1 of the
depth).

The licence check of the reference shader is in `docs/research/hl7-licence.md`; the node is
built from the phasor-noise paper only.

<!-- guide-tips -->
Tips:

- Use it on mountain slopes for a fast eroded look.
- Use Hydraulic Erosion when you need real valleys.
- Connect a mask to limit the gullies to one area.
<!-- /guide-tips -->

## Rock presets

Parameter sets for the surface pack's Rock Layers and Rock Joints, addressed by type id (the
rock pack does not depend on the surface pack). Each preset is a chain Rock Layers -> Rock
Joints. In code: `terrane_pack_rock::presets::{PRESETS, preset(id)}`; `RockPreset::patch_for`
gives the chain as a graph patch for a document.

| Preset | Id | Rock Layers | Rock Joints |
|---|---|---|---|
| Sandstone-like | `sandstone_like` | thick (25 m), uneven beds, 60 % hard, gentle risers | 2 sets at 85°, 80 m apart, wide (4 m) deep (8 m) cracks: large blocks |
| Limestone-like | `limestone_like` | thin (8 m), even beds, 70 % hard, sharp risers | 2 sets at right angles, 25 m apart, narrow deep cracks |
| Layered rock | `layered_rock` | 15 m beds, half hard, tilted 12° and folded | 3 sets 40 m apart, offset and tilted blocks |

## Speed

Measured with `cargo bench -p terrane-pack-rock --bench rock` (256 x 256 px of 4 m, 4
threads, shared 4-core machine): Rock Masses 2.2 ms (about 130 ns per pixel and core);
Gully Carve 23 ms with a keep scale of 120 m (exact path, about 1,400 ns per pixel and core)
and 88 ms with the default keep scale of 400 m (coarse path, about 5,300 ns per pixel and
core). Both are Pull nodes, so the 100 ns guideline of pointwise nodes does not apply; Gully
Carve is slow because it samples five noises per pixel over the region grown by the keep
scale. CLI, 1024 px of a 4 km world: Rock Masses 0.17 s, Gully Carve 0.75 s.

Branching Gullies (HL7), CLI `bench` of `tests/fixtures/m3/HL7.terrane` at 1024 px (8 m
pixels, default-like settings with 4 and 5 octaves): 1,700 to 2,000 ns per pixel on one core,
0.54 to 0.63 s on four cores. The cost grows with the octaves and the stretch (about 9 x
ceil(stretch) wave patches per set and pixel).
