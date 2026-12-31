# Plan of Terrane 1.2.7 "First Settlers"

Date: 31 December 2026. Marks: **[CODE]** = seen in the code (version 1.1.6 tree, file:line). **[SOURCE]** = link. **[ASSUMPTION]** or **(A)** = first value, to tune. Text without a mark is a decision of this plan. Nothing was built or tested for this plan. Second version, repaired after two reviews; each point was checked in the code (section 9).

The owner's decisions are in `ux/APPROVED.md` (lines 146 to 153). They are followed. The other files in this folder (`settlements.md`, `geology.md`, `code.md`, `water-merge.md`) are older working notes: when they differ, the briefs win. Files: `P0.md` to `P5.md` (one brief for each package, each stands alone), `words.md` (the page for the owner: names first, then help texts, notices, lesson, water words).

## 1. What 1.2.7 gives

A user makes land. Terrane shows where people can live. Then villages begin, grow, trade and become towns, and roads join them.

| In 1.2.7 | Later, in small updates |
|---|---|
| Salt and fresh water in different colors (old branch, made ready) | Play button for Years (app work) |
| **Mineral Deposits**: rock kinds and ore with real rarity, no fixed number of places | Streets, squares and 3D houses |
| **Natural Ways**: easy ground, passes, harbours, boat rivers | War, illness, tired soil, a climate that changes |
| **Resource Map**: seven resources, total, people | Show waves with the user's own colors |
| **Settlements**: Years, growth, trade inside, ruins. Levels First farmers, Bronze, Iron | Levels Gatherers and Early machines; settings for bad years, wood use, number of places, highest level |
| **Road Network**: trade routes from the trade links of the settlements | Own node Trade Routes, if the owner wants one; ways of boats; Houses as points |
| The Inspector names the colors of the new pictures | Quick add connects the found output at once |
| Search finds output names; towns and ore look different in 3D | A real map of rocks as an input |
| Template First Village, lesson, tour, docs, examples | A second template for a large map with Climate |
| Rain and temperature of small maps: one value, set by hand | **One climate for small and large worlds** (the page promised it). It changes results of Climate, so it is a small update of its own |
| Volcanic Rock: the mask of a Volcano makes volcanic rock | |

**Smaller than the first plan, on purpose.** The later parts of Settlements and Road Network in this table were in the first plan, but the owner did not ask for them and the growth model was never run. A setting or output is easy to add later and cannot be removed. Do not leave out: ruins, trade, the action Keep places.

### Real data: used, tried, not possible

| Subject | What 1.2.7 uses | Not possible now |
|---|---|---|
| Climate | ERA5 means 1990 to 2019, already in the node Climate [CODE: `THIRD-PARTY.md:19`]. They reach the new nodes by wire on maps of 200 km and more. Small maps: one value by hand | CHELSA: access refused. WorldClim: its licence forbids commercial use, so never |
| Water bodies | Salt lakes only where no water flows out (rule, not data). P5 compares the share of salt lakes with the real 23 % of lake area [owner notes, source to be opened], as information | No data set of real lakes: the land is invented |
| Geology | Shares of rock kinds (GLiM), density of porphyry copper (US Geological Survey), counts of copper places (British Columbia), counts of tin records. Links in P1 | `mrdata.usgs.gov` gave no answer. Iron, coal and salt: no count found, so estimates |

We take single numbers with a source. No data file goes into Terrane.

## 2. Order of nodes (owner)

Climate > Water Bodies > Plant Cover > Mineral Deposits > Natural Ways > Resource Map > Settlements > Road Network > Route Grade.
On maps under 200 km, Climate gives a notice [CODE: `terrane-nodes-climate/src/common.rs:180`]. There, connect nothing: the nodes use one value (800 mm, 12 degrees C), which is right for a small map, and give no notice.
Resource Map also works alone, with only Height. Settlements too. Settlements needs two wires from Resource Map: Masks and Resource Places. Nothing goes back from Settlements to Resource Map: the graph allows no loop.

## 3. Architecture decisions

| No. | Decision | Why |
|---|---|---|
| 1 | One new pack `terrane-pack-resources`, category `resources`, library heading "Resources" | Four nodes share the reader and the names |
| 2 | One shared terrain reader (`land/`): slope, sea, lakes, streams, flow, climate | The four nodes must agree about water. The time is paid once in each node |
| 3 | All four are Global nodes with 1024 for preview, build and maximum | [CODE] `eval/global.rs:37-75`: with this, S is 1024 in preview and in builds of 1024 and more |
| 4 | New flag `NodeSpec::plain_prepare` | [CODE] `eval/engine.rs:945-1030`: a finer request today reads the inputs at double resolution. Then places would move between preview and build |
| 5 | The simulation runs on 256 x 256 averaged cells, 10 years a step, in one thread | Speed; the same places each time |
| 6 | New extra columns for points (`people`, `founded`, `tonnes`, ...), written to CSV and PLY only when present | Today a point has only position, height, scale, yaw, class and color [CODE: `core/src/points.rs:34`]. Old files stay the same |
| 7 | Resource data goes to Settlements in the Masks bundle with `user.*` keys | One wire for the user. New keys need no core change |
| 8 | Resource Map calls the same geology and ways functions when their nodes are missing. One table says which source counts (P0, "Technical frame", point 8) | Equal result at first settings and seed 0. Never two geologies without a notice |
| 9 | Trade routes = Road Network with new inputs, no new node | It already joins roads and builds the large ones first. Old projects keep the same roads, bit for bit |
| 10 | Road Network gets the input Lakes and Rivers as a Mask, not Masks, and not named Water | [CODE] `eval/engine.rs:1611-1614`: whole-world inputs of a Vector node can only be fields. Equal names connect by themselves, and Water of Resource Map means drinking water |
| 11 | No legend inside a picture; the Inspector names the colors | The Map output lies on the 3D terrain. The owner was promised full names |
| 12 | All four specs are complete in package 0, with empty results | Shared lists are changed once. The four helpers do not wait for each other |
| 13 | One notice at most for each node. None when only some ores are missing. A map with no ore at all gives N7 with the words "This is normal". Rain and temperature: only from 200 km on | A notice makes a template test fail [CODE: `terrane-nodes/tests/templates.rs:170`] |
| 14 | No node has a primary; new switch `ConformanceCfg::no_primary` | [CODE] Rule 9 fails such nodes today (`conformance.rs:1262-1282`), and a primary would change the main output (`wiring.rs:180-186`) |
| 15 | Memory: fewer inputs in the tile phase, shared `Arc`, fewer keys passed on, cheap lower levels | [CODE] `ctx.wants` is always true (`engine.rs:1129-1131`), so each request makes all outputs |
| 16 | Code of the automatic wires changes (P0, C1) | [CODE] Masks inputs and Path controls get no wire today (`wiring.rs:650, 264-273`) |
| 17 | A slider with logarithmic steps for Ore amount and Boat river | [CODE] No panel has one today. Old sliders stay the same |

**Limits that stay:** the same places in preview and build are promised for builds of 1024 pixels or more, worlds at most 4 times as deep as wide, and Simulation resolution 0. Roads can differ a little, as today. Also, if an erosion or water node before gives another ground in the preview than in the build, a place can move. The action Keep places fixes the places. The docs say all this openly.

## 4. Stored names (never change after release)

### Type ids, ports and settings

| Type id | Label | Inputs | Outputs | Settings | Package |
|---|---|---|---|---|---|
| `resources.resource_map` | Resource Map (approved) | `height`, `masks`, `soil`, `rainfall`, `snowfall`, `temperature`, `mineral_places`, `harbours_and_passes`, `natural_ways` | `map`, `water`, `food`, `firewood_and_coal`, `building_material`, `land`, `metals_and_salt`, `natural_ways`, `total`, `people_possible`, `places`, `masks` | `show`, `values`, `reach`, `farm_slope`, `building_slope`, `height_above_water`, `people_on_best_fields`, `temperature_value`, `rainfall_value`, `sim_res` | P2 |
| `resources.mineral_deposits` | Mineral Deposits (approved) | `height`, `masks`, `rainfall`, `snowfall`, `temperature`, `area`, `volcanic` | `map`, `rock_kind`, `clay`, `stone`, `peat`, `coal`, `copper`, `tin`, `iron`, `salt`, `places`, `masks` | `seed`, `ore_amount`, `follow_terrain`, `patch_size`, `clay_amount`, `stone_amount`, `peat_amount` | P1 |
| `resources.natural_ways` | Natural Ways (PROPOSED) | `height`, `masks`, `rainfall`, `snowfall`, `temperature`, `exposure` | `ways`, `easy_walking`, `harbours`, `passes`, `boat_rivers`, `places`, `masks` | `harbours_amount`, `passes_amount`, `boat_river` | P4 |
| `resources.settlements` | Settlements (approved) | `height`, `masks`, `mineral_places`, `area` | `map`, `places`, `buildings`, `fields`, `forest_left`, `trade_links`, `people_per_km2`, `masks` | `years`, `first_places`, `seed`, `growth`, `distance`, `start_level`, `trade`, `outside`, `drawn_places`, `show` | P3 (picture: P1) |
| `route.road_network` | Road Network (exists) | new: `trade_links`, `lakes_and_rivers` | no change | no change | P0 ports, P4 effect |

Actions: `keep_places` of Settlements. Words, kinds and first values of each port and setting: in `P0.md`, part B3.

### Keys in Masks

Fixed key, new: `salt_water` (18th).

| Key | Value 0 to 1 means | Written by |
|---|---|---|
| `user.resource.water`, `.food`, `.firewood_and_coal`, `.building_material`, `.land`, `.metals_and_salt`, `.natural_ways`, `.total` | The outputs of Resource Map, always "Within reach" | Resource Map |
| `user.land.fields` | Quality of fields at the place | Resource Map |
| `user.land.wild` | Grass and wild food; 1 = 10 people per km2 | Resource Map |
| `user.land.fish` | People per km2 of land from fish, divided by 20 | Resource Map |
| `user.land.wood` | Share of full forest that can grow here | Resource Map |
| `user.land.building_ground` | Good building ground at the place | Resource Map |
| `user.land.wood_reach` | Firewood within reach, without coal: min(1, wood_p / 100) | Resource Map |
| `user.land.drinking_people` | log10(1 + people who can drink here) / 6 | Resource Map |
| `user.land.peat` | Peat; 1 = 150 people per km2 for a limited time | Resource Map |
| `user.land.cold` | (wood need of one person - 0.5) / 2; need goes from 0.5 to 2.5 | Resource Map |
| `user.deposit.clay`, `.stone`, `.peat`, `.coal`, `.copper`, `.tin`, `.iron`, `.salt` | The outputs of Mineral Deposits | Mineral Deposits |
| `user.rock.wells` | How well this rock gives well water | Mineral Deposits |
| `user.rock.soil` | Soil factor of this rock, divided by 1.2 | Mineral Deposits |
| `user.way.value`, `.easy_walking`, `.harbours`, `.passes`, `.boat_rivers` | The outputs of Natural Ways. Resource Map passes on `.harbours`, `.passes`, `.boat_rivers` | Natural Ways |
| `user.settlement.buildings`, `.fields`, `.forest_left` | The outputs of Settlements | Settlements |

### Class numbers of points

| Class | Meaning | Class | Meaning | Class | Meaning |
|---|---|---|---|---|---|
| 101 | clay (reserved) | 201 | harbour | 301 | Hamlet, under 150 people |
| 102 | stone (reserved) | 202 | river landing | 302 | Village, 150 to 999 |
| 103 | peat (reserved) | 203 | pass | 303 | Town, 1,000 to 4,999 |
| 104 | coal | 204 | crossing (reserved) | 304 | City, 5,000 or more |
| 105 | copper | | | 305 | Ruin, nobody lives here now |
| 106 | tin | | | 311 | long house (reserved) |
| 107 | iron | | | 312 | house (reserved) |
| 108 | salt (spring or salt lake) | | | 313 | town house (reserved) |
| 109 | spring (fresh water) | | | | |

Rock ids: 0 water, 1 granite, 2 old folded rock, 3 volcanic, 4 limestone, 5 layered rock, 6 loose ground.
Extra columns: `tonnes` (Mineral Deposits); `people`, `founded`, `ended`, `level`, `around` (Settlements). Not known = -1.
Column `level`: 2 First farmers, 3 Bronze, 4 Iron; 1 and 5 reserved.
Path knots of Trade Links and roads: `attrs[1]` boat or traffic, `attrs[2]` first year. Knots of Drawn places: `attrs[1]` founding year, `attrs[2]` kept year, `attrs[3]` mother + 1. `attrs[0]` stays 0 (Route Grade uses it).

### Colors

| Class | sRGB | Class | sRGB | Class | sRGB |
|---|---|---|---|---|---|
| 104 coal | 30,30,34 | 109 spring | 12,84,190 | 302 Village | 176,120,70 |
| 105 copper | 170,82,20 | 201 harbour | 0,96,110 | 303 Town | 160,74,48 |
| 106 tin | 90,98,110 | 202 landing | 0,140,150 | 304 City | 120,34,40 |
| 107 iron | 140,30,30 | 203 pass | 110,70,30 | 305 Ruin | 150,150,140 |
| 108 salt | 70,110,150 | 301 Hamlet | 196,168,120 | 311 to 313 | 142,124,92; 112,98,80; 150,92,70 |

## 5. Work packages

| Package | Content | Size | Needs | Branch |
|---|---|---|---|---|
| **P0** Base | A water; B frame, reader, 4 empty nodes, 4 small core and panel changes; C lists and automatic wires | M + S | finished 1.1.7 | `claude/v1.2.7` |
| **P1** Minerals and picture | Mineral Deposits; how Settlements looks | L + M | P0 part B | `claude/v1.2.7-minerals` |
| **P2** Resource Map and search | Resource Map; search by output name; color names in the Inspector | L + S + S | P0 part B | `claude/v1.2.7-resource-map` |
| **P3** Settlements | The simulation. Stop after step 2: the coordinator looks at growth without trade first | L | P0 part B | `claude/v1.2.7-settlements` |
| **P4** Ways and routes | Natural Ways; Road Network; points in 3D | M + M + S | P0 part B | `claude/v1.2.7-ways` |
| **P5** Join | Template, lesson, tuning, memory, full test | M | P1 to P4 | `claude/v1.2.7-final` |

```
1.1.7 finished > P0 A (BASE READY) > P0 B (FRAME DRAFT, 10 minutes of reading, FRAME READY) > P1, P2, P3, P4 at the same time > P5 > owner looks
                                      P0 C (LISTS READY) runs beside them
```

**Who:** P0 = the helper that already makes "1.2.7 base and water". Part A is what it does now. It then goes on with B and C, and later with P5. P1 to P4 = four other helpers when their 1.1.7 work is finished. This is not more than the five helpers of today. Stop extra work when the owner's weekly allowance is at 90 % (rule of the coordinator).

**Files in common.** Nearly none, by design:

| File | Rule |
|---|---|
| `docs/nodes/resources.md`, `assets/examples/src/examples.py` | P0 makes one part for each node. Each package edits only its part |
| `src/names.rs`, `src/lib.rs`, `src/land/*` | Only P0. A wish goes into the report |
| `settle/model.rs` | P3. P1 only reads it |
| `settle/draw.rs`, `look.rs` | P1 |
| `assets/guide/*`, `docs/names.md`, `CHANGELOG.md` | P0, then P5. Only `color_names.json` is new from P2 |
| `terrane-app-core/src/wiring.rs`, Road Network ports | P0. The road search: P4 |
| `claude/v1.2.7` | Made by P0. Only P0 and the coordinator push there |

**Order of joining:** P1 step minerals, P4 step ways, P2, P3, P1 step picture, P4 step roads, P4 step points, P2 step search, P5. After each join: `terrane-pack-resources`, `terrane-nodes` tests. Conflicts are small, because each package has its own files.

**Before the start, the coordinator puts into the base branch** (helpers cannot read this folder): `docs/dev/v127/PLAN.md`, `P0.md` to `P5.md`, `words.md`; and in `docs/dev/v127/trial/`: `resources.py`, `draw.py`, `results.txt` (from `res/proto`), `ore.py` (from `s127/calc`), the graph specs `main`, `dry`, `small` (`.tspec`) and the pictures of `res/pics` (removed before the release). Check first that these files name no user, no secret and no other terrain product.

## 6. What the version must prove

1. The same places in preview and build for the same ground; the same with 1 to 7 threads and any tile order.
2. Old projects are the same bit for bit, except water pictures where the owner wanted a change. Old projects keep their water colors.
3. Ore is meant to be as rare as in nature: about 1.5 copper places by our estimate and 0.02 tin places for each 1,000 km2 of mixed land at Ore amount 1 (calculated in `geology.md`, section 6). Copper and tin are based on real counts; iron, coal and salt are estimates. Twenty 16 km maps: about half have no copper, tin, iron, coal or salt place.
4. No metal is needed to live. Villages without metals still work.
5. A mining place on poor ground lives by trade. When the ore ends it shrinks (test world 5), and on very poor ground it becomes a ruin (test world 9). About 3 to 25 % of all places end as ruins (A).
5b. Trade makes no seller smaller.
6. Dry land: people live only near water.
7. A step of Years: under 2 s on 4 cores at 1024 (goal, not measured).
8. A build at 4096 pixels needs at most 3 GB more than without the four nodes (goal, not measured).

## 7. Risks

| Risk | Answer |
|---|---|
| Growth, learning and new places were never run together. One giant town or no town is possible | P3 stops after step 2 and shows 20 seeds without trade; then trade; at most two tuning rounds in P5; all numbers in one table |
| Erosion before gives another ground in preview and build | Keep places; Simulation resolution 1024 in the template; docs |
| Resource Map is slow (it may also do geology and ways) | Goals and measurements in each brief |
| Too much memory in large builds: every request makes all masks | Decision 15; memory test in P0 and P5; if needed a real `wants` in the core |
| Iron, coal and salt have no world data that we could open | Said in the docs; Ore amount |
| Several sources were seen only as search summaries | Open them before the release. The owner is asked now (question 6). Until then no text says "measured". The public page says "before the build"; change it to "before the release" |
| Many words wait for approval | They do not stop the build. The strict name check stays red until then |
| The Rust names in P0 change while helpers work | FRAME READY means: signatures are fixed |

## 8. Questions for the owner

None stops the build. The build uses the recommendation.

| No. | Question | Recommendation | Cost to change later |
|---|---|---|---|
| 1 | May a little metal and salt come from beyond the map edge? Most 16 km maps have no copper and no tin | Yes, first value 0.3. Then only places at a harbour, pass or large river near the edge get metal. 0 turns it off. You get two pictures | One number |
| 2 | Should Road Network make the trade routes, or do you want an own node "Trade Routes"? | Road Network. It knows how to join roads, and the search finds it with "trade route" | Small: a second node file |
| 3 | Is "Natural Ways" a good name for the node with easy ground, passes, harbours and boat rivers? Please also read the names in `words.md` | Yes | **Free before the release.** After it, the shown text can still change, but the stored id stays for ever |
| 4 | Should Ore amount also change coal and salt places? | Yes, one simple setting | Small |
| 5 | Play button for Years in 1.2.7 or later? | Later, in a small update | None |
| 6 | May the helpers open pubs.usgs.gov, cmscontent.nrs.gov.bc.ca and doi.pangaea.de? The network settings block them, and the ore numbers need a check | Yes. Add the three addresses in the network settings | None, but without it the ore numbers stay unchecked |
| 7 | Old projects keep their old water colors, and only new nodes get different colors for salt and fresh water. Is this right? | Yes. The CHANGELOG says how to turn the new colors on | Small |
| 8 | The page promised "One climate": small and large worlds agree on the weather. Later, in an update of its own? | Later. It changes results of Climate in old projects. Small maps use one value for rain and temperature until then | None |
| 9 | The first version is smaller: no Gatherers, no Early machines, no houses as points, no ways of boats, four settings less. Is this right? | Yes. All can come later without harm | None |

### Decisions of the owner: does the plan follow them?

| Decision | Followed |
|---|---|
| 1 Three nodes, only Height needed | Yes |
| 2 Metals and trade only help growth | Yes, after the repair: trade never makes a seller smaller, and Total only adds |
| 3 No fixed number, real rarity by geology | Yes. Metal from outside is limited |
| 4 Map shows the total first; 5 search finds outputs | Yes |
| 6 Ten settings, three open; 7 approved names | Yes. New names are marked PROPOSED |
| 8 Years, the same seed gives the same map, decline | Yes, with a rule that makes ruins |
| Real data for climate, water, geology | Partly, see the table in section 1 |
| Firewood and Coal, Salt Water, Fresh Water, no oil, two water colors, depth tint | Yes. New nodes only for the colors (question 7) |
| Natural ways, Resource Map, Settlements with trade, then routes | Yes |
| Name Trade Ways not used, no WorldClim, no merge without the owner | Yes |

### To change on the public page (coordinator)

"Trade Routes" as an own node (after question 2); "One climate" (after question 8); the levels Gatherers and Early machines: "later"; "checked before the build": "before the release".

## 9. What the reviews changed

Each point was checked in the code. Nearly all were accepted and are in the briefs. Different from the proposal:

| Point | Decision | Why |
|---|---|---|
| Remove Simulation resolution from Resource Map | **Kept** | The owner approved it. With 0 all four nodes agree. Other values only change this node; its help says that places can move |
| Ore places from the deposit keys, or a notice | Both, by node | Resource Map can find them in the keys. Settlements gets them from Resource Places of Resource Map, else notice N20 |
| Input for harbours and passes at Settlements | **Removed** | Its rules only need the masks, so one wire less |
| Drawn place removes all others | Rule changed, not only the text | One drawn village now takes the place of one automatic village |
| "Lava" for volcanic rock through Masks | An own input Volcanic Rock | [CODE] `volcano` and `lava` are no mask keys (`maskset.rs:12-30`) |
| Ruin below one third | Below one half, for 50 years, near a place 3 times larger | One third would still almost never happen in our own test numbers (A) |
