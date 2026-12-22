# Handoff HR6: Landform classes and terrain metrics

## 1. Status

Done (M2.5, review idea R6), except the items of the definition of done that need people: the
user's approval of the proposed labels, type ids and option names (gate HG2), and the lead's look
at the golden hillshades. Commit "M2.5 HR6: Landform classes and terrain metrics".

## 2. What was built

Four nodes in the datamaps pack (`crates/packs/terrane-pack-datamaps`, `NODE_COUNT` 12), labels,
type ids and option names exactly as proposed in `docs/names.md`. CPU only. Help text on every
node and parameter; sections, speed rows and limits in `docs/nodes/datamaps.md`.

| Type id | Label | Locality | Inputs -> outputs |
|---|---|---|---|
| `datamaps.landform_classes` | Landform Classes | Halo (search radius + smoothing) | `height` -> `class` (Scalar 1..10, Nearest), `masks` (Masks, `user.flat` ... `user.pit`) |
| `datamaps.terrain_metrics` | Terrain Metrics | Halo (radius + smoothing) | `height` -> `metric` (Scalar, m or ratio) |
| `datamaps.drainage_metrics` | Drainage Metrics | Global {256, 1024, 2048}, 1 px halo | `height` -> `wetness` ("Wetness index"), `valley_width` ("Valley width", m) |
| `datamaps.map_clusters` | Map Clusters | Global {256, 512, 2048} | `a`, `b`, `c` (opt., Scalar) -> `class` (Scalar 1..k, Nearest), `masks` (`user.cluster_<n>`); primary (`a`, `class`) |

- **Landform Classes** (`src/landform_classes.rs`): geomorphons (Jasiewicz and Stepinski 2013).
  Params `scale` (Gaussian sigma m, default 100), `radius` ("Search Radius", default 600 m),
  `flatness` (degrees, default 1). Eight grid directions, whole-pixel steps (diagonals sqrt 2),
  at most `MAX_STEPS` = 128 steps a direction (1, then evenly spread). Per direction the highest
  and lowest elevation angle; their mean against the flatness angle gives higher / level / lower;
  the counts pick the class from the paper's 9 x 9 table (`class_of_counts`, tested symmetric).
  Class ids 1..10 in the order Flat, Peak, Ridge, Shoulder, Spur, Slope, Hollow, Footslope,
  Valley, Pit (`CLASSES`, `Landform`). Public: `Settings::{from_params, axis_steps, halo_px}`,
  `classify`, `class_masks`, `class_of_counts`.
- **Terrain Metrics** (`src/terrain_metrics.rs`): modes `position_index` (Weiss 2001: height minus
  the disc mean, row prefix sums in f64), `ruggedness_index` (Riley et al. 1999:
  `sqrt(sum (z_k - z_0)^2)` over 8 neighbours), `rugosity` (Jenness 2004: 8 triangles cut to
  the cell over the flat area). Param `radius` (default 300 m). Neighbours at the exact radius
  (bilinear between pixels; diagonals at (+-r, +-r) as in the 3 x 3 window); the ruggedness
  index and rugosity read a surface smoothed by a Gaussian of half the radius
  (`SMOOTHING_OF_RADIUS`). Public: `Settings::{from_params, reach_px, margin_px, smoothing_m,
  halo_px, unit}`, `terrain_metric`.
- **Drainage Metrics** (`src/drainage_metrics.rs`): `prepare` at S: non-finite heights replaced,
  `priority_flood` (edges outlets), D8 + flats routing, `mfd` (exponent `MFD_EXPONENT` 1.1),
  accumulation; every lake cell of the flood gets the largest area of its lake
  (`spread_over_lakes`; without it the fill's flat routing drew straight parallel lines);
  state `ln(cells * px)`. Valley width at S: 16 directions, steps outward over all directions
  together, first cell higher than `z + depth`; `2 d`, or `max_width` when none. `eval`: wetness
  = bilinear `ln a` minus `ln(max(tan b, 0.001))` with `tan b` from the full-resolution Horn
  gradient; width bilinear from S. Params `depth` (30 m), `max_width` (3000 m), `sim_res`.
  Public: `Settings`, `DrainageState`, `upslope_ln_area`, `wetness_index`, `valley_width`,
  `sample_state`, `MIN_TAN_SLOPE`, `WIDTH_DIRECTIONS`, `MAX_WIDTH_STEPS`.
- **Map Clusters** (`src/map_clusters.rs`): `prepare` at S: each input scaled to 0..1 by its
  finite min/max (`Scaling`), k-means++ seeding (Arthur and Vassilvitskii 2007) with
  `ops::hash::hash_unit(seed, "KMPP", j, 0, 0)` against the running D^2 sum in pixel order, up
  to `ITERATIONS` = 30 Lloyd rounds (ties to the lower index; f64 sums per fixed chunk merged in
  order; stops at the fixed point), centres sorted by (A, B, C). `eval` assigns every
  full-resolution pixel to the nearest centre. Params `clusters` ("Classes", 2-8, default 4),
  `seed`, `sim_res`. Public: `Scaling`, `ClusterState`, `Features`, `seed_centres`,
  `lloyd_round`, `sort_centres`, `assign_classes`, `cluster_masks`.

Tests (`tests/metrics.rs`): geomorphons of a cone (peak, slope), a crater (pit), a ridge and a
valley (ridge / valley on the crest, slope on the flanks), planes against the flatness angle,
masks against the class map; position index of a plane is 0 (< 1e-3 m); ruggedness index of a
plane is `sqrt 6 |g| r`; rugosity of a plane is `sqrt(1 + g^2)` (1e-5); the wetness index rises
along a synthetic valley and the floor is wetter than the flank, valley width near 400 m there;
Map Clusters bit-equal for 1 and 4 threads and 3 x 3 tiles vs whole; the class agreement test
(rule 4 of the two class maps, below); goldens; the fixture file; an ignored full-tier
conformance run of the four nodes alone; an ignored speed table. Unit tests in each module.

Goldens (256 px, default world, fixture graph): `crates/packs/terrane-pack-datamaps/tests/golden/`
`landform_classes/class`, `terrain_metrics_{position,ruggedness,rugosity}/metric`,
`drainage_metrics/{wetness,valley_width}`, `map_clusters/class`; each `.tgf`, `.hillshade.png`
(the field scaled to 0..1 of its range and raised to 600 m) and `.color.png` (false colour).

Fixture: `tests/fixtures/m25/HR6.terrane` (written from `tests/metrics.rs::project`,
`TERRANE_BLESS=1` rewrites it; a test checks the file equals the code). Nodes: Mountains, Hills,
Terrain (the N16 terrain), Landforms, Position Index (500 m), Ruggedness Index (100 m),
Rugosity (100 m), Drainage, Slope (scale 100 m), Height and Slope Classes (Map Clusters of the
height and the slope, 5 classes, seed 3).

## 3. How to use it

```sh
target-gpu/release/terrane eval tests/fixtures/m25/HR6.terrane --node Landforms --res 1024 --out /tmp/landforms.png
target-gpu/release/terrane eval tests/fixtures/m25/HR6.terrane --node Drainage --port wetness --res 1024 --out /tmp/wet.png
```

The CLI writes no hillshade for scalar outputs; the renders were coloured with ImageMagick
(`-normalize` and a two-colour CLUT). Renders at 1024 px (release CLI, CPU, 4 threads):
`/tmp/claude-0/s/877358074559/scratchpad/m25-HR6-{terrain,landforms,position,ruggedness,rugosity,wetness,valley_width,clusters}.png`,
coloured montages `.../hr6-cli-a.png`, `.../hr6-cli-b.png`, golden montages
`.../hr6-golden-color.png`, `.../hr6-golden-shade.png`. Looked at: ridges (class 3) form the
crest network of the ridged terrain, valleys and pits fill the basins, the rest is mostly Slope
with shoulders, spurs, hollows and footslopes between; the position index is high on crests and
low in valleys; ruggedness and rugosity mark the steep, broken flanks; the wetness index is high
in valley lines and in the filled closed basins, low on crests; the valley width is small on
hillsides and large on floors and summits; the clusters are clean height/slope bands with sharp
edges. No seams, grid artefacts, NaN holes or flat garbage. Two artefacts were found on the way
and fixed: a checker pattern in the ruggedness index and rugosity (single pixels at the radius
alias fine detail; fixed by the half-radius smoothing) and straight parallel lines of wetness
across filled basins (fixed by the lake spreading).

CLI times at 1024 px (whole graph, default context 4096, so S = 2048 for the Global nodes):
Landforms 0.42 s, Position Index 0.17 s, Ruggedness Index 0.13 s, Rugosity 0.16 s, Drainage
wetness 4.7 s, valley width 3.8 s, clusters 1.5 s, terrain alone 0.12 s.

## 4. Deviations from the plan, and why

- **Geomorphon decision rule**: the paper compares the sum of the highest and lowest elevation
  angle (nadir minus zenith) with the threshold; this node uses their mean, so the Flatness
  parameter is a slope angle (a plane steeper than Flatness is never Flat). The class table is
  the paper's.
- **Landform Classes has a Scale (smoothing) parameter, default 100 m** (not in the plan).
  Without it, bumps of a few pixels decide the nearest steps and 40 % of the pixels changed class
  between 256 and 512 px on the fixture; with 100 m, 12.7 %.
- **Step cap**: at most 128 steps a direction (a narrow peak between steps can be missed), to
  bound the cost at large radii on fine grids.
- **Ruggedness index and rugosity** use neighbours at the radius (bilinear) on a surface smoothed
  by half the radius, instead of the papers' 3 x 3 window at the pixel size, so the values keep
  their meaning across resolutions. On a plane the results equal the formulas (tested).
- **Rule 4 (coherence)**: Landform Classes and Map Clusters have `coherence_rms: None` (a class
  map's RMS means nothing); their rule 4 is `class_maps_agree_across_resolutions` in
  `tests/metrics.rs`: the share of 256 px pixels whose class differs from the 512 px class at
  their centre, bound `CLASS_DISAGREEMENT_BOUND` 0.15 (measured 0.127) and 0.10 (measured 0.064).
  Drainage Metrics has the RMS rule with the bound 0.04 instead of 0.02: the valley width is a
  step function of the search steps (measured 0.026 in the harness; wetness below 0.02). Terrain
  Metrics passes the default 0.02 after the radius was made exact (with the radius rounded to
  whole pixels it was 0.050).
- **Drainage Metrics**: the plan says TWI from the MFD accumulation at S; the slope `b` is taken
  from the full-resolution height so the map keeps detail, and filled depressions get the area of
  their whole lake (see above). Valley width as the plan defines it (twice the distance to the
  nearest higher ground, min over 16 directions); peaks and plains get Max Width.
- **Map Clusters** `primary` = (`a`, `class`) because rule 9 requires a bypass pair when a field
  input and an output share a kind (Scalar). The fixture smooths its slope input by 100 m: with
  the raw slope the classes were speckled (0.33 of the pixels changed class between 256 and
  512 px).
- **Max S**: Drainage Metrics and Map Clusters cap S at 2048 (MFD graph memory, k-means time).
- The reference code oargudo/terrain-descriptors was **not** read or followed, so no notice was
  added to `THIRD-PARTY.md`. Implemented from the papers named in the module docs.

## 5. Contract change requests

None.

## 6. Edits outside the owned files

- `crates/packs/terrane-pack-datamaps/tests/golden/**` (new goldens of the four nodes).
- `tests/fixtures/m25/HR6.terrane` (new, the fixture the task asked for).
- `crates/packs/terrane-pack-datamaps/src/lib.rs`: module list and table in the crate doc besides
  the registration lines, `NODE_COUNT` 12, and the four labels in `labels_match_the_approved_names`.

## 7. Measured speeds

1024 x 1024 px of 16 m, test build, one thread (`speed_table`): Landform Classes 1224 ns/px
(radius 600 m, scale 100 m; 4252 ns/px at 128 steps a direction), Terrain Metrics position index
75 ns/px at 300 m (784 at 2000 m), ruggedness index 59, rugosity 116. Global nodes with the
fixture terrain, 4 threads: Drainage Metrics 1.2 s at S = 1024, about 4.5 s at S = 2048; Map
Clusters (with terrain and slope) 1.0 s / 1.5 s. `NodeCost::ns_per_px`: 1200, 100, 25 (tile
phase), 15 (tile phase). Landform Classes is above the 100 ns guideline (it is a Halo node, the
guideline applies to Pointwise nodes); the cost is documented.

Conformance: `check_pack` (quick tier, all 12 nodes of the pack) passes in 231 s;
the full tier of the four nodes alone (`conformance_of_the_hr6_nodes`, `TERRANE_TIER=full`)
passes in 85 s. Rule 3b accuracy against full resolution (harness, 32 px halo cap, worst case):
Landform Classes rel rms 0.037; Terrain Metrics 0; Drainage Metrics wetness 0.086 / 0.176
(context 128 / 32), valley width 0.064 / 0.320; Map Clusters 0.196 / 0.171 (at a coarse S the
centres move).

## 8. Known issues

- Labels, type ids and option names (classes, modes, output labels) are proposed, not approved
  (`TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` fails until the user
  approves, as for every M2.5 package).
- The lead has not yet looked at the golden hillshades.
- Landform Classes is about 1.2 us/px per core at the default radius.
- In terrain with large closed basins (the ridged fixture) the filled basins are wide areas of
  high wetness; this is what the fill means (all water of a basin reaches it), but it dominates
  the range of the map.
- The valley width on summits and plains is Max Width, which reads as "wide valley".
- k-means can move its centres when S, the seed or the inputs change slightly (a new local
  optimum); the class numbers stay sorted by Map A.
- HR8 will add `flow_spread` to Drainage Metrics (Adaptive MFD) and raise its `impl_version`.
- The goldens and the fixture depend on `basic.noise` and `basic.field_math` (dev-dependency);
  a change of their results needs a re-bless here.

## 9. Test command

```sh
source tools/agent-env.sh HR6 headless
tcargo test -p terrane-pack-datamaps                                   # unit, metrics, goldens, quick-tier conformance
TERRANE_TIER=full tcargo test -p terrane-pack-datamaps --test metrics -- --ignored conformance --nocapture
tcargo test -p terrane-pack-datamaps --test metrics -- --ignored speed_table --nocapture
TERRANE_BLESS=1 tcargo test -p terrane-pack-datamaps --test metrics    # rewrite goldens and fixture
```
