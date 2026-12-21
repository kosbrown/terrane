# Handoff HR5: Coastal Fetch data map

## 1. Status

Done (M2.5, review idea R5), except two items of the definition of done that need people: the
user's approval of the proposed label and type id (gate HG2), and the lead's look at the
images. Commit "M2.5 HR5: Coastal Fetch data map".

## 2. What was built

New node **Coastal Fetch** (`datamaps.coastal_fetch`, `crates/packs/terrane-pack-datamaps/src/coastal_fetch.rs`),
registered in the datamaps pack (`NODE_COUNT` 8). Label and type id exactly as proposed in
`docs/names.md`. No new option names (the parameters are a Bool and an Angle, no Enum).

- Inputs: `height` (Height), `water` (Mask, optional). Water is `water >= 0.5` when wired, else
  `height < world.sea_level`. Non-finite values count as land.
- Outputs: `fetch` (Scalar, metres; 0 on land outside the shore band), `exposure` (Mask,
  `fetch / max_fetch`). `primary` = (`water`, `exposure`) (rule 9 needs a bypass pair).
- Params: `directions` (Int 8-32, default 16), `max_fetch` (m, 100-500,000, default 10,000),
  `use_wind` (Bool "Wind Direction", default off), `wind_from` (Angle "Wind From", default 270,
  visible when `use_wind`), `shore_band` (m, 0-5000, default 200).
- Locality: `Halo` with `context_inputs = ["height", "water"]` (the far-field scheme of
  Occlusion). Halo = band + 2 px (average) + reach + 2 px, at most 256 px (`BUILD_HALO_PX`); the
  reach is `max_fetch / px`, so the halo shrinks on coarse grids and the halo fallback converges.

Method (module doc has the detail):

1. **Rays.** Ray `i` of `n` points at bearing `(i + r) * 360 / n`; the rotation `r` is
   interleaved over 4 x 4 pixel blocks with the horizon scan's ordered pattern
   (`terrane_light::horizon::ROTATION_4X4`). No ray of any count 8-32 and any rotation runs along
   a grid axis or diagonal (tested), where a ray from a pixel centre would cross pixel corners.
2. **Walk.** Each ray walks a world-aligned max pyramid of the land map
   (`terrane_light::pyramid::MaxPyramid`, flattened into cell states Water / Land / Unknown):
   at each point the largest all-water cell, then a jump to its exit. Exact (never skips a land
   pixel); every crossing time is computed from the ray origin and the crossed grid line, so the
   hit does not depend on which cells a tile sees. Full resolution up to the fine reach, then the
   coarse context land map (same walk on its own grid). A ray that leaves every known field
   counts as open water to `max_fetch`.
3. **Effective fetch** (Shore Protection Manual 1984): no wind: mean of the rays; wind: the
   cosine-weighted mean `sum(F cos a) / sum(cos a)` of the rays within 45 degrees
   (`WIND_HALF_ARC_DEG`) of the wind. Only those rays are cast.
4. **Average.** A 5 x 5 average over water pixels only (weights `[0.5, 1, 1, 1, 0.5] / 4` per
   axis, exact on the 4 x 4 pattern) removes the rotation pattern: 16 rays act like 256, and
   small islands cast soft fans instead of sharp lines.
5. **Shore band.** Land within `shore_band` (at most `MAX_BAND_PX` = 64 px) of water takes the
   value of the nearest water pixel: a banded EDT (`ops::distance::edt_banded`) finds the band,
   then a search over offsets sorted by (distance, dy, dx) picks the nearest water pixel (ties in
   a fixed order, so tiles agree).

Public API: `Settings { directions, max_fetch_m, wind_from_deg, shore_band_m }` with `read`,
`band_px`, `wet_margin_px`, `halo_px`, `fine_reach_px`; `land_map(height, water, sea_level,
region)`; `LandGrid::{new, px, walk}` and `WalkEnd::{Land(t), Open, Unknown}`; `Ray`,
`rays(directions, wind_from_deg, rotation)`; `FetchWalker::{new, fetch_at}`;
`coastal_fetch(walker, land, out, band_px, cancel)`; constants `WIND_HALF_ARC_DEG`,
`BLUR_RADIUS_PX`, `MAX_BAND_PX`, `WATER_THRESHOLD`, `FETCH_COHERENCE_RMS`.

Docs: section "Coastal Fetch", speed rows and far-field rows in `docs/nodes/datamaps.md`; help
text on the node and every parameter.

Fixture: `tests/fixtures/m25/HR5.terrane` ("Coast": basic noise, seed 11, period 5 km, warp
900 m, amplitude 600 m, base -340 m, an archipelago around sea level 0; "Coastal Fetch" with
max fetch 12 km; "West Wind Fetch" with the wind from 270). Written by hand (JSON);
`tests/far_field.rs::hr5_fixture_project_evaluates` loads and evaluates it.

## 3. How to use it

```sh
tools/agent-env.sh HR5 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m25/HR5.terrane --node "Coastal Fetch" --res 1024 --norm measured --out /tmp/fetch.png
target-gpu/release/terrane eval tests/fixtures/m25/HR5.terrane --node "West Wind Fetch:exposure" --res 1024 --out /tmp/exposure.png
```

Renders looked at (1024 px, release CLI, CPU), in
`/tmp/claude-0/s/877358074559/scratchpad/`: `m25-HR5-coast.png` and `m25-HR5-coast.hillshade.png`
(terrain), `m25-HR5-coastal-fetch.png`, `m25-HR5-west-wind-fetch.png`, `m25-HR5-exposure.png`
(8-bit views `view-*.png`, full-resolution crops `crop-*.png`). The fetch is high on open water
and falls towards every shore and into bays; with a west wind the lee (east) of every island is
dark and shores facing west across open water are bright. No seams, no NaN holes, no tile
pattern. The CLI writes no hillshade for Scalar or Mask outputs, so the "hillshade of the
golden" is the terrain's. (Gap fix r2-b1: goldens now exist, see "Goldens" below.) Before the 4 x 4 rotation and the
average were added, small islands cast sharp 16-ray lines across the water; that version was
replaced (see section 4).

## 4. Deviations from the plan, and why

1. **Cosine-weighted mean.** The plan says "a cosine-weighted mean of the ray lengths"; the
   manual's 1977-style worksheet uses `sum(F cos^2 a) / sum(cos a)`, which is below `F` on open
   water. The node keeps the true weighted mean `sum(F cos a) / sum(cos a)` as the plan words it,
   so open water reaches `max_fetch` and exposure 1. Documented in the module and the docs page.
2. **Rotation pattern and average** (not in the plan). Fixed directions gave sharp ray lines
   behind every small island (a stripe artefact). The interleaved rotation of the horizon scan
   plus a masked 5 x 5 average removes them at no extra ray cost. The round-lake test still
   holds within one pixel.
3. **Rule 4 bound 0.15** (default 0.02, Occlusion 0.05, Sun Shadow 0.10). The map steps from
   the fetch to 0 at every coast and at the shore-band edge; on the harness's water pattern
   (ponds about 1 km across, 8-16 px) these edges dominate. Measured 0.130 (0.105 without the
   average, 0.068 without the shore band).
4. **Shore band cut to 64 px** on fine grids (its halo); wider bands in metres shrink there.
5. **Unknown is open water.** A ray leaving every known field (no context field, or past the
   context field's edge) counts as open water to `max_fetch` (the sea goes on beyond the map).

## 5. Contract change requests

None.

## 6. Edits outside the owned files

- `crates/packs/terrane-pack-datamaps/tests/fixture.rs` (N16): the N16 fixture test asserted
  that its project uses every datamaps node (`types.len() == NODE_COUNT`). With an eighth node
  that fails (the N16 mountain terrain has no water, so Coastal Fetch cannot join it). Smallest
  edit: the assertion now counts the seven N16 nodes, with a comment that later nodes have their
  own fixtures. HR6 and HR13 add nodes too and need no further change there.
- `crates/packs/terrane-pack-datamaps/src/lib.rs`: besides the registration line, the module
  line, `NODE_COUNT` 7 -> 8, the module table row and the label row of
  `labels_match_the_approved_names` (needed by the registration).
- `tests/fixtures/m25/HR5.terrane` (new, asked for by the task).

## 7. Measured results

Conformance (`check_pack`, all 8 nodes): quick tier pass (193 s for the pack test binary);
full tier (`TERRANE_TIER=full`, thread counts 2 and 7, 16 parameter sets) pass (358 s). Coastal Fetch alone: rules 1, 2, 3a, 3b, 4, 5 (cancel 3 ms), 6, 7,
9, 10 pass; 8 (volume) and 11 (speed guideline, Halo) skip.

Accuracy:

- `tests/far_field.rs` (the set-up of a real build: 1024 px of 16 m, default halo cap, max
  fetch 12 km, 3 x 3 tiles at odd offsets): tiles vs whole max **0** (bit-equal) for both
  outputs, with and without wind, at contexts 256 and 64. Whole vs full resolution, exposure
  rms / max: no wind 0.0016 / 0.014 (ctx 256), 0.0043 / 0.035 (ctx 64); west wind
  0.0026 / 0.037, 0.0072 / 0.068.
- `check_pack` 3b (halo cap 32 px, which forces the halo fallback to a much coarser level):
  rel rms 0.28, max 0.83 of the range, the same at contexts 128 and 32. This is the worst case
  (Occlusion reports 0.055 there); in builds the cap is 512 px and the fallback is not used.

Speed (1024 x 1024 px of 16 m, half water, `MemBackend`, test build, best of 3, measured while
another agent built on the machine; ns/px at 1 / 4 threads): default 4894 / 1542; 8 directions
2151 / 822; 32 directions 7800 / 2835; wind on 1215 / 540; max fetch 2 km 2882 / 1119.
`NodeCost::ns_per_px` = 5000. CLI at 1024 px: about 4.0 s (no wind), 1.4 s (wind). Flattening
the pyramid into cell states made the walk 2.3x faster than the first version (11.5 us/px).

## 8. Known issues

- Slow compared with the 100 ns guideline (about 0.3 us per ray and water pixel); CPU only, no
  GPU kernel planned in M2.5.
- Where a ray meets land just beyond the full-resolution reach (256 px), the coarse coastline
  decides; faint arcs about 256 px from a coast can show in the far field.
- The shore band copies the nearest water pixel, so it shows small wedge shapes where the
  shoreline water values change quickly.
- The coarse land map and its pyramid are rebuilt for every tile (no `prepare` cache), as for
  Occlusion.
- Straight rays only: no refraction, diffraction or depth.
- Not done here: the strict names check and the user's approval (HG2 gate, at the M2.5 merge).

## 9. Test commands

```sh
tools/agent-env.sh HR5 headless -- cargo test -p terrane-pack-datamaps                 # all, quick tier
TERRANE_TIER=full tools/agent-env.sh HR5 headless -- cargo test -p terrane-pack-datamaps --lib check_pack -- --nocapture
tools/agent-env.sh HR5 headless -- cargo test -p terrane-pack-datamaps --test far_field -- --nocapture
tools/agent-env.sh HR5 headless -- cargo test -p terrane-pack-datamaps --test far_field -- --ignored coastal_fetch --nocapture   # conformance alone, speed
tools/agent-env.sh HR5 headless -- cargo clippy -p terrane-pack-datamaps --all-targets -- -D warnings
```

Papers: US Army Corps of Engineers, Coastal Engineering Research Center (1984), Shore
Protection Manual, 4th ed., chapter 3 (effective fetch). Felzenszwalb and Huttenlocher (2012)
through `ops::distance` for the band.

## Goldens (added by the M2.5 gap fixer, round 2, batch 1)

`crates/packs/terrane-pack-datamaps/tests/far_field.rs::coastal_fetch_goldens` checks 256 px
goldens on the default 16 km world (context at the request resolution) in
`crates/packs/terrane-pack-datamaps/tests/golden/`: `coastal_fetch_coast/height` (the
archipelago, to read the fetch against the coastline), and `fetch` and `exposure` of
`coastal_fetch_all` (no wind) and `coastal_fetch_west_wind`. Each has `.tgf`, `.hillshade.png`
(the field scaled to 0..1 and raised to 600 m, as the goldens of `tests/metrics.rs`) and
`.color.png`. `TERRANE_BLESS=1 cargo test -p terrane-pack-datamaps --test far_field
coastal_fetch_goldens` rewrites them. The gap fixer looked at them: no tile seam; the west-wind
fetch hillshade shows soft straight diagonal creases across open water, behind islands along
the edge rays of the wind sector. The lead still has to look at them.
