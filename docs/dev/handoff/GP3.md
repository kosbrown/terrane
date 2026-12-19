# Handoff GP3: GPU kernel noise

Status: done. Commit: "M2 GP3: GPU kernel noise".

## What was built

The GPU kernel of `basic.noise` (pack basic, N01), attached by `terrane_gpu_kernels::attach`.

- `crates/terrane-gpu-kernels/shaders/noise/noise.wgsl`: the WGSL, joined after the shared
  `COMMON`, `CELL`, `HASH`. It follows E3's fixed-point steps word by word: pixel centre
  `((2 i + 1) * px_q) >> 1` (step 2), lattice position as the signed 64 x 64 bit product kept to
  words 1..3 (step 5), octave offset with carry (step 6), 24-bit fraction to f32 (step 7), warp
  displacement to Q32.32 (step 8), the simplex skew on 128-bit words (simplex steps 1-6). Hashes
  from the shared WGSL hash; gradient directions from the `DIR2` table, uploaded by the host as
  f32 bits. No f64, no f32 world coordinate, no sin/cos/exp/pow (a unit test checks the code).
  The float part repeats the CPU's operations in the CPU's order.
- `crates/terrane-gpu-kernels/src/noise.rs`:
  ```rust
  pub static NOISE_KSPEC: GpuKernelSpec   // "basic.noise", for impl_version 1, kernel_version 1,
                                          // output `height`, HeightRange, GpuTol::SMOOTH, min_px 512
  pub struct NoiseKernel;  pub static NOISE_KERNEL: NoiseKernel;   // GpuKernel
  pub struct Settings { kind: Kind, fbm: Fbm, cell_value: u32, jitter, warp: Option<Warp>, amplitude, base }
  Settings::from_params(&Params, node_seed) -> Result<Settings, NodeError>   // = NoiseSettings of the node
  pub fn warp_error(&Settings, &FbmPlan) -> f32          // estimate used by supports()
  pub fn header(&Settings, &FbmPlan, &Grid) -> [u32; 24]; pub fn table(&Settings, &FbmPlan) -> Vec<u32>
  pub fn render(gx: &mut dyn GpuCtx, Region, &Settings) -> Result<Field, GpuError>
  pub const NOISE_WGSL, ENTRY, PROGRAM_ID, SALT, WARP_SALT, WARP_OCTAVES, MAX_OCTAVES, CELL_F2_SCALE,
            HEADER_WORDS, DIR_WORDS, RECORD_WORDS, WARP_ERROR_LIMIT (1e-5), WARP_POS_ERR (2^-20)
  ```
  One upload (table: DIR2 + 16-word octave records of the sum and both warp noises), one
  allocation, one `dispatch_rows` over the region (row strips by the runtime), one readback.
- `crates/terrane-gpu-kernels/tests/noise_parity.rs` (dev-depends on pack basic only):
  `rule_12`, `every_setting_matches_the_cpu`, `far_corner_of_a_256k_grid`,
  `gpu_tiles_equal_gpu_whole`, `a_4096_request_in_2048_tiles_has_no_seam`,
  `stale_kernel_is_refused`; by hand (`--ignored`): `speed_table`, `warp_error_calibration`.

Covered on the GPU: every kind (fBm, ridged, billow, cellular), every basis (gradient, value,
simplex), every cell value (nearest, second nearest, edge), any jitter, with and without warp,
1-16 octaves, any lacunarity and roughness of the node. The cellular id is not produced (the
node has no id output; rule B1.1).

`supports()` is false for (documented in the module docs of `noise.rs`):
- settings the CPU refuses (the CPU reports the error);
- strong warp on fine detail: the estimate `warp_error` (position error `warp x 2^-20` times the
  largest slope of the noise) above 1e-5 of the amplitude. For the default settings the limit is
  a warp of about 7000 m (gradient fBm), 3500 m (ridged), 2600 m (simplex), 21 km (cellular); it
  scales with the period. Measured errors stay below 0.28 of the estimate on 60 settings
  (`warp_error_calibration` asserts < 1/3).

## How to use it

Nothing to do: `terrane_gpu_kernels::attach(&mut GpuRegistry::for_nodes(&reg))` attaches it with
the others (CLI and app already call it). With policy GPU preferred, or Auto and jobs of at least
512 x 512 px, a Noise node runs on the GPU; `Settings`/`render` can be used directly in a job.

## Definition of done (measured on lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Rule 12 on lavapipe in strict mode, both tiers, tolerance 2e-5 of the scale | all 10 checks pass in quick (256 px, 2 parameter sets) and full (1024 px, 4 sets; set 3 was a strong warp that `supports` declines and the harness leaves out with a note). Worst parity: max 9.8e-4 m on a span of 4096 m (2.4e-7 of the scale, 80x inside the tolerance) |
| Every setting (30 combinations) against the CPU | worst 6.3e-7 of the span; without warp most pixels are bit-equal (value and simplex sums fully bit-equal on lavapipe) |
| Finite and no banding at the far corner of a 256K grid | testkit's `FarCorner` (64 px) passes; own test on 256 px at the shortest period for all 30 settings: finite, within tolerance, no more equal neighbours than the CPU, second differences within 2x of the same pattern at the origin |
| GPU tiled vs GPU whole bit-equal | yes: rule-12 `TiledWhole` (3 x 3 odd tiles) and an own 4-tile split for all 30 settings |
| 4096 request in 2048 tiles, GPU forced, no seam | yes: `tiled::evaluate` forced, 4 tiles, 4 GPU jobs (strict); 32 px strips across both seams equal a direct GPU run bit for bit and the CPU within tolerance; the step across the seam is not above the neighbouring steps. About 2.3 s on lavapipe |
| Stale-kernel check covers the node | rule-12 `Stale` passes; `stale_kernel_is_refused`: a node with a raised `impl_version` makes `try_attach` return `AttachError::Stale` and the kernel is not attached; the kernel spec names `basic.noise`, which `cargo xtask ci` reads to select the kernel in the quick tier |
| Every speed figure in the kernel docs marked as an estimate | yes (module docs of `noise.rs`, "Speed (estimates)") |

Tolerance target of plan 2.10 for noise: **2e-5 of the scale confirmed** (GpuTol::SMOOTH), with
the warp limit above.

## Measured speeds (estimates: lavapipe, 2 threads, shared machine; 1024 x 1024 px at 16 m)

| Setting | lavapipe ns/px | CPU ns/px (engine, 2 threads, test build) |
|---|---:|---:|
| defaults (gradient, 8 octaves) | 69 | 91 |
| value | 61 | 21 |
| simplex | 94 | 161 |
| 16 octaves | 117 | 219 |
| cellular | 58 | 22 |
| fBm + warp 1000 m | 136 | 186 |
| 4096 px in 2048 tiles (ridged, warp 500 m) | about 140 | - |

No hardware GPU was available; these say nothing about GPU speed.

## Deviations from the plan, and why

- The kernel reads the node's parameters itself (`Settings::from_params`, a copy of
  `NoiseSettings::from_params` of pack basic): the kernel crate must not depend on a pack
  (normal dependencies). Unit tests compare the settings and the constants (`SALT`,
  `WARP_SALT`, `WARP_OCTAVES`, `MAX_OCTAVES`, `CELL_F2_SCALE`, `impl_version`) with the pack.
  If N01 changes the node, these tests fail and the kernel must follow (raise both versions).
- The unsupported-settings list lives in the module docs of `noise.rs` (the kernel's docs page)
  and here, not in `docs/nodes/basic.md` (owned by N01). N01 may want to add one line there:
  "Strong warps on short periods run on the CPU when the GPU is on."
- Float constants (DIR2, G2, the scales, CELL_F2_SCALE, SALT_Y) go to the GPU as bits from the
  Rust constants instead of WGSL literals, so no decimal literal can round differently.

## Contract change requests

None. Kernel-side contract (part B) used as is.

## Edits outside the owned files

- `crates/terrane-gpu-kernels/src/lib.rs` (E0a), test `attach_runs` only: it asserted that
  `attach` attaches nothing (M0 stubs), which is false once a kernel exists. It now asserts no
  problems without node information and that every attached kernel is refused, with a reason,
  against an empty node registry. Test-only edit, 8 lines.
- Disk: deleted `target*/debug/incremental` (only 3.5 GB were free at the start).

## Known issues

- Only lavapipe was tested. A hardware GPU fuses multiply-adds differently; the warp limit has a
  3x margin over the errors measured here, and the error without warp is about 80x inside the
  tolerance.
- The warp limit is relative to the amplitude; the tolerance is relative to the world height
  range. A Noise node with an amplitude more than about six times the world height range and a
  warp near the limit could exceed 2e-5 of the range (still far below a visible difference).
- `WgpuExecutor::status().bench_report` and the calibration are GP2/GP6 matters; until a
  calibration exists, Auto sends jobs of 512 x 512 px or more to the GPU (static rule).

## Test command

```sh
tools/agent-env.sh GP3 gpu -- cargo test -p terrane-gpu-kernels -- --test-threads=1          # lib 8, noise_parity 6 (about 5 s)
TERRANE_TIER=full tools/agent-env.sh GP3 gpu -- cargo test -p terrane-gpu-kernels --test noise_parity rule_12 -- --test-threads=1 --nocapture
tools/agent-env.sh GP3 gpu -- cargo test -p terrane-gpu-kernels --test noise_parity -- --ignored --test-threads=1 --nocapture   # speed table, warp calibration
tools/agent-env.sh GP3 gpu -- cargo clippy -p terrane-gpu-kernels --all-targets -- -D warnings
```
