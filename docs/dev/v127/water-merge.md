# The old water work (claude/v1.2-water) and 1.2.7: what to take

Marks: **[CODE]** seen in the code or in git. **[ASSUMPTION]** my judgment, not tested. No web source was needed.
Paths are below `crates/`, if not said otherwise. `W:` = the old water branch at 8645017. `R:` = release 1.1.6 at 551e931 (= released 1.1.6; `git diff 551e931 567cca0` is empty).
Nothing was built or tested. No file or branch in the two code folders was changed (`merge-tree` only adds loose git objects that nothing uses). The 1.1.7 branches were read in a temporary copy that is deleted.

## 1. Answer

1. **Take the work up to f8cd4b1. Do not take 8645017.** [CODE] Everything useful in 8645017 is already in 1.1.6, and there it is newer.
2. **Salt water is not in 1.1.6 at all.** [CODE] `grep` for salt_water, salt_lake or "salt lake" in R finds only one constant for sea water in `terrane-climate`. All five earlier commits are still needed.
3. **Shortest safe way:** start `claude/v1.2.7` from the finished 1.1.7 join, then `git merge --no-commit f8cd4b1`. One round of conflicts:

| Merge into | Files with conflict | Text places |
|---|---|---|
| 8645017 + 1.1.6 (whole branch) | **21** | 74, and 4 pictures |
| **f8cd4b1 + 1.1.6** | **9** | **10**, and 4 pictures |
| f8cd4b1 + 1.1.7 join at 55234b5 | 9 (the same) | 10, and 4 pictures |
| f8cd4b1 + 1.1.7 view branch efca03a | 11 | 12, and 4 pictures |

[CODE] All with `git merge-tree --write-tree`. **55234b5 is not the full 1.1.7:** `-view`, `-gpu-reset`, `-gpu-settings` and `-goldens` were not in it when I looked. The view branch adds two easy conflicts, so expect 11 files.

4. **A clean merge is not enough.** Section 5 lists 8 places where git sees no conflict, but the result would be wrong or would change old projects.

## 2. Each commit

| Commit | What it is | In 1.1.6? | For 1.2.7 |
|---|---|---|---|
| 4a74c39 | Salt Water output, salt lakes from the climate, water colors in Palette Map, Photo Gradient and Water Tint | No | **Needed** |
| dd9eee1 | The 3D view shows salt and fresh water in different colors | No | **Needed** |
| 467dea2 | Only the merge of dd9eee1 (same 12 files, no own change) | No | Comes with the merge. Do not cherry-pick it |
| 2808921 | Tests, help pages, pictures for 4a74c39 | No | **Needed** (texts, tests). Pictures: make new |
| 566248e | Faster plan for missing nodes. No change for the user | No | **Needed.** Goes in with no conflict [CODE]. The new wires make the search larger [ASSUMPTION] |
| f8cd4b1 | Colors follow the water depth: light at the shore, dark in deep water | No | **Needed**, but its start values need a change (section 5, point 1) |
| 8645017 | Lake repair, Show relief, Land heights, new template layout | **Yes, newer** | **Throw away** |

How 8645017 came into 1.1.6 [CODE]: becc911 (lake repair, Land heights), 1ee082f (Show relief), then ce1c100, 22ea044, ac3c5b1 and others repaired it. So R is the better version of the same work.

## 3. Each file

### 4a74c39 (18 files)

| File | State |
|---|---|
| `packs/terrane-pack-water/src/salt.rs` (new), `src/lib.rs` | Needed. No conflict |
| `packs/terrane-pack-water/src/bodies.rs` | Needed. **Conflict:** 5 places, all with the Lava input of 1.1.6 |
| `packs/terrane-pack-water/tests/nodes.rs` | Needed. **Conflict:** 2 places, keep both |
| `packs/terrane-pack-color/src/common.rs`, `photo_gradient.rs`, `water_tint.rs` | Needed. No conflict |
| `packs/terrane-pack-color/src/palette_map.rs` | Needed. **Conflict:** 1 place (`use` list) |
| `packs/terrane-pack-life/src/masks.rs`, `tests/fixture.rs` | Needed (Mask Split gets Salt water; 19 outputs become 20) |
| `terrane-core/src/maskset.rs`, `docs/node-contract.md` | Needed: new fixed key `salt_water`. See section 5, point 6 |
| `terrane-nodes/tests/combine_rules.rs` | Needed |
| `assets/guide/chains.json` | Needed. Two new links (Salt water, Fresh water to Palette Map) |
| `docs/names.md`, `docs/nodes/color.md` | Needed. No conflict |
| `docs/nodes/water.md` | Needed. **Conflict:** 1 place, keep both |
| `CHANGELOG.md` | Text needed, **conflict.** Write it again under 1.2.7 |

### dd9eee1 = 467dea2 (12 files)

| File | State |
|---|---|
| `terrane-app-core/src/engine_bridge.rs`, `view_pair.rs` | Needed. No conflict, also with 1.1.7 join and view |
| `terrane-app/src/render_bridge.rs` | Needed. **Conflict only with 1.1.7 view:** 1 place (`use`), keep both |
| `terrane-view/src/water.rs` | Needed. **Conflict only with 1.1.7 view:** 1 place. Keep `has_kinds`, and take the new `view()` of 1.1.7 |
| `terrane-view/src/modes.rs`, `tests/features.rs` | Needed. No conflict |
| `terrane-view/shaders/globe.wgsl`, `overlay.wgsl`, `topographic.wgsl`, `water.wgsl` | Needed. 1.1.6 did not change them |
| `tests/ui/golden/water_view/a/water_on.png`, `b/water_on.png` | Old pictures. Make new ones after the merge |

### 2808921 (14 files)

| File | State |
|---|---|
| `packs/terrane-pack-color/benches/color.rs`, `packs/terrane-pack-water/tests/nodes.rs` | Needed |
| `panels/terrane-panel-sidebar/tests/connect_inputs.rs`, `terrane-app-core/src/wiring/tests.rs`, `wiring/suggest/tests.rs` | Needed |
| `docs/nodes/color.md`, `life.md`, `water.md` | Needed |
| `CHANGELOG.md` | Write again |
| 4 template pictures, `docs/nodes/examples/color.water_tint.png` | Old. Make new ones |

### 566248e (2 files)

`terrane-app-core/src/wiring.rs`, `wiring/missing.rs`: needed. No conflict with 1.1.6 or 1.1.7.

### f8cd4b1 (18 files)

| File | State |
|---|---|
| `packs/terrane-pack-color/src/common.rs`, `palette_map.rs`, `photo_gradient.rs`, `water_tint.rs`, `benches/color.rs` | Needed |
| `assets/guide/chains.json` (Water depth to Palette Map), `combine_rules.rs`, three wiring tests | Needed |
| `docs/names.md`, `docs/nodes/color.md` | Needed |
| `CHANGELOG.md` | Write again |
| 4 template pictures, `color.water_tint.png` | Old. Make new ones |

### 8645017 (65 files): take none

| Files | State |
|---|---|
| `packs/terrane-pack-erosion/src/hydraulic.rs`, `tests/fixture.rs`, `terrane-gpu-kernels/src/erosion_tile.rs`, `terrane-app-core/src/generate.rs`, `generate/tests.rs`; 5 pictures (3d-picture, layered-erosion, life-and-civilization, mountain-range, topographic-map) | Same bytes in 1.1.6 |
| `packs/terrane-pack-erosion/src/stream.rs`, `docs/nodes/erosion.md` | 1.1.6 is newer: a soft Area mask fades out in lakes |
| `packs/terrane-pack-color/src/common.rs`, `palette_map.rs`, `docs/nodes/color.md` | The Land heights part is in 1.1.6. The rest is only the join with the water colors |
| `terrane-app-core/src/action.rs`, `import.rs`, `map_style/{export,inverse_grey,mod,relief,tests}.rs`, `panels/terrane-panel-sidebar/{src,tests}/export_color.rs` | 1.1.6 is newer: Show waves, lava, repairs |
| `docs/names.md` (3 rows), `CHANGELOG.md` | 1.1.6 has newer texts |
| 17 `.terrane`, 17 `.tspec`, `templates.py`, 4 other pictures | Old. The layout moved because Palette Map is taller with 3 more inputs. **Do not copy: make them again** with `assets/templates/src/templates.py` after the merge. Keep the Range of 1.1.6 |

One trap: 8645017 sets Range of *Island with climate* to Land heights. 1.1.6 went back to World heights on purpose (262f197, `ux/APPROVED.md` line 177).

## 4. Conflicts of the full merge (8645017 with 1.1.6)

[CODE] Number of places in each file:

`CHANGELOG.md` 2 · `assets/templates/src/imported-heightmap.tspec` 1 · 4 template pictures · `common.rs` 1 · `palette_map.rs` 1 · `stream.rs` 3 · `bodies.rs` 5 · `terrane-pack-water/tests/nodes.rs` 2 · `export_color.rs` 15 · its test 3 · `action.rs` 5 · `map_style/export.rs` 8 · `inverse_grey.rs` 2 · `map_style/mod.rs` 1 · `relief.rs` 11 (both sides added the file) · `map_style/tests.rs` 12 · `docs/nodes/erosion.md` 1 · `docs/nodes/water.md` 1

57 of the 74 places are in the relief, export and Show waves files (`export_color.rs`, its test, `action.rs`, `map_style/*`). There the answer is always "1.1.6". So the full merge is only work and risk, with no gain.

### How to solve the conflicts of the short way

| File | Do this |
|---|---|
| `bodies.rs` (module text, `use`, inputs) | Keep both. Inputs: Rainfall, Snowfall, Temperature, then Lava, then Masks |
| `bodies.rs` (routing) | Use `route(routing, …)` of 1.1.6 (its lava surface), then `stack`, `salt_bodies` and the `if salt.contains(&true)` part of W. **Do not keep `route(&fl.filled, …)`**: rivers would run through lava |
| `bodies.rs` (functions) | Keep `salt_bodies`, and `lava_cells`, `mostly_lava`, `dry_pool_cells` |
| `tests/nodes.rs` | Keep both fields `climate` and `lava` |
| `palette_map.rs` | One `use` list with the names of both sides and `HEIGHT_RANGE_OPTIONS` |
| `docs/nodes/water.md` | Keep the lines `port rainfall`, `snowfall`, `temperature` and `port lava` in the order of the inputs |
| `CHANGELOG.md` | Take the 1.1.7 side. New section 1.2.7 |
| 4 pictures | Take the 1.1.7 side, then make new ones |

## 5. Places that git does not show

1. **Old projects would change color.** [CODE] W changes the defaults of Water Tint: Rivers `clear` and Lakes `alpine` become `bright_lake` (`W:water_tint.rs:152-153`), and Depth Shading is 1 (`:193`). A project without these values gets the default. The plan says "Old projects do not change" (`res/plan.md`, section 9).
   Repair: keep the old defaults, set Depth Shading to 0, and use `.start(…)` for new nodes. This exists for exactly this case (`R:terrane-core/src/params.rs:187-189, 246`; used in `R:river.rs:76`).
   If the new defaults stay, `impl_version` of Water Tint must go up (contract rule 9). W did not do that.
2. **Show waves turns a salt lake into sea with surf.** [CODE] `R:map_style/water_look.rs:232` cuts the water type to 0..3, so 4 (salt lake) becomes 3 (sea). Add a fifth kind: color of the sea, no surf, no foam. The coast lines of Old map and Inverse grey use "1.5 or more" (`R:old_map.rs:144`), so they stay right.
3. **Show waves uses its own water colors** (`R:water_look.rs:1040-1041`). The colors that a user sets for Salt water and Fresh water are then not in the exported image. Say this in the help text, or read the colors.
4. **Show relief does not know the new output.** [CODE] `R:map_style/relief.rs:40-47` lists six water outputs. Add `salt_water`.
5. **Map style Natural changes.** [CODE] `R:map_style/natural.rs:583-593` sets no Salt lakes and no Depth Shading, so it takes the defaults. Set both there. With the repair of point 1 only Salt lakes is left.
6. **One more fixed key.** [CODE] R has 17 keys (`R:terrane-core/src/maskset.rs:12`). W adds `salt_water` = 18. The plan says "The 17 standard keys stay". Advice: accept 18 and correct the plan, because View, Mask Split and Resource Map need it. The key is stored in projects and cannot change later.
7. **Pictures and goldens.** 1.1.7 has its own new goldens (242dc0f, with `water_view/b/water_off.png`). Join them first, then make `water_on` again.
8. **Salt together with lava is not tested.** No test in W has lava, and no test in R has salt. Add one: a dry climate, a lake beside lava, and a crater with a lava lake.

**Good news:** the rule fits correction 8 of `res/check-user.md`. A lake is salty only when no water flows out: less comes in than the air takes (`W:salt.rs:33`). Resource Map can read `salt_water` and does not need its own rule.
**Known limit:** a salt lake keeps its full size. In nature it would be smaller. The help page says so.

## 6. Steps

1. Wait for the full 1.1.7 join with green tests. Check that it contains efca03a, 05b6aee, d81d36f and 242dc0f, or their newer versions.
2. `git switch -c claude/v1.2.7 <join>`
3. `git merge --no-commit f8cd4b1`. Solve the conflicts with section 4.
4. Commit. Then one commit for each of points 1 to 6 of section 5.
5. Make templates, template pictures, the Water Tint picture and the `water_on` goldens again. A person looks at them.
6. Tests: `terrane-pack-water`, `-color`, `-life`, `terrane-core`, `terrane-app-core`, `terrane-view`, `terrane-app`, `terrane-panel-sidebar`, `terrane-nodes` (`names`, `combine_rules`, `hidden_settings`, `templates`), and `cargo xtask names`.
7. Never merge 8645017 later: it would bring the 65 old files back. Keep `claude/v1.2-water` as a record.

**Why not cherry-pick?** Possible: 4a74c39, dd9eee1, 2808921, 566248e, f8cd4b1, in this order. But the pictures and CHANGELOG conflict again and again. One merge gives the same code with one round.
**Why not merge 1.1.6 into the old branch?** 21 files with conflicts, and 1.1.7 comes after that. The old branch also has no use for its last commit.

**Order of work:** steps 2 to 6 come first in 1.2.7. Natural Ways, Resource Map and Settlements all read the water.

## 7. Words that a user sees

"Approved" = the owner said it, in `ux/APPROVED.md`. The column in `docs/names.md` is not proof.

| Word | Where | Approved? |
|---|---|---|
| Salt Water | Output of Water Bodies | **Yes** (line 151). The code writes "Salt water", as all ports of this node |
| Fresh Water | Output of Water Bodies (exists) | **Yes** (line 151) |
| Different colors for salt and fresh water | Water Bodies, Water Tint, palette nodes | **Yes, as a wish** (line 151) |
| Salt water, Fresh water | Inputs and color settings of Palette Map and Photo Gradient; output of Mask Split | Same words, new places. Show to the owner |
| Water depth | Input of Palette Map and Photo Gradient (word exists in Water Bodies) | **No** |
| Water | Group of these settings | **No** |
| Full depth; Full Depth | Palette Map, Photo Gradient; Water Tint | **No.** The depth colors are approved only as an idea (as told in the task; no line found in APPROVED.md) |
| Depth Shading | Setting of Water Tint | **No** |
| Salt lakes; Salt lake | Setting of Water Tint; choice of Water Type | **No** |
| Rainfall, Snowfall, Temperature | New inputs of Water Bodies (words exist in Climate) | **No** |
| Land heights, Show relief, Show waves | Released in 1.1.6 | Yes (lines 162, 166). Nothing to do |

**Sentences, all not approved**

Settings:
- "The color of the sea and the salt lakes. It works when Salt water has a wire."
- "The color of the lakes and rivers. It works when Fresh water has a wire."
- "At this depth the water has its darkest color. It works when Water depth has a wire."
- "The look of salt lake water."
- "Shallow water gets lighter and deep water gets darker. 0 turns it off."
- "At this depth the water has its darkest color."

Reasons for a connection (`chains.json`):
- "Palette Map gives the sea and the salt lakes their own color."
- "Palette Map gives the lakes and rivers their own color."
- "Palette Map makes deep water darker."

Message (approved form, longer list): "Connected: Value, Flow, Salt water, Fresh water, Water depth."

Help pages, new or changed lines:
- `docs/nodes/water.md`: ports Rainfall, Snowfall, Temperature, Fresh water, Salt water, Water type; the part "Salt water and fresh water"; two tips.
- `docs/nodes/color.md`: Salt water, Fresh water, Water depth, Full depth (two nodes each); Salt lakes, Depth Shading, Full Depth (Water Tint); two tips.
- `docs/nodes/life.md`: "White on the sea and on salt lakes. Connect it to Salt water of Palette Map."
- `CHANGELOG.md`: a new text for 1.2.7.

To correct in `docs/names.md`: it marks Salt water and Fresh water as approved also for the inputs and settings of the palette nodes. The owner approved the names as outputs of Water Bodies.

## 8. Questions for the owner

1. The new words and sentences of section 7: yes or change?
2. Old projects keep their water colors, and only new nodes get light blue rivers and lakes. Yes? (Advice: yes.)
3. Shall Show waves use your own Salt water and Fresh water colors? (Advice: later. First only the salt lake repair.)
