# M0 close: verification of "noise speed" (commit f91ea7c)

Adversarial check of the noise-speed work (E3's files). Verifier, 2026-12-18.

## What was checked

| Claim | Result |
|---|---|
| No output bit changed | Holds. `cargo test -p terrane-core` (dev profile, terrane-core at opt-level 3, so the vectorised loops run): 504 lib tests and all integration tests pass, including `kernel_threads.rs`, `par_determinism.rs`, the 256K far-corner and no-f64 tests. Noise lib tests (44) and `kernel_threads`/`par_determinism` also pass in `--release`. `cargo test -p terrane-pack-trial` (conformance with goldens, threads) passes. |
| No test weakened | Holds. No test function was removed from `noise/*.rs` (names compared before/after), no `#[ignore]`, no assertion or tolerance removed or loosened; golden files untouched. |
| Bit-identity tests are real | Holds. `noise::fbm::bit_identity` holds verbatim copies of the old scalar code and compares bits (`to_bits`, `bits_eq`) on random regions (widths up to 90, so more than one chunk of 64), all bases and modes, cells near the i64 ends and past the i64 skew limit 2^29; `cell_i64_form_equals_skew2` covers the limit edges. I checked the i64 skew form by hand: all intermediates stay below about 2^62. The branch-free simplex corner gives `+0.0` exactly as the early return did; `j1 = 1 - i1` is exact. |
| Thread rules | Holds. `render_many` goes through `par::for_rows_mut`; no rayon, no unsafe, no blocking in pool jobs; render_many tested at 1, 2, 3, 4, 7 threads. |
| Frozen contracts | Untouched (no change to docs/node-contract.md, docs/gpu-contract.md or WGSL). |
| clippy -D warnings, rustfmt | Clean for terrane-core (all targets). |
| Bench numbers | Speed-ups reproduce; absolute numbers about 30 % higher here on both paths (load 2.4-4.3 from the other agent). `cargo bench -p terrane-core --bench noise`, 1 thread, quieter of two runs: value 228 -> 49, simplex 298 -> 99, cellular 227 -> 76 ns/px (claimed 179 -> 38, 231 -> 75, 183 -> 58). The ratios match (0.21, 0.33, 0.33). So the simplex row path sits close to 100 ns/px when the machine is busy. |
| "The row path meets the guideline for 8 octaves of every basis" | **Overstated; fixed in the docs.** The bench uses a base period of 128 pixels. The gain comes from pixels that share a lattice cell, so it shrinks at coarser pixel sizes or shorter periods. Measured with a throw-away example (deleted, not committed), 8 octaves, 1 thread, ns/px value/gradient/simplex on the row path: base period 128 px 48/60/96, 16 px (8 m pixels, 128 m period) 93/94/142, 8 px 105/105/154, 4 px 119/116/166; one-position path 225-310 everywhere. Written into the "Speed" section of the `noise::fbm` module docs (rule 11). |

## Edits

- `crates/terrane-core/src/noise/fbm.rs` (E3): module docs only, "Speed" section: the guideline claim is
  limited to the measured setting, and the pixel-size dependence with numbers is added. No code change.

## Remaining

- Absolute bench numbers on this shared VM vary by about 30 % with load; a quiet re-run is needed before
  the `after_m0_close_noise` numbers in docs/perf/m0 are taken as the baseline.
- At coarse pixel sizes the row path is still 1.2-1.7x above the 100 ns/px/core guideline (simplex most);
  a further speed-up there (e.g. skipping cells per octave) is not done.
