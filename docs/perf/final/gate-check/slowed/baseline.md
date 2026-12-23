# Kernel baseline M4-gate (Q1a)

Measured on 2026-12-23T10:50:09Z: Intel(R) Xeon(R) Processor @ 2.10GHz (4 cores, 16.9 GB RAM), Linux 6.18.44-fc-v5705, rustc 1.97.0 (2d8144b78 2026-07-07), profile release (lto thin, codegen-units 4), commit ca1a4ee. Mode: quick (3 runs per point; smoke test, not a baseline).

Times are the median wall time of several runs inside an evaluation pool of 1, 2 and 4 threads. "ns/px" is wall time divided by pixels at that thread count. The scaling estimate is the 4-against-1 row of plan section 2.9; it is an **estimate**, the other columns are measurements on this machine only. "Other CPU" is the most CPU other processes used while a kernel was timed (other agents build on this machine); a point above the limit named under Mode was timed again and the quietest attempt was kept. Raw data: `baseline.json`.

| Group | Kernel | Plan 2.9 row | ns/px 1T | ns/px 2T | ns/px 4T | 2T vs 1T | 4T vs 1T | Estimate 4T vs 1T | Verdict | Other CPU (cores) | Note |
|---|---|---|---:|---:|---:|---:|---:|---|---|---:|---|
| blur | blur_gaussian_sigma16 | halo filter | 70.1 | 37.3 | 19.8 | 1.88x | 3.54x | 2.5-3.5x (estimate) | within estimate | 3.13 | separable, row bands through ops::par |

## ns per pixel against the plan's targets

| Kernel | Target or estimate (ns/px) | Measured ns/px 1T | Measured ns/px per thread at 4T |
|---|---|---:|---:|

## Inputs of the build-time formula (plan 2.5), measured

| Input | Value | Unit | Note |
|---|---:|---|---|
| parallel efficiency at 4T, halo filters | 0.88 | speed-up / threads | median over 1 kernels; the formula divides by threads, so multiply its threads by this |
| threads (C on this machine) | 4.00 | threads | available_parallelism |
