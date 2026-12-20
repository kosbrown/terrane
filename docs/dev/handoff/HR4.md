# Handoff HR4: nonlinear hillslope creep in Hydraulic Erosion

Status: done (see "Known issues"). Commit: "M2.5 HR4: Nonlinear hillslope creep in Hydraulic
Erosion". Source idea: review row R4 (`docs/research/hesiod-review.md`), implemented from the
papers only: Roering, Kirchner and Dietrich 1999 (Water Resources Research 35(3)); Roering,
Kirchner and Dietrich 2001 (Geology 29(2)).

## What was built

- New module `crates/packs/terrane-pack-erosion/src/creep.rs` (the kernel):

  ```rust
  pub const RATIO_CAP: f64 = 0.99;   // S / Sc cap
  pub const C_MAX: f64 = 0.125;      // largest face coefficient of a step
  pub const C0_TARGET: f64 = 0.02;   // aimed K dt / px^2 per step
  pub struct CreepGrid { pub w: usize, pub h: usize, pub px: f64 }
  pub struct CreepCfg { pub k: f64, pub critical: f64, pub years: f64,
                        pub channel_area: f64, pub max_steps: u32 }   // CreepCfg::OFF
  pub struct CreepPlan { pub steps: u32, pub c0: f64, pub saturated: bool }
  impl CreepCfg { pub fn is_on(&self) -> bool; pub fn plan(&self, px: f64) -> CreepPlan }
  pub fn face_coeff(sx: f64, sy: f64, c0: f64, sc: f64) -> f64;
  pub fn flux(s: f64, k: f64, sc: f64) -> f64;
  pub fn step(g, h: &[f64], hill: &[bool], fixed: &[bool], weight: Option<&[f32]>,
              c0: f64, sc: f64) -> Result<(Vec<f64>, f64 /* exported m^3 */), NodeError>;
  pub fn run(g, h: &mut [f32], hill, fixed, weight, cfg: &CreepCfg,
             cancel: impl FnMut() -> Result<(), NodeError>) -> Result<f64, NodeError>;
  ```

  Law `q = K S / (1 - (S/Sc)^2)`, `S/Sc` capped at 0.99. Explicit flux form on the 4-neighbour
  faces (face gradient: own difference across plus the mean cross difference of its two
  cells), Jacobi (all fluxes from the heights before the step), parallel through
  `ops::par::map_chunks` with fixed chunks, f64 inside a call. Faces move soil when at least
  one cell is a hillslope cell; fixed cells (outlets) keep their height and only take soil.
- `stream.rs`: `solve_with(inp, cfg, &CreepCfg, cancel)`; `solve` calls it with
  `CreepCfg::OFF` (so `StreamCfg` and its literal in `benches/erosion.rs` are unchanged).
  `StreamOut` gained `creep_exported: f64` and `creep_saturated: bool`. In each iteration the
  creep runs after the deposition (before the collapse of Cut Deepen and the lake area clamp)
  on cells with drainage area below `channel_area`, with the grid edge and the sea as outlets
  and the `area` mask as weight.
- `hydraulic.rs`: Hydraulic Erosion parameters `creep` (label "Creep", Float 0..100, soft
  0..1, default 0, group Solve) and `critical_slope` ("Critical slope", Angle, default 35°,
  clamped to 1..85°); constants `CREEP_YEARS_PER_ITERATION = 10_000.0`, `CREEP_MAX_STEPS = 32`;
  `pub fn creep_cfg(k, critical, ac) -> CreepCfg`. Stat `creep_exported_m3`; warning when the
  creep saturates. Cut Deepen has no creep. `impl_version` unchanged (creep 0 is bit-equal).
- `lib.rs`: `pub mod creep;` (the pack crate owns its module list) and the module docs.
- Docs: `docs/nodes/erosion.md` (parameters, "Hillslope creep (HR4)" section with method,
  steps, checks, fixture, how to choose K, cost per pixel, limits).
- Fixture `tests/fixtures/m25/HR4.terrane` (built in `tests/nodes.rs::creep_project`): 700 m
  ridged mountains + N11 hills, Hydraulic Erosion at S 1024 with 80 iterations, erosion 2.5,
  without ("Hydraulic Erosion") and with creep 0.003 at 35° ("With Creep").
- Golden `crates/packs/terrane-pack-erosion/tests/golden/hydraulic_creep/height.tgf` and
  `height.hillshade.png` (centre 256 px crop at 1024 px = S).

## How to use it

Set Creep on a Hydraulic Erosion node (0.002 to 0.01 m²/yr on the default 16 km world). CLI:

```sh
tools/agent-env.sh HR4 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m25/HR4.terrane --node "With Creep" --res 1024 --out /tmp/c.png
```

## Deviations from the plan, and why

- Step size: the plan says "the step size comes from the capped diffusivity". Taken literally
  (dt from `K / (1 - 0.99^2)` and a fixed step count) the result would not depend on `K` at
  all, and a stable step for the full law needs about 50x (secant) to 5000x (linearised) more
  steps than the gentle-slope law. Built instead: per solve iteration
  `n = min(32, ceil(K T / (px^2 * 0.02)))` equal steps (from K, the time and the pixel size
  only, not from the data), and every face coefficient capped at 1/8 (the "capped
  diffusivity"): each step keeps the discrete maximum principle and is stable for any data.
  Where the cap binds (slopes near or above Sc with a large step, or saturated K) the creep
  is slower than the law asks; the node warns when the 32 steps are too few.
- Model time: the plan gives K in m² per year but no time per iteration. One solve iteration
  is 10,000 years of creep (`CREEP_YEARS_PER_ITERATION`), independent of the Erosion strength.
- The creep runs after the deposition step of the iteration (the plan: "after the implicit
  stream-power step"), so the deposition's mass accounting is not disturbed.
- Outlets take soil but never give it (a high map edge does not feed the interior).
- Volume test at 1e-9 is on the f64 kernel (`creep::tests::volume_change_equals_the_export`);
  the solve stores f32 heights after each iteration's creep, so the node-level volume carries
  f32 rounding.
- Tile phase rule 3b: tested with a test-only wrapper node whose `creep` default is 0.5
  (`tests/nodes.rs::creep_passes_rules_2_and_3_of_the_harness`, rules 2, 3a, 3b); the pack
  conformance also draws random creep values in its parameter sets 1+.

## Edits outside the owned files

- `crates/packs/terrane-pack-erosion/src/lib.rs`: `pub mod creep;` and two doc lines (the pack
  crate may change its own module list, agents.md).
- `tests/fixtures/m25/HR4.terrane` (new, as the task asked).

## Measured

- Conformance: quick tier, all 6 nodes of the pack pass (`cargo test -p terrane-pack-erosion`,
  about 7 min for the lib tests); full tier (`TERRANE_TIER=full`), all 6 nodes pass (31 min),
  and the creep-on wrapper passes rules 2, 3a and 3b in both tiers (full: 24 min). The
  existing goldens (`river_detail_16x`) are unchanged.

- Analytic 1D test: relief 46.988 m vs 46.980 m analytic; worst profile error 0.02 % of the
  relief (limit 5 %); largest slope 0.723 with Sc 0.8.
- Fixture at 1024: hillslope Laplacian roughness 0.64 m with creep vs 6.36 m without.
- Speed, one thread, release, CLI on the fixture (machine shared with another agent, load
  about 3): without creep about 16 s, creep 0.003 about 22 s, creep 0.3 (saturated, 32 steps)
  about 61 s; about 35 ns per cell and creep step.

## Visual review

Rendered at 1024 px through the CLI, before and after (scratchpad
`m25-HR4-Hydraulic_Erosion*.png`, `m25-HR4-With_Creep*.png`). With creep: dendritic valleys
with rounded ridges and spurs (convex hilltops), the hatched diagonal grooves of the plain
solve on filled plains mostly gone, no seams, no NaN. On the high N11 mountains (2200 m,
slopes far above 35°) every creep value smoothed whole mountain sides: expected from the law
(every slope above Sc creeps at the capped rate), documented under "Choosing K".

## Known issues

- On lake plains the flat routing still leaves a few straight-edged rims and short diagonal
  lines (pre-existing N11/E4 issue, softened by creep, not removed).
- Creep runs only in the solve at S; the tile phase above S adds no creep of its own.
- Strong creep on small pixels saturates at 32 steps per iteration (warning).
- The parameter labels "Creep" and "Critical slope" are plain parameter labels (docs/names.md
  lists no parameter names for HR4); the user may rename them at the HG2 gate.

## Test commands

```sh
tools/agent-env.sh HR4 headless -- cargo test -p terrane-pack-erosion            # all pass (~12 min)
TERRANE_TIER=full tools/agent-env.sh HR4 headless -- cargo test -p terrane-pack-erosion --lib --test nodes -- conformance creep_passes
tools/agent-env.sh HR4 headless -- cargo clippy -p terrane-pack-erosion --all-targets -- -D warnings
TERRANE_BLESS=1 tools/agent-env.sh HR4 headless -- cargo test -p terrane-pack-erosion --test nodes creep_fixture   # rewrites fixture + golden
```
