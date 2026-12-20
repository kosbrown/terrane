# Handoff GP4a: GPU kernel blur

Status: done (one definition-of-done item met only in its nearest form, see below).
Commit: "M2 GP4a: GPU kernel blur".

## What was built

The GPU kernel of `basic.blur` (pack basic, N01), attached by `terrane_gpu_kernels::attach`.

- `crates/terrane-gpu-kernels/shaders/blur.wgsl`: two entries, `horizontal` and `vertical`,
  joined after the shared `COMMON`. Each output is `acc = w[0] * x[0]`, then
  `acc += w[i] * (x[-i] + x[+i])` for `i = 1..=radius`: the CPU's order from the `ops::blur`
  docs. Horizontal pass over the output columns and the output rows grown by the radius, then
  the vertical pass over the output. Indices are clamped to the source field, so edge pixels
  repeat exactly like the CPU. No transcendental function; the taps come from the host.
- `crates/terrane-gpu-kernels/src/blur.rs`:
  ```rust
  pub static BLUR_KSPEC: GpuKernelSpec   // "basic.blur", for impl_version 1, kernel_version 1,
                                         // output `height`, HeightRange, GpuTol::SMOOTH,
                                         // min_px MIN_PX_FILTER (1024), scratch_layers 1
  pub struct BlurKernel;  pub static BLUR_KERNEL: BlurKernel;      // GpuKernel
  pub fn radius_m(&Params) -> Option<f64>                          // the node's check
  pub fn uniforms(src: &Region, out: &Region, radius) -> Result<[u8; 32], GpuError>
  pub fn tap_words(&GaussTaps) -> Vec<u32>                         // f32 bits of gauss_taps
  pub fn render(gx: &mut dyn GpuCtx, src: &Field, out: Region, sigma_m) -> Result<Field, GpuError>
  pub const BLUR_WGSL, ENTRY_H, ENTRY_V, PROGRAM_H, PROGRAM_V, UNIFORM_BYTES
  ```
  `render` uploads the tap table of `ops::blur::gauss_taps(sigma / px)` (E2's one table) as
  words, the source (channel 0 only; a multi-channel input is reduced on the host through
  `GpuCtx::cpu`), allocates the middle and output buffers, runs two `dispatch_rows` and reads
  back the output region.
- `crates/terrane-gpu-kernels/tests/blur_parity.rs` (dev-depends on pack basic only):
  `rule_12`, `impulse_response_on_the_gpu`, `render_matches_the_cpu`,
  `every_radius_through_the_engine`, `gpu_tiles_equal_gpu_whole`,
  `a_4096_tiled_build_of_noise_and_blur`, `stale_kernel_is_refused`; by hand (`--ignored`):
  `speed_table`.

`supports()` is false only for a radius the CPU refuses (negative, NaN, infinite). Colour
fields: the node blurs channel 0 only, and so does the kernel; only one channel goes to the GPU,
so a colour input never needs more buffer than a height. Jobs too large for the binding limit
are kept on the CPU by the planner's buffer check (A2.3 #11).

## How to use it

Nothing to do: `terrane_gpu_kernels::attach(&mut GpuRegistry::for_nodes(&reg))` attaches it with
the others (CLI and app already call it). With policy GPU preferred, or Auto and jobs of at least
1024 x 1024 px, a Blur node runs on the GPU. `render` can be used directly inside a GPU job.

## Definition of done (measured on lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Rule 12 on lavapipe in strict mode within 2e-5 of the scale | all 10 checks pass in the quick tier (256 px, 2 parameter sets) and the full tier (512 px, 4 sets). Parity: **max 0, bit-equal** in every set |
| GPU tiled against GPU whole within the bound of rule 3 | rule-12 `TiledWhole` (3 x 3 odd tiles): difference 0; own 4-tile split at 3 radii: bit-equal |
| E2's impulse-response test on the GPU path | `impulse_response_on_the_gpu`: E2's test word for word, with `render` on the device; passes, and equals the CPU within 1e-8 |
| 4096 tiled build of noise and blur, GPU forced, agrees with the CPU at tolerance, both manifests complete | **nearest form only** (see deviations): 4096 px request, 2048 px tiles forced, both kernels strict on the GPU (20 GPU jobs, no notice) against the CPU: max difference 3e-8 of the span. Each result written to a tile store (16 tiles, lossless), manifest marked complete, reopened: complete, valid, every tile present, read back equal |

More: radii 0 to 64 px, sources that cover the halo, that do not (edges repeat) and that are
offset, and a 4-channel input: all **bit-equal** to `ops::blur::gaussian` on lavapipe. Through
the engine (noise on the CPU, blur on the GPU) at radii 0-1000 m: bit-equal. Tolerance target of
plan 2.10 for filters: **2e-5 of the scale confirmed** (GpuTol::SMOOTH); a hardware GPU that
fuses multiply-adds will not be bit-equal but stays far inside it (the sums are convex
combinations).

## Measured speeds (estimates: lavapipe, 2 threads, shared 4-core machine, 1024 x 1024 px)

| Sigma | lavapipe ns/px | CPU ns/px (`ops::blur`, 4 threads, test build) |
|---|---:|---:|
| 4 px | 56 | 5 |
| 16 px | 172 | 7 |
| 64 px | 709 | 22 |

4096 px noise + blur in 2048 tiles: about 2.1 s with both kernels on lavapipe, 1.3 s on the CPU.
lavapipe runs the shader on the same CPU cores; these numbers say nothing about GPU speed. The
kernel reads every tap from the storage buffer (no workgroup cache); on a hardware GPU a tiled
shared-memory version may be faster. That is a later optimisation (needs a kernel_version raise).

## Deviations from the plan, and why

- **"4096 tiled build ... both manifests are complete"**: the build driver (`terrane build`,
  B4) is M3 and `crates/terrane-cli/src/cmd/build.rs` is still a stub, so there is no build and
  no build manifest (policy, adapter, backend per node) yet. The test does the build's tiled
  evaluation (`tiled::evaluate`, forced tiles) and writes the result into B1's tile store with
  its manifest. When B4 lands, B4 or Q2 should run the same graph through `terrane build
  --compute gpu` and `--compute cpu` and check the build manifests; the test is the template.
- The kernel checks the radius itself (`radius_m`, a copy of the node's check): the kernel crate
  must not depend on a pack. A unit test compares both on edge values, and `impl_version`.
- Speed table rows in the module docs of `blur.rs` are marked as estimates.

## Contract change requests

None. Kernel-side contract (part B) used as is (a Halo kernel with a scratch layer and two
programs in one job).

## Edits outside the owned files

None. Disk: deleted `target-gpu/debug/incremental` (only 3.0 GB were free at the start; 3.7 GB
after; nothing else may be deleted under the rules, so the lead may want to free space).

## Known issues

- Only lavapipe was tested; no hardware GPU here.
- The machine had less than 10 GB free disk the whole time (see above).
- The kernel is naive (global-memory taps); slower than the CPU on lavapipe, as expected.

## Test command

```sh
tools/agent-env.sh GP4a gpu -- cargo test -p terrane-gpu-kernels -- --test-threads=1          # lib 14, blur_parity 7, noise_parity 6
TERRANE_TIER=full tools/agent-env.sh GP4a gpu -- cargo test -p terrane-gpu-kernels --test blur_parity rule_12 -- --test-threads=1 --nocapture
tools/agent-env.sh GP4a gpu -- cargo test -p terrane-gpu-kernels --test blur_parity speed_table -- --ignored --test-threads=1 --nocapture
tools/agent-env.sh GP4a gpu -- cargo clippy -p terrane-gpu-kernels --all-targets -- -D warnings
```
