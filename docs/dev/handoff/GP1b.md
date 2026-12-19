# Handoff GP1b: GPU runtime, robustness part

Status: done. Commit: "M1 GP1b: GPU runtime, robustness part".

Plan 2.10 ("GPU memory budget", "Transfer and readback", "Fallback", "Testing without a GPU"),
contract rules A4.3 and B2.2. Files: `crates/terrane-gpu/src/{pool,watchdog,recover,fault,heap}.rs`,
`crates/terrane-gpu/tests/robust.rs`, plus hooks in GP1a's `executor.rs` and `device.rs` (listed
below). Tested on lavapipe.

## What was built

- `heap.rs`: `query(&wgpu::Adapter) -> HeapQuery` (raw Vulkan through `Adapter::as_hal`, ash 0.38:
  `vkGetPhysicalDeviceMemoryProperties`, and `...Properties2` with `VkPhysicalDeviceMemoryBudgetPropertiesEXT`
  when `VK_EXT_memory_budget` is present and the API is 1.1+; inside `catch_unwind`, never panics).
  `enum HeapQuery { Known(HeapInfo), Unknown(String) }` + `largest_device_local`, `describe`;
  `HeapInfo { heaps: Vec<Heap>, memory_budget_ext }` + `largest_device_local`, `device_local_total`;
  `Heap { index, size, device_local, budget, usage }`; `info_from_raw` (pure); `fill_caps(&mut GpuCaps, &HeapQuery)`.
  `GpuDevice::open` now runs it: `GpuCaps.device_local_heap_bytes` = the largest device-local heap
  (`None` = unknown), and `GpuDevice::heap()` keeps the whole result. The Auto budget
  (`executor::auto_budget`, GP1a) uses it: on lavapipe one heap of 16,087 MiB (host RAM), so Auto = 2 GiB.
- `pool.rs`: `size_class(bytes, max_buffer)` (64 KiB minimum, then quarter steps of a power of two:
  at most 25 % waste), `pool_is_host_memory(kind)` (integrated, software), `PoolCore<B>` (generic
  bookkeeping: `acquire(bytes, budget_limit, max_buffer, alloc)`, `release`, `trim`, `empty_idle`,
  `shrink`, `cap`, `reset`, `bytes`, `stats`, `set_ram_budget`), `Lease<B>` (`buffer`, `class`,
  `pooled`, `reused`, `ram_bytes`), `PoolStats { hits, misses, evictions, transient, oom_retries,
  bytes, idle_bytes, in_use_bytes, idle_buffers, peak_bytes }`, `GpuPool` (the wgpu pool of one
  executor: `acquire`, `release`, `shrink`, `cap`, `empty_idle`, `reset`, `bytes`, `limit`,
  `stats`, `host_memory`, `set_ram_budget`, `ram_budget`, `staging(bytes) -> Option<RamGuard>`),
  `create_storage(device, size)`, `STORAGE_USAGE`.
  Rules: pool (idle + in use) <= min(GPU budget, shrink size); LRU eviction of idle buffers; a
  buffer that cannot fit even with no idle buffers is *transient* (outside the pool, freed at job
  end). Reuse is of allocations only: a reused buffer is cleared (`alloc`) or overwritten
  (`upload`), and only the requested bytes are bound (`BufferBinding.size`), so `arrayLength`
  and readback see exactly the requested size. Device out of memory empties the pool and retries
  the allocation once; a job that still ends in `OutOfMemory` empties the pool again.
  RAM `Budget`: staging of every upload (until the next finished wait) and readback (while it
  exists) on every adapter; every pooled or transient buffer on integrated/software adapters
  (idle buffers stay charged until evicted).
- `watchdog.rs`: `Watchdog` (`new`, `for_kind`, `limit`, `set_limit`, `arm`, `disarm`, `is_armed`,
  `pet`, `exempt_next`, `is_exempt`, `elapsed`, `check -> Result<(), GpuError>`, `wait_budget`,
  `fire`, `fired`, `fires`, `pets`), `limit_for(kind)`, `LIMIT_HARDWARE` 10 s, `LIMIT_SOFTWARE` 100 s.
  No thread: the runtime checks it at every `GpuCtx` call and at the end of a job, and every
  checkpoint wait is bounded by the time left since the last finished checkpoint
  (`GpuDevice::wait_at_most`). The first dispatch of a newly built pipeline on a software adapter
  is exempt (E0a spike: LLVM compile).
- `recover.rs`: `decide(losses) -> Action { Recreate, TurnOff }` (`MAX_DEVICE_LOSSES` = 2 from
  core), `Recovery { losses, recreations, off }` + `on_loss`, `recreated`, `failed`;
  `LostEvent { message, losses, recreated, off, reopen_error }` + `text()`; `LostCallback`;
  `reopen_choice(original, lost_entry, now)` (same index if the adapter there is the same, else by
  name), `reopen(original, lost_entry) -> Result<GpuDevice, OpenError>`.
- `fault.rs`: `FaultInjector` (`inject`, `clear`, `pending`, `fired`, `hit(site)`),
  `DeviceFault { site, nth, kind, times }` + `at`, `times`; `enum FaultSite { JobStart, Alloc,
  Upload, Dispatch, Checkpoint, Readback }`; `enum FaultKind { OutOfMemory, Validation,
  DeviceLost, Stall(Duration), Unsupported, Cancel, Corrupt }` + `expected_error`, `matches`;
  `Fired`; `provoke_validation(device)` (a real invalid `create_buffer`), `lose_device(device)`
  (`wgpu::Device::destroy`), `nan_bytes`. The table of what each kind does is in the module doc.
- `WgpuExecutor` (GP1a's file, GP1b hooks): `device() -> Arc<GpuDevice>` (was `&GpuDevice`; the
  device is swapped after a loss; existing callers compile unchanged), `pool()`, `watchdog()`,
  `faults()`, `set_ram_budget(Budget)`, `ram_budget()`, `set_lost_callback(LostCallback)`,
  `recovery()`, `is_off()`. `caps()` returns the record of the first open. `shrink(bytes)` limits
  the pool; `status()` fills `pool_bytes` and `device_losses` (losses acted on + a loss the callback
  saw that no job has acted on yet).

Device loss flow: a loss seen during a job fails it with `DeviceLost`; a loss that happened between
jobs is acted on at the start of the next job, which reports `DeviceLost` itself (so the engine's
`GpuSession` counts every loss exactly once). Acting on a loss: pool reset, then the first loss
opens a new device on the same adapter (the next job runs on it); the second loss, or a failed
re-open, turns the executor off and every later job returns `DeviceLost` at once. The lost
callback hears each loss after the action.

## How to use it

```rust
let exec = Arc::new(WgpuExecutor::open(opts)?);
exec.set_ram_budget(engine_ram_budget.clone());            // staging + host-memory pools
exec.set_lost_callback(Arc::new(|ev: &LostEvent| log::warn!("{}", ev.text())));
log::info!("{}", exec.device().heap().describe());
exec.shrink(256 << 20);                                     // while a build child runs
exec.shrink(u64::MAX);                                      // afterwards
// tests:
exec.faults().inject(DeviceFault::at(FaultSite::Dispatch, 2, FaultKind::DeviceLost));
exec.watchdog().set_limit(Duration::from_millis(200));
```

## Definition of done (lavapipe, `LP_NUM_THREADS=2`)

| Item | Result |
|---|---|
| Each injected fault maps to its GpuError | yes: 6 sites x {OutOfMemory, Validation, Unsupported, Cancel, Stall 600 ms with a 250 ms watchdog} through the engine's `run_node` in strict mode: each gives its error (`OutOfMemory`, `Validation`, `Unsupported`, `Cancelled`, `Timeout`), `Corrupt` at readback gives `NonFinite`, `DeviceLost` its own test; the device is usable after each (`each_injected_fault_maps_to_its_gpu_error`) |
| After a simulated loss the next job runs on a new device; a second loss turns the executor off | yes: device destroyed at the first dispatch -> `DeviceLost`, 1 loss, 1 re-creation, new `Arc<GpuDevice>`, the next job gives the CPU bits on it; the new device destroyed between jobs -> next job `DeviceLost`, off; later jobs end at once; the callback saw both events |
| A stalled checkpoint ends in Timeout | yes: injected 500 ms stall at a checkpoint with a 200 ms limit -> `Timeout` after 500 ms; a real strip of about 225 ms on the device with a 50 ms limit -> the bounded wait times out -> `Timeout` (job returns after 260 ms, when the queue drained); the same work with the plan's limit finishes |
| The pool never exceeds the budget in a random allocation test | yes: 24 MiB budget, 60 random jobs of 1-6 allocations/uploads (some 28 MiB, over the whole budget), random shrinks; pool bytes checked after every allocation and every job: max 20.1 MiB, 58 hits, 129 evictions, 28 transient; reused allocations read back as zeros, uploads into reused buffers read back exactly. Also a unit property test over 20 seeds x 2000 steps with RAM accounting |
| RAM charging is visible in Budget | yes: lavapipe (software: pool is host memory): 4 MiB during the job after the alloc, peak 7 MiB (4 MiB + 1 MiB pooled buffers, 1 MiB upload staging, 1 MiB readback staging), afterwards exactly the idle pool bytes, 0 after `shrink(0)` |
| Heap query returns a size or unknown without a panic, result in the capability record | yes: `heaps: 1 (VK_EXT_memory_budget yes); #0 16087 MiB device-local (budget 16087 MiB, used ~800 MiB)`; `caps.device_local_heap_bytes = Some(16,868,478,976)`, in the JSON record; Auto budget 2048 MiB; `Unknown` path covered by unit tests |

## Deviations from the plan, and why

- **No watchdog thread.** A thread cannot stop the lane or a Vulkan wait anyway; bounding every
  wait by the time left plus a check at every runtime call gives the same `Timeout` with no
  thread rules involved. A kernel whose own CPU code (`gx.cpu`) never returns is not caught.
- **Out-of-memory retry is per allocation**, not per job: a job closure may have side effects, so
  it is never run twice by the runtime. A job that ends in `OutOfMemory` empties the pool; the
  engine's fallback does the rest.
- **The job that first sees a between-jobs loss fails** (`DeviceLost`) even though the device is
  re-created before it: every loss reaches the engine once, so its count and the runtime's agree.
- **Out of memory is the only fault simulated at the call** (lavapipe over-commits); the other
  kinds take the real device path (invalid wgpu call, `Device::destroy`, real waits).
- Readback staging is created per readback (GP1a's `read_words`) and charged; it is not pooled.

## Contract change requests

None. `docs/gpu-contract.md` is unchanged (`WgpuExecutor` API changes are inside terrane-gpu).

## Edits outside the owned files

- `crates/terrane-gpu/src/executor.rs` (GP1a, M0 closed): the integration hooks, each marked
  "GP1b": device behind `RwLock<Arc<_>>`, caps copy, pool/watchdog/faults/recovery fields and
  accessors, loss handling in `run_with_cancel`, pooled `new_buf` with clear/overwrite and staging
  charge, exact-size bindings, fault sites, watchdog in `check_cancel`/`checkpoint`/job end,
  readback staging charge and `Corrupt`; `shrink` and `status` use the pool and the recovery.
  The scope of GP1b cannot be met without these; GP1a's unit and runtime tests pass unchanged.
- `crates/terrane-gpu/src/device.rs` (GP1a): `heap` field and `heap()`, heap query in `open`,
  `wait_at_most` (`wait` calls it with the old limit).
- `crates/terrane-gpu/tests/faults.rs` (M0 GPU verifier): `a_lost_device_falls_back_and_never_hangs`
  assumed a lost device stays lost forever (no re-creation before GP1b). Four added lines: after
  the first `DeviceLost` job it asserts the re-creation and destroys the new device, so the rest of
  the test (one notice, second loss turns the session off, strict) checks the same as before.

## Known issues

- A kernel stuck in its own CPU code (inside `gx.cpu` or between runtime calls forever) is not
  interrupted; the watchdog reports `Timeout` only when the lane calls the runtime again.
- After a wait timed out, the job still waits for the queue to drain before it returns (bounded
  by the device wait limit, 10 s / 100 s), so no buffer is freed while the GPU uses it.
- `GpuCaps.device_local_heap_bytes` on lavapipe is host RAM (16 GiB here), so Auto picks 2 GiB;
  that is the plan's rule. The app still has to subtract its viewport estimate (GP1a note).
- The re-created device keeps the original caps record; a driver update between losses is not
  noticed (GP2's self-test store handles driver changes).
- The app (`crates/terrane-app/src/gpu.rs`, A0) does not yet call `set_ram_budget` or
  `set_lost_callback`; until it does, staging is not charged in the app and losses are only seen
  through `GpuError::DeviceLost`/`status()`.
- No hardware adapter was tested; only lavapipe.

## Test command

```sh
tools/agent-env.sh GP1b gpu -- cargo test -p terrane-gpu -- --test-threads=1 --nocapture
#   lib 48 tests (GP1a + GP1b units), tests/faults.rs 6, tests/robust.rs 8, tests/runtime.rs 16
tools/agent-env.sh GP1b gpu -- cargo clippy -p terrane-gpu -p terrane-testkit-gpu -p terrane-gpu-kernels --all-targets -- -D warnings
```
