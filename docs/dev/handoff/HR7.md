# HR7: Noise octave fade by pixel size (opt-in)

## 1. Status

Done (M2.5), except one item of the definition of done that needs a person: the lead's look at
the hillshades. One commit "M2.5 HR7: Noise octave fade by pixel size (opt-in)".

## 2. What was built

Review idea R7. A new parameter of the Noise node (`basic.noise`): **Octave Fade**
(`octave_fade`, Bool, default off). With it on, an octave whose period is below 2 pixels of the
request fades out and one of 1 pixel or less is skipped. Noise keeps `impl_version` 1 (default
off keeps the old bits; every Noise golden is unchanged). The GPU kernel does the same and its
kernel version rose from 1 to 2.

**Core, `crates/terrane-core/src/noise/fbm.rs`** (additive):

```rust
pub struct FbmPlan { basis, mode, octaves, norm, pub bias: f32 }   // bias: 0 from Fbm::plan
pub const FADE_SKIP_PX: u32 = 1;   // weight 0 at or below 1 pixel
pub const FADE_FULL_PX: u32 = 2;   // weight 1 from 2 pixels (Nyquist)
pub const RIDGED_TERM_MEAN: [f32; 3] = [-0.1058, 0.1891, -0.2860];  // value, gradient, simplex
pub const BILLOW_TERM_MEAN: [f32; 3] = [-0.2422, -0.5015, -0.0677];
pub fn octave_fade_weight(freq: Freq, px_q: u64) -> f32     // smoothstep(1, 2, period in px)
pub fn octave_term_mean(Basis, FbmMode) -> f32               // 0 for Standard and Damped
FbmPlan::octave_fade_weights(px_q) -> Vec<f32>
FbmPlan::with_octave_weights(&[f32]) -> FbmPlan  // amp *= w; (1-w) amp mean -> bias; w = 0 dropped
FbmPlan::faded(px_q) -> FbmPlan
```

- The period in pixels is computed in integers (`2^80 / (freq * px_q)`, Q16.16), so the weights
  have the same bits everywhere; they depend only on the request's pixel size (all tiles agree).
- The normalisation stays that of the full sum. The faded part of each term is replaced by the
  term's mean (`bias`, added before `* norm`, only when not 0, in `eval`, `eval_many` and
  `eval_d`), as clamping prescribes. The means of the ridged and billow terms are measured over
  2^20 positions (`octave_fade::print_term_means`, checked by `term_means_match_the_constants`).
- With all weights 1 the plan is equal (`PartialEq`) and gives the same bits.

**Node, `crates/packs/terrane-pack-basic/src/noise.rs`**: parameter `octave_fade` (label "Octave
Fade", visible for fBm, Ridged, Billow, Exponential), `NoiseSettings::octave_fade`,
`NoiseKind::fades()`, `NoiseSettings::plan(px_q)` and `sum_plan(px_q)` (faded when on and the
kind fades), `value_at(s, px_q, w)` (new argument), `render_cancellable(region, s, cancel)`
(see section 6). Exponential builds on the faded plan; the damped kinds and Cellular ignore the
setting (section 4).

**GPU, `crates/terrane-gpu-kernels/src/noise.rs` and `shaders/noise/noise.wgsl`**:
`Settings::octave_fade`, `Settings::plan(px_q)` (the node's rule), `KERNEL_VERSION = 2`. The
host sends the faded plan: faded amplitudes as f32 bits in the octave records, skipped octaves
not sent, and the bias as header word 24 (header grew from 24 to 28 words, `array<vec4<u32>, 7>`).
The WGSL `fbm` adds the bias when it is not 0, before the normalisation, like the CPU.

**Docs**: `docs/nodes/basic.md` (parameter, method, papers, coherence table, cost table,
limits). Fixture `tests/fixtures/m25/HR7.terrane` (10 Noise nodes, 16 octaves, roughness 0.6:
fBm, Ridged, Billow, Exponential and Ridged simplex with warp, each off and on; labels "Fbm 16",
"Fbm 16 Fade", "Ridged 16", "Ridged 16 Fade", "Billow 16", "Billow 16 Fade", "Exponential 16",
"Exponential 16 Fade", "Ridged Simplex Warp", "Ridged Simplex Warp Fade").

## 3. How to use it

Noise node, Octave Fade on. Useful for many octaves in coarse previews and zoomed-out views.

```sh
tools/agent-env.sh HR7 gpu -- cargo build --release -p terrane-cli
target-gpu/release/terrane eval tests/fixtures/m25/HR7.terrane --node "Ridged 16 Fade" --res 256 --out /tmp/x.png
```

Renders looked at (1024 and 256 px, before and after, CPU; one also on lavapipe with
`--compute gpu --gpu-allow-software`, equal to the CPU PNG within 1 level): no seams, stripes,
NaN holes or flat areas. At 256 px the faded results are slightly smoother (less pixel speckle)
with the same shapes; at 1024 px the two are hard to tell apart. The horizontal streaks in the
ridged hillshades are there with the fade off too (gradient-noise ridges at 16 octaves).

## 4. Deviations from the plan

- **Fade edges 1 and 2 pixels, not 2 and 4.** The plan says `smoothstep(2 px, 4 px, period)`
  ("about") and also asks that the fade reduce the difference to the box-filtered fine result.
  Measured (128 px of 32 m against the 4 x 4 box-filtered 512 px of 8 m; 16 octaves, period
  2000 m; RMS in units of the amplitude):

  | Roughness, kind | off | (1, 2) | (1, 3) | (1.5, 3) | (2, 4) |
  |---|---:|---:|---:|---:|---:|
  | 0.5 fBm | 0.00110 | **0.00086** | 0.00118 | 0.00167 | 0.00214 |
  | 0.5 Ridged | 0.00339 | 0.00288 | 0.00258 | 0.00294 | 0.00343 |
  | 0.5 Billow | 0.00214 | 0.00174 | 0.00159 | 0.00192 | 0.00234 |
  | 0.7 fBm | 0.00634 | 0.00359 | 0.00445 | 0.00585 | 0.00728 |
  | 0.85 fBm | 0.01593 | 0.00659 | 0.00757 | 0.00929 | 0.01114 |
  | 0.85 Ridged | 0.02875 | 0.01356 | 0.01220 | 0.01382 | 0.01608 |

  (2, 4) made the default fBm worse than no fade (it removes visible, unaliased detail between
  2 and 4 pixels: a box filter of one pixel keeps about 64% of a 2-pixel period). (1, 2) is the
  only choice that improved every case; an 8 x 8 box reference gave the same ranking. The
  speed gain still exceeds 2x (below).
- **Mean replacement.** The faded part of a ridged or billow term is replaced by the term's mean
  (the clamping method), not by 0: their means are far from 0 (up to -0.5).
- **Not offered for the damped kinds** (Damped ridged, Damped turbulence; HR12) and Cellular.
  The damped terms are weighted by the earlier octaves, so a faded octave has no fixed mean;
  fading them toward 0 doubled the difference to the filtered result (damped ridged 0.00199 to
  0.00386, damped turbulence 0.00121 to 0.00226). The parameter is hidden for them and ignored
  (test `octave_fade_is_offered_for_the_undamped_sums_only`). Exponential is a standard sum
  (mean 0) and is offered.
- **The warp noise is not faded** (4 octaves at the base period; rarely below 2 pixels).
- Plan "16 octaves at 256 px run at least 2 times faster": measured on 64 m pixels (a 16 km
  world at 256 px), see section 7; it is a test (`octave_fade_makes_coarse_requests_at_least_twice_as_fast`).

## 5. Contract change requests

None. `docs/node-contract.md` and `docs/gpu-contract.md` unchanged.

## 6. Edits outside the owned files

None. Inside the owned node file a fix of a latent rule-5 problem: Noise checked the cancel flag
only before and after the whole render, so a slow render under load returned up to 190 ms after
the cancel (the new conformance test with the fade failed once at 133 ms). `render_cancellable`
now stops filling rows once the request's cancel flag (`ctx.cancel_handle()`) is set; the result
is dropped by `ctx.cancelled()?`. Bits are unchanged.

## 7. Measurements

Speed (release, 1 thread, 256 x 256 px, fBm gradient, period 4000 m, ns per pixel; under load
from another agent's builds, figures vary by about 1.4x): `cargo test --release -p
terrane-pack-basic --lib noise::tests::octave_fade_speed -- --ignored --nocapture`

| Setting | off | on |
|---|---:|---:|
| 8 octaves, 4 m pixels | 67 | 67 |
| 8 octaves, 16 m | 45 | 44 |
| 8 octaves, 64 m | 61 | 43 |
| 8 octaves, 256 m | 99 | 32 |
| 16 octaves, 4 m | 169 | 68 |
| 16 octaves, 16 m | 160 | 44 |
| 16 octaves, 64 m | 190 | 61 |
| 16 octaves, 256 m | 193 | 41 |

The 2x check (16 octaves, period 2000 m, 64 m pixels): release 182 against 30 ns per pixel;
test build 602-731 against 100-141.

Conformance: rules 1-11 pass through `Checker` for fBm, Ridged, Billow and Exponential with the
fade on as the default (`octave_fade_passes_conformance`), quick and full tier; the pack's
`check_pack_conformance` passes in both tiers (random parameter sets may switch the fade on).
Rule 4 with the fade on (fBm, quick): rms 2.4e-3 of the range (bound 0.02).

Rule 12 on lavapipe, strict (`noise_parity::rule_12_with_the_octave_fade_at_three_pixel_sizes`,
the node with the fade on by default): all 10 checks pass at 128, 256 and 512 px (quick) and
256, 512 and 1024 px (full) on the default 16 km world (64, 32, 16 m; full 32, 16, 8 m pixels).
Worst CPU difference 6.1e-4 m on a scale of 4096 m (1.5e-7 of the scale; tolerance 2e-5).
`every_setting_with_the_octave_fade_matches_the_cpu`: all 21 summed settings at 8, 32 and 128 m
pixels within tolerance (worst about 4.5e-8 of the span). The plain `rule_12` and every other
parity test still pass. Stale check: rule-12 `Stale` passes for kernel version 2;
`the_new_kernel_version_is_tested_again` checks that self-test and cost entries (keyed
`type_id@kernel_version`) of version 1 are not used for version 2.

## 8. Known issues

- The lead has not looked at the hillshades yet. I looked at all 20 renders (section 3).
- Goldens of the fade were added by the M2.5 gap fixer (round 2):
  `crates/packs/terrane-pack-basic/tests/noise_goldens.rs` writes
  `tests/golden/noise_octave_fade_{fbm,ridged,fbm_64px}/height{.tgf,.hillshade.png}`. The old goldens are unchanged (pack tests pass).
- Octaves between 1 and 2 pixels still alias a little (the price of keeping detail; section 4).
- `mask_regions::tests::conformance_of_this_node` (HR3) failed once on rule 5 (190 ms) while the
  whole pack ran under load from another agent's build; it passes alone. Not touched.
- The damped kinds have no fade (section 4); a fade for them would need `damped.rs` (HR12) to
  carry a per-octave mean.

## 9. Papers

- Norton, Rockwood, Skolmoski 1982, "Clamping: a method of antialiased textured surfaces by
  bandwidth limiting in object space", SIGGRAPH.
- Lagae et al. 2010, "A survey of procedural noise functions", Computer Graphics Forum
  (antialiasing section).
- Musgrave, in Ebert et al. 2003, "Texturing and Modeling: A Procedural Approach" (fractal sums
  stopped and faded at the pixel size).

## 10. Test commands

```sh
tools/agent-env.sh HR7 headless -- cargo test -p terrane-core --lib noise::
tools/agent-env.sh HR7 headless -- cargo test -p terrane-pack-basic
TERRANE_TIER=full tools/agent-env.sh HR7 headless -- cargo test -p terrane-pack-basic --lib -- noise::tests::octave_fade_passes_conformance check_pack_conformance
tools/agent-env.sh HR7 gpu -- cargo test -p terrane-gpu-kernels -- --test-threads=1
TERRANE_TIER=full tools/agent-env.sh HR7 gpu -- cargo test -p terrane-gpu-kernels --test noise_parity -- --test-threads=1 --nocapture
tools/agent-env.sh HR7 headless -- cargo test --release -p terrane-pack-basic --lib noise::tests::octave_fade_speed -- --ignored --nocapture
```
