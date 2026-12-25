# Handoff GP8: GPU light bake and sun shadow

Status: done (M5). Commit: "M5 GP8: GPU light bake and sun shadow".

## What was built

Two GPU kernels, attached by `terrane_gpu_kernels::attach` with the others. The CPU paths
(`terrane_light::sun_sweep`, L1, and `terrane_light::bake`, L2) stay the bit-exact reference.
Both kernels are far-field kernels: plan 2.10 sets their tolerance to the far-field bound 4/255,
and the difference is reported below.

### Sun Shadow (`datamaps.sun_shadow`)

- `crates/terrane-gpu-kernels/shaders/sun_shadow.wgsl`, `src/sun_shadow.rs`.
- The CPU runs a sequential sweep (a windowed running maximum along each row of a sun-aligned
  lattice). The GPU uses a different method: **every lattice sample marches toward the sun on
  its own** and reads the `window` samples up-sun of it. It keeps the largest shadow height of
  each limb of the sun disc. That is the value that the CPU's running maximum holds at that
  sample. Blocks of 8 samples are skipped with a bound from level 4 of the max pyramid
  (`terrane_light::pyramid::MaxPyramid`, built on the host) when they cannot raise either
  limb's maximum (Tevs, Ihrke and Seidel, "Maximum mipmaps for fast, accurate, and scalable
  dynamic height field rendering", I3D 2008).
- Beyond the window, the coarse sweep of the whole-world context field seeds the march at its
  up-sun end (the "halo border"), as on the CPU. `CoarseShadow::compute` runs on the host in
  the evaluation pool (`GpuCtx::cpu`). Only the part of the coarse seed field that the job can
  read goes to the GPU (`seed_part`). The whole context field of a far-away job can be larger
  than a storage binding (4506 x 4506 x 2 channels at the far corner of a 256K grid).
- Positions are world-anchored: the host writes exact products of every 64th lattice index and
  world pixel (integer plus f32 fraction). The shader adds at most 63 steps in f32. Thus tiles
  give the same bits as the whole image (rule 3b on the GPU path).
- The output is cut into bands of rows **and columns**, so the bounding lattice of each band
  stays at or below 2^24 samples. With a diagonal sun, the lattice of one row grows with the
  square of its width.
- The `light` output (`lit * max(0, n . s)`, Horn normal) is computed on the host from the GPU's
  lit fraction with the node's arithmetic.
- Public: `SUN_SHADOW_KSPEC`, `SUN_SHADOW_KERNEL`, `SHADOW_TOL` (4/255 max and RMS, at most
  `SHADOW_OUTLIER_FRACTION` = 1e-3 of the pixels above it), `sun_lit(gx, height, out, coarse,
  params)` (= `sun_shadow(..)` within `SHADOW_TOL`), `direct_light`, `Settings`, `sun_of`,
  `shadow_params`, `shadow_halo_px`, and the layout types (`Lattice`, `PosTable`, `Uniforms`,
  `Band`, `bands`).

### Light Bake (`render.light_bake`)

- `crates/terrane-gpu-kernels/shaders/bake.wgsl` (two shaders in one file, cut at a marker
  line), `src/bake.rs`.
- **Sky visibility and bent normal** on the horizon kernel of GP5: the far pass, blur and
  upsampling of `shaders/horizon.wgsl` are unchanged. Part 1 of `bake.wgsl` replaces GP5's near
  pass with one that also sums the bent normal, then blurs and upsamples it like the visibility
  (Landis, "Production-ready global illumination", SIGGRAPH 2002 course 16). `cos` and `sin` of
  the bent angle come from half-angle identities, so only `sqrt` is used (rule B4.2).
- **Direct light** uses the sun march above (`sun_lit`) with the bake's window and the coarse
  sweep of the context field.
- **One bounce** (and two): part 2 of `bake.wgsl` is the gather of `terrane_light::bake`. Along 16
  fixed azimuths the band of sky that each raised horizon hides sees the radiance of the
  terrain at that step (Mayaux, "Horizon-based indirect lighting", GPU Zen 2018; Jimenez et al.,
  "Practical real-time strategies for accurate indirect occlusion", 2016). Below
  `Quality::Final` it runs on every second world pixel, followed by depth-aware upsampling.
- **On the host** (evaluation pool): Horn normals, direct and sky radiance
  (`albedo / pi * E`, the sky table's irradiance around the bent normal), the reflection of the
  bounce irradiance, and `combined = direct + sky + bounce` as one f32 sum per channel in the
  CPU's order. Thus **the passes sum to `combined` exactly** on the GPU path.
- Public: `LIGHT_BAKE_KSPEC`, `LIGHT_BAKE_KERNEL`, `BAKE_TOL` (= `SHADOW_TOL`),
  `bake_gpu(gx, inputs, out, settings)` (= `bake(..)` within `BAKE_TOL`), `scan_ao_bent`,
  `gather_irradiance`, `Settings` (the node's rules; a test checks equality with pack render).
- Every setting of the nodes is ported: all qualities, bounces off / one / two, any albedo,
  coarse heights and coarse shadow, holes of no data, sun from direction or from time.
  `supports()` is false only for settings that the CPU refuses.

### Self-test and bench

Both kernels are attached, so `terrane gpu selftest` and `terrane gpu bench` test and time them
with all other kernels. The "Auto after benchmark" calibration (GP2) keeps a kernel on the CPU
where it is slower, the same as the first set. Results on lavapipe (`--gpu-allow-software`):

```
datamaps.sun_shadow@1   passed   max 1.750e-2 rms 7.672e-5  (within tolerance)
render.light_bake@1     passed   max 1.114e-3 rms 1.357e-5  (within tolerance)
6 kernels, 0 failed
```

`terrane gpu bench --quick` times both at 1024 px (see "Speed").

## How to use it

Nothing to do. With "GPU preferred", or Auto after a benchmark that shows a gain, Sun Shadow
and Light Bake run on the GPU. A job that the kernel cannot run (world indices outside
`+-2^30`, buffers larger than the adapter allows) returns `Unsupported`, and the node falls back
to the CPU with one notice.

## Definition of done (lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Rule 12 on lavapipe in strict mode within 4/255 | **Pass**, all ten checks, quick tier and **full tier** (`TERRANE_TIER=full`, 4 parameter sets) for both kernels. Sun Shadow `mask` max 1.0e-3 (set 2), rms 1.0e-5, 0 outliers; far corner pass. Light Bake: `combined` max 2.9e-5, `shadow` max 1.0e-3, `ao` and `normal` 0, 0 outliers; far corner pass. Tiles against whole 0. Cancel 13.5 ms / 27.4 ms (gate 1 s). |
| Rule 3b on lavapipe in strict mode | **Pass**, `coarse_path_tiles_on_the_gpu` of both test files (context request/4 and /16, halo cap 32 and 512, 3 x 3 tiles at odd offsets): GPU tiles against GPU whole **max 0** for both kernels. GPU against CPU: Sun Shadow max 2.3e-4, Light Bake max 2.5e-6. |
| Passes sum to combined | **Pass**, `passes_sum_to_combined`: `combined == direct + sky + bounce` bit for bit on the GPU path, bounces off, one and two. |
| Wall shadow length within 1 px on the GPU path | **Pass**, Sun Shadow (`sun_lit`, unlimited window and the node's window) and Light Bake (`shadow` pass): a 30 m wall, elevations 10, 20, 35, 60 degrees (85.07, 41.21, 21.42, 8.66 px), within 1 px on every row. |
| Difference reported | See the next section. |

## Difference to the CPU (reported)

`march_matches_the_cpu` (direct `sun_lit` against `sun_shadow`):

| Case | max | rms | outliers | bit-equal |
|---|---|---|---|---|
| soft, south-west, node window | 1.51e-3 | 2.3e-5 | 0 | 7941 / 8051 |
| hard edges, north | 0 | 0 | 0 | all |
| wide disc, east, coarse seed x4 | 2.1e-6 | 1.6e-7 | 0 | 4315 / 5184 |
| coarse seed x16, holes | 9.7e-4 | 2.8e-5 | 0 | 4071 / 4544 |
| low sun under the horizon limb | 4.1e-5 | 1.0e-6 | 0 | 3752 / 4096 |
| whole field, unlimited window | 1.07e-3 | 1.8e-5 | 0 | 15380 / 16500 |
| far corner of a 256K grid | 3.38e-3 | 6.6e-5 | 0 | 3828 / 4096 |
| wide output in column blocks (6000 x 300, sun at 45 degrees) | 4.9e-3 | 3.2e-5 | 0 | 1763440 / 1800000 |

Worst: 4.9e-3 (1.25 / 255), 0 outliers in 1.85 M values. The self-test probe has 1 pixel above
4/255 (max 1.75e-2), which is within the outlier fraction. The cause is a sample whose height is
within f32 rounding of a limb's shadow height (the CPU uses f64), so a hard edge falls on the
other side.

`bake_matches_the_cpu` (direct `bake_gpu` against `bake`, max per pass):

| Case | combined | direct | sky | bounce | shadow | ao | normal |
|---|---|---|---|---|---|---|---|
| Preview, one bounce | 4.8e-6 | 4.8e-6 | 1.9e-9 | 1.8e-7 | 9.6e-4 | 0 | 0 |
| Final, two bounces, albedo, coarse x4 | 5.0e-5 | 5.0e-5 | 3.7e-9 | 1.4e-6 | 5.4e-4 | 0 | 0 |
| Draft, no bounce, coarse x16, holes | 6.2e-5 | 6.2e-5 | 1.9e-9 | 0 | 9.7e-4 | 1.2e-7 | 0 |
| low sun, albedo | 2.2e-8 | 1.1e-8 | 1.4e-9 | 1.9e-8 | 1.9e-7 | 0 | 0 |
| far corner of a 256K grid | 1.4e-5 | 1.3e-5 | 1.4e-9 | 5.0e-7 | 3.4e-3 | 0 | 0 |

No data (holes) is no data on both paths at the same pixels.

## Speed and memory

Lavapipe runs on the same 4 CPU cores, so these figures do not show GPU speed.
`terrane gpu bench --quick` at 1024 px (ns per pixel, GPU / CPU):

| Kernel | lavapipe | CPU | ratio |
|---|---|---|---|
| Sun Shadow | 1658 | 217 | 0.13x |
| Light Bake (Preview, one bounce) | 5820 | 5933 | 1.00x |
| (GP5 Occlusion, for comparison) | 2594 | 1942 | 0.75x (5.31x / 2.32x on the user's two real GPUs) |

The sun march does up to `window` (252) bilinear reads per sample where the CPU sweep does a
few operations per sample, so its gain on a real GPU is less certain than that of the horizon
scan. The calibration of "Auto after benchmark" decides per adapter, and a slower kernel stays
on the CPU. The user's next real-GPU benchmark will show the figures.

Memory: Sun Shadow uses the heights, the max pyramid level 4, the seed part, one band lattice
(at most 2^24 f32 = 64 MiB, normally about twice the pixels of the output) and the output
(`scratch_layers` 3). Light Bake uses GP5's buffers with the bent-normal tail (3 + 3 more
channels per raw sample), the bent normal output (RGBA), the gather lattice and the radiance
(`scratch_layers` 12).

## Deviations from the plan

- Sun Shadow uses a per-sample march, not the CPU sweep (the plan asks for this). The tolerance
  is the far-field bound 4/255 with an outlier fraction of 1e-3 for hard edges at f32
  rounding.
- The pointwise work of the bake (normals, light sums, reflection) runs on the host in the
  evaluation pool. It is cheap, and it keeps `combined` the exact sum of the passes.

## Known issues

- On lavapipe the longest single dispatch of Sun Shadow at 1024 px is 172 ms (bench note "the
  desktop may stutter"). The lattice pass is one dispatch per band, sliced in rows by
  `dispatch_rows`. On a real GPU it is much shorter. If the user's benchmark shows long
  dispatches, make the bands smaller.
- The speed on a real GPU is not measured (no GPU on this machine).

## Files touched outside ownsFiles

- `crates/terrane-gpu-kernels/src/horizon.rs` (GP5): `channel0`, `coord`, `Prepared` and
  `prepare` are now `pub(crate)` so that the bake reuses GP5's host set-up. No change in
  behaviour.
- `crates/terrane-gpu-kernels/src/lib.rs`: module docs (sun_shadow and bake are no longer
  stubs).

## Test command

```
tools/agent-env.sh GP8 gpu -- cargo test -j 2 -p terrane-gpu-kernels --lib
tools/agent-env.sh GP8 gpu -- cargo test -j 2 -p terrane-gpu-kernels --test sun_shadow_parity --test bake_parity -- --test-threads=1
TERRANE_TIER=full tools/agent-env.sh GP8 gpu -- cargo test -j 2 -p terrane-gpu-kernels --test sun_shadow_parity --test bake_parity -- --test-threads=1 rule_12
```

Results: lib 47 passed; sun_shadow_parity 7 passed (1 ignored by hand: `speed_table`);
bake_parity 6 passed (1 ignored: `speed_table`); full-tier rule 12 passed for both. Clippy
`-D warnings` and rustfmt clean for the crate.

## Names proposed

None. GP8 adds no user-visible names.
