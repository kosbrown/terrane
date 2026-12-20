# Handoff M2.5 verify terrain (adversarial verifier, lens "terrain")

The release CLI (`terrane eval`, headless) evaluated realistic chains of the new M2.5 nodes at
1024 and at 4608 (tiled), with hillshades. Fixtures are in `tests/fixtures/m25/verify-terrain-*.terrane`:

- `alpine`: ridged Noise > Landform cirque + badlands > Hydraulic Erosion (creep, bedrock auto)
  > Water Bodies (flood point) > Coastal Fetch, Landform Classes, Feature Select (Valley, Blob,
  Facing slope, Soil and rock, Seam) > Mask Morphology > Mask Regions (regions, skeleton),
  Palette Map, Frequency Bands.
- `coast`: damped ridged islands > Frequency Bands > Coastal Fetch, Landform Classes, Feature
  Select, Band Select > Mask Regions (largest, centre distance), Mask Morphology tophat.
- `landforms`: the five new Landform kinds on a plane.
- `noise-fine` / `noise-coarse`: 7 Noise kinds x 3 bases on 4 km and 262 km worlds.
- `paths`: Path Roughen meander > River Channel; Path Roughen fractal > Route Grade.

Checked: no NaN, no tile seams (second-difference ratios at the 2048/4096 tile borders 0.2-2,
no single-line spikes), tiled coast results agree with 1024 (Fetch rms 0.035, Classes 0.019),
landform shapes and class shares plausible, fetch shadows downwind, no panic or error in a
64-case edge sweep (warnings where expected).

## Fixes (edits outside owned files)

- `crates/packs/terrane-pack-path/src/roughen.rs` (HR11), f0a94e4: meander checked cancel every
  256 bends; with amplitude far above wavelength one bend can take tens of ms (cancel latency
  1.5 s; evals 11-70 s). Now it checks after every bend. Test
  `meander_with_tiny_bends_cancels_quickly`.
- `crates/packs/terrane-pack-datamaps/src/curvature.rs` + `feature_select.rs` (N16/HR13),
  b65b2c0: at fine pixels (3.5 m) and wide smoothing (150 m) the f32 rounding of the blur
  dominated 1-px second differences, so the Valley / Soil and rock / Curvature masks were
  salt-and-pepper. The stencil is now sigma/8 above 16 px of sigma (`stencil_px`,
  `curvature_with_step`). It is bit-identical below that, so the goldens are unchanged.
  `impl_version` 2, and the halo grows by the stencil. Test
  `wide_smoothing_at_fine_pixels_is_not_noise`. Docs: docs/nodes/datamaps.md.

## Not fixed (for the owners)

- Engine coarse path (halo > 512 px) upsamples with unclamped Catmull-Rom: masks overshoot 0..1
  (Feature Select Blob r 1500 m at 1024 on a 5 km world: -0.07..0.87, 13.6 % of pixels < 0).
- Memory: tiled 4608 evals of the alpine chain peak at 6-12 GB (Water Bodies 6.5 GB; Fetch,
  Mask Regions, Skeleton, Palette 11-12 GB) and were OOM-killed in a 14 GB cgroup. Water Bodies
  at S 4096 uses about 5 GB for a 1024 request.
- Hydraulic Erosion with sim_res 0 solves at S 4096 even for a 1024 request (3.1 GB, 50 s per
  iteration). Creep roughly triples that, and `creep::step` allocates 5 full-size Vecs per step.
- Pre-existing: straight 45 deg/axis lines on filled flats (N11/E4); River Channel creases on
  the inside of bends tighter than the valley width (N12; easy to reach with Path Roughen
  meander).
- UX: Water Bodies flood point is in world metres, Feature Select point is a 0..1 fraction.

Test commands: `cargo test -j 3 -p terrane-pack-datamaps`, `cargo test -j 3 -p
terrane-pack-path`, clippy `--all-targets --no-deps -D warnings` on both.
