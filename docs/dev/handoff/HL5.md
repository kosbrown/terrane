# Handoff HL5: random receivers per iteration in the stream-power solve

Status: done (see "Known issues"). Commit: "M3 HL5: Random receivers per iteration in the
stream-power solve". Source idea: review row L5 (`docs/research/hesiod-review.md`).
Implemented from the paper only: Schott, Paris, Fournier, Guerin and Galin 2023, ACM TOG 42(5),
"Large-scale terrain authoring through interactive erosion simulation"; the weights are the
MFD weights of Freeman 1991 with the contour lengths of Quinn et al. 1991 (as in
`ops::flow::routing`). No Hesiod or HighMap source or docs were opened.

## What was built

- `crates/packs/terrane-pack-erosion/src/stream.rs`:
  - `pub enum Routing { Single (default), RandomPerIteration }` and the field
    `StreamExtra::routing`;
  - `pub struct RandomKey { seed, origin, level, iteration }` with `u(x, y)`: a hash of
    (seed, salt + level, world cell of the level's lattice, iteration);
  - `pub fn random_receivers(filled, fallback, allowed, key)`: each cell with allowed strictly
    lower neighbours on the filled surface takes one at random with probability
    `tan^p L / sum` (`p` = `RANDOM_EXPONENT` = `MFD_EXPONENT` 1.1); other cells keep the
    fallback receiver (outlets, flats). Parallel through `ops::par`, acyclic by construction;
  - `random_route_step`: the usual `route_step` (flood + Rho8 at the base level, `inherit` on
    finer levels) gives the filled surface and the fallback; then the random choice, on finer
    levels restricted to the inheritance corridor (`Corridor`: own parent cell or the parent's
    receiver);
  - `Solver::run_level`: with `RandomPerIteration`, every iteration but the last of a level
    routes at random; the last iteration routes as before, so the receivers passed on to the
    next level and to the outputs keep the stable structure (plan 2.5 item 3).
- `crates/packs/terrane-pack-erosion/src/hydraulic.rs` (outside ownsFiles, wiring only): the
  parameter `routing` (label "Routing", group Solve, options `single` "Single receiver"
  (default) and `random` "Random per iteration", the approved names of docs/names.md),
  `Settings::routing`, passed in `StreamExtra`; module doc line. Cut Deepen is unchanged.
- `crates/packs/terrane-pack-erosion/tests/nodes.rs`: HL5 tests and `routing_project()`.
- Fixture `tests/fixtures/m3/HL5.terrane` ("Mountains" ridged noise, "Hydraulic Erosion"
  Single receiver and "Random Receivers", both S 1024, 60 iterations, erosion 2).
- `docs/nodes/erosion.md`: parameter, section "Random receivers per iteration (HL5)", speed,
  limits.

`impl_version` stays 2: the default runs no new code, the old goldens pass unchanged.

## Names

Option names "Single receiver" and "Random per iteration" are the approved row of
docs/names.md. The parameter label "Routing" is a parameter label (docs/names.md lists no
parameter labels, as noted by HL4), so no row was added; if the lead wants it listed it needs
approval.

## How to use it

Set Routing to Random per iteration on Hydraulic Erosion.

```sh
tools/agent-env.sh HL5 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m3/HL5.terrane --node "Random Receivers" --res 1024 --out /tmp/r.png
```

Images looked at (1024 px, CLI) in `/tmp/claude-0/s/877358074559/scratchpad/m3/` (scratch):
`m3-HL5-hydraulic-erosion(.hillshade).png` (before = Single receiver),
`m3-HL5-random-receivers(.hillshade).png` (after), and their `-flow.png`. No seams, no NaN
holes, the same network; the random version has fewer and softer long straight diagonal
grooves and slightly more winding channels. The 1-thread and 4-thread renders are identical
files.

## Deviations from the plan

- **Corridor on finer levels.** The first version let every cell of a finer level choose
  freely among all lower neighbours (full flood per iteration). The random channels then cut
  across the inherited parent network, and the inherited routing of the last iteration read
  them as lakes: large black areas and broken streams in the Flow output of the fixture. Now
  the random choice on finer levels is limited to the inheritance corridor (own parent cell
  or the parent's receiver). The base level (where most iterations run) chooses freely.
- **Hash key.** The plan says "hash of (base-level world cell, level, iteration)". Keying on
  the base-level cell alone would give all cells of an 8 x 8 block at level 3 the same number,
  so their choices would be correlated. The key is the world cell of the level's own lattice
  (which refines the base-level cell: base cell + position inside it), plus level and
  iteration. It is still world-aligned, so tile- and region-independent.
- **Weights.** "slope^p" is implemented as the MFD weights `tan^p L` (with the Quinn contour
  length `L`), so that the expectation is exactly the MFD accumulation of `ops::flow`; `p` is
  the fixed MFD exponent 1.1, not a parameter (no parameter is in the plan).

## Measurements

- Cone (31 px, 32,000 draws): worst cell of the mean drainage area vs the MFD accumulation
  2.5 % (pure Monte Carlo error: 9.1 % at 4000 and 4.7 % at 16,000 on a 41 px cone).
- Straight runs of the channels on a tilted bumpy plane (130 px, S 128): one level: mean
  2.38 -> 2.14 cells, runs >= 4 18.0 % -> 16.0 %, runs >= 8: 27 -> 14; four levels: mean
  3.20 -> 3.01, runs >= 4 28.0 % -> 26.1 %.
- On the 1024 fixture a proxy (steepest-descent runs of the 16-bit output heights on flow >
  0.5) shows no measurable difference (mean 1.281 vs 1.275): the tile phase detail dominates
  at 1:1, and Rho8 already breaks most grid-aligned runs.
- Speed (HL5 fixture, whole 1024 world incl. noise, one thread, release CLI, load 2 to 4):
  Single 11.5 s, Random 20.1 s; peak RSS 216 / 219 MB.

## Known issues

- The effect over Rho8 is modest; the flat routing of lake plains (straight diagonal grooves)
  is unchanged.
- About 75 % more solve time (powers per neighbour per step).

## Tests

```sh
tools/agent-env.sh HL5 headless -- cargo test -j 2 -p terrane-pack-erosion
```

`stream::tests::{random_receivers_average_to_the_mfd_accumulation_on_a_cone,
random_key_is_keyed_on_world_cells, random_receivers_shorten_the_straight_runs}`,
`tests/nodes.rs::{routing_single_gives_the_bits_of_the_default,
routing_random_one_and_four_threads_give_the_same_bits,
routing_random_passes_rules_2_and_3_of_the_harness, routing_fixture_matches_the_built_project}`
and `conformance_hydraulic_erosion` (random parameter sets now also draw Routing).
`TERRANE_BLESS=1` on `routing_fixture_matches_the_built_project` rewrites the fixture.

Files touched outside `ownsFiles`: `crates/packs/terrane-pack-erosion/src/hydraulic.rs`
(parameter wiring, see above) and the fixture `tests/fixtures/m3/HL5.terrane` (asked for by
the task).
