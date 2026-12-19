# Kernel baseline M0 (Q1a)

Measured on 2026-12-19T01:49:09Z: Intel(R) Xeon(R) Processor @ 2.10GHz (4 cores, 16.9 GB RAM), Linux 6.18.44-fc-v3140, rustc 1.97.0 (2d8144b78 2026-07-07), profile release (lto thin, codegen-units 4), commit 8c99093. Mode: full (median of 7-40 runs per point, at least 1.5 s per point; a point during which other processes used more than 0.25 cores was timed again, up to 8 attempts).

Times are the median wall time of several runs inside an evaluation pool of 1, 2 and 4 threads. "ns/px" is wall time divided by pixels at that thread count. The scaling estimate is the 4-against-1 row of plan section 2.9; it is an **estimate**, the other columns are measurements on this machine only. "Other CPU" is the most CPU other processes used while a kernel was timed (other agents build on this machine); a point above the limit named under Mode was timed again and the quietest attempt was kept. Raw data: `baseline.json`.

| Group | Kernel | Plan 2.9 row | ns/px 1T | ns/px 2T | ns/px 4T | 2T vs 1T | 4T vs 1T | Estimate 4T vs 1T | Verdict | Other CPU (cores) | Note |
|---|---|---|---:|---:|---:|---:|---:|---|---|---:|---|
| blur | blur_gaussian_sigma4 | halo filter | 7.04 | 4.06 | 2.74 | 1.73x | 2.57x | 2.5-3.5x (estimate) | within estimate | 0.13 | separable, row bands through ops::par |
| blur | blur_gaussian_sigma16 | halo filter | 18.4 | 9.91 | 5.61 | 1.86x | 3.28x | 2.5-3.5x (estimate) | within estimate | 0.12 | separable, row bands through ops::par |
| blur | low_pass_sigma64 | halo filter | 25.6 | 14.9 | 9.21 | 1.72x | 2.78x | 2.5-3.5x (estimate) | within estimate | 0.06 | pyramid + coarse blur + upsample |
| blur | gradient_horn | halo filter | 4.27 | 2.55 | 1.77 | 1.68x | 2.41x | 2.5-3.5x (estimate) | within estimate | 0.00 | 3x3 window per pixel |
| noise | fbm8_value | pointwise and noise | 229 | 113 | 58.1 | 2.02x | 3.94x | 3.4-3.8x (estimate) | within estimate | 0.10 |  |
| noise | fbm8_gradient | pointwise and noise | 237 | 120 | 61.2 | 1.98x | 3.88x | 3.4-3.8x (estimate) | within estimate | 0.05 |  |
| noise | fbm8_simplex | pointwise and noise | 299 | 148 | 74.3 | 2.02x | 4.03x | 3.4-3.8x (estimate) | above estimate | 0.08 |  |
| noise | cellular_f1 | pointwise and noise | 228 | 114 | 57.9 | 1.99x | 3.93x | 3.4-3.8x (estimate) | within estimate | 0.05 |  |
| noise | warp1_fbm4_gradient | pointwise and noise | 394 | 199 | 99.9 | 1.98x | 3.95x | 3.4-3.8x (estimate) | within estimate | 0.06 |  |
| flow | priority_flood | sequential (priority-flood) | 112 | 113 | 115 | 0.98x | 0.97x | 1.0x (estimate) | within estimate | 0.02 | sequential by nature; runs on one pool thread |
| flow | route_rho8 | flow accumulation | 99.5 | 78.5 | 66.3 | 1.27x | 1.50x | 1.0-1.5x (estimate) | within estimate | 0.03 | per-cell steepest neighbour is parallel; the flat pass is sequential |
| flow | stack_accumulate_d | flow accumulation | 20.7 | 20.9 | 20.8 | 0.99x | 0.99x | 1.0-1.5x (estimate) | within estimate | 0.02 | sequential (order-dependent) |
| flow | mfd_accumulate | flow accumulation | 342 | 238 | 180 | 1.44x | 1.90x | 1.0-1.5x (estimate) | above estimate | 0.10 | weights in parallel, order and accumulation sequential |
| tile_codec | codec_f32lz4_encode | tiled build (one tile per job) | 5.29 | 2.70 | 1.31 | 1.96x | 4.03x | 3.3-3.8x (estimate) | above estimate | 0.08 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_f32lz4_decode | tiled build (one tile per job) | 2.62 | 1.30 | 0.68 | 2.01x | 3.86x | 3.3-3.8x (estimate) | within estimate | 0.17 | includes a 4 MB output buffer per tile |
| tile_codec | codec_f32zstd_encode | tiled build (one tile per job) | 7.25 | 3.73 | 1.87 | 1.94x | 3.89x | 3.3-3.8x (estimate) | within estimate | 0.07 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_f32zstd_decode | tiled build (one tile per job) | 2.29 | 1.14 | 0.61 | 2.01x | 3.75x | 3.3-3.8x (estimate) | within estimate | 0.16 | includes a 4 MB output buffer per tile |
| tile_codec | codec_u16zstd_encode | tiled build (one tile per job) | 9.31 | 4.75 | 2.27 | 1.96x | 4.10x | 3.3-3.8x (estimate) | above estimate | 0.10 | one tile is single-threaded; scaling comes from tiles in parallel |
| tile_codec | codec_u16zstd_decode | tiled build (one tile per job) | 2.86 | 1.51 | 0.78 | 1.89x | 3.67x | 3.3-3.8x (estimate) | within estimate | 0.04 | includes a 4 MB output buffer per tile |
| tile_store | store_write_f32lz4 | tiled build (one tile per job) | 8.33 | 4.52 | 3.54 | 1.84x | 2.35x | 3.3-3.8x (estimate) | below estimate | 0.24 | sync writes from pool jobs to measure the rate; the engine uses the IO threads |
| tile_store | store_read_f32lz4 | tiled build (one tile per job) | 2.87 | 1.49 | 0.77 | 1.92x | 3.73x | 3.3-3.8x (estimate) | within estimate | 0.07 | page cache warm, so this is decode + copy, not the disk |
| resample | resample_catmull_rom_up2 | pointwise and noise | 3.76 | 2.31 | 1.68 | 1.63x | 2.24x | 3.4-3.8x (estimate) | below estimate | 0.09 | row bands through ops::par (M0 close) |
| resample | resample_area_down2 | pointwise and noise | 8.63 | 4.91 | 3.82 | 1.76x | 2.26x | 3.4-3.8x (estimate) | below estimate | 0.17 | row bands through ops::par (M0 close) |
| resample | pyramid_build4 | pointwise and noise | 2.60 | 1.91 | 1.73 | 1.36x | 1.50x | 3.4-3.8x (estimate) | below estimate | 0.17 | row bands through ops::par (M0 close); level 0 is copied on the calling thread |
| resample | residual_transfer_4x | pointwise and noise | 5.13 | 3.40 | 2.80 | 1.51x | 1.83x | 3.4-3.8x (estimate) | below estimate | 0.25 | area down + Catmull-Rom up + two pointwise passes, row bands through ops::par (M0 close) |
| resample | pyramid_downsample2 | pointwise and noise | 1.63 | 0.92 | 0.66 | 1.78x | 2.49x | 3.4-3.8x (estimate) | below estimate | 0.00 | row bands through ops::par (M0 close) |
| par | par_map_reduce_sum | pointwise and noise | 0.72 | 0.37 | 0.24 | 1.92x | 3.03x | 3.4-3.8x (estimate) | below estimate | 0.00 | pure memory read; bandwidth-bound |
| par | par_for_rows_mut_sin_exp | pointwise and noise | 9.13 | 4.64 | 2.48 | 1.97x | 3.68x | 3.4-3.8x (estimate) | within estimate | 0.15 |  |
| par | par_sort_by_key_1m | no estimate in the plan | 71.8 | 36.0 | 19.1 | 1.99x | 3.75x | none | no estimate | 0.06 | stable parallel sort; includes the copy of the input |
| light | light_max_pyramid | pointwise and noise | 3.92 | 2.38 | 1.83 | 1.65x | 2.14x | 3.4-3.8x (estimate) | below estimate | 0.00 | L1; per-level row bands through ops::par; memory bound, no ns/px target in the plan |
| light | horizon_scan_final | horizon scan | 9023 | 4585 | 2313 | 1.97x | 3.90x | 3.5-3.8x (estimate) | within estimate | 0.06 | L1; the plan's ns/px target is for 8K full resolution (1-3 min on 4 cores) |
| light | horizon_scan_preview | horizon scan | 2371 | 1210 | 634 | 1.96x | 3.74x | 3.5-3.8x (estimate) | within estimate | 0.05 | L1; half resolution: no ns/px target in the plan (the 1-3 min target is for full resolution) |
| light | horizon_scan_draft | horizon scan | 1581 | 830 | 434 | 1.90x | 3.65x | 3.5-3.8x (estimate) | within estimate | 0.05 | L1; half resolution: no ns/px target in the plan (the 1-3 min target is for full resolution) |
| light | sun_sweep_direct | no estimate in the plan | 77.4 | 39.9 | 20.9 | 1.94x | 3.71x | none | no estimate | 0.16 | L1; sweep rows in chunks of 8 through ops::par; the plan gives no time or scaling estimate for the sweep |
| light | sun_sweep_tile | no estimate in the plan | 233 | 114 | 60.6 | 2.04x | 3.84x | none | no estimate | 0.07 | L1; the plan gives no time or scaling estimate for the sweep |
| light | sun_sweep_coarse | no estimate in the plan | 89.1 | 45.1 | 24.9 | 1.97x | 3.57x | none | no estimate | 0.09 | L1; the plan gives no time or scaling estimate for the sweep |
| light | sky_table | no estimate in the plan | 9075 | 4599 | 2352 | 1.97x | 3.86x | none | no estimate | 0.15 | L1; rows through ops::par::map_chunks; once per sun change |
| light | pick_rays | no estimate in the plan | 834 | 836 | 841 | 1.00x | 0.99x | none | no estimate | 0.00 | L1; one ray at a time on the calling thread (no ops::par): thread count has no effect |

## ns per pixel against the plan's targets

| Kernel | Target or estimate (ns/px) | Measured ns/px 1T | Measured ns/px per thread at 4T |
|---|---|---:|---:|
| fbm8_value | <= 100 | 229 | 232 |
| fbm8_gradient | <= 100 | 237 | 245 |
| fbm8_simplex | <= 100 | 299 | 297 |
| cellular_f1 | <= 100 | 228 | 232 |
| warp1_fbm4_gradient | <= 100 | 394 | 399 |
| codec_f32lz4_encode | <= 10.0 | 5.29 | 5.25 |
| codec_f32lz4_decode | <= 10.0 | 2.62 | 2.72 |
| resample_catmull_rom_up2 | <= 100 | 3.76 | 6.71 |
| resample_area_down2 | <= 100 | 8.63 | 15.3 |
| pyramid_build4 | <= 100 | 2.60 | 6.92 |
| residual_transfer_4x | <= 100 | 5.13 | 11.2 |
| pyramid_downsample2 | <= 100 | 1.63 | 2.63 |
| par_for_rows_mut_sin_exp | <= 100 | 9.13 | 9.92 |
| horizon_scan_final | 3576-10729 (estimate) | 9023 | 9253 |

## Throughput (MB/s of f32 data)

| Kernel | 1T | 2T | 4T |
|---|---:|---:|---:|
| codec_f32lz4_encode | 756 | 1480 | 3049 |
| codec_f32lz4_decode | 1526 | 3072 | 5887 |
| codec_f32zstd_encode | 551 | 1071 | 2144 |
| codec_f32zstd_decode | 1744 | 3510 | 6548 |
| codec_u16zstd_encode | 430 | 841 | 1761 |
| codec_u16zstd_decode | 1401 | 2650 | 5140 |
| store_write_f32lz4 | 480 | 885 | 1129 |
| store_read_f32lz4 | 1394 | 2680 | 5203 |
| par_map_reduce_sum | 5593 | 10711 | 16968 |

## Inputs of the build-time formula (plan 2.5), measured

| Input | Value | Unit | Note |
|---|---:|---|---|
| disk_rate (write, fsync) | 283 | MB/s | f32 lz4 tile files written with fsync, 8 tiles of 1024^2, one thread, under the working directory; bytes are file bytes |
| tile write rate, page cache (4 threads) | 1129 | MB/s | MB of f32 tile data (decoded size) |
| tile read rate, page cache (4 threads) | 5203 | MB/s | MB of f32 tile data (decoded size) |
| f32 lz4 encode (4 threads) | 3049 | MB/s | MB of f32 tile data (decoded size) |
| f32 zstd encode (4 threads) | 2144 | MB/s | MB of f32 tile data (decoded size) |
| f32 lz4 encode, one thread (B1 target 400) | 756 | MB/s | MB of f32 input |
| parallel efficiency at 4T, pointwise and noise | 0.76 | speed-up / threads | median over 13 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, halo filters | 0.67 | speed-up / threads | median over 4 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, flow | 0.38 | speed-up / threads | median over 3 kernels; the formula divides by threads, so multiply its threads by this |
| parallel efficiency at 4T, one tile per job | 0.95 | speed-up / threads | median over 8 kernels; the formula divides by threads, so multiply its threads by this |
| threads (C on this machine) | 4.00 | threads | available_parallelism |
