# Kernel baseline M0 (Q1a)

Measured on 2026-12-18T17:07:16Z: Intel(R) Xeon(R) Processor @ 2.30GHz (4 cores, 16.9 GB RAM), Linux 6.18.44-fc-v2836, rustc 1.97.0 (2d8144b78 2026-07-07), profile release (lto thin, codegen-units 4), commit 9fca84e. Mode: full (median of 7-40 runs per point, at least 1.5 s per point; a point during which other processes used more than 0.25 cores was timed again, up to 8 attempts).

Times are the median wall time of several runs inside an evaluation pool of 1, 2 and 4 threads. "ns/px" is wall time divided by pixels at that thread count. The scaling estimate is the 4-against-1 row of plan section 2.9; it is an **estimate**, the other columns are measurements on this machine only. "Other CPU" is the most CPU other processes used while a kernel was timed (other agents build on this machine); a point above the limit named under Mode was timed again and the quietest attempt was kept. Raw data: `baseline.json`.

| Group | Kernel | Plan 2.9 row | ns/px 1T | ns/px 2T | ns/px 4T | 2T vs 1T | 4T vs 1T | Estimate 4T vs 1T | Verdict | Other CPU (cores) | Note |
|---|---|---|---:|---:|---:|---:|---:|---|---|---:|---|
| blur | blur_gaussian_sigma4 | halo filter | 5.48 | 3.84 | 2.36 | 1.43x | 2.32x | 2.5-3.5x (estimate) | below estimate | 0.24 | separable, row bands through ops::par |
| blur | blur_gaussian_sigma16 | halo filter | 14.8 | 8.03 | 4.79 | 1.84x | 3.09x | 2.5-3.5x (estimate) | within estimate | 0.06 | separable, row bands through ops::par |
| blur | low_pass_sigma64 | halo filter | 28.3 | 21.2 | 18.6 | 1.34x | 1.52x | 2.5-3.5x (estimate) | below estimate | 0.10 | pyramid + coarse blur + upsample |
| blur | gradient_horn | halo filter | 3.69 | 2.16 | 1.58 | 1.70x | 2.34x | 2.5-3.5x (estimate) | below estimate | 0.15 | 3x3 window per pixel |
| noise | fbm8_value | pointwise and noise | 194 | 97.0 | 49.0 | 2.00x | 3.97x | 3.4-3.8x (estimate) | within estimate | 0.10 |  |
| noise | fbm8_gradient | pointwise and noise | 205 | 103 | 52.3 | 1.99x | 3.92x | 3.4-3.8x (estimate) | within estimate | 0.07 |  |
| noise | fbm8_simplex | pointwise and noise | 259 | 130 | 65.2 | 1.99x | 3.97x | 3.4-3.8x (estimate) | within estimate | 0.10 |  |
| noise | cellular_f1 | pointwise and noise | 259 | 130 | 65.8 | 2.00x | 3.93x | 3.4-3.8x (estimate) | within estimate | 0.05 |  |
| noise | warp1_fbm4_gradient | pointwise and noise | 327 | 166 | 84.4 | 1.96x | 3.87x | 3.4-3.8x (estimate) | within estimate | 0.11 |  |
| flow | priority_flood | sequential (priority-flood) | 94.8 | 97.1 | 111 | 0.98x | 0.86x | 1.0x (estimate) | below estimate | 0.05 | sequential by nature; runs on one pool thread |
| flow | route_rho8 | flow accumulation | 98.8 | 74.0 | 63.5 | 1.34x | 1.56x | 1.0-1.5x (estimate) | within estimate | 0.02 | per-cell steepest neighbour is parallel; the flat pass is sequential |
| flow | stack_accumulate_d | flow accumulation | 15.3 | 21.2 | 21.1 | 0.72x | 0.72x | 1.0-1.5x (estimate) | below estimate | 0.09 | sequential (order-dependent) |
| flow | mfd_accumulate | flow accumulation | 270 | 180 | 134 | 1.50x | 2.02x | 1.0-1.5x (estimate) | above estimate | 0.09 | weights in parallel, order and accumulation sequential |
| tile_codec | codec_f32lz4_encode | tiled build (one tile per job) | 4.86 | 2.57 | 1.26 | 1.89x | 3.84x | 3.3-3.8x (estimate) | within estimate | 0.08 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_f32lz4_decode | tiled build (one tile per job) | 2.42 | 1.24 | 0.69 | 1.95x | 3.50x | 3.3-3.8x (estimate) | within estimate | 0.05 | includes a 4 MB output buffer per tile |
| tile_codec | codec_f32zstd_encode | tiled build (one tile per job) | 6.47 | 3.50 | 1.74 | 1.85x | 3.72x | 3.3-3.8x (estimate) | within estimate | 0.02 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_f32zstd_decode | tiled build (one tile per job) | 2.27 | 1.12 | 0.58 | 2.03x | 3.94x | 3.3-3.8x (estimate) | within estimate | 0.05 | includes a 4 MB output buffer per tile |
| tile_codec | codec_u16zstd_encode | tiled build (one tile per job) | 7.87 | 4.06 | 1.99 | 1.94x | 3.96x | 3.3-3.8x (estimate) | within estimate | 0.03 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_u16zstd_decode | tiled build (one tile per job) | 2.60 | 1.20 | 0.68 | 2.16x | 3.81x | 3.3-3.8x (estimate) | within estimate | 0.05 | includes a 4 MB output buffer per tile |
| tile_store | store_write_f32lz4 | tiled build (one tile per job) | 6.51 | 3.56 | 2.45 | 1.83x | 2.66x | 3.3-3.8x (estimate) | below estimate | 0.16 | sync writes from pool jobs to measure the rate; the engine uses the IO threads |
| tile_store | store_read_f32lz4 | tiled build (one tile per job) | 2.89 | 1.43 | 0.72 | 2.02x | 4.03x | 3.3-3.8x (estimate) | above estimate | 0.16 | page cache warm, so this is decode + copy, not the disk |
| resample | resample_catmull_rom_up2 | pointwise and noise | 5.14 | 5.19 | 5.60 | 0.99x | 0.92x | 3.4-3.8x (estimate) | below estimate | 0.00 | the code has no ops::par loop yet, so it cannot scale |
| resample | resample_area_down2 | pointwise and noise | 9.44 | 8.61 | 9.28 | 1.10x | 1.02x | 3.4-3.8x (estimate) | below estimate | 0.19 | the code has no ops::par loop yet, so it cannot scale |
| resample | pyramid_downsample2 | pointwise and noise | 1.33 | 1.29 | 1.33 | 1.03x | 1.00x | 3.4-3.8x (estimate) | below estimate | 0.00 | the code has no ops::par loop yet, so it cannot scale |
| par | par_map_reduce_sum | pointwise and noise | 0.62 | 0.33 | 0.25 | 1.87x | 2.50x | 3.4-3.8x (estimate) | below estimate | 0.00 | pure memory read; bandwidth-bound |
| par | par_for_rows_mut_sin_exp | pointwise and noise | 7.43 | 3.90 | 2.06 | 1.91x | 3.60x | 3.4-3.8x (estimate) | within estimate | 0.22 |  |
| par | par_sort_by_key_1m | no estimate in the plan | 58.7 | 29.9 | 15.9 | 1.96x | 3.69x | none | no estimate | 0.06 | stable parallel sort; includes the copy of the input |
| light | horizon_scan | horizon scan | not yet built | not yet built | not yet built | - | - | 3.5-3.8x (estimate) | not yet built | - | L1 (milestone M1); target per thread from plan 2.6: 8K full resolution in 1-3 min on 4 cores |
| light | sun_sweep | no estimate in the plan | not yet built | not yet built | not yet built | - | - | none | not yet built | - | L1 (milestone M1); the plan gives no time or scaling estimate for the sweep |

## ns per pixel against the plan's targets

| Kernel | Target or estimate (ns/px) | Measured ns/px 1T | Measured ns/px per thread at 4T |
|---|---|---:|---:|
| fbm8_value | <= 100 | 194 | 196 |
| fbm8_gradient | <= 100 | 205 | 209 |
| fbm8_simplex | <= 100 | 259 | 261 |
| cellular_f1 | <= 100 | 259 | 263 |
| warp1_fbm4_gradient | <= 100 | 327 | 337 |
| codec_f32lz4_encode | <= 10.0 | 4.86 | 5.06 |
| codec_f32lz4_decode | <= 10.0 | 2.42 | 2.76 |
| resample_catmull_rom_up2 | <= 100 | 5.14 | 22.4 |
| resample_area_down2 | <= 100 | 9.44 | 37.1 |
| pyramid_downsample2 | <= 100 | 1.33 | 5.33 |
| par_for_rows_mut_sin_exp | <= 100 | 7.43 | 8.24 |
| horizon_scan | 3576-10729 (estimate) | not yet built | not yet built |

## Throughput (MB/s of f32 data)

| Kernel | 1T | 2T | 4T |
|---|---:|---:|---:|
| codec_f32lz4_encode | 823 | 1556 | 3163 |
| codec_f32lz4_decode | 1655 | 3225 | 5795 |
| codec_f32zstd_encode | 618 | 1144 | 2302 |
| codec_f32zstd_decode | 1761 | 3583 | 6934 |
| codec_u16zstd_encode | 508 | 986 | 2011 |
| codec_u16zstd_decode | 1540 | 3326 | 5864 |
| store_write_f32lz4 | 615 | 1124 | 1635 |
| store_read_f32lz4 | 1386 | 2803 | 5590 |
| par_map_reduce_sum | 6445 | 12051 | 16123 |

## Inputs of the build-time formula (plan 2.5), measured

| Input | Value | Unit | Note |
|---|---:|---|---|
| disk_rate (write, fsync) | 311 | MB/s | f32 lz4 tile files written with fsync, 8 tiles of 1024^2, one thread, under the working directory; bytes are file bytes |
| tile write rate, page cache (4 threads) | 1635 | MB/s | MB of f32 tile data (decoded size) |
| tile read rate, page cache (4 threads) | 5590 | MB/s | MB of f32 tile data (decoded size) |
| f32 lz4 encode (4 threads) | 3163 | MB/s | MB of f32 tile data (decoded size) |
| f32 zstd encode (4 threads) | 2302 | MB/s | MB of f32 tile data (decoded size) |
| f32 lz4 encode, one thread (B1 target 400) | 823 | MB/s | MB of f32 input |
| parallel efficiency at 4T, pointwise and noise | 0.98 | speed-up / threads | median over 7 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, halo filters | 0.58 | speed-up / threads | median over 4 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, flow | 0.39 | speed-up / threads | median over 3 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, one tile per job | 0.96 | speed-up / threads | median over 8 kernels; the formula divides by threads, so multiply its threads by this |
| threads (C on this machine) | 4.00 | threads | available_parallelism |

## After M0 close: parallel resample and pyramid

Measured 2026-12-18 on the same machine, release profile, base commit d9f0a42, `terrane-bench --only resample` and `--only low_pass` with `--attempts 8` (median of 40 runs per point; every resample and pyramid point at or below 0.24 foreign cores; the six `low_pass_sigma64` points ran while another agent's benchmark used 0.87-1.13 cores, before and after alike, so read that row as indicative). "Before" is the single-threaded code (the same bench binary built before the change, with the two new kernels `pyramid_build4` and `residual_transfer_4x` added to the bench first); "after" runs both resample passes, the box downsample and the residual-transfer passes in 32-row bands through `ops::par`. Outputs are bit-identical (test `resample_and_pyramid` in `crates/terrane-core/tests/kernel_threads.rs`). Raw data: `baseline.json`, key `after_m0_close`.

| Kernel | ns/px 1T before | ns/px 4T before | 4T vs 1T before | ns/px 1T after M0 close | ns/px 2T after M0 close | ns/px 4T after M0 close | 4T vs 1T after M0 close | 4T after vs 4T before |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| resample_catmull_rom_up2 | 5.2 | 5.37 | 0.97x | 2.92 | 1.91 | 1.74 | 1.68x | 3.09x |
| resample_area_down2 | 9.32 | 9.34 | 1.00x | 7.96 | 3.93 | 3.65 | 2.18x | 2.56x |
| pyramid_downsample2 | 1.33 | 1.34 | 0.99x | 1.42 | 0.73 | 0.542 | 2.61x | 2.47x |
| pyramid_build4 | 2.44 | 2.47 | 0.99x | 2.42 | 1.54 | 1.71 | 1.41x | 1.44x |
| residual_transfer_4x | 8.34 | 8.19 | 1.02x | 5.31 | 2.69 | 2.26 | 2.34x | 3.62x |
| low_pass_sigma64 | 29.9 | 19.2 | 1.56x | 20.6 | 11.4 | 8.51 | 2.42x | 2.26x |

Notes: the 1T gain of the Catmull-Rom and residual-transfer rows comes from the vertical pass, which now accumulates a whole row tap by tap (the same additions in the same order per value, so the same bits). `pyramid_build4` scales least: `Pyramid::build` copies level 0 (4 MB) on the calling thread before the parallel levels, and its smallest levels (64 rows) are only two bands. `low_pass_sigma64` (blur, LOD path) gains from the parallel downsample and upsample; at 2.42x it is now "within estimate" (plan 2.9 halo row 2.5-3.5x, the bench allows 5 %), before it was 1.56x. Speed-ups at 4T are probably limited by memory bandwidth on this shared 4-core VM (a guess, not measured). Verifier re-run under load (load average 4.5, 2026-12-18): `resample_area_down2` 9.10 / 5.07 / 4.43 ns/px at 1T / 2T / 4T (2.05x); `pyramid_downsample2` 1.68 / 1.00 / 0.98 and `pyramid_build4` 2.51 / 1.88 / 1.90 at load average 7-8: same direction, 4T points noisier than the table. Note: `terrane-bench` without `--out` rewrites this file and `baseline.json` from scratch, which drops this section and the `after_m0_close` key.

## After M0 close: noise speed

Measured 2026-12-18 on the same machine, release profile, base commit d9f0a42, with the criterion bench `cargo bench -p terrane-core --bench noise` (512^2 field, 10 samples per point, pools of 1 and 4 threads). Not load-controlled: another agent built and benchmarked at the same time (load average about 3 in every run), so read the numbers as about +-5 %. Each side ran twice, interleaved; the table shows the quieter run of each side (all four runs: `baseline.json`, key `after_m0_close_noise`). "Before" is the bench binary of d9f0a42 (one position per call, `render(|w| plan.eval(w))`). "After, one position" is the same call on the new code; "after, many positions" is the new row path (`render_many` with `FbmPlan::eval_many`, `cellular2_many`, `Warp::apply_many`). All paths give the same bits as before (tests in `noise::fbm::bit_identity`). The Q1a rows above are 1024^2 from `terrane-bench` (pointwise path) and stay as they were.

| Kernel | ns/px 1T before | ns/px 1T after, one position | ns/px 1T after, many positions | ns/px 4T before | ns/px 4T after, one position | ns/px 4T after, many positions | many vs before, 1T | many vs before, 4T |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| fbm8_value | 182 | 179 | 38 | 46.7 | 46 | 12.0 | 4.8x | 3.9x |
| fbm8_gradient | 195 | 190 | 48 | 53.8 | 51 | 13.1 | 4.1x | 4.1x |
| fbm8_simplex | 245 | 231 | 75 | 61.6 | 63 | 20.5 | 3.3x | 3.0x |
| cellular_f1 | 239 | 183 | 58 | 60.9 | 51 | 16.0 | 4.2x | 3.8x |
| warp1_fbm4_gradient | 306 | 316 | 66 | 78.9 | 83 | 18.2 | 4.6x | 4.3x |

Against the plan's guideline of 100 ns per pixel per core (rule 11): the many-positions path meets it for every kernel above (per core at 4T: 48, 52, 82, 64 and 73 ns). The one-position path stays at 180-320 ns per pixel; `noise::fbm` documents both costs and how the cost grows with the octave count. What changed: corner hashes of a lattice cell computed once per cell (with the key, column and row parts of the hash precomputed), the y lattice axis reused along a row, the float part of each basis as a branch-free loop over chunks of 64 positions that the compiler vectorises, the simplex skew in i64 words for cells within +-2^29, and no derivative work in `FbmPlan::eval`. The one-position warp row is within the noise of before (306 and 328 ns before, 326 and 316 ns after, in the two runs of each side). `terrane-bench` (Q1a) still times the one-position path only.
