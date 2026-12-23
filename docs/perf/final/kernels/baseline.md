# Kernel baseline M4 (Q1a)

Measured on 2026-12-23T10:38:58Z: Intel(R) Xeon(R) Processor @ 2.10GHz (4 cores, 16.9 GB RAM), Linux 6.18.44-fc-v5705, rustc 1.97.0 (2d8144b78 2026-07-07), profile release (lto thin, codegen-units 4), commit 794572b. Mode: full (median of 7-40 runs per point, at least 1.5 s per point; a point during which other processes used more than 0.5 cores was timed again, up to 2 attempts).

Times are the median wall time of several runs inside an evaluation pool of 1, 2 and 4 threads. "ns/px" is wall time divided by pixels at that thread count. The scaling estimate is the 4-against-1 row of plan section 2.9; it is an **estimate**, the other columns are measurements on this machine only. "Other CPU" is the most CPU other processes used while a kernel was timed (other agents build on this machine); a point above the limit named under Mode was timed again and the quietest attempt was kept. Raw data: `baseline.json`.

| Group | Kernel | Plan 2.9 row | ns/px 1T | ns/px 2T | ns/px 4T | 2T vs 1T | 4T vs 1T | Estimate 4T vs 1T | Verdict | Other CPU (cores) | Note |
|---|---|---|---:|---:|---:|---:|---:|---|---|---:|---|
| blur | blur_gaussian_sigma4 | halo filter | 8.03 | 11.1 | 8.28 | 0.72x | 0.97x | 2.5-3.5x (estimate) | below estimate | 2.91 | separable, row bands through ops::par |
| blur | blur_gaussian_sigma16 | halo filter | 20.7 | 20.8 | 22.3 | 0.99x | 0.93x | 2.5-3.5x (estimate) | below estimate | 2.91 | separable, row bands through ops::par |
| blur | low_pass_sigma64 | halo filter | 32.1 | 28.7 | 28.6 | 1.12x | 1.12x | 2.5-3.5x (estimate) | below estimate | 2.96 | pyramid + coarse blur + upsample |
| blur | gradient_horn | halo filter | 7.16 | 4.74 | 3.55 | 1.51x | 2.02x | 2.5-3.5x (estimate) | below estimate | 3.00 | 3x3 window per pixel |
| noise | fbm8_value | pointwise and noise | 233 | 162 | 140 | 1.44x | 1.66x | 3.4-3.8x (estimate) | below estimate | 2.09 |  |
| noise | fbm8_gradient | pointwise and noise | 254 | 218 | 180 | 1.17x | 1.42x | 3.4-3.8x (estimate) | below estimate | 2.93 |  |
| noise | fbm8_simplex | pointwise and noise | 354 | 211 | 246 | 1.68x | 1.44x | 3.4-3.8x (estimate) | below estimate | 3.03 |  |
| noise | cellular_f1 | pointwise and noise | 264 | 211 | 167 | 1.25x | 1.57x | 3.4-3.8x (estimate) | below estimate | 2.96 |  |
| noise | warp1_fbm4_gradient | pointwise and noise | 416 | 245 | 350 | 1.70x | 1.19x | 3.4-3.8x (estimate) | below estimate | 2.82 |  |
| flow | priority_flood | sequential (priority-flood) | 178 | 154 | 176 | 1.16x | 1.01x | 1.0x (estimate) | within estimate | 3.05 | sequential by nature; runs on one pool thread |
| flow | route_rho8 | flow accumulation | 108 | 115 | 113 | 0.94x | 0.96x | 1.0-1.5x (estimate) | within estimate | 3.02 | per-cell steepest neighbour is parallel; the flat pass is sequential |
| flow | stack_accumulate_d | flow accumulation | 28.5 | 30.8 | 29.9 | 0.93x | 0.95x | 1.0-1.5x (estimate) | within estimate | 3.05 | sequential (order-dependent) |
| flow | mfd_accumulate | flow accumulation | 548 | 470 | 434 | 1.17x | 1.26x | 1.0-1.5x (estimate) | within estimate | 3.11 | weights in parallel, order and accumulation sequential |
| tile_codec | codec_f32lz4_encode | tiled build (one tile per job) | 6.99 | 5.98 | 5.30 | 1.17x | 1.32x | 3.3-3.8x (estimate) | below estimate | 3.08 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_f32lz4_decode | tiled build (one tile per job) | 2.64 | 1.84 | 1.61 | 1.43x | 1.63x | 3.3-3.8x (estimate) | below estimate | 3.00 | includes a 4 MB output buffer per tile |
| tile_codec | codec_f32zstd_encode | tiled build (one tile per job) | 7.57 | 4.08 | 4.33 | 1.85x | 1.75x | 3.3-3.8x (estimate) | below estimate | 2.01 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_f32zstd_decode | tiled build (one tile per job) | 2.38 | 1.24 | 1.55 | 1.92x | 1.54x | 3.3-3.8x (estimate) | below estimate | 1.86 | includes a 4 MB output buffer per tile |
| tile_codec | codec_u16zstd_encode | tiled build (one tile per job) | 10.4 | 6.39 | 5.66 | 1.63x | 1.84x | 3.3-3.8x (estimate) | below estimate | 2.04 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_u16zstd_decode | tiled build (one tile per job) | 4.58 | 1.75 | 1.70 | 2.61x | 2.69x | 3.3-3.8x (estimate) | below estimate | 2.01 | includes a 4 MB output buffer per tile |
| tile_store | store_write_f32lz4 | tiled build (one tile per job) | 9.60 | 5.51 | 5.70 | 1.74x | 1.68x | 3.3-3.8x (estimate) | below estimate | 2.09 | sync writes from pool jobs to measure the rate; the engine uses the IO threads |
| tile_store | store_read_f32lz4 | tiled build (one tile per job) | 2.99 | 1.84 | 1.97 | 1.63x | 1.51x | 3.3-3.8x (estimate) | below estimate | 2.03 | page cache warm, so this is decode + copy, not the disk |
| resample | resample_catmull_rom_up2 | pointwise and noise | 3.85 | 3.51 | 3.51 | 1.10x | 1.10x | 3.4-3.8x (estimate) | below estimate | 2.02 | row bands through ops::par (M0 close) |
| resample | resample_area_down2 | pointwise and noise | 15.3 | 5.75 | 6.65 | 2.66x | 2.30x | 3.4-3.8x (estimate) | below estimate | 1.64 | row bands through ops::par (M0 close) |
| resample | pyramid_build4 | pointwise and noise | 2.61 | 2.57 | 2.08 | 1.01x | 1.25x | 3.4-3.8x (estimate) | below estimate | 1.98 | row bands through ops::par (M0 close); level 0 is copied on the calling thread |
| resample | residual_transfer_4x | pointwise and noise | 5.88 | 4.77 | 3.86 | 1.23x | 1.52x | 3.4-3.8x (estimate) | below estimate | 1.96 | area down + Catmull-Rom up + two pointwise passes, row bands through ops::par (M0 close) |
| resample | pyramid_downsample2 | pointwise and noise | 1.53 | 1.07 | 0.91 | 1.43x | 1.69x | 3.4-3.8x (estimate) | below estimate | 2.19 | row bands through ops::par (M0 close) |
| par | par_map_reduce_sum | pointwise and noise | 0.79 | 0.44 | 0.38 | 1.78x | 2.11x | 3.4-3.8x (estimate) | below estimate | 1.95 | pure memory read; bandwidth-bound |
| par | par_for_rows_mut_sin_exp | pointwise and noise | 8.92 | 4.62 | 4.73 | 1.93x | 1.89x | 3.4-3.8x (estimate) | below estimate | 2.03 |  |
| par | par_sort_by_key_1m | no estimate in the plan | 74.3 | 38.1 | 19.9 | 1.95x | 3.74x | none | no estimate | 0.45 | stable parallel sort; includes the copy of the input |
| light | light_max_pyramid | pointwise and noise | 5.08 | 2.60 | 2.04 | 1.95x | 2.49x | 3.4-3.8x (estimate) | below estimate | 0.09 | L1; per-level row bands through ops::par; memory bound, no ns/px target in the plan |
| light | horizon_scan_final | horizon scan | 8955 | 4696 | 4178 | 1.91x | 2.14x | 3.5-3.8x (estimate) | below estimate | 1.75 | L1; the plan's ns/px target is for 8K full resolution (1-3 min on 4 cores) |
| light | horizon_scan_preview | horizon scan | 2353 | 1261 | 873 | 1.87x | 2.70x | 3.5-3.8x (estimate) | below estimate | 2.47 | L1; half resolution: no ns/px target in the plan (the 1-3 min target is for full resolution) |
| light | horizon_scan_draft | horizon scan | 1622 | 921 | 796 | 1.76x | 2.04x | 3.5-3.8x (estimate) | below estimate | 1.96 | L1; half resolution: no ns/px target in the plan (the 1-3 min target is for full resolution) |
| light | sun_sweep_direct | no estimate in the plan | 127 | 44.3 | 45.1 | 2.86x | 2.82x | none | no estimate | 2.00 | L1; sweep rows in chunks of 8 through ops::par; the plan gives no time or scaling estimate for the sweep |
| light | sun_sweep_tile | no estimate in the plan | 229 | 152 | 118 | 1.51x | 1.95x | none | no estimate | 2.02 | L1; the plan gives no time or scaling estimate for the sweep |
| light | sun_sweep_coarse | no estimate in the plan | 92.3 | 64.3 | 34.1 | 1.44x | 2.70x | none | no estimate | 0.88 | L1; the plan gives no time or scaling estimate for the sweep |
| light | sky_table | no estimate in the plan | 9162 | 4907 | 2822 | 1.87x | 3.25x | none | no estimate | 0.30 | L1; rows through ops::par::map_chunks; once per sun change |
| light | pick_rays | no estimate in the plan | 1202 | 1171 | 871 | 1.03x | 1.38x | none | no estimate | 0.27 | L1; one ray at a time on the calling thread (no ops::par): thread count has no effect |

## ns per pixel against the plan's targets

| Kernel | Target or estimate (ns/px) | Measured ns/px 1T | Measured ns/px per thread at 4T |
|---|---|---:|---:|
| fbm8_value | <= 100 | 233 | 560 |
| fbm8_gradient | <= 100 | 254 | 718 |
| fbm8_simplex | <= 100 | 354 | 986 |
| cellular_f1 | <= 100 | 264 | 670 |
| warp1_fbm4_gradient | <= 100 | 416 | 1399 |
| codec_f32lz4_encode | <= 10.0 | 6.99 | 21.2 |
| codec_f32lz4_decode | <= 10.0 | 2.64 | 6.46 |
| resample_catmull_rom_up2 | <= 100 | 3.85 | 14.1 |
| resample_area_down2 | <= 100 | 15.3 | 26.6 |
| pyramid_build4 | <= 100 | 2.61 | 8.34 |
| residual_transfer_4x | <= 100 | 5.88 | 15.4 |
| pyramid_downsample2 | <= 100 | 1.53 | 3.62 |
| par_for_rows_mut_sin_exp | <= 100 | 8.92 | 18.9 |
| horizon_scan_final | 3576-10729 (estimate) | 8955 | 16711 |

## Throughput (MB/s of f32 data)

| Kernel | 1T | 2T | 4T |
|---|---:|---:|---:|
| codec_f32lz4_encode | 572 | 669 | 755 |
| codec_f32lz4_decode | 1516 | 2169 | 2478 |
| codec_f32zstd_encode | 528 | 980 | 923 |
| codec_f32zstd_decode | 1680 | 3223 | 2584 |
| codec_u16zstd_encode | 384 | 626 | 706 |
| codec_u16zstd_decode | 873 | 2283 | 2348 |
| store_write_f32lz4 | 417 | 727 | 701 |
| store_read_f32lz4 | 1337 | 2179 | 2026 |
| par_map_reduce_sum | 5044 | 8993 | 10649 |

## Inputs of the build-time formula (plan 2.5), measured

| Input | Value | Unit | Note |
|---|---:|---|---|
| disk_rate (write, fsync) | 221 | MB/s | f32 lz4 tile files written with fsync, 8 tiles of 1024^2, one thread, under the working directory; bytes are file bytes |
| tile write rate, page cache (4 threads) | 701 | MB/s | MB of f32 tile data (decoded size) |
| tile read rate, page cache (4 threads) | 2026 | MB/s | MB of f32 tile data (decoded size) |
| f32 lz4 encode (4 threads) | 755 | MB/s | MB of f32 tile data (decoded size) |
| f32 zstd encode (4 threads) | 923 | MB/s | MB of f32 tile data (decoded size) |
| f32 lz4 encode, one thread (B1 target 400) | 572 | MB/s | MB of f32 input |
| parallel efficiency at 4T, pointwise and noise | 0.39 | speed-up / threads | median over 13 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, halo filters | 0.26 | speed-up / threads | median over 4 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, flow | 0.24 | speed-up / threads | median over 3 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, one tile per job | 0.41 | speed-up / threads | median over 8 kernels; the formula divides by threads, so multiply its threads by this |
| threads (C on this machine) | 4.00 | threads | available_parallelism |
