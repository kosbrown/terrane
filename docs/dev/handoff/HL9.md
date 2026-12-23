# HL9: Point Stamp node - handoff

Status: built, tested (quick and full tier), images looked at. The label and option names were
already approved on 2026-12-21 (docs/names.md, gate HG2); no new names.

## What was built

- `crates/packs/terrane-pack-compose/src/point_stamp.rs`: node `compose.point_stamp` (Point
  Stamp), Pull, maskable, primary `height` -> `height`.
  - Inputs: `height` (base, optional), `points` (Points), `path` (Path), `shape` (Height, for
    Shape = Input). Output: `height`.
  - Stamps come from the Points input (radius and height x point scale, Input shapes turned by
    the point yaw), from the Path input (one every Spacing metres from each curve's start), both
    if both are connected, or, when neither is connected, from the node's own scatter
    (`ops::scatter`, the hash-grid priority Poisson scatter, after Bridson 2007).
  - Shapes: Crater (parabolic bowl, rim 0.18 of the depth at half the radius after Pike 1977,
    ejecta `(r/R)^-3` after McGetchin, Settle and Head 1973), Cone, Dome, Island, Input (the
    Shape input in a disc of Radius around the Source point, faded over the outer 30 %).
  - Blends: Max = `max(0, s_i) + min(0, s_i)` over the stamps (highest raise plus deepest cut;
    order-independent and continuous across disc edges); Add = sum in a fixed order (by a hash
    of the stamp centre, then its exact values).
  - Per request: stamps whose disc reaches the region, sorted, binned in 32 px squares; rows in
    parallel through `ops::par::for_rows_mut`, cancel flag per band.
- `src/lib.rs`: registration line, module, NODE_COUNT 3 -> 4, table row, approved-names test row.
- `tests/nodes.rs`: three harness runs (crater + Max, Input + Add with a moved Source, islands
  at the own scatter through a wrapper spec without the Points and Path inputs, because the
  harness connects every input of a spec).
- `docs/nodes/compose.md`: section "Point Stamp" and the table row.
- `tests/fixtures/m3/HL9.terrane`: Crater Field (own scatter on a noise plain, Max), Island Chain
  (islands along a polyline on a sea floor, Add), Shape Stamps (a ridged noise stamped with Add).

## How to use it

Add Point Stamp after a terrain. With nothing on Points or Path it scatters its own stamps at
least Spacing apart. Wire Fragment Scatter's points to Points for stamps at those points (its
scale is the fragment size in metres, so use a small Radius), or a path to Path for a chain.
For a natural crater set Radius about 5 x Height.

## Deviations from the plan, and why

- **Halo.** The plan says "Pull (the stamp source) with a halo of the largest stamp radius".
  Points and paths are whole-world data (contract rule 10) and the own scatter is
  tile-invariant on a region grown by the radius, so no field input needs a halo around the
  request. The stamp source (Shape input) is read on a window of one Radius around the Source
  point (plus 2 px), the same for every request, on a level of at most 1024 px across (a very
  fine request reads the shape coarser). That is the "halo of the largest stamp radius" around
  the stamp source.
- **Max blend** is defined as highest raise plus deepest cut, not `max(s_i)`: a plain max of
  signed stamps is discontinuous where a crater bowl meets another stamp's disc edge (the
  neighbour's near-zero value would replace the bowl depth). Max leaves a crease where two hills
  meet; Add merges them smoothly (that is why the fixture's Island Chain uses Add; the Max image
  is kept as well).
- **Size and depth from point values**: both scale with the point scale (geometric
  similarity); point z is not used. No separate per-point depth.
- No density mask input for the own scatter (not in the scope text; Fragment Scatter or any
  points producer gives density control through the Points input).

## Papers

- Bridson 2007, "Fast Poisson disk sampling in arbitrary dimensions" (the idea; the shared
  `ops::scatter` of E3 implements it).
- Pike 1977, "Size-dependence in the shape of fresh impact craters on the Moon" (rim height and
  depth ratios).
- McGetchin, Settle and Head 1973, "Radial thickness variation in impact crater ejecta" (the
  `(r/R)^-3` blanket).

## Speeds and memory

- 1024 px render through the release CLI (4 threads, upstream noise and PNG writing included):
  0.20-0.28 s per node of the fixture.
- 2048 px, 1 thread: Shape Stamps 0.31 s for 4.2 Mpx including PNG and hillshade writing, so the
  stamping itself is at most about 50 ns/px with the fixture's stamp density (crater field and
  island chain are within the noise of their upstream noise node).
- 4096 px (under the big-eval lock, 4 threads): Crater Field 1.90 s vs 1.68 s for its upstream
  noise alone.
- Memory: the output field plus one bin list per 32 x 32 px square (stamp indices); a request
  refuses more than 2^20 stamps or 2^25 bin entries with a clear error.

## Known issues

- Max gives a visible crease where two hills meet (by design; Add is smooth).
- The crater ejecta with Pike's proportions is subtle in a hillshade; craters read mostly as
  bowls with a sharp rim.
- The Input shape window is capped at 1024 px across, so stamping a very detailed shape at a
  much finer request resolution loses detail.
- Merge note: other M3 packages (HL20, HL21) also add nodes to this pack; NODE_COUNT and the
  register list will need a trivial merge.

## Images (looked at)

`/tmp/claude-0/s/877358074559/scratchpad/m3/m3-HL9-{crater_field,island_chain,island_chain_max,shape_stamps}{,.hillshade}.png`
(1024 px): round craters with sharp rims on a noise plain, no seams; an island chain along the
path (Add: merged; Max: creases between islands); rotated and scaled copies of the ridged shape.

## Test command

```
tools/agent-env.sh HL9 headless -- cargo test -p terrane-pack-compose
TERRANE_TIER=full tools/agent-env.sh HL9 headless -- cargo test -p terrane-pack-compose --test nodes point_stamp
TERRANE_TIER=full tools/agent-env.sh HL9 headless -- cargo test -p terrane-pack-compose --lib tests::check_pack_conformance
tools/agent-env.sh HL9 headless -- cargo clippy -p terrane-pack-compose --all-targets -- -D warnings
TERRANE_NAMES_STRICT=1 tools/agent-env.sh HL9 headless -- cargo test -p terrane-nodes --test names
```

Results 2026-12-22: compose 52 unit (incl. check_pack quick) + 1 fixture + 9 harness tests pass;
full tier check_pack (206 s) and the three Point Stamp harness runs pass; clippy -D warnings and
rustfmt clean; names (normal and strict) and `cargo xtask names` green.
