# Handoff Q1a-light: light kernel baseline (deferred part of Q1a)

Status: done. Commit: "M1 Q1a-light: light kernel baseline".

## What was built

- `tools/bench/src/main.rs`: a `light` group of 9 kernels from `terrane-light` (L1), timed like
  every other kernel in an `EvalPool` of 1, 2 and 4 threads (same foreign-CPU retry rule).
  New items: `HORIZON_TARGET` (plan 2.6: 8K full resolution in 1-3 min on 4 cores = 3576-10729
  ns/px per thread), `LightInputs` + `light_inputs()` (built once: padded fine fields, a 4 m/px
  context field reaching 1024 px past the padded area, `CoarseHeights`, `CoarseShadow`, `Picker`),
  `light_kernels(&LightInputs)`. The old `missing()` list (the two "not yet built" rows) is gone;
  `Report.missing` is now empty, so `not_yet_built` in the JSON is `[]` and the markdown has no
  "not yet built" rows. The `Missing` type stays in `lib.rs` (with its test) for later kernels.
- Kernels (plan 2.9 class in brackets):
  `light_max_pyramid` 1024^2 (pointwise), `horizon_scan_final` / `_preview` / `_draft` 512^2 out,
  radius 1000 m, halo 256 px + coarse far field (horizon scan; Final carries the plan's ns/px
  target), `sun_sweep_direct` 1024^2 unlimited window, `sun_sweep_tile` 1024^2 with halo 256
  window + coarse seeds, `sun_sweep_coarse` (`CoarseShadow::compute` on the 4 m context field),
  `sky_table` 64 x 32, `pick_rays` 1000 rays (no plan estimate for the sweep, sky or picking).
- `tools/bench/Cargo.toml`: dependencies `terrane-light` (path) and `glam = "0.34"` (same version
  as the root); `tools/bench/Cargo.lock` updated by cargo.
- `docs/perf/m0/baseline.json` and `baseline.md`: re-recorded in full (all 29 M0 kernels and the
  9 light kernels, one run at one commit, release, `--attempts 8`; every point at or below 0.25
  foreign cores, worst 0.246).
- `docs/perf/m0/criterion-quick.txt`: the terrane-light section (was an empty stub) replaced by
  a `--quick` release run of L1's criterion bench at 1, 2 and 4 threads.

## Results (this machine, release, full mode)

| kernel | ns/px 1T | 2T | 4T | 4T vs 1T | plan estimate |
|---|---:|---:|---:|---:|---|
| horizon_scan_final (R 1000 m) | 9023 | 4585 | 2313 | 3.90x | 3.5-3.8x; 3576-10729 ns/px/thread |
| horizon_scan_preview | 2371 | 1210 | 634 | 3.74x | 3.5-3.8x |
| horizon_scan_draft | 1581 | 830 | 434 | 3.65x | 3.5-3.8x |
| sun_sweep_direct | 77.4 | 39.9 | 20.9 | 3.71x | none |
| sun_sweep_tile | 233 | 114 | 60.6 | 3.84x | none |
| sun_sweep_coarse | 89.1 | 45.1 | 24.9 | 3.57x | none |
| light_max_pyramid | 3.92 | 2.38 | 1.83 | 2.14x | 3.4-3.8x (pointwise row; below: memory bound) |
| sky_table (per entry) | 9075 | 4599 | 2352 | 3.86x | none |
| pick_rays (per ray) | 834 | 836 | 841 | 0.99x | none (single-threaded by design) |

The Final horizon scan at 1000 m radius is inside the plan's per-thread target; projected to 8K
on 4 threads: 8192^2 x 2313 ns = about 155 s (plan: 60-180 s). Its 4T scaling 3.90x is slightly
above the 3.5-3.8x estimate (verdict "within" by the 5 % tolerance).

## Deviations

- The whole baseline was re-recorded (not only the light rows), so the M0 rows changed slightly
  against the 2026-12-18 recording; one consistent run at one commit seemed more honest than
  splicing. Milestone label in the files is still "M0" (the directory is `docs/perf/m0`).
- Horizon radius 1000 m (L1's own bench uses 200 px without a coarse field); the plan does not
  name the radius of its 1-3 min target.
- `sun_sweep_*`, `sky_table`, `pick_rays` have no plan 2.9 row: class "none", verdict "no
  estimate".

## Edits outside the owned files

- `crates/terrane-light/benches/kernels.rs` (owned by L1): `THREADS` from `[1, 4]` to `[1, 2, 4]`
  and the doc line, so the criterion bench covers the three thread counts. Nothing else.

## Contract change requests

None.

## Known issues

- The criterion quick run is not load-controlled; another agent was building during it, so its
  2T and 4T rows are disturbed (e.g. sun sweep 4T 55 ms vs about 22 ms in the baseline). Use
  `baseline.json` for numbers.
- Shared 4-core machine: some points were repeated because of foreign CPU (15 repeats in the
  log); the quietest attempt is kept.

## Test command

```sh
source tools/agent-env.sh Q1a-light headless
tcargo test --release -j 3 --manifest-path tools/bench/Cargo.toml
tcargo clippy --release -j 3 --manifest-path tools/bench/Cargo.toml --all-targets -- -D warnings
tcargo build --release -j 3 --manifest-path tools/bench/Cargo.toml
target/release/terrane-bench --quick --only light --out /tmp/x      # smoke test (about 3 min)
target/release/terrane-bench --out docs/perf/m0 --attempts 8        # record (about 12 min)
tcargo bench -j 3 -p terrane-light --bench kernels -- --quick
```
