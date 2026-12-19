# Handoff GP4b: GPU kernel thermal erosion tile phase

Status: done. Commit: "M2 GP4b: GPU kernel thermal tile phase".

## What was built

The GPU kernel of `erosion.thermal_erosion` (pack erosion, N11), tile phase only, attached by
`terrane_gpu_kernels::attach`. `prepare` stays on the CPU (structure rule, plan 2.10).

- `crates/terrane-gpu-kernels/shaders/thermal.wgsl`: the two-layer integer kernel of
  `talus.rs` on 32-bit words (quanta of 1/65536 m, relative to an offset per window). Entries
  `weather` (bedrock to debris), `flux` (debris flux over the 8 neighbours, removal mask) and
  `finish` (surface change and debris in metres, f32 bits). The flux of an edge is computed by
  sender and receiver from the same integers with multiplications only, so no driver can fuse
  them differently: **mass is exact in quanta on the GPU too** (outside removal areas). Ping-pong
  state buffers; 8 storage buffers bound per dispatch.
- `crates/terrane-gpu-kernels/src/thermal.rs`:
  ```rust
  pub static THERMAL_KSPEC: GpuKernelSpec  // "erosion.thermal_erosion", for impl_version 2, kernel_version 1,
                                           // outputs height, debris (HeightRange), wear, soil_flow, masks (One),
                                           // THERMAL_TOL, min_px 1024, scratch_layers 8
  pub struct ThermalKernel; pub static THERMAL_KERNEL: ThermalKernel;
  pub const THERMAL_TOL: GpuTol            // 1e-3 max, 1e-4 rms, 1e-4 outlier fraction (plan 2.10)
  pub struct Cfg, enum Mode, struct Settings; pub fn settings(&Params) -> Result<Settings, NodeError>
  pub struct Window<'a> { w, h, px, area, removal }
  pub fn relax(gx, &Window, &Cfg, bed, deb, steps) -> Result<(Vec<f32>, Vec<f32>), GpuError>   // dh, debris (m)
  pub fn relax_layers(gx, &Window, &Cfg, bed, deb, steps) -> Result<(Vec<i64>, Vec<i64>), GpuError>
  pub fn table(&Cfg, px) -> [u32; 27]; pub fn uniforms(w, h, flags) -> [u8; 16]
  pub fn to_q, layers_from_surface, local_levels, detail_path
  pub const THERMAL_WGSL, ENTRY_*, PROGRAM_*, BATCH (4), Q, MAX_SPAN_Q (2^30), LEVELS, D8
  ```
  `eval` mirrors the node's tile phase: host set-up of each pyramid level (1/4, 1/2, full,
  `align_px` 4) with the same `terrane_core` operations as the node, in the evaluation pool
  (`gx.cpu`); the steps on the GPU in batches of 4 with a checkpoint after each batch; outputs
  made on the host from the results like the CPU. It reads the `prepare` state by name
  (`ctx.global_field("delta" | "debris" | "wear" | "soil")`).
- `crates/terrane-gpu-kernels/tests/thermal_parity.rs` (dev-depends on pack erosion only, plus
  the testkits): `rule_12`, `talus_cone_on_the_gpu`, `layers_match_the_cpu_kernel`,
  `node_matches_the_cpu`, `coarse_path_one_refine_level`, `cancel_between_batches`,
  `self_test_probe_runs_the_shader`, `tolerance_is_the_plan_target`; by hand `speed_table`.

Every mode is ported: Talus, Collapse, anisotropy and direction, area and removal masks,
`erode_bedrock = false`, debris input. `supports()` is false only for `talus_detail = 0`, for
refine levels that are not the final one (no detail steps there) and for params the CPU refuses.

## How to use it

Nothing to do: `terrane_gpu_kernels::attach` attaches it with the others. With "GPU preferred",
or Auto and jobs of at least 1024 x 1024 px, the tile phase of Thermal Erosion runs on the GPU
on rungs finer than S. **Rungs at or below S do not use the kernel** (written in the module docs
of `thermal.rs`, the kernel's docs page, and in `docs/nodes/erosion.md`): there the result is
`input + change` with no detail step; a final rung at or below S that is planned on the GPU is
computed by the kernel on the host, bit-equal to the CPU.

## Definition of done (lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Rule 12 on lavapipe in strict mode, 1e-3 max / 1e-4 RMS of the scale, outlier fraction 1e-4 in Collapse mode | all 10 checks pass, quick tier (256 px, 2 sets) and full tier (128 px, 4 sets, two of them Collapse). Worst: height max 2.4e-4 m (6e-8 of the 4096 m range), RMS 1.2e-5 m, **0 outliers** |
| Mass within 1e-5 relative | GPU kernel: **exact in quanta** without removal (`layers_match_the_cpu_kernel`, `talus_cone_on_the_gpu`); with removal the removed amount equals the CPU's within 1e-5 relative. Node output sums: relative difference at most 1.4e-9 (`node_matches_the_cpu`, 10 cases) |
| Talus-cone analytic test on the GPU path | passes: 41 x 41 cone, 1500 steps, mass exact, max slope 0.588 for a talus of 0.577 (within 0.8-1.05x); the result equals the CPU kernel to the quantum |
| Rule 3b on the GPU path through one refine level | `coarse_path_one_refine_level`: context request/4, halo cap 32, 3 x 3 GPU tiles at odd cuts against the GPU whole: **bit-equal** for every output (detail 1 and 4), and within tolerance of the CPU |
| Cancel between batches | `cancel_between_batches`: a 5000-step run on 384 px stops 0.3 ms after the cancel (`GpuError::Cancelled`), device usable afterwards; rule-12 Cancel: 1.7 ms (gate 1 s) |
| Docs page says rungs at or below S do not use the kernel | yes (module docs of `thermal.rs`; one line in `docs/nodes/erosion.md`) |
| Requests to GP0 closed | no request file was needed (part B used as it is); the one additive change is in the node contract (row 12) and recorded in both change logs |

Other measurements: `node_matches_the_cpu` (S 128 and S 32, i.e. 4x and 16x above S; Talus,
Collapse + anisotropy, masks + removal, no bedrock + debris input, 16 detail steps): worst max
6e-8 of the range for heights, 1.2e-5 for the masks, no outlier. `self_test_probe_runs_the_shader`:
GP2's probe passes (max 3e-8) and every probe job did GPU work.

GPU contract part B: **not frozen**. Plan 2.10 freezes it when GP4b *and* GP5 (first far-field
kernel, M3) have merged; GP5 has not. Recorded in the change log of `docs/gpu-contract.md`.

## Measured speeds (estimates: lavapipe, 2 threads, shared 4-core machine)

1024 x 1024 px at 4 m, 16x above S, `prepare` cached, input and host set-up included:

| Detail steps | lavapipe ns/px | CPU ns/px (2 threads) |
|---|---:|---:|
| 4 | about 800 | about 800 |
| 16 | about 2900 | about 3100 |

lavapipe runs on the same CPU cores; this says nothing about GPU speed.

## Deviations from the plan, and why

- **"Parent delta from ctx.parent"**: N11's tile phase does not read `ctx.parent` (its handoff
  explains why: the parent has no halo); the CPU is the reference, so the kernel follows the
  CPU and samples the `prepare` state on each level instead.
- **The pyramid set-up runs on the host**, only the steps on the GPU: the set-up is the same
  `terrane_core` resampling as the node (bit-equal inputs to the steps), and it is cheap next to
  the steps. One upload and two readbacks per level.
- **The kernel produces `masks` too**: the engine plans a node with *all* outputs wanted, so a
  kernel without `masks` never ran (`OutputNotCovered`). The mask set is made on the host.
- A window whose heights span more than 16384 m does not fit 32-bit words: the kernel returns
  `Unsupported` (one notice, CPU fallback). Not reachable with the default height range.

## Contract changes (additive)

- Node contract row 12 (`docs/node-contract.md`): `SimState::field(&self, id) -> Option<&Field>`
  (default `None`), `GlobalState::field`, `EvalCtx::global_field`. A kernel lives in another crate
  and cannot name the pack's state type; this is "state from prepare" of the plan. Files
  `crates/terrane-core/src/node.rs`, `ctx.rs` (with tests).
- `docs/gpu-contract.md` B2: notes on reading the state by name and on "every output"; change
  log entry. No change to `GpuKernel`, `GpuCtx`, `GpuKernelSpec`.

## Edits outside the owned files (all small, recorded here)

- **Bug fix in N11's CPU kernel** (`crates/packs/terrane-pack-erosion/src/talus.rs`, one line +
  docs + regression test `weathering_stops_under_debris`): weathering measured the excess on the
  *surface*, which weathering never changes, so buried rock kept turning into debris every step
  and the debris layer grew without limit. With a removal mask (rule 12's random set 2:
  Collapse, removal 0.19, 1503 steps) the CPU result sank to **-9.3e9 m**. The excess is now
  measured on the bedrock. Thermal Erosion and Talus Apron `impl_version` raised to **2**
  (`thermal.rs` of the pack); the kernel is for impl_version 2. The pack's tests (28 unit and
  conformance, fixture, nodes) pass after the change. One sentence added to
  `docs/nodes/erosion.md` (rock under debris is protected; the GPU line).
- `crates/packs/terrane-pack-erosion/src/thermal.rs`: `SimState::field` for `ThermalState`
  (`in_s`, `delta`, `debris`, `wear`, `soil`) and the two `impl_version: 2` lines.
- `crates/terrane-testkit-gpu/src/parity.rs` (GP1c), two fixes found by the first Global kernel:
  rule 12 compares only field outputs (a `Masks` output made "not a field" failures), and for a
  Global node it accepts the CPU tag of `prepare` next to the GPU tag of the tile phase.
- `crates/terrane-gpu/src/selftest.rs` (GP2), two fixes: a mask-set output is skipped in the
  comparison (it made the self-test **fail** the kernel on every machine), and a Global node's
  probe runs `prepare` on a 4x coarser grid (`PROBE_PREPARE_RATIO`), so the probe is a refine
  level and really runs the shader (before, the probe was at S: no GPU work, nothing tested).
- Disk: deleted `target*/{debug,release}/incremental` twice (3.5 GB free at the start, 1.1 GB at
  the lowest); nothing else may be deleted under the rules. The lead should free space.

## Known issues

- Only lavapipe was tested; no hardware GPU here. f32 products on another driver can move a
  flux by one quantum (15 um); the tolerance is about 6 orders of magnitude wider.
- The probe of the self-test runs at the default parameters only.
- The mass-change statistic (`mass_change_m3`) of the CPU tile phase is not set by the kernel
  (it lives in the state as an integer; only fields are exposed by name).
- Talus Apron could use the same kernel (same `talus::run`, Talus mode) with a second
  `GpuKernelSpec`; not done (not in the scope of GP4b).

## Test command

```sh
tools/agent-env.sh GP4b gpu -- cargo test -p terrane-gpu-kernels -- --test-threads=1          # lib 19, blur 7, noise 6, thermal 8
TERRANE_TIER=full tools/agent-env.sh GP4b gpu -- cargo test -p terrane-gpu-kernels --test thermal_parity rule_12 -- --test-threads=1 --nocapture
tools/agent-env.sh GP4b gpu -- cargo test -p terrane-gpu-kernels --test thermal_parity speed_table -- --ignored --test-threads=1 --nocapture
tools/agent-env.sh GP4b gpu -- cargo test -p terrane-gpu -p terrane-testkit-gpu -- --test-threads=1
tools/agent-env.sh GP4b headless -- cargo test -p terrane-pack-erosion                        # about 8 min
tools/agent-env.sh GP4b gpu -- cargo clippy -p terrane-gpu -p terrane-gpu-kernels -p terrane-testkit-gpu --all-targets -- -D warnings
tools/agent-env.sh GP4b headless -- cargo clippy -p terrane-core -p terrane-pack-erosion --all-targets -- -D warnings
```
