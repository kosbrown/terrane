# Measured performance on the dev machine (Q1b, M4)

Every number on this page is a **measurement on the machine named below**, unless it is marked
**estimate** or **projection**. Raw data and the method: [`devbox.json`](devbox.json) (machine
readable), [`node-costs.json`](node-costs.json) (node costs), [`kernels/`](kernels/) (kernel
thread scaling), [`raw/`](raw/) (every run with its command, load and output),
[`scripts/`](scripts/) (how to measure again).

**Machine ("devbox").** Intel Xeon @ 2.10 GHz, 4 cores, 15 GB RAM (16.9 GB reported), Linux
6.18, rustc 1.97.0, release profile (lto thin), no GPU (lavapipe only; the only GPU speed figures
are the user run in [GPU speed-ups](#gpu-speed-ups-user-run-not-this-machine), from another machine). Measured 2026-12-23 at commits 794572b-33975ea.

**Load.** The machine was shared with up to three other agents that built and tested at the
same time. The 1-minute load average was 3-15 during the runs; the kernel bench saw 2-3 foreign
cores busy at most points. Every build row below is therefore **marked** (load above 2). Times
at 1 thread are close to a quiet machine (single-thread kernel times: median 1.10x the quiet M0
baseline, 0.94x-1.77x; memory-bound and flow kernels suffer most); times at 4 threads are 1.5-3x slower than a quiet machine would give.

## Builds of the reference graphs (`terrane build`, CPU, 4 threads unless named)

Graphs: *light* = `tests/fixtures/m2/N01.terrane` (noise, masks, blur: the light graph of plan
2.5); *dunes*, *canyon*, *alpine* = the M2 example chains with a 16-bit PNG Output; *mountain* =
D3's Mountain Range template (`assets/templates/mountain-range.terrane`). Estimate before = the
plan's time with the B2 costs; after = with the measured costs of this package.

| Graph | Size | Tile | Threads | Measured | Estimate before | Estimate after | Measured / after | Peak RSS | Load max |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| light | 4096 | 1024 | 1 | 7.1 s | 4.1 s | 7.8 s | 0.91 | 0.76 GiB | 3.4 |
| light | 4096 | 1024 | 2 | 6.1 s | 2.2 s | 4.0 s | 1.52 | 0.76 GiB | 4.6 |
| light | 4096 | 1024 | 4 | 6.3 s | 1.2 s | 2.1 s | 2.99 | 0.79 GiB | 4.8 |
| light | 8192 | 2048 | 4 | 23.8 s | 4.7 s | 8.4 s | 2.85 | 2.89 GiB | 6.4 |
| light | 16384 | 2048 | 4 | 84.1 s | 20.1 s | 36.8 s | 2.28 | 10.71 GiB | 8.6 |
| dunes | 2048 | 1024 | 4 | 10.2 s | 1.6 s | 17.9 s | 0.57 | 0.41 GiB | 6.2 |
| dunes | 4096 | 2048 | 4 | 18.9 s | 4.6 s | 55.8 s | 0.34 | 1.40 GiB | 6.0 |
| canyon | 2048 | 1024 | 4 | 21.2 s | 5.7 s | 37.0 s | 0.57 | 0.82 GiB | 6.5 |
| canyon | 4096 | 2048 | 4 | 54.7 s | 9.7 s | 41.7 s | 1.31 | 3.40 GiB | 7.8 |
| alpine | 1024 | 512 | 4 | 30.2 s | 40.1 s | 76.9 s | 0.39 | 1.56 GiB | 7.7 |
| alpine | 2048 | 1024 | 4 | 163.9 s | 110.9 s | 216.2 s | 0.76 | 8.72 GiB | 10.6 |
| mountain | 4096 (context 2048, budget 7152 MiB) | 2048 | 4 | 356.5 s | - | 583.0 s | 0.61 | 8.82 GiB | 11.0 |
| mountain | 8192 (context 4096, budget 7152 MiB) | 2048 | 4 | killed by the OOM killer after 308 s | 4021 s | 8381 s | - | 11.66 GiB at the kill | 15.2 |

Outputs are a 16-bit PNG height per graph; disk use was at most 0.64 GiB (light 16K) and the
scratch was removed by the build. The mountain 4K row ran after the cost update (no "before").

**Error of the estimate.** Before Q1b the estimate was 1.7x-6.4x too low on the light, dunes and
canyon graphs and 0.75x-1.48x off on the alpine chain (M3 found 2x-25x). After the cost update,
measured / estimate is 0.34-3.0 (median 0.83); 7 of 12 finished builds are within a factor of 2 either way (the bound Q1b sets; the plan
names none). Outside it: the three light builds at 4 threads (2.3x-3.0x too low: at load 4.8-8.6
the 4 threads got 1-2 free cores; at 1 thread the light estimate is 0.91), alpine at 1024 and
dunes at 4096 (2.6x and 2.9x too high). The last two are a limit of the formula: a Global node
has one `ns_per_px` for both its `prepare` at S and its tile phase, so a cost fitted at 1024
(where `prepare` is half the charge) over-charges the tile phase of larger builds. A separate
prepare cost in `NodeCost` (an additive contract change) would fix it; not done in Q1b.

**Thread scaling of one tiled build** (light, 4096, tile 1024): 1T 7.1 s, 2T 6.1 s, 4T 6.3 s,
speed-up 1.17x and 1.14x. This is a measurement under load (other agents used 2-3 cores);
on a quiet machine the expected 4-thread speed-up of this graph is 3-3.5x (**estimate** from the
M0 kernel table). Kernel scaling at 1, 2 and 4 threads: [`kernels/baseline.md`](kernels/baseline.md)
(this run, under load: 4T speed-ups 0.9x-3.7x, with the foreign CPU next to every number) and
[`../m0/baseline.md`](../m0/baseline.md) (the quiet M0 run, which stays the reference for scaling).

## The 8K budget check (plan section 9)

**Failed.** The Mountain Range template does not reach the 8K rung within 7.5 GB on this
machine: `terrane build mountain-range.terrane --res 8192 --context-res 4096 --mem-budget
7152M` grew to 11.66 GiB resident and was killed by the kernel's OOM killer after 308 s (a
compile of 1.5 GB ran at the same time). The planner itself predicts a peak of 17.8 GB for this
build (one worker of 13.9 GB: the padded tile of the erosion nodes). Even the 4K rung with a
2048 context needs 8.82 GiB (finished in 356.5 s). The memory above the budget is node `prepare`
and worker memory that the engine budget does not bound (M3 report section 10; owners B2, E4,
N11, N12).

## Projections for 64K and 256K (estimates, not measurements)

`terrane plan` with the measured costs (context 8192, tile 2048, 4 threads), multiplied by the
graph's median measured / estimate factor from the table above. Disk is the plan's output plus
scratch.

| Graph | 64K | 256K | Peak memory (plan) | Disk 256K (plan) |
|---|---:|---:|---:|---:|
| light | 0.8 h | 6.1 h | 2.1-2.8 GB | 415 GB |
| dunes | 1.7 h | 26 h | 2.0 GB | 437 GB |
| canyon | 2.2 h | 35 h | 3.2 GB | 415 GB |
| mountain | 4.9 h | 79 h | 5.2 GB | 1889 GB |
| alpine | 7.7 h | 123 h | 6.7 GB | 571 GB |

The light graph's factor (2.85) is a loaded-machine factor; on a quiet machine its 256K
projection would be about 2-3 h (**estimate**). The plan's memory figures do not follow the
measured peaks: at 4K-16K the measured peak is 0.64x-5.2x the plan's peak (below it for light
and dunes at 4K; above it for canyon 4K 1.14x, light 8K 1.45x, Mountain Range 4K 1.75x and
light 16K 5.2x), so the 64K and 256K memory figures are not reliable (see the 8K check). The
256K disk figures exceed this machine's disk (252 GB).

## Node costs

`NodeCost::ns_per_px` of 50 node types was replaced by the measured effective cost (47 source
files; 51 differed by more than 1.5x; `life.plant_cover` was measured but not changed, see the Q1b handoff).
Method: single-thread time of each node in `terrane bench --res 1024 --threads 1` on the node
fixtures, divided by the pixels the estimate charges (plus S^2 for Global nodes), times
4 / the class's 4-thread speed-up on the quiet M0 machine (pointwise 3.93, halo and pull 2.67,
global 1.25). The largest corrections: Contour Surface 30 -> 6800, Wind Sand 900 -> 12000, Ice Carve 200 -> 24000, Rock
Layers 150 -> 5000, River Channel 150 -> 3900, Snow Cover 400 -> 6600, Noise 50 -> 120;
Blur 40 -> 12 and Variant 1100 -> 180 went down. Full table: `node-costs.json`.

## Regression gate (25 %)

`terrane-bench --gate <stored baseline.json>` fails (exit 1) when a kernel's median ratio of
ns/px over 1, 2 and 4 threads is above 1.25. Checked against `kernels/baseline.json`:
unchanged Blur sigma 16 passed (0.62x); the same kernel slowed artificially (`--slow
blur_gaussian_sigma16=2`) failed (1.79x). Results: [`gate-check/`](gate-check/). The gate only
means something against a baseline of the same machine at a similar load.

## GPU speed-ups (user run, not this machine)

The dev machine has no GPU. One user run of `terrane gpu bench` on two real cards (2026-12-23,
development build of this branch; AMD Ryzen 7 7800X3D, CPU side 15 threads, transfer included)
measured these speed-ups at 4096 px. Source: [`docs/dev/m4/gpu-real/report.md`](../../dev/m4/gpu-real/report.md).
They replace the GPU estimates of plan section 2.10 for these four kernels.

| Kernel | NVIDIA GTX 1060 | AMD Radeon iGPU | Plan estimate before |
|---|---:|---:|---:|
| Occlusion | 5.31x | 2.32x | 20-60x |
| Noise | 2.17x | 0.80x | 5-20x |
| Thermal Erosion | 1.68x | 1.56x | 3-10x |
| Blur | 0.73x | 0.33x | 2-6x |

Below 1x the GPU is slower than the CPU. One card per vendor; no GPU build from the app was timed.
`check_numbers.py` checks this table, the plan table and the root README against the report.

## Measure again

```sh
tools/agent-env.sh <you> headless -- cargo build --release -j 2 -p terrane-cli --no-default-features --bin terrane
tools/agent-env.sh <you> headless -- cargo build --release -j 2 --manifest-path tools/bench/Cargo.toml
cd docs/perf/final/scripts
python3 measure.py nodes --res 1024 --threads 1 4         # node bench of every fixture
python3 costs.py derive && python3 costs.py apply         # then rebuild terrane
python3 measure.py build light --res 8192 --tile 2048     # one measured build (takes the lock)
python3 measure.py plan alpine --res 262144 --tile 2048 --context-res 8192
python3 measure.py replan && python3 costs.py check && python3 summarize.py
python3 check_numbers.py                                 # this page's numbers against raw/ (exit 1 on a mismatch)
flock /tmp/terrane-bigeval.lock target/release/terrane-bench --milestone M4 --out docs/perf/final/kernels
target/release/terrane-bench --only blur --gate docs/perf/final/kernels/baseline.json --out /tmp/gate
```
