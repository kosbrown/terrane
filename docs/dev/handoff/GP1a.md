# Handoff GP1a: GPU runtime, core part

Status: done. Commit: "M0 GP1a: GPU runtime, core part".

The real `GpuExecutor` / `GpuCtx` of plan 2.10 on wgpu 30.0.2 (Vulkan only), in
`crates/terrane-gpu/src/{adapter,caps,device,executor,readback,error}.rs`, tested on lavapipe in
`crates/terrane-gpu/tests/runtime.rs` (one process, one device).

## What was built

- `adapter.rs`: `ADAPTER_ENV` (`TERRANE_GPU_ADAPTER`), `ALLOW_SOFTWARE_ENV`
  (`TERRANE_GPU_ALLOW_SOFTWARE`); `enum AdapterSelector { Index(usize), Name(String) }` +
  `parse(&str)`; `struct AdapterChoice { selector, allow_software }` + `from_env`, `from_values`,
  `software_allowed`, `with_selector`; `struct AdapterEntry { index, name, kind, vendor, device,
  driver, driver_info }` + `from_info`; `rank(AdapterKind) -> u8` (discrete 0, integrated 1,
  virtual 2, other 3, software 4); `ranked(&[AdapterEntry]) -> Vec<usize>`;
  `pick(&[AdapterEntry], &AdapterChoice) -> Result<usize, NoAdapter>`;
  `enum NoAdapter { NoVulkan, OnlySoftware, NoMatch(String) }`; `instance()` (Vulkan only),
  `enumerate(&Instance) -> Vec<(wgpu::Adapter, AdapterEntry)>`, `list_adapters()` (opens no device).
- `caps.rs`: `kind_of(DeviceType)`, `caps_from(info, limits, features, r32float_storage,
  allow_software) -> GpuCaps`, `caps_of(&Adapter, allow_software)`, `required_limits` (the
  adapter's own values), `required_features` (`TIMESTAMP_QUERY` when present),
  `problems(&GpuCaps) -> Vec<String>`, `to_json`, `from_json`, `summary_line`.
- `device.rs`: `GpuDevice::open(&AdapterChoice) -> Result<GpuDevice, OpenError>` (own device,
  adapter limits, uncaptured-error handler and device-lost callback installed, so wgpu never
  panics); `caps`, `adapter_entry`, `adapters`, `wgpu_adapter`, `device`, `queue`, `errors`,
  `is_lost`, `wait_limit`, `wait(Option<SubmissionIndex>)`, `module(pieces)`, `pipeline(hash,
  module, entry, LayoutKey)`, `cached_programs`, `cached_pipelines`; `wgsl_hash(pieces) -> [u8; 32]`
  (blake3, length-prefixed pieces), `join_wgsl`; `LayoutKey { buffers, writable }` + `of(&[bool])`,
  `entries()`; `OpenError { NoAdapter, RequestDevice }`; `WAIT_HARDWARE` 10 s, `WAIT_SOFTWARE` 100 s.
- `executor.rs`: `WgpuExecutor` (implements `GpuExecutor`): `new(ExecutorOptions) -> Option<Self>`,
  `open(..) -> Result<Self, OpenError>`, `device`, `budget`, `strip_rows`, `set_strip_rows`,
  `set_selftest(type_id, kernel_version, SelfTest)`, `cancel_current`, `stats() -> ExecStats`,
  `run_with_cancel(reserve, &dyn CancelFlag, job)`. `ExecutorOptions { choice, budget:
  Option<u64>, strip_rows: Option<u32>, eval_pool: Option<Arc<EvalPool>> }` + `from_env`.
  `GpuBudget` (clone handle: `new, limit, set_limit, used, waits, try_reserve, reserve(bytes,
  &dyn CancelFlag)`), `BudgetGuard` (releases on drop). `auto_budget(Option<u64>)`,
  `clamp_budget`, `BUDGET_MIN` 256 MiB, `BUDGET_MAX` 16 GiB, `BUDGET_UNKNOWN_HEAP` 512 MiB.
  `ExecStats { jobs_run, jobs_failed, dispatches, max_rows_per_dispatch, max_strip_us,
  checkpoints, cancels, cpu_calls, bytes_uploaded, bytes_read_back }`.
- `readback.rs`: `read_words(&GpuDevice, &wgpu::Buffer, words)` (copy to a `MAP_READ` staging
  buffer, map, wait), `words_to_field`, `expected_words`; the crop pass `CROP_WGSL`, `CROP_ID`,
  `CROP_ENTRY`, `CropUniform`, `crop(gx, src, src_size, channels, origin, size) -> GpuBuf` and
  `readback_core(gx, src, src_size, kind, origin, core) -> Field` (both work through any
  `&mut dyn GpuCtx`, the mock included).
- `error.rs`: `from_wgpu`, `from_poll`, `from_map`, `worse`, `first_error`, `Scope` (out-of-memory,
  validation and internal scopes, pushed and popped on the lane thread), `scoped(device, f)`,
  `ErrorSlot` (uncaptured errors and the lost message).

How the job runs: `run` reserves the budget (waits, 5 ms cancel polls), takes the lane lock (one
job in flight), runs the job on the calling thread inside `catch_unwind` (a panic is
`Validation`), then waits for the queue. `dispatch_rows` validates binds (at most 8), builds or
fetches the pipeline for (WGSL hash, entry, layout), and for every strip of
`wgsl::strips(grid, strip_rows)` writes the strip uniform, submits one `dispatch_workgroups` and
runs `checkpoint()` (wait with timeout, lost check, uncaptured-error check, cancel check).
Binding layout as `gpu::wgsl`: 0 strip uniform, 1 kernel uniforms (always bound; a 16-byte zero
buffer when the kernel passes none; padded to 16 bytes), 2 + i the binds (read-only or
read-write per `GpuBind::writable`). `gx.cpu` runs in the `EvalPool` given in the options (the
calling thread if none). Buffers live for one job.

## How to use it

```rust
let exec = WgpuExecutor::new(ExecutorOptions::from_env())   // None: no usable Vulkan adapter
    .map(Arc::new);
if let Some(e) = &exec { log::info!("{}", terrane_gpu::caps::summary_line(e.caps())); }
// engine: GpuSetup::new(exec as Arc<dyn GpuExecutor>, kernels, policy, cost)
// in a kernel: let f = terrane_gpu::readback::readback_core(gx, padded, [pw, ph], kind, [hx, hy], core)?;
```

`terrane gpu info` (E9/GP6) can print `caps::to_json(exec.caps())` and `adapter::list_adapters()`.

## Definition of done (measured on this machine, lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Buffer round trip returns the same bits | yes: 10,012 words incl. NaN payloads, subnormals, infinities, directly and through a copy shader; a colour field `bits_eq` (`buffer_round_trip_returns_the_same_bits`) |
| WGSL hash of `core::gpu` equals the test vectors, incl. cells beyond 2^32 and negative cells | yes: `hash_selftest_source()` on the device, `check_hash_selftest` and the Rust `hash` per vector; the test asserts the table has such cells. A hash-noise kernel through `run_node` is bit-equal to the CPU node on a region at `iy = 2^33`, `ix = -37` |
| A job over the budget waits | yes: 200 of 256 MiB held, a 100 MiB job did not start for 300 ms and ran once the reservation dropped |
| A job over the binding limit is refused in the plan | yes: `BackendSnapshot::plan` with the real caps gives `CpuReason::TooLarge` (lavapipe binding limit 128 MiB); the runtime also refuses such a buffer with `GpuError::Unsupported` |
| A validation error maps to `GpuError::Validation` | yes: bad WGSL, unknown entry, read-only binding written, missing binding, short uniforms, unknown handles, 9 binds, a panic on the lane; the device stays usable afterwards |
| Cancel between strips works; latency measured | yes. With 9.1-9.3 ms strips (256 x 64 px, 400 hash rounds per pixel): min 0.24-1.13 ms, median 2.3-3.5 ms, max 5.8-7.6 ms over 3 runs of 5 trials; bound = one strip. Also `cancel_current()`, and an already-cancelled request never starts |
| No dispatch covers more than one strip | yes: 37 x 300 grid = 5 dispatches, at most 64 rows each, every pixel written once, strip `row0` checked per row |
| Capability record prints as JSON | yes (`capability_record_prints_as_json`, round trip through `from_json`) |
| No Vulkan adapter: constructor returns `None`, nothing panics | yes: child process with `VK_ICD_FILENAMES`/`VK_DRIVER_FILES` pointing nowhere; also `None` on this machine without `allow_software` |

lavapipe record (abridged): `llvmpipe (LLVM 20.1.2, 256 bits)`, kind Software, binding 128 MiB,
buffer 2047 MiB, 48 storage buffers per stage, workgroup 1024^3 / 1024 invocations,
65,535 workgroups per dimension, texture 16384, r32float storage true, timestamp query true.
Longest single strip seen: 31 ms (the first dispatch of a fresh pipeline, JIT included).

## Deviations from the plan, and why

- **Every strip is waited for** in its checkpoint (submit, then wait). Simple and gives a hard cancel
  bound of one strip; on real hardware it leaves a small bubble between strips. Revisit with the
  calibration (GP2) if `terrane gpu bench` shows it matters.
- **A reservation larger than the whole budget** waits until nothing else is reserved and then runs
  alone, instead of waiting forever.
- **Software adapters need `allow_software` even when an override names them** (plan: "only when
  forced").
- **Budget Auto** is `auto_budget(heap)` with the heap unknown until GP1b's `heap` fills
  `GpuCaps.device_local_heap_bytes`: 512 MiB now. The viewport estimate is subtracted by the app
  before it passes `budget`.
- **A buffer over the binding/buffer limit** is `GpuError::Unsupported` at run time (the mock
  returns `OutOfMemory`); the planner refuses such jobs before.
- **`GpuExecutor::selftest`** reads results stored with `set_selftest`; default `Pending`. GP2
  replaces this with its store.
- **`shrink`** only records the value: there is no pool in GP1a.

## Contract change requests (GP0, `docs/gpu-contract.md`)

1. **Cancel in `GpuExecutor::run`.** The trait has no way to pass the request's cancel flag, so
   `attempt()` cannot make the runtime stop between strips. Proposal (additive):
   `fn run_cancellable(&self, reserve: u64, cancel: &dyn CancelFlag, job: &mut GpuJob<'_>) ->
   Result<(), GpuError> { self.run(reserve, job) }` as a default method, overridden by
   `WgpuExecutor` (= `run_with_cancel`), and `attempt` passes `backend.is_cancelled()` through a
   small adapter. Until then the engine can call `WgpuExecutor::cancel_current()`.
2. **Crop for kernels.** `readback` needs an exact core-size buffer, but the crop pass lives in
   terrane-gpu, which kernels only dev-depend on. Proposal: move `CROP_WGSL`, `CropUniform` and
   the `crop`/`readback_core` helpers (they use only `GpuCtx`) to `terrane-core::gpu::wgsl`, or add
   `GpuCtx::crop`. GP1a can do the move once GP0 agrees.

## Edits outside the owned files

None. `crates/terrane-gpu/Cargo.toml` already had every dependency needed.

## Known issues

- No watchdog (GP1b): a wait times out after 10 s (100 s on software) with `GpuError::Timeout`,
  but nothing aborts a hung strip earlier, and device recreation after a loss is GP1b's.
- Staging buffers for upload and readback are not charged to the RAM `Budget` yet (plan 2.10);
  allocations inside a job are not checked against the job's reservation.
- `cancel_current()` sets a flag that the next job clears when it starts: a cancel that arrives
  between two jobs is lost. The request's own flag (`run_with_cancel`) has no such gap.
- Error scopes are thread-local in wgpu: every `GpuCtx` call must stay on the lane thread that
  entered `run` (it does by construction; `gx.cpu` closures must not touch `gx`).
- The default panic hook prints the message of the deliberate "kernel bug" test to stderr; the panic is
  caught and returned as `Validation`.
- Only lavapipe was tested; no hardware adapter exists here.

## Test command

```sh
tools/agent-env.sh GP1a gpu -- cargo test -p terrane-gpu -- --test-threads=1 --nocapture
#   lib: 25 tests; tests/runtime.rs: 16 tests (prints the JSON record and the cancel latency)
tools/agent-env.sh GP1a gpu -- cargo clippy -p terrane-gpu --all-targets -- -D warnings
```
