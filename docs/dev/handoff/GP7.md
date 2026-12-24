# Handoff GP7: GPU kernels, second set (erosion tile phase, snow, sand)

Status: done (M5). Commit: "M5 GP7: GPU kernels of the erosion tile phase, snow and sand".

## What was built

Four GPU kernels, attached by `terrane_gpu_kernels::attach` with the others. All four belong to
Global nodes: `prepare` (the simulation at S) always runs on the CPU (plan 2.10), and the
kernels compute the **tile phase**. The CPU path stays the bit-exact reference.

### Hydraulic Erosion and Cut Deepen (`erosion.hydraulic_erosion`, `erosion.cut_deepen`)

- `crates/terrane-gpu-kernels/shaders/erosion_tile.wgsl`, `src/erosion_tile.rs`.
- The tile phase of the erosion pack runs a local pyramid above S. Each level does 8 Jacobi
  steps of guided incision, the droplet detail and 8 Jacobi steps of thermal relaxation (with
  or without the bedrock floor). The droplet step and the level set-up are long, branchy pack
  code, and `terrane-gpu-kernels` does not depend on packs. So GP7 adds an **offload hook**
  (node contract change log row 17, additive):
  - `terrane_core::node::offload`: `TileOffload` (`host(f)` and `jacobi(job, state)`),
    `JacobiJob` (loop id, grid size, constants, inputs, steps), `CpuOnly`, `on_host`,
    `run_jacobi`.
  - `SimState::tile_phase(ctx, off)` (default `None`) and `EvalCtx::global_state()`.
  - The pack's `HydroState` implements `tile_phase` with its own code (`hydraulic::eval_with`).
    The CPU node calls the same function with `CpuOnly`, so the CPU path is unchanged
    (goldens and conformance pass, see below).
- The kernel (`TileKernel`) runs `tile_phase` with a `GpuOffload`. The two Jacobi loops
  (`erosion.incise`, `erosion.relax`) run on the GPU: one dispatch per step with ping-pong
  buffers, a checkpoint after every 4 steps, one upload and one readback per loop. All host
  work (set-up, droplets, outputs) runs in the evaluation pool (`GpuCtx::cpu`) with the CPU's
  code. With HL23's "Discharge and momentum" the droplet step with the river maps stays on the
  CPU too (host work).
- The layout of the loop constants is the pack's (`incise::incise_consts`, 24 values;
  `common::relax_consts`, 17 values). The kernel refuses a job whose layout does not match
  (`Validation`), and the engine then uses the CPU.
- The drainage outputs (`flow`, `flow_dir`, `sediment`, `soil_flow`, mask `flow`) come from
  `prepare`, so they are the CPU's bits on the GPU path.

### Snow Cover (`aeolian.snow_cover`)

- `crates/terrane-gpu-kernels/shaders/snow.wgsl`, `src/snow.rs`.
- The tile phase is short, so the kernel **mirrors** it (no hook): on the GPU the cubic
  B-spline copy of the snow at S onto the window (taps and source block from the host, f64
  like the CPU), then on the final level `detail` steps of the layered relaxation at the slope
  limit and `detail` softness steps, then the height (bed + snow) and the snow mask on the
  request. At the pixel size of S or coarser the host makes the copy (bit-equal to the CPU)
  and the GPU computes the height and the mask.
- Host: crop of the depth, avalanche and melt maps (bilinear copies of the state), mask set,
  volume report (from the state, the CPU's value).

### Wind Sand (`aeolian.wind_sand`)

- `crates/terrane-gpu-kernels/shaders/sand.wgsl` (joined after `snow.wgsl`), `src/sand.rs`.
- On the GPU: the B-spline copy of the sand (finer than S; else the host copy), the 16
  avalanche steps at the slip angle (the relaxation of the snow kernel), and one pass for the
  slip face mask and the ripples.
- The ripple noise is world-anchored: the host gives the hashed lattice values
  (`hash_unit`, integer world cells), the noise cells and fractions of every column and row, and
  the along-wind phase terms, all from f64 world coordinates like the CPU. No world coordinate
  is a float on the GPU, so tiles join with no seams and the far corner matches.
- Host: bedrock crop, height (bedrock + depth), sand mask, shadow (bilinear copy of the
  state), mask set, volume report.

### Self-test, bench and calibration

The kernels are attached, so `terrane gpu selftest` and `terrane gpu bench` test and time them
with all the other kernels (the self-test probe of a Global node runs `prepare` on a coarser
grid, so the probe is a refine level where the kernels do GPU work). The calibration of "Auto
after benchmark" (GP2, `CostTable`, `GPU_ADVANTAGE`) keeps a kernel on the CPU when it is not
faster on the user's card. `docs/perf/gpu/m5-kernels.md` gives the user the command to run on
the real GPU.

## How to use it

Nothing to do. With "GPU preferred", or Auto after a benchmark that shows a gain, the tile
phase of the four nodes runs on the GPU. A job that the kernel cannot run falls back to the CPU
with one notice.

## Definition of done (lavapipe)

| Item | Result |
|---|---|
| Rule 12 for each kernel on lavapipe, strict mode, written tolerances | **Pass**, all checks, quick tier and **full tier** (`TERRANE_TIER=full`) for all four kernels. Tolerance of every output: the plan 2.10 target for Jacobi iterations (max 1e-3 of the scale, RMS 1e-4, outlier fraction 1e-4), written in `TILE_TOL`, `SNOW_TOL` and `SAND_TOL`. Worst values below. |
| Stream-overlap metric of rule 4 on the GPU path | **Pass**, `stream_overlap_holds_on_the_gpu_path`: CPU stream mask of the whole world at half resolution against the GPU result at 256 px (S 128, so the GPU loops run), dilation `STREAM_OVERLAP_DILATE`: 0.995 to 1.000 (gate 0.8) for 5 parameter sets (defaults, hardness and area inputs without droplets, bedrock from elevation and slope, HL23 discharge and momentum, Cut Deepen). |
| Stream mask bit-equal to the CPU | **Pass**: `flow`, `flow_dir`, `sediment`, `soil_flow` and mask `flow` are bit-equal in `node_matches_the_cpu` (2048 px grid, S 512) for all 5 sets, and max 0 in rule 12. |
| Volume reports within 1e-4 relative | **Pass**: `snow_volume_m3` and `sand_volume_m3` are bit-equal (they come from the state at S). Sums on the request: snow depth relative difference at most 5.0e-8, sand depth at most 4.8e-8, Hydraulic Erosion and Cut Deepen height sum at most 1.4e-9. |
| Calibration: a slower kernel stays on the CPU | The kernels go through the GP2 calibration like every other kernel (no special case). |
| Kernels in `terrane gpu selftest` / `bench` | Attached, picked up with no change to the CLI (see "Speed"). |
| `docs/perf/gpu/m5-kernels.md` | Written. |

### Worst differences in rule 12 (full tier, absolute values; scale of heights 4096 m)

| Kernel | Output | max | RMS | outliers |
|---|---|---|---|---|
| Hydraulic Erosion | height | 1.95e-3 m (4.8e-7 of the range) | 6.3e-5 m | 0 |
| | deposit / wear | 2.4e-5 / 4.9e-5 | 5.5e-7 / 2.1e-6 | 0 |
| | flow, flow_dir, sediment, soil_flow | 0 | 0 | 0 |
| Cut Deepen | height | 4.3e-4 m | 1.5e-5 m | 0 |
| | wear / flow | 2.1e-5 / 0 | 4.5e-7 / 0 | 0 |
| Snow Cover | height | 1.2e-4 m | 1.3e-6 m | 0 |
| | snow_depth / snow | 2.4e-7 m / 1.8e-7 | 4.5e-8 / 1.3e-8 | 0 |
| | melt_water, avalanche_deposit | 0 | 0 | 0 |
| Wind Sand | height, sand_depth | 4.9e-4 m | 9.8e-5 m | 0 |
| | slip_face | 6.3e-5 | 2.9e-6 | 0 |
| | bedrock, shadow | 0 | 0 | 0 |

Loop tests: the incision is bit-equal to the CPU (8051 of 8051 cells); relaxation max 6.1e-5 m
(with and without the floor), mass equal. Snow relaxation: Talus max 1.6e-5 m, Diffuse max
7.2e-7 m, volume equal to 6 digits. Cancel: 0.1 to 4 ms after the cancel (gate 1 s).

## Speed and memory

Lavapipe runs on the same 4 CPU cores, so these figures do not show GPU speed.
`terrane gpu bench --gpu-allow-software --quick` at 1024 px (the GPU job includes the CPU's
`prepare` and the host work of the tile phase; CPU with 3 threads):

| Kernel | GPU ns/px (lavapipe) | CPU ns/px | ratio | self-test max / RMS |
|---|---|---|---|---|
| Snow Cover | 378 | 532 | 1.12x | 3.6e-7 / 9.2e-9 |
| Wind Sand | 508 | 1484 | 2.48x | 6.3e-4 / 2.0e-5 |
| Cut Deepen | 710 | 1290 | 1.70x | 2.4e-5 / 4.6e-7 |
| Hydraulic Erosion | 2075 | 2717 | 1.24x | 3.7e-5 / 9.7e-7 |
| (GP4b Thermal Erosion, for comparison) | 845 | 1222 | 1.36x | |

All four pass the self-test in the bench. On lavapipe the calibration is not stored (software
adapter); on the user's card the benchmark stores it and a slower kernel stays on the CPU.

Memory: the erosion kernels hold the heights, the next heights and up to three inputs of a
level (`scratch_layers` 6). Snow holds bed, two snow buffers and the source block (4). Sand
holds the same plus the two outputs and the ripple tables (7).

## Deviations from the plan

- Hydraulic Erosion and Cut Deepen use the offload hook (a small additive change of the node
  contract, row 17) and not a copy of the pack's tile phase in the kernel crate. A copy of the
  droplet code would be a second implementation to keep bit-equal; the hook keeps one.
- The ripples of Wind Sand use host tables for the noise lattice, so `hash_unit` runs on the
  host and gives the CPU's values. The `sin` of the ripple runs on the GPU (rule B4.2: covered
  by the written tolerance; the ripple is at most 3.25 m high).
- The snow and sand kernels compute the depth on the GPU on every level, and the height and
  mask on the GPU (snow) or on the host (sand, cheap). The volume reports come from the state
  at S, as on the CPU.

## Known issues

- The speed on a real GPU is not measured (no GPU on this machine). The erosion kernels send
  the heights back to the host before every droplet step; the user's benchmark decides if
  that is a gain.
- `cargo test -p terrane-pack-erosion` takes about 65 minutes in debug on 4 cores (most of it
  the harness tests of `tests/nodes.rs`); it is not slower than before GP7.

## Files touched outside ownsFiles

- `crates/terrane-core/src/node.rs` (`pub mod offload;`, `SimState::tile_phase`, test),
  `crates/terrane-core/src/node/offload.rs` (new), `crates/terrane-core/src/ctx.rs`
  (`EvalCtx::global_state`, test line).
- `crates/packs/terrane-pack-erosion/src/hydraulic.rs` (tile phase split into host work and
  Jacobi jobs, `HydroState::tile_phase`, `eval_with`; CPU results unchanged, impl_version
  unchanged), `incise.rs` (`INCISE_LOOP`, `incise_consts`), `talus.rs` (`relax_weights`),
  `common.rs` (`Cancel::check`, `RELAX_LOOP`, `relax_consts`).
- `crates/terrane-gpu-kernels/src/lib.rs` (module docs), `Cargo.toml` (`glam`), `Cargo.lock`.
- `docs/node-contract.md` (change log row 17), `docs/gpu-contract.md` (change log entry).
- `docs/perf/gpu/m5-kernels.md` (new).

## Test command

```
tools/agent-env.sh GP7 gpu -- cargo test -j 2 -p terrane-gpu-kernels --lib
tools/agent-env.sh GP7 gpu -- cargo test -j 2 -p terrane-gpu-kernels --test erosion_tile_parity --test snow_parity --test sand_parity -- --test-threads=1
TERRANE_TIER=full tools/agent-env.sh GP7 gpu -- cargo test -j 2 -p terrane-gpu-kernels --test erosion_tile_parity --test snow_parity --test sand_parity -- --test-threads=1 rule_12
tools/agent-env.sh GP7 headless -- cargo test -j 2 -p terrane-core --lib -- node:: ctx::
tools/agent-env.sh GP7 headless -- cargo test -j 2 -p terrane-pack-erosion      # about 65 min
```

Results: lib 58 passed; erosion_tile_parity 5 passed; snow_parity 4 passed; sand_parity 3
passed (quick and full tier); core 22 passed; terrane-pack-erosion all passed (lib 57, cancel
6, fixture 2, nodes 29 with goldens and conformance). Clippy `-D warnings` (gpu-kernels with
the gpu target; core and erosion headless) and rustfmt clean.

## Names proposed

None. GP7 adds no user-visible names.
