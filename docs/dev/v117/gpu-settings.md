# Terrane 1.1.7: GPU settings, GPU memory limit, and which GPU does what

Source read: `wt-120`, commit 815f8ff (after 1.1.5). Nothing was built or run. "Proved" = read in
the code. "Not proved" = needs a real card or a run.
Paths of crates outside the repo are in `~/.cargo/registry/src/index.crates.io-*/`.

## 0. What 1.1.5 repaired

- 1.1.5 limits the **RAM result cache** only: `terrane-core/src/eval/memory.rs:96-106` (`reserve`,
  `cap`), `:125-192` (watch), started from `terrane-app/src/eframe_host.rs:282`.
- No GPU file changed in 1.1.5: the last commit on `crates/terrane-gpu` or
  `crates/terrane-app/src/gpu.rs` is 4cf2cc2 (layout work). Every item below is still open.
- Side effect that helps: on an integrated GPU the pool is RAM, so `MemAvailable` falls and the
  cache gives way. But the idle GPU buffers themselves are never dropped for this reason.
- The old folders `scratchpad/crash/gpu` and `crash/measure` hold no GPU memory measurement
  (`crash/gpu/p.c` is a CPU page-fill test).

## 1. The settings, from file to use

| Step | Adapter (`perf.gpu_adapter`) | Limit (`perf.gpu_mem_budget`, MiB) |
|---|---|---|
| File and type | `terrane-app-core/src/state/prefs.rs:45` ("Read when the app starts") | `prefs.rs:47` |
| Edited | `terrane-panel-shell/src/settings/performance.rs:162` | `performance.rs:170`, `:444` |
| Promise in the window | `performance.rs:173` "take effect at the next start" | same line |
| Read by the bridge | never | only when a build ENDS: `engine_bridge.rs:1361` |
| App executor | **not passed**: `eframe_host.rs:305-311`, `main.rs:102-108` pass only `args.gpu_adapter`; `ComputeRequest` (`gpu.rs:85-98`) | **not passed**: no field in `ComputeRequest`; `gpu.rs:162-166` leaves `ExecutorOptions::budget` at `None` |
| Command-line flag of the app | `--gpu-adapter` (`cli.rs:77`) | none (the CLI has `--gpu-mem`, `terrane-cli/src/main.rs:96`; README:255 lists it) |
| Build child | gets the name of the adapter IN USE, not the setting: `terrane-panel-build/src/state.rs:793`, `launch.rs:168` | setting minus 256 MiB: `launch.rs:106`, `:175`. Works |
| "Run self-test", "Run benchmark" | the SETTING, else CLI Auto: `performance.rs:260` | not passed |

The prefs are ready in time: `prepare_core` loads them at `eframe_host.rs:281`
(`record.rs:207` -> `state/mod.rs:491`), 24 lines before `open_compute`. In the offscreen path
(`main.rs:102`) the core does not exist yet; read `Prefs::load` there.
The A1 handoff already asked for this (`docs/dev/handoff/A1.md:154`), and the GP1b handoff for the
other two missing calls (`GP1b.md:136`, `:139`).

## 2. Two GPUs: who draws, who computes (NVIDIA + AMD integrated)

**Draws:** `NativeOptions` has the default wgpu setup (`eframe_host.rs:259-268`). egui-wgpu 0.38.1
then asks for `HighPerformance` (`egui-wgpu/src/setup.rs:255`, variable `WGPU_POWER_PREF`); wgpu
sorts discrete before integrated (`wgpu-core/src/instance.rs:575-596`) among adapters that can
present to the surface. So the NVIDIA card draws, if it can present to the window. The terrain
textures of the viewport are on the same device (`render_bridge::install(&mut core, rs)`,
`eframe_host.rs:278`).

**Computes:** a second wgpu device in the same process (`terrane-gpu/src/device.rs:152-170`).
Order: `--gpu-adapter`, `TERRANE_GPU_ADAPTER`, the adapter of the window by name, then the ranking
(`gpu.rs:135-159`). So the NVIDIA card computes too. The setting changes nothing.

When there is no Vulkan at all the window can use OpenGL (README:64); compute then has no device.

**Result:** by default both loads share the memory of one card, and the AMD GPU is idle. A user who
picks the AMD GPU in Settings to relieve the card gets no change at all. Only
`terrane-app --gpu-adapter ...` or the variable works. No control exists for the drawing GPU other
than `WGPU_POWER_PREF=low` (compute then follows it to the AMD GPU).

Not proved: which card really drew on the user's computer. The log line "window: ..."
(`eframe_host.rs:295`) and the Debug window ("Display adapter", "Compute adapter",
`debug.rs:313-319`) tell it. Ask the user for that report.

## 3. Facts about the limit

1. Auto = min(2 GiB, 40 % of the LARGEST device-local heap SIZE), at least 256 MiB
   (`executor.rs:49-54`, used at `:300-302`). Example: 3 GiB card 1.2 GiB; 6 GiB and more 2 GiB.
2. `heap.rs:157-168` already reads budget and usage of `VK_EXT_memory_budget`, but only
   `describe()` shows them. `fill_caps` (`heap.rs:175`) keeps only the size. It is read once at
   open, never again.
3. The comment at `heap.rs:26` is wrong. By the Vulkan specification `heapUsage` is the estimate for
   THIS process, and `heapBudget` is what this process may use, its present use included. wgpu-hal
   reads it that way too (`wgpu-hal/src/vulkan/device.rs:966`: usage + size < budget).
   Free part = budget - usage.
4. `executor.rs:48` says "The app subtracts its viewport estimate before passing a value". The app
   passes nothing. `docs/PLAN.md:592` estimates 0.6-0.8 GB for the viewport at 8K.
5. The limit bounds the buffers that the pool KEEPS. It does not bound one job: a job larger than the
   limit runs alone (`fits`, `executor.rs:141`: `|| used == 0`), its extra buffers are "transient"
   (`pool.rs:253-258`) and go at the end of the job. Reserve = (field inputs + outputs + scratch) x
   bytes of the region (`terrane-core/src/eval/backend.rs:488`); Thermal has 8 scratch layers
   (`thermal.rs:163`), Light Bake 12 (`bake.rs:98`). At 8192 x 8192 one layer is 256 MiB, so with 1 input and 1 output it reserves
   about 2.5 GiB, whatever the setting says.
6. While a build runs the app "shrinks to 256 MiB". That is the pool cap; job reservations keep
   using the full limit (`executor.rs:481`), because `shrink` does not touch `GpuBudget`
   (`pool.rs:378`).
7. `status().budget_bytes` is `budget.limit()` (`executor.rs:612`), not `pool.limit()`
   (`pool.rs:404`). The Debug window therefore shows the old limit after a shrink. The unit test
   (`engine_bridge.rs:2985-3015`) does not see it: the mock returns the shrink value
   (`terrane-core/src/eval/backend.rs:914`), the real executor does not.
8. After a build ends: setting 8192 -> cap 8 GiB, but the limit stays Auto (at most 2 GiB). Setting
   256 -> 256 MiB really holds, from the end of the first build on. So the setting works by
   accident, for small values, after a build.
9. wgpu's block allocator is outside the count. Both devices use `MemoryHints::Performance` (the
   default; `device.rs:164-169`): the first small device buffer takes a block of 128 MiB, the next
   blocks 256 MiB; for host-visible memory 64 / 128 MiB (`wgpu-hal/src/lib.rs:445-450`,
   `gpu-allocator/src/lib.rs:424`). The last block stays also when empty
   (`gpu-allocator/src/vulkan/mod.rs`, `free`).

## 4. Items

### G1. Settings reach the app's executor (S-M) - do first
- **Problem / proof:** section 1. **Effect:** two controls in Settings do nothing for the preview.
- **Repair:**
  - `gpu.rs:85-98` `ComputeRequest`: add `setting_adapter: Option<String>` and
    `budget_mib: Option<u64>`.
  - `gpu.rs:135-159`: order = flag, variable, setting, window adapter, ranking. Put this in a pure
    function `attempts(req, env) -> Vec<AdapterChoice>`. A SETTING that finds no adapter (card
    removed, driver renamed) must fall to the window adapter with a note. Today a selector that
    fails gives one attempt and then no GPU at all (`gpu.rs:153`); keep that for the flag.
  - `gpu.rs:162-166`: `budget: req.budget_mib.map(|m| clamp_budget(m.saturating_mul(1 << 20)))`.
  - `eframe_host.rs:305`: fill from `core.app().prefs.perf`. `main.rs:102`: from
    `Prefs::load(args.config_dir or config_dir())`; do not show its warning twice.
  - `cli.rs`: add `--gpu-mem` to the app, same parser as the CLI.
  - `engine_bridge.rs:1361`: lift the cap with `u64::MAX` when the build ends; the limit is right
    now. (Else a changed setting takes effect at a build end, against the text "at the next start".)
  - `gpu.rs` notes: one line "compute: GPU memory limit N MiB (setting | auto)".
- **Risk:** the budget is not an input of the planner (`backend.rs:392-470`), so it cannot move a
  node between CPU and GPU. No terrain change from the limit. The adapter is different: if a user has
  a stored adapter that was ignored, the preview now runs GPU kernels on another card. README:268-271
  states that vendors differ inside the kernel tolerance. No algorithm changes and the cache is safe
  (`device_hash`, `gpu/types.rs:355`, is in the backend tag). Say it in the changelog. CPU is
  bit-identical.
- **Measure:** before: prefs.json with `gpu_mem_budget: 256` and `gpu_adapter`; read the log and
  `status().budget_bytes` -> 2 GiB on lavapipe. After: 268435456.
- **Tests:** `attempts` table (flag > variable > setting > window; missing setting adapter falls
  back; missing flag adapter does not); `open_compute` on lavapipe with 256 MiB ->
  `budget_bytes == 256 << 20`; prefs file -> request; `set_build_running(true/false)` keeps it.
- **New words:** none in the window. New flag `--gpu-mem` for the app.

### G2. Auto uses the free part of the GPU memory (M)
- **Problem / proof:** section 3, facts 1-4. **Effect:** with a game, a browser or a video program on
  the card, or with the 8K viewport of Terrane itself, the pool keeps up to 2 GiB that the card does
  not have. The driver then moves memory to RAM (slow) or a device is lost. Not proved on hardware.
- **Repair:**
  - `heap.rs`: correct the comment at :26. Add `HeapInfo::free_device_local()` = for the heap of
    `largest_device_local`: `budget.saturating_sub(usage)`, `None` without the extension or when
    budget is 0.
  - `executor.rs:49`: `auto_budget(size, free)` = min(2 GiB, 40 % of size, free - 1 GiB for the
    viewport), at least 256 MiB. `free == None`: as today. The 1 GiB is a proposal (plan estimate 0.8).
  - Follow it later: only in Auto, before a job and at most 4 times a second, read budget and usage
    again and call `GpuBudget::set_limit` (`executor.rs:127`, exists) and trim idle buffers. The own
    pool is in `usage`, so use free + pool bytes. Split the static part of `query_inner` out: it lists
    all device extensions at each call (`heap.rs:147`). `GpuDevice::wgpu_adapter()` is there
    (`device.rs:213`).
  - Hysteresis: change the limit only for 64 MiB or more, else buffers go and come at each job.
  - `terrane-cli/src/cmd/gpu/info.rs:141-146`: same function, so the CLI shows the same number.
  - Never change a limit that the user set. Never make a node CPU because of free memory.
- **Do not use** wgpu's `memory_budget_thresholds.for_resource_creation` as a quick repair: it turns
  a full card into `OutOfMemory`, and after one retry the kernel is off for the session
  (`backend.rs`, `attempt`). The backend would then depend on other programs. Decide this apart.
- **Risk:** no terrain change (the planner does not read the limit; reused buffers are cleared,
  `pool.rs:4`). More allocations when memory is short: slower, not different.
- **Measure:** lavapipe has no other user of a card. Test the pure function with invented heaps;
  count `PoolStats` hits, misses, evictions, peak (`pool.rs:55-77`) with an injected free value. On the
  user's computer: `terrane gpu info` prints "budget x MiB, used y MiB" for each heap already.
- **Tests:** table for `auto_budget` (3 GiB card with 0.8 free -> 256 MiB; 8 GiB free -> 2 GiB; no
  extension -> old value; BAR heap of 256 MiB ignored); limit falls -> idle bytes fall; same terrain
  bits on lavapipe with 256 MiB and 2 GiB for each kernel.
- **New words:** none.

### G3. GPU memory that is RAM counts as RAM (M)
- **Problem / proof:** `set_ram_budget` has no caller outside tests (`executor.rs:351`; grep). The
  pool of an integrated GPU and all upload and readback staging (`pool.rs:430`) are therefore not in
  the RAM budget. Up to 2 GiB on an integrated GPU, and the same Auto formula sees the RAM heap.
- **Effect:** once G1 works, a user who moves the compute to the AMD GPU puts the pool into RAM, the
  very thing that ran out. **G1 should not ship without G3.** The watch of 1.1.5 sees the lower
  free memory and evicts useful results, while idle GPU buffers stay.
- **Repair:** `ComputeRequest.ram_budget: Option<Budget>`; in `open_compute` call
  `exec.set_ram_budget` right after open and BEFORE `start_selftest` (`gpu.rs:199`).
  `EngineBridge` has one `Budget` for all its engines (`engine_bridge.rs:447`, `:728`): add a getter
  and pass a clone. Same call in the CLI (`terrane-cli/src/main.rs`, `gpu_setup`). When memory is
  short, also `pool.empty_idle()` for a host-memory pool (needs a method on `GpuExecutor` with an
  empty default, or `shrink(256 MiB)` and lift). For an integrated GPU, Auto must also stay under
  the free RAM minus the reserve of `memory.rs:96`.
- **Risk:** charges use `force_guard`, so they do not fail; but a fuller budget can make a CPU step
  meet its limit earlier. Check that tight budgets only evict, wait or tile and never change bits.
  Existing tight-budget tests must run with charges on.
- **Measure:** `ram.used()` before and after a GPU job on lavapipe (host-memory pool): 0 before,
  pool bytes after. `robust.rs:612` has the pattern.
- **Tests:** app executor and engine share the budget (`Budget::same`); shrink gives it back; memory
  short -> idle GPU bytes 0 while the cache is not empty.
- **New words:** none.

### G4. The limit during a build, and an honest number (S)
- **Problem / proof:** facts 6-8. **Effect:** Debug and problem reports show a wrong limit just when
  a build runs.
- **Repair:** `executor.rs:612` -> `self.pool.limit()`. `executor.rs:481`: reserve against
  `min(limit, cap)`. This matters little while one lane runs one job. Give the build child in Auto a
  free-aware limit: with G2 the child reads the card after the app has shrunk
  (today the order is the other way: `state.rs:260` starts the child, `:265` shrinks the app after it, so the
  child can read the card too early; move the shrink before the start and undo it when the start fails.
  An app job in flight frees its buffers later still).
- **Risk:** none for terrain. **Tests:** real executor on lavapipe: shrink to 256 MiB ->
  `budget_bytes` 256 MiB -> lift -> old value.
- **New words:** none.

### G5. Exact name before part of a name (S)
- **Problem / proof:** all choices from the app are names, matched as a part (`adapter.rs:165-171`),
  first in the ranking. "... RTX 4070" also matches "... RTX 4070 Ti". The window name goes the same
  way (`gpu.rs:155`), and the build child too. **Effect:** wrong card on a computer with two similar
  cards. Rare; the user's NVIDIA + AMD pair is not affected.
- **Repair:** in `pick`, for `Name`: first equal names (ignore case), then `contains`. For the window
  adapter prefer an exact match on name + vendor + device (as `reopen_choice`, `recover.rs:110`).
  Two identical cards stay one row in the menu (`performance.rs`, `adapter_options`); leave this.
- **Risk:** none for normal computers. **Tests:** `adapter.rs` table. **New words:** none.

### G6. Say which GPU does what (S)
- **Problem / proof:** Settings shows "In use: ..." for compute only (`performance.rs`,
  `adapter_summary`); the drawing GPU is only in the Debug window (`debug.rs:313`). README:254 says
  the default is "discrete, then integrated"; the app uses the adapter of the window. "Run self-test"
  tests the CLI's Auto choice when the setting is Auto (`performance.rs:260`), which can be another
  GPU than the one in use (example `WGPU_POWER_PREF=low`).
- **Repair:** note under "GPU adapter": "Calculates: NVIDIA ... . Draws: NVIDIA ... ." from
  `cx.gpu.compute` and `cx.gpu.renderer.adapter`. `adapter_args`: setting, else the name of the
  adapter in use. When the setting is not what is in use: "Starts with the next start." Correct
  README:254 and 255 (say what the limit means: memory that Terrane keeps, not the size of one job).
- **Risk:** none. **Tests:** text functions; dump-ui check of the row.
- **New words (need a check):** "Calculates:", "Draws:".

### G7. Smaller first blocks for the compute device (S, measure first)
- **Problem / proof:** fact 9. **Effect:** the compute device holds up to 128 MiB of card memory and
  64 MiB of host memory for a few small buffers, outside the limit.
- **Repair:** `device.rs:164`: `memory_hints: wgpu::MemoryHints::MemoryUsage` (8-64 MiB blocks).
  Large buffers (more than a block) get their own allocation in both modes. Leave the window device
  to the viewport topic.
- **Risk:** no terrain change; more driver allocations. **Measure:** `Device::generate_allocator_report`
  (reserved against used bytes; `wgpu/src/api/device.rs:630`, on Vulkan `wgpu-hal/src/vulkan/device.rs:2954`) or VmRSS on lavapipe after open +
  one job, both modes; plus time of `terrane gpu bench` when the 4 cores are free.
- **Tests:** none new beyond the parity suite. **New words:** none.

### Not proposed for 1.1.7
- A setting for the GPU that DRAWS: possible with `native_adapter_selector`
  (`egui-wgpu/src/setup.rs:203`), but a wrong choice can give no window, and it cannot be tested here.
- Compute on the other GPU by default: changes results in the tolerance and is slower on most
  computers.
- Making a job smaller or moving it to the CPU when it is over the limit: changes the backend, so bits.
- Side remark for the speed topic: the app passes `eval_pool: None` (`eframe_host.rs:309`), so the CPU
  parts of GPU kernels run on one thread; the CLI passes its pool (`terrane-cli/src/main.rs:332`).
  The app's pool changes with the thread setting (`engine_bridge.rs:728`), so this needs care.

## 5. Order and what must be measured

Order: G1 + G3 together, then G4 and G5, then G2, G6, G7.

On the user's computer only (ask for text, no build needed): `terrane gpu info`, and the Debug report
with an 8K preview open. It gives the heaps, budget, usage, both adapter names and device losses.
Open questions: does the NVIDIA driver give useful budget values there; how large is the device-local
heap that the AMD driver reports for its RAM; did a device loss come before or after the RAM ran out.
Also check that the drawing GPU is the one the monitor is on; if not, the desktop copies each frame.
There is NO proof that GPU memory caused the crash; this topic removes a possible part of it.
