# 1.1.7 "Swift Current": CPU memory

Read only. Source: wt-120 (branch claude/v1.1.6-volcano, 815f8ff); the export from claude/v1.1.6-join (7501a1e). Nothing was built or run.
Paths are below `crates/`. `core` = `terrane-core/src`. Marks: PROVED = read in the code; COUNTED = bytes added up from the code;
OLD = measured earlier on 1.1.4 or before; MEASURE = not known, must be measured.

## What 1.1.5 repaired
- Memory watch, 4 times a second (`core/eval/memory.rs`): cap = used + available - reserve; reserve = a fifth of the RAM, 1 to 8 GiB. It evicts the cache and calls `malloc_trim`.
- Large blocks go back to the system (`core/eval/heap.rs:22,31`).
- Started in two places only: `terrane-app-core/src/engine_bridge.rs:758` and `terrane-cli/src/cmd/build.rs:198-200`.
- cgroup v2 limits count (`memory.rs:109-113` reads only the `0::/` line).
Still open: everything below.

## Old measurements (1.1.4, 4 threads, CPU, 16 GB machine; crash/cpu-memory/res.jsonl)
| Run | Peak | End |
|---|---|---|
| eval mountain-range node 5, 1024 | 2.13 GiB | stopped at 41 s, so a lower bound |
| same, 2048 | 8.66 GiB | stopped at 240 s, lower bound |
| same, 2048, MALLOC_MMAP_THRESHOLD_=1 MiB | 8.27 GiB | stopped at 240 s |
| same, 4096 | 9.3 GiB | finished, 339 s |
| build mountain-range 2048, budget 1 GiB | 1.46 GiB | finished, 277.6 s |
| build 8192, 3-channel image, budget 2 GiB | 5.95 GiB | killed |
Older, docs/perf/final/README.md (under load): alpine 2048 build 8.72 GiB; light 16384 10.71 GiB; mountain 8192 killed at 11.66 GiB.
Real peak was 0.64 to 5.2 times the plan's peak. The planner changed since; these are reasons to measure again, not today's numbers.

## M1. `terrane eval` has no memory protection. Size S
- Problem/proof (PROVED): `terrane-cli/src/main.rs:190-201` `runtime()` makes `Budget::new(default_limit())` = half of MemTotal (`core/eval/budget.rs:193`). No watch, no heap setting. Eval path: `terrane-cli/src/cmd/eval.rs:252,271,916`.
- Effect: one eval can fill half the RAM with kept results, plus node scratch, whatever other programs use. Same risk as the crash.
- Repair: start `give_back_large_blocks()` and the `MemoryWatch` once in `runtime()`, keep the watch in the setup struct, remove the pair in build.rs:198-200 (two watches of one budget would disagree). Optional: `--mem-budget` for eval, the same word that build has.
- Risk: no terrain change. A lower cap can cause M3, so do M3 in the same change.
- Measure: `VmHWM` (scratchpad/memrun.py) of eval mountain-range node 5 at 1024 and 2048, before and after, with 3 GB taken by another process.
- Tests: setup of eval has a watch; fake `Memory` (as `core` tests/memory_pressure.rs); output hash is equal with and without a low cap.

## M2. One eval keeps every intermediate result. Size M
- Proof (PROVED): `core/eval/exec.rs:595` inserts every stored step into the cache; `Held::drop` (exec.rs:349-355) only removes the pin. Same in the sequential executor, `core/eval/engine.rs:2290-2296`. Entries leave only when the budget is full. Requests up to 4096 px run direct, so each entry is a full field: at 4096, 64 MiB per channel, 256 MiB for a colour.
- That this is the main cause of the 8-9 GiB is an INFERENCE: the allocator setting changed 8.66 only to 8.27 GiB. MEASURE with `Cache` bytes and `Budget::peak`.
- Effect: a command that ends after one picture needs several times the memory it must have.
- Repair: a one-shot flag in `EvalOpts` (default off). In direct mode, remove the entry (or do not insert it, hold it with the existing guard) when its last consumer is done. In tiled mode keep `prepare`, context and world steps, drop tile steps. Set it in `terrane eval` and in the color image export (M9). `bypass_cache` is not a repair: `core/eval/tiled.rs:956` uses it to skip the shared steps, so tiles would repeat them.
- Risk: no change of values or keys. A step used by two targets of one request must stay until both are done; a wrong count costs time (it runs again), not values.
- Measure: peak budget bytes, step run count (must be equal), VmHWM.
- Tests: step runs equal with flag on/off; peak bytes of a chain of 10 nodes is at most about 3 fields; hashes equal for 1 and 4 threads.

## M3. Low free memory can make a node or build fail. Size S/M. Do it first
- Proof (PROVED): `Budget::limit()` is min(set limit, cap) (`core/eval/budget.rs:63-65`), and the cap can fall to 1 GiB. `try_alloc` (`core/eval/engine.rs:1172-1181`) returns `OutOfBudget` when `charge_evicting` cannot fit the output, and `check_finished` (engine.rs:1219-1227; prepare: 2411) fails the step. Tiled: `core/eval/tiled.rs:1468-1474` ends the whole request when `ecache.insert` is refused. The comment in exec.rs `try_reserve` says the same: "a failure shows later as OutOfBudget".
- Other places already force the charge (`Charge::new` tiled.rs:684-692, `hold_value` engine.rs:2302), so the rule is not the same everywhere.
- Effect: "Not enough memory" on a node (`terrane-app-core/src/failure.rs:350`) or a stopped build because a browser took memory for a moment. How often: MEASURE.
- Repair: the cap decides eviction and how many jobs start. For memory that a running step must have, evict, then judge against the set limit only (`Budget::set_limit_only()` or `charge_evicting` with a hard limit), and force the charge if only the cap is in the way. Assembled inputs in tiled.rs:1468: hold by guard in place of failing.
- Risk: values do not change; steps that failed now finish. The peak can go above the cap by the jobs that run, so the number of jobs must fall (the gate does that, exec.rs:226).
- Measure: count of OutOfBudget and forced charges with a fake cap of 1 GiB.
- Tests: cap below one output -> result equals the result without a cap; set limit below one output -> still `OutOfBudget`.

## M4. cgroup v1 limits are not seen. Size S
- Proof (PROVED): `core/eval/memory.rs:109-113` reads only `0::/`. This machine has v1: `4:memory:/process_api/...` in /proc/self/cgroup. `default_limit()` knows no group limit at all, v1 or v2.
- An earlier read showed `memory.limit_in_bytes` 14338281472 at this group's level; the root file reads 9223372036854771712 = no limit. So all parent folders must be walked.
- Effect: in containers on older systems Terrane can be killed although the watch runs. The user's Bazzite has v2, so this is not his crash (INFERENCE from the distribution).
- Repair: parse `N:...memory...:/path`; walk up under /sys/fs/cgroup/memory with memory.limit_in_bytes, memory.usage_in_bytes, `total_inactive_file` of memory.stat; take the smallest free. A huge limit drops out with `min`. `default_limit()` = half of min(MemTotal, group limit), for v2 too.
- Risk: none for terrain. A smaller limit changes the tile and worker plan of a build in a container; tile results must be equal by the existing tile tests.
- Tests: fake folders like `the_limit_of_a_process_group_counts`: v1, v1 without limit, both, nested.

## M5. A run stays slow after a short lack of memory. Size S
- Proof (PROVED): `MemoryGate::new` takes `budget().limit()` with the cap in it at the start (`core/eval/exec.rs:183-185`, used at :959 and :1064). `try_reserve` (:226) applies the present cap again. So a cap that was low at the start holds for the whole run.
- Effect: fewer jobs than possible until the end of a long build.
- Repair: build the gate from the set limit without the cap. `try_reserve` already does the rest.
- Test: gate made at cap 1 GiB, cap raised, more jobs are admitted. Measure: jobs in flight. Values do not change.

## M6. Reserved memory is far from real memory. Size M
Rule: mem_layers x widest output channels x padded region x 4 B (`core/eval/exec.rs:79-115`).
| Node | Reserved | Real (COUNTED) | Place |
|---|---|---|---|
| Climate, tile | 216 B/px (4096: 3.4 GiB) | 56 B/px (0.88 GiB) | terrane-nodes-climate/src/climate.rs:150-153, common.rs:350-431 |
| Weather State | mem_layers 9, same form | MEASURE | weather_state.rs:148 |
| Lava Flow prepare | 48 B/cell | about 115-195 B/cell; at 4096 2-4 GB for about 1 GB | packs/terrane-pack-landform/src/lava_flow.rs:226, 462-489 |
| Hydraulic prepare | 56 B/cell | about 100-140 B/cell (estimate by reading) | packs/terrane-pack-erosion/src/hydraulic.rs:468-470, stream.rs:314-331, 537-591 |
| Thermal | mem_layers 10/8 | has i64 layers and copies, MEASURE | thermal.rs:165,190 |
- Also PROVED: node vectors are never charged; the size of the kept `prepare` state is not reserved; the plan ADDS channels and mem_layers (`core/build/plan.rs:922,983`) while the gate MULTIPLIES. So plan and run disagree.
- Kept state (COUNTED): Hydraulic 36 B/cell, 40 with uplift (hydraulic.rs:507-545): above 2.4 GiB at 8192. Lava Flow 24-32 B/cell (lava_flow.rs:1146).
- Effect: too high -> good cached results are thrown away and jobs wait (slow). Too low -> memory peaks above the limit (danger).
- Repair: an added `Node` method with bytes for prepare, state and tile, default = today's rule; true numbers for these five nodes; one function used by the gate and the plan.
- Then smaller scratch with equal bits: Lava Flow writes straight into the output fields (lava_flow.rs:1574-1607, about 24 B/px less); wear/deposit of Hydraulic from delta and uplift (hydraulic.rs:1001-1008, 8 B/cell less, needs a bit test). Never change f64 to f32: that changes terrain.
- Risk: only order and number of jobs change. Tile layout of builds may change where the plan uses the number; run the tile equality tests.
- Measure: counting allocator in a test binary, peak per node at 256, 512, 1024; compare with the declared bytes.
- Test: declared is 1.0 to 1.5 times the measured peak for the listed nodes.

## M7. Unused outputs are computed and kept. Size M/L
- Proof: `StepBackend::wants()` is true for every declared output (`core/eval/engine.rs:1129-1131`). Climate with one used output keeps 56 B/px in place of 4 (4096: 896 for 64 MiB). Also Hydraulic, Lava Flow, Relief Shade.
- Repair, first step: with the one-shot flag of M2, drop outputs that no step reads right after eval. Second step (later): a real `wants` with the output set in the key.
- Risk: none for values in step 1. Step 2 can make the preview compute again when the user views another output; do not do that in 1.1.7.
- Measure: cached bytes per step. Test: the used outputs have equal hashes.

## M8. Large eval pictures are held twice, and more than twice when written. Size M
- Proof (PROVED + COUNTED): `core/eval/tiled.rs:1073` drops the charges of the tiles, then `assemble(&self)` (:415) makes the full image while all tiles live. Colour at 8192: f16 tiles 0.5 GiB + f32 image 1 GiB; at 16384 (MAX_RES, eval.rs:57) 2 + 4 GiB, not charged. Then `terrane-core io/image_out.rs:422-468` `encode_field` makes the rgba8 image and the whole file; for EXR about 24 B/px more.
- Repair: an assemble that consumes tiles and keeps the charge until each is freed; for PNG, `terrane eval` writes rows from tiles with the `PngRowWriter` that builds use (`core/build/export.rs:799-834`). Empty the cache before encoding.
- Risk: pixels equal. PNG file bytes can differ if row filters or chunk sizes differ: compare pixels, or keep the same encoder settings.
- Measure: counted bytes at 8192 with a light graph; VmHWM. Test: decoded pixels equal; peak extra bytes below two rows of tiles.

## M9. Export color image with relief and waves. Size M/L
- Place (join branch): `terrane-app-core/src/map_style/export.rs:211-285`, relief.rs:95-157, water_look.rs.
- PROVED: `evaluate_field` (generate.rs:1239) calls `Engine::evaluate`, the direct one-step-at-a-time path (engine.rs:1920), also at 8192. So all fields are full size; no tiles.
- COUNTED at 8192 x 8192:
  colour f32 1 GiB; water maps 5 B/px 0.31 GiB; each lava mask 0.25 GiB; paint work 15 B/px 0.94 GiB; copy for lava 1 GiB; each Relief Shade output 20 B/px 1.25 GiB, two of them, plus Blur and Occlusion: about 4.3 GiB pinned at the worst moment, on top of the colour chain (1 GiB per layer).
- Already good in 1.1.6: this work is charged (`reserve`), and `forget` removes the second copy. Open: the encoding is not charged and the cache is not emptied before it (:275). Without waves the cached copy stays (`forget` runs only in the waves branch).
- Effect: about 6-8 GB for one 8192 picture (estimate, MEASURE); on 16 GB computers it is slow or fails (M3).
- Repair in steps:
  1. S: `forget`, charge and empty the cache before encoding in all cases; one-shot flag (M2); drop the unused shade output (M7).
  2. S: keep a copy only of pixels with lava, not of the whole image.
  3. M: write PNG rows to a temporary file, then rename.
  4. L: evaluate and paint in f32 bands. Paint needs the shore distance and blurs over the whole image, so the maps stay whole and only the colour is in bands.
- Do NOT use the f16 tiles of the tiled path here: that changes pixels.
- Risk: no terrain change; pixels must be equal. Measure: `Budget::peak` and VmHWM at 2048 and 4096, scaled by pixels; 8192 once, alone. Test: decoded pixels equal for relief x waves x lava, 1 and 4 threads.

## M10. The build's tile cache is outside the budget. Size S/M
- Proof (PROVED): `core/build/driver.rs:974` gives the store a RAM cache of min(2 GiB, budget/8) (`plan.rs:954`). `core/tile/store.rs` contains no budget or charge. The memory watch cannot shrink it.
- Effect: up to 2 GiB stays while the computer is short of memory. The plan does count it.
- Repair: let the watch call a `shrink` of the store (drop clean tiles; they are on disk), and charge the bytes.
- Risk: more disk reads, equal values. Tests: ram_cap lowered during a run, equal tiles. Measure: hits, bytes.

## M11. Thread count and memory. Measure first; repair S
- PROVED: eval uses all cores; the tile window equals the threads (`tiled.rs:867`). Each tile in flight holds inputs, outputs and scratch.
- MEASURE: peak for 1, 2 and 4 threads. If M6 is right, the gate bounds this by itself.
- Repair if needed: window = min(threads, budget / largest tile job). No values change (tests for 1 and 4 threads exist).

## M12. Very large maps are not measured. Size M (work, little code)
Plans exist for 2048, 4096 and 8192 only. Today's plans fill the whole budget at 8192 for most templates (7.86 of 7.86 GiB), so any error in M6 goes straight above the limit.
Table to make when the cores are free, one run at a time, with memrun.py and a budget:
| Case | Sizes | Read |
|---|---|---|
| light graph, build | 8192, 16384 | plan peak, VmHWM, budget peak, forced jobs |
| mountain-range, build, budget 4 GiB | 4096, 8192 | same |
| island-with-climate, build | 4096, 8192 | same |
| lava example, eval | 1024, 2048 | same |
| small region of a 65536 build | one block | same, extrapolate per block |
| color image export, relief + waves | 2048, 4096, 8192 | same |
Goal: VmHWM at most 1.25 times the budget. Correct the doc text at xtask/src/explainer.rs:737 (6.0-8.7 GiB for a 4 GiB budget) with the new numbers.

## Hypothesis, not proved
`Data::bytes` (core/data.rs:121) counts a shared (Arc) field once per cache entry. A pass-through step may be counted twice and cause early eviction. Check with a test before any work.

## Order
M3, then M1 + M4 + M5 (one small change set) -> M12 "before" numbers can run at any time before M2 -> M2 + M7 step 1 -> M9 steps 1-2 -> M6 -> M8 + M9 step 3 -> M10. M9 step 4 only if the numbers demand it. M11 after M6.
New words for the user: none; optional `--mem-budget` on `terrane eval` (exists for build).
