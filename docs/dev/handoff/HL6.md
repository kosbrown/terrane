# Handoff HL6: Stochastic flow accumulation

## 1. Status

Done in code and tests (M3, review idea L6). Open items that need people: the lead's look at
the fixture images (section 7) and the user's approval of the parameter label "Flow
accumulation" (see section 5; the options Routed and Stochastic are approved in names.md).

## 2. Licence check (done first)

`docs/research/hl6-licence.md`, written before any code:

- `erosiv/geotransport`: **MIT** ("Copyright (c) 2026 erosiv Studio GmbH"), confirmed from the
  upstream `LICENSE` file only. No source file of the repository was opened or followed, so
  `THIRD-PARTY.md` has no new section.
- Paper: N. McDonald and G. Cordonnier, "Stochastic Geomorphological Transport for Terrain
  Erosion Simulation", ACM Transactions on Graphics 45(4), article 78 (SIGGRAPH 2026),
  DOI 10.1145/3811336.

## 3. What was built

`crates/terrane-core/src/ops/flow/stochastic.rs` (new, exported from `ops::flow`):

```rust
pub enum Accumulation { Routed, Stochastic(StochasticKey) }   // run(&Mfd, Option<&[f32]>)
pub struct StochasticKey { seed, origin: [i64; 2], block: u32, particles: u32 }
    // for_region(seed, &Region) (block 4, 4 particles), with_density(block, particles), check()
pub fn accumulate(mfd: &Mfd, weight: Option<&[f32]>, key: &StochasticKey) -> Result<Vec<f32>, NodeError>;
pub struct Blocks;      // of(grid, &key), len(): world-aligned source blocks in raster order
pub struct Deposits;    // new(n), to_flow(particles): fixed-point sums (AtomicU64)
pub fn walk_blocks(mfd, weight, key, blocks: Range<usize>, &Deposits) -> Result<(), NodeError>;
pub const DEFAULT_BLOCK, DEFAULT_PARTICLES, MAX_BLOCK, MAX_PARTICLES, FIXED_BITS, MAX_WEIGHT, STOCHASTIC_SALT;
```

Method (own design on the paper's idea; module docs have the details):

- The grid is cut into world-aligned source blocks of `block` px. Each block starts `particles`
  walks; a walk starts on a cell picked with probability `w_c / W` (weight-importance sampling,
  stratified per block) and carries the block total `W`.
- A walk deposits `W` on each cell it passes and steps to one lower neighbour, picked with the
  probabilities of the MFD graph (`routing::Mfd`, so Flow spread Adaptive/Fixed applies). It
  stops at a cell without targets (outlet).
- The expected deposit per particle is exactly the MFD accumulation (a Neumann series over
  paths); dividing by the particle count is the analytic normalisation. No D8/Rho8 streaks:
  the walks follow the multiple-flow split, not single receivers.
- Determinism: random numbers `hash(seed, mix(STOCHASTIC_SALT, k), bx, by, t)` per particle `k`
  of world block `(bx, by)` and step `t`; deposits are fixed-point integers (20 fraction bits)
  added atomically, so the sum is order independent: the same bits for any thread count and
  any split of the blocks into tiles. A cycle in the graph is an error, not a hang.

Users (each a new Enum parameter `flow_accumulation`, label "Flow accumulation", options
`routed` "Routed" (default) and `stochastic` "Stochastic"; seed = node seed):

| Node | File | What it changes |
|---|---|---|
| Water Bodies | `terrane-pack-water/src/bodies.rs` | only the `flow` output (and its mask) |
| Drainage Metrics | `terrane-pack-datamaps/src/drainage_metrics.rs` | only the Wetness index; `upslope_ln_area` takes an `Accumulation` |

The default is Routed, so the old results stay bit-equal: no `impl_version` raise and no golden
change (the packs' conformance and golden tests pass unchanged).

Bench: `crates/terrane-core/benches/flow.rs`, new row `stochastic_accumulate/<res>/t<n>`.
Fixture: `tests/fixtures/m3/HL6.terrane` (noise, Hydraulic Erosion, then "Water Routed",
"Water Stochastic", "Drainage Routed", "Drainage Stochastic").
Docs: `docs/nodes/water.md`, `docs/nodes/datamaps.md` (parameter sections).

## 4. How to use it

```rust
use terrane_core::ops::flow::stochastic::{Accumulation, StochasticKey};
let m = mfd_with(&flooded.filled, &recv, &Outlets::EDGES, MfdExponent::ADAPTIVE, region.px)?;
let acc = Accumulation::Stochastic(StochasticKey::for_region(ctx.seed(), &region)).run(&m, rain)?;
```

Run it in `prepare` (global). For the frozen discharge of Hydraulic Erosion the same one-line
switch applies (`Accumulation::run` on the MFD graph); not wired, see section 6.

## 5. Deviations from the plan, and why

- **Source blocks.** The first version started particles on every cell (8 per cell): 94 s at
  1024 px on one thread. The work is walks x mean path length (hundreds of cells). Blocks of
  4 x 4 px with 4 particles (one walk per 4 cells), the start cell picked by weight, keep the
  mean exact and cut the time to about 3 s. The price is noise on ridges (cells that few walks
  pass), which the user sees as a grainy look.
- **"Across tiles".** The stochastic sum is global (prepare at S, as the plan says). The test
  for tiles is that any split of the source blocks into ranges, run in any order, gives the
  same bits as one run (`same_bits_for_any_tiling_of_the_source_blocks`); seeds are keyed on
  world blocks.
- **Parameter label.** names.md approves the options ("Flow accumulation methods: Routed,
  Stochastic"); the parameter label "Flow accumulation" (id `flow_accumulation`) is taken from
  that row, as HR8 took "Flow spread" from "Flow spread options". No row was added; if the user
  wants the label listed separately, add it as "proposed". No particle-count or block-size
  parameter was exposed (no approved names); the defaults are constants.
- No GPU kernel (none asked for).

## 6. Known issues

- **Speed** (dev profile = opt-level with debuginfo, `--quick`, machine load 8 on 4 cores from
  other agents' builds, so the numbers are rough): 512 px: 0.26 s at 1 thread, 0.14 s at 4;
  1024 px: 3.0 s at 1 thread, 2.8 s at 4. Exact MFD on the same graph: 0.34 s at 1024.
  The 4-thread gain at 1024 is small: atomic adds on hot channel cells contend and the walks
  are memory bound; under the load at the time the measurement is not reliable. Expect about
  4x the time per doubling of S (cells x path length); S = 4096 would take around a minute.
- **Memory**: 8 bytes per cell for the sums plus 8 bytes per cell for a weight map (with rain).
- **Noise**: ring means on a cone are within 1.1 % of MFD; the spread of sector means around a
  ring is under 2 % at 8 walks per cell and under 12.5 % at the default density (stated bounds
  in the tests: 5 % and 15 %). On a small diverging grid the Water Bodies `flow` map, which is
  normalised by its largest value, can look darker than Routed because a few cells get a lot of
  walks.
- Hydraulic Erosion's frozen discharge is not switched (it routes single receivers, see HR8),
  so only the two nodes above use it.

## 7. Images

Rendered from `tests/fixtures/m3/HL6.terrane` (see the test command); the lead should compare
"Water Routed"/"Water Stochastic" `flow` and "Drainage Routed"/"Drainage Stochastic" `wetness`.

## 8. Edits outside the owned files

- `crates/terrane-core/benches/flow.rs`: the bench row (DoD).
- `crates/packs/terrane-pack-water/src/bodies.rs`, `crates/packs/terrane-pack-datamaps/src/drainage_metrics.rs`:
  the option (plan: "the first users are Water Bodies and Drainage Metrics"), plus tests.
- `docs/nodes/water.md`, `docs/nodes/datamaps.md`, `docs/research/hl6-licence.md`,
  `tests/fixtures/m3/HL6.terrane`.

## 9. Test command

```sh
tools/agent-env.sh HL6 headless -- cargo test -p terrane-core --test flow_stochastic --lib -- stochastic
tools/agent-env.sh HL6 headless -- cargo test -p terrane-core --test flow_stochastic
tools/agent-env.sh HL6 headless -- cargo test -p terrane-pack-water -p terrane-pack-datamaps
tools/agent-env.sh HL6 headless -- cargo clippy -p terrane-core -p terrane-pack-water -p terrane-pack-datamaps --all-targets -- -D warnings
tools/agent-env.sh HL6 headless -- cargo bench --profile dev -p terrane-core --bench flow -- --quick stochastic
target/debug/terrane eval tests/fixtures/m3/HL6.terrane --node "Drainage Stochastic" --port wetness --res 1024 --out /tmp/wet.png
```
