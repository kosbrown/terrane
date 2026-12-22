# Handoff HR9: bedrock floor and painted outlet mask in Hydraulic Erosion

Status: done (see "Known issues"). Commit: "M2.5 HR9: Bedrock floor and painted outlet mask in
Hydraulic Erosion". Source idea: review row R9 (`docs/research/hesiod-review.md`). Own design,
no paper (the review names none for R9); the clamp lives in Terrane's own kernels. No Hesiod or
HighMap source or docs were opened.

## What was built

- `hydraulic.rs` (Hydraulic Erosion only; Cut Deepen unchanged):
  - parameter `bedrock_mode` (label "Bedrock", group Bedrock), Enum with the options of
    `docs/names.md` row "Hydraulic Erosion bedrock modes": `none` "None" (default), `input`
    "Input", `auto` "From elevation and slope";
  - parameters of the automatic mode: `soil_depth` ("Soil depth", m, default 10), `soil_rise`
    ("Soil rise", m per 1000 m above sea level, default 10), `cliff_angle` ("Cliff angle",
    default 45°; the soil thins over the 10° below it, `CLIFF_FADE_DEG`);
  - optional inputs `bedrock` (Height) and `outlets` (Mask), after `loose`;
  - `pub enum BedrockMode { None, Input, Auto(AutoBedrock) }`, `pub fn bedrock_mode(p, sea)`;
  - prepare: builds the bedrock field (Input: the input; Auto: from the input at S) and the
    outlet field and calls `stream::solve_ext`; warns when Input has nothing connected or None
    has a bedrock connected (ignored);
  - eval: the fast path (at S, coarser, non-final levels) clamps `input + change` to the floor;
    the tile phase rebuilds the floor at every local level (box-averaged bedrock input, or the
    automatic bedrock of that level's input) and clamps after the start, the incision, the
    droplets and every relaxation step (`relax_floored`).
- `stream.rs`: `pub struct StreamExtra { bedrock, outlets }`, `pub const OUTLET_THRESHOLD = 0.5`,
  `pub fn solve_ext(inp, cfg, creep, extra, cancel)`; `solve_with` calls it with the default
  extras (so `StreamIn`, `StreamCfg` and `benches/erosion.rs` are unchanged). Floor per level
  `min(bedrock, input)`; the stream-power step clamps per cell; the start of every finer level is
  clamped; creep (`creep_floored`, step by step through `creep::step`) and the relaxation move
  nothing out of a cell at its floor and clamp after every step. Outlet cells (mask above 0.5,
  area-averaged per level) join the sea in the priority-flood outlets and in the creep's fixed
  cells.
- `common.rs`: `AutoBedrock { depth, rise, cliff, fade, sea_level }` with `soil(z, s)` and
  `bedrock(h, w, hh, px)` (3 x 3 neighbourhood: per axis the steeper one-sided difference, so
  the rim and the foot of a cliff are bare rock), `bedrock_on`, `floor_of`, `clamp_to_floor`,
  `relax_floored` (talus relaxation one step at a time with weight 0 on bare rock, clamp after
  each step).
- Docs: `docs/nodes/erosion.md` (parameters, inputs, section "Bedrock floor and painted outlets
  (HR9)": method, checks, fixture; speed; limits).
- Fixture `tests/fixtures/m25/HR9.terrane` (built by `tests/nodes.rs::bedrock_project`): the HR4
  terrain with 1800 m ridged mountains, Hydraulic Erosion at S 1024, 80 iterations, erosion
  2.5: "Hydraulic Erosion" (plain), "With Bedrock" (auto), "Bedrock 10 m" -> "With Floor"
  (input), "Low Ground" (Band Select below 1000 m) -> "With Outlets".
- Goldens `tests/golden/hydraulic_bedrock/height.tgf` and `hydraulic_outlets/height.tgf` with
  their hillshades (centre 256 px crops at 1024 px = S).

`impl_version` stays 2: with None and no outlets every result is the same bits (the old goldens
`river_detail_16x` and `hydraulic_creep` pass unchanged; a test checks that None ignores a
connected bedrock).

## How to use it

Set Bedrock to "From elevation and slope" to keep cliffs and limit the cut to a soil layer, or
to "Input" and wire a height into Bedrock; wire a mask into Outlets to drain closed basins.

```sh
tools/agent-env.sh HR9 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m25/HR9.terrane --node "With Bedrock" --res 1024 --out /tmp/b.png
```

## Deviations from the plan, and why

- The floor is `min(bedrock, input)`, not the bedrock alone: a bedrock above the input would
  otherwise lift the ground ("z = max(z, bedrock)" taken literally raises it). Where the bedrock
  lies above the input the ground does not erode.
- Relaxation and creep: "z = max(z, bedrock) after every step" alone would let a cliff at its
  floor send material every step and get it back from the clamp (mass created, a growing cliff
  foot). Bare-rock cells (at their floor) therefore send nothing; the clamp only catches a cell
  that sent more than its loose layer, which adds a little volume (reported in `volume_delta`).
  In the creep a bare-rock cell also takes no soil (the creep's face weight is the smaller of
  the two cells', HR4's kernel).
- "Soil depth rises with elevation": linear in the height above sea level (`Soil rise` m per
  1000 m), not normalised by the map's height range (a global range would break tiling).
- The cliff slope uses the steeper one-sided difference: with the central difference the rim
  cells kept soil and the 65° test cliff lost 2.1° (test limit 2°); now it loses 0.25° at S.
- The bowl test's "flow reaches the mask" is checked as the flow mask next to the outlet disc
  (outlet cells themselves have no receiver; the interior of a painted area carries no flow).

## Measured

- Tests: largest drop with bedrock = input - 10 m: 10.0000 m at S and 4x finer (370 m and
  324 m without). Cliff (65°): input 64.70° / auto 64.45° / no floor 39.01° at S; 65.54° /
  65.18° / 35.52° at 4x. Bowl: flow next to the outlet 1.0 with, 0.0 without. Fixture: auto
  largest drop 31.8 m (at most 32.4 m of soil; plain 481.7 m); input pixels above 50° that stay
  above 48°: 26,127 auto vs 8,653 plain; low ground mean change +2.1 m with outlets vs +229 m of
  lake sediment without.
- Conformance: quick tier, all 6 nodes of the pack pass (`cargo test -p terrane-pack-erosion`,
  22.6 min in all); the HR9 wrappers pass rules 2, 3a, 3b with auto and with input + outlets in
  set 0 (quick ~5 min). Full tier (`TERRANE_TIER=full`): Hydraulic Erosion passes rules 1-11
  (4, 8 and 11 skipped as before: structural test, no volume declared, Global node) in 29 min;
  both HR9 wrappers pass rules 2, 3a, 3b (28 min). The other five nodes of the pack are
  unchanged by HR9 and were run in the quick tier only.
- Speed (one thread, release CLI, load about 7 from another agent): HR9 fixture at 1024: plain
  16.0 s, auto 15.0 s, input 12.6 s, outlets 18.0 s; at 2048 (tile phase, 4 threads): 22.3 s,
  20.3 s, 15.8 s. The floor itself costs well under 1 % of a step; differences come from the
  solve (shorter cuts, other outlets).

## Visual review

Rendered at 1024 (and 2048 for the auto mode) through the CLI, scratchpad
`m25-HR9-*.png` with hillshades. Auto: the input's shape with shallow gullies and kept steep
walls; no seams, no NaN. With Floor: similar, 10 m cuts. With Outlets: the painted low ground
no longer fills into sediment plains, dendritic streams drain into it. The plain node's
sediment-filled basins with straight diagonal grooves (pre-existing N11/E4 flat-routing issue)
appear in the auto result in the same places; the centre crop of the `hydraulic_bedrock` golden
shows a group of such parallel grooves (lower left). They are not caused by the floor (the plain
node has them there too), but the lead should judge them in the golden review.

## Known issues

- Floors keep closed basins closed, so lakes and their flat-routing grooves (N11/E4 known issue)
  stay; painted outlets are the remedy where wanted.
- The clamp after relaxation/creep steps adds a little volume.
- The automatic floor follows the slope at each resolution: slightly different at S and above.
- Option names (None, Input, From elevation and slope) are proposed rows of `docs/names.md`;
  `TERRANE_NAMES_STRICT=1` fails on them until the user approves them (HG2). Parameter labels
  (Bedrock, Soil depth, Soil rise, Cliff angle) and port labels (Bedrock, Outlets) are plain
  labels not listed in names.md, like HR4's.

## Edits outside the owned files

- None (besides this note and the fixture `tests/fixtures/m25/HR9.terrane`, as the task asked).

## Test commands

```sh
tools/agent-env.sh HR9 headless -- cargo test -p terrane-pack-erosion                 # ~23 min
TERRANE_TIER=full tools/agent-env.sh HR9 headless -- cargo test -p terrane-pack-erosion --lib -- conformance_hydraulic_erosion
TERRANE_TIER=full tools/agent-env.sh HR9 headless -- cargo test -p terrane-pack-erosion --test nodes -- bedrock_auto_passes bedrock_input_passes
tools/agent-env.sh HR9 headless -- cargo clippy -p terrane-pack-erosion --all-targets -- -D warnings
TERRANE_BLESS=1 tools/agent-env.sh HR9 headless -- cargo test -p terrane-pack-erosion --test nodes bedrock_fixture   # rewrites fixture + goldens
```
