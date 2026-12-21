# HR3: Mask Morphology and Mask Regions nodes

## 1. Status

Done (M2.5), except two items of the definition of done that need people: the user's approval of
the labels, type ids and option names (HG2 gate), and the lead's look at the golden hillshades.
One commit "M2.5 HR3: Mask Morphology and Mask Regions nodes".

## 2. What was built

Two nodes in the basic pack (review idea R3), registered in `crates/packs/terrane-pack-basic/src/lib.rs`
(`NODE_COUNT` 14). Labels, type ids and option names exactly as proposed in `docs/names.md`.

**Mask Morphology** (`basic.mask_morphology`, `src/mask_morphology.rs`), Halo, category `mask`.

- Operations (Enum `operation`): Grow `grow`, Shrink `shrink`, Open `open`, Close `close`,
  Top-hat (bright) `tophat_bright`, Top-hat (dark) `tophat_dark` (Serra 1982).
- Params: `radius` (0-16,384 m, default 200), `threshold` (default 0.5), `feather` (0-16,384 m,
  default 100). Input `mask`, output `mask`, `primary` = mask (bypass).
- Method: threshold to a 0/1 set, exact EDT `ops::distance::edt_banded` (Felzenszwalb and
  Huttenlocher 2012). Distances are measured to the edge half-way between pixel centres
  (`e = d - px/2`), so a straight edge moves by the radius at every resolution. Open = shrink then
  grow, Close = grow then shrink; Top-hat (dark) is computed as the bright top-hat of the outside
  (duality), so both top-hats fade alike. Feather: the hard result stays 1 and fades to 0 over
  `feather` beyond its edge; Open stays inside the input, Close keeps all of it.
- Halo: sum of the step bands (`radius + feather + px` for a grow step, `radius + px` for a
  shrink step), about `2 r + f` for the two-step operations.
- Public API: `Operation`, `Settings { operation, radius_m, threshold, feather_m }` with
  `from_params`, `halo_px(px)`; `morph(&Settings, mask, out, cancelled) -> Result<Field>`;
  `threshold(mask, level) -> Field`. Test-only shared helpers: `mask_morphology::test_graphs`
  (engine graphs, goldens, the CLI fixture, used by both nodes' tests).

**Mask Regions** (`basic.mask_regions`, `src/mask_regions.rs`), Global {256, 1024, 2048},
category `mask`.

- Modes (Enum `mode`): Remove small areas `remove_small`, Keep largest areas `keep_largest`,
  Skeleton `skeleton`, Centre distance `centre_distance`. Params: `threshold`, `min_area` (km²,
  default 1), `keep_count` (default 1), `sim_res` (0-2048). Input `mask`, output `mask`.
- `prepare` at S (world + 5 %, padded by one outside pixel): 8-connected labelling by two-pass
  union-find in scan order (Rosenfeld and Pfaltz 1966; sequential, so thread-free), area choice
  (ties: scan order), keep map where outside pixels take the decision of the nearest area pixel
  within 2 S pixels. Skeleton: Zhang and Suen 1984 two-subiteration parallel thinning (Jacobi per
  subiteration, only edge pixels as candidates), then removal of staircase corners (four
  directional Jacobi passes that keep 8-connectivity), then pruning of side branches shorter than
  `SIDE_BRANCH_DEPTHS` = 2 times the area depth at their fork. State: distance to the skeleton.
  Centre distance: `d_edge / (d_edge + d_skeleton)` from two exact EDTs, whose band doubles from
  32 S px until no inside pixel is capped.
- `eval` (all levels and tiles): samples the state at the world position (nearest for the keep
  map, bilinear for distances) on a window of the state cut around the request, and intersects
  it with the full-resolution mask. Kept areas keep the input's soft values; the skeleton is a
  line about one S pixel wide; the centre distance is cut at the threshold.
- Public API: `Mode`, `Settings { mode, threshold }` with `from_params`, `InsideGrid { region,
  inside }` with `from_mask`, `solve(&Settings, &InsideGrid, cancelled) -> Result<Field>` (the
  state), `refine(&Settings, state, mask) -> Result<Field>` (the tile phase),
  `label_areas(inside, w, h) -> Areas { labels, pixel_counts }`, `choose_areas`, `thin` (Zhang-Suen
  in place), `RegionsState`, `DECISION_REACH_PX`, `SIDE_BRANCH_DEPTHS`.

Goldens (256 px, default world, Noise "Terrain" into Band Select "Highlands" into the node):
`crates/packs/terrane-pack-basic/tests/golden/mask_morphology_{grow,open,close}/` and
`mask_regions_{remove_small,skeleton,centre_distance}/`, each `mask.tgf` and
`mask.hillshade.png` (the mask raised to 400 m and hillshaded).

CLI fixture: `tests/fixtures/m25/HR3.terrane` (Terrain, Highlands, and ten nodes: Grown, Shrunk,
Opened, Closed, Thin Parts, Narrow Gaps, Small Areas Removed, Largest Areas, Skeleton, Centre
Distance). It is written from code (`test_graphs::fixture_project`; `TERRANE_BLESS=1` rewrites
it) and a test checks the file equals the code graph.

Docs: sections "Mask Morphology" and "Mask Regions" and two table rows in `docs/nodes/basic.md`;
help texts on every node and parameter.

## 3. How to use it

```sh
target-gpu/release/terrane eval tests/fixtures/m25/HR3.terrane --node "Opened" --res 1024 --out /tmp/opened.png
target-gpu/release/terrane eval tests/fixtures/m25/HR3.terrane --node "Centre Distance" --res 1024 --out /tmp/cd.png
```

All 11 masks of the fixture were rendered at 1024 px (release CLI, CPU) and looked at:
`/tmp/claude-0/s/877358074559/scratchpad/m25-HR3-*.png` (16-bit PNG; the CLI writes no hillshade
for masks). Grown, Shrunk, Opened and Closed show the rounded shapes of disc morphology; Thin
Parts and Narrow Gaps show only the necks, spurs and gaps; Small Areas Removed and Largest Areas
drop the specks and small islands with sharp, unchanged edges; Skeleton is a clean branching
centre line; Centre Distance rises from 0 at the edges to 1 on the centre lines. No seams, grid
artefacts or NaN. Eval times at 1024 px (4 threads, whole graph): 0.13-0.2 s for morphology,
0.43-0.47 s for the area modes, 1.3 s skeleton, 2.7 s centre distance.

## 4. Deviations from the plan

- Halo: the plan says "halo = radius". The exact halo is the sum of the distance reaches of the
  steps (about `2 r + f` for Open, Close and the top-hats), else tiles would differ.
- Rule 4 of Mask Morphology (changed by the M2.5 gap fixer, round 2: it now runs through
  `check_pack` with `coherence_rms: Some(MORPHOLOGY_COHERENCE_RMS)` = 5 %, as Occlusion does;
  test `rule_4_runs_through_check_pack`). Before, it was a structural test only: the edge of a thresholded mask moves by up to half a pixel
  between resolutions, which gave an RMS of 3.7 % of the range on the harness pattern (bound 2 %).
  The test `every_operation_is_coherent_across_resolutions` checks that the masks at 256 and
  512 px cover each other within one coarse pixel for at least 95 % of their pixels (top-hats:
  two pixels, the stream-overlap dilation); measured 0.97-0.999. RMS on the fBm highland mask:
  5-9 % (input itself 4.1 %). Mask Regions passes the plain RMS rule 4 (0.8 %).
- Skeleton: the plan names Zhang-Suen only. Two post-steps of my own design were added after
  looking at the renders: staircase-corner removal (Zhang-Suen leaves two-pixel steps on
  diagonals) and side-branch pruning (jagged fBm edges gave many parallel diagonal spurs that
  showed as stripes in Centre distance). Both are deterministic Jacobi passes.
- Top-hat (dark) is computed as the bright top-hat of the outside (same hard result by duality);
  computed as `close - A` its feather left one-pixel outlines along every jagged edge.
- Max S is 2048 (not 4096 or 8192): the banded EDT of `ops::distance` works on the grid grown by
  its band, which can reach half the grid for one area covering the world (memory).
- `min_area` has `Unit::None` (there is no km² unit); the label says km².

## 5. Contract change requests

None.

## 6. Edits outside the owned files

- `crates/packs/terrane-pack-basic/Cargo.toml`: the description lists the two nodes.
- `tests/fixtures/m25/HR3.terrane` (new, the fixture the task asked for).

## 7. Known issues

- Labels, type ids and option names are proposed, not approved:
  `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` fails until the user approves
  the rows in `docs/names.md` (HG2). The plain names test passes (7 tests).
- The lead has not yet looked at the golden hillshades (montage I looked at:
  `/tmp/claude-0/s/877358074559/scratchpad/hr3-goldens.png`, grey renders `hr3-regions.png`,
  `hr3-morph.png`, 1024 px renders `hr3-cli-*.png`).
- Speeds were measured in the test build (packs at opt-level 3 with debug assertions), one
  thread, 1024 x 1024 px of 16 m, while another agent built on the machine (wide spread): Grow
  200 m 40-61 ns/px, Shrink 45-64, Open 100-128, Close 800 m 76-85, Top-hat (bright) 64-108.
  The two-step operations can pass the 100 ns guideline (Halo nodes have no speed bound).
  `NodeCost.ns_per_px` = 80 (estimate). Mask Regions: tile phase 2-3 ns/px; `prepare` at
  S = 1024 45-50 ms (areas), 370 ms (skeleton), 310 ms (centre distance).
- Digital discs: a disc opened by a smaller one can lose a few rim pixels (8 of 709 in a test);
  the top-hats pick up one-pixel steps of a jagged edge at Feather 0.
- Mask Regions decides everything at S: areas smaller than one S pixel take the decision of an
  area within 2 S pixels, else they are removed; the coarse-path accuracy (reported by the
  harness) is RMS 17 % at S = request / 4. Holes give small skeleton loops; a 2 x 2 block thins
  away completely (Zhang-Suen).
- Cancel is checked between the steps of morphology and between subiterations of the thinning,
  not inside one distance transform. Rule 5 passes.
- No GPU kernel (CPU only, as planned).

## 8. Test commands

```sh
tools/agent-env.sh HR3 headless -- cargo test -p terrane-pack-basic --lib mask_
#   31 passed (2 of them Mask Blend), 2 ignored (speed): analytic tests (grow reach, shrink, grow then shrink = close,
#   open removes a small disc and keeps a large one, top-hats, feather, radius 0, area counts,
#   size choice, rectangle skeleton = centre line, staircases, centre distance 0..1, soft edge
#   kept), 1 vs 4 threads bit-equal (both nodes, all modes), tiles = whole (both), goldens,
#   structural coherence, CLI fixture, conformance of each node
TERRANE_TIER=full tools/agent-env.sh HR3 headless -- cargo test -p terrane-pack-basic --lib conformance_of_this_node -- --nocapture mask_
#   rules 1-11 pass in the full tier (rule 4 of Mask Morphology: RMS bound 5 %, see 4)
tools/agent-env.sh HR3 headless -- cargo test -p terrane-pack-basic              # 84 passed (check_pack quick, about 2.5 min)
TERRANE_TIER=full tools/agent-env.sh HR3 headless -- cargo test -p terrane-pack-basic --lib tests::check_pack_conformance   # passes, 355 s
tools/agent-env.sh HR3 headless -- cargo test -p terrane-nodes --test names       # 7 passed
tools/agent-env.sh HR3 headless -- cargo test -p terrane-pack-basic --lib _speed -- --ignored --nocapture mask_
TERRANE_BLESS=1 tools/agent-env.sh HR3 headless -- cargo test -p terrane-pack-basic --lib -- goldens_of_grow goldens_of_removal cli_fixture_project_matches   # rewrite goldens and fixture
```
