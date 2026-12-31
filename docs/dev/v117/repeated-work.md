# 1.1.7 "Swift Current" - needless calculation

Base: committed parts of 1.1.6 at commit 815f8ff in `wt-120`. All paths below are relative to `wt-120/crates/`.
Only reading was done: no build, no test, no app run. "Proved" = follows from the code.
"Measure" = a number or a behaviour that still needs a run. Times such as 10-20 s (Lava Width 50)
and 100 ms (plan) come from the task and the test text, not from a measurement for these notes.

## What 1.1.5 repaired already

- Memory watch (`terrane-core/src/eval/memory.rs`, `terrane-app-core/src/engine_bridge.rs` `watch_memory`): keeps a fifth of the memory free (at most 8 GiB) and drops the oldest results.
  It does not reduce repeated work. It can increase it: a dropped result is calculated again (item H).
- Before 1.1.5 (`8f6446c`): the planner plans a node with many wires once.
- Not repaired: everything below.

## A. Climate: the year runs again for display settings (M, first)

- Problem: Season, Map, Full rain and Full snowfall start the whole model year again.
- Proof: `terrane-core/src/eval/engine.rs:945` `plan_global`, line 960 `prep.params = params.clone()`; `key_of` (:395) hashes all params. `terrane-nodes-climate/src/climate.rs:240` `prepare` calls `run_year` (:247) and only then `season_cells` (:256). The year result holds all four seasons. The help says so too (:128 "Changing any parameter runs the year again").
- Effect: a change that needs only sums over ready data waits for 48 + 1825 model steps.
- Repair:
  1. `terrane-core/src/node.rs`: new default method, for example `fn eval_only_params(&self) -> &'static [&'static str] { &[] }`.
  2. `engine.rs:960`: remove these params from `prep.params` (or set the default) before the key is made. The Eval step keeps all params.
  3. `PrepareCtx` returns an error when `prepare` reads such a param.
  4. Climate: keep `SeasonalClimate` and the land mask in the state; move `season_cells`, `summary_stats` and the map choice to `eval` (:271). A small memo in the state (season, full rain, full snowfall) avoids doing them per tile.
  5. Weather State (`weather_state.rs:212`): only `map` is display-only.
  6. `wind_from` counts only when Wind is "set" (`common.rs` `model_setup`): leave it out of the key else. The general form is to normalise hidden params; do only this one now.
- Memory: state about 1.4 MB instead of 0.4 MB at grid 100; about 23 MB instead of 6.4 MB at grid 400 (calculated from field counts).
- Risk: no terrain change if the same functions get the same inputs. The real risk is a stale result when a param is wrongly listed; the read guard and the test below cover it.
- Measure: number of `prepare` entries in `EvalReport.timings` after a Season change: 1 now, 0 after. Hash of all outputs before and after.
- Tests: conformance rule "for each listed param: prepare is a cache hit, and the bits equal a run with an empty cache"; Climate test with a run counter.
- Size M. User words: none new; the help sentence changes to "Season, Map, Full rain and Full snowfall change at once. Other parameters run the year again." Also `docs/nodes/climate.md:65` and `docs/dev/m5-report.md`.

## B. The same fault in other whole-map nodes (S per node, after A)

Params that `prepare` does not use, but which start it again:

| Node | Params | Place |
|---|---|---|
| Lava Flow | roughness | `packs/terrane-pack-landform/src/lava_flow.rs:1486` (prepare :1182) |
| Hydraulic Erosion, Cut Deepen | mask_depth, incision, droplets, droplet_flow, river_rounds | `packs/terrane-pack-erosion/src/hydraulic.rs:1165,1194-1210,1274,1294,1493` (prepare :772) |
| Thermal, Talus Apron | mask_depth | `packs/terrane-pack-erosion/src/thermal.rs:498` (prepare :301) |
| Wind Sand | ripple_height, ripple_spacing, mask_depth | `packs/terrane-pack-aeolian/src/sand.rs:390-491` |
| Snow | mask_depth, detail | `packs/terrane-pack-aeolian/src/snow.rs:537-571` |
| Glacier Carve | mask_depth, polish | `packs/terrane-pack-ice/src/carve.rs:594,603` |
| Ice flow | crevasse_*, seed, mask_depth | `packs/terrane-pack-ice/src/flow.rs:386-494` |
| River Channel | mask_depth | `packs/terrane-pack-water/src/river.rs:1750` |
| Water Bodies | stream_depth, shore_band (NOT stream_width) | `packs/terrane-pack-water/src/bodies.rs:380,385` (prepare :524) |
| Water Flow | wet_depth | `packs/terrane-pack-water/src/pipes.rs:1146` (prepare :1049) |
| Mineral Staining | amount, preset, colours, salt, rings, crust_slope, guide | `packs/terrane-pack-weather/src/staining.rs:610-625` (prepare :556) |
| Pigment | strength, guide | `packs/terrane-pack-weather/src/pigment.rs:517` |

- `prepare` of most nodes calls `Settings::from_params`, which READS all params. So the read guard of A needs a second form here: planner gives the default value, and the test compares bits for two values of each listed param. Without that test the list is only my reading of the code.
- droplets are the least sure: test before listing them.
- Risk, measure, tests: as A. No user words.

## C. A second solve above the simulation resolution (S/M, needs a decision)

- Problem: with preview resolution 2048 or more and simulation resolution 1024, one edit runs each whole-map node twice.
- Proof: `terrane-core/src/eval/global.rs:72` `supersample`; `engine.rs:639` `context_sources`. A request finer than S takes its inputs from a 2x grid, so the input keys differ and the Prepare key differs.
- At the default settings (1024 and 1024, `terrane-app-core/src/state/prefs.rs:260`) it runs once. So only users with a higher preview resolution, or a lower own simulation resolution on a node, are affected.
- Repair: `preview.rs:427` `ladder_opts` sets a flag when the top rung is finer than S; `context_sources` then uses the 2x inputs from the first rung.
- Risk: the final picture stays the same. The coarse pictures on the way change (they show the final simulation earlier), and the first picture comes later. Owner decision.
- Card pictures must follow the same rule, or they make a third solve.
- Measure: prepare count per edit at 2048: 2 now, 1 after. Test: final bits equal.

## D. Fusion throws away dear results (S)

- Problem: in Noise -> Remap -> Clamp, each change of Clamp calculates Noise again.
- Proof: `terrane-core/src/eval/fuse.rs:29`, :51 `store = false`. The steps are not merged; each still runs, so fusion saves only memory.
- Pointwise and dear (cost table, ns per pixel): Sphere 1100, Lava Tint 550, Volcano 500, Sketch Height 270, Import 180, Floes 150, Noise 120.
- Repair: `fuse()` skips steps with `spec.cost.ns_per_px` at or above a limit (start with 40) when the options are for a preview. Builds stay as they are.
- Memory: one more field per kept step: 4 MB at 1024, 64 MB at 4096. The 1.1.5 watch covers it. Conflict to weigh with the memory team.
- Risk: none for results; storing does not change values.
- Measure: `report.computed` after a change of the last node. Test: Noise counter stays 1.

## E. Strength, Mask and Adjust run the whole node again (M)

- Proof: `key_of` (`engine.rs:395`) hashes strength, mask and adjust; `apply_mask_blend` and the output adjust run after `node.eval` in the same step (`engine.rs`, from about :1660).
- Effect: the Strength slider on a dear node repeats its tile phase. Prepare is not repeated.
- Repair: own step after Eval that does the adjust and the blend, in the present order.
- Risk: same functions, same order, same bits. Warnings of the mask blend must stay at the node. The GPU mask path needs a check.
- Memory: one more stored output, only when Strength < 1, a mask or an adjust is set.
- Measure and test: eval count after a Strength change 1 -> 0; bits equal for all maskable nodes.

## F. Sea level, height range and seed of the world are in every key (M)

- Proof: `engine.rs:1848` `world_bytes` = JSON of the whole `WorldInfo`; `key_of` :409 puts it in each step.
- Effect: a sea level change repeats all nodes, also those that never read the sea level.
- Repair: `NodeSpec` field that says which world values a node reads; default = all. Key holds only those.
- Risk: an undeclared read gives a stale result. Guard: context accessors return an error for undeclared values in tests. Start with the dear nodes only.
- Measure: computed steps after a sea level change on the templates.

## G. Work in progress is thrown away or done twice

- G1 (S). `terrane-core/src/eval/preview.rs:215` `next_generation` always cancels. A new request also comes for viewing another node, pinning, a layer switch and undo of a card move (`dispatch.rs:527,533`, `state/mod.rs:705`). A Climate that is nearly ready then starts at zero, because only finished steps are stored. Repair: keep the running request when its target, companions, options and upstream signature are equal; `after_history` uses `affects_preview` (`edits.rs:214`) of the undone edit.
- G2 (S). `panels/terrane-panel-graph/src/card_preview.rs:301` compares the document revision, so moving a card or changing a note cancels the card pictures. Repair: compare the signatures of the items.
- G3 (M/L). The main preview and the card job can run the same Prepare at the same time; the cache has no table of running work. Repair: table key -> waiters for Prepare steps in `Cache`; a waiter with a cancel must be able to leave, and a cancelled owner must hand over. A first step that costs less: the card job waits while the main preview runs.
- G4 (L). A running Prepare that the new plan also needs goes on. Do it after G3.
- Risk: no result change. G3 and G4 can cause a deadlock; they need a stress test.
- Measure: number of Prepare starts in a script (edit, view, card move, undo).

## H. The cache drops small results that were dear to make (M)

- Proof: `terrane-core/src/eval/cache.rs:172` `evict_one` uses age only. `pin` (:326) does not renew the age, and the inputs of a hit are not renewed. So results early in the chain go first.
- Effect: under memory pressure the next edit calculates the start of the chain again. More frequent since 1.1.5.
- Repair: store the calculation time in the entry; evict by time per byte with age. Smaller first step: renew upstream entries on a hit, and evict states below 32 MB last.
- Risk: no result change. The byte limit must hold as before.
- Measure: evictions and repeated steps for a scripted edit list with a small budget.

## I. Lava Flow with Width 50 (M)

- Proof: `lava_flow.rs:1152` `solve_region` picks finer cells for a small width: 32 m at Width 300, 16 m at Width 50 (world 16 km, S 1024), so 4 times the cells and more steps. My estimate: about 4,300 -> 14,000 steps; `ctx.stat("steps")` gives the true number.
- `simulate` (from :450) makes new outflow buffers in each step and holds six separate arrays.
- Repair without a changed result: first A/B (Roughness no longer solves) and C. Then: reuse the buffers, group the values per cell, no thread hand-over for a single chunk.
- NOT allowed: other cells, other time step, f32. They change the lava.
- Measure: steps, allocations per step, then time of `simulate` alone. Test: hash of all lava fields for Width 50 and 300.
- The gain of the buffer work is not known. Profile first.

## J. "Plan for 200 nodes takes 100 ms" is the missing-inputs plan of the UI (M)

- Proof: `terrane-app-core/src/wiring/missing.rs:401,461`; the test in `wiring/missing/tests.rs:518-542` accepts up to 100 ms, although its comment asks for one frame (16 ms). It runs on the UI thread when a node is selected (`panels/terrane-panel-graph/src/canvas/missing.rs:211`).
- Cause: `Search::sources` (:221) makes the link maps and the reach again for each input in each branch.
- Also: the stored plan is dropped when a card position changes (`canvas/suggest.rs:160-167` compares `pos`), so moving a card makes the plan again. Measure if this occurs in each drag frame or only at the end.
- Repair: make the link maps once, update them when the search adds or removes a wire; keep the reach per node; leave `pos` out of the check for the plan.
- Risk: no terrain change. The proposed plan must stay the same: compare plans for all node types on all templates.
- Measure and test: count of `Links::of` calls; then lower the test limit to 16 ms.

## K. Signatures and edge searches grow with the square of the graph (S/M)

- Proof: `terrane-app-core/src/engine_bridge.rs:359` `node_signature` walks the whole upstream and serialises it; `request_preview` (:792) calls it for each upstream node on the UI thread, in each drag frame. `terrane-core/src/graph.rs:649,663` searches all edges per port; the plan is made again for each rung. `engine.rs:568` `mirrored_target_step` searches lists too.
- Repair: one pass in topological order (own hash + hashes of the inputs); edge index in the graph snapshot.
- Risk: no result change; signatures live only in the session.
- Measure: serialisations per edit at 200 nodes: about N * N / 2 for a chain now, N after. The time is not measured.

## L. One node is calculated on several regions (L, later)

- Proof: the walk key holds the region; users with different borders ask for different regions of the same source.
- Repair: join the regions for CPU steps and crop. Large change in the planner. First count steps per (node, pixel size); do it only if the count is high.

## M. A constant drag can stop all pictures (S)

- Proof: `preview.rs:377` `wait_for_request` starts the 30 ms wait (:39) again at each command. Edits each 16 ms never let it end.
- Repair: a longest wait of about 100 ms.
- Measure: rungs during a scripted drag of 2 s. This item adds work; it is here because it is the same place.

## N. Nodes that see a cancel late (M)

- Proof: check only before and after the full pass: `packs/terrane-pack-ice/src/floes.rs:270-308`, `packs/terrane-pack-color/src/photo_gradient.rs:289`, `packs/terrane-pack-basic/src/blur.rs:76`, `packs/terrane-pack-path/src/distance_field.rs:110`; also the flow routing helpers and the planner.
- The contract says 100 ms (`docs/node-contract.md:250`). Estimate for 150 ns per pixel on 4 cores: 40 ms at 1024, 0.6 s at 4096. The conformance test uses small sizes, so it does not see this.
- Good already: Climate and Lava Flow check in each step.
- Repair: a row helper in `par` with the cancel flag; use it in the nodes above.
- Risk: a cancelled result must never be stored. Test: count of rows done after the cancel.

## Also seen

- `panels/terrane-panel-build/src/state.rs:52,581-597`: the open Build tab plans again after a card move, because it compares the revision (S).
- Previews up to 4096 run independent branches one after the other (`run_outputs`). Topic of another team.

## Order

1. A + B, D, G1 + G2 (large effect, small risk).
2. J, K, M (the UI stays quick).
3. H, N, E, C (C after a decision).
4. F, I, G3.
5. L, G4 only if the counts show a need.

Shared files: A, C, D, E, F change `eval/engine.rs`; give them to one team or do them one after the other.
Changed keys do not harm builds that go on after a stop: the build key comes from the document, not from step keys.
