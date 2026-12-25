# GPU contract

Owner: GP0. Plan section 2.10 is the source; this document lists every type and rule of the GPU
hook as it is in the code (`crates/terrane-core/src/gpu/`, `crates/terrane-core/src/eval/backend.rs`).

The contract has two parts that freeze at different times:

| Part | Status | Freezes |
|---|---|---|
| **A. Engine side** | **FROZEN** (E1b, with the node contract) | Frozen. Only additive changes from now on, through I0. |
| **B. Kernel side** | **FROZEN** (GP5, with GP4b) | Frozen. The first kernel of a Global node (GP4b) and the first far-field kernel (GP5) ran with it unchanged. Only additive changes from now on, through I0. |

Nothing here needs wgpu: `terrane-core`, `terrane-light`, `terrane-gpu-kernels` and every pack build
without it (checked by `cargo xtask ci` with `cargo tree -e normal`). `Node` and `NodeSpec` do not
change for the GPU. No pack uses these types.

---

## A. Engine side (frozen in E1b)

### A1. Setup and policy (`gpu::types`)

- `enum ComputePolicy { Auto, CpuOnly, GpuPreferred }` (default `Auto`). `ComputePolicy::parse("auto"|"cpu"|"gpu")`
  for `--compute`. `ComputePolicy::after_benchmark(has_report)` maps the build-profile value
  "Auto after benchmark" (decision 13) to `Auto` when a `terrane gpu bench` report is stored for
  this adapter and driver, else `CpuOnly`.
- `struct GpuSetup { executor: Arc<dyn GpuExecutor>, kernels: Arc<GpuRegistry>, policy: ComputePolicy,
  cost: Arc<dyn CostModel>, strict: bool, session: Arc<GpuSession> }`. `GpuSetup::new(executor, kernels,
  policy, cost)` reads `strict` from `TERRANE_GPU_STRICT` and makes a fresh session;
  `with_strict(bool)` overrides it (tests must not set environment variables).
- `EvalOpts.compute: Option<GpuSetup>` (E1 adds the field). `None` means CPU, exactly as without
  the GPU feature.
- Strict mode: `STRICT_ENV = "TERRANE_GPU_STRICT"`, `parse_strict(Option<&str>)` (`1`, `true`,
  `yes`), `strict_from_env()`.

### A2. Backend choice in the planning step (`eval::backend`)

- `BackendSnapshot::take(setup: Option<&GpuSetup>, largest: JobSize) -> BackendSnapshot` is taken
  **once per graph edit** (preview session: all rungs and all tiles use it) or **once per build**
  (the result is written to the journal; a resume reads it and does not choose again). It freezes
  the adapter caps, the self-test result of every attached kernel and the cost model.
  `BackendSnapshot::cpu()` is the snapshot without a GPU.
- `JobSize { w, h }` is the largest job (padded tile) of the session's top rung or of the build.
- `BackendSnapshot::plan(&NodeQuery) -> BackendDecision { tag: BackendTag, cpu_reason: Option<CpuReason> }`.
- `NodeQuery { spec: &'static NodeSpec, params: &Params, quality: Quality, level: LevelInfo, wanted: &[&str],
  purpose: Purpose }`; `NodeQuery::eval(spec, params, wanted)`; `with_purpose`.
- `enum Purpose { Eval, ContextPass, Prepare }`.

**Rule A2.1 (static inputs only).** The inputs of `plan` are: the policy; the adapter and its
limits; whether a kernel is attached, its `supports()` and the wanted outputs; the self-test state;
the calibration (cost model); the largest job; and the session switch-off state (A4). They are
**not** the thread count, the size of the single request or the free memory. So the plan is the
same for every thread count and for every request size of one session, the preview never switches
backend between rungs, and a new self-test result or calibration takes effect at the next snapshot.

**Rule A2.2 (structure on the CPU).** `Purpose::Prepare` and `Purpose::ContextPass` are always CPU.
`GpuCovers::PrepareAndEval` is reserved and not used in v1.

**Rule A2.3 (checks, in this order; the first that fails gives the CPU reason).**

| # | Check | `CpuReason` |
|---|---|---|
| 1 | purpose is `Eval` | `Prepare`, `ContextPass` |
| 2 | a setup exists | `NoCompute` |
| 3 | policy is not `CpuOnly` | `Policy` |
| 4 | GPU compute is not off for the session | `SessionOff` |
| 5 | the adapter is hardware, or software is allowed | `SoftwareAdapter` |
| 6 | a kernel is attached and not stale | `NoKernel`, `StaleKernel` |
| 7 | the kernel is not switched off for the session | `KernelOff` |
| 8 | the kernel lists every wanted output | `OutputNotCovered(id)` |
| 9 | `supports(params, quality, level, caps)` (a panic counts as false) | `Unsupported` |
| 10 | the self-test passed on this adapter and driver | `SelfTestPending`, `SelfTestFailed` |
| 11 | one buffer of the largest job (widest channel count of the node's field ports) fits `max_storage_buffer_binding_size` and `max_buffer_size` | `TooLarge { bytes }` |
| 12 | `Auto` only: `cost.prefers_gpu(kspec, largest.px, bytes_up, bytes_down)` | `Cost` |

`bytes_up` = one buffer x the node's field inputs; `bytes_down` = one buffer x wanted outputs.
`CpuReason` implements `Display` with the text for the node inspector.

### A3. Backend tag in the cache key

- `enum BackendTag { Cpu, Gpu { kernel_version: u32, device: u64 } }`; text form `cpu` or
  `gpu/<kernel_version>/<device hash, 16 hex digits>`; `key_bytes()` is that text.
- `device` is `GpuCaps::device_hash()`: blake3 of adapter name, vendor, device, kind, driver and
  driver info (limits are not part of it).
- **Rule A3.1.** The tag of the decision is part of the node's cache key, and downstream keys
  include it, so results of different backends never mix. Nothing is stored under a GPU tag unless
  the GPU made it.

### A4. Attempt wrapper, fallback, switch-off and notices

- `attempt(setup, kernel, spec, backend: &mut dyn CtxBackend, reserve_bytes) -> AttemptOutcome`
  with `enum AttemptOutcome { Done, Failed(GpuNotice), Strict(GpuError), Cancelled }`.
- `run_node(snapshot, query, node, backend) -> Result<RunReport, RunError>`: plan, attempt,
  re-plan and CPU run in one call (reference flow for E1/E1d). `RunReport { decision, gpu_attempts,
  notice }`; `enum RunError { Node(NodeError), Gpu(GpuError) }`.
- `reserve_bytes(spec, kspec, region, wanted) = (field inputs + wanted + scratch_layers) x one
  buffer of the region` with the node's widest channel count.
- `GpuSession`: `switch_off_kernel`, `is_kernel_off`, `switch_off_session`, `is_session_off`,
  `device_losses`, `notices`, `take_notices`, `record_failure(type_id, label, &GpuError) -> GpuNotice`.
- `GpuNotice { type_id, label, error, text, session_off }`; text "`<label>` ran on the CPU: GPU
  `<error>`" (for example "Blur ran on the CPU: GPU out of memory").

**Rule A4.1 (attempt).** The kernel runs on the GPU lane (the calling thread of
`GpuExecutor::run`). Its outputs are held back and reach the backend only when the job returned
`Ok`, every wanted output the kernel lists was set, and every field output is finite.

**Rule A4.2 (failure).** Any `GpuError`, a panic in the kernel or executor (reported as
`Validation`), a missing wanted output (`Validation`) or a non-finite value (`NonFinite`) ends the
attempt: the outputs are discarded (`CtxBackend::discard_outputs`), the kernel is switched off for
the session, **exactly one notice** is recorded, and the request is planned again, which now gives
a CPU tag (`KernelOff`), so the node and everything after it get CPU-tagged keys. Tiles of that
node that the GPU already made in this request are not used (E1c/E1d).

**Rule A4.3 (device loss).** A lost device is created again once by the runtime. The second
`DeviceLost` of a session (`MAX_DEVICE_LOSSES = 2`) turns GPU compute off for the session; its
single notice has `session_off = true` (banner text).

**Rule A4.4 (cancel).** `GpuError::Cancelled` while the request itself is cancelled
(`CtxBackend::is_cancelled`) is `AttemptOutcome::Cancelled`: no notice, no switch-off. Any other
`Cancelled` (for example from the runtime) is a failure like the others.

**Rule A4.5 (strict mode).** With `strict = true` every failure of A4.2 is returned as
`AttemptOutcome::Strict(e)` / `RunError::Gpu(e)`: outputs discarded, no CPU run, no switch-off,
no notice. `terrane-testkit-gpu` and every forced-GPU CI build set it, and the tests assert from
the run report or the manifest that the kernel really ran on the GPU.

### A5. Context and threads

- `CtxBackend: Send` and `CtxBackend::discard_outputs()` are in the node contract (E0b).
- `GpuKernel::eval` runs on the GPU lane thread, the only evaluation thread that may block;
  `ctx.fetch`, `ctx.coarse` and `ctx.parent` are called on it (the thread that entered `eval`).
  CPU parts of a kernel go through `GpuCtx::cpu`. One lane, one job in flight in v1.

### A6. Cost model (`gpu::cost`)

- `trait CostModel: Send + Sync { fn prefers_gpu(&self, k: &GpuKernelSpec, ref_px: u64, bytes_up: u64, bytes_down: u64) -> bool; }`
  and `fn gpu_ns(&self, k, px, bytes_up, bytes_down) -> Option<f64>` (default `None`; B2, M3): the GPU
  time of a job in nanoseconds for the build time estimate.
- `StaticCost`: `ref_px >= min_px^2` (`StaticCost::qualifies`).
- `CostTable { kernels: BTreeMap<"type_id@kernel_version", KernelCost { gpu_ns_per_px, cpu_wall_ns_per_px }>,
  up_rate, down_rate (bytes/s), t_fixed_ns }` (serde). `times(k, px, up, down) -> Option<(t_gpu, t_cpu)>`
  with `t_gpu = t_fixed + up/up_rate + px*gpu_ns_per_px + down/down_rate`, `t_cpu = px*cpu_wall_ns_per_px`.
  Its `CostModel` impl: `t_gpu < GPU_ADVANTAGE (0.7) * t_cpu`; the static rule for a kernel without a
  usable calibration; its `gpu_ns` is the `t_gpu` of `times`. GP2 fills a `CostTable` from the
  calibration; B2 reads costs only through `CostModel`.

### A7. Executor (`gpu::types`)

```rust
pub trait GpuExecutor: Send + Sync {
    fn caps(&self) -> &GpuCaps;
    fn selftest(&self, type_id: &str, kernel_version: u32) -> SelfTest;   // Pending | Passed | Failed
    fn run(&self, reserve_bytes: u64, job: &mut GpuJob<'_>) -> Result<(), GpuError>;
    // added at the freeze (E1b); the default ignores the flag and calls `run`
    fn run_cancellable(&self, reserve_bytes: u64, cancel: &dyn CancelFlag, job: &mut GpuJob<'_>)
        -> Result<(), GpuError> { self.run(reserve_bytes, job) }
    fn shrink(&self, bytes: u64);
    fn status(&self) -> GpuStatus;   // adapter, jobs_run, device_losses, pool_bytes, budget_bytes, bench_report
}
pub type GpuJob<'a> = dyn FnMut(&mut dyn GpuCtx) -> Result<(), GpuError> + Send + 'a;
```

- The attempt wrapper calls `run_cancellable` with the request's cancel flag (from
  `CtxBackend::cancel_handle()`), so a cancel also stops a job that waits for its reservation or
  sits between strips; `WgpuExecutor` implements it with `run_with_cancel`.
- `run` executes the job **on the calling thread**, which the engine makes the GPU lane (it moves
  the request's context there: `CtxBackend: Send`). It reserves `reserve_bytes` of the GPU budget
  first and waits while it does not fit; waiting never changes the backend.
- `eval::backend::MockExecutor` implements it without a device: buffers are host vectors, programs
  are Rust closures registered with `register_program(id, Arc<dyn Fn(&mut MockDispatch)>)` and
  called once per 64-row strip, failures are injected with `fail_next_run(e)` and
  `fail_next_dispatch(e)`, self-test states with `set_selftest`; counters `runs()`, `dispatches()`,
  `last_reserve()`. `MockExecutor::discrete()` has a discrete adapter with the portable limits.

### A8. Capabilities (`gpu::types::GpuCaps`)

`adapter_name, vendor, device, kind: AdapterKind { Discrete, Integrated, Virtual, Software, Other },
driver, driver_info, max_storage_buffer_binding_size, max_buffer_size,
max_storage_buffers_per_shader_stage, max_compute_workgroup_size, max_compute_invocations_per_workgroup,
max_compute_workgroups_per_dimension, max_texture_dimension_2d (recorded only), r32float_storage
(recorded only), timestamp_query, device_local_heap_bytes: Option<u64>, allow_software`.
Methods: `portable(name, kind)` (portable minimum limits: 128 MiB binding, 256 MiB buffer),
`is_software`, `usable`, `fits_buffer(bytes)`, `device_hash`. Constants `MIN_BINDING`, `MIN_BUFFER`,
`MAX_KERNEL_BUFFERS = 8`.

### A9. Stale kernels (`gpu::registry`)

- `GpuRegistry::new()`, `with_specs(iter of &'static NodeSpec)`, `for_nodes(&Registry)`;
  `attach(&'static dyn GpuKernel)` (collects problems), `try_attach -> Result<(), AttachError>`,
  `check_nodes(&Registry) -> Vec<StaleKernel>` (for a registry made before the nodes),
  `lookup(type_id)`, `is_stale`, `stale()`, `problems()`, `iter`, `len`, `is_empty`.
- `enum AttachError { Stale(StaleKernel), UnknownNode, Duplicate, UnknownOutput { type_id, output }, InvalidSpec(Vec<String>) }`;
  `StaleKernel { type_id, kernel_version, for_impl_version, node_impl_version }`.
- **Rule A9.1.** A kernel whose `for_impl_version` differs from the node's `impl_version` is not
  attached and the node runs on the CPU (`CpuReason::StaleKernel`; the planner checks again even
  for a registry without node information). The quick CI tier reports `stale()` as a warning; the
  full tier at the end of a milestone fails on it. The pack author files
  `requests/<kernel package>.toml`.

---

## B. Kernel side (frozen with GP5)

### B1. Kernel and spec

```rust
pub struct GpuKernelSpec { pub type_id: &'static str, pub for_impl_version: u32, pub kernel_version: u32,
    pub outputs: &'static [GpuOutput], pub min_px: u32, pub scratch_layers: u8, pub covers: GpuCovers }
pub struct GpuOutput { pub id: &'static str, pub scale: TolScale, pub tol: GpuTol }
pub enum TolScale { HeightRange, One }
pub struct GpuTol { pub max_abs: f32, pub rms: f32, pub outlier_fraction: f32 }
pub enum GpuCovers { Eval, PrepareAndEval /* reserved */ }

pub trait GpuKernel: Send + Sync + 'static {
    fn spec(&self) -> &'static GpuKernelSpec;
    fn supports(&self, _p: &Params, _q: Quality, _l: LevelInfo, _caps: &GpuCaps) -> bool { true }
    fn eval(&self, ctx: &mut EvalCtx, gx: &mut dyn GpuCtx) -> Result<(), GpuError>;
}
```

- `GpuKernelSpec::new(type_id, for_impl_version, kernel_version)` (no outputs, `min_px` 1024,
  no scratch, `Eval`), `output(id)`, `produces(id)`, `problems()` (empty type id, no outputs,
  duplicate or empty output ids, invalid tolerance, `min_px` 0: such a kernel is not attached).
- `min_px` is a side length: a job of `w x h` qualifies when `w*h >= min_px^2`. Defaults
  `MIN_PX_SOURCE = 512`, `MIN_PX_FILTER = 1024`.
- Raise `kernel_version` on any change of the kernel's result (it is part of the backend tag).
- **Rule B1.1.** A kernel lists only outputs it can produce within tolerance. Id outputs (cell
  ids and the like) are never produced by kernels; a request that wants an unlisted output runs on
  the CPU.
- **Rule B1.2.** `eval` sets outputs with `ctx.set` like a CPU node: the core region only, the
  wanted outputs only (`ctx.wants`). Missing wanted outputs and non-finite values fail the attempt.
- Tolerances are in units of the output's scale (`TolScale::value(height_span)`): the world height
  range for heights, 1.0 for 0..1 maps. `GpuTol::compare(reference, got, scale) -> TolReport
  { max_abs, rms, outliers, values, non_finite, pass }`: an outlier is a difference above
  `max_abs*scale`; pass needs equal lengths, no non-finite value, outlier fraction at most
  `outlier_fraction` and RMS at most `rms*scale`. `GpuTol::SMOOTH` = 2e-5, 2e-5, 0. Targets of
  plan 2.10 (confirmed by GP3-GP5): sources and filters 2e-5; thermal Jacobi 1e-3 max, 1e-4 RMS,
  outlier fraction 1e-4 in Collapse mode; horizon 2/255.

### B2. GPU context

```rust
pub trait GpuCtx {
    fn caps(&self) -> &GpuCaps;
    fn upload(&mut self, f: &Field) -> Result<GpuBuf, GpuError>;
    fn upload_raw(&mut self, words: &[u32]) -> Result<GpuBuf, GpuError>;
    fn alloc(&mut self, w: u32, h: u32, channels: u8) -> Result<GpuBuf, GpuError>;
    fn program(&mut self, id: &'static str, wgsl: &[&'static str], entry: &'static str) -> Result<GpuProg, GpuError>;
    fn dispatch_rows(&mut self, p: GpuProg, binds: &[GpuBind], uniforms: &[u8], grid: [u32; 2]) -> Result<(), GpuError>;
    fn checkpoint(&mut self) -> Result<(), GpuError>;
    fn cpu(&mut self, f: &mut (dyn FnMut() + Send));
    fn readback(&mut self, b: GpuBuf, kind: FieldKind, core: Region) -> Result<Field, GpuError>;
}
```

- Handles `GpuBuf`, `GpuProg` (`from_raw`, `raw`; valid for one job); `GpuBind { buf, writable }`
  with `GpuBind::read(b)`, `GpuBind::read_write(b)`.
- Fields live as storage buffers `array<f32>`, channels interleaved; `upload_raw` for tables,
  pyramids, integer data and state from `prepare`.
- `program` joins the WGSL pieces in order; the id names the cached pipeline.
- `readback` returns the core region only; the buffer must hold exactly
  `core.w * core.h * kind.channels()` values (crop first), else `Validation`.
- **Rule B2.1 (sliced dispatch).** No kernel sends one long dispatch. `dispatch_rows` cuts the
  grid into row strips (`DEFAULT_STRIP_ROWS = 64` on software adapters and before a calibration;
  later from the calibration, about 20-50 ms per strip, estimate) and calls `checkpoint` between
  strips. Iteration kernels send iterations in batches and call `checkpoint`.
- **Rule B2.2.** No buffer is reused between nodes in v1; every result is read back.
- **State from `prepare` (Global nodes).** A kernel cannot name the state type of a pack, so it
  reads the state by name: `ctx.global_field(id)` (`SimState::field`, node contract change log
  row 12) and uploads what it needs (`upload`, `upload_raw`). The pack lists the names in its
  `SimState` impl (Thermal Erosion: `in_s`, `delta`, `debris`, `wear`, `soil`).
- **Every output of the node.** The engine plans a node's step with all its outputs wanted
  (`NodeQuery::wanted` = every output), so a kernel that leaves an output out never runs.
  A kernel lists all outputs, a `Masks` output included (with a `GpuOutput` entry; rule 12
  compares field outputs only, the kernel's own tests compare the mask maps).

### B3. Errors

`enum GpuError { Unsupported, OutOfMemory, DeviceLost, Validation(String), Timeout, Cancelled, NonFinite }`
(`thiserror`, `Clone`, `PartialEq`); `short()` gives the notice text; `GpuError::all()` lists one
of each for tests.

### B4. Shared WGSL (`gpu::wgsl`)

`HASH`, `CELL`, `COMMON` are `&'static str` (files `gpu/wgsl/{hash,cell,common}.wgsl`);
`SHARED = [COMMON, CELL, HASH]` is the order a kernel joins them, before its own text.

- **Binding layout (group 0).** Binding 0 (`BIND_STRIP`): `TerraneStrip { grid: vec2<u32>, row0: u32, rows: u32 }`
  uniform, written by the runtime per strip (Rust: `StripUniform`, 16 bytes, `bytemuck::Pod`).
  Binding 1 (`BIND_UNIFORMS`): the kernel's `uniforms` bytes, if any. Binding `2 + i`
  (`BIND_FIRST_BUFFER`): `binds[i]`, at most 8. Workgroups 8 x 8 (`WORKGROUP`); per strip the runtime
  dispatches `StripUniform::workgroups()` = `ceil(grid.x/8) x ceil(rows/8) x 1`; `strips(grid, rows)`
  lists the strips.
- `COMMON`: `terrane_in_strip(gid)`, `terrane_pixel(gid)` (adds `row0`), `terrane_index(p, w, channels, c)`.
- `HASH`: `terrane_hash(seed: vec2<u32>, salt, ix: vec2<u32>, iy: vec2<u32>, round) -> u32`,
  `terrane_hash_words(..8 words..)`, `terrane_mix`, `terrane_fmix`, `terrane_hash_word`,
  `terrane_to_unit`, `terrane_to_signed`: word for word the functions of `ops::hash`.
- `CELL`: a world cell (i64) is `vec2<u32>(low, high)` in two's complement. `cell_from_i32`,
  `cell_from_u32`, `cell_add`, `cell_add_i32`, `cell_sub`, `cell_neg`, `cell_eq`, `cell_lt` (signed),
  `cell_shr(a, k)` (arithmetic, `floor(a / 2^k)`, k 0..63), `cell_shl`, `cell_low_bits(a, k)`
  (Euclidean `a mod 2^k`), `cell_mul_wide(u32, u32)`, `cell_mul_u32`, `cell_offset_f32` (exact
  below 2^24). Each equals the wrapping i64 operation.
- **Rule B4.1 (one table).** The WGSL hash and the Rust hash share `ops::hash::TEST_VECTORS`. The
  tests of `gpu::wgsl` parse and validate the WGSL with naga and run it in an interpreter of naga's
  IR against the table and against the Rust code (property tests for the hash and every cell
  function). `hash_selftest_source()` is a complete shader that embeds the table
  (entry `HASH_SELFTEST_ENTRY`, output `binds[0]: array<u32>`, `grid = [TEST_VECTORS.len(), 1]`);
  `check_hash_selftest(words)` checks the read-back. GP1a/GP1c run it on lavapipe, the self-test
  runs it on the user's adapter.
- **Rule B4.2 (maths).** WGSL kernels use `+ - * /`, `sqrt`, `min`, `max`, `floor`, `abs`,
  `clamp`. `sin`, `cos`, `exp`, `pow` only with a wider tolerance written in the kernel spec.
  Integer world cells, never f32 world coordinates, for anything hashed (seamless tiles on the GPU).

---

## Change log

- 2026-12-18 GP0: first version (both parts DRAFT).
- 2026-12-18 E1b: part A **frozen** with the node contract (`docs/node-contract.md`, section 13).
  Added (additive): `GpuExecutor::run_cancellable` with a default, `CtxBackend::cancel_handle`,
  the attempt passes the request's cancel flag (asked by GP1a and GP1c). Part B stays DRAFT;
  the trial kernels (`trial.noise`, `trial.blur` in `crates/packs/terrane-pack-trial/tests/`)
  passed every rule-12 check on lavapipe with it as it is.
- 2026-12-19 GP4b: the first kernel of a Global node (`erosion.thermal_erosion`, tile phase)
  runs with part B as it is: no change to `GpuKernel`, `GpuCtx` or `GpuKernelSpec` was needed.
  Additive, outside part B: `SimState::field` and `EvalCtx::global_field` (node contract row
  12) so a kernel reads the `prepare` state by name; notes on that and on "every output" added
  to B2. Rule 12 (`terrane-testkit-gpu`): for a Global node the CPU tag of `prepare` next to
  the GPU tag of the tile phase is accepted, and only field outputs are compared. Targets of
  plan 2.10 for thermal Jacobi confirmed on lavapipe (1e-3 max, 1e-4 RMS, outlier fraction
  1e-4; measured max 6e-8 of the range, no outlier, mass exact in quanta). Part B stays
  **DRAFT**: it freezes when GP5 (first far-field kernel, M3) has merged too (plan 2.10).
- 2026-12-22 GP5: the first far-field kernel (`datamaps.occlusion`, horizon scan) runs with
  part B as it is: no change to `GpuKernel`, `GpuCtx`, `GpuKernelSpec` or the shared WGSL. Its
  max pyramids are built on the host (`GpuCtx::cpu`) and sent with `upload_raw`; it reads the
  coarse far field with `ctx.coarse` on the GPU lane and dispatches by row band and by azimuth
  (B2.1). Target of plan 2.10 for the horizon scan confirmed on lavapipe: 2/255 at most, no
  outlier (measured max 1.2e-7). With GP4b merged, part B is **FROZEN**: only additive changes
  from now on, through I0 (plan 2.10).
- 2026-12-22 B2 (recorded by the M3 cross-pack verifier): part A gets `CostModel::gpu_ns` with a
  default (`None`), implemented by `CostTable` as `t_gpu` of `times`; the build planner reads the
  GPU time of a tile through it (plan 2.5 "Build time"). Additive: every existing `CostModel` keeps
  compiling and deciding as before.
- 2026-12-24 GP7: the kernels of the erosion tile phase (`erosion.hydraulic_erosion`,
  `erosion.cut_deepen`), Snow Cover and Wind Sand run with part B as it is: no change to
  `GpuKernel`, `GpuCtx`, `GpuKernelSpec` or the shared WGSL. Additive, outside part B: the
  tile-phase offload of the node contract (row 17: `node::offload`, `SimState::tile_phase`,
  `EvalCtx::global_state`). With it a kernel runs the node's own tile phase and takes only the
  Jacobi loops (guided incision, thermal relaxation) onto the GPU; the droplet step stays on
  the CPU (plan 2.10). Targets of plan 2.10 for Jacobi iterations confirmed on lavapipe (see
  `docs/dev/handoff/GP7.md`).
