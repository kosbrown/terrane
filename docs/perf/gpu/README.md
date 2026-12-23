# Measuring your GPU for Terrane

Terrane can run some of its heavy work (noise, blur, erosion, occlusion and more) on the
graphics card. Whether that is faster than the processor depends on your card and driver, so
Terrane measures it once on your machine. This page tells you what to run and which file to
send back. It takes 5 to 15 minutes; let the computer rest while it runs.

## What you need

- A Vulkan driver for your graphics card (on Linux: Mesa for AMD and Intel, the NVIDIA driver
  for NVIDIA). `vulkaninfo --summary` from the `vulkan-tools` package lists it.
- The `terrane` command-line program of the build you were given.

## 1. Check that Terrane sees the card

```sh
terrane gpu info
```

The line `chosen` names the card Terrane will use. If it says `No usable GPU`, Terrane
found no Vulkan driver for a graphics card; it still works on the processor. A line that ends in
`(software: ...)` is a software driver (such as lavapipe or llvmpipe): it is not a graphics card
and cannot be measured. With several cards, choose one with `--gpu-adapter NAME` (a part of its
name) or `--gpu-adapter 1` (its number in the list); use the same option in the next steps.

## 2. Self-test

```sh
terrane gpu selftest
```

Every GPU kernel is computed on the card and on the processor and the two are compared. A
kernel that `failed` is simply not used on this card (that part runs on the processor). The
results are kept for the app.

## 3. Benchmark

```sh
terrane gpu bench --out ~/terrane-gpu
```

This repeats the self-test, then times every kernel on the card and on the processor at 1K, 2K
and 4K pixels, measures upload and download speeds, finds the longest single piece of GPU work
(more than 100 ms is marked, because the desktop may stutter), builds a small terrain on both
and compares the files, and times three processor kernels at 1, 2, 4 and all threads.

It writes two files into the folder you gave:

- `terrane-gpu-report.json`: **send this file back.**
- `terrane-gpu-report.md`: the same numbers to read yourself.

It also stores the measurement for this card and driver, so the build profile setting
"Auto after benchmark" may use the card from now on. After a driver update, run step 3 again.

## What to send back

Send `terrane-gpu-report.json` (and, if you like, `terrane-gpu-report.md`), together with
anything odd you noticed (the desktop froze, the fan ran loud, the command stopped with an
error and its message). The report holds the card's name, driver and limits, the processor's
core count and operating system, and timings; no file names of yours and no terrain data.

## Questions

- **It says "Software adapter: these numbers are not a speed measurement".** Terrane ran on a
  software driver, not the card. Nothing was stored. Check step 1.
- **`--quick`** runs a short version (1K only). It is for testing the program, not for sending.
- **Where is the measurement stored?** In `~/.cache/terrane/gpu/` (one file per card and
  driver; `terrane gpu info` prints the path). `terrane cache clear --gpu` removes it.
- **For developers:** `tools/gpu-bench/smoke.sh` runs all three commands on lavapipe as a
  smoke test; its numbers are never speed measurements. Before you run the GPU tests on a new
  checkout, run `cargo fetch`: the placement test runs `cargo tree --offline` and fails when
  crates are not downloaded. The scripts find lavapipe under its Debian name (`lvp_icd.json`) and
  its Fedora name (`lvp_icd.<arch>.json`, for example `lvp_icd.x86_64.json`).
