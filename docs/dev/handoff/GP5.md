# Handoff GP5: GPU kernel horizon scan (Occlusion)

Status: done. Commit: "M3 GP5: GPU kernel horizon scan (Occlusion)".

## What was built

The GPU kernel of `datamaps.occlusion` (pack datamaps, N16), the first far-field kernel,
attached by `terrane_gpu_kernels::attach`. The CPU path (`terrane_light::horizon`, L1) stays the
reference.

- `crates/terrane-gpu-kernels/shaders/horizon.wgsl`: the horizon scan of `terrane_light::horizon`
  step for step. Entries `far_scan` (one far direction per dispatch; direction 0 also writes the
  sample's height and validity), `near_scan` (one near direction per dispatch, combined with its
  nearest far direction, added to the running sum of `1 / (1 + s^2)` in the CPU's order; the
  last one divides), `blur_band` (5 x 5 depth-aware blur), `upsample` (depth-aware bilinear
  upsampling, clamp). Level 0 steps are bilinear at the exact point, level >= 1 steps read the
  fully covered max-pyramid cell (`cell_dist`), steps beyond the fine radius or without a full
  fine cell read the coarse field (pyramid cell, or bilinear on coarse level 0), the first miss
  ends a ray. World pixel and cell indices are i32 (never f32 coordinates); the coarse bilinear
  position is computed as integers plus an f32 fraction below one (the CPU uses f64). Heights go
  up as f32 bits; "no surface" (the pyramid's `-inf`) is tested on the exponent bits and never
  enters arithmetic. Only `+ - * /`, `sqrt`, `floor`, `max`, `clamp` (rule B4.2).
- `crates/terrane-gpu-kernels/src/horizon.rs`:
  ```rust
  pub static OCCLUSION_KSPEC: GpuKernelSpec   // "datamaps.occlusion", for impl_version 1, kernel_version 1,
                                              // output `mask` (One, HORIZON_TOL), min_px 512, scratch_layers 4
  pub struct OcclusionKernel; pub static OCCLUSION_KERNEL: OcclusionKernel;
  pub const HORIZON_TOL: GpuTol               // 2/255 max, 2/255 RMS, no outlier (plan 2.10)
  pub fn scan_ao(gx, height: &Field, out: Region, coarse: Option<&CoarseHeights>, hp: &HorizonParams)
      -> Result<Field, GpuError>              // = horizon_scan(..).ao within HORIZON_TOL (Mask, Ratio)
  pub struct Settings { radius_m, more_directions, contrast }  // read, halo_px, horizon, shade (the node's rules)
  pub fn coarse_on_lattice(&Field, fine_px)   // the node's rule (datamaps common), a test checks equality
  pub struct StepRanges, LevelWords, TableOffsets, SampleGrid, Band, Uniforms, StepWords
  pub fn table(near_n, factor, &fine, &coarse) -> (Vec<u32>, TableOffsets)
  pub const HORIZON_WGSL, ENTRY_*, PROGRAM_*, UNIFORM_WORDS (28), UNIFORM_BYTES, LEVEL_WORDS (9),
            RAW_CH (3), BAND_SAMPLES (2^20), COORD_LIMIT (2^30), MIN_PX_HORIZON, SCRATCH_LAYERS
  ```
  `eval`: reads the settings like the node, takes `ctx.coarse("height")` on the GPU lane only
  when the march goes beyond the fine radius (the node's rule), builds `CoarseHeights` (coarse
  max pyramid) and the fine max pyramid (`MaxPyramid::build_levels`, terrane-light) on the host
  in the evaluation pool (`gx.cpu`), uploads the pyramids and one table (steps, coarse level of
  each step level, the direction vectors of the 16 rotations, the nearest far direction, level
  headers, blur taps) with `upload_raw`, then per band of rows: 8 far dispatches, 16 or 32 near
  dispatches, blur, upsampling; one readback. Contrast (`visibility ^ contrast`, `fmath::powf`)
  is applied on the host, bit-equal to the node.
- `crates/terrane-gpu-kernels/tests/horizon_parity.rs` (dev-depends on pack datamaps only, plus
  the testkits): `rule_12`, `flat_plane_gives_ao_one`, `scan_matches_the_cpu`,
  `coarse_path_tiles_on_the_gpu`, `self_test_probe_runs_the_shader`, `stale_kernel_is_refused`;
  by hand `speed_table`.

Every setting of the node is ported: Draft (8 directions, half resolution), Preview (16, half),
Final (16, full), More Directions (32), any radius, far field from the context field (any whole
coarse factor, also not a power of two), holes of no data. `supports()` is false only for
settings the CPU refuses.

## How to use it

Nothing to do: `terrane_gpu_kernels::attach` attaches it with the others. With "GPU preferred",
or Auto and jobs of at least 512 x 512 px on a hardware adapter, Occlusion runs on the GPU.
`scan_ao` is public for later users (GP8 light bake and sun shadow): it is the `ao` of
`horizon_scan` for any `HorizonParams` with the blur on.

## Definition of done (lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Rule 12 on lavapipe in strict mode within 2/255 of the CPU at the same context resolution | all 10 checks pass, quick tier (256 px, 2 sets) and **full tier** (256 px, 4 random parameter sets incl. radii up to 50 km, 32 directions and contrast). CPU parity max **0** (bit-equal) for every set; far corner of a 256K grid max 0; tiles vs whole 0; cancel 5.7 ms (quick) / 26 ms (full, 2048 px), gate 1 s |
| Rule 3b (coarse path, 3 x 3 tiles, odd offset) on the GPU path within 4/255 | `coarse_path_tiles_on_the_gpu`: 256 px of 32 m, radius 12.8 km (far beyond the halo), context 128 and 32 (request/4, /16), halo cap 32 and the default 512: GPU tiles against GPU whole **max 0**, GPU whole against CPU whole **max 0** |
| Flat plane gives AO 1 | `flat_plane_gives_ao_one`: exactly 1.0 for every pixel, Draft, Preview and Final, with and without a coarse field |
| Difference to the full-resolution CPU result reported, not gated | printed by `coarse_path_tiles_on_the_gpu` (identical for CPU and GPU): halo cap 512, context 128: max 1.2e-4, rms 2.0e-5; context 32: max 3.0e-4, rms 4.4e-5. Halo cap 32 (the engine's halo fallback runs the node on a 16x coarser grid for a 12.8 km radius): max 0.49, rms 0.29 for both contexts |
| `docs/gpu-contract.md` marked frozen for the kernel side | yes: part B **FROZEN** (status table, heading, change-log entry of 2026-12-22) |

`scan_matches_the_cpu` (direct `scan_ao` against `horizon_scan`, six set-ups: near only, far
field x8, 32 directions with coarse x3 and halo 32, holes of no data in fine and coarse fields
with coarse x16, far corner of a 256K grid, 900 x 1300 px in two bands): bit-equal in all but
the holes case, which differs at 20 of 4544 pixels by at most **1.2e-7**. The tolerance
(2/255 = 7.8e-3) is not tight on lavapipe; another driver may fuse a multiply-add or round a
division differently, which moves single step slopes by a few ulps.

`self_test_probe_runs_the_shader`: GP2's probe passes and every probe job did GPU work.

## Measured speeds (estimates: lavapipe, 2 threads, shared 4-core machine)

`speed_table`, 1024 x 1024 px of 8 m, radius 6 km, coarse field x4, halo 256, pipelines
compiled, host set-up included; CPU = `horizon_scan` in the test process's pool:

| Quality | lavapipe ns/px | CPU ns/px |
|---|---:|---:|
| Preview (half resolution) | about 2100 | about 1100 |
| Final (full resolution) | about 7500 | about 4500 |

lavapipe runs the shader on the same CPU cores with 2 threads; this says nothing about GPU
speed (plan 2.10 expects 20-60x on a discrete GPU, an estimate). Memory per job: the fine
pyramid (padded tile, 4/3 of it), the coarse pyramid (only the levels the steps read; a 4096 px
context field is about 90 MiB, the largest buffer), and the band buffers (at most 2^20 samples:
far slopes 32 MiB, raw and blurred 12 MiB each) plus the output.

## Deviations from the plan, and why

- **Contrast on the host.** `powf` is not in the WGSL maths of rule B4.2; the power runs on the
  read-back map with `fmath::powf`, so it is bit-equal to the node (a pointwise pass, cheap next
  to the scan).
- **Bands of rows** besides the runtime's strips: a far-slope buffer of 8 f32 per sample for a
  whole 4096 px job would exceed the portable binding limit of 128 MiB. Each sample depends only
  on its world position, so bands give the same bits.
- **The coarse pyramid is rebuilt and uploaded per evaluation** (like the CPU node, N16's known
  issue): there is no `prepare` for a Halo node and no buffer reuse between jobs in v1 (B2.2).
- **Tolerance RMS**: the plan names only "2/255"; the spec uses 2/255 for the maximum and the
  RMS and allows no outlier.

## Contract changes

None to `GpuKernel`, `GpuCtx`, `GpuKernelSpec` or the shared WGSL. Part B of the GPU contract
is marked frozen (plan 2.10: GP4b and GP5 merged).

## Edits outside the owned files (all small, recorded here)

- `crates/terrane-light/src/horizon.rs` (L1): made public, so the kernel builds its tables with
  the CPU's own code instead of a copy: `steps_upto` (with a doc line), `direction_tables`,
  `coarse_levels`, `coarse_factor`, `DEPTH_SIGMA_SAMPLES`, `BLUR_TAPS`, `BLUR_RADIUS`; the module
  doc names them. No behaviour change.
- `crates/terrane-gpu-kernels/src/lib.rs`: module and `attach` docs (horizon is no longer a stub).
- `docs/gpu-contract.md` (GP0): part B frozen, change-log entry.
- `docs/nodes/datamaps.md`: the GPU lines of Occlusion.

## Known issues

- Only lavapipe was tested; no hardware GPU here. The results there were bit-equal or within
  1.2e-7; other drivers may differ by more, the tolerance is 2/255.
- A job whose world pixel indices leave +-2^30 (far beyond a 256K grid) or whose pyramid does not
  fit one buffer returns `Unsupported`: the node falls back to the CPU with one notice and the
  kernel is off for the session (rule A4.2).
- The viewport's AO light map stays on the CPU (plan 2.6, as scoped).
- Bent normal and horizon angles are not computed on the GPU (the node does not use them).

## Test command

```sh
tools/agent-env.sh GP5 gpu -- cargo test -p terrane-gpu-kernels -- --test-threads=1          # lib 33, blur 7, horizon 6, noise 10, thermal 13
TERRANE_TIER=full tools/agent-env.sh GP5 gpu -- cargo test -p terrane-gpu-kernels --test horizon_parity rule_12 -- --test-threads=1 --nocapture
tools/agent-env.sh GP5 gpu -- cargo test -p terrane-gpu-kernels --test horizon_parity -- --test-threads=1 --nocapture   # prints the accuracy table
tools/agent-env.sh GP5 gpu -- cargo test -p terrane-gpu-kernels --test horizon_parity speed_table -- --ignored --test-threads=1 --nocapture
tools/agent-env.sh GP5 gpu -- cargo clippy -p terrane-gpu-kernels --all-targets -- -D warnings
tools/agent-env.sh GP5 headless -- cargo clippy -p terrane-light --all-targets -- -D warnings
```
