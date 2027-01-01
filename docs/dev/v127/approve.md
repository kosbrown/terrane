# Words of 1.2.7

This page has all new words and texts of 1.2.7, First Settlers, in the form that the app shows. Each row
is here one time. The page replaces the older list in `words.md`.

**State:** the owner approved all rows on 2026-12-31: first a list of 299 rows and the texts of the map tool
Places (`words.md`, W1 to W14), then the new texts of the lesson Find a place for a village (steps 9 to 12)
and the five notes in the tour.

A name in **bold** is a new word, or a known word in a new place. A name that is not bold is approved or
exists already; then only the text is new. Part 1 is the most important part, because new names stay in
the projects of the users.

## 1. New names in short

The rows of the parts below explain each name. This part has no numbers of its own.

- **Node:** Natural Ways.
- **Inputs and outputs:** Snowfall, Temperature, Volcanic Rock, Harbours and Passes, Easy Walking, Places,
  Buildings, Fields, Forest Left, Trade Links, People per km2, Lakes and Rivers, Water depth.
- **Settings:** First places, Growth, Smallest distance, Start level, Trade, Outside trade, Places come
  from, My places, Show, Draw as, Small tracks, Salt lakes, Depth Shading, Full depth.
- **Template and lessons:** First Village, Volcano Island, and four new lessons.

## 2. The four nodes of people and resources

### Texts that more than one of these nodes uses

| No. | Name | Nodes | Text |
|---|---|---|---|
| 1 | Input Height | Mineral Deposits, Natural Ways | The ground. Use the same ground as for the other resource nodes. |
| 2 | Input Rainfall | Mineral Deposits, Natural Ways | Rain in a year, in mm. Without a wire it is 800 mm. |
| 3 | Input **Snowfall** | Mineral Deposits, Natural Ways, Resource Map | Snow in a year, as mm of water. Connect it together with Rainfall. |
| 4 | Output Masks | Mineral Deposits, Natural Ways | All masks from before, and the new ones. Connect it to the next node. |

### Mineral Deposits

| No. | Part of the node page | Text |
|---|---|---|
| 5 | Under the name of the node | Makes rock kinds and ore places. Rock and ore are invented from the shape of your land. They are not a map of real ore. The Deposit output of erosion nodes is something else: loose sand and soil. |
| 6 | How it works | The node divides the land into areas of rock. The shape of the ground decides which rock is likely there. Each kind of ore needs its own rock, so the ore places follow the rock. |
| 7 | When to use it | Use it to give your map rock and ore. Put it after the water and the plants, and before Resource Map. |
| 8 | When not to use it | Do not use it to find loose sand and soil. Soil Cover and the erosion nodes show that. |
| 9 | Look for | The rocks make large areas with clear borders, and the ore places are rare points. |
| 10 | Similar node: Resource Map | Shows what people can use, not only rock and ore. |
| 11 | Similar node: Mineral Staining | Only colors the rock. It makes no ore places. |
| 12 | Tip | Connect Masks of Plant Cover or Water Bodies to Masks. |
| 13 | Tip | A small map often has no ore. Raise Ore amount to get some. |
| 14 | Tip | Connect Volcano of the node Volcano to Volcanic Rock. |

| No. | Input or output | Text |
|---|---|---|
| 15 | Input Masks | The water and the plants from the nodes before. Without a wire the node estimates the water. |
| 16 | Input Temperature | The mean temperature of the year. Without a wire it is 12 degrees. |
| 17 | Input Area | Where ore can be. White is yes and black is no. |
| 18 | Input **Volcanic Rock** | White is volcanic rock. Connect Volcano of the node Volcano, or Lava of Lava Flow. |
| 19 | Output Map | A picture of the rocks and the ore places. |
| 20 | Output Rock Kind | The number of the rock at each place, from 1 to 6. Water is 0. |
| 21 | Output Clay | Clay for bricks and pots. |
| 22 | Output Stone | Stone for walls. |
| 23 | Output Peat | Wet ground with peat. |
| 24 | Output Coal | Coal near the surface. |
| 25 | Output Copper | Copper ore. |
| 26 | Output Tin | Tin ore. It is very rare. |
| 27 | Output Iron | Iron ore. |
| 28 | Output Salt | Salt springs, salt lakes and salt from the sea. |
| 29 | Output Resource Places | Ore, coal and salt as points. Connect them to Mineral Places of Resource Map. |

| No. | Setting | Text in the Inspector | Text in the Node guide |
|---|---|---|---|
| 30 | Seed | Another seed gives other rocks and other places. | Another seed gives other rocks and other ore places. The ground stays the same. |
| 31 | Ore amount | 1 is meant to be as rare as in nature. Copper and tin are based on real counts. Iron, coal and salt are estimates. | A high value gives more ore places. A low value gives fewer, and 0 gives none. With 1 many small maps have no ore at all, as in nature. |
| 32 | Follow terrain | 1 puts more granite, volcanic rock and old folded rock in mountains. 0 mixes the rocks everywhere. | With 1 mountains have more granite, volcanic rock and old folded rock. With 0 the height of the ground does not matter, and each rock can be everywhere. |
| 33 | Patch size | Size of one rock area. 0 uses 11 km, the mean size on real maps. | A high value makes large areas of one rock. A low value makes many small areas. 0 uses 11 km. |
| 34 | Clay | More or less clay. | A high value gives more clay, and 0 gives none. Clay is good for bricks and pots. |
| 35 | Stone | More or less stone. | A high value gives more stone for walls, and 0 gives none. |
| 36 | Peat | More or less peat. | A high value gives more peat, and 0 gives none. Peat is wet ground that people can burn. |

| No. | Where | Words |
|---|---|---|
| 37 | Titles of the folded groups | **Rock, Ground** |

### Natural Ways

| No. | Part of the node page | Text |
|---|---|---|
| 38 | Under the name of the node (**Natural Ways** is a new name) | Finds where the land lets people and boats pass easily: easy ground, passes, calm harbours and rivers for boats. It makes no roads. Road Network makes roads after the settlements. |
| 39 | How it works | The node sends many walks over the land, and each walk takes the easiest ground. Where many walks pass, walking is easy. A pass is the easiest place to cross a mountain range. A harbour needs a calm shore and flat land. A river needs enough water for boats. |
| 40 | When to use it | Use it before Resource Map, when trade and travel matter on your map. |
| 41 | When not to use it | Do not use it to draw roads. Road Network makes roads, because it knows where people live. |
| 42 | Look for | The easy ground follows the valleys. The passes are between the mountains, and the harbours are in the bays. |
| 43 | Similar node: Road Network | Makes roads between towns. |
| 44 | Similar node: Resource Map | Shows the easy ways together with all other needs. |
| 45 | Tip | Connect Exposure of Coastal Fetch to find the calm parts of the coast. |
| 46 | Tip | Connect Natural Ways and Resource Places to Resource Map. |
| 47 | Tip | Use Road Network for real roads, after Settlements. |

| No. | Input or output | Text |
|---|---|---|
| 48 | Input Masks | The water from the nodes before. Without a wire the node estimates the water. |
| 49 | Input **Temperature** | The mean temperature of the year. Without a wire it is 12 degrees. Warm land loses more water, so its rivers are smaller. |
| 50 | Input Exposure | How strong the waves are, from Coastal Fetch. Do not connect Sun Exposure here. |
| 51 | Output Map | A picture of the easy ways, with harbours, landings and passes as dots. |
| 52 | Output **Natural Ways** | The best of the next four outputs. Connect it to Natural Ways of Resource Map. |
| 53 | Output **Easy Walking** | Ground where many easy ways pass. |
| 54 | Output Harbours | Calm shore with flat land. |
| 55 | Output Passes | The easiest places to cross a mountain range. |
| 56 | Output Boat Rivers | Rivers that are large enough for boats. |
| 57 | Output Resource Places | Harbours, landings and passes as points. Connect them to Harbours and Passes of Resource Map. |

| No. | Setting | Text in the Inspector | Text in the Node guide |
|---|---|---|---|
| 58 | Harbours | More or fewer natural harbours. 0 gives none. | A high value gives more harbours, also at less good places. A low value keeps only the best ones, and 0 gives none. |
| 59 | Passes | More or fewer passes. 0 gives none. | A high value gives more passes, also those that few walks use. A low value keeps only the important ones, and 0 gives none. |
| 60 | Boat river | Smaller rivers carry no boats. | A low value lets boats use small rivers. A high value leaves only the large rivers. |

| No. | Where | Words |
|---|---|---|
| 61 | Unit behind the number | **m3 per second** |

### Resource Map

| No. | Part of the node page | Text |
|---|---|---|
| 62 | Under the name of the node | Shows how well people can live at each place. It counts water, food, firewood, building material and land. The weakest of these five sets the total. Metals, salt and easy ways only add to it. |
| 63 | How it works | The node gives each place a value for each need, from 0 to 1. The smallest of water, food, firewood, building material and land sets the total. Good land without water stays weak. Metals, salt and easy ways can only help. |
| 64 | When to use it | Use it to find good places for people, by hand or with Settlements. |
| 65 | When not to use it | Do not use Water as a mask of lakes and rivers. Use the outputs of Water Bodies for that. |
| 66 | Look for | The dark places are flat ground near fresh water. High mountains and dry land stay light. |
| 67 | Similar node: Settlements | Uses this map and lets villages grow over the years. |
| 68 | Similar node: Habitat Layers | Shows where plants can live, not people. |
| 69 | Tip | Start with Height only, then add Water Bodies and Plant Cover. |
| 70 | Tip | Set Show to one need to see why a place is weak. |
| 71 | Tip | Connect Masks and Resource Places to Settlements. |

| No. | Input or output | Text |
|---|---|---|
| 72 | Input Height | The ground. This is the only wire that the node needs. |
| 73 | Input Masks | Water, trees and rock from the nodes before. Without a wire the node estimates them. |
| 74 | Input Soil | How deep the soil is, from Soil Cover. Deep soil gives good fields. |
| 75 | Input Rainfall | Rain in a year, in mm. Without a wire the setting Rainfall is used. |
| 76 | Input Temperature | The mean temperature of the year. Without a wire the setting Temperature is used. |
| 77 | Input Mineral Places | Ore places for mines, from Mineral Deposits. |
| 78 | Input **Harbours and Passes** | Harbours, landings and passes, from Natural Ways. |
| 79 | Input **Natural Ways** | How easily people can pass, from Natural Ways. |
| 80 | Output Map | The picture of the value that Show names. Light is little and dark is much. |
| 81 | Output Water | How easy it is to get fresh water. It is not a map of the lakes. |
| 82 | Output Food | How many people fields, animals and fish can feed. |
| 83 | Output Firewood and Coal | How many people the wood, the peat and the coal can keep warm. |
| 84 | Output Building Material | Wood, stone and clay for houses. |
| 85 | Output Land | Flat, dry and safe ground for houses. |
| 86 | Output Metals and Salt | How near metals and salt are. |
| 87 | Output **Natural Ways** | How easily people can pass here. |
| 88 | Output Total | The weakest of the five needs sets it. Metals and easy ways add to it. |
| 89 | Output People | How many people the ground around a place can feed. |
| 90 | Output Resource Places | Springs, ore, harbours and passes as points. Connect them to Mineral Places of Settlements. |
| 91 | Output Masks | All masks from before, and the new ones. Connect it to Masks of Settlements. |

| No. | Setting | Text in the Inspector | Text in the Node guide |
|---|---|---|---|
| 92 | Show | What the Map output shows. | Chooses the picture of the Map output. The other outputs do not change. Look at one need after the other to find the weakest one. |
| 93 | Values | Within reach counts the ground around each place. At the place shows the ground itself. Fish and coal always count within reach. | Within reach counts the ground around each place, so the picture is smooth. At the place shows the ground itself, with sharp borders. Fish and coal always count within reach. The outputs use Within reach. |
| 94 | Reach | How far people walk for food and wood. 0 sets it from the size of the world. | A high value lets people use ground that is far away. A low value makes the ground near the place more important. 0 sets it from the size of the world. |
| 95 | Farm slope | Steeper ground has no fields. | A high value allows fields on steep ground, so there is more food. A low value keeps the fields on flat ground. |
| 96 | Building slope | Steeper ground has no houses. | A high value allows houses on steep ground. A low value keeps them on flat ground. |
| 97 | Height above water | Ground lower than this above the nearest water can flood. | A high value keeps houses further above the rivers and lakes. A low value allows houses near the water, where a flood can come. |
| 98 | People on best fields | People that one square kilometer of the best fields can feed. Settlements has its own values. | A high value gives more people for the same fields. It does not change where the fields are. |
| 99 | Temperature | Used everywhere when Temperature has no wire. | Cold ground has little food. This value has no effect when the input Temperature has a wire. |
| 100 | Rainfall | Used everywhere when Rainfall has no wire. | Dry ground has little food and fewer trees. This value has no effect when the input Rainfall has a wire. |
| 101 | Simulation resolution | Pixels across the world for the calculation. 0 is best. Other values can move the places. | A low value is faster and has less detail. Other values than 0 can move the springs and the other places. |

| No. | Where | Words |
|---|---|---|
| 102 | Titles of the folded groups | **Rules, Climate, Simulation** |
| 103 | Choice of Show | **Natural Ways** |
| 104 | Unit behind the number | **people per km2** |

### Settlements

| No. | Part of the node page | Text |
|---|---|---|
| 105 | Under the name of the node | Lets villages and towns begin, grow and trade over the years. Water, food, firewood, building material and land set the limit. Metals, salt and trade help them grow. History here is much faster than real history. |
| 106 | How it works | The first people take the best places. Each village grows until one need is too small. Then some people leave and begin a new village. Trade brings food, wood, metals and salt, so some villages can become towns. Water cannot come by trade. |
| 107 | When to use it | Use it after Resource Map to fill your map with villages and towns. |
| 108 | When not to use it | Do not use it for real history. The years here go much faster than in real history. |
| 109 | Look for | The villages are on good ground near fresh water. Large places are far from each other, with small ones between them. |
| 110 | Similar node: Resource Map | Shows where people can live, but places no village. |
| 111 | Similar node: Road Network | Makes the roads between the places. |
| 112 | Tip | Connect Masks and Resource Places of Resource Map. |
| 113 | Tip | Move Years to see how the villages grow. |
| 114 | Tip | Connect Places and Trade Links to Road Network to get roads. |

| No. | Input or output | Text |
|---|---|---|
| 115 | Input Height | The ground. Use the same ground as for Resource Map. |
| 116 | Input Masks | Connect Masks of Resource Map. With other masks the node estimates the resources. |
| 117 | Input Mineral Places | Ore places for mines. Connect Resource Places of Resource Map. |
| 118 | Input Area | Where people can live. White is yes and black is no. |
| 119 | Output Map | A picture of the villages, the fields and the forest. |
| 120 | Output **Places** | Villages, towns and ruins as points, with the number of people. Connect them to Towns of Road Network. |
| 121 | Output **Buildings** | Ground with houses. |
| 122 | Output **Fields** | Ground with fields. |
| 123 | Output **Forest Left** | Share of the forest that is still there. |
| 124 | Output **Trade Links** | Lines between places that trade. They are not roads. Connect them to Trade Links of Road Network. |
| 125 | Output **People per km2** | People on each square kilometer. |
| 126 | Output Masks | All masks from before, and the new ones. |

| No. | Setting | Text in the Inspector | Text in the Node guide |
|---|---|---|---|
| 127 | Years | The year of the map. Year 0 shows the first settlers. | Year 0 shows the first settlers. Later years show more and larger places. Some places can become ruins. |
| 128 | **First places** | Number of places in year 0, My places too. 0 sets it from the size of the land. | A high value starts with more villages. My places count too. 0 sets the number from the size of the land. |
| 129 | Seed | Another seed makes other choices between places that are nearly equal. | Another seed changes the choice between places that are nearly equal. Very good places stay in use. |
| 130 | **Growth** | How fast people increase. 1 is at most 1.5 percent in a year. | A high value fills the land sooner. A low value keeps the villages small for a longer time. With 0 no village grows. |
| 131 | **Smallest distance** | No new place is nearer than this. 0 sets it from the size of the world. | A high value gives fewer places that are far from each other. A low value allows many places. 0 sets it from the size of the world. |
| 132 | **Start level** | What people know in year 0. | With Bronze or Iron people know more in year 0. They get more food from the same fields. |
| 133 | **Trade** | Places send food, wood, metals and salt to each other. | Without trade each place lives only from its own ground. Fewer places become towns. |
| 134 | **Outside trade** | Metals and salt that come from beyond the map. 0 brings nothing. | A high value brings more metals and salt from beyond the map. With 0 people have only the ore of this map. |
| 135 | **Places come from** | With My places only, no place begins by itself. | With History places begin, grow and end by themselves. With My places only you see just the places that you put on the map. |
| 136 | **My places** | Places that you put on the map. You can set their number of people. | Each row is a place. A place with a number of people always keeps it. A deleted place stays empty. |
| 137 | **Show** | What the Map output shows. | Settlements shows villages, fields and forest. Scarcest need shows for each place which need is the weakest. |
| 138 | **Draw as** | Dots show one round mark for each place, without houses and fields. The other outputs stay the same. | Houses and fields draws each village as from the air. Dots draws one round mark for each place. |

| No. | Where | Words |
|---|---|---|
| 139 | Titles of the folded groups | **Growth, Level, Trade, Places, Map** |
| 140 | Choices of Start level | **First farmers, Bronze, Iron** |
| 141 | Choices of Show | **Settlements, Scarcest need** |
| 142 | Choices of Places come from | **History, My places only** |
| 143 | Choices of Draw as | **Houses and fields, Dots** |
| 144 | Sizes of the places: under 150, from 150, 1,000 and 5,000 people, and a place where nobody lives now | **Hamlet, Village, Town, City, Ruin** |
| 145 | Button | **Keep places**: Writes all places of this year to My places, also ruins. After this, a change of the ground moves none of them. |
| 146 | Columns of My places | **X, Y, Kind, People** |
| 147 | Kind in My places | **By itself, Hamlet, Village, Town, City, Deleted**. By itself: the place grows and shrinks. Deleted: no place begins here. |
| 148 | People in My places | The place always has this many people. 0 uses the number of the kind. |
| 149 | Unit behind the number | **years** |

### The map tool Places

| No. | Where | Words |
|---|---|---|
| 150 | Button near the top of the Inspector | **Edit places** |
| 151 | Name of the tool: menu Terrain, bar below the map, key T | **Places** |
| 152 | Help of the tool | Add, move and delete villages, towns and cities. |
| 153 | Bar below the map | Click the map to add a village. Drag a place to move it. (Also with: hamlet, town, city, place) |
| 154 | Card beside a place, choices | **By itself, Hamlet, Village, Town, City** |
| 155 | Card, beside the name of the kind | Always this many people / Grows and shrinks by itself / In water: nobody lives here |
| 156 | Card, number field | **People** |
| 157 | Card, below the number | People that land and trade can feed: 247 (or: not known yet) |
| 158 | Card, button | **Delete** |
| 159 | Card of a deleted place | **Deleted place**. No place starts here by itself. Button: **Allow places here** |
| 160 | Undo menu | Add place, Move place, Change place, Set people, Delete place, Allow places here |
| 161 | Messages | The places are not ready. Try again in a moment. / My places can have {20000} rows. Delete one first. |
| 162 | Inspector, below a long table | {1240} rows. The list shows at most 100. |
| 163 | Inspector, above the list My places | A change in this list can also move other places. Edit places keeps them. |

## 3. Road Network

| No. | Where | Text |
|---|---|---|
| 164 | Under the name of the node, new sentence | With Settlements it makes trade routes. |
| 165 | Input **Trade Links** | The links between places, from Settlements. Then the node makes trade routes, and Neighbours has no effect. |
| 166 | Input **Lakes and Rivers** | The lakes and rivers, from Water of Water Bodies. Roads go around lakes and cross rivers seldom. |
| 167 | Setting **Small tracks**, in the Inspector | Also shows the roads to all villages. Off: only the main routes between important places. It works when Trade Links has a wire. |
| 168 | Setting **Small tracks**, in the Node guide | Without it only the main routes between important places are there. With it each village gets its road, and the map is full of roads. It works only with Trade Links. |
| 169 | Setting Neighbours, new sentence | It has no effect when Trade Links has a wire. |

## 4. Salt water, fresh water and the depth of water

| No. | Where | Text |
|---|---|---|
| 170 | Palette Map and Photo Gradient, input **Salt water** | White on the sea and the salt lakes. They get the color Salt water. Connect Salt water of Water Bodies. |
| 171 | Palette Map and Photo Gradient, input **Fresh water** | White on lakes and rivers. They get the color Fresh water. Connect Fresh water of Water Bodies. |
| 172 | Palette Map and Photo Gradient, input **Water depth** | The depth of the water, in metres. Shallow water gets lighter and deep water gets darker. Connect Water depth of Water Bodies. |
| 173 | Palette Map and Photo Gradient, setting **Salt water** | The color of the sea and the salt lakes. It works when Salt water has a wire. / In the Node guide: Only when the input Salt water has a wire. The color of the sea and the salt lakes. |
| 174 | Palette Map and Photo Gradient, setting **Fresh water** | The color of the lakes and rivers. It works when Fresh water has a wire. / In the Node guide: Only when the input Fresh water has a wire. The color of the lakes and rivers. |
| 175 | Palette Map and Photo Gradient, setting **Full depth** | At this depth the water has its darkest color. It works when Water depth has a wire. / In the Node guide: Only when the input Water depth has a wire. At this depth the water has its darkest color. A lower value makes small lakes darker. |
| 176 | Palette Map and Photo Gradient, title of the group | **Water** |
| 177 | Water Tint, setting **Salt lakes** | The look of salt lake water. / In the Node guide: The color of the salt lakes, with the same nine choices. Water Bodies finds salt lakes only when Climate is connected to it. |
| 178 | Water Tint, setting **Depth Shading** | Shallow water gets lighter and deep water gets darker. 0 turns it off. / In the Node guide: Shallow water gets lighter and deep water gets darker. With 0 deep water has one color. Night Sea does not change, because it shows the depth itself. |
| 179 | Water Tint, setting **Full Depth** | At this depth the water has its darkest color. / In the Node guide: At this depth the water has its darkest color. A lower value makes small lakes darker. |
| 180 | Water Tint, choice of Water Type | **Salt lake** |
| 181 | Water Bodies, input **Rainfall** | The rain of the year from Climate. With Temperature, the node finds the salt lakes. Without a wire, all lakes are fresh. |
| 182 | Water Bodies, input **Snowfall** | The snow of the year from Climate. It adds water to the rain. Connect it when the land is cold. |
| 183 | Water Bodies, input **Temperature** | The mean temperature of the year from Climate. Warm air takes more water from a lake. |
| 184 | Water Bodies, output Salt water | The sea and the salt lakes. |
| 185 | Water Bodies, output Fresh water | Lakes and streams, without the sea and without salt lakes. |
| 186 | Water Bodies, output Water type | A number for each kind: 0 dry, 1 stream, 2 lake, 3 sea, 4 salt lake. |
| 187 | Mask Split, output **Salt water** | White on the sea and on salt lakes. Connect it to Salt water of Palette Map. |
| 188 | Palette Map, tip | Connect Salt water and Fresh water of Water Bodies to give the sea and the lakes their own colors. |
| 189 | Water Bodies, tip | Connect Rainfall, Snowfall and Temperature of Climate to find the salt lakes of dry land. |
| 190 | Water Bodies, tip | Turn on the Water layer of the 3D view, or connect Water Tint, to see the water. |
| 191 | Message after you add a node | Connected: Value, Flow, Salt water, Fresh water, Water depth. |

## 5. Notices

A word in { } changes with the map.

| No. | Node | Text |
|---|---|---|
| 192 | Mineral Deposits | No land, so no ore. |
| 193 | Mineral Deposits | Ore amount is 0. The map has no ore. |
| 194 | Mineral Deposits | No ore on this map. This is normal for a small map. Raise Ore amount to {100}. |
| 195 | Mineral Deposits | This map has no rock for ore. Try another Seed. |
| 196 | Mineral Deposits | Too many places. Ore amount {100} is used. |
| 197 | Settlements | No land, so nobody can live here. |
| 198 | Settlements | No place is good enough. {Water} is missing. |
| 199 | Settlements | Resources: estimated from the height. Connect Masks of Resource Map to Masks for a better result. |
| 200 | Settlements | Each place stands for about {n} villages, because the world is large. |
| 201 | Settlements | The limit of {2000} places is reached. |
| 202 | Settlements | No metal here, so people stay at First farmers. Raise Outside trade, or raise Ore amount in Mineral Deposits. |
| 203 | Settlements | {n} of My places are in water or outside the world. They are not used. |
| 204 | Resource Map | Rock and ore do not fit together. Connect Masks of Mineral Deposits too. |
| 205 | Settlements | No ore places. Connect Resource Places of Resource Map to Mineral Places. |
| 206 | Settlements | My places is empty. Put a place on the map, or set Places come from to History. |
| 207 | Settlements | {n} of My places have more people than their land can feed. |
| 208 | Road Network | {n} points are not towns, so they get no road. |
| 209 | Settlements, words for {Water} | Water, Food, Firewood, Building material, Good land |

## 6. Reasons beside a suggested wire

| No. | From | To | Text |
|---|---|---|---|
| 210 | Water Bodies | Palette Map | Palette Map gives the sea and the salt lakes their own color. |
| 211 | Water Bodies | Palette Map | Palette Map gives the lakes and rivers their own color. |
| 212 | Water Bodies | Palette Map | Palette Map makes deep water darker. |
| 213 | Water Bodies, Plant Cover | Mineral Deposits, Natural Ways, Resource Map, Settlements | Water and trees decide where people can live. |
| 214 | Water Bodies | Plant Cover | Plant Cover gives the water masks to the next nodes. |
| 215 | Mineral Deposits, Natural Ways | Natural Ways, Resource Map, Settlements | The next node gets all masks. |
| 216 | Resource Map | Settlements | People settle where the map is good. |
| 217 | Mineral Deposits, Resource Map | Resource Map, Settlements | People can use the ore near them. |
| 218 | Natural Ways | Resource Map | Easy ways make a place better. |
| 219 | Natural Ways | Resource Map | Harbours and passes help trade. |
| 220 | Volcano | Mineral Deposits | A volcano has volcanic rock. |
| 221 | Soil Cover | Resource Map | Deep soil gives good fields. |
| 222 | Coastal Fetch | Natural Ways | Calm shore makes a good harbour. |
| 223 | Settlements | Road Network | Roads connect the places. |
| 224 | Water Bodies | Road Network | Roads go around lakes. |

## 7. Colors in the Inspector

Under the settings of a node, the Inspector shows a list with the title **Colors**. It names the colors of
the picture.

| No. | Picture | Names |
|---|---|---|
| 225 | Mineral Deposits | **Granite, Old folded rock, Volcanic rock, Limestone, Layered rock, Loose ground**, Coal, Copper, Iron, Salt |
| 226 | Natural Ways | Easy Walking, Natural Ways, **Harbour, Landing, Pass** |
| 227 | Resource Map | **Little, Much, Spring**; and Coal, Copper, Iron, Salt |
| 228 | Settlements | **Place** (hamlets, villages, towns and cities), Fields, Ruin; and the needs Water, Food, Firewood and Coal, Building Material, Land |

## 8. Search, node list and tour

| No. | Where | Words |
|---|---|---|
| 229 | Node list, help of the heading Resources | Nodes that show what people need, and where they live. |
| 230 | Name of the category color, a berry pink | **Resources** |
| 231 | Search for a node: a result that is an output of the node | Resource Map: Firewood and Coal |
| 232 | Tour of all nodes, new chapter | **Resources and settlements** |
| 233 | Tour, note on Noise | Makes a land with a coast, hills and lakes. |
| 234 | Tour, note on Mineral Deposits | Gives the land rock, clay and ore. |
| 235 | Tour, note on Natural Ways | Finds where people and boats pass easily. |
| 236 | Tour, note on Resource Map | Shows how well people can live at each place. |
| 237 | Tour, note on Settlements | Lets villages grow over the years. |

## 9. Templates

### First Village

| No. | Where | Text |
|---|---|---|
| 238 | Name of the template | **First Village** |
| 239 | Titles of the frames | Land, Water and plants, Resources, People, Map, Outputs |
| 240 | Note on Plane (frame Land) | The land falls to the south, so the sea is there. |
| 241 | Note on Noise (frame Land) | Low hills, bays and islands. Change Seed for another coast. |
| 242 | Note on Field Math (frame Land) | Puts the hills on the slope. |
| 243 | Note on Landform (frame Land) | Mountains in the north. People find little good land there. |
| 244 | Note on Hydraulic Erosion (frame Land) | Rivers cut valleys and leave flat ground for fields. |
| 245 | Note on Water Bodies (frame Water and plants) | The sea, the lakes and the rivers. People need fresh water. |
| 246 | Note on Soil Cover (frame Water and plants) | Deep soil is good for fields. |
| 247 | Note on Coastal Fetch (frame Water and plants) | Shows where the sea is calm enough for a harbour. |
| 248 | Note on Plant Cover (frame Water and plants) | The forest gives firewood and wood for houses. |
| 249 | Note on Mineral Deposits (frame Resources) | This seed has ore. About half of such maps have none. |
| 250 | Note on Natural Ways (frame Resources) | Easy ground, passes and harbours. These are not roads. |
| 251 | Note on Resource Map (frame Resources) | On a map of 200 km or more, connect Climate here. |
| 252 | Note on Settlements (frame People) | A coast with a plain and mountains. Move Years to see people settle. |
| 253 | Note on Road Network (frame People) | Roads between places that trade. They go around lakes and steep ground. |
| 254 | Note on Distance Field (frame Map) | Makes the roads wide enough to see on the map. |
| 255 | Note on Palette Map (frame Map) | One color for the roads. |
| 256 | Note on Color Layers (frame Map) | Puts the roads on the map of the settlements. |
| 257 | Note on Output (color), in both templates | Writes the color map when you build. |

### Volcano Island

| No. | Where | Text |
|---|---|---|
| 258 | Name of the template | **Volcano Island** |
| 259 | Titles of the frames | Shape, Erosion, Lava, Water, Color, Outputs |
| 260 | Note on Noise (frame Shape) | The sea floor. The volcano stands on it. |
| 261 | Note on Volcano (frame Shape) | The volcano. Change Shape for another kind, and Seed for other valleys. |
| 262 | Note on Hydraulic Erosion (frame Erosion) | Rain cuts valleys into the sides. The lava comes later, so it stays fresh. |
| 263 | Note on Lava Flow (frame Lava) | Lava runs out of the crater. Runny and Length change its streams. |
| 264 | Note on Water Bodies (frame Water) | The sea around the island. The Lava wire keeps water out of the crater. |
| 265 | Note on Palette Map (frame Color) | Natural colors of the ground, from the sea to the top. |
| 266 | Note on Water Tint (frame Color) | Colors the sea by its depth. |
| 267 | Note on Lava Tint (frame Color) | Colors the lava. Glow makes more of it hot. |

## 10. Lessons

### Find a place for a village

| No. | Step | Title | Text |
|---|---|---|---|
| 268 | Row in the list | **Find a place for a village** | See what people need, where they settle and how villages grow. |
| 269 | Step 1 | Open the map | Click Templates in the sidebar. Scroll down, and double-click First Village. The first picture can take a minute. You see mountains, a plain and the sea. |
| 270 | Step 2 | What do people need? | They need water, food, firewood, building material and good land. If one is missing, the others do not help. |
| 271 | Step 3 | Look at the water | In the frame Resources, double-click Resource Map. Set Show to Water. Dark places have fresh water near. People cannot drink the salt water of the sea. |
| 272 | Step 4 | Look at the food | Set Show to Food. Fields need flat ground, soil, rain and warmth. |
| 273 | Step 5 | Find the weakest need | Set Show to Total. The smallest of the five needs sets it. Metals and easy ways add to it. Find a dark place near a river. |
| 274 | Step 6 | See the first settlers | In the frame People, double-click Settlements. Set Years to 0. See if they chose a place near yours. |
| 275 | Step 7 | Let time pass | Set Years to 200, then to 400. Villages grow. Full villages send people to new places. |
| 276 | Step 8 | See the largest village | Set Years to 800. One village is now larger than the others, because others trade with it. To see the roads, double-click Color Layers in the frame Map. |
| 277 | Step 9 | Put your village on the map | Double-click Settlements, and set Years to 0. In the inspector, click Edit places. Click your place on the map. A village with 250 people stands there now. |
| 278 | Step 10 | Choose its size | A small card is beside your village. In the card, click Hamlet. The hamlet always has 40 people. For another number, type it in the field People. |
| 279 | Step 11 | Make it difficult | On the map, click Done to end the tool. In the group Map, set Show to Scarcest need. Look at the high mountains. The color says what is missing there. |
| 280 | Step 12 | What you learned | Look for the weakest need, not for the best one. Trade can bring food and wood. It cannot bring water. |

### From ore to trade routes

| No. | Step | Title | Text |
|---|---|---|---|
| 281 | Row in the list | **From ore to trade routes** | See where ore can be, how trade helps villages and where roads go. |
| 282 | Step 1 | Open the map | Click Templates in the sidebar. Scroll down, and double-click First Village. The first picture can take a minute. |
| 283 | Step 2 | Salt water and fresh water | In the viewport toolbar, click Layers. Click Water two times to turn the water off and on. The salt water of the sea is dark blue. Rivers and lakes are light blue. |
| 284 | Step 3 | See the rocks | In the frame Resources, double-click Mineral Deposits. Each color is a rock kind. The dots are ore: copper in the mountains, iron on the plain. |
| 285 | Step 4 | Add more ore | Ore is rare in nature. Set Ore amount to 10. New ore places come, but only in the right rock kinds. |
| 286 | Step 5 | Find the easy ways | In the frame Resources, double-click Natural Ways. Dark green lines show where people can walk easily. Brown dots are passes across the mountains. Blue dots at the coast are harbours. |
| 287 | Step 6 | Stop the trade | In the frame People, double-click Settlements. In the group Trade, turn Trade off. Now each village lives alone, and the villages are smaller. |
| 288 | Step 7 | Trade with other lands | Turn Trade on. Set Outside trade to 1. Goods now also come from outside the map. The largest village grows more than before. |
| 289 | Step 8 | Start with iron tools | In the group Level, set Start level to Iron. The first people now have iron tools. Some villages now stand in other places. |
| 290 | Step 9 | See the trade routes | In the frame People, double-click Road Network. The main routes connect the important villages. They avoid steep ground. Turn Small tracks on to see the roads to all villages. |
| 291 | Step 10 | What you learned | Rock decides where ore can be. Trade lets villages grow. Roads follow the trade. |

### Make a volcano

| No. | Step | Title | Text |
|---|---|---|---|
| 292 | Row in the list | **Make a volcano** | Make an island with a crater, lava streams and the sea. |
| 293 | Step 1 | Open the island | Click Templates in the sidebar. Double-click Volcano Island. You see a volcano in the sea, with hot lava on its sides. |
| 294 | Step 2 | See the volcano alone | Double-click the Volcano node in the graph. You see the cone before the rain and the lava. It stands on the sea floor that the Noise node makes. |
| 295 | Step 3 | Make the crater wider | Set Crater width to 1.5 in the inspector. The hole at the top becomes wider. The lava will come out of this crater. |
| 296 | Step 4 | See what the rain does | Double-click the Hydraulic Erosion node. Rain made deeper valleys in the sides. Erosion comes before the lava, because fresh lava has no valleys yet. |
| 297 | Step 5 | See the lava | Double-click the Lava Tint node. Streams of hot lava lie on the sides, and lava fills the crater. They start at the crater, because Crater of Volcano goes to Vents of Lava Flow. |
| 298 | Step 6 | Change the streams | Click the Lava Flow node one time, so that you still see the colors. Set Runny to 1. The lava is thin now and runs farther. Set Length to 9000 m, and the streams reach the sea. |
| 299 | Step 7 | Fill the crater | Set Crater lake to 1. The lava in the crater rises to the lowest gap of the rim. With 0 the crater has no lava lake. |
| 300 | Step 8 | Put water around it | Double-click the Water Bodies node. Click Layers above the 3D view, and turn Water on. The sea lies around the island. The crater stays dry, because Lava of Lava Flow goes to this node. |
| 301 | Step 9 | Make the lava glow | Click the Lava Tint node. Set Glow to 0.6. More of the lava is bright and hot now. The lava is always brightest near the crater. |
| 302 | Step 10 | Change the crust | Set Crust Scale to 400 m. The dark plates on the lava are larger, with wider cracks. Set Cracks to 0 when you want lava without a crust. |
| 303 | Step 11 | Build the island | The 3D view shows a fast, coarse preview. Click Build in the toolbar, and wait until the build is complete. It writes the ground as height.png and the colors as color.png. Click Finish to end the lesson. |

### Make a color map

| No. | Step | Title | Text |
|---|---|---|---|
| 304 | Row in the list | **Make a color map** | Color land and water by height and depth, and save one image. |
| 305 | Step 1 | Open an island | Click Templates in the sidebar. Double-click Island and Coast. You see an island with the colors of nature. |
| 306 | Step 2 | Color by height | Click the Palette Map node in the graph. Set Mode to Gradient in the inspector. Each height now has one color. |
| 307 | Step 3 | Choose the colors | Click Palette in the inspector. Select a palette from the list. Low land gets its first color, and high land gets its last color. |
| 308 | Step 4 | Use all colors on land | Set Range to Auto. The sea floor takes the first colors now, so the coast starts with a later color. Set Range to Land heights again. The first color is at the sea level, so the land has all colors. |
| 309 | Step 5 | Show how deep the water is | Click the Water Tint node, and set Depth Shading to 0. The sea does not get lighter near the coast now. Set Depth Shading to 1 again. Shallow water is light, and deep water is dark. |
| 310 | Step 6 | Save the image | Click File, and then Export color image. Keep Show relief on for light and shade on the mountains. Keep Show waves on for waves and foam on the water. Click Export, choose a folder, and click Export again. |
| 311 | Step 7 | Look at your map | A message shows the name of the image file. Open the file to see your map from above. For a game engine, turn Show relief and Show waves off. Click Finish to end the lesson. |

### Changes in other places

| No. | Where | Text |
|---|---|---|
| 312 | Lesson Make a life and civilization map, step Where are the towns | This rock node gives simple towns: the map uses only its points. For towns where people can live, see the template First Village. |
| 313 | Nodes in this graph, Life and civilization map | A simple way to place towns: each of its points is a town. Settlements places them where people can live. |
| 314 | Welcome window | Nine lessons, about {n} min. |

## Not in this list

- **Colors.** You see them in the app and in the pictures of `docs/nodes/examples`.
- **The texts of the release.** They are in `CHANGELOG.md` and in the first part of `README.md`.
- **The long help pages** in `docs/nodes`. They explain the same words and bring no new names.
- **Words of Terrane 1.1.6** (Volcano, Lava Flow, Lava Tint, Show relief, Show waves). The owner approved
  them before 1.1.6. `docs/names.md` says so now.

## New after the approval

The owner approved these names: Gatherers, Early machines, Boat Routes, Town Layer, Draw towns, Name, Roads and
Towns. The owner approved all texts of this part (N1 to N27) and the name Boats on
2026-12-31. The build has the new text.

| No. | Where | Old text | New text |
|---|---|---|---|
| N1 | Settlements, help of Start level | What people know in year 0. | What people know in year 0. Gatherers have no fields for 150 years. Machines need coal. |
| N2 | Settlements, effect of Start level | With Bronze or Iron people know more in year 0. They get more food from the same fields. | Gatherers live in a few camps without fields. Each higher level gets more food from the same fields. Early machines need coal and iron. |
| N3 | Settlements, notice | (none) | No good ground for fields here, so people stay at Gatherers. |
| N4 | Settlements, notice | (none) | No coal here, so people lose their machines. Raise Ore amount in Mineral Deposits, or start at Iron. |
| N5 | Settlements, help of Draw towns | (none) | Off: Map shows the land and the fields without places. Put Town Layer over it in Color Layers. |
| N6 | Settlements, effect of Draw towns | (none) | Off shows the land and the fields without places. Town Layer always has the places. |
| N7 | Settlements, output Town Layer | (none) | Only the villages and towns. The rest is transparent. Connect it to Layers of Color Layers. |
| N8 | Settlements, output Buildings | Ground with houses. | Ground with houses, in true size. |
| N9 | Road Network, output Boat Routes | (none) | The ways of boats between places, on the sea, on lakes and on wide rivers. They need Trade Links. Do not connect them to Route Grade. |
| N10 | Color Layers, help of Name | (none) | The name of the layer in the list. Without a name it is Layer 1, Layer 2 and so on. |
| N11 | Color Layers, first words added to the effect of Layers | (none) | Name changes only the name in the list. |
| N12 | First Village, name of a layer | (none) | **Boats** |
| N13 | First Village, note on Palette Map of the roads | One color for the roads. | Light roads with a thin dark edge. |
| N14 | First Village, note on Distance Field of the boats | (none) | Makes the boat routes wide enough to see on the map. |
| N15 | First Village, note on Palette Map of the boats | (none) | One dark blue for the boat routes. |
| N16 | First Village, note on Color Layers | Puts the roads on the map of the settlements. | Puts roads, boat routes and towns on the map. The eye of a layer turns it on or off. |
| N17 | Lesson Find a place for a village, step 6, first line | In the frame People, double-click Settlements. | In the frame Map, double-click Color Layers. In the frame People, click Settlements one time. |
| N18 | The same lesson, step 8, last line | To see the roads, double-click Color Layers in the frame Map. | Roads connect the important villages. |
| N19 | The same lesson, step 9, first line | Double-click Settlements, and set Years to 0. | Set Years to 0. |
| N20 | Lesson From ore to trade routes, step 2, second line | Click Water two times to turn the water off and on. | Turn Water on. |
| N21 | Lesson From ore to trade routes, step 6, first line | In the frame People, double-click Settlements. | In the frame Map, double-click Color Layers. In the frame People, click Settlements one time. |
| N22 | The same lesson, step 9, first line | In the frame People, double-click Road Network. | In the frame People, click Road Network one time. |
| N23 | The same lesson, new step 10, See the boat routes | (none) | In the viewport toolbar, click Layers, and turn Water off. The blue lines on the sea are boat routes. Boats carry goods from place to place. |
| N24 | The same lesson, new step 11, Hide and show the layers | (none) | In the frame Map, click Color Layers. In the inspector, find the layers Towns, Boats and Roads. Click the eye of each layer two times. Each eye hides or shows one layer of the map. |
| N25 | Lessons Make a 3D picture, Make a topographic map and Make a volcano, line about the water | Click Layers above the 3D view, and turn Water on. | Make sure that Water is on in Layers, above the 3D view. |
| N26 | Guide of Road Network, Boat routes | (none) | In the 3D view, the Water layer covers lines on the water. Turn Water off to see them. |
| N27 | Lesson Make a life and civilization map, step Hide one layer, last line | Layer 1 is the plants, Layer 3 the country, Layer 4 the border and Layer 5 the roads. | Layer 1 is the plants, Layer 3 the country and Layer 4 the border. |
