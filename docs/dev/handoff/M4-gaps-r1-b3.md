# M4 gaps, round 1, batch 3 (Q1b: real GPU numbers replace the estimates)

## Gap
Q1b scope: "if the user's `terrane gpu bench` report exists, its numbers replace the GPU
estimates". The report exists (`docs/dev/m4/gpu-real/report.md`), but plan section 2.10 still
showed only the guesses ("Speed-up (estimate, not measured)") and the README gave no numbers.

## What changed
- `docs/PLAN.md`, section 2.10 table "Which nodes get kernels": rows 1-4 (Noise, Blur, Thermal
  Erosion, Occlusion) now give the measured speed-ups at 4096 px, GTX 1060 / AMD iGPU (2.17x /
  0.80x, 0.73x / 0.33x, 1.68x / 1.56x, 5.31x / 2.32x), with the old guess kept in brackets as
  "planned estimate". Rows 5-8 (not built) are marked "estimate:". The note under the table
  says where the numbers come from (one user run, development build, 15 CPU threads on the
  other side) and that Blur and the iGPU Noise are slower than the CPU. Only this table and its
  note were touched; another agent's uncommitted edit in the same file (CDLOD line) was left
  unstaged.
- `README.md` (GPU section): a table of the four measured speed-ups; the "no GPU speed figure"
  sentence was reworded.
- `docs/perf/final/README.md`: new section "GPU speed-ups (user run, not this machine)" with the
  table and the plan estimates it replaces; the machine line no longer says the folder holds no
  GPU figure.
- `docs/perf/final/scripts/check_numbers.py`: new `check_gpu_speedups` parses the speed table of
  the user report and fails when any of the three documents lacks a kernel's speed-ups on one
  line with the kernel name.

## Test
```sh
cd docs/perf/final/scripts && python3 check_numbers.py   # "13 raw builds checked, 0 mismatches"
```
Negative check done by hand: a copy of PLAN.md with the Occlusion cell set back to "20-60x"
gives `gpu: PLAN.md lacks Occlusion 5.31x / 2.32x`.

## Known limits
- One card per vendor, a development build, CPU side is a 16-thread Ryzen (not the 4-thread
  devbox), so the numbers are not comparable with the CPU tables of `docs/perf/final`.
- The "Effect on a whole graph" paragraph of 2.10 stays an estimate (marked so); the user run
  measured only one tiled 1024 px build (1.59 s CPU / 1.43 s GPU), which is in the report.
