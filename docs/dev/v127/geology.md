# Geology and ore rarity: rules for v1.2.7

This file replaces `res/rarity.md` and the ore parts of `res/plan.md` (sections 2 to 4, decision 3).
Owner's decision 3: no fixed number of ore places. Rarity comes from geology.

**Marks**
- [CODE] seen in the code. Paths start at `release 1.1.6`, or at `the old water branch` where said.
- [SOURCE] I read the page. Only one page: [G].
- [SOURCE-S] with a link, but seen only as a search summary. I could not open the page.
- [CALC] our arithmetic or our test run (`s127/calc/ore.py`, `s127/calc/draw.py`).
- [ASSUMPTION], short (A): our choice, to tune.

## 1. Short version

1. The map gets rock patches of 11 km. The rock kind depends on relief (plain, hill, mountain) and on chance.
2. Each rock has a density of places per 100,000 km². Places are drawn at random with that density.
3. Rich and poor provinces of 150 km change the density. Coal lies only in coal fields, rock salt only in salt basins.
4. At Ore amount 1 a 2 km map is empty in 98 of 100 cases. A 16 km map has about 1 place. A 200 km map has about 170.
5. Ore amount goes from 0 to 1000 and also changes coal and salt springs. More only adds places. No place moves.
6. All positions belong to world coordinates. So a larger map keeps the old candidates.
7. **Only copper and tin rest on measured counts. Iron, coal and salt are mostly assumptions.** The user must be told.

## 2. Sources: what was reachable

| Page | Result on 2026-12-31 |
|---|---|
| mrdata.usgs.gov | Connection opens, then no answer (0 bytes, 100 s, four tries). No data set could be downloaded |
| pubs.usgs.gov, sciencebase.gov, pangaea.de, macrostrat.org, wikipedia.org, zenodo.org | Refused by the network settings. Not gone around |
| www.cambridge.org | Start page 403. Article [G] opened and was read |
| github, pypi | Reachable. Repository searches found no usable copy of the USGS deposit data |

**Licences.** We take single numbers (facts), not data. No data file goes into Terrane.

| Source | May Terrane use it? |
|---|---|
| US Geological Survey [L] | Yes. Work written or made by USGS is public domain in the US; USGS asks for credit. Parts by other owners are not covered. [SOURCE-S] |
| GLiM rock map [R1] | Single shares with a citation: yes. **The map file: licence not confirmed, do not ship it.** |
| British Columbia Survey [D2] | One count with a citation. Licence of the database not checked, do not ship it |
| The Diggings [D8] (third party copy of USGS records) | Used only to check. Do not copy the site |
| Journal article [G] | Single numbers with a citation. Do not copy text or pictures |

## 3. Rock kinds

### 3.1 Table

World shares: sediment 64% (one third carbonate), metamorphic 13, plutonic 7, volcanic 6, water and ice 10 [R1, SOURCE-S].
Without water and ice that is 71, 14, 8 and 7%.
The split of sediment into loose, layered and limestone, and all relief columns, are (A) (from `rarity.md`).

| Id | Rock Kind | Plains % | Hills % | Mountains % | Result on world land % [CALC] |
|---|---|---|---|---|---|
| 6 | Loose ground | 60 | 20 | 11 | 27 |
| 5 | Layered rock | 19 | 44 | 33 | 34 |
| 4 | Limestone | 12 | 7 | 12 | 10 |
| 3 | Volcanic rock | 1 | 6 | 13 | 7 |
| 2 | Old folded rock | 5 | 15 | 19 | 14 |
| 1 | Granite | 3 | 8 | 12 | 8 |

"World" = 25% plains, 40% hills, 35% mountains (A). Water = id 0.

### 3.2 Steps for the builder

All lengths in metres, all values f64. `wx, wy` = world position. `smooth` = smoothstep.

| Step | Formula | First values |
|---|---|---|
| a. Working cell | `g = 62.5 x 2^k`, the smallest with `longer side / g <= 256`. Cells start at world (0, 0), not at the map corner. Height = average of the block | 2 km: 62.5; 16 km: 125; 100 km: 500; 200 km: 1000; 500 km: 2000; 1000 km: 4000 |
| b. Relief | `R` = highest minus lowest cell within 3 km, at least 3 x 3 cells, land and lake bed only | 3 km (A) |
| c. Relief weights | `t1 = smooth(35, 70, R)`, `t2 = smooth(210, 420, R)`; plains = `1 - t1`, hills = `t1 (1 - t2)`, mountains = `t1 t2` | limits near 50 and 300 m (A) |
| d. Loose ground, g up to 500 m | Loose when more than half of the 7 x 7 cells around have slope below 2.5° **and** are less than 5 m above the water they drain to. Also loose when `R < 15 m` | rule of the trial, without its height rank (A) |
| d2. Loose ground, g above 500 m | Slope of a cell says nothing here. Loose when patch value (4 km patches) `<` loose share of the relief weights | 4 km (A) |
| e. Rock value u | Cellular patches of 11 km. Each patch has `own` and `pick`, both 0 to 1. Patches of 55 km have `parent`. `u = pick < 0.5 ? parent : own` | 11 km = mean map unit, about 120 km² [R1]; 55 km and 0.5 (A) |
| f. Rock kind | Mix the three columns with the weights of c. Leave out loose ground, scale to 1. Walk layered, limestone, volcanic, folded, granite; take the first where the sum is above u | |

- `u` is exactly even over all worlds. **Never rank it inside one map.** Ranking puts every rock on every map.
- [CODE] `crates/terrane-core/src/noise/cellular.rs:44-52, 136` gives the nearest patch and its id. Do not use `id_unit` directly: the same bits also place the patch point (`cellular.rs:7`). Use `to_unit(fmix(id ^ salt))`.
- For bent borders, shift `wx, wy` by a smooth noise of 2 km before e. Use the same shift everywhere (A).
- **Follow terrain** (0 to 1): `column = lerp(world column, relief column, f)`. First value **1**, not 0.6 (A): the table already holds the noise.
- **Patch size**: auto = 11 km for every map size. If it is changed, the parent stays 5 times as large.
- [CODE] Rock Kind is a map of ids: use `Upsample::Nearest` (`spec.rs:125-126`).
- Old rule removed: the trial gave every map granite on its highest 12% (`res/plan.md`, section 4).

## 4. Density table (copy into one Rust table)

Places per 100,000 km² of that rock at Ore amount 1. Empty = 0. Loose ground and water = 0.

| Channel | Granite | Folded | Volcanic | Limestone | Layered | `dmax` | Province |
|---|---|---|---|---|---|---|---|
| Copper, small | 320 | 320 | 800 | 100 | 20 | 2016 | P085 |
| Copper, large | 7.5 | | 7.5 | | | 18.9 | P085 |
| Tin, small | 23 | | | | | 73.6 | P120 |
| Tin, large | 5 | | | | | 16 | P120 |
| Iron, small | | 320 | | | 320 | 806.4 | P085 |
| Iron, large | | 5 | | | | 12.6 | P085 |
| Coal | | | | | 2000 in a coal field | 2000 | field |
| Salt spring | | | | | 100 in a salt basin | 100 | basin |

**Province factor F.** One value for each 150 km cellular patch (A) and each metal. Small and large of one metal share it.
Take `v` (0 to 1) of the patch and read `F[floor(5 v)]`. The mean is 1. `dmax` = highest density x F[4].

| Table | F0 | F1 | F2 | F3 | F4 | Basis |
|---|---|---|---|---|---|---|
| P085 | 0.23 | 0.45 | 0.70 | 1.11 | 2.52 | Fit to 4, 15 and 35 deposits at the 10, 50 and 90% points of USGS control areas [D1]; log spread 0.85 [CALC] |
| P120 | 0.10 | 0.26 | 0.49 | 0.94 | 3.20 | (A) Tin is more bound to few provinces |

**Coal field:** 40 km patch with value below 0.18. In it: 2000 x (0.25 plains, 1 hills, 1 mountains), mixed with the relief weights. All (A). Flat ground hides the layers.
**Salt basin:** 100 km patch with value below 0.35. All (A).

### 4.1 Where each number comes from

| Number | Basis | Trust |
|---|---|---|
| Large copper 7.5 | Porphyry copper: 2 to 128, median 15 per 100,000 km² of exposed right rock, 19 areas [D1, SOURCE-S]. Halved (A), because those areas were picked where deposits are known | Good |
| Small copper | Gives 222 per 100,000 km² of all land in mountains [CALC]. British Columbia has 4,057 places with copper as main metal on 944,735 km² = 429 [D2, SOURCE-S]. That is 1.9 times our mean, so inside our two richest province classes. The split over rocks is (A) | Fair |
| Copper in limestone | The Great Orme mine lies in dolomite of a limestone headland [G, SOURCE]. The number 100 is (A) | Weak |
| Tin, sum 28 | 2,936 records in the world [D8, SOURCE-S] / 10.6 million km² of granite [CALC, land 133 million km² (A)] = 28. Second check: over 120 tin places in the USA [D9, SOURCE-S] give 16. Both are lower limits: records are not complete, and not all tin is in granite | Fair |
| Tin, large 5 | 547 known granite tin deposits / granite of the world [D5, SOURCE-S] | Fair |
| Iron, small 320 | **Not measured.** USGS records: 28,604 iron and 52,118 copper [D8, SOURCE-S], so iron = 0.55 of copper. But records miss poor ore that a village can use: the Weald in England alone has 448 old smelting sites [W, SOURCE-S]. We take iron about equal to copper (A) | Weak |
| Iron, large 5 | (A) | Weak |
| Coal | Coal-bearing rock lies under 13% of US land, at any depth [D6, SOURCE-S]. Our fields cover 18% of layered rock = 6% of land with coal near the surface (A). One outcrop group per 50 km² there (A) | Weak |
| Salt spring | Salt and gypsum rocks lie under 35 to 40% of the 48 US states [E, SOURCE-S]. From this the 35%. One spring per 1,000 km² (A). No count was found | Weak |

**About area.** A USGS formula says log10(N) = -1.0252 + 0.42788 log10(area) for porphyry copper (text of the summary was damaged) [D1b, SOURCE-S].
It gives 13 for 100,000 km². But it holds for areas picked because they have deposits.
We place over all land, so our number grows evenly with area (A). Reconsider this when [D1b] can be read.

### 4.2 Not drawn at random

| Resource | Rule |
|---|---|
| Salt lake | Each lake with water type 4 is one salt place. [CODE] `the old water branch/crates/packs/terrane-pack-water/src/bodies.rs:85`. No second salt rule for lakes |
| Sea salt | Ground value: dry, flat coast. Not a place |
| Bog iron | Ground value from Peat: wet, flat, cool. Not a place |
| Clay, Stone, Peat | Ground values. Ore amount does not change them |

### 4.3 Sizes

| Class | `scale` | Metal in the ground | Meaning |
|---|---|---|---|
| Small | 0.3 | Copper: middle value 30 t, `30 x exp(1.4 z)`, cut at 3 and 1,000 t (A). Tin: a tenth of copper (A). Iron: 100 times copper (A) | A village can work it |
| Large | 1.0 | No limit in the years of the simulation (A) | Feeds a region |

`z` = standard normal value of the candidate, limited to -2.5 to 2.5. Use one more hash value and a fixed table of 16 steps, so no new math function is needed.
Check: the Great Orme mine gave 232 to 830 t of copper in about 800 years, about 1 to 4 t in each good year. One large mining region (Mitterberg, Austria) gave up to 20,000 t [G, SOURCE].
So Great Orme is in the top 10% of our small places, and Mitterberg is a large one.
Tonnes are for the Settlements node only. Coal and salt springs do not run out in the simulated years (A).

## 5. The draw

```
CELL = 16 000 m                      fixed, never from the map size
for each cell (cx, cy) that touches the map, for each channel:
    lam = dmax x 256 / 100 000       expected candidates in the cell at Ore amount 1
    a = 0 ; n = 0
    loop:
        a = a - ln64(1 - U(4n)) / lam
        stop if a > Ore amount
        x = (cx + U(4n+1)) x CELL ;  y = (cy + U(4n+2)) x CELL
        q = U(4n+3)
        d = density at (x, y) x F or field value x Area
        if (x, y) in the map and q x dmax < d:  place (x, y), appear value a
        n = n + 1
U(r) = hash_unit(seed, salt of the channel, cx, cy, r)
```

- `seed` = node seed combined with the world seed, as other nodes do. Salts: `0x4F520001` to `0x4F520008`, in the order of the table in section 4.
- [CODE] `hash_unit`: `crates/terrane-core/src/ops/hash.rs:118`. `ln64`: `ops/fmath.rs:54`. The contract asks for both (`docs/node-contract.md`, section 7, rule 2).
- The density at a point: relief from the working grid (bilinear), rock patches, province and fields **directly from `wx, wy`**. Never from pixels.
- Points are made for the whole world in every request, never for one tile. [CODE] `docs/node-contract.md:229-232`; the trial node does it so.
- **Limit:** at most 50,000 places. First calculate `E1` = expected places at Ore amount 1 (sum over the working grid). Use `min(Ore amount, 50 000 / E1)`. This stops large maps before the work gets heavy. The real count then differs by about 1%.
- **Not allowed:** minimum distance, "best spot wins", empty map edge, any count that depends on the map. Each breaks the points below.

**What stays the same**

| Change | Effect |
|---|---|
| More Ore amount | Only adds places. Tested with 1, 3, 10, 100 [CALC] |
| Preview or build | Candidates are equal. A place at a rock or relief border can appear or go away when the input height differs. It never moves. Inputs of preview and build are only nearly equal (see `s127/code.md`, short answer 2) |
| Larger map | Candidates, rock patches, provinces and fields are equal in the old part. [CODE] A new size keeps the lower left corner (`terrane-panel-inspector/src/doc_props.rs:26-34`). Tested: 50 km inside 100 km gave the same places [CALC]. **Condition:** the ground in the old part must be the same. Two things can still change a few places: the working cell doubles (step a), and relief near the old edge now sees new land |
| Moved world origin | Another part of the same endless geology |

**Test values** [CALC, the Python copy gives the first vector of `hash.rs:170-177`]: seed 7, salt `0x4F520001`, cell (0, 0), `dmax` 2016, every candidate kept. First three:
`a, x, y` = 0.418718, 10613.200, 9655.015; 1.162423, 13761.008, 9383.987; 1.330323, 13167.545, 13997.792.

## 6. What this gives

All land, world mix of relief. "E" = expected number. "none" = chance of no place.
E is exact from the tables. "none" comes from 20,000 (2 km) to 150 (1000 km) random worlds [CALC].
The relief patches there were 30 km (A), and loose ground was spread evenly. So "none" is a little too low on small maps.

**Ore amount 1**

| Map | Copper | Tin | Iron | Coal | Salt spring | All |
|---|---|---|---|---|---|---|
| 2 km | 0.006; none 99.4% | 0.0001; 100% | 0.006; 99.4% | 0.004; 99.6% | 0.0005; 100% | **0.017; 98.4%** |
| 16 km | 0.37; 75% | 0.006; 99.4% | 0.39; 72% | 0.28; 88% | 0.03; 97% | **1.1; 46%** |
| 100 km | 15; 0.5% | 0.23; 83% | 15; 0.3% | 11; 15% | 1.2; 50% | **42; 0%** |
| 200 km | 58; 0% | 0.9; 50% | 61; 0% | 44; 0.1% | 4.7; 11% | **169; 0%** |
| 500 km | 365; 0% | 5.7; 1.5% | 384; 0% | 273; 0% | 30; 0% | **1,058; 0%** |
| 1000 km | 1,461; 0% | 23; 0% | 1,537; 0% | 1,092; 0% | 119; 0% | **4,231; 0%** |

**Ore amount 10**

| Map | Copper | Tin | Iron | Coal | Salt spring | All |
|---|---|---|---|---|---|---|
| 2 km | 0.06; 95% | 0.001; 99.9% | 0.06; 94% | 0.04; 97% | 0.005; 99.5% | **0.17; 86%** |
| 16 km | 3.7; 26% | 0.06; 96% | 3.9; 20% | 2.8; 78% | 0.3; 82% | **11; 3%** |
| 100 km | 146; 0% | 2.3; 36% | 154; 0% | 109; 11% | 12; 25% | **423; 0%** |
| 200 km | 584; 0% | 9; 3.5% | 615; 0% | 437; 0.1% | 47; 3% | **1,690; 0%** |
| 500 km | 3,650; 0% | 57; 0% | 3,840; 0% | 2,730; 0% | 297; 0% | **10,600; 0%** |
| 1000 km | 14,600; 0% | 228; 0% | 15,400; 0% | 10,900; 0% | 1,190; 0% | **42,300; 0%** |

**Ore amount 100**

| Map | Copper | Tin | Iron | Coal | Salt spring | All |
|---|---|---|---|---|---|---|
| 2 km | 0.6; 72% | 0.009; 99% | 0.6; 66% | 0.4; 92% | 0.05; 96% | **1.7; 40%** |
| 16 km | 37; 2% | 0.6; 82% | 39; 3% | 28; 75% | 3; 65% | **108; 0%** |
| 100 km | 1,460; 0% | 23; 3% | 1,540; 0% | 1,090; 11% | 119; 20% | **4,230; 0%** |
| 200 km | 5,840; 0% | 91; 0% | 6,150; 0% | 4,370; 0.1% | 475; 2.4% | **16,900; 0%** |
| 500 km | 36,500 | 570 | 38,400 | 27,300 | 2,970 | **106,000: limit, 50,000 shown** |
| 1000 km | 146,000 | 2,280 | 154,000 | 109,000 | 11,900 | **423,000: limit, 50,000 shown** |

- Large places only, Ore amount 1: 2.2 per 100,000 km². So 0.006 at 16 km, 0.9 at 200 km, 22 at 1000 km.
- Per 100,000 km² by relief (copper / tin / iron / coal / salt): plains 50 / 0.8 / 77 / 17 / 7; hills 138 / 2.2 / 190 / 158 / 15; mountains 224 / 3.4 / 167 / 119 / 12.
- Luck matters. At 200 km, 8 of 10 worlds expect between 114 and 232 places.
- Tin is really rare. A 200 km map has none in half of the worlds. This makes tin trade over long ways necessary, as in the Bronze Age.
- Where no coal field exists, more Ore amount does not help. At 16 km, 75% of maps never get coal. This is correct geology.

## 7. Ore amount

| Question | Answer |
|---|---|
| Range | 0 to 1000, first value 1, slider in logarithmic steps (0 at the left end). Guide marks: 1 = real, 10 = rich, 100 = game |
| Why 1000? | At 2 km, 100 gives only 1.7 places. 1000 gives about 17 |
| Does it change coal and salt springs? | **Recommended: yes.** One control is simple, and all five are drawn in the same way. The help must say it, because coal and salt are not ore |
| What does it not change? | Salt lakes, sea salt, bog iron, clay, stone, peat, rock kinds, size of a place |
| Does it change the sizes? | No. It means more places, not richer ones |
| No tin where there is no granite? | Correct. Use Seed, or accept it. Area only limits; it never makes ore in wrong rock |

Help: "1 is real. Higher gives more places with copper, tin, iron, coal and salt."

## 8. What must be told to the user

These are **proposals**. The exact words need the owner's yes. One notice, the first line that fits.

| Case | Notice |
|---|---|
| No land | "No land, so no ore." |
| Ore amount is 0 | "Ore amount is 0. The map has no ore." |
| Nothing found, X known | "No ore on this map. This is normal for a small map. Raise Ore amount to 12." |
| Some missing, X known | "No tin or salt here. Raise Ore amount to 40." |
| More than two missing | "Some ores are missing here. Raise Ore amount to 40." |
| Right rock missing, or X above 1000 | "This map has no rock for tin. Try another Seed." |
| Limit reached | "Too many places. Ore amount 12 is used." |

- X = lowest appear value of the missing resource (of the first missing one that can appear), rounded up to 2 digits. The draw gives it: go on with the loop up to 1000 for the missing channels only.
- **Always in the help and on the guide page:** "Rock and ore are invented from the shape of your land. They are not a map of real ore. Copper and tin follow real counts. Iron, coal and salt are estimates."
- The old notice "Ore places are chosen to fit the land. They are not real geology." must go. It described the fixed number.
- Credits: name the US Geological Survey, GLiM and the British Columbia Geological Survey in the node docs.

## 9. Five checks

| No. | Check | Passes when |
|---|---|---|
| 1 | **Count and chance.** 4,000 seeds, 16 x 16 km, only volcanic rock, F = 1, small copper | Mean 2.048 within 0.07. Variance within 8% of the mean. Empty maps 12.9% within 1.6 points. Python run: 2.056, 2.06, 12.6% [CALC] |
| 2 | **More only adds, larger keeps.** Ore amount 1, 3, 10, 100; and flat synthetic rock on 50 km inside 100 km | Each set holds the one before. The 50 km set equals the part of the 100 km set |
| 3 | **Preview = build.** Same height, requests of 512, 1024 and 4096 pixels, one tile and nine tiles, 1 and 4 threads | Equal place lists, bit for bit. With a real graph before it: at least 98% equal, and no place moved |
| 4 | **Right rock.** 500 seeds for a plain, a hill and a mountain world | Tin only in granite, coal only in layered rock, nothing in water or loose ground except salt lakes. Bedrock shares within 3 points of the table |
| 5 | **Edges and words.** All sea, flat, 200 m, 1000 km at Ore amount 1000, not square, negative origin | No error, at most 51,000 places, one notice. When Ore amount is set to X, the missing resource appears |

## 10. Changes against `rarity.md`

| Before | Now | Why |
|---|---|---|
| 64 x 64 cells of the world | Fixed cells of 16 km | Old cells moved every place when the map size changed |
| Height rank in the map mixed into u | Only relief, in metres | A rank changes everything when the map grows |
| No groups of ore | Provinces, coal fields, salt basins | Real ore stands in groups; the spread is measured for copper |
| Small tin 40 (assumed) | 23, sum 28 | Now from record counts |
| Coal 180 everywhere in layered rock | 2000 in coal fields, mean about 320 | Coal is local |
| Salt spring 50 | 100 in basins, mean 35 | Same reason |
| Weakest numbers marked in text | "Trust" column | A builder must see them |

## 11. Risks

- Iron, coal and salt have no measured density. They are 65% of all places at Ore amount 1. Keep all numbers in one table, so that they can change with one edit and one `impl_version`.
- Most sources are search summaries. Open [D1], [D1b], [D2], [R1] before the release. This needs `pubs.usgs.gov`, `cmscontent.nrs.gov.bc.ca` and `doi.pangaea.de` in the network settings.
- Patch borders of provinces are sharp. On maps above 300 km a very rich province can have a straight edge. The 2 km shift hides it only a little.
- If `mrdata.usgs.gov` answers one day, count the records by rock kind there. That gives measured numbers for iron, tin and copper together.

## Sources

- [G] READ. "Boom and bust in Bronze Age Britain: major copper production from the Great Orme mine and European trade", Antiquity, 2019. https://www.cambridge.org/core/product/356E30145B1F6597D8AAA0DDBE69BD51/core-reader
- [L] USGS, copyright and credits. https://www.usgs.gov/information-policies-and-instructions/crediting-usgs and https://www.usgs.gov/faqs/are-usgs-reports-copyrighted
- [R1] Hartmann and Moosdorf 2012, GLiM. https://doi.pangaea.de/10.1594/PANGAEA.788537
- [D1] Singer and others 2005, porphyry copper density. https://pubs.usgs.gov/publication/70197200
- [D1b] Singer and others, USGS Professional Paper 1640-A. https://pubs.usgs.gov/pp/p1640a/ (the formula came from a summary that did not name its page clearly)
- [D2] British Columbia Geological Survey, IC 2015-05. https://cmscontent.nrs.gov.bc.ca/geoscience/PublicationCatalogue/InformationCircular/BCGS_IC2015-05.pdf
- [D5] Granite tin deposits, count from `rarity.md`. https://figshare.com/articles/Tectonic-diffusion_estimates_of_global_mineral_resources_extending_the_method_granitic_tin_deposits/3453548/1
- [D6] Averitt, coal resources, USGS Professional Paper 820. https://www.arlis.org/docs/vol1/Susitna/7/APA725.pdf
- [D8] The Diggings, counts of USGS records. https://thediggings.com/commodities and https://thediggings.com/commodities/tin
- [D9] USGS, Tin deposits in the United States. https://www.usgs.gov/data/tin-deposits-united-states
- [E] USGS, Karst in evaporite rocks of the United States. https://pubs.usgs.gov/publication/70023814
- [W] Weald iron sites, count of 448 smelting sites. https://ore.exeter.ac.uk/repository/handle/10871/125611 (the summary did not say clearly which of its Weald pages holds the count)
