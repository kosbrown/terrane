# M2.5 gaps, round 2, batch 2

Gap fixer for HG2, HR3, HR4, HR5, HR7, HR8, HR10, HR11, HR12, HR13, HA2. What was fixed in code,
and what only the user or the lead can close.

## Fixed

1. **HR3: rule 4 of Mask Morphology now runs through `check_pack`.**
   `crates/packs/terrane-pack-basic/src/mask_morphology.rs`: `conformance()` sets
   `coherence_rms: Some(MORPHOLOGY_COHERENCE_RMS)` (5 %) instead of `None`. Measured on the
   harness pattern with the defaults: 3.7 % RMS of the range, the same in the quick and the full
   tier (a thresholded edge moves by up to half a pixel when the resolution halves; the plan's
   2 % is for smooth nodes). 5 % is the bound Occlusion uses for the same kind of reason. The
   structural test `every_operation_is_coherent_across_resolutions` stays (it covers all six
   operations). New test `rule_4_runs_through_check_pack`: `check_pack` on Mask Morphology
   reports rule 4 as passed (not skipped), quick and full tier. docs/nodes/basic.md and
   docs/dev/handoff/HR3.md updated.
2. **HR12 and HR7: goldens of the new Noise options.** New test file
   `crates/packs/terrane-pack-basic/tests/noise_goldens.rs` (one Noise node at 256 px on the
   default world, 64 m pixels, tolerance 2/65535, `.tgf` plus hillshade `.png`):
   `tests/golden/noise_damped_ridged`, `noise_damped_turbulence`, `noise_exponential`,
   `noise_exact_edge` (HR12) and `noise_octave_fade_fbm`, `noise_octave_fade_ridged` (256 px),
   `noise_octave_fade_fbm_64px` (256 m pixels, more octaves faded) (HR7). The tests also assert
   that Exact edge differs from Edge and that each fade golden differs from the result with the
   fade off. I looked at all seven hillshades: no seams, stripes or NaN holes; damped ridged
   shows sharp crests with smooth flanks, damped turbulence round hills with fading detail,
   exponential rough ground with few steep parts, exact edge faceted pyramids with straight
   valleys along the cell borders, the fade goldens are smoother than their unfaded noise.
   Handoffs HR12.md and HR7.md updated (their "no golden" lines).
3. **HR10: hillshades and goldens of the flood options.**
   `crates/packs/terrane-pack-water/tests/nodes.rs`: `hillshade_of_the_default_golden` writes
   `bodies_default_water_surface.hillshade.png` (the six old `.tgf` goldens are unchanged);
   `golden_of_flood_from_point`, `golden_of_flood_below_level`,
   `golden_of_flood_smooth_over_mask` write `bodies_{point,level,mask}_{water_surface,water_depth}.tgf`
   and `bodies_{point,level,mask}_water_surface.hillshade.png` (vertical exaggeration 10; the
   synthetic terrains are low). Each also asserts its option's effect (From point: the chosen
   basin wet, the other dry; Below level: more than 1000 wet pixels; Smooth over mask: water in
   the mask). I looked at the four images: default fills both basins and the lake shape; From
   point fills only the east basin; Below level floods the low west strip and the bottom of the
   pit; Smooth over mask gives a flat disc. HR10.md updated.

## Already closed by someone else

- **HA2: the M2.5 report.** `docs/dev/m25-report.md` (draft) was committed by the batch 1 gap
  fixer while I worked (commit 1cf0fe5); it closes the M2 known issues of HA1 and HA2. Note
  that plan.json names the report `docs/dev/m2.5-report.md`; the lead may want to rename it at
  the merge.

## Not fixable by a gap fixer

- **HG2 strict names check; HR5, HR8, HR11 name approval.** Fails by design until the user
  approves the rows of docs/names.md ("proposed 2026-12-20"). Still 64 names only proposed.
  `cargo xtask names` passes.
- **HR13: impl_version of Curvature.** The plan's scope says Curvature keeps its impl_version.
  Commit b65b2c0 (M2.5 terrain verifier) changed results with a sigma above 16 px (stencil
  `sigma / 8`) to remove salt-and-pepper noise at fine pixels, so `impl_version: 2` is what the
  node contract demands (results changed). Going back to version 1 would mean bringing back the
  noise bug. The deviation is documented (docs/nodes/datamaps.md "Stencil", HR13.md) and tested
  (`impl_version_2_because_wide_scales_changed`, `curvature_with_one_scale_equals_the_old_golden`).
  The lead has to accept it; no code change.
- **HR4, HR8, HR10, HR11 (and HR3, HR7, HR12 above): "the lead has looked at the hillshades".**
  A lead's review step. My own look is recorded above; it is not a substitute.

## Test commands

    tools/agent-env.sh <you> headless -- cargo test -p terrane-pack-basic --lib mask_morphology
    TERRANE_TIER=full tools/agent-env.sh <you> headless -- cargo test -p terrane-pack-basic --lib rule_4
    tools/agent-env.sh <you> headless -- cargo test -p terrane-pack-basic --test noise_goldens
    tools/agent-env.sh <you> headless -- cargo test -p terrane-pack-water --test nodes   # about 5 min
    TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names
