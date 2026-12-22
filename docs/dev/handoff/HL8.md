# HL8: Dendritic Noise kind

## 1. Status

Done (M3), one commit "M3 HL8: Dendritic Noise kind". The label Dendritic was approved by the
user on 2026-12-21 (docs/names.md, row "Noise kinds (later)"); the strict names test passes.

## 2. What was built

A new kind **Dendritic** (`dendritic`) of the Noise node (`basic.noise`): branching valleys
like a river network, or branching ridges, from local information only (no global solve).
Pointwise, CPU only, tiles equal the whole bit for bit.

- `crates/packs/terrane-pack-basic/src/dendritic.rs` (new): `DendriticPlan::new(key, period_m,
  levels, roughness, ridges)`, `eval(w) -> f32` (unit value 0..1), `eval_many(&mut
  DendriticCache, &[WPos], &mut [f32])` (same bits), `DendriticCache` (per band of rows),
  constants `MAX_LEVELS = 6`, `HALF_WIDTH = 0.5`, `LEVEL_DEPTH_EXPONENT = 1.5`, `MEANDER = 0.25`,
  `ATTACH_RADIUS = 1`, `LINK_POINTS = 4`, `JITTER = 0.9`, `CONTROL_PERIODS = 16`,
  `CONTROL_OCTAVES = 2`, `CONTROL_SHARE = 0.35`, `CACHE_LIMIT = 32768`. The module doc has the
  method, the locality proof and the cache design.
- `crates/packs/terrane-pack-basic/src/noise.rs`: option `dendritic` of Kind, new parameter
  **Ridges** (`ridges`, Bool, default off, shown for Dendritic only), `NoiseKind::Dendritic`
  (CPU only, no octave fade), `NoiseSettings::dendritic: Option<DendriticPlan>` (octaves give
  the levels, clamped to 6; roughness the level weights), `render_dendritic` (one cache per
  band through `ops::par::for_rows_mut`), `warped_positions` helper (warp shared by both render
  paths), Basis and Lacunarity hidden for Dendritic, help texts of Kind, Octaves, Roughness.
  Old kinds keep their bits: `impl_version` unchanged, goldens unchanged.
- `docs/nodes/basic.md`: kind, parameters, method, sources, cost.
- Fixture `tests/fixtures/m3/HL8.terrane`: 6 Noise nodes (Dendritic Valleys, Dendritic Ridges,
  Dendritic Fine (period 1500 m, 4 octaves), Dendritic Warped (warp 700 m), Dendritic Deep
  Branches (roughness 0.8), Dendritic One Level).

### Method (paper: Gaillard, Benes, Guerin, Galin, Rohmer and Cani 2019, "Dendry", ACM I3D)

Implemented from the published idea of the paper, own design, no code read. Levels of cells
`period / 2^k`, exactly nested (from the level-0 lattice bits). One hashed point per cell. A
point's height is the "terrain so far": control fBm (16 periods, 2 octaves) plus the valleys of
the coarser levels. A point of level >= 1 within one cell of a coarser link links straight to
its nearest point (the paper's attachment: tributaries join along the stem); other points link
to the lowest lower of their 8 neighbours. Links are cubic Hermite curves that arrive along the
outflow of their end point (bounded 0.25 cells off the chord). At a pixel: the terrain so far of
all levels (valleys) or one minus it (ridges). A link reaches at most 1.25 cells from its
start, so the links of the 5 x 5 cells around a cell are all that can come within the valley
half width (0.5 cells): the clamped distance is exact, so the field is continuous and tiled =
whole (proved in the module doc, checked by `nearby_links_hold_every_link_that_matters` against
the 9 x 9 cells and by `values_are_continuous_across_cell_borders`).

## 3. How to use it

Noise node, Kind = Dendritic. Period = spacing of the main valleys; Octaves = levels of side
valleys (at most 6); Roughness = depth of the side valleys against the main ones; Ridges =
branching crests; Warp bends the network.

```sh
tools/agent-env.sh HL8 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m3/HL8.terrane --node "Dendritic Valleys" --res 1024 --out /tmp/x.png
```

## 4. Deviations from the plan and choices

- The plan says "distance to a branching tree"; the output is the paper's form: a height made
  of the control function (35%) and the valley profiles of all levels (65%), so the rivers
  drain along the regional slope. Valleys or ridges via the new Bool parameter Ridges.
- New parameter label **Ridges** (parameter labels are not rows of docs/names.md; listed here
  for the lead). No new option label besides the approved Dendritic.
- Tuned on the 1024 px renders: valley half width 0.75 -> 0.5 cells (wide overlapping V facets),
  level weights `roughness^1.5` instead of `roughness^1` (all levels equally steep looked like
  crumpled paper), control 16 periods / 2 octaves instead of 4 / 3 (pits 1-2 cells apart drew
  stars of straight links), attachment to the coarser links added (pure steepest descent gave
  radial stars, not trees).
- Octave Fade is not offered for Dendritic (levels are not sums with a mean to fade to).

## 5. Edits outside the owned files

- `crates/packs/terrane-pack-basic/src/lib.rs`: one line `pub mod dendritic;`.
- `crates/terrane-gpu-kernels/src/noise.rs`: `"dendritic"` added to `CPU_ONLY_KINDS` (the
  kernel declines it without an error; with Auto or GPU preferred it runs on the CPU), the
  option count in `declines_the_cpu_only_kinds_and_cell_values` 7 -> 8, one doc line.

## 6. Speed and memory

- Release, one thread, 1024 x 1024 px of 16 m, defaults (6 levels, period 4000 m), measured
  while other agents built: **416 ns per pixel** (about 250 for the per-pixel distances, the
  rest for building the network near each 32-row band). 4.2x the 100 ns guideline; the
  conformance bound of the kind is 10x the guideline (1000 ns release, 2500 test build), and
  the docs page says so. `terrane eval` of the fixture at 1024 px: 0.49 s wall on 4 threads.
- Memory: the cache of one band holds at most 32768 entries per map (5 maps; a near list is
  about 5 links of 3 segments), a few MB per worker thread; nothing outlives the request.
- Possible later speed-up (not done): square blocks instead of 32-row bands (less halo
  rebuild), or a GPU port.

## 7. Known issues

- Where the control function has a pit, the level-0 links of its basin meet in a star (visible
  with period 1500 m in the fixture); a pure steepest-descent level 0 has no other outlet.
- Large turns of level-0 rivers still show a kink at the point (the curve is kept within 0.25
  cells of its chord); Warp hides it.
- Cost grows when the finest cells approach the pixel size (small Period with coarse pixels).
- `noise::tests::octave_fade_passes_conformance` (HR7, fBm, rule 11 in the test build) failed
  once when the full lib suite ran with load average 12; it passes alone. Not caused by HL8
  (the fBm path is unchanged).

## 8. Tests

```sh
tools/agent-env.sh HL8 headless -- cargo test -p terrane-pack-basic                       # all pass, goldens unchanged
TERRANE_TIER=full tools/agent-env.sh HL8 headless -- cargo test -p terrane-pack-basic --lib -- noise::tests::new_kinds_pass_conformance tests::check_pack_conformance --test-threads=1
tools/agent-env.sh HL8 headless -- cargo test --release -p terrane-pack-basic --lib noise::tests::new_kinds_speed -- --ignored --nocapture
tools/agent-env.sh HL8 gpu -- cargo test -p terrane-gpu-kernels --lib -- noise --test-threads=1
TERRANE_NAMES_STRICT=1 tools/agent-env.sh HL8 headless -- cargo test -p terrane-nodes --test names
```

Images looked at (1024 px, heights and hillshades of all six fixture nodes): branching valley
networks with tributaries joining the stems, no seams, no grid lines, no NaN holes.
