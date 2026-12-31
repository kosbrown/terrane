# Words of 1.2.7: page for the owner

State: 31 December 2026. All words here are **PROPOSED**: not approved. The build uses them. No release has them before the owner says yes.
How to answer: "all yes", or the number and your word. Start with part 1; it is the most important.
Stored ids and class numbers are in PLAN.md, section 4. Before the release an id can still change. After it, only the shown text can change.

Already approved, not asked again: Resource Map, Mineral Deposits, Settlements, Resources (heading), Height, Masks, Soil, Rainfall, Temperature, Area, Exposure, Mineral Places, Map, Water, Food, Firewood and Coal, Building Material, Land, Metals and Salt, Total, People, Resource Places, Rock Kind, Clay, Stone, Peat, Coal, Copper, Tin, Iron, Salt, Harbours, Passes, Boat Rivers, Boat river, the ten settings of Resource Map, Ore amount, Follow terrain, Patch size, Years, Seed, Salt Water, Fresh Water, 1.2.7 "First Settlers", and the notices N1 to N4.

## 1. Names: yes or change

| No. | Where | Name | What it is |
|---|---|---|---|
| 1 | New node | **Natural Ways** | Easy ground, passes, harbours and boat rivers. Was "Trade Ways". Also an output and an input of Resource Map |
| 2 | Natural Ways | **Easy Walking** | Output: ground where many easy ways pass |
| 3 | Natural Ways | **Temperature** | Input: needed for the river flow |
| 4 | Resource Map, Mineral Deposits, Natural Ways | **Snowfall** | Input: snow in a year, as mm of water |
| 5 | Resource Map | **Harbours and Passes** | Input: harbours, landings and passes as points. Was "Trade Places" |
| 6 | Mineral Deposits | **Volcanic Rock** | Input: here the rock is volcanic, for example from Volcano |
| 7 | Settlements | **Places** | Output: villages, towns and ruins as points |
| 8 | Settlements | **Buildings** | Output: ground with houses |
| 9 | Settlements | **Fields** | Output: ground with fields |
| 10 | Settlements | **Forest Left** | Output: forest that is still there |
| 11 | Settlements, Road Network | **Trade Links** | Who trades with whom. These are not roads |
| 12 | Settlements | **People per km2** | Output: people on each square kilometer |
| 13 | Settlements | **First places** | Setting: number of places in year 0 |
| 14 | Settlements | **Growth** | Setting: how fast people increase |
| 15 | Settlements | **Smallest distance** | Setting: no new place is nearer than this |
| 16 | Settlements | **Start level** | Setting: what people know in year 0 |
| 17 | Settlements | **First farmers, Bronze, Iron** | The levels |
| 18 | Settlements | **Trade** | Setting: on or off |
| 19 | Settlements | **Outside trade** | Setting: metals and salt from beyond the map |
| 20 | Settlements | **Drawn places** | Setting: places that you draw |
| 21 | Settlements | **Keep places** | Button: this map stays, also when the ground changes |
| 22 | Settlements | **Show: Settlements, Scarcest need** | What the Map output shows |
| 23 | Settlements | **Hamlet, Village, Town, City, Ruin** | Sizes: under 150, 150, 1,000, 5,000 people; Ruin = nobody lives here now |
| 24 | Road Network | **Lakes and Rivers** | Input: roads go around lakes |
| 25 | Setting groups | **Rules, Climate, Simulation; Rock, Ground; Growth, Level, Trade, Places, Map** | Titles of folded groups |
| 26 | Inspector | **Colors** | Heading of the list that names the colors of a picture |
| 172 | Inspector, Colors of Settlements | **Place** | The color of hamlets, villages, towns and cities where the pixels are too large for houses |
| 27 | Tour | **Resources and settlements** | New chapter |
| 28 | Theme | **Resources** | Name of the category color, a berry pink |
| 29 | Templates | **First Village** | New template |
| 30 | Lessons | **Find a good place for a village** | New lesson |
| 31 | Quick add | **Resource Map: Firewood and Coal** | Form of a search result: node, then output |
| 32 | Units | **people per km2, m3 per second, years** | Units behind numbers |

## 2. Help texts, node by node

### Resource Map

| No. | For | Text |
|---|---|---|
| 33 | Node | Shows how well people can live at each place. It counts water, food, firewood, building material and land. The weakest of these five sets the total. Metals, salt and easy ways only add to it. |
| 34 | Input Height | The ground. |
| 35 | Input Masks | Water, trees and rock from the nodes before. |
| 36 | Input Soil | How deep the soil is, from Soil Cover. |
| 37 | Input Rainfall | Rain in a year, in mm. Without a wire the setting Rainfall is used. |
| 38 | Input Snowfall | Snow in a year, as mm of water. |
| 39 | Input Temperature | Mean temperature of the year. |
| 40 | Input Mineral Places | Ore places for mines, from Mineral Deposits. |
| 41 | Input Harbours and Passes | Harbours, landings and passes, from Natural Ways. |
| 42 | Input Natural Ways | How easily people can pass, from Natural Ways. |
| 43 | Output Map | Picture of the value that Show names. Light is little, dark is much. |
| 44 | Output Water | How easy it is to get fresh water. |
| 45 | Output Food | How many people fields, animals and fish can feed. |
| 46 | Output Firewood and Coal | How many people the wood, peat and coal can keep warm. |
| 47 | Output Building Material | Wood, stone and clay for houses. |
| 48 | Output Land | Flat, dry and safe ground for houses. |
| 49 | Output Metals and Salt | How near metals and salt are. |
| 50 | Output Total | The weakest of the five needs sets it. Metals and easy ways add up to 40 percent. |
| 51 | Output People | How many people the ground around a place can feed, at the level Iron. |
| 52 | Output Resource Places | Springs, ore, harbours and passes as points. |
| 53 | Setting Show | What the Map output shows. |
| 54 | Setting Values | Within reach counts the ground around each place. At the place shows only the ground itself. |
| 55 | Setting Reach | How far people walk for food and wood. 0 sets it from the size of the world. |
| 56 | Setting Farm slope | Steeper ground has no fields. |
| 57 | Setting Building slope | Steeper ground has no houses. |
| 58 | Setting Height above water | Ground lower than this above the nearest water can flood. |
| 59 | Setting People on best fields | People that one square kilometer of the best fields can feed. Settlements has its own values. |
| 60 | Setting Temperature | Used everywhere when Temperature has no wire. |
| 61 | Setting Rainfall | Used everywhere when Rainfall has no wire. |
| 62 | Setting Simulation resolution | Pixels across the world for the calculation. 0 is best. Other values can move the places. |

### Mineral Deposits

| No. | For | Text |
|---|---|---|
| 63 | Node | Makes rock kinds and ore places. Rock and ore are invented from the shape of your land. They are not a map of real ore. The Deposit output of erosion nodes is something else: loose sand and soil. |
| 64 | Input Height | The ground. |
| 65 | Input Masks | Water from the nodes before. |
| 66 | Input Rainfall | Rain in a year, in mm. Without a wire: 800 mm. |
| 67 | Input Snowfall | Snow in a year, as mm of water. |
| 68 | Input Temperature | Mean temperature of the year. Without a wire: 12 degrees. |
| 69 | Input Area | Where ore may be. White: yes. Black: no. |
| 70 | Input Volcanic Rock | White: the rock is volcanic here. Connect Volcano of the node Volcano, or Lava of Lava Flow. |
| 71 | Output Map | Picture of the rocks and ore places. |
| 72 | Output Rock Kind | Number of the rock: 1 granite, 2 old folded, 3 volcanic, 4 limestone, 5 layered, 6 loose. |
| 73 | Output Clay | Clay for bricks and pots. |
| 74 | Output Stone | Stone for walls. |
| 75 | Output Peat | Wet ground with peat. People can burn it. |
| 76 | Output Coal | Coal near the surface. |
| 77 | Output Copper | Copper ore. |
| 78 | Output Tin | Tin ore. It is very rare. |
| 79 | Output Iron | Iron ore. |
| 80 | Output Salt | Salt springs, salt lakes and salt from the sea. |
| 81 | Output Resource Places | Ore, coal and salt as points. The column tonnes tells how much is there. |
| 82 | Setting Seed | Another seed gives other rocks and other places. |
| 83 | Setting Ore amount | 1 is meant to be as rare as in nature. Copper and tin are based on real counts. Iron, coal and salt are estimates. |
| 84 | Setting Follow terrain | 1 puts more granite, volcanic rock and old folded rock in mountains. 0 mixes the rocks everywhere. |
| 85 | Setting Patch size | Size of one rock area. 0 uses 11 km, the mean size on real maps. |
| 86 | Setting Clay | More or less clay. |
| 87 | Setting Stone | More or less stone. |
| 88 | Setting Peat | More or less peat. |

### Natural Ways

| No. | For | Text |
|---|---|---|
| 89 | Node | Finds where the land lets people and boats pass easily: easy ground, passes, calm harbours and rivers for boats. It makes no roads. Road Network makes roads after the settlements. |
| 90 | Input Height | The ground. |
| 91 | Input Masks | Water from the nodes before. |
| 92 | Input Rainfall | Rain in a year, in mm. Without a wire: 800 mm. |
| 93 | Input Snowfall | Snow in a year, as mm of water. |
| 94 | Input Temperature | Mean temperature of the year. Without a wire: 12 degrees. |
| 95 | Input Exposure | How strong the waves are, from Coastal Fetch. |
| 96 | Output Natural Ways | The best of the next four outputs. |
| 97 | Output Easy Walking | Ground where many easy ways pass. |
| 98 | Output Harbours | Calm shore with flat land. |
| 99 | Output Passes | The easiest places to cross a mountain range. |
| 100 | Output Boat Rivers | Rivers that are large enough for boats. |
| 101 | Output Resource Places | Harbours, landings and passes as points. |
| 102 | Setting Harbours | More or fewer natural harbours. 0 gives none. |
| 103 | Setting Passes | More or fewer passes. 0 gives none. |
| 104 | Setting Boat river | Smaller rivers carry no boats. |

### Settlements

| No. | For | Text |
|---|---|---|
| 105 | Node | Lets villages and towns begin, grow and trade over the years. Water, food, firewood, building material and land set the limit. Metals, salt and trade help them grow. History here is much faster than real history. |
| 106 | Input Height | The ground. |
| 107 | Input Masks | Connect Masks of Resource Map. |
| 108 | Input Mineral Places | Ore places for mines. Connect Resource Places of Resource Map. |
| 109 | Input Area | Where people may live. White: yes. Black: no. |
| 110 | Output Map | Picture of villages, fields and forest. |
| 111 | Output Places | Villages, towns and ruins as points, with the number of people. |
| 112 | Output Buildings | Ground with houses. |
| 113 | Output Fields | Ground with fields. |
| 114 | Output Forest Left | Share of the forest that is still there. |
| 115 | Output Trade Links | Lines between places that trade. These are not roads. |
| 116 | Output People per km2 | People on each square kilometer. |
| 117 | Setting Years | The year of the map. Year 0 shows the first settlers. |
| 118 | Setting First places | Number of places in year 0, drawn places too. 0 sets it from the size of the land. |
| 119 | Setting Seed | Another seed makes other choices between places that are nearly equal. |
| 120 | Setting Growth | How fast people increase. 1 is at most 1.5 percent in a year. |
| 121 | Setting Smallest distance | No new place is nearer than this. 0 sets it from the size of the world. |
| 122 | Setting Start level | What people know in year 0. |
| 123 | Setting Trade | Places send food, wood, metals and salt to each other. |
| 124 | Setting Outside trade | Metals and salt that come from beyond the map. 0 brings nothing. |
| 125 | Setting Drawn places | Draw places on the map. People settle there first. Other places come by themselves. |
| 126 | Setting Show | What the Map output shows. |
| 127 | Button Keep places | Writes all places of this year to Drawn places, also ruins. After this, a change of the ground moves none of them. |

### Road Network and Library

| No. | For | Text |
|---|---|---|
| 128 | Road Network, node, new sentence | With Settlements it makes trade routes. |
| 129 | Road Network, input Trade Links | The links between places from Settlements. Then roads follow these links. |
| 130 | Road Network, input Lakes and Rivers | Lakes and rivers. Roads go around lakes and cross rivers seldom. |
| 131 | Road Network, setting Neighbours, new sentence | It has no effect when Trade Links has a wire. |
| 132 | Library, heading Resources | Nodes that show what people need, and where they live. |

## 3. Notices

| No. | Node | Text | When |
|---|---|---|---|
| 133 | Mineral Deposits | No land, so no ore. (N5) | no land |
| 134 | Mineral Deposits | Ore amount is 0. The map has no ore. (N6) | Ore amount = 0 |
| 135 | Mineral Deposits | No ore on this map. This is normal for a small map. Raise Ore amount to {x}. (N7) | no place at all, x known |
| 136 | Mineral Deposits | This map has no rock for ore. Try another Seed. (N8) | no place at all, and also none at Ore amount 1000 |
| 137 | Mineral Deposits | Too many places. Ore amount {x} is used. (N9) | limit 50,000 |
| 138 | Settlements | No land, so nobody can live here. (N10) | all water |
| 139 | Settlements | No place is good enough. {Water} is missing. (N11) | the need that is smallest on most of the land |
| 140 | Settlements | Resources: estimated from the height. Connect Resource Map for a better result. (N12) | no wire from Resource Map |
| 141 | Settlements | Each place stands for about {n} villages, because the world is large. (N13) | one place stands for more than 1.5 villages |
| 142 | Settlements | The limit of {2000} places is reached. (N14) | 2,000 places |
| 143 | Settlements | No metal here, so people stay at First farmers. Raise Outside trade, or raise Ore amount in Mineral Deposits. (N15) | Years is 300 or more, no place is above First farmers, and no copper, tin or iron is on the map |
| 144 | Settlements | {n} drawn places are in water or outside the world. They are not used. (N16) | steep or poor ground is allowed and gives no notice |
| 144a | Road Network | **Small tracks** | Setting, off at first: "Also shows the roads to all villages. Off: only the main routes between important places. It works when Trade Links has a wire." |
| 145 | Road Network | {n} points are not towns, so they get no road. (N18) | mines, springs, harbours and so on are connected to Towns. Ruins give no notice |
| 146 | Resource Map | Rock and ore do not fit together. Connect Masks of Mineral Deposits too. (N19) | Mineral Places has a wire, but not Masks of Mineral Deposits |
| 147 | Settlements | No ore places. Connect Resource Places of Resource Map to Mineral Places. (N20) | Masks comes from Resource Map, but Mineral Places has no wire |

Words for {Water} in N11: Water, Food, Firewood, Building material, Good land.
The approved notice N1 "Rain: one value everywhere. ..." now comes only on maps of 200 km or more. On small maps one value is right.

## 4. Reasons beside suggested wires

| No. | Wire | Text |
|---|---|---|
| 148 | Water Bodies or Plant Cover to a new node | Water and trees decide where people can live. |
| 149 | Mineral Deposits to Natural Ways | The next node gets all masks. |
| 150 | Natural Ways to Resource Map | Easy ways make a place better. |
| 151 | Resource Map to Settlements | People settle where the map is good. |
| 152 | Resource Places to Mineral Places | People can use the ore near them. |
| 153 | Natural Ways places to Resource Map | Harbours and passes help trade. |
| 154 | Volcano to Mineral Deposits | A volcano has volcanic rock. |
| 155 | Soil Cover to Resource Map | Deep soil gives good fields. |
| 156 | Coastal Fetch to Natural Ways | Calm shore makes a good harbour. |
| 157 | Settlements to Road Network | Roads connect the places. |
| 158 | Water Bodies to Road Network | Roads go around lakes. |

## 5. Template and lesson

| No. | Where | Title | Text |
|---|---|---|---|
| 159 | First Village | Note | A coast with a plain and mountains. Move Years to see people settle. This seed has ore. About half of such maps have none. |
| 160 | First Village | Note on Resource Map | On a map of 200 km or more, connect Climate here. |
| 161 | Lesson, step 1 | Open the map | Click Templates in the sidebar. Double-click First Village. You see mountains, a plain and the sea. |
| 162 | Lesson, step 2 | What do people need? | They need water, food, firewood, building material and good land. If one is missing, the others do not help. |
| 163 | Lesson, step 3 | Look at the water | Click Resource Map. Set Show to Water. Dark places have fresh water near. People cannot drink the salt water of the sea. |
| 164 | Lesson, step 4 | Look at the food | Set Show to Food. Fields need flat ground, soil, rain and warmth. |
| 165 | Lesson, step 5 | Find the weakest need | Set Show to Total. The smallest of the five needs sets it. Metals and easy ways add to it. Find a dark place near a river. |
| 166 | Lesson, step 6 | See the first settlers | Double-click Settlements. Set Years to 0. Did they choose a place near yours? |
| 167 | Lesson, step 7 | Let time pass | Set Years to 200, then to 400. Villages grow. Full villages send people to new places. |
| 168 | Lesson, step 8 | See a town | Set Years to 800. One village can become a town, because others trade with it. Look at the roads. |
| 169 | Lesson, step 9 | Put your village on the map | Set Years to 0. Open the group Places. Click Drawn places. Click your place on the map. |
| 170 | Lesson, step 10 | Make it difficult | Set Show to Scarcest need. Look at the high mountains. The color says what is missing there. |
| 171 | Lesson, step 11 | What you learned | Look for the weakest need, not for the best one. Trade can bring food and wood. It cannot bring water. |

## 6. Colors

The colors of places and ore are in the table "Colors" of PLAN.md. You see them in pictures; you do not need to read numbers. Resource Map uses the eight colors that you saw in the trial pictures.

## 7. Water words

"No" and "Show to the owner" = PROPOSED.

| Word | Where | Approved? |
|---|---|---|
| Salt Water | Output of Water Bodies | Yes (line 151). The code writes "Salt water", as all ports of this node |
| Fresh Water | Output of Water Bodies (exists) | Yes (line 151) |
| Different colors for salt and fresh water | Water Bodies, Water Tint, palette nodes | Yes, as a wish (line 151) |
| Salt water, Fresh water | Inputs and color settings of Palette Map and Photo Gradient; output of Mask Split | Same words, new places. Show to the owner |
| Water depth | Input of Palette Map and Photo Gradient (word exists in Water Bodies) | No |
| Water | Group of these settings | No |
| Full depth; Full Depth | Palette Map, Photo Gradient; Water Tint | No. The depth colors are approved only as an idea (no approved text found) |
| Depth Shading | Setting of Water Tint | No |
| Salt lakes; Salt lake | Setting of Water Tint; choice of Water Type | No |
| Rainfall, Snowfall, Temperature | New inputs of Water Bodies (words exist in Climate) | No |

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
