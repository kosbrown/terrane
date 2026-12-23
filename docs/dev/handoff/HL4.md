# Handoff HL4: uplift-driven mountain growth in Hydraulic Erosion

Status: done (see "Known issues"). Commit: "M3 HL4: Uplift-driven mountain growth in Hydraulic
Erosion". Source idea: review row L4 (`docs/research/hesiod-review.md`). Implemented from the
papers only: Braun and Willett 2013 (Geomorphology 180-181, the implicit stream-power equation
with the uplift term), Cordonnier et al. 2016 (Computer Graphics Forum 35(2), uplift-driven
terrain), Schott et al. 2023 (ACM TOG 42(5)). No Hesiod or HighMap source or docs were opened.

## What was built

- `stream.rs`:
  - `pub struct Uplift<'a> { mask: &Field, total_m: f64 }` and the new field
    `StreamExtra::uplift: Option<Uplift>`; `StreamOut::uplift: Option<Vec<f32>>` (uplift over
    the whole solve per cell of the prepare region).
  - Every eroding iteration (all levels) first raises each cell by `U dt` = mask x `total_m` /
    (iterations + levels above the base x fine iterations), then routes, computes the drainage
    area, the implicit stream power and the deposition as before. With step 3 this is
    `h_i' = (h_i + U dt + F h_r') / (1 + F)` (Braun and Willett 2013, `n = 1`).
  - Outlets (grid edge, sea, painted outlets) are the base level: uplift 0 there. The mask is
    area-averaged per level (`mask_or`). The running total of each level is carried to the next
    level bilinearly (`level_uplift`) and pasted onto the prepare region (`paste_finest`).
  - The bedrock floor (HR9) does not rise with the uplift (uplifted ground above it is
    erodible).
- `hydraulic.rs` (Hydraulic Erosion only; Cut Deepen unchanged):
  - optional input `uplift` (Mask, label "Uplift"), after `outlets`;
  - parameters `uplift_rate` ("Uplift rate", m per year, 0..0.1, default 0.001,
    `UPLIFT_RATE_DEFAULT`) and `duration` ("Duration", years, 1000..1e8, log slider, default
    1,000,000, `UPLIFT_DURATION_DEFAULT`), group "Uplift"; total uplift = rate x duration;
  - prepare passes the uplift to `stream::solve_ext` only when the input is connected and the
    total is above 0; reports the statistic `uplift_m3`;
  - `HydroState::uplift: Option<Arc<Field>>`: wear, deposit, Preserve volume (`uplifted_input`)
    and the deposit detail of the tile phase (`detail_level`) measure the change against the
    input plus the uplift, so the uplift is not a deposit.
- Docs: `docs/nodes/erosion.md` (parameters, input, section "Tectonic uplift (HL4)", speed,
  limits).
- Fixture `tests/fixtures/m3/HL4.terrane` (built by `tests/nodes.rs::uplift_project`):
  "Plain" (fBm, 60 m amplitude, base 100 m), "Ridge Noise" (one-octave ridged noise,
  period 14 km) -> "Ridge" (Band Select above 850 m of 1000, falloff 250 m; stands in for a
  painted mask), "Hydraulic Erosion" (plain, S 1024, 80 iterations, erosion 2.5) and
  "With Uplift" (same plus uplift 0.001 m/yr for 1e6 years, Ridge on Uplift).
- Golden `crates/packs/terrane-pack-erosion/tests/golden/hydraulic_uplift/height.tgf` with its
  hillshade (centre 256 px crop at 1024 px = S).

`impl_version` stays 2: without the Uplift input every result is the same bits (old goldens
`river_detail_16x`, `hydraulic_creep`, `hydraulic_bedrock`, `hydraulic_outlets` pass unchanged;
a test checks no input with other rate/duration and input with rate 0 against the default).

## Names

Input label "Uplift" and parameter labels "Uplift rate" and "Duration" are parameter/input
labels; `docs/names.md` lists node labels, type ids and option names only (the HR4/HR9
parameter labels are not in it either), so no row was added. If the lead wants them listed,
they are new and need approval.

## How to use it

Wire a mask (Paint Mask, Band Select, ...) into Uplift where the land should rise; set Uplift
rate x Duration to the wanted total rise; raise Erosion for lower, more dissected ranges.

```sh
tools/agent-env.sh HL4 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m3/HL4.terrane --node "With Uplift" --res 1024 --out /tmp/u.png
```

Images looked at (1024 px, CLI): `m3-HL4-plain`, `m3-HL4-ridge`, `m3-HL4-hydraulic-erosion`
(before: the node without uplift, nearly flat plain), `m3-HL4-with-uplift` (after) and
`m3-HL4-with-uplift-flow`, in `/tmp/claude-0/s/877358074559/scratchpad/m3/` (scratch, not
kept). The uplifted arc is a mountain range with dendritic valleys running off both flanks,
spurs between them and the plain unchanged around it; no seams, no NaN holes. The fine
diagonal striping on the slopes at 1:1 is the same as in the existing node without uplift
(HR4 fixture), from the D8/Rho8 routing at S, not new.

## Measurements

- Steady state (`stream::tests::uniform_uplift_reaches_the_steady_slope_area_relation`, 48 x
  48 cells, 8 m, `K dt` 0.1, `U dt` 0.5 m, 1500 steps, no deposition and relaxation): median
  slope ratio of every area class 1 to 256 cells 1.0000; fitted exponent -0.5000 (expected
  -0.5); 2114 of 2116 cells within 5 %, the other two (divide cells that alternate between two
  Rho8 receivers) within 10 %.
- HL4 fixture at 1024: ridge core (mask > 0.99, 289,397 px) rises 917 m on average (323 to
  1000 m); away from the mask the median change against the plain solve is 0.73 m; mean
  deposit mask on the core 0.000; 2720 stream pixels on the core.
- Speed (one thread, release CLI, whole 1024 world including noise, load 5): without uplift
  22.7 s, with uplift 21.8 s; the uplift itself is one addition per cell and step. Peak RSS
  258 MB (4 threads).

## Deviations from the plan

- The plan says "with uniform uplift ... reaches S = (U/K)^(1/n) A^(-m/n) within 5 %". Met for
  every area class (median), for the fitted exponent and for 99.9 % of cells; not for every
  single cell: two divide cells cycle between two Rho8 receivers of nearly equal slope (the
  routing is a function of the heights, and their heights depend on the receiver), within
  10 %. The test states this.
- Duration sets only the uplift per step; the erosion per step keeps `K dt` = 0.015 x Erosion
  (old meaning) and the creep keeps 10,000 years per step, so old projects keep their bits.
- Outlets do not rise (Braun and Willett's fixed base level); uplift painted over the sea does
  not lift the sea floor.

## Known issues

- Two time scales (Duration for uplift, 10,000 years per step for creep).
- A range much narrower than its height steepens to the talus angle on its flanks.
- The bedrock floor stays fixed under uplift.

## Tests

```sh
tools/agent-env.sh HL4 headless -- cargo test -j 2 -p terrane-pack-erosion
```

`stream::tests::{uniform_uplift_reaches_the_steady_slope_area_relation,
painted_uplift_ridge_rises_and_threads_agree}`, `tests/nodes.rs::{uplift_off_gives_the_bits_of_the_default,
uplift_one_and_four_threads_give_the_same_bits, uplift_fixture_and_golden}`, and
`conformance_hydraulic_erosion` (rules 1 to 11 with 3b; the harness connects every optional
input, so the Uplift input too). `TERRANE_BLESS=1` on `uplift_fixture_and_golden` rewrites the
fixture and the golden.

Files touched outside `ownsFiles`: none (the fixture `tests/fixtures/m3/HL4.terrane` was
asked for by the task).
