# Handoff GP0: GPU hook: types, backend choice, fallback and shared WGSL

Status: done. Commit: "M0 GP0: GPU hook types, backend choice, fallback and shared WGSL".

The full list of types and rules is `docs/gpu-contract.md` (part A engine side, frozen in E1b;
part B kernel side, draft until GP4b and GP5). No wgpu anywhere in terrane-core
(`cargo tree -p terrane-core -e normal` lists neither wgpu nor naga).

## What was built

- `gpu/types.rs`: `ComputePolicy { Auto, CpuOnly, GpuPreferred }` (+ `parse`, `after_benchmark`),
  `TolScale`, `GpuTol` (+ `SMOOTH`, `is_valid`, `compare -> TolReport`), `GpuOutput`, `GpuCovers`,
  `GpuKernelSpec` (+ `new`, `output`, `produces`, `problems`), `MIN_PX_SOURCE/FILTER`,
  `AdapterKind`, `GpuCaps` (+ `portable`, `usable`, `fits_buffer`, `device_hash`), handles
  `GpuBuf`, `GpuProg`, `GpuBind`, `GpuError` (7 variants, `all`, `short`), traits `GpuKernel`,
  `GpuCtx`, `GpuExecutor` (`caps, selftest, run(reserve, &mut GpuJob), shrink, status`),
  `GpuJob`, `SelfTest`, `GpuStatus`, `GpuSetup` (+ `new`, `with_strict`), `STRICT_ENV`,
  `parse_strict`, `strict_from_env`.
- `gpu/cost.rs`: `trait CostModel`, `StaticCost` (`ref_px >= min_px^2`), `CostTable`
  (`kernels`, `up_rate`, `down_rate`, `t_fixed_ns`; `key`, `set`, `get`, `times`; serde),
  `KernelCost`, `GPU_ADVANTAGE = 0.7`.
- `gpu/registry.rs`: `GpuRegistry` (`new`, `with_specs`, `for_nodes`, `attach`, `try_attach`,
  `check_nodes`, `lookup`, `is_stale`, `stale`, `problems`, `iter`, `len`), `StaleKernel`,
  `AttachError`.
- `gpu/wgsl.rs` + `gpu/wgsl/{hash,cell,common}.wgsl`: `HASH`, `CELL`, `COMMON`, `SHARED`,
  binding constants (`BIND_STRIP` 0, `BIND_UNIFORMS` 1, `BIND_FIRST_BUFFER` 2), `WORKGROUP` 8,
  `DEFAULT_STRIP_ROWS` 64, `StripUniform` (Pod, `workgroups()`), `strips(grid, rows)`,
  `hash_selftest_source()`, `HASH_SELFTEST_ENTRY`, `check_hash_selftest(words)`.
- `eval/backend.rs`: `BackendSnapshot` (`cpu`, `take(setup, largest)`, `plan(&NodeQuery)`,
  `kernel`, `strict`), `NodeQuery`, `Purpose { Eval, ContextPass, Prepare }`, `JobSize`,
  `BackendDecision`, `CpuReason` (Display text for the inspector), `BackendTag` (`cpu` /
  `gpu/<kv>/<device hash>`, `key_bytes`), `reserve_bytes`, `attempt(..) -> AttemptOutcome`,
  `run_node(..) -> Result<RunReport, RunError>`, `GpuSession` (switch-off per kernel and per
  session, device losses, notices), `GpuNotice`, `MAX_DEVICE_LOSSES`, `MockExecutor`
  (`discrete`, `set_selftest`, `fail_next_run`, `fail_next_dispatch`, `register_program`,
  `runs`, `dispatches`, `last_reserve`), `MockDispatch`, `MockProgram`.
- `tests/backend_mock.rs`: the definition of done with a Pointwise hash-noise node and its kernel
  (12 tests).
- `docs/gpu-contract.md`.

## How to use it

```rust
// engine (E1/E1d): once per graph edit or build
let snap = BackendSnapshot::take(opts.compute.as_ref(), JobSize::new(2720, 2720));
// per node of a request
let q = NodeQuery { spec, params, quality, level, wanted: &["height"], purpose: Purpose::Eval };
let decision = snap.plan(&q);            // decision.tag goes into the cache key
let report = run_node(&snap, &q, node, &mut backend)?;   // or `attempt` for your own flow
for n in setup.session.take_notices() { /* show n.text once */ }

// kernel crate (GP3...): attach
pub fn attach(reg: &mut GpuRegistry) { reg.attach(&NOISE_KERNEL); }
// in GpuKernel::eval
let p = gx.program("basic.noise", &[wgsl::COMMON, wgsl::CELL, wgsl::HASH, NOISE_WGSL], "main")?;
gx.dispatch_rows(p, &[GpuBind::read_write(out)], bytemuck::bytes_of(&uni), [r.w, r.h])?;
```

## Deviations from the plan, and why

- `GpuSetup` has two more fields than plan 2.10 lists: `strict` (strict mode must be settable
  without environment variables in tests; `GpuSetup::new` reads `TERRANE_GPU_STRICT`) and
  `session: Arc<GpuSession>` (per-kernel and per-session switch-off and notices must be shared by
  every request of a session).
- `GpuExecutor` is spelled out as `caps, selftest, run(reserve_bytes, job), shrink, status`. `run`
  executes the job on the calling thread (the lane): the engine moves the request's context to
  the lane thread (`CtxBackend: Send`). This avoids sending non-`'static` closures to another
  thread, which would need `unsafe` (denied in the workspace).
- `GpuError::Cancelled` while the request itself is cancelled is a cancel, not a fallback (no
  notice, no switch-off). Every other case of every variant falls back with one notice, as the
  definition of done asks.
- A panic in a kernel or executor, and a kernel that does not set a wanted output, are reported as
  `GpuError::Validation(..)` (no new variant).
- `min_px` is read as a side length (`w*h >= min_px^2`), matching "512 x 512" in the plan.
- naga 30.0.2 (already in `Cargo.lock` through wgpu) is a **dev-dependency** of terrane-core, with
  only `wgsl-in`: the tests validate the WGSL text and run it in a small naga-IR interpreter, so
  the WGSL hash is checked against the shared test vectors without a GPU. It is not in the normal
  dependency tree.

## Contract change requests

None. For E1: add `EvalOpts.compute: Option<GpuSetup>` and put `BackendDecision.tag.key_bytes()`
into the node cache key. For GP1a: implement `GpuExecutor`/`GpuCtx` with the binding layout of
`gpu::wgsl` (strip uniform at binding 0) and run `hash_selftest_source()` on lavapipe.

## Edits outside the owned files

- `Cargo.toml` (root): `[workspace.dependencies]` entry `naga = { version = "30.0.2",
  default-features = false, features = ["wgsl-in"] }`.
- `crates/terrane-core/Cargo.toml`: `naga.workspace = true` under `[dev-dependencies]`.
- `Cargo.lock`: terrane-core lists `naga` (no new package).

## Known issues

- The WGSL is proven by naga validation and by an interpreter of naga's IR, not yet on a device.
  GP1a/GP1c must run `hash_selftest_source()` and a kernel on lavapipe.
- `run_node` is a reference flow; it does not set `MemBackend`'s eval thread (E1's backend reports
  it through `eval_thread()`), and the tile bookkeeping of a failed tiled request (drop the GPU
  tiles of that request) is E1c/E1d's part.
- `CostTable` keys are strings `"type_id@kernel_version"`; the adapter/driver the calibration
  belongs to is GP2's storage concern.
- The mock executor does not model the memory budget wait or the watchdog (GP1a/GP1b).

## Test command

```sh
source tools/agent-env.sh GP0
cargo test -p terrane-core --lib -- gpu:: eval::backend     # 32 tests
cargo test -p terrane-core --test backend_mock             # 12 tests
cargo clippy -p terrane-core --all-targets -- -D warnings
cargo tree -p terrane-core -e normal | grep -E "wgpu|naga" # prints nothing
```
