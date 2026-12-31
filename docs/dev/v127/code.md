# 1.2.7 First Settlers: how the new nodes fit into the code

Read on 2026-12-31. Nothing was built or run; all statements come from reading.

- **Base**: `release 1.1.6` (1.1.6, HEAD 551e931). All paths below are relative to it, unless a line says "the old water branch".
- **the old water branch**: `old water branch` (branch claude/v1.2-water, 8645017).
- Short names: `core/` = `crates/terrane-core/src/`, `app-core/` = `crates/terrane-app-core/src/`, `packs/X/` = `crates/packs/terrane-pack-X/src/`, `climate/` = `crates/terrane-nodes-climate/src/`.
- Marks: [CODE] seen in the code or its docs, [ASSUMPTION] my conclusion or proposal. `~` before a line number = about there. There are no [SOURCE] lines, because no web page was used.

## 0. Short answers

1. **Can Road Network do the trade routes?** Partly. It already draws land roads between Settlements points, with no change. It cannot do sea or river ways, lakes, crossings, harbours, importance or old roads. Take its search code, not the node. See part 4.
2. **Which node works on one fixed grid?** Climate and Weather State. They are the model to copy. But their preview and build inputs are *nearly* equal, not bit-equal. See part 6.
3. **Biggest gap in the contract**: a point has no place for "people" and "year". See part 3.3.
4. **Biggest order problem**: salt lakes, `salt_water` and water type 4 exist only in the old water branch. The 1.2 water branch must be merged first. See part 5.1.
5. **Quick add** already reads help texts. It does not read port names. See part 8.

## 1. How a pack and a node are made

### 1.1 One new node in a pack that exists

The best example is commit `bab9817` (Volcano, Lava Flow, Lava Tint; 41 files). [CODE: `git show --stat bab9817`]

| # | What | Where | Checked by |
|---|---|---|---|
| 1 | Node file: `SPEC`, `impl Node` | `packs/X/<node>.rs` | the compiler, `core/spec.rs` validate |
| 2 | `r.add(..)`, `NODE_COUNT`, id and label lists in the test | `packs/route/lib.rs:25-31, 40-61` | `register_adds_every_node_with_help` |
| 3 | Conformance (rules of the contract) | `check_pack`, `crates/terrane-testkit/src/conformance.rs:274` | pack test |
| 4 | Golden files (`.tgf` and hillshade PNG) | `crates/packs/terrane-pack-X/tests/golden/` | pack test; `TERRANE_BLESS=1` writes them |
| 5 | Speed bench | `crates/packs/terrane-pack-X/benches/` | - |
| 6 | Name row, same label as in the code | `docs/names.md` ("Nodes" table, or "Proposed" ~:315-327) | `crates/terrane-nodes/tests/names.rs:201-236` |
| 7 | Docs section and guide page | `docs/nodes/<pack>.md` | `app-core/guide/pages.rs:590-625` |
| 8 | Example graph | dict in `assets/examples/src/examples.py` (Road Network :682), then `assets/examples/<type>.terrane` | `crates/terrane-cli/src/cmd/examples.rs` ~:362-431 |
| 9 | Example picture | `docs/nodes/examples/<type>.png` | same test |
| 10 | Library group, graph types, uses | `assets/guide/catalog.json` (Road Network :124) | `app-core/guide/catalog.rs` check |
| 11 | Suggested next nodes, default sources | `assets/guide/chains.json` (Road Network :69 and :240) | `app-core/guide/chains.rs` ~:417-593 |
| 12 | Automatic wires, if a special rule is needed | `app-core/wiring.rs`, `wiring/tests.rs` | wiring tests |
| 13 | Snapshot of the nodes that come with a new node | `app-core/wiring/missing/added.txt` | `wiring/missing/tests.rs:269-290`; `TERRANE_BLESS=1` writes it |
| 14 | Tour: one chapter entry and a node in the tour graph | `assets/tour/all-nodes.tour.json`, `all-nodes.terrane` | `app-core/guide/tour.rs:411-430` (each node exactly once) |
| 15 | The number 107 | `README.md:21`; sidebar `tour_card.rs:619-620`; `tests/tour_ui.rs`; `tests/ui/tour_of_all_nodes.jsonl:14,160` | UI tests |
| 16 | Settings that are hidden | `crates/terrane-nodes/tests/hidden_settings.rs` | itself |
| 17 | Combine rule of each optional number or height input | `.combine(..)` in the spec; `tests/combine_rules.rs` | itself |
| 18 | Colours of number outputs | `packs/datamaps/display.rs:56-84` and `stops` :87 | tests in the same file |
| 19 | Change log | `CHANGELOG.md` | - |

[CODE] for all rows (some line numbers marked `~`).

**Docs page parts** [CODE `app-core/guide/pages.rs:1-20`, `page_text.rs:1-45`]:
- `<!-- example: type.id -->`, then the picture line `*Example (`file`): caption*`.
- `<!-- guide-tips -->`: tips that end with a period. A sentence has at most 20 words (`app-core/tutorial/lesson.rs:29`).
- `<!-- guide-page -->`: lines how, effect (one for each setting), port, when, not, similar (max 4), look, try (max 3), with.
- An input and an output with the same id (`masks`, `salt`) need two port lines.

**Example rule**: a node warning makes the example fail. [CODE `crates/terrane-cli/src/cmd/examples.rs:284-297`]

### 1.2 One new pack (more files)

[CODE] for each row:

| What | Where |
|---|---|
| Workspace member | `Cargo.toml:12-14` |
| Workspace dependency | `Cargo.toml:78-80` |
| Fast dev profile of the pack | `Cargo.toml:202, 208` |
| Dependency of the node list | `crates/terrane-nodes/Cargo.toml:19-21` |
| `terrane_pack_X::register(r);` | `crates/terrane-nodes/src/lib.rs:11-36` |
| Docs file in the program, `DOCS: [..; 21]` becomes 22 | `app-core/guide/pages.rs:38`, test `:611` |
| Pack row | `docs/names.md:26-45` |
| Category colour | `Category::of_pack`, `crates/terrane-ui-kit/src/tokens.rs:535-550`; an unknown name gives no colour |
| Category list of a UI test | `crates/terrane-app-core/tests/common/gate_nodes.rs` ~:58 |
| `Cargo.lock` | made by cargo |

- The docs file is found from the first part of the type id (`pack_of(id)`): `resources.resource_map` needs `docs/nodes/resources.md`. [CODE `pages.rs:598`]
- **A pack may not depend on another pack.** [CODE `docs/node-contract.md:224`] Shared helper crates are allowed: `terrane-color`, `terrane-light`. [CODE `packs/route/lib.rs:3-4`]

### 1.3 The library group

- The Library does **not** group by pack. It groups by 8 functions: Make ground; Combine and edit; Erosion and rock; Water, weather and life; Masks and measures; Paths and roads; Color and light; Output and wires. [CODE `assets/guide/catalog.json:3-12`, `app-core/guide/catalog.rs:93-106`]
- The first function of a node decides its group. [CODE `catalog.rs:93`]
- The `category` string gives the colour of the node and the text on the right side of a quick add row. [CODE `tokens.rs:535`, `quick_add.rs:218`]
- A new heading "Resources" needs: one function in `catalog.json`, and the test `functions.len() == 8` at `catalog.rs:210`. Texts that say "eight" must change too. [CODE]
- Cheapest choice [ASSUMPTION]: Resource Map in "Masks and measures", Settlements in "Water, weather and life", Natural Ways and Trade Routes in "Paths and roads". A real new heading is a small extra step.

### 1.4 Icons, help, templates, lesson

- **Icons**: a node row draws a square in the category colour, not an icon. No file to add for one node. [CODE `quick_add.rs:218`; ASSUMPTION that no other list needs one]
- **Help**: `help` of the node, of each setting. An empty help fails the pack test. [CODE `packs/route/lib.rs:54-57`]
- **Template**: `assets/templates/src/<stem>.tspec` and `templates.py` make `.terrane` and `.png`. The list `TEMPLATES: [&str; 17]` is in `crates/terrane-nodes/tests/templates.rs:33`. A template for 1.2.7 makes it 18. [CODE]
- **Lesson**: `assets/tutorials/life-and-civilization.json` exists (12 minutes; forests, towns, fields, roads, border). Steps have `target`, `look_for`, `done_when`. If the template of this lesson changes, the lesson must change too. [CODE for the file; ASSUMPTION for the second part]
- **Map type**: `assets/guide/map_types.json` ~:353 has the type "civilization" that points to the lesson. [CODE]

### 1.5 Names check

- Each registered node needs a row with the same label. A row may be "approved" or "proposed". [CODE `tests/names.rs:201-236`]
- A proposed *option* row also needs an entry in `OPTION_TARGETS` (`names.rs:368`, test `:630`). [CODE]
- `TERRANE_NAMES_STRICT=1` fails on each proposed name that is in use (`names.rs:777-790`). [CODE]
- So "Natural Ways" and "Trade Routes" can go in as "proposed", but a strict release check fails until the owner says yes. Volcano and Lava Flow are "proposed" today (`docs/names.md:72-73`). [CODE]

## 2. Suggestions and automatic wires

- Order of choice: Chain, then same Label, then Required, then Primary, then Kind. [CODE `app-core/wiring.rs:1-52`]
- **Same labels connect by themselves**, big and small letters do not matter, "Mask" never matches. [CODE `wiring.rs:123-135`] Good: Climate "Rainfall" goes to an input "Rainfall".
- **Inputs that never get an automatic wire** [CODE `wiring.rs:264-273`]: optional inputs of a node whose main output is Height; optional Path inputs of a node whose main output is Path. Masks inputs also get none (module docs).
- So the main output matters. If Resource Map has `Height` as main output, none of its optional inputs connect. Make a mask the main output, or add rows to `only` in `chains.json:151`. [ASSUMPTION]
- `content` in `chains.json:234-240` tells the program that drawn towns can stand in for the Towns input. Settlements needs such a row if places can be drawn. [CODE; second part ASSUMPTION]
- **Danger**: Road Network has a Points input "Towns". Any Points output can match it by kind (Mineral Places too). The user then gets roads between mines. [CODE for the rule; ASSUMPTION for the result] Fix: chain rows Settlements -> Road Network and Settlements -> Trade Routes, and a wiring test that ore places do not go there.

## 3. Data kinds

### 3.1 Many outputs

- A node lists its outputs in `outputs`, and sets each with `ctx.set(id, data)`. Water Bodies has 13, Climate 11, Mask Split 19. [CODE `packs/water/bodies.rs:289-303`, `climate/climate.rs:135-145`, `packs/life/masks.rs:105-125`]
- `ctx.wants(id)` says if the request wants an output. Use it to skip work. [CODE `core/ctx.rs:109`]
- `mem_layers` in `cost` tells how many full layers the node holds (Mask Split: 19). [CODE `masks.rs:128`]
- **A `Vector` node may have only Path outputs.** [CODE `core/spec.rs:342-343`] Road Network is Vector. Natural Ways and Trade Routes with Points or Masks outputs must be `Global` (or Halo/Pointwise with context inputs).

### 3.2 Masks sets

- 1.1.6 has **17 fixed keys** [CODE `core/maskset.rs:12-30`]: snow, snow_depth, water, water_depth, fresh_water, sea, sand, sand_depth, ice, ice_depth, debris, debris_depth, trees, vegetation, wear, deposit, flow.
- the old water branch adds an 18th key `salt_water` and an output "Salt water" on Mask Split. [CODE the old water branch `core/maskset.rs:18`]
- All other keys must be `user.<name>`; else `insert` gives an error. [CODE `maskset.rs:55-80`] Example: `user.resource.iron`.
- Merge rule of Mask Collector: the larger value; keys that end in `_depth` are added. [CODE `masks.rs:1-11`]
- Mask Split gives one `user.*` key at a time, by the setting Key. The user must type the name. [CODE `masks.rs:97-98`]
- A wrong key stops a build, but in the preview it is only a notice. [CODE `masks.rs:181-187`]
- A mask is 0 to 1. "Ore amount" and "people" are not masks: use Scalar outputs. [ASSUMPTION]

### 3.3 Points with classes

- Columns: `pos, z, scale, yaw, class (u16), color`. Nothing else. [CODE `core/points.rs:34-41`]
- Present use of `class`: species number for plants (`packs/life/plants.rs:450-456`, scale = plant height); shape of a rock 0, 1, 2 (`packs/life/fragment.rs:232`). [CODE] So class numbers have a meaning **per node**. Each new node must list its classes in its docs.
- The CSV file has the fixed head `x,y,z,scale,yaw,class,r,g,b`; the PLY file is alike. [CODE `core/io/points_out.rs:17, 90-123`]
- **The 3D view draws all points in one colour and one size**, class and size are not shown. [CODE `crates/terrane-app/src/render_bridge.rs:1467-1477`: `PointLayer::new(p, POINT_COLOR)`] `PointLayer.color = None` would use the colour of each point; the view can do it already. [CODE `crates/terrane-view/src/points.rs:45-54`] A small, useful change: ore, village and town look different. It changes the look of plant and rock points too. [ASSUMPTION]
- Points have no small picture in the node list or on a card. [CODE `app-core/new_node_previews.rs:55`; `card_preview/render.rs:140`] So a new node needs a mask or colour as main picture.
- No node joins two point sets; a second wire replaces the first. [CODE `core/spec.rs:104-105`]
- Points must be the same for each request region. [CODE `docs/node-contract.md:229`]

**People and year have no column.** Choices [ASSUMPTION]:

| Way | Good | Bad |
|---|---|---|
| A. `scale` = people, `class` = kind, founding year = a second Points output or the order of the points (oldest first) | no contract change; Road Network already reads size from `scale` | year not in the CSV; the order must be written down as a rule |
| B. `yaw` = year | in the CSV | wrong meaning; Point Stamp and Camera View would turn things |
| C. New optional columns `people`, `year` in PointSet | clear | additive contract change: `points.rs`, `points_out.rs` (CSV, PLY), `export_usd.rs:234`, `data.rs:126` (34 bytes per point), cache keys, tests, contract doc |

My advice: A for 1.2.7, with the order rule "oldest first". It needs an owner decision only if the CSV must show the year.

### 3.4 Number maps (Scalar)

- Units exist for millimetres, degrees Celsius and years. [CODE `core/field.rs:55-64`]
- A Scalar input also takes a Mask or a Height. [CODE contract doc] So a user can wire a 0..1 rain *mask* into a millimetre input. Check the unit or the value range and tell the user. [ASSUMPTION]
- A map of ids (Rock Kind, water type, lake id) needs `Upsample::Nearest`; other rules mix the numbers. [CODE `core/spec.rs:125-126`, `bodies.rs:298, 301`]
- **Colours are chosen by the output id**, not by the node. Id `class` gets fixed category colours (10 colours, then they repeat). Other listed ids get a gradient. [CODE `packs/datamaps/display.rs:42-84, 148-160`] "Rock Kind" needs a new row there (for example id `rock_kind`) with its own colour list, else it is shown as a plain grey map. [ASSUMPTION for the grey]
- An optional Scalar or Height input must name a combine rule, else a test fails. [CODE `core/spec.rs:107-109`]

### 3.5 Notices and automatic values

- `ctx.warn(text)` gives a notice, in `prepare` and in the tile phase. `ctx.stat(name, number)` gives a number for tests and tools. [CODE `core/ctx.rs:216-228`]
- `warn_unless_finer(limit, text)` hides a notice that is only true for coarse pixels. [CODE `ctx.rs:222-228`]
- One shared text exists: `NO_SEA_NOTICE` "No ground is below the sea level. This node changes nothing." [CODE `ctx.rs:79`]. Put the "one value everywhere" texts in one shared place too. [ASSUMPTION]
- **There is no "estimated" notice in 1.1.6.** Plant Cover and Soil Cover guess silently when an input is missing; only the help says it. [CODE `packs/life/plants.rs:5`; `packs/datamaps/soil_cover.rs:63`]
- "0 = automatic" exists as a number setting: `sim_res` "0 uses the build setting". [CODE `packs/water/common.rs:85-89`] A choice "Auto" exists as an option: `WIND_OPTIONS`. [CODE `climate/common.rs:69`]
- The program does not write the automatic value into the panel. Give the real value with `ctx.stat` or in the notice text. [ASSUMPTION]
- **Conflict**: "Rain: one value everywhere..." is a warning, and a warning fails the example (part 1.1). The example graph must connect Climate and Water Bodies, or the notice needs a softer kind that the example check allows. [CODE for the check; ASSUMPTION for the fix]

## 4. Road Network, and what can be used again

### 4.1 What it does

[CODE `packs/route/network.rs`]

| Step | Where | What |
|---|---|---|
| Spec | :157-178 | inputs Towns (Points), Height; output Roads (Path) only; Vector |
| Settings | :182-206 | neighbours 3, detour 30 %, road reuse 0.5, max grade 8 %, search grid 256 (64 to 1024) |
| Towns | `collect_towns` :235 | size = `scale`; **`class` is ignored**; at most 1000 |
| Which pairs | `candidate_links` :273 | nearest towns plus a tree that joins **all** towns |
| Order | `order_links` ~:329 | big and near first: size x size / distance squared |
| Build | `build_network` :597 | skip a link if old roads give a good way already |
| Cost | `assist::step_cost` `assist.rs:226-236` | length, steepness, and 20 x length where the ground is below sea level |
| Search | `Search` ~:690-826 | best way (A*) inside a box around the two towns |
| Box | `Window` :662-690 | half the distance as margin |
| Result | `network_paths` ~:842 | curves for Route Grade |

### 4.2 Trade routes with input Towns: yes or no

**Works today** [CODE + ASSUMPTION]: Settlements (Points, `scale` = people) -> Road Network -> Route Grade. Big places connect first and later roads join old ones. This is a fair "land roads" result with no code change.

**Does not work today** [CODE]:
1. It sees only ground below sea level as water. **Lakes and rivers of Water Bodies are not seen.** There is no Masks input.
2. No ship ways. Water is only "very expensive".
3. No input for old roads or Natural Ways.
4. No year: all links are ordered by size and distance.
5. No importance on a road. A knot has `width`, `strength` and four free numbers `attrs` (`core/paths.rs:31-40`); the roads always use the start values.
6. No outputs for crossings and harbours; a Vector node cannot have them.
7. It joins all towns, also over sea.
8. It runs on one thread. At 1000 km and grid 256 one cell is 3.9 km.
9. Its result can differ between preview and build (`docs/nodes/route.md:204`).

"Small changes" cannot give all this: points 6 and 9 need another locality, and that changes results of old projects. So: **leave Road Network as it is, bit for bit, and make a new node Trade Routes that shares its search.** [ASSUMPTION]

### 4.3 What to share

| Part | Natural Ways | Settlements (trade inside) | Trade Routes |
|---|---|---|---|
| `SearchGrid` (:345-410) | yes, fed by the fixed 256 grid | yes | yes |
| `step_cost` | yes, plus a cost map | yes | yes |
| Search | needs a new "cost from many places to all cells" (no goal); same steps | same new search | A* with goal, as today |
| `RoadGraph` (:415-570) | no | no | yes: join and follow old ways |
| `candidate_links`, `order_links` | no (no places yet) | no | yes, with year first, and without the "join all" tree over sea |
| `chain_curve`, `network_paths` | no | no | yes, plus importance |

- Where: a new helper crate (like `terrane-light`) or `core/ops/`. A pack cannot call another pack. [CODE for the rule; ASSUMPTION for the place]
- `MoveCosts`, `Window`, `Search`, `crosses_road`, `chain_curve` are private today. [CODE]
- Add an **extra cost map** and a "blocked" value for water. With no extra map the numbers must stay the same. The 17 tests in `network.rs` help, but the route pack has **no golden files** (only `tests/fixture.rs`). First write a test that stores the present road bits; do not raise the version of Road Network. [ASSUMPTION]
- In the box search a way round a big lake can be outside the box. For trade routes use the whole grid. [ASSUMPTION]
- Importance of a road: `attrs[0]` is **taken**. A value from 0.5 up means "no earthwork" in Route Grade. [CODE `packs/route/grade.rs:26`] `strength` is taken too: Profile Sweep multiplies its height by it. [CODE `packs/path/sweep.rs:332`] I found no node that gives a meaning to `attrs[1]` to `attrs[3]`, so use `attrs[1]` and write it in the contract doc. [ASSUMPTION]

## 5. The present nodes that give the inputs

All of these are the **1.1.6** state.

### 5.1 Water Bodies [CODE `packs/water/bodies.rs:262-317`]

- Version 2. Global, base 512, default 1024, **max 8192**.
- Inputs: height, dam, rain (mask), lake_shapes, flood_mask, lava, masks.
- Outputs: height, water_surface, water_depth, water, lakes, sea, streams, fresh_water, water_type, flow, shore_distance, lake_id, masks.
- `water_type`: 0 none, 1 river, 2 lake, 3 sea. `flow` is a mask 0..1, **not** cubic metres per second.
- **Not there**: salt water, type 4, Rainfall and Temperature inputs.

**In the old water branch** [CODE the old water branch `bodies.rs:264-300, 595-601, 669-690, 1310-1387`; `salt.rs:15-74`]: output "Salt water" (id `salt_water`), `TYPE_SALT_LAKE` = 4, inputs Rainfall, Snowfall, Temperature, the number `salt_lakes`, version 3. Without Rainfall and Temperature **every lake is fresh** (`bodies.rs:35-37`).

**Merge problem** [CODE by diff]: 1.1.6 changed the same `prepare` block for lava (dry hollows, streams end at lava). the old water branch changed it for salt lakes. About 42 files changed on both sides. The merge needs a hand and new tests: a salt lake with lava beside it. After the merge the version must be new.

### 5.2 Climate [CODE `climate/climate.rs:60-150`]

- Inputs height, water. Outputs: height, rainfall (mm, **without snow**), snowfall (mm), temperature (degrees C), wind_speed, wind_direction, humidity, cloud_cover, rain_mask, snowfall_mask, map.
- Season default is "Whole year" (:66-73). If the user picks one season, rainfall is the total of that season only. New nodes read "a year": tell the user. [ASSUMPTION for the last part]
- For total water add rainfall and snowfall. [ASSUMPTION]
- A world under 200 km is read as 200 km wide, with a notice (`climate/common.rs:41, 180-187`). So each small example with Climate has a warning. Use the 400 km world.
- One model year takes about 8 s (`climate.rs:229`).
- Real data: ERA5 means 1990 to 2019 are inside, credit in `THIRD-PARTY.md:19`. [CODE `crates/terrane-climate/src/era5.rs`]
- **Loop**: Climate wants water, Water Bodies (1.2) wants Rainfall. A graph has no loops. Order: Height -> Climate -> Water Bodies. [ASSUMPTION]

### 5.3 The others [CODE]

| Node | Where | Inputs | Outputs | Note |
|---|---|---|---|---|
| Coastal Fetch | `packs/datamaps/coastal_fetch.rs:128-150` | height, water | `fetch` (metres), `exposure` (mask) | Halo. Low value = calm bay: good for harbours. `water` counts lakes too. Slow: about 5 microseconds per pixel |
| Soil Cover | `packs/datamaps/soil_cover.rs:62-81` | height, flow, sediment, soil_flow | **id `mask`**, label "Soil" | Halo. Only from the shape of the ground; no rock, no climate |
| Plant Cover | `packs/life/cover.rs:45-53, 884-898` | height, wetness, water ("Fresh water"), snow, sand, dead_zone, masks | density, biome (ids), canopy_height, color, points, masks, species_0..7 | Halo. Has its own temperature and rain **settings**, not maps |
| Mineral Staining | `packs/weather/staining.rs:216-243` | height, color, source | color, `stain`, `salt` | Global, max 8192. `salt` = crust in closed hollows. It is paint, not geology; it does not know Water Bodies |

- "Trees" for Firewood: Plant Cover `density`, or key `trees` in Masks. [ASSUMPTION]
- For Resource Map, Mineral Staining `salt` can disagree with the salt lakes of Water Bodies. Use `water_type` 4, not `salt`. [ASSUMPTION; same as rarity.md]

## 6. Same places in preview and build

### 6.1 How resolution is chosen [CODE]

- Build: S = smallest of context resolution (4096 default), max of the node, and `sim_res`. [`core/eval/global.rs:38-60`]
- Preview: also at most 1024. [`core/eval/request.rs` default `preview_sim_res: Some(1024)`]
- So Water Bodies runs at 1024 in the preview and at 4096 in a "Final 8K" build. Its rivers and small lakes differ.
- A node that is not Global gets `ctx.coarse` at min(context, size of the request). It follows the view size. [`global.rs:77-81`, `engine.rs:906-911`]
- Build profiles: Draft 1K uses 1024, Preview 4K uses 2048, Final 8K 4096, Large 16K 4096, Huge 64K and World 256K 8192. [`core/build/profile.rs:165-173`] A build smaller than its context lowers the context. [`core/build/plan.rs:249-252`]

### 6.2 The model: Climate and Weather State

- `Global { base 256, default 1024, max 1024 }`. [CODE `climate/common.rs:29-33`]
- Their own model grid (100 to 400 cells) does not follow S. [CODE `docs/nodes/climate.md` "Same climate in preview and build"]
- Each cell is the mean of 4 x 4 samples. [CODE same page]

### 6.3 Warning: "same" is not bit-equal today

- If the request is finer than S, the input is read at **2 x S and averaged**. If not, it is read at S. [CODE `global.rs:71-75`, `engine.rs:639-670, 957-966`]
- So a preview at 1024 reads the height at 1024, but an 8K build reads it at 2048 and averages. The heights are close, not equal. I found no test that compares a 1024 preview with a build above 1024. [CODE: `crates/terrane-nodes-climate/tests/nodes.rs` compares only whole with tiles, and threads]
- The text in `climate.md` ("read the same heights") is therefore a little too strong. [ASSUMPTION; prove it with a test before you change it]
- The nodes before it (erosion, Water Bodies) also differ between preview and build.

### 6.4 What to do in the new nodes [ASSUMPTION]

1. Global with max 1024, no `sim_res` setting. Then S is 1024 in the preview and in each build from 1024 up.
2. In `prepare`, average everything into one fixed grid of 256 x 256 blocks (as rarity.md says).
3. Take places from a random number that depends only on seed, resource, class, cell and candidate (`core/ops/hash.rs`). The land only says yes or no. Then a small height difference changes only few places at the limit.
4. Do not sort by a height value. Do not use hard limits; use soft ones.
5. Do not read `streams` as thin lines: at 256 cells they are gone. Read "share of the cell with water" or flow.
6. Write a test: preview options at 256, 512, 1024 against a build at 2048 and 4096. Demand equal places for a plain Noise ground, and "nearly all equal" with Water Bodies in front.
7. For full bit equality the engine would need a switch "always average from 2 x S" for a node. This is an additive contract change; decide only if the test fails.

## 7. World size, tiles, years, test worlds

### 7.1 Large worlds and tiles [CODE]

- Default world 16,384 m. Coordinates up to 100,000 km from zero. Smallest 1 mm. [`core/world.rs:10-17`]
- A world more than 4 times as deep as wide gets fewer preview pixels. [`world.rs:20, 94-103`] So S is lower in the preview than in the build for such worlds: places can differ.
- Resolution counts pixels over the **width**. Cells are square; height in cells = 256 x depth / width. [`world.rs:86-116`]
- Requests above 4096 pixels are made in tiles of 2048. [`core/eval/tiled.rs` `TILE_PX`; `request.rs` `DIRECT_MAX_PX`]
- `prepare` runs once for the world, plus 5 % around it. Tiles only read its result. [`global.rs:67-71`] The 5 % ring is outside the world: do not put places there.
- Points and paths pass through tiles unchanged. [`tiled.rs:261`, `resample_adapter.rs:137`]
- The Output node writes points once, from one whole evaluation. [`core/build/driver.rs:782`]
- Plant Cover gives no points and a notice when the world needs too many cells. [`packs/life/plants.rs:493-500`]

### 7.2 Years and steps in other nodes [CODE]

| Node | Setting | Where |
|---|---|---|
| Ice Flow | "Years" 1 to 5000, default 300, unit years | `packs/ice/flow.rs:80` |
| Ice Carve | "Years per epoch" 20 to 1000, and epochs 1 to 8 | `packs/ice/carve.rs:99-108` |
| Hydraulic Erosion | "Iterations"; one mode has "Duration" | `packs/erosion/hydraulic.rs:194, 360, 393` |
| Thermal, Wind Sand, Snow Cover | "Iterations" | `packs/erosion/thermal.rs:59`; `packs/aeolian/sand.rs:83`, `snow.rs:98` |
| Climate | Season; one fixed model year | `climate/climate.rs:66` |
| Weather State | Season, Day, Time | `climate/weather_state.rs:73-93` |

- Copy the pattern of Ice Flow: a number with `Unit::Years`, simulated from year 0 to the year inside `prepare`.
- **There is no play button and no stored middle state.** Each new value of Years runs again from year 0. [ASSUMPTION from the spec: `prepare` keeps one state per set of settings] So one run must be fast: under about 1 s at 256 x 256.
- Random numbers must depend on the year and the place, not on Years. Then year 200 is the same history as the first 200 years of year 500. Test this. [ASSUMPTION]

### 7.3 How test worlds are made [CODE]

1. **Conformance**: `terrane-testkit/src/fixtures.rs:45-55` has Rolling, CompactHill, Ridges, Plane; 64 points on an 8 x 8 grid with class 0 to 2 (:249); masks `flow` and `user.fixture` (:270). Rolling and others are nearly all above the sea, so **the harness does not test the sea or lakes**. [last part ASSUMPTION]
2. **Own ground as a function**: `crates/packs/terrane-pack-water/tests/nodes.rs:48-165`. A closure `(x, y) -> height`, `MemBackend`, `prepare_region`, `run_prepare`, `run`. Best model for: island, two basins, one pass, a strait, a salt lake.
3. **Whole graph**: `crates/packs/terrane-pack-route/tests/fixture.rs`, file `tests/fixtures/m2/N04.terrane`; other packs only as dev-dependencies.
4. **Tiles and threads**: `crates/terrane-nodes-climate/tests/nodes.rs:84-236`.
5. **Example worlds**: `assets/examples/src/examples.py:54-60`: 8 km, 16 km, coast (8 km, -500 to 1500 m), 2 km, 500 m, climate (409.6 km, -2000 to 3000 m).
- A slow node can ask for fewer random settings. [CODE `climate.rs:228-238`]
- `MemBackend` can get exactly the coarse input you want (`core/ctx.rs:536`).

For Resource Map and Settlements use `WORLD_CLIMATE`: 409.6 km / 256 = 1.6 km for each cell. On the default world one cell is 64 m, and by real rarity there is almost no ore. The example must be a large world. [ASSUMPTION]

## 8. Quick add search

### 8.1 Today [CODE]

- One score for all lists: `score` in `app-core/guide/find.rs` ~:799. Library: `library.rs:332`. Quick add: `quick_add.rs:70-120`, at most 10 rows (:22).
- Points: same name 1000; name starts 800; a word starts 600; inside the name 400; type id 300; group, category or tag 200; **help text 100**; letters in this order 50. A short name adds up to 63.
- **Correction to the plan**: quick add does read help texts. "fuel" finds a wrong node only by the last rule (letters f-u-e-l in order inside "Feature Select").
- Port names are not read. `Outcome::Pick` carries only the type id (`quick_add.rs:48-50`).

### 8.2 The change [ASSUMPTION]

1. Add `ports: &[&str]` to `Words` (find.rs ~:787) and fill it in `score_node` (~:838) from outputs, then inputs.
2. New step between 300 and 100: a port that is equal to the text 280; a word of a port starts with it 250. Then "iron" finds Resource Map before nodes that only say iron in the help.
3. Leave out common labels (Height, Mask, Masks, Water, Color, Points), or give them less than help. Else "water" lists half the program.
4. Look for the search text only when it has 3 or more letters.
5. Show which port matched: "Resource Map: Firewood and Coal".
6. To connect that port at once, `Outcome::Pick` must carry the port id. Do this as a second step.
7. Keep old words such as "fuel", "ore", "village" as `tags` in the spec. Tags work today with 200 points. **This alone solves "fuel", with no search change.** [CODE that tags are read: `score_node`]
8. Tests to change: `find.rs` tests, `quick_add.rs:291`, `library.rs:580-593`, `tests/quick_add_sweep.rs`, `graph_hints.rs`.

## 9. Proposed place of each part [ASSUMPTION]

| Part | Locality | Pack | Main output |
|---|---|---|---|
| Shared fixed-grid reader and way search | - | new helper crate or `core/ops` | - |
| Natural Ways | Global 256/1024/1024 | route, or the new pack | a mask (easy walking) |
| Resource Map | Global 256/1024/1024 | new pack | a mask |
| Settlements | Global 256/1024/1024 | new pack | a mask (people or fields); Points beside it |
| Trade Routes | Global 256/1024/1024 | route, or the new pack | Path |

Trade Routes with Path as main output: its other Path input (Natural Ways or old roads) gets no automatic wire (part 2). Add it to `only`.

**Order of work**: (1) merge the old water branch into the 1.2 line; (2) move the search into shared code, Road Network stays bit-equal; (3) fixed-grid reader with the test of 6.4; (4) Natural Ways; (5) Resource Map; (6) Settlements; (7) Trade Routes; (8) port search, point colours, template, lesson. 1.2 does not go to main until the owner says "ready".

## 10. Traps for a builder

**Contract**
1. A Vector node can have only Path outputs. Passes, harbours and crossings need Global.
2. Points have no people and no year. Decide the way (part 3.3) before you write Settlements. Port ids, keys and class numbers can never change later.
3. `class` has another meaning in each node. Road Network ignores it: ore places wired to Towns become towns.
4. Packs cannot call other packs. Move the shared code first.
5. Raise `impl_version` when a result changes. Do **not** raise it for Road Network if its bits stay the same.
6. Only `ops::hash`, `ops::fmath`, `ops::par`. The result must be the same for each number of threads. Fix ties by the cell number.
7. Stop within 100 ms after a cancel. Long loops over years must call `ctx.cancelled()`.

**Preview and build**
8. Water Bodies runs at 1024 in the preview and up to 8192 in a build. Your fixed grid does not repair this alone.
9. Even with max 1024 the preview and the build do not read the same height bits (part 6.3).
10. `ctx.coarse` of a node that is not Global changes with the view size. Do not use it for places.
11. A build at 512 has S = 512. A very deep world has a lower S in the preview.
12. `prepare` covers 5 % more than the world. No places outside the world.

**Inputs**
13. Salt water, type 4, the 18th key and the Rainfall input are only in the old water branch. In 1.1.6 they do not exist.
14. In the merge, lava and salt lakes change the same lines of `bodies.rs`. Test both together.
15. Without Climate each lake is fresh. No salt from lakes then: say it in a notice.
16. `flow` is 0 to 1, not an amount of water. "Boat rivers" need a real amount: area x rain.
17. Rainfall has no snow in it. One season is not a year. Rainfall is in mm, Rain mask is 0 to 1.
18. Climate reads worlds under 200 km as 200 km wide and gives a notice.
19. The Soil Cover output has the id `mask`, not `soil`.
20. Mineral Staining `salt` is colour, not a salt lake. Its `stain` is not ore.
21. Coastal Fetch counts each water, also lakes, when `water` is wired. Wire `sea` for sea harbours.
22. Road search sees water only below sea level. A mountain lake is dry ground for it.

**Tests and lists**
23. A notice fails the example picture. Connect all inputs in the example graph.
24. Fixed numbers: 107 nodes (four places), 21 docs pages (two places), 8 functions, 17 templates.
25. A node must be exactly once in the tour. The tour graph needs it too.
26. `added.txt` changes with each new node. Look at the difference before you write it new.
27. An optional number or height input without `.combine` fails a test.
28. Proposed option names need `OPTION_TARGETS`. The strict names check fails on "Natural Ways" and "Trade Routes" until they are approved.
29. An unknown category gives a node without colour, and no error.
30. A new number output needs a row in `display.rs`, or an id that is already there. An id that is already there takes the old colours (`salt` has none, `class` has 10).
31. The harness runs `prepare` many times. Keep it under 1 s, or ask for fewer settings.

**Wires and use**
32. Equal labels connect by themselves. Choose labels with care: "Water", "Salt", "Height".
33. Optional inputs of a Height node, and Masks inputs, never connect by themselves. The user then sees "one value everywhere" and thinks it is broken.
34. The 3D view draws all points in one colour. Without a change the user cannot tell gold from iron.
35. Points have no small picture. Give the node a mask or colour picture.
36. Many full-size outputs need much memory. Resource Map with 10 or more maps: use `ctx.wants`, keep only the 256 grid in the state.
37. With real rarity a 16 km world is often empty. This is right, but the user must be told: "No ore in this small world. Raise Ore amount or make the world larger."
38. No loop: Climate, then Water Bodies, then Resource Map, then Settlements, then Trade Routes.
39. Years starts again from year 0 at each change. Moving the slider starts many runs.
40. Knot `attrs[0]` from 0.5 up switches off the earthwork in Route Grade. Do not store importance there.
41. WorldClim data must not be used. The ERA5 table inside the program is allowed and has a credit line.
