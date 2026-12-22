# HR2: Frequency Bands node (band equalizer)

## 1. Status

Done (M2.5), except the user's approval of the label (HG2 gate, see 7). One commit
"M2.5 HR2: Frequency Bands node (band equalizer)".

## 2. What was built

New node `basic.frequency_bands`, label **Frequency Bands** (proposed in `docs/names.md`,
awaiting approval), in `crates/packs/terrane-pack-basic/src/frequency_bands.rs`, registered in
the pack's `lib.rs` (`NODE_COUNT` 12).

- Method: an undecimated Laplacian pyramid on world-anchored scales (Burt and Adelson 1983,
  "The Laplacian Pyramid as a Compact Image Code", IEEE Trans. Comm. 31(4)). `LP_k` is a
  Gaussian of `sigma_k = base_scale * 2^k` m; `band_k = LP_(k-1) - LP_k` (`LP_-1` = input);
  the rest `LP_(n-1)` is kept. `out = in + mask * sum((w_k - 1) * band_k)`, summed per pixel in
  f64. All weights 1 give the input's bits.
- Locality Pull. Low-passes up to 48 px at the request pixel size are exact (`ops::blur::gaussian`,
  halo 3 sigma); coarser ones read the world-aligned level of `ops::blur::low_pass_plan` and use
  `ops::blur::low_pass_lod` (as the volume rule, plan 3.6). Only low-passes next to a changed band
  are computed and fetched.
- Params: `base_scale` (Finest Scale, 1-5000 m, log, default 50), `bands` (1-8, default 6),
  `band_1`..`band_8` (0-3, default 1, shown when `bands` is large enough). No enum options, so no
  option names.
- Inputs `height`, `mask` (optional). Outputs `height`, `removed` (Scalar, m, input minus result).
  `primary` = height, so bypass works; not `maskable` (the own mask input keeps `removed` equal to
  input minus result).
- Public API: `Settings { base_m, weights }` with `from_params`, `sigma_m(k)`,
  `needs_low_pass(k)`, `plan(out) -> BandsPlan { fine, low_passes }`, `requests(out)`;
  `equalize(&Settings, src, mask, out) -> (height, removed)` (full-resolution source, for tests and
  tools); `combine(&Settings, h, lows, mask)`.
- Goldens: `tests/golden/frequency_bands_{big_shapes,soft_middle,sharp_detail}/` (height, removed,
  height hillshade), 256 px on the default world, Finest Scale 128 m, fBm Noise input.
- CLI fixture: `tests/fixtures/m25/HR2.terrane` (Noise "Terrain" into "Big Shapes",
  "Soft Middle", "Sharp Detail", Finest Scale 32 m).
- Docs: section "Frequency Bands" and table row in `docs/nodes/basic.md`.

## 3. How to use it

Put it after any height. Presets used in the goldens (weights of bands 1-6):
big shapes `1, 1, 1, 1.3, 1.8, 2.2`; soft middle `1, 1, 0.3, 0.2, 0.4, 1`; sharp detail
`2.6, 2.0, 1.4, 1, 1, 1`.

```sh
target-gpu/release/terrane eval tests/fixtures/m25/HR2.terrane --node "Big Shapes" --res 1024 --out /tmp/x.png
```

Renders at 1024 px (input, three presets, and `removed` of Soft Middle) were looked at:
`/tmp/claude-0/s/877358074559/scratchpad/m25-HR2-*.png` (with `.hillshade.png`). Big Shapes
shows broader, stronger relief; Soft Middle damps the mid-scale relief and keeps the fine and the
broadest shapes; Sharp Detail crisper fine relief. No seams, stripes, grid artefacts or NaN. The
golden hillshades look the same way. The lead still has to look at them (definition of done).

## 4. Deviations from the plan

- The rest (coarser than the last band) has no weight; it is always kept. The scope names weights
  per band only; a rest weight would move the mean height.
- The spectral test uses one cosine per band (wavelengths that divide the 512 px test region, a
  DFT bin per wave) instead of white noise: Gaussian DoG bands overlap, and measuring white-noise
  power with the same overlapping bank mixes measurement leakage into the result. Bound: power of
  the weighted band x2 or more (weight 2), bands two or more away within 20 %.
- The scope says "Reuses ops::pyramid": the coarse levels come from the evaluator through the
  declared LOD regions (as `form3d.variant`), and `equalize` uses `ops::blur::low_pass`, which
  box-downsamples with `ops::pyramid::downsample`. No direct `Pyramid` is built.
- Rule 4 of the harness runs at the defaults, which are the identity. An extra test
  (`presets_are_coherent_across_resolutions`) runs rule 4's check (256 vs 512 box-filtered,
  RMS < 2 %) on the three presets.

## 5. Contract change requests

None.

## 6. Edits outside the owned files

- `crates/terrane-nodes/tests/names.rs` (HG2): `approved_nodes` and `proposed_nodes` read the
  type id of the "Proposed nodes" table from column 4 (the Package column, e.g. "HR2, M2.5")
  instead of column 3 (`Type id`). So no proposed node was recognised, and the first registered
  M2.5 node failed `registered_nodes_match_the_approved_names` and
  `strict_check_fails_on_a_planted_proposed_row`. Fix: `(c[1], c[3], c[4])` -> `(c[1], c[2], c[4])`
  in both functions. Now all 7 tests pass; the strict check fails only on
  `basic.frequency_bands` being proposed, as intended until approval.
- `crates/packs/terrane-pack-basic/Cargo.toml`: the description lists Frequency Bands.

## 7. Known issues

- The label "Frequency Bands" and type id `basic.frequency_bands` are proposed, not approved.
  `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` fails until the user approves
  the row in `docs/names.md` (HG2).
- Speeds were measured in the test build (packs are opt-level 3 there too, with debug
  assertions), not in a release build, to save disk: one thread, 1024 x 1024 px of 16 m:
  11 ns/px (band 1 only), 92 ns/px (6 bands from 16 m, all exact), 100 ns/px (6 bands from 50 m,
  two from coarse levels), 112 ns/px (8 bands). `NodeCost.ns_per_px` = 110 (estimate). Through the
  CLI release build, the whole 1024 px eval (Noise + node, 4 threads) took 0.13-0.18 s.
- Bands overlap with their neighbours (a property of Gaussian pyramids): a weight on one band
  changes the next finer and coarser band a little; the docs page says so.
- The Gaussian blurs do not check cancel inside one blur; the node checks between low-passes.
  Rule 5 measured 0.4-0.5 ms.
- No GPU kernel (as planned for M2.5).

## 8. Test commands

```sh
tools/agent-env.sh HR2 headless -- cargo test -p terrane-pack-basic --lib frequency_bands
#   13 passed, 1 ignored (speed): identity bits, bands+rest sum within 1e-5 of the range,
#   spectral test, mask and removed, plan/regions, goldens, coherence of the presets,
#   4096 px whole vs 2048 px tiles (measured difference 0 m; bound 1e-5 of the range),
#   conformance of this node (prints the report), CLI fixture loads
TERRANE_TIER=full tools/agent-env.sh HR2 headless -- cargo test -p terrane-pack-basic --lib frequency_bands::tests::conformance_of_this_node -- --nocapture
#   rules 1-11 pass in the full tier (19 determinism comparisons, threads 1/2/3/4/7)
tools/agent-env.sh HR2 headless -- cargo test -p terrane-pack-basic          # 57 passed (check_pack quick, about 2 min)
TERRANE_TIER=full tools/agent-env.sh HR2 headless -- cargo test -p terrane-pack-basic --lib tests::check_pack_conformance   # passes, 335 s
tools/agent-env.sh HR2 headless -- cargo test -p terrane-nodes --test names  # 7 passed
tools/agent-env.sh HR2 headless -- cargo test -p terrane-pack-basic --lib frequency_bands_speed -- --ignored --nocapture
```
