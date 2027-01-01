# Settlements and routes: specification for v1.2.7 "First Settlers"

Marks: **[CODE]** = seen in the code (`release 1.1.6` unless `the old water branch` is named). **[SOURCE n]** = page opened and read in this work. **[SUMMARY n]** = seen only in a search summary; open it before the number goes into the program. **[ASSUMPTION]** or **(A)** = our first value. In a table or list headed "(A)", every number is an assumption.
Nothing here was run. All expected results are hand arithmetic from the formulas. The builder must measure them.
Names marked **new** need the owner's yes.

## 0. Short version

- One new node, **Settlements**, in the group Resources. It runs a small history: found, grow, trade, learn, split, shrink, end.
- Shortest graph: Height to Settlements. Good graph: Resource Map gives Masks, Mineral Deposits gives places.
- It always works on **one fixed grid of 256 cells** across the world, with steps of 10 years.
- Open settings: **Years**, **First places**, **Seed**. All others are folded.
- Five needs set the limit. Metals, salt and trade only give growth (decision 2).
- **Road Network can do the routes.** No new node is needed. It needs seven small changes (section 11).
- Two additive changes in the core are needed: extra columns for Points, and one flag for equal preview and build (section 8).
- With real ore rarity, most 16 km maps cannot reach Bronze alone. So a small "Outside trade" is proposed. This is a question for the owner.

## 1. Facts in the code that decide the design

| Fact | Effect here |
|---|---|
| [CODE] A Point has only position, z, scale, yaw, class and color (`crates/terrane-core/src/points.rs:34-41`). | People, year and level have no place. Section 8.1 adds them. |
| [CODE] Camera View draws a point as a disc with a radius of `scale` metres (`crates/packs/terrane-pack-render/src/points.rs:4-5, 33`). | `scale` must not be the number of people. A town of 5,000 would be a disc of 5 km. |
| [CODE] Road Network reads `scale` as town size and uses size x size / distance² (`crates/packs/terrane-pack-route/src/network.rs:235-242, 329-336`). | It must read People when they are there. |
| [CODE] A Global node uses S = min(context, max_res, sim_res), and a preview also has a cap of 1024 (`crates/terrane-core/src/eval/global.rs:37-57`, `eval/request.rs:104`). All built-in profiles use a context of 1024 or more (`build/profile.rs:165-173`). | With `max_res: 1024`, S is 1024 in preview and build. |
| [CODE] For a finer request, `prepare` gets its inputs as a box average of a 2x finer grid (`eval/engine.rs:639-670`, `eval/global.rs:72-74`). | The same graph gives slightly different input numbers in preview and in a 4K build. One changed place changes the whole later history. Section 8.2 repairs this. |
| [CODE] The `prepare` region has a margin of 5 % around the world (`eval/global.rs:66-69`). | Cut the margin off before the simulation. |
| [CODE] Points and paths must be the same set for every request region (`docs/node-contract.md`, rule 10). | Places come only from the `prepare` state, never from a tile. |
| [CODE] Mask keys are fixed keys or `user.<name>`; the fixed keys have no lakes and no river size (`crates/terrane-core/src/maskset.rs:11-29`). `the old water branch` adds `salt_water` (`maskset.rs:18` there). | Resource Map must send real amounts in new keys (section 2.2). |
| [CODE] No node with Locality Global gives Points today (search over all packs: only Halo nodes and Road Network handle them). | Test this combination first. It is the first risk of the build. |
| [CODE] Packs may not depend on other packs (`docs/node-contract.md`, rule 7). | Settlements lives in the same new pack as Resource Map and shares its reader code. |

## 2. Node card

`resources.settlements`, label **Settlements** (word approved by the owner as the later node; type id is **new**), group Resources.
*Villages and towns that begin, grow and trade over the years.*

`Locality::Global { base_res: 1024, default_res: 1024, max_res: 1024 }`. Not maskable. No primary, so bypass gives empty results.

### 2.1 Inputs

| Id | Label | Kind | Needed | Meaning |
|---|---|---|---|---|
| `height` | Height | Height | yes | Ground. `Combine::Ground` |
| `masks` | Masks | Masks | no | From Resource Map: amounts of water, food, wood |
| `mineral_places` | Mineral Places | Points | no | From Mineral Deposits: classes 101 to 109. `Combine::Auto` |
| `way_places` | Way Places (**new**) | Points | no | From Natural Ways: classes 201 to 204. `Combine::Auto` |
| `area` | Area | Mask | no | Painted: where people may live. 0 = nobody |

Without Masks, Settlements calls the same functions as Resource Map with their first values. Then one notice tells it. The result must be equal to a graph with Resource Map between them at its first values. This is a test.

### 2.2 What Resource Map must send (new keys)

The approved seven values are cut at 1 (food at 60 people per km², wood at 100) [CODE: trial, `res/proto/resources.py`, `people_full`, `fuel_full`]. A cut value cannot say how many people a place can feed. So Resource Map also sends the **ground itself**, not averaged:

| Key (**new**) | Value 0 to 1 means |
|---|---|
| `user.land.fields` | Quality of fields: slope x soil x warmth x rain x not marsh |
| `user.land.wild` | Grass and wild food; 1 = 10 people per km² |
| `user.land.fish` | People per km² of land from fish, divided by 20 |
| `user.land.wood` | Share of full forest that can grow here |
| `user.land.build` | Good building ground, as the output Land |
| `user.land.water` | log10(1 + people who can drink) / 6 |
| `user.land.peat` | Peat; 1 = 150 people per km² for a limited time |

It also sends `user.resource.building`, `user.resource.trade` (rename when Natural Ways has its name) and `user.resource.total`.
All keys are stored in projects. They cannot change after the release.

### 2.3 Outputs

| Id | Label | Kind | Content |
|---|---|---|---|
| `map` | Map | Color | First output. Picture of section 12 |
| `places` | Places | Points | One point for each place, also ruins. Order = founding order |
| `houses` | Houses (**new**) | Points | Single houses, class 311 to 313, at most 200,000 |
| `buildings` | Buildings (**new**) | Mask | Built ground, 0 to 1 |
| `fields` | Fields | Mask | Ground in use as fields |
| `forest_left` | Forest Left (**new**) | Mask | Forest after cutting, 0 to 1. For Plant Cover or a color node |
| `connections` | Connections (**new**) | Path | Who trades with whom: straight lines, not roads |
| `people` | People | Scalar, Unit Count | People per km² |
| `masks` | Masks | Masks | Input set plus `user.settlement.buildings`, `.fields`, `.forest_left` |

- **Why Houses and Buildings are two outputs:** on a 16 km world at 1024 pixels, one pixel is 16 m. A house is smaller. Buildings is right at every size; Houses is for 3D export and near views.
- `upsample`: Smooth for the masks, but Buildings and Map are drawn in `eval` on the request grid from the list of places. So a 16K build has sharp fields and roofs.
- Skip each output that nobody wants (`ctx.wants`).

**Classes of Places (new numbers, fixed for ever)**

| 301 Hamlet | 302 Village | 303 Town | 304 City | 305 Ruin |
|---|---|---|---|---|
| under 150 people | 150 to 999 | 1,000 to 4,999 | 5,000 or more | nobody lives here now |

150 and 1,000 are the numbers of the decision page that the owner saw. 5,000 for a city is (A).
Class numbers 101 to 204 belong to resources (plan, section 6), so a mix-up can be found.

**Extra columns of one place** (section 8.1): `people`, `founded`, `level`, `ended`, `around`.
`scale` = radius of the built ground in metres, at least 10. `yaw` = direction of the main street in **degrees**, as Plant Cover does [CODE: `crates/packs/terrane-pack-life/src/plants.rs:450-460`]. `z` = see the warning below. `color` = the color of its class.

**Warning, `z`:** Camera View reads z as the real height, but the 3D view adds the ground height to z for draped points [CODE: `crates/packs/terrane-pack-render/src/points.rs:4`, `crates/terrane-view/shaders/points.wgsl:25-27`, `crates/terrane-app/src/render_bridge.rs:1472`]. Plant Cover writes the ground height, so its points may stand too high in the 3D view. Write the ground height here too (export and Camera View need it) and correct the view: use `PointZ::Absolute`. Check this on screen first.

### 2.4 Settings

Open at first:

| Id | Label | First value | Range | Meaning |
|---|---|---|---|---|
| `years` | Years | 400 | 0 to 2,000, step 10 | Year 0 shows the first settlers |
| `first_places` | First places (**new**) | 0 = auto | 0 to 50 | Auto: one for each full 100 km² of land, 1 to 50 (A). So 2 at 16 km |
| `seed` | Seed | 0 | | Other choices between equally good places |

Folded (all labels **new**):

| Group | Id | Label | First value | Range |
|---|---|---|---|---|
| Growth | `growth` | Growth | 1 | 0 to 3. 1 = 1.5 % a year at best |
| Growth | `distance` | Distance between places | 0 = auto, 1.2 x Reach | 0 to 100 km |
| Growth | `max_places` | Most places | 2000 | 1 to 2000 |
| Growth | `bad_years` | Bad years | 0.5 | 0 to 1. 0 = every harvest is normal |
| Level | `start_level` | Start level | First farmers | five levels |
| Level | `highest_level` | Highest level | Early machines | five levels |
| Trade | `trade` | Trade | On | Off = no links. Own ore and Outside trade still work |
| Trade | `outside` | Outside trade | 0.3 | 0 = nothing comes from beyond the map |
| Use | `wood_use` | Wood use | 1 | 0 to 3 |
| Places | `drawn_places` | Drawn places | empty | Path knots. Each knot is a first place |
| Map | `show` | Show | Settlements | Settlements, Scarcest need, Level |

- `Float` has a `step` in this code [CODE: `crates/terrane-core/src/params.rs:24-33`]. Use Float with step 10 for Years.
- If Start level is above Highest level, use Highest level and give a notice.
- **Reach** is not a setting here. It has the rule of Resource Map (width / 4, from 100 m to 2 km).
- **Action "Keep places"** (`keep_places`, **new**): writes the present positions, sizes and founding years to Drawn places (knot width = people at founding, `attrs[1]` = year of founding). It gives `ActionResult::ParamEdits`, one undo step. After this, changes of the ground move no place. A knot with year 0 is a first place; a later year founds it then.

## 3. State and grids

- **Input grid S:** 1024 cells across. Cut to the world.
- **Work grid E:** 256 cells across, always. Each cell is the exact average of 4 x 4 cells of S. Rows follow the shape of the world. A cell is land when more than half of it is land. For a width that does not divide, use `WorldInfo::grid_region(256)`.
- E is 8 m at 2 km, 64 m at 16 km, 781 m at 200 km and 3.9 km at 1000 km.
- **Place:** position, founded, ended, mother, people P, level L, knowledge X, stores of metal, the link list.
- **Cell:** owner, walking cost to the owner, wood stock V, share in use as field.
- **Ore place:** what is left.
- Use f64 for all sums. Sum in a fixed order (cell index, then place index). Store costs as u32 decimetres.

**Reach on the grid:** `R = max(auto Reach, 3 cells of E, sqrt(land area / (1.45 x most places)) / 1.2)`.
The last part keeps the number under the limit. (1.45 = area for each place / distance², from random packing of discs, coverage 0.547; standard number, (A) until checked.)

| World | R | Distance 1.2 R | Most places that fit, all land |
|---|---|---|---|
| 2 km | 512 m | 614 m | 7 |
| 16 km | 2 km | 2.4 km | 32 |
| 200 km | 3.1 km | 3.7 km | 2,000 |
| 1000 km | 15.5 km | 18.6 km | 2,000 |

**One place can stand for many.** `n = max(1, own area / 12.6 km²)`. On a 1000 km world n is about 40. Then `people` is the central place and `around` is the country around it:
`people = fed by jobs + (P - fed by jobs) / n`, `around = P - people`. A notice tells it when n is above 1.5.
Without this rule each point of a continent would be a false city.

## 4. One step of 10 years

Do these in this order. Every read of another place uses its value at the **start** of the step. So the order of places never changes the result.

1. **Owners.** Only if a place began or ended: new walking cost and owners (4.1).
2. **Own needs** of each place (4.2).
3. **Links and centers** (4.3).
4. **Trade** (4.4).
5. **Limit and people** (4.5).
6. **Use:** cut wood, regrow wood, take ore (4.6).
7. **Level** (4.7).
8. **End** weak places (4.5).
9. **New places** (4.8).

Year 0 is the state after the first places are set. `Years` only sets the number of steps. So the history to year 300 is the same with Years = 300 and Years = 800. The slider shows a true history. This is a test.

### 4.1 Owners: one walk from all places at once

Dijkstra from all places on E, 8 neighbours, integer costs. Tie: lower cost, then lower place number, then lower cell.

- Walking cost of a move of length l and grade g: `l x exp(3.5 x |g|)`. The usual walking rule is speed = 6 exp(-3.5 |g + 0.05|) km/h [ASSUMPTION: from memory, Tobler 1993; not opened]. We drop the 0.05, so both directions cost the same.
- Sea, lakes and boat rivers: a move on water costs 0.2 x l. Going on or off a boat costs 2 km (A). Cells reached over water never become fields or forest of the place.
- Streams cost 100 m to cross (A).
- **Fields and wild food:** own cells with cost up to R. **Wood:** own cells with cost up to 2 R.
- Where two owners touch, keep the cheapest crossing `cost a + move + cost b`. This gives the **neighbour graph** with no extra search.

Why so small: in one early farming region, farms and hamlets were often only 10 to 20 minutes' walk apart [SOURCE 1]. One study there tests feeding areas of 2 and 5 km [SOURCE 1]. Our 2 km is inside this range.

### 4.2 Own needs, all in people

a = area of one cell in km².

| Need | People that the own land can carry |
|---|---|
| Water | The largest of: river or fresh lake within 1.5 km x min(1, R / 2 km), 20 % of its flow at 50 litres a day (A); well 1,000 x quality (A); spring 200 (A). Read `user.land.water`. |
| Food F | `sum of a x (Y x fields x H + 10 x wild x (1 - fields) + 20 x fish)` over cells up to R. Y from 4.7. H = harvest, below. |
| Firewood and Coal | `0.04 x sum of V / need for one person`, plus peat, plus coal (4.6) |
| Building Material | `2000 x min(1, building value / 0.2)` (A) |
| Land | `(room / 0.134)^1.5`, room = hectares of good building ground within R / 2 |

- Before level 2: Y = 0 and wild counts 0.05, so 0.5 people per km² (A).
- **Harvest** for the decade: h = hash of seed and decade. `H = 1 - bad_years x 0.25 x h³`. If h is above 0.97, `H = 1 - 0.4 x bad_years`. The whole map has the same bad decade (A).
- **Land formula:** built hectares = `0.134 x people^(2/3)`. The power 2/3 fits 125 Roman sites for street area and public squares [SOURCE 2]. That we use it for all built ground is (A). 0.134 is fitted to one early village: about 300 people [SOURCE 1] on 6 hectares (A).
  Check: 1,000 people = 13 ha; 10,000 = 62 ha, so 161 people per hectare. A mean of 13,607 people per km² = 136 per hectare is reported for old cities [SUMMARY 3].

### 4.3 Links and centers

A **link** can begin when both places have at least `150 x min(1, (R / 2 km)²)` people, but not less than 20 (A).

1. Candidates: edges of the neighbour graph with cost up to max(25 km, 3 x distance setting) (A: one day of walking).
2. Order: `people x people / cost²`, large first. Tie: lower numbers.
3. Do not build when the present links give a way up to 1.3 x this cost. This is the same rule and the same first value as Road Network [CODE: `network.rs`, step 4 of the module text; Detour 30 %].
4. A link stays until one end is a ruin. Keep its first year.

A **center** of place i: among its 24 nearest places on the links, take j with at least 1.1 x its people and the largest `P x exp(-cost / 15 km)` (A). A center is always larger, so there is no circle. Each place then sends `served people` up the tree: `served = sum over children (their people + their served)`.

### 4.4 Trade

All goods are counted in people. A place offers food, wood and metal. Water and land cannot be traded.

- **Offers, only with a link:** food = max(F - P, 0.15 x F). Wood = max(wood - P, 0). So towns can take up to 15 % of a harvest (A).
- **Income in people** (what others feed):
  - market: `0.06 x served` (A);
  - miners: number x what one miner feeds (4.6);
  - way: `0.05 x P x way value` near a harbour, pass or boat river (A);
  - barter: `0.1 x P`, one time, when the place has a link (A).
- **Wants:** up to 2 x P for food, wood and building material. Lowest own value first.
- **Price in income:** food 1, wood 0.3, building material 0.1 (A).
- Make a list (cost, buyer, seller) of up to 24 sellers for each buyer. Sort by cost, then numbers. Fill it from the top while offer, want and income remain.
- **Loss on the way:** arrives = sent x exp(-cost / D). D = 40 km food, 15 km wood, 200 km salt, 400 km metal (A). Nothing goes beyond 2 D.

Water transport was much cheaper than land transport before machines [SUMMARY 4]. The factor 5 in 4.1 is (A).

**Outside trade.** The map is a part of a larger land. One Dijkstra from the land and sea edge of the map gives the cost to the edge. `door = outside x exp(-cost / 20 km)`; use x 2, at most 1, when the way value is above 0.5 (A).
With door of 0.1 or more, the place can get metals and salt. It also adds `5,000 x door` people who buy ore and salt from here. Outside never gives food, wood or water.

### 4.5 Limit, people, end

`K = min(water, food + bought food - sold food, wood + bought, building + bought, land)`. Store which one is the smallest: this is **Scarcest need**.

- **Salt:** with salt from a place, the sea or trade, food x 1.05 (A). Decision: metals and salt never lower K.
- **Growing**, P below K: `P = K / (1 + (K / P - 1) x exp(-r x 10))`, r = 0.015 x Growth.
- **Shrinking**, P above K: `P = K + (P - K) x exp(-0.03 x 10)`. Half of the excess is gone in 23 years (A).
- K = 0: P falls the same way to 0.

These are exact solutions, so a step of 10 years is stable. `exp` from `ops::fmath`.

**Why 1.5 %:** the expected rate at the start of farming is 1 to 2 % a year; the study finds 1.9 to 3.2 % in two short growth times, and the first growth of about 250 years was followed by about 200 years of decline [SOURCE 5]. Free growth from 40 people to 480, with K = 600, takes 269 years.

**End.** Group size at founding: `G = clamp(40 x (R / 2 km)², 10, 40)`. Below G / 2 people, the place ends: P = 0, `ended` = year, class 305. The last people go to the nearest linked place. If a later group chooses a site within 0.3 R of a ruin, move the site onto the ruin. Add a **new** point and keep the old one, so the order of the points never changes.

### 4.6 Wood, peat and ore run out

**Wood**, m³ per hectare in each cell. Largest stock `Vm = 200 x wood x (1 - 0.8 x field share)` (A). Start with Vm.
1. The place needs `P x 1 m³ x cold factor x wood_use` a year, plus charcoal. Cold factor from Resource Map (0.5 to 2.5).
2. It can take at most 4 % of the stock a year. It takes from its cells in proportion to `V x exp(-cost / R)`, never more than 40 % of a cell in one step.
3. Regrowth in one year: `12 x v x (1 - v)` with v = V / Vm, at least v = 0.02. Use the exact logistic step with rate 0.06 a year.

Best growth is 3 m³ per hectare and year, the upper end of the plan's source [ASSUMPTION; FAO not reachable]. Result:

- Old forest: 4 % of 200 m³ = 8 m³ per hectare = wood for **800 people per km²** at first.
- In balance: v = 1/3, 2.7 m³ = wood for **267 people per km²**. So many places grow on old forest, then lack wood.
- Left alone, a cut forest reaches half of its stock in about 65 years.

**Miners** work an ore place inside 2 R of walking cost, from the level in the table. The nearest place owns it. Number = min(25 % of P, 100 for a small place, 2,000 for a large one) (A).

| Kind (A) | From level | One miner makes a year | Wood for 1 kg | Feeds | Small place holds | People need a year |
|---|---|---|---|---|---|---|
| Copper | Bronze | 50 kg | 0.3 m³ | 4 | 200 t | 0.09 kg |
| Tin | Bronze | 20 kg | 0.3 m³ | 6 | 50 t | 0.01 kg |
| Iron | Iron | 200 kg | 0.08 m³ | 3 | 1,000 t | 1 kg |
| Coal | Early machines | 50 t | saves 2.5 m³ for 1 t | 2 | 5 million t | wood need |
| Salt | First farmers | 2 t | 0 | 3 | does not end | 6 kg |

- A large place holds 1,000 x more. `scale` 0.3 = small, 1 = large (`rarity.md`, section 3).
- A place learns to mine **one level early** for its first metal: a First farmers place next to copper can mine copper. Else no first metal could ever exist.
- Only sold goods count: `min(made, need of all people on the links within 2 D, plus outside)`.
- 100 iron miners empty a small place in 50 years and use 1,600 m³ of wood a year. This is as much as 1,600 people. So iron villages often lose their forest first.
- Peat: one map amount = 500 years of full use (A). Coal and ore never return.
- Bog iron (Peat value above 0.3 in reach): 20 % of the iron need, no jobs, no end (A).

### 4.7 Level

| No. | Level | Food Y, people per km² of best fields | Knowledge needed, years | Also needed |
|---|---|---|---|---|
| 1 | Gatherers | 0 | 0 | nothing |
| 2 | First farmers | 30 | 0 after a Gatherers time of 150 | fields quality 0.1 in reach |
| 3 | Bronze | 60 | 300 | copper and tin |
| 4 | Iron | 90 | 600 | iron |
| 5 | Early machines | 250 | 2,200 (see P3.md) | coal, iron, 250 people, and way value 0.5 or a link |

Food numbers are from the plan, section 7 (A). Knowledge is a **game speed (A)**. Real times were thousands of years. The help must say so.

- Knowledge X starts at the value of Start level. Each step: `X += 10 x (0.5 + 0.5 x min(1, P / 500) + 0.5 x min(1, links / 3))`. So the best place learns 3 x faster than a lonely hamlet.
- Linked places teach: `X += 10 x 0.02 x (highest X of the linked places - X)`, only up.
- Level = the highest level with enough knowledge and with at least half of its metal need, from own ore, links or outside. **A level can be left out:** iron without bronze is allowed.
- **Metal lost:** tools last 50 years (A). After this, the level falls to the highest level that has its needs, but not below 2.
- A new place takes X and L of its mother.

### 4.8 First places and new places

**Site value** of a land cell: `Total x (1 + 0.3 x near water) x (1 + 0.3 x way value) x (0.9 + 0.2 x hash(seed, cell))`. Zero where building value is below 0.5, Area is below 0.5, or an owner is within the distance setting. Average Area over E. No site in the outer 1 cell.

**First places:** Drawn places first. Then best site value, one after the other, with the distance setting. If First places is 0 and there are drawn places, use only these. Each begins with G people.

**Later:** a mother can send people when P is at least 0.7 x K and at least 3 x G (A).
1. Sort mothers by P / K, large first, then number.
2. Each looks at sites within 4 R of walking cost (over water also). From the 64 best values take the site with the largest `value x min(1, free food there / (4 x G))`.
3. The free food must be at least 1.5 x G at the level of the mother.
4. The mother gives G people. At most one group for each mother and step. Set the new distance at once, so the next mother sees it.
5. Stop at Most places. Notice.

## 5. How a village becomes a town

There is no rule "at 1,000 people build a town". It comes from the center rule:

1. All villages live from their own land. K is about 300 (First farmers) to 830 (Iron) for a full circle of 12.6 km².
2. One is a little larger. Its neighbours choose it as center. It gets 6 % of all people that it serves.
3. It buys food from the 15 % that villages can sell. It grows above its own land.
4. A larger town is a stronger center. Towns choose a city in the same way.
5. The limit is food within 80 km of land cost, or 400 km by water. So large cities stand at water.

Hand check, 16 km plain, Iron: 32 places x 550 people = 17,600. The center serves 17,000: 6 % = 1,020. Its own land gives 550. With barter (10 %) it can have (550 + 1,020) / 0.9 = about **1,750 people**. The villages can sell 2,600, so food is enough.
Hand check, 200 km: a center can reach about 5,000 km², 250 villages, food for about 19,000 people by land. So the first city has **about 10,000 to 30,000** people.

## 6. Decline: four ways

| Cause | What the user sees |
|---|---|
| Old forest is used | K for wood falls to a third in some decades. The place buys wood, or shrinks |
| Ore is empty | Income of the miners is gone. After 50 years the level can fall. Food falls with it |
| A center dies | Children choose another center or lose their trade |
| Bad decade | A small drop on the whole map, then new growth |

Not in this version: war, illness, dead soil, climate change over time, people who move to a better place at once. List them in the help as not included.

## 7. Notices (all **new**)

One notice at a time, the first that fits:

1. "No land, so nobody can live here."
2. "No place is good enough. {Need} is missing." It names the need that is smallest on most of the land.
3. "Resources: estimated from the height. Connect Masks of Resource Map to Masks for a better result."
4. "Each place stands for about {n} villages, because the world is large."
5. "The limit of 2000 places is reached."
6. "No metal here. Places stay First farmers. Raise Outside trade or Ore amount."
7. "{n} drawn places are in water, on steep ground or outside the world."

Statistics: `places`, `ruins`, `people_total`, `largest`, `towns`, `links`, `steps`, `ms`.

## 8. Changes in the core (additive)

### 8.1 Extra columns for Points

```rust
// PointSet, new field; empty = none. Point itself does not change.
#[serde(default, skip_serializing_if = "PointExtra::is_empty")]
pub extra: PointExtra,          // names: Vec<Cow<'static, str>>, values: Vec<Vec<f32>>, one Vec per name
```

- A search found no struct literal of `PointSet` in other crates: all use `default()` and `push` [CODE: grep over `crates/`]. So this should compile without other changes.
- `push` and `FromIterator` leave it empty. `is_consistent` also checks that each column is empty or has n values. Nodes that filter points must keep or drop it as a whole; never leave a wrong length.
- CSV has the fixed header `x,y,z,scale,yaw,class,r,g,b` [CODE: `crates/terrane-core/src/io/points_out.rs:17`]. Add the names after it only when there are extra columns. Old files stay equal byte for byte. PLY: the same with float properties.
- `Data::bytes` counts 34 bytes for each point today [CODE: `crates/terrane-core/src/data.rs:126`]. Add 4 x columns.
- Check cache files on disk: they need a new version if they store Points.

### 8.2 The same places in preview and build

**Promise A (must hold, bit for bit):** the same input fields give the same places for any request size, tile, thread count and order. The node reads only its S grid, so this is easy.

**Promise B (needs one new flag):** for a graph of nodes that do not depend on S, the preview and a build of any size give equal places.
Add `NodeSpec::plain_prepare: bool`, first value false. When true, `plan_global` sets `ss = false`. Then `prepare` reads the graph at S directly, in both cases. Use it for Settlements, Resource Map, Mineral Deposits and Natural Ways.

**What cannot be promised:** Hydraulic Erosion can run at 1024 in a preview and at 4096 in a Final build, so it gives another ground [CODE: rule in `global.rs:37-57`; `build/profile.rs:165-173`]. GPU and CPU can also differ a little. Then places can move. Three helps:
- The 256 grid averages small differences.
- Total, needs and walking cost are rounded to 1/256 of their range before they are compared. This makes a change rare, not impossible.
- The action **Keep places** fixes them. Say this in the help, and in a build notice when a node with another S is above it.

### 8.3 Other rules

- No thread in the step loop is needed. If one is used: `ops::par` and ordered sums only.
- `ctx.cancelled()` each step and every 4,096 cells of a search. Cancel within 100 ms (contract, section 8).
- State: 256 x 256 cells, 8 fields of 8 bytes = 4.2 MB, plus 2000 places. The S inputs are up to 9 masks x 4 MB = 38 MB; free them after the average.

## 9. Cost

Counted, not measured (A):

| Part | Work | Guess, 1 core |
|---|---|---|
| Average S to E | 9 maps x 1 million cells | 15 ms |
| Owners | 65,536 cells, 8 neighbours, heap | 10 ms, only when places change |
| Cells: food, wood | 65,536 for each step | 1 ms for each step |
| Trade with 2,000 places | 2,000 x 24 nearest on a graph with about 3 edges for each place, sort 48,000 | 25 ms for each step |
| New places | 64 sites x mothers, small windows | 5 ms for each step |
| Map | request pixels, bins of places | 40 ns for each pixel |

- 16 km, 400 years, 40 steps, 30 places: about **0.5 s**. Goal: under 1 s.
- 1000 km, 2,000 years, 200 steps, 2,000 places: about **8 s**. Goal: under 10 s in a build, with progress and cancel.
- If the second goal fails: keep the seller lists until the links change. Do not use another grid for the preview.
- Moving the Years slider runs it again. Store a state each 100 years inside `prepare`? No: the contract allows no hidden state between calls (rule 3). The first version runs again.

## 10. Checks against known facts

The builder prints these for 20 seeds. A value outside is a reason to look, not always a fault.

| Check | Known | Target |
|---|---|---|
| Distance to the nearest place, 16 km, year 800 | Early farms 10 to 20 minutes apart [SOURCE 1]. Medieval villages about 2 to 4 km (A) | median 2.4 to 4 km |
| Villages to each center | England in 1200: one market for 366 km² [SUMMARY 6] | one town for 100 to 500 km² of settled land |
| Trade distance of small towns | Half of the partners within 10 km [SUMMARY 6] | median link cost 3 to 10 km |
| People per km², whole wet land, Iron | England 1086: 1.25 to 2 million [SUMMARY 7], on about 130,000 km² (A) = 10 to 15. About 1300: 4 to 6 million [SUMMARY 8] = 31 to 46 | 10 to 50. A very good plain up to 70 |
| People per km², First farmers | (A) | 3 to 25 |
| Early village | 40 to 50 long houses, about 300 people [SOURCE 1] | largest First farmers place without trade 200 to 400 |
| Rank and size, 200 km | A clear 1/rank rule in Europe only after 1500 [SUMMARY 9]. Earlier: other forms | log rank to log size, places above 1,000: slope -0.7 to -1.5. Do not force it |
| Share in towns | about 5 to 15 % (A) | 3 to 20 %. Never above 15 % + water trade |
| Growth of the whole map, first 200 years | 1 to 2 % expected [SOURCE 5] | 0.5 to 1.5 % |
| Built ground | 2/3 power [SOURCE 2] | exact |

## 11. Routes after settlements: use Road Network

**Answer: yes, Road Network can do it. No new node.** Keep "Trade Routes" as a proposed template or preset name only. The owner has seen the name Trade Routes as a node, so tell the owner about this change.

It already does most of the work [CODE: `crates/packs/terrane-pack-route/src/network.rs:1-37`]: large links first, no road when the roads give a short way, new roads join old ones, and slopes cost more.

What does not fit today:

| Fault today [CODE] | Change |
|---|---|
| Size = `scale` (`network.rs:235-242`). It would be the built radius. | 1. Use the column `people` when it is there. Else `scale`. |
| Every class is a town (same lines). Clay pits and ruins would get roads. | 2. Skip classes 101 to 204 and 305, with one notice. Classes 0 to 100 stay towns, so old projects do not change. |
| It makes its own links (`candidate_links`, `network.rs:273`). | 3. New optional input **Connections** (Path). Ends within one cell of a town give the links. Then Neighbours has no effect. This is how both nodes use the same connections, with no shared code. |
| Order = size only. | 4. With years: older links first, in groups of 50 years, then by size. New roads then follow old roads. |
| Only ground below sea level is water (`assist.rs:226-236`). A road can go through a mountain lake. | 5. New optional input **Masks**. Lake or sea: cost as the sea now, x 20. `fresh_water` without lakes = stream: + 200 m for each crossing (A). Natural Ways value lowers the cost by up to 30 % (A). |
| Roads have no size. | 6. Count people on each road piece: add `people x people / cost` of each link to each step that it uses. Write knot `width` = 2, 4 or 6 m (track, road, main road), `attrs[1]` = traffic 0 to 1, `attrs[2]` = first year. **Do not use `attrs[0]`:** Route Grade reads it as "no earthwork" (`geom.rs:18`). |
| At most 1,000 towns (`network.rs:58`). | 7. Raise to 2,000. Measure first: spanning tree and nearest search are O(n²). With Connections they are not needed. |

Water links: Settlements writes `attrs[1] = 1` on a connection that goes mostly by boat. Road Network makes no road for it. Harbours in use are Places near such a link; they get a small landing in the Map.

**Connections path:** one polyline with two knots for each link. Knot position = exact position of the place. `attrs[1]` = 1 by boat, `attrs[2]` = first year, `width` = 1, `strength` = trade 0 to 1.

New settings: none. `impl_version` rises by 1. When no new input is connected and no point has `people`, the result must be equal to today, bit for bit, except the skipped classes.

**Chain:** Settlements Places to Towns; Settlements Connections to Connections; Height; Masks. Roads to Route Grade. Its default Width of the road is one number; it does not read knot width today (search in `grade.rs`). Leave this for later.

**No loop:** roads never go back into Settlements. The trade cost inside Settlements uses the walking cost, with x 0.7 after a link is 50 years old (A), as a sign of the better road.

**Second choice if the owner wants its own node:** `resources.trade_routes` with the same function in the route pack. It costs one more page, example, tests and name, and gives no new result.

## 12. How it looks on the map: natural, not cartoon

The picture is an **air photo of old land**, not a board game. No icons of houses, no flags, no thick black lines, no bright circles. Names and numbers are not in the picture.

**Base:** the relief shade and height colors of the approved export look (Look F). In the the old water branch branch this is `crates/terrane-app-core/src/map_style/relief.rs` [CODE]. Settlements cannot call app code, so it uses the plain shade of Resource Map. When Map goes into a color node, only the settlement layer matters.

**Layers from below to above:**

1. **Forest edge.** Where wood is cut: grass and light brown, sRGB 150,146,104, mixed by 1 - Forest Left. Soft edge of about one cell with noise.
2. **Fields.** Strips, not squares. Near the place: small pieces of 0.3 to 1 ha; far: 1 to 3 ha. Long side along the contour line on slopes above 5 %. Directions change slowly from place to place.
   Colors, each piece one by hash: straw 196,178,118; young green 128,142,82; brown earth 138,112,82; resting grass 146,150,100. Difference in brightness at most 12 %. Edge: a line of 1 to 2 m, 8 % darker. Tree lines on 10 % of the edges.
   The outline follows the best ground, so rivers, steep ground and marsh stay free.
3. **Paths of the place.** Three to six pale brown lines, 2 to 3 m wide, from the center to the fields and to linked places. They fade at 0.6 R.
4. **Built ground.** Not a circle. Take points by rising walking cost from the center until the hectares of 4.2 are full. So it follows the street, the river bank and the terrace. Color: worn earth 158,140,116, soft edge.
5. **Houses.** Only when a pixel is 4 m or smaller. Rectangles 5 x 8 m (level 1 to 2: 6 x 20 m long houses with few of them), 6 x 10 m later, along the paths, gap 3 to 15 m, turned by up to 8 degrees. Roofs: straw 142,124,92; wood 112,98,80; tile 150,92,70 from level 4 and only in towns. One shadow side from the light at 315 degrees.
   Number of houses = people / 5 (A).
6. **Town.** Denser center, one open square (10 m² for each person was measured for old public squares [SOURCE 2]; use at most 3 % of the ground (A)), a wall line from level 3 above 1,000 people (A), 3 m, grey 128,122,114. No towers.
7. **Mine.** Bare grey-brown patch with 1 to 3 small heaps at an ore place in use.
8. **Ruin.** Low grass-covered outlines, 6 % lighter than the grass. No fields. After 100 years: only the outline.

**New look (the user chose it from pictures, 31 December 2026).** It replaces the points 4 to 6 and 8 above,
and the table below, for the picture only. The outputs Buildings and Fields keep the true outline (point 4).

- A place is drawn with the radius 75 m x people^0.22, never smaller than its true radius. Near neighbors
  become smaller together, so they do not overlap. A ruin takes no room.
- Hamlet: houses at a path. Village: rows of houses, gardens, a church from 150 people. Town: blocks, a square,
  a church green, and from the level Bronze and 1,000 people a wall with towers and gates. City (5,000 people):
  also a keep. Level Gatherers: tents around a fire.
- Growth adds houses or blocks outside; the inner ones stay.
- Houses are visible up to 40 m for each pixel. From 20 to 40 m they fade into a small sign with a light edge.
- Town Layer has the places alone. Map with Draw towns off and Town Layer over it give the full Map
  (test `the_town_layer_over_the_plain_map_is_the_map`).

**When a pixel is large**

| Pixel | Draw |
|---|---|
| up to 4 m | all layers |
| 4 to 30 m | fields as pieces, built ground as texture, no single house |
| 30 to 200 m | fields as one soft tone, place as a small spot with a real outline |
| above 200 m | a spot of at least 1.5 pixels for a town and 0.8 for a village, dark warm grey 92,80,70, soft edge. Fields only change the ground tone |

Do not change size or color with the view zoom inside the node. The 3D view draws Places as equal discs of 3 pixels in one color today [CODE: `crates/terrane-view/src/points.rs:71-93`, `crates/terrane-app/src/render_bridge.rs:1467-1477`]. For First Settlers, let the view use the radius `3 + log2(people / 100)`, from 2 to 9 pixels, and a thin light edge. This is a small change of its own.

**Show = Scarcest need:** the land of each place in one quiet tone: water 90,130,170; food 190,160,80; wood 110,95,70; building 150,120,110; land 130,130,130. **Show = Level:** five steps of one brown, light to dark. Both have a small legend, as Resource Map.

**A person must look** at: 16 km with 4,096 pixels, one place at 1 m pixels, 200 km with 2,048 pixels. A test cannot say "natural".

## 13. Eight test worlds

Fixed seed 1, 16 km and First farmers if not said. R = 2 km, Bad years 0, so that the arithmetic can be checked. "Year 0" etc. are the setting Years. Bounds are goals from hand arithmetic; change them once after the first good run, with a reason in the commit.

| No. | World | Expected result |
|---|---|---|
| 1 | **Good plain.** Gentle slope 0.5 %, fields 0.7, wild 1, wood 0.6, one river in the middle, wells good everywhere. Outside trade 0. Highest level First farmers | Year 0: 2 places with 40 people. One place alone: K = 12.6 x (30 x 0.7 + 10 x 0.3) = **302** ± 5 %. Year 800: 20 to 32 places, nearest distance never under 2.4 km, largest 1 to 4 x the median (center: 200 + 6 % of 6,400 people) |
| 2 | **Same, iron.** Start level Iron, one large iron place, Trade on, wood 1 | Year 800: one clear center with 1,100 to 2,200 people (class Town). Villages 300 to 800. 30 to 70 people per km². Same with Trade off: no place above 850 |
| 3 | **Dry land with one river.** Fields only within 1 km of it, no wells | All places within 1.5 km walking cost of the river. 50 to 250 people each at Iron. No place on the empty plain. Scarcest need: water or food |
| 4 | **Forest ends.** One drawn place, Most places 1, level Iron, fields 0.7, wood only on 1 km² | First 800 people can use the wood. P rises above 400, then the wood limit falls. By year 600: **200 to 330 people**, Scarcest need Firewood and Coal, Forest Left there 0.25 to 0.4. No jumps up and down of more than 5 % after year 700. With Wood use 0 it reaches 750 or more |
| 5 | **Mine.** Four food villages (830 people each at most) and one drawn place on poor ground (food for 150) beside a small iron place, level Iron, good wood, Outside trade 1 | Buyers: about 5,500 people, so 5.5 t a year and 28 miners who feed 83 people. The mine place has about 260 people (200 to 330). The iron ends after 120 to 300 years. 80 years later it has at most 180 people: 150 plus barter. It is a village or a hamlet, not a ruin |
| 6 | **Two valleys and a pass.** West: food, no wood after 100 years. East: forest, poor fields. One pass between them | With Trade: a connection over the pass, West more than 20 % larger than with Trade off. If the pass is closed by a wall of 60 %: no connection, and West shrinks |
| 7 | **Small, large, and not square.** (a) 2 km good land. (b) 200 km mixed. (c) 1000 km. (d) 16 x 48 km | (a) 2 to 7 hamlets with 10 to 60 people, no town. (b) at most 2,000 places, first city 5,000 to 40,000, near water. (c) notice "stands for", no central place above 100,000. (d) R from the shorter side, no error |
| 8 | **Nothing and nearly nothing.** (a) all sea. (b) steep mountains, 40°. (c) flat rock with no soil and no water. (d) Area painted 0. (e) Gatherers only | (a) to (d): empty outputs, one correct notice, no error, no NaN. (e) fish 0, wild 1: only 6 people for each circle, so no place of 40 can live. Coast with fish 1: camps of about 60 to 250 people |

**Tests for all worlds**

- Preview 512 and 1024, builds 1024 and 4096, whole and 3 x 3 tiles, 1, 2, 4 and 7 threads: `places` equal bit for bit with a synthetic height.
- Years 300 is the start of Years 800: same points, founding years and positions.
- The sum of wood taken = wood used + wood sold. Ore never below 0. Bought = sent - lost. Income never below what is bought.
- Decade 0 to 40 with no trade: P equals the logistic formula within 1e-9.
- All places stand on land with building value of 0.5 or more, except drawn ones.
- Fields never lie on water, on built ground, or on slopes above Farm slope.
- Links: all numbers finite; no center circle.
- Seeds 1 to 20 on the trial world: no two seeds give the same first two places in more than half of the cases, if the best sites are nearly equal.
- Old Road Network projects give the same roads.

**Trial picture.** Use the three trial worlds (`res/pics`, 16 km, dry, 2 km). The trial found places that could feed 540 to 860, 140 to 330 and 45 to 50 people (plan, section 5). With Start level Iron and no trade, K must be near these numbers.

## 14. Lesson: "Find a good place for a village"

File `assets/tutorials/village-place.json`, same form as the present lessons (id, version, title, minutes, summary, steps with title, body, target, look_for, done_when) [CODE: `assets/tutorials/`, `crates/terrane-app-core/src/tutorial/lesson.rs`]. It needs a new template **First Village** (**new**): 16 km, coast and mountains, Resource Map and Settlements ready. About 10 minutes. The text is a proposal.

| Step | Title | Text | Done when |
|---|---|---|---|
| 1 | Open the map | Click Templates in the sidebar. Double-click First Village. You see mountains, a plain and the sea. Nobody lives here yet. | Template opened |
| 2 | What do people need? | They need water, food, firewood, building material and good land. If one is missing, the others do not help. | Manual |
| 3 | Look at the water | Click Resource Map. Set Show to Water. Dark places have fresh water near. The sea is salt water. People cannot drink it. | Setting changed |
| 4 | Look at the food | Set Show to Food. Fields need flat ground, soil, rain and warmth. | Setting changed |
| 5 | Find the weakest need | Set Show to Total. It is the smallest of the five needs, with a little extra for metal and easy ways. Find a dark place near a river. This is your place. | Setting changed |
| 6 | See the first settlers | Double-click Settlements. Set Years to 0. Did they choose a place near yours? | Setting is 0 |
| 7 | Let time pass | Set Years to 200, then to 400. Villages grow. Full villages send people to new places. | Setting is 400 |
| 8 | Put your village on the map | Open the group Places. Click Drawn places. Click your place on the map. Set First places to 1. | Setting not empty |
| 9 | Make it difficult | Draw a place high in the mountains. Set Years to 400. Set Show to Scarcest need. What is missing there? | Setting changed |
| 10 | What you learned | Look for the weakest need, not for the best one. Trade can bring food and wood. It cannot bring water. | Manual |

- Step 8 keeps other villages: later places come from the first one.
- Use the present kinds `document_opened`, `param_is`, `param_changed` and `manual` [CODE: `crates/terrane-app-core/src/tutorial/condition.rs:79-95`]. No new kind is needed.
- Test: each step can be done in the template, and step 9 really names one missing need.

## 15. Build order

| Step | Content | Depends on |
|---|---|---|
| 1 | Core: extra columns for Points, CSV, `plain_prepare`; a tiny Global node with Points as a test | - |
| 2 | `settle/state.rs`, `settle/walk.rs`: E grid, owners, neighbour graph | 1 |
| 3 | `settle/step.rs`: needs, people, end, new places. Worlds 1, 3, 4, 8 without trade | 2, keys of Resource Map (test fields are enough) |
| 4 | `settle/trade.rs`: links, centers, trade, ore, levels. Worlds 2, 5, 6, 7 | 3 |
| 5 | `settle/draw.rs`: Map, Fields, Buildings, Houses. A person looks | 3; may run beside 4 |
| 6 | Road Network changes | 1; may run beside 2 to 5 |
| 7 | Page in `docs/nodes`, example, names, search words, template, lesson | 4, 5 |

One table holds all numbers of this file (`settle/numbers.rs`), each with its mark: source or assumption.

## 16. Open questions for the owner

1. **Outside trade:** may metal come from beyond the map edge? Proposal: yes, a little (0.3). Without it, in the plan's estimate 76 % of 16 km maps have no copper, 70 % no iron and 99 % no tin (`rarity.md`, section 4), so most stay First farmers.
2. **Routes:** Road Network with small changes in place of a new node Trade Routes? Proposal: yes.
3. **Speed of learning:** about 300 to 600 years to Iron, much faster than history. Proposal: yes, and the help says it.
4. **City from 5,000 people?** Proposal: yes.
5. **Names:** all words marked **new**.
6. **Play button for Years:** the decision page had one. It is not in this file, because it is app work. In this version or later?

## 17. Risks

- Preview and build can differ below an erosion node. This is the largest risk for trust. Section 8.2.
- Many numbers are assumptions. Small changes of trade numbers can make one very large town or none. Tune worlds 2 and 7b first.
- Wood and people act on each other with a delay. If world 4 swings, lower the 4 % to 3 %.
- Resource Map gets seven more keys: 28 MB at 1024. It may leave out keys that nobody reads.
- The three speeds of growth (people, learning, new places) were never run together.
- The map can look like a pattern when all fields have one size. Look at it early.
- No source was opened for: food for each km², wood for each person, medieval distance of villages, ore use, transport price.

## Sources

Opened and read through a page reader (not every page to its end):
- [SOURCE 1] Early farming in Central Europe, chapter 7 of *Subsistence and Society in Prehistory*. https://www.cambridge.org/core/books/subsistence-and-society-in-prehistory/integrated-case-study-i-early-farming-in-central-europe/FE48D1DBDDF5C65AA54C4090720990A0
- [SOURCE 2] Hanson, Ortman, Bettencourt, Mazur 2019, *Urban form, infrastructure and spatial organisation in the Roman Empire*, Antiquity 93. https://www.cambridge.org/core/product/0A1433E14B6469E08B2B027B7C54ED6B/core-reader
- [SOURCE 5] Growth rates in the Early Neolithic of the Central Balkans, Radiocarbon 66, 2024. https://www.cambridge.org/core/journals/radiocarbon/article/addressing-the-intensity-of-changes-in-the-prehistoric-population-dynamics-population-growth-rate-estimations-in-the-central-balkans-early-neolithic/1385A21A383D2C4FCA1E3BFF7681B809

Search summary only:
- [SUMMARY 3] Storey, *The population of ancient Rome*, Antiquity. The open page did not show the number. https://www.cambridge.org/core/journals/antiquity/article/population-of-ancient-rome/BACD7DF32B0B77609CD6713B8AF88882
- [SUMMARY 4] Old road transport cost much more than river and sea. https://repository.uantwerpen.be/docman/irua/c0831b/152247.pdf
- [SUMMARY 6] Markets in medieval England. The summary did not say which page gave which number. https://archives.history.ac.uk/gazetteer/fullintro.html and https://www.medievalists.net/?p=3833
- [SUMMARY 7] People in England in 1086. https://mail.domesdaybook.co.uk/life.html
- [SUMMARY 8] English people about 1300. https://warwick.ac.uk/fac/soc/economics/seminars/seminars/conferences/venice3/programme/english_medieval_population.pdf
- [SUMMARY 9] City sizes 1300 to 1800. https://mpra.ub.uni-muenchen.de/83096/1/MPRA_paper_83096.pdf
