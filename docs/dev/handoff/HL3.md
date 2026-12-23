# Handoff HL3: Coastline Shaper node

## 1. Status

Done (M3, review idea L3), except one item of the definition of done that needs a person: the
label "Coastline Shaper" and the mode names "Shore profile" and "Smooth shore" are in
`docs/names.md` with the status *approved* (approved by the user on 2026-12-21 with all HG2
names); the plan asks that the user confirm the label before the M3 merge. No new names were
added (parameter labels are not in names.md). Commit "M3 HL3: Coastline Shaper node".

## 2. What was built

New node **Coastline Shaper** (`water.coastline_shaper`,
`crates/packs/terrane-pack-water/src/coastline.rs`), registered in the water pack
(`NODE_COUNT` 3). Locality `Halo`.

- Inputs: `height` (Height), `water` (Mask, optional; `>= 0.5` is water, else water is the
  ground below the world sea level), `exposure` (Mask, optional, e.g. Coastal Fetch's
  `exposure`; no halo is read for it).
- Outputs: `height` (Height, metres), `shoreline` (Mask), `beach` (Mask). `primary` =
  (`height`, `height`).
- Modes (Enum `mode`): *Shore profile* (`profile`, default) and *Smooth shore* (`smooth`).
- Parameters: `shore_slope` (0.02), `shoreface_width` (300 m), `shelf_slope` (0.005),
  `shelf_width` (600 m), `berm_width` (40 m), `berm_height` (1.5 m), `scarp_height` (4 m),
  `scarp_width` (20 m), `smoothing_band` (60 m), `exposure_widening` (1). All with help text.

Method (module doc has the formulas):

1. Water mask on the input region; banded signed Euclidean distance to the waterline
   (`ops::distance::signed_edt_banded`, the shore distance Water Bodies uses), so the shape is a
   function of the distance in metres.
2. Shore profile, measured from the world sea level:
   - shoreface `0 <= y <= W`: Dean (1977) equilibrium profile `h = A y^(2/3)`, with
     `A = shore_slope * W^(1/3)` (the shore slope is the mean slope across the shoreface);
     the ground is replaced;
   - shelf: the target goes on with the shelf slope and the bed blends back into the original
     sea bed over the shelf width plus the smoothing band (smoothstep weight);
   - berm `0 <= x <= B`: linear rise to the berm height, ground replaced;
   - scarp: smoothstep rise of the scarp height over the scarp width, then on at the scarp's
     mean slope; this part only cuts, so a cliff is set back behind the beach and keeps its
     height (Bruun 1954 shore retreat idea: the profile keeps its shape and moves landward);
     land lower than the berm behind it is not built up, the berm's level fades into it over the
     smoothing band.
3. Exposure widens the shoreface and the berm by `1 + exposure_widening * exposure`; the depth
   law `A` stays.
4. Smooth shore: Gaussian blur (sigma = half the band, `ops::blur::gaussian`) blended in with a
   weight falling from 1 at the waterline to 0 at the band.
5. Every output is averaged over four samples across the pixel along the shore normal
   (`PIXEL_SAMPLES`), a box filter of the profile, which halved the rule 4 error of the masks.
6. The reach (widest side at full exposure plus the band) is capped at `MAX_REACH_PX` = 256 px;
   on finer grids all widths shrink in proportion (the depth law stays). With the defaults the
   reach is 1260 m, so the cap acts below 4.9 m pixels.

Public API: `CoastlineShaper`, `SPEC`, `Settings::{from_params, reach_m, width_scale,
scaled_profile, band_m, smooth_sigma_m, halo_px}`, `Profile::{target, shape, shape_pixel}`,
`ShorePixel`, `Mode`, `water_mask`, constants `MAX_REACH_PX`, `WATER_THRESHOLD`,
`DEAN_EXPONENT`, `SMOOTH_SIGMA_PER_BAND`, `SHORELINE_PER_BAND`, `PIXEL_SAMPLES`,
`COASTLINE_COHERENCE_RMS`.

Docs: section "Coastline Shaper" and a table row in `docs/nodes/water.md`.

Fixture: `tests/fixtures/m3/HL3.terrane` ("Coast": basic noise seed 11, period 5 km, warp
900 m, amplitude 600 m, base -340 m, an archipelago; "Coastal Fetch"; "Coastline Shaper"
(defaults, exposure wired); "Wide Beach" (shoreface 600 m, shelf 1500 m, berm 120 m / 2 m,
scarp 10 m / 40 m, band 150 m, exposure wired); "Smooth Shore" (band 200 m)).

## 3. How to use it

```sh
tools/agent-env.sh HL3 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m3/HL3.terrane --node "Wide Beach" --res 1024 --norm measured --out /tmp/wide.png
target-gpu/release/terrane eval tests/fixtures/m3/HL3.terrane --node "Coastline Shaper:beach" --res 1024 --out /tmp/beach.png
```

Renders looked at (1024 px, release CLI, CPU) in `/tmp/claude-0/s/877358074559/scratchpad/m3/`:
`m3-HL3-coast.*` (before), `m3-HL3-coastline-shaper.*`, `m3-HL3-wide-beach.*`,
`m3-HL3-smooth-shore.*` (heights and hillshades), `m3-HL3-coastline-shaper-beach.png`,
`m3-HL3-coastline-shaper-shoreline.png`, `m3-HL3-wide-beach-beach.png`, crops `crop-HL3-*.png`.
Islands get a flat sandy rim and a scarp line; the rough sea bed near the coast becomes a
smooth shoreface that blends back into the rough bed; Smooth shore smooths a band along every
waterline. No grid artefacts, no tile seams, no NaN holes.

## 4. Deviations from the plan, and why

1. **Extra parameters.** The plan lists shore slope, scarp height and width, shelf slope and
   smoothing band. A profile also needs widths: `shoreface_width` (defines `A` together with
   the shore slope and where the shelf starts), `shelf_width`, `berm_width`, `berm_height`, and
   `exposure_widening` for the exposure input. Labels are plain words, no names.md rows.
2. **Datum is the world sea level**, also with a water mask: a lake's shore at another level
   gets a profile measured from sea level. A per-shore level would need the nearest shore pixel,
   which `ops::distance` does not return.
3. **Shelf blends, it does not only cut.** A first version used the shelf line as a ceiling
   (cut shoals, keep deeper ground); the render showed a step ring at the shelf's end. The bed
   now blends from the shelf line into the original bed over the shelf width.
4. **Scarp only cuts.** A first version replaced the ground over the scarp, which built a
   ridge of the scarp height around every lake on low land; now low land behind the berm is
   kept and the berm's level fades into it.
5. **Rule 4 bound 0.12** (default 0.02). Every output is a function of the distance to a shore
   that moves by up to half a pixel when the resolution halves; on the harness terrain (shores
   everywhere, 32/64 m pixels) the default berm, scarp and shoreline are about one pixel wide.
   Measured: height 0.022, beach 0.054, shoreline 0.097 (beach 0.101 before the pixel
   average). Comparable to Mask Morphology (0.05) and Coastal Fetch (0.15).

## 5. Contract change requests

None.

## 6. Edits outside the owned files

- `crates/packs/terrane-pack-water/src/lib.rs`: besides the registration line, the module
  line, `NODE_COUNT` 2 -> 3, the crate doc line and the conformance test
  `conformance_coastline_shaper` (the pack's per-node conformance pattern).
- `tests/fixtures/m3/HL3.terrane` (new, asked for by the task).

## 7. Measured results

- Dean's law: `a_straight_coast_follows_dean_within_one_percent` (8 m pixels, from 2 pixels
  out to the shoreface edge): within 1 % of the depth (the pixel average of the curved profile
  differs from its centre value by about 0.5 % two pixels out; inside the shoreface the
  profile is exact otherwise).
- Cliff: `a_cliff_keeps_its_scarp_height_and_its_own_height`: on a 40 m plateau the berm is
  exact, the top of the scarp is berm + scarp height (exactly in `Profile::shape`, within
  0.25 m after the pixel average), and the ground rises monotonically back to 40 m.
- Conformance (`check_node`, the same checker as `check_pack`): Shore profile (lib test) and
  Smooth shore (`tests/nodes.rs`), quick and full tier (`TERRANE_TIER=full`): rules 1, 2, 3a,
  3b, 4, 5, 6, 7, 9, 10 pass; 8 (volume) and 11 (no speed guideline) skip.
- Tiles: `coastline_tiles_equal_the_whole` (4 tiles, exposure wired): bit-equal.
- Speed (release test build, 1024 x 1024 px of 16 m, defaults, best of 3, machine shared with
  other agents): Shore profile 224 ns/px on one thread, Smooth shore 149 ns/px; four threads
  were not faster in that run (others were building). `NodeCost::ns_per_px` = 250, 5 layers.
  CLI at 1024 px: under 1 s for the shaper (the fixture's 4-5 s is mostly Coastal Fetch).
- Memory: the work region (output plus the halo, 81 px at 16 m with the defaults) in a few f32
  layers plus two `Option<u64>` distance arrays inside the signed transform.

## 8. Known issues

- Distance-based profiles crease along the medial axis between two shores (straight "Voronoi"
  lines in the sea between islands in the Wide Beach render). Inherent to the method.
- Narrow inlets and small islands get overlapping profiles; a channel narrower than two
  shoreface widths is filled to the profile depth.
- The profile is measured from the world sea level (see 4.2).
- Slower than the 100 ns guideline of simple nodes: the signed distance runs twice (to water
  and to land) over the halo, and each pixel evaluates the profile four times.

## 9. Test command

```sh
tools/agent-env.sh HL3 headless -- cargo test -p terrane-pack-water coastline
TERRANE_TIER=full tools/agent-env.sh HL3 headless -- cargo test -p terrane-pack-water coastline
```
