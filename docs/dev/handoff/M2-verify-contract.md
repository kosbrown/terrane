# M2 verify: contract and determinism across all packs

Adversarial check of the M2 node packs N01-N19 against the node contract (plan 2.3, rules
1-11), thread rules (plan 2.9) and the approved names (docs/names.md).

## What was run

- Every pack's lib tests (with its `check_pack` conformance test) in release with
  `TERRANE_TIER=full TERRANE_RULE6_FILES=require`: thread counts 1 and 4 for every parameter
  set and 2, 3, 7 for set 0; 3 x 3 tiles at odd offsets with the seam metrics; rule 3b coarse
  path; cancel latency; rule 6 sandbox; rule 8 volume; rule 11 speed.
- A new probe, `crates/terrane-nodes/tests/contract_probe.rs` (ignored by default, about an
  hour in release): every node in another world (5,120 m at negative coordinates, other seed,
  sea level and height range) and at another request size (other tile cuts and offsets),
  rules 2 and 3a.
- A new test, `crates/terrane-nodes/tests/names.rs`: registry labels and type ids against
  docs/names.md (both directions for every registered pack), the approved option names, and
  help text on every node, parameter and action.
- Greps: no rayon, thread spawns or thread scopes in pack code; no file writes outside
  actions with an output folder; packs depend on other packs only as dev-dependencies (test
  fixtures); HashMap use in water/meander.rs is lookup-only (deterministic).

## Defects found and fixed

1. **Process abort on huge input regions** (terrane-core, E1's `eval/engine.rs`, smallest
   edit): a Pull node that reads a fixed distance in metres at a very fine pixel size planned
   input regions of several GB (the only guard was 4M px a side); the allocation aborted the
   whole process (`memory allocation of 4309659904 bytes failed`). The planner now fails the
   step with `NodeError::OutOfBudget` when a planned input region's one-channel field alone is
   larger than the budget limit. Test `an_input_region_beyond_the_budget_fails_the_step`.
2. **Deposit Smooth working area unbounded** (N06, `deposit_smooth.rs`): the pyramid margin is
   about seven radii in request pixels: the default radius at the far corner of a 256K grid of
   a 5 km world asked for a 32,800 px square (4.3 GB), and a radius of kilometres at a 4K build
   GBs per tile. `Levels::new` now drops levels until the margin is at most `MAX_MARGIN_PX`
   (4096); the spread is then shorter than the radius at such extreme ratios. Results below
   the bound are unchanged (surface goldens equal). `impl_version` 2 for Deposit Smooth and
   Surface Style (its stage). Test `working_area_is_bounded_at_fine_pixel_sizes`.

## Not fixed (reported)

- **Variant (form3d.variant) memory at fine pixel sizes.** Its detail shift (default 400 m,
  hard max 4000 m) is read at full resolution around the request: 2 cm pixels need a 41,000 px
  square (6.7 GB), a 64K build of the default world with shift 4000 m about 4.4 GB per tile.
  With fix 1 the step now fails with OutOfBudget when one channel exceeds the budget (half the
  RAM); between about 2 GB and the budget the copies can still exhaust memory. A real fix is
  N10's: fetch only the source patches (one request per patch) instead of one rectangle.
  The probe leaves rule 7 to `check_pack` (default world) for this reason.
- **Rule 5 cancel latency is load-sensitive**: import's check_pack failed once at 124 ms
  (bound 100 ms) while the machine had a load of 10-12 (other agents' builds and tests); it
  passed on the rerun (101 s run, all rules). Not a node defect.
- The engine guard counts one channel; colour inputs (4 channels) can still be 4x the bound.

## Results

Full tier, release, `TERRANE_RULE6_FILES=require`, wall time with other agents running:
aeolian 454 s, basic 322 s, carto 39 s, color 298 s, compose 175 s, datamaps 343 s,
erosion 1579 s, form3d 282 s, ice 1799 s, import 101 s (rerun; first run failed rule 5 at
124 ms under load), landform 26 s, life 2561 s, paint 32 s, path 224 s, rock 75 s,
route 554 s, surface 693 s (with fix 2), water 683 s, weather 64 s: all pass. The probe passes
for every pack (surface and form3d rerun after the fixes). names.rs passes.

## Test commands

```
source tools/agent-env.sh <you> headless
TERRANE_TIER=full TERRANE_RULE6_FILES=require cargo test --release -p terrane-pack-<pack> --lib
cargo test -p terrane-nodes --test names
cargo test --release -p terrane-nodes --test contract_probe -- --ignored   # ~1 h
cargo test -p terrane-core --lib eval::engine
```
