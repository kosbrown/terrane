# Handoff HR8: Adaptive MFD exponent in ops::flow

## 1. Status

Done (M2.5, review idea R8), except the items of the definition of done that need people: the
user's approval of the proposed option names "Adaptive" and "Fixed" (gate HG2) and the lead's
look at the golden hillshades. Commit "M2.5 HR8: Adaptive MFD exponent in ops::flow" (code,
re-blessed goldens, docs, fixture in one commit) and this note.

## 2. What was built

`crates/terrane-core/src/ops/flow/routing.rs` (additive API):

- `pub enum MfdExponent { Fixed(f64), Adaptive { p_min: f64, p_max: f64 } }` with
  `MfdExponent::ADAPTIVE` (p_min 1.1, p_max 10, the paper's values; also `MFD_P_MIN`,
  `MFD_P_MAX`), `fn at(&self, tan_max: f64) -> f64` and `fn check(&self) -> Result<(), NodeError>`.
- `pub fn mfd_with(filled, flat, outlets, exponent: MfdExponent, px: f64) -> Result<Mfd, NodeError>`.
  Adaptive: per cell `p = p_min + (p_max - p_min) * min(e, 1)`, `e` = the steepest downslope
  gradient in true units (height difference over `d * px`, `d` = 1 or sqrt 2). The weights
  are `(tan / tan_max)^p * L` (the scale cancels in the normalisation; this keeps p = 10 from
  overflowing). Fixed: the old pass, same operations in the same order, so the same bits for
  every `px`.
- `pub fn mfd(filled, flat, outlets, p)` is unchanged: it calls `mfd_with(.., Fixed(p), 1.0)`.

Callers (each gets the Enum parameter `flow_spread`, label "Flow spread", options
`adaptive` "Adaptive" (default) and `fixed` "Fixed", and `impl_version` 2):

| Node | File | What Flow spread changes | Fixed means |
|---|---|---|---|
| Water Bodies | `terrane-pack-water/src/bodies.rs` | only the `flow` output | exponent 1.1 (old) |
| Pigment Transport | `terrane-pack-weather/src/pigment.rs` | both outputs | exponent Flow focus (old); Flow focus is shown only with Fixed |
| Drainage Metrics | `terrane-pack-datamaps/src/drainage_metrics.rs` | Wetness index | exponent 1.1 (old) |

Pigment: `route_pigment` keeps its signature and result (Fixed(`cfg.focus`));
`route_pigment_with(.., spread: MfdExponent, ..)` and `flow_spread(&Params)` are new, so the
pack's tests and bench (not HR8 files) did not change. Drainage Metrics: `Settings` has a new
field `spread`; `upslope_ln_area(height, spread)`.

Hydraulic Erosion: checked, it routes with single receivers (`route`, `Receivers`) and never
calls `mfd`, so it is unchanged.

Bench `crates/terrane-core/benches/flow.rs`: new row `mfd_adaptive_accumulate/<res>/t<n>`.
Fixture `tests/fixtures/m25/HR8.terrane`: noise -> Hydraulic Erosion -> each of the three
nodes twice (labels "... Adaptive" and "... Fixed").

## 3. How to use it

```rust
use terrane_core::ops::flow::routing::{MfdExponent, mfd_with};
let m = mfd_with(&flooded.filled, &recv, &Outlets::EDGES, MfdExponent::ADAPTIVE, region.px)?;
let acc = m.accumulate(&m.order()?, None)?;
```

```sh
target-gpu/release/terrane eval tests/fixtures/m25/HR8.terrane --node "Drainage Adaptive" \
  --port wetness --res 1024 --out /tmp/wet.png
```

## 4. Deviations from the plan

- Plan test "on a cone the adaptive flow is ... more spread on the flat top than Fixed(1.1)":
  impossible as written, since the adaptive exponent is never below p_min = 1.1. The test
  checks instead that on the flat top (tan 0.02, p 1.28) the spread is within 0.02 of
  Fixed(1.1) (mean largest weight), much wider than on the flanks (by more than 0.2) and much
  wider than Fixed(10); on the flanks (tan 1.5) the flow is more concentrated than Fixed(1.1)
  by more than 0.1.
- The adaptive law needs the true slope, so `mfd_with` takes the pixel size; `mfd` (pixel
  units) stays for Fixed.
- Pigment Transport in Adaptive ignores Flow focus (the paper's law has no free exponent).
  An old project that set Flow focus gets the adaptive spread until the user picks Fixed, like
  every node whose impl_version rose.
- Goldens: only the Drainage Metrics wetness golden changed. The Water Bodies goldens do not
  include `flow` (the only output Flow spread changes) and stayed bit-equal; the weather pack
  has no image goldens (its fixture test checks the project file, which stores only set
  parameters). Adding a `flow` golden would need an edit of `terrane-pack-water/tests/nodes.rs`
  (not an HR8 file); not done.

## 5. Contract change requests

None. The node contract is unchanged (new parameters only).

## 6. Edits outside the owned files

- `tests/fixtures/m25/HR8.terrane` (new; required by the task).
- A small `#[cfg(test)] mod tests` at the end of `bodies.rs` (owned file).

## 7. Verification, measured speeds and known issues

- **Fixed = old bits**: (1) unit test `mfd_fixed_is_the_old_result_bit_for_bit` against a copy
  of the pre-HR8 pass, p in {1.1, 0.7, 4}, px in {1, 7.5}; (2) with the three defaults set to
  Fixed, the whole test suites of water, weather and datamaps passed against the old goldens
  (tolerance 0); then the defaults went to Adaptive and only `drainage_metrics/wetness.*` was
  re-blessed; (3) `pigment::tests::fixed_spread_is_route_pigment_bit_for_bit_and_adaptive_differs`.
- 1 and 4 threads: `mfd_adaptive_same_bits_for_1_and_4_threads` (200 x 200, 3 chunks).
- Images looked at (1024 px, CLI, Fixed left and Adaptive right): Water Bodies `flow`, Pigment
  Transport `color`, Drainage Metrics `wetness`, plus the golden wetness color and hillshade
  (256 px). Adaptive gives thinner, sharper flow lines on slopes; no seam, stripe, grid
  pattern or NaN. Water flow: mean 0.00126 vs 0.00124, max difference 0.034; wetness: max
  difference 0.19 of the normalised range. The straight parallel lines on filled lake flats
  (flat routing, existing N11/E4 issue) look the same in both.
- Noise -> Hydraulic Erosion (fixture, 1024 px): the erosion `flow` output is bit-equal for
  `--compute cpu` and `--compute gpu --gpu-allow-software` (lavapipe). The Water Bodies `flow`
  output (adaptive) is bit-equal too. Water Bodies `streams` and the erosion `height` differ in
  a few bytes between CPU and GPU; that comes from the GPU noise kernel upstream (rule 12
  tolerance), not from ops::flow, and is the same with Fixed.
- Speeds: see the bench table below. The CLI at 1024 px (4 threads, release, including the
  erosion upstream and the whole node): Water Bodies `flow` 59 s Adaptive / 64 s Fixed;
  Pigment 92 / 87 s; Drainage 27 / 27 s, so the adaptive spread costs nothing visible.
- The option names are only proposed until the user approves them (HG2). The names tests
  (`cargo test -p terrane-nodes --test names`, strict check included) and `cargo xtask names`
  pass.
- The lead has not yet looked at the golden hillshades.

Bench `flow` (`--quick`, this machine, 4 cores, MFD weights + Kahn order + accumulation):

| Row | 512 t1 | 512 t4 | 1024 t1 | 1024 t4 |
|---|---|---|---|---|
| `mfd_accumulate` (Fixed 1.1) | 63.3 ms | 28.1 ms | 251.8 ms | 118.4 ms |
| `mfd_adaptive_accumulate` | 57.6 ms | 27.0 ms | 231.1 ms | 119.4 ms |

About 110-240 ns/px; adaptive is as fast as fixed (the Kahn order and accumulation are
sequential and dominate at 4 threads).

Full-tier conformance (`TERRANE_TIER=full`): datamaps `check_pack_conformance` ok (363 s);
water `conformance_water_bodies` and `conformance_river_channel` ok (622 s); weather
`conformance_pigment_transport` and `conformance_mineral_staining` ok (the weather pack runs
per-node tests; its `check_pack_conformance` is ignored by design). Quick tier: every test of
terrane-core, water, weather, datamaps and erosion passes.

## 8. Test commands

```sh
tools/agent-env.sh HR8 headless -- cargo test -p terrane-core --lib flow::routing   # 15 pass
tools/agent-env.sh HR8 headless -- cargo test -p terrane-pack-water -p terrane-pack-weather -p terrane-pack-datamaps
TERRANE_TIER=full tools/agent-env.sh HR8 headless -- cargo test -p terrane-pack-datamaps --lib check_pack_conformance
TERRANE_TIER=full tools/agent-env.sh HR8 headless -- cargo test -p terrane-pack-water -p terrane-pack-weather --lib conformance
tools/agent-env.sh HR8 headless -- cargo bench -p terrane-core --bench flow -- --quick mfd
```

Papers: Freeman 1991 (MFD, Computers and Geosciences 17(3)); Quinn, Beven, Chevallier and
Planchon 1991 (contour lengths, Hydrological Processes 5); Qin, Zhu, Pei, Li, Zhou and Yang
2007, "An adaptive approach to selecting a flow-partition exponent for a multiple-flow-direction
algorithm", International Journal of Geographical Information Science 21(4).
