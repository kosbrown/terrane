# Scale verification (Q2, M4)

What the large builds of plan 2.5 ("What will and will not be proved on the dev machine") showed
on this machine, and what they did not show. Every number below is a **measurement** of one run
on the machine named here, unless it is marked **estimate**. The raw results (one JSON file per
run, with the command lines) are in [`tools/scale/results/`](../tools/scale/results/); the
scripts that produced them are in [`tools/scale/`](../tools/scale/README.md).

## 1. In plain words

**Proved on this machine:**

- Full tiled builds of the whole world at **16K** (light graph and an erosion graph with refine
  levels), **32K** (light graph and the erosion graph) and the optional **64K** (light graph to u16, 23 min)
  finish with complete manifests. Each was cut into 2048 px tiles and checked against *direct*
  builds of 4096 x 4096 windows laid over tile corners (one window is one request, without tile
  borders): **bit-equal** in every window (10 windows on the full builds, 9 more on the 256K blocks and row).
- The **seam metric** finds no seam in any build (tile borders measured against control lines
  half a tile away), and the metric does fail when a seam is injected (self-test).
- **Resume after cancel**: a 16K build stopped by SIGINT after 32 of 64 tiles and resumed gives
  an output that is **bit-equal** to an uninterrupted build, for the light graph and for the
  erosion graph (Global node, refine levels). The resumed tiles came from a fresh process, so
  this also shows the results do not change from process to process at 16K.
- **Sparse 256K blocks** (2 x 2 tiles, 4096 x 4096 px at 6.25 cm) at the origin, the centre and
  the far corner of the 262144 px grid, for the light graph and the erosion graph (Hydraulic
  Erosion solved at S = 1024, refine levels 4512, 18048 and 72192 px below 262144): complete,
  finite, seam-free, bit-equal to a direct build of the same block. **Precision**: the light
  graph's far-corner block, box-filtered 16:1, matches the 16K build of the same place within
  4.6 mm (2.1 mm RMS); the origin and centre blocks match within 1.1 cm and 5 mm. The share of
  equal neighbours (banding) is the same at the far corner as at the origin.
- **One full 256K tile row** of the light graph (262144 x 2048 px, 128 tiles) in 72 s: complete,
  seam-free, bit-equal to direct windows at its west end, middle and east end.
- **GPU compute on software Vulkan only**: an 8K tiled build of noise, blur and Thermal Erosion
  with the GPU path forced on lavapipe in strict mode ran all three nodes on the GPU (manifest
  backends `gpu/...`, no fallback) and differs from the CPU build by at most 0.61 mm (1.5e-7 of
  the height range, RMS 0.055 mm); its seam metric passes like the CPU build's. **This proves
  correctness on a software adapter only; no real GPU was used, and nothing here says how fast
  or how correct a vendor driver is.**

**Not proved:**

- **No complete 256K build** (plan 1: non-goal on the dev machine; disk alone would be 415 GB
  for the light graph, `docs/perf/final`).
- **The heavy chains do not build at these sizes here.** The real alpine chain fails at 4096 and
  above (M3 report section 10), the Mountain Range template is killed at 8K (Q1b,
  `docs/perf/final/README.md`). Q2 ran the plan's sizes with the light graph and a single-node
  erosion graph only. What is proved above holds for those graphs; it is not a proof for every
  node at every size.
- **Memory above the budget**: every large build used more resident memory than its 4 GiB
  engine budget (6.0-8.7 GiB at 16K-64K). Memory stayed bounded (32K, 64K and the 256K row
  of the light graph used about as much as its 16K build; erosion 32K 8.7 GiB against 7.5 GiB
  at 16K), but the budget is not a hard limit (M3 known issue, owners
  B2/E4).
- Real GPU behaviour, GPU speed, frame rates, timings on more than 4 cores (plan 2.5).
- Tiled = direct was checked in windows of 4096 px (the largest direct request of the build
  driver), not on whole 16K or 32K images; a direct 16K evaluation is not possible.

## 2. Machine and method

**Machine.** The dev box of `docs/perf/final`: Intel Xeon @ 2.10 GHz, 4 cores, 15 GB RAM, no GPU
(lavapipe / llvmpipe, Mesa 25.2.8), Linux 6.18, rustc 1.97.0, release build of
`terrane` (headless, and the `gpu` feature build for section 7), commit `0c29223` plus this
package. Shared with up to three other agents: the 1-minute load average during the runs was
3-15 (column "load"), so **times are loaded-machine times**.

**Graphs** (`tools/scale/graphs.py`; world 16384 m square, heights 0-4096 m):

| Graph | Nodes | Why |
|---|---|---|
| light | the N01 fixture: Noise, Ridged Noise, Cell Noise, Field Math, Band Select (height and slope), Mask Blend, Remap, Clamp, Blur 40 m | the plan's light graph (Pointwise and Halo nodes) |
| erosion | Mountains + Hills (N11 fixture) into Hydraulic Erosion, `sim_res` 1024 | a Global node: `prepare` at S, refine levels above S |
| gpu | Ridged Noise into Blur 40 m into Thermal Erosion (120 iterations, S 512) | the node types with GPU kernels (GP3, GP4a, GP4b) |

Every Output writes the height as RAW f32 (`height.r32` + sidecar; the 64K run u16), so results
are compared value by value. Every build: `terrane build --tile 2048 --mem-budget 4G --threads 4 --compute
cpu` (or `gpu`), run under `/tmp/terrane-bigeval.lock`, RSS sampled every second (stopped above
12 GiB), folder size every 10 s.

**Checks** (`tools/scale/checks.py`):

- *Manifest*: `complete: true`, tile count, region, backends, fallbacks.
- *Tiled = direct (windows)*: a region build of 4096 x 4096 px with `--tile 4096` (one tile, so
  one direct request without inner borders) centred on a corner of the 2048 tile grid, compared
  with the same pixels of the tiled build. Gate: rule 3 of plan 2.3 (Pointwise bit-exact; Halo,
  Pull, Global tile phase within 1e-5 of the value range). All windows were bit-equal.
- *Seam metric*: for the real tile borders and for control lines (the same grid shifted by half a
  tile, where no border exists), the mean of |d0 - (d-1 + d+1)/2| across each line (d0 = the
  signed difference across the line, d-1/d+1 the differences one pixel aside: smooth terrain
  cancels, a seam adds its height). Gate: real / control at most 1.1, or the excess at most 4
  standard errors (needed for 2 x 2 blocks, which have one border line each way), and no
  non-finite value. The ratio of plain neighbour jumps (the `terrane-testkit` `seam_stats`
  number) is recorded too (`jump_ratio_vs_control`): 0.90-1.03 on the full builds, but
  0.54-1.55 on the 2 x 2 blocks, whose bit-equal direct builds prove there is no seam. Plain
  jumps follow the terrain along a line, so they are not usable as a gate.
- *Self-test of the seam metric*: the light 16K output with a step of one control mean step
  (0.31 mm) added to every second tile column fails the gate (ratio 1.149). On the 1024 test
  builds a step equal to the typical third difference (0.17 m light, 2.7-2.8 m erosion) moves
  the ratio to 1.15-1.20 (fails), a quarter of it does not (1.01-1.02). These 1024 numbers are
  not stored in `results/`; the M4 numbers verifier measured them again with tile 256 (light
  0.17 m, ratio 1.146; erosion 2.7 m, ratio 1.196). So the metric catches seams of the size of
  the terrain's local roughness; smaller ones are caught only by the window comparison.
- *Precision*: no non-finite value; min/max; share of east-west neighbours with equal values
  (banding); a 256K block box-filtered 16:1 against the same pixels of a 16K build.
- *Resume*: SIGINT once half the tiles are reported done (exit 2, manifest `complete: false`),
  then `--resume`; the blake2b of the output must equal the uninterrupted build's.

## 3. Full tiled builds

| Run | Pixels | Tiles | Wall | Peak RSS (budget 4 GiB) | Disk peak | Complete | Seam ratio (gate) | Tiled = direct | Load |
|---|---|---:|---:|---:|---:|---|---|---|---:|
| light 16K | 16384 x 16384 | 64 | 50 s | 6.01 GiB | 0.48 GB | yes | 0.974 (pass) | 3 of 3 windows bit-equal | 3.1 |
| light 32K | 32768 x 32768 | 256 | 215 s | 6.40 GiB | 6.44 GB | yes | 0.990 (pass) | 3 of 3 windows bit-equal | 4.4 |
| erosion 16K | 16384 x 16384 | 64 | 519 s | 7.47 GiB | 1.67 GB | yes | 0.970 (pass) | 2 of 2 windows bit-equal | 15.5 |
| erosion 32K | 32768 x 32768 | 256 | 1569 s | 8.74 GiB | 6.52 GB | yes | 0.993 (pass) | 1 of 1 window bit-equal | 7.9 |

Windows: light 16K centred on (2048, 2048), (8192, 8192), (14336, 14336); light 32K on (2048,
2048), (16384, 16384), (30720, 30720); erosion 16K on (8192, 8192), (14336, 2048); erosion 32K
on (16384, 16384) (pixel indices from the south-west corner). Each window build took 3-4 s
(light) and 20-42 s (erosion, which solves its own `prepare`).

Disk peak = the output folder sampled every 10 s (scratch store plus the RAW file being
written); the build's own `peak_scratch_bytes`: 0.59 GB (light 16K), 2.14 GB (light 32K),
0.59 GB (erosion 16K), 2.23 GB (erosion 32K). Estimate of `terrane plan` (Q1b costs): light 16K
37 s, light 32K 176 s, erosion 16K 666 s, erosion 32K 2655 s.

**Resume.**

| Graph | Cancel (SIGINT) | Resume | Output |
|---|---|---|---|
| light 16K | after 32 of 64 tiles, exit 2, 22 s | 32 skipped, 32 written, exit 0, 30 s | bit-equal to the uninterrupted build |
| erosion 16K | after 32 of 64 tiles, exit 2, 342 s | 32 skipped, 32 written, exit 0, 299 s | bit-equal to the uninterrupted build |

The M3 report found resumed canyon builds not bit-equal in world-border tiles below a Halo node,
and the alpine chain not deterministic at 2048 (B2 handoff). Neither shows in these two graphs;
those chains were not run here (memory).

## 4. Sparse 256K builds

Region builds at `--res 262144 --tile 2048` (pixel 6.25 cm), each 2 x 2 tiles = 4096 x 4096 px
(256 m square). Positions (south-west pixel): origin (0, 0), centre (129024, 129024), far corner
(258048, 258048). Each block was compared with a direct build of the same block (`--tile
4096`) and, box-filtered 16:1, with a full 16K build of the same graph.

| Graph | Block | Wall | Peak RSS | Seam ratio | z | Direct | Range (m) | Equal neighbours | 16:1 against 16K: max / RMS |
|---|---|---:|---:|---:|---:|---|---|---:|---|
| light | origin | 3.4 s | 0.86 GiB | 1.015 | 1.4 | bit-equal | 587.4-843.5 | 0.047 % | 10.6 mm / 4.4 mm |
| light | centre | 4.4 s | 0.90 GiB | 0.985 | -1.4 | bit-equal | 1134.6-1449.4 | 0 % | 5.2 mm / 2.2 mm |
| light | far | 3.9 s | 0.64 GiB | 1.021 | 1.9 | bit-equal | 347.9-485.1 | 0.064 % | 4.6 mm / 2.1 mm |
| erosion | origin | 47 s | 2.31 GiB | 0.984 | -0.5 | bit-equal | 1549.0-1743.4 | 0.15 % | 16.8 m / 5.9 m (3.1 % of the block's range) |
| erosion | centre | 44 s | 2.46 GiB | 1.101 | 2.9 | bit-equal | 1625.9-1793.8 | 0.16 % | 13.9 m / 4.4 m (2.7 %) |
| erosion | far | 44 s | 2.21 GiB | 0.833 | -9.9 | bit-equal | 1489.7-1542.6 | 0.49 % | 11.2 m / 2.1 m (4.6 %) |

All six are complete, finite and pass the seam gate (the erosion centre block passes by the
standard-error bound: 1.101 with z 2.9; its direct build is bit-equal, so there is no seam).
The erosion blocks gave the same values in two separate campaigns (fresh processes).

- **Precision at the far corner**: the light graph's far-corner block agrees with the 16K build
  to millimetres, as well as the origin block does; the share of equal neighbours (0.05-0.06 %,
  f32 output rounding at 6.25 cm steps) is the same at the far corner as at the origin. No sign
  of the f32 banding of plan 2.2.
- **Refine levels**: the erosion blocks ran the Hydraulic Erosion `prepare` at S = 1128 (1024
  plus the 5 % margin) and refine levels 4512, 18048, 72192 below the 262144 request (engine
  `eval/levels.rs`; the same chain `terrane plan` lists for a full 256K build). The blocks keep
  the structure solved at S: box-filtered, they follow the 16K build with an RMS of 2.1-5.9 m
  (2.7-4.6 % of the block's height range). They are not equal to it: every level re-runs the
  local erosion at its own scale, so channels at 6.25 cm are carved differently from channels at
  1 m. Plan 2.3 rule 3 reports this difference and does not gate it.

## 5. 256K tile row

| Run | Pixels | Tiles | Wall | Peak RSS | Disk peak | Complete | Seam ratio | Direct windows | Load |
|---|---|---:|---:|---:|---:|---|---|---|---:|
| light, south row | 262144 x 2048 | 128 | 72 s | 6.67 GiB | 2.88 GB | yes | 0.992 (pass) | 3 of 3 bit-equal | 4.0 |

Windows: 4096 x 2048 px with `--tile 4096` (one request) at the west end, the middle (centred on
x = 131072) and the east end. Value range 368.1-1734.8 m, no non-finite value. Estimate of
`terrane plan`: 61 s. (A first run of the same row at load 10 took 189 s; the table shows the
final run of the committed scripts.)

## 6. 64K (optional run of the plan)

The light graph over the whole world at 65536 x 65536 px (25 cm), written as RAW **u16**
(`height.r16`, 8 GiB, world range 0-4096 m, quantum 6.25 cm), plan 2.5 "optional overnight 64K
of a light graph to u16".

| Run | Pixels | Tiles | Wall | Peak RSS | Disk peak | Complete | Seam ratio | Direct window | Load |
|---|---|---:|---:|---:|---:|---|---|---|---:|
| light 64K, u16 | 65536 x 65536 | 1024 | 1379 s (23 min) | 6.83 GiB | 16.0 GB | yes | 1.000 (pass, z 0.7) | 1 of 1 bit-equal | 8.3 |

- Window: 4096 x 4096 centred on (32768, 32768), the middle tile corner: bit-equal (u16 values).
- Range 289.07-2041.97 m, no non-finite value. 23.7 % of east-west neighbours are equal: the
  u16 quantum (6.25 cm) against a 25 cm pixel, not banding of positions (the f32 runs show
  0.005-0.06 %).
- The output file is 8 GiB, written tile by tile at offsets up to 8 GiB (plan 2.5 "file offsets
  above 4 GiB"); it is a regular file, not sparse, once complete.
- Scratch peak of the build: 7.4 GB; disk peak 16.0 GB with the output; free disk stayed above
  17.8 GB. Estimate of `terrane plan`: 974 s.
- To keep 12 GB free, the debug `incremental` folders of `target/` and `target-app/` were
  deleted before the run (task rule).

## 7. GPU compute on software Vulkan (8K)

`terrane build gpu.terrane --res 8192 --tile 2048 --compute gpu --gpu-allow-software` with
`TERRANE_GPU_STRICT=1` (a GPU error fails the build instead of falling back) on lavapipe
(llvmpipe, LLVM 20.1.2, `LP_NUM_THREADS=2`), against the same build with `--compute cpu`.

| Build | Wall | Peak RSS | Backends (manifest) | Fallbacks | Seam ratio | Complete |
|---|---:|---:|---|---:|---|---|
| CPU | 37 s | 4.77 GiB | all `cpu` | 0 | 1.029 (pass) | yes |
| GPU (lavapipe, strict) | 58 s | 4.97 GiB | Noise `gpu/2`, Blur `gpu/1`, Thermal Erosion `gpu/1`, Output `cpu` | 0 | 1.029 (pass) | yes |

GPU against CPU over all 8192 x 8192 pixels: max 0.61 mm (1.5e-7 of the 4096 m range), RMS
0.055 mm, 13.6 million pixels differ at all. Gate: Thermal Erosion's kernel tolerance (the
loosest of the chain, 1e-3 of the range max, 1e-4 RMS): **pass**. The GPU self-test of all three
kernels passed before the build. The thermal `prepare` runs on the CPU by design (plan 2.10),
so the GPU covered the tile phases.

This proves the GPU compute path for **correctness on software Vulkan only**. lavapipe speed
says nothing about a GPU (the GPU build was slower than the CPU build here); real adapters and
vendor drivers were not tested (`terrane gpu bench` on the user's machine gives those numbers).

## 8. Findings for other packages

| Finding | Owner |
|---|---|
| Peak RSS 1.5-2.2x the engine budget (4 GiB) in every full build (6.0-8.7 GiB); the light graph with the default budget reached 10.7 GiB at 16K (Q1b). Bounded (light 32K, 64K and the 256K row stay at about the 16K level) but not limited by the budget. | B2, E4 |
| `terrane plan` lists no refine levels (and counts no refine bytes) for a **region** build: `build/plan.rs` computes `refine_levels(s, region.w.max(region.h))` from the region size, not from the build resolution. The engine runs the levels anyway (section 4); only the plan's report and refine-byte estimate are wrong for regions. | B2 |
| Measured / estimated time of `terrane plan` at these sizes: 0.59-1.41 (light 16K 50 / 37 s, 32K 215 / 176 s, 64K 1379 / 974 s, 256K row 72 / 61 s; erosion 16K 519 / 666 s, 32K 1569 / 2655 s), within Q1b's factor of 2. | Q1b (cost model) |
| A sparse 2 x 2 block is one 4096 px sweep block, so its journal has no tile until the block ends (B4 known issue); resume was therefore tested on 16K builds (16 blocks), not on blocks. | B2, B4 |

## 9. Repeat

```sh
tools/agent-env.sh Q2 headless -- cargo build --release -j 2 -p terrane-cli --no-default-features --bin terrane
tools/agent-env.sh Q2 gpu -- cargo build --release -j 2 -p terrane-cli --bin terrane
python3 tools/scale/verify.py all          # about 1 h on this machine
python3 tools/scale/verify.py light-64k    # optional, about 25 min, 18 GB of free disk
python3 tools/scale/verify.py erosion-32k  # optional, about 27 min
python3 tools/scale/verify.py summary      # table rows of every stored result
```
