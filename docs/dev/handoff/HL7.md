# HL7 handoff: Branching Gullies (`rock.branching_gullies`)

## What was built

- **Licence check first** (`docs/research/hl7-licence.md`): the Shadertoy page `MtGcWh` could not
  be opened from this machine (host blocked); second-hand sources say the central erosion
  function of that shader is CC BY-NC-SA 3.0, the rest MIT. The licence is therefore **not
  clear**, so the node is built from the paper (Tricard et al. 2019, "Procedural Phasor Noise")
  and the plan's text only. No shader code (Clay John's or the MPL-2.0 Phacelle shader) was read.
- **Node** `rock.branching_gullies` "Branching Gullies" in
  `crates/packs/terrane-pack-rock/src/branching_gullies.rs` (label and type id approved in
  docs/names.md). Pull locality: reads the height on the output region and on the flow blur's
  world-aligned LOD region (as Gully Carve), an optional mask on the output region.
  Outputs `height` and `gullies` (0..1 depth of the cut below the mean). Not volume-preserving.
- Method (module docs): per octave (spacing / 2^k, depth x roughness^k) a phasor-noise stripe
  set is oriented along the accumulated gradient (low-passed input gradient plus half the
  analytic slope of the earlier octaves, `FEEDBACK = 0.5`), with a compact anisotropic window
  `stretch` times longer down the slope; a zero-mean profile (sharpness) so faded octaves leave
  the mean; a contrast fade near phase singularities; slope gating (min slope, feather) on the
  accumulated slope; anti-aliasing fade below ~3 px spacing (reuses `gully::fade`).
- Parameters (labels reused from Gully Carve / Noise, no new names): Depth, Spacing, Octaves,
  Roughness, Stretch, Sharpness, Min slope, Slope feather, Flow scale, Seed.

## How to use

Height -> Branching Gullies -> height. For gentle hills lower Min slope (e.g. 1 deg, feather 3).
Fixture: `tests/fixtures/m3/HL7.terrane` (8 km world; "Mountains" -> "Branching Gullies",
"Hills" -> "Hill Gullies").

```
target-gpu/release/terrane eval tests/fixtures/m3/HL7.terrane --node "Hill Gullies" --res 1024 --out /tmp/x.png
```

## Images looked at (1024 px, CLI)

`/tmp/claude-0/s/877358074559/scratchpad/m3/m3-HL7-*.png` (+ `.hillshade.png`): mountains before
and after, hills before and after, and the `gullies` mask. Gullies radiate down from peaks and
branch dendritically (fine sets join the coarse gullies at acute angles); flats stay smooth; no
grid artefacts, no seams, no NaN. The first try with the full slope fed back (FEEDBACK 1) gave a
herringbone / cross-hatched look (tributaries at right angles); half the slope fixed it.

## Deviations from the plan

- Kernels use the orientation of the evaluated pixel (pointwise), not their own centre as in the
  paper. Documented in the module.
- Half of each octave's slope is fed back, not all (see above); a named constant, not a parameter
  (no new names).
- Rule 4 in the harness is exempt (`coherence_rms: None`) as for Gully Carve, because the
  `gullies` line mask is not resolved at the harness' 32/64 m pixels; `tests/nodes.rs` checks
  `height` on 16 km (rms 9.3e-4 of the range) and 4 km (3.5e-4), and `gullies` on 2 km (1.3e-2),
  bound 2e-2.

## Files touched outside ownsFiles

- `docs/research/hl7-licence.md` (new; the plan asks for the licence record in docs/research).
- `crates/packs/terrane-pack-rock/tests/golden.rs` (one golden case added) and
  `tests/fixtures/m3/HL7.terrane` (fixture the task asks for).
- `src/lib.rs`: registration line, module line, NODE_COUNT 3, the pack table and the names test.

## Speed and memory

CLI `bench` at 1024 px, CPU: 1,700-2,000 ns/px on one core; 0.54-0.63 s on 4 cores (4-5 octaves,
stretch 3). Cost about 9 x ceil(stretch) kernels per octave and pixel. Memory: the output, the
gullies mask and the blurred height grown by one pixel (about 3 layers of the region) plus the
coarse blur input; `mem_layers: 6` declared.

## Tests

- Unit tests in the module (profile mean/derivative, slope weight, smooth plan, phasor phase
  uniformity and contrast, downslope orientation and flats, feedback turns the fine octave,
  coarse fade, tiles bit-equal, mask, bad params, cancel).
- `tests/nodes.rs`: tile splits bit-exact, resolution coherence, ranges, depth 0 = bypass bits.
- `tests/golden.rs`: `branching_gullies.tgf` and `.hillshade.png` (new, looked at).
- check_pack quick and full tier (TERRANE_TIER=full) pass.

Test command:

```
tools/agent-env.sh HL7 headless -- cargo test -j 2 -p terrane-pack-rock
TERRANE_TIER=full tools/agent-env.sh HL7 headless -- cargo test -j 2 -p terrane-pack-rock --lib check_pack
```

## Known issues

- The licence of the reference shader is still unconfirmed at the source (shadertoy.com is not
  reachable from this session). This does not affect the code, which uses the paper only.
- Phase singularities of phasor noise are faded, not removed: at a few points a stripe ends in
  a small smooth dimple.
- No GPU kernel (not in the scope of HL7).
