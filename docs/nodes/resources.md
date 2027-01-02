# Pack resources (1.2.7)

What people need, and where they live. Mineral Deposits makes rock and ore places. Natural Ways
finds where people and boats pass easily. Resource Map shows how well people can live at each
place. Settlements lets villages and towns grow over the years. After these nodes, Road Network
makes the roads.

The usual order of the nodes is: Water Bodies, Plant Cover, Mineral Deposits, Natural Ways,
Resource Map, Settlements, Road Network. Connect Mask set from each node to the next one. Each node
also works with a wire to Height only: it then estimates what is missing.

| Node | Type id | Locality | Notes |
|---|---|---|---|
| Mineral Deposits | `resources.mineral_deposits` | Global | rock kinds, clay, stone, peat, coal, metals and salt |
| Natural Ways | `resources.natural_ways` | Global | easy ground, passes, harbours, boat rivers; no roads |
| Resource Map | `resources.resource_map` | Global | water, food, firewood and coal, building material, land, metals and salt |
| Settlements | `resources.settlements` | Global | villages, towns, ruins, fields, trade links |

**One size for each result.** The nodes calculate on a grid that covers the whole world. So a
preview and a large build have the same places. The nodes run on the CPU only.

**Memory.** All four nodes in a row at 4096 pixels need about 4.7 GB of memory (measured with a
memory budget of 2,560 MB). The engine counts about 3 GB of it.

**Mask names.** The nodes write their results into the mask set too, with names that start with
`user.resource`, `user.rock`, `user.deposit` and `user.way`. The names that start with `user.land`
are internal: their values are codes, not amounts. Do not use them in your own graphs.

**Climate.** On a world under 200 km wide, one value for rain and one for temperature are right.
On a larger world, connect Rainfall, Snowfall and Temperature of Climate.

## Mineral Deposits

<!-- example: resources.mineral_deposits -->
![Mineral Deposits example](examples/resources.mineral_deposits.png)

*Example (`assets/examples/resources.mineral_deposits.terrane`): Rocks and ore places of a 400 km island, with the rain and the warmth of Climate.*
<!-- /example -->

Makes rock kinds and ore places. Rock and ore are invented from the shape of your land. They are
not a map of real ore. The Deposit output of erosion nodes is something else: loose sand and soil.

Rock Kind is a number for each place: 0 water, 1 granite, 2 old folded rock, 3 volcanic rock,
4 limestone, 5 layered rock, 6 loose ground. Resource Places has the ore, coal and salt as points.
The column `tonnes` tells how much is there.

Settings:

- **Seed**: another seed gives other rocks and other places.
- **Ore amount**: 1 is meant to be as rare as in nature. Copper and tin are based on real counts.
  Iron, coal and salt are estimates. 0 gives no ore.
- **Follow terrain** (Rock): 1 puts more granite, volcanic rock and old folded rock in mountains.
  0 mixes the rocks everywhere.
- **Patch size** (Rock): size of one rock area. 0 uses 11 km, the mean size on real maps.
- **Clay**, **Stone** and **Peat** (Ground): more or less of each.

**How rare is ore?** There is no fixed number of places. The size of the land, its rocks and
Seed decide, so a small map often has no ore. That is not a fault. The table shows how many
places to expect on land with plains, hills and mountains, at Ore amount 1. In brackets is the
chance that a map has none. Ore amount 10 gives 10 times as many.

| Map | Copper | Tin | Iron | Coal | Salt springs | All |
|---|---|---|---|---|---|---|
| 2 km | 0.006 (99 %) | 0.0001 (100 %) | 0.006 (99 %) | 0.004 (100 %) | 0.0005 (100 %) | 0.02 (98 %) |
| 16 km | 0.4 (75 %) | 0.006 (99 %) | 0.4 (72 %) | 0.3 (88 %) | 0.03 (97 %) | 1 (46 %) |
| 100 km | 15 (0.5 %) | 0.2 (83 %) | 15 (0.3 %) | 11 (15 %) | 1 (50 %) | 42 (0 %) |
| 200 km | 58 (0 %) | 0.9 (50 %) | 61 (0 %) | 44 (0.1 %) | 5 (11 %) | 169 (0 %) |
| 1000 km | 1,461 (0 %) | 23 (0 %) | 1,537 (0 %) | 1,092 (0 %) | 119 (0 %) | 4,231 (0 %) |

A higher Ore amount only adds places: no place moves. It makes more places, not richer ones, and
it never puts ore into the wrong rock. It changes coal and salt springs too. It does not change
salt lakes, sea salt, clay, stone and peat. The map holds about 50,000 places at most.

**Where each kind can be:**

| Kind | Where |
|---|---|
| Copper | volcanic rock most of all, then granite and old folded rock; little in limestone and layered rock |
| Tin | only granite |
| Iron | old folded rock and layered rock |
| Coal | only layered rock inside a coal field; less in plains, where loose ground hides it |
| Salt | springs in layered rock inside a salt basin; each salt lake is one place; flat, dry coast has a low value and no place |
| Clay | flat, low ground near rivers and lakes; also soft slopes of layered rock |
| Stone | steep ground with little soil; limestone is best |
| Peat | flat, wet and cool ground far from large rivers |

Loose ground and water have no ore. Some regions of the world are rich and others are poor, as in
nature.

**The Map output.** The ground has the color of its rock, and each place is a disc with a light
edge. A large disc is a large place, which does not run out. On a map with many places the discs
are smaller.

| Rock | Color | Place | Color |
|---|---|---|---|
| Granite | pink | Coal | black |
| Old folded rock | violet | Copper | orange brown |
| Volcanic rock | dark gray | Tin | gray |
| Limestone | light blue | Iron | dark red |
| Layered rock | sand | Salt | blue |
| Loose ground | pale yellow | | |

**The points.** Resource Places has one point for each place, with these numbers:

| Number | Meaning |
|---|---|
| class | 104 coal, 105 copper, 106 tin, 107 iron, 108 salt |
| scale | 0.3 small, 1 large |
| tonnes | metal in the ground; 1,000,000,000 means that it does not run out |

The outputs Coal, Copper, Tin, Iron and Salt have a round spot at each place: 0.6 for a small one
and 1 for a large one.

**Statistics:** `coal`, `copper`, `tin`, `iron` and `salt` are the numbers of places. When a kind is
missing, `next_coal`, `next_copper`, `next_tin`, `next_iron` or `next_salt` is the Ore amount at which
its first place comes. No such number means that this map has no rock for it: try another Seed.

**Notices:**

| Notice | What to do |
|---|---|
| "No ore on this map. This is normal for a small map. Raise Ore amount to ..." | The number in the notice gives the first place. |
| "This map has no rock for ore. Try another Seed." | More ore does not help here. |
| "Too many places. Ore amount ... is used." | The map is very large. Use a lower Ore amount. |
| "Ore amount is 0. The map has no ore." | Raise Ore amount if you want ore. |
| "No land, so no ore." | The map has only water. |
| "Water: estimated. Connect Water Bodies for a better map." | Connect Mask set of Water Bodies. |

**What stays the same.** A preview and a build have the same places. A larger map keeps the places
of the old part when its ground is the same. When the ground changes, for example by more erosion,
some places can come or go at the borders of the rocks, but no place moves.

How it works:

1. The relief within 3 km says how much of each point is plain, hill or mountain. Each of the three
   has its own shares of the six rocks. Flat, low ground is loose ground.
2. The land is divided into rock areas of about 11 km, with bent borders. A random number of the
   area chooses the rock from the shares. Half of the areas take the rock of a larger area around
   them, so large regions have one main rock.
3. Regions of 150 km are rich or poor in copper, tin and iron. Coal needs a coal field (40 km), and
   salt springs need a salt basin (100 km).
4. The world is divided into cells of 16 km. Each cell draws its places at random, with the density
   of the rock, the region and Area (a Poisson process). The draw belongs to the world position, not
   to the map.

**Limits.** The rocks have no depth and no history: they only fit the shape of the ground. Only
copper and tin rest on counts of real places. Iron, coal, salt, the sizes of the places and the
shares of the rocks are estimates. The pages of the geological surveys could not be opened for a
check, so these numbers are **not checked**. Tin can be too rare, because not all real tin is in the
records. All numbers and their origin are in
`crates/packs/terrane-pack-resources/src/geology/numbers.rs`.

**Run time.** About half a second on one core and 0.2 seconds on four cores at 1024 pixels.

<!-- guide-tips -->
Tips:

- Connect Mask set of Plant Cover or Water Bodies to Mask set.
- A small map often has no ore. Raise Ore amount to get some.
- Connect Volcano of the node Volcano to Volcanic Rock.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node divides the land into areas of rock. The shape of the ground decides which rock is likely there. Each kind of ore needs its own rock, so the ore places follow the rock.
effect seed: Another seed gives other rocks and other ore places. The ground stays the same.
effect ore_amount: A high value gives more ore places. A low value gives fewer, and 0 gives none. With 1 many small maps have no ore at all, as in nature.
effect follow_terrain: With 1 mountains have more granite, volcanic rock and old folded rock. With 0 the height of the ground does not matter, and each rock can be everywhere.
effect patch_size: A high value makes large areas of one rock. A low value makes many small areas. 0 uses 11 km.
effect clay_amount: A high value gives more clay, and 0 gives none. Clay is good for bricks and pots.
effect stone_amount: A high value gives more stone for walls, and 0 gives none.
effect peat_amount: A high value gives more peat, and 0 gives none. Peat is wet ground that people can burn.
port height: The ground. Use the same ground as for the other resource nodes.
port masks: The water and the plants from the nodes before. Without a wire the node estimates the water. Connect Mask set of Plant Cover, or Mask set of Water Bodies when you have no plants.
port rainfall: Rain in a year, in mm. Without a wire it is 800 mm.
port snowfall: Snow in a year, as mm of water. Connect it together with Rainfall.
port temperature: The mean temperature of the year. Without a wire it is 12 degrees.
port area: Where ore can be. White is yes and black is no.
port volcanic: White is volcanic rock. Connect Volcano of the node Volcano, or Lava of Lava Flow.
port map: A picture of the rocks and the ore places.
port rock_kind: The number of the rock at each place, from 1 to 6. Water is 0.
port clay: Clay for bricks and pots.
port stone: Stone for walls.
port peat: Wet ground with peat.
port coal: Coal near the surface.
port copper: Copper ore.
port tin: Tin ore. It is very rare.
port iron: Iron ore.
port salt: Salt springs, salt lakes and salt from the sea.
port places: Ore, coal and salt as points. Connect them to Mineral Places of Resource Map.
port masks: All masks from before, and the new ones. Connect it to the next node.
when: Use it to give your map rock and ore. Put it after the water and the plants, and before Resource Map.
not: Do not use it to find loose sand and soil. Soil Cover and the erosion nodes show that.
similar resources.resource_map: Shows what people can use, not only rock and ore.
similar weather.mineral_staining: Only colors the rock. It makes no ore places.
look: The rocks make large areas with clear borders, and the ore places are rare points.
try ore_amount: 100
try follow_terrain: 0
<!-- /guide-page -->

## Natural Ways

<!-- example: resources.natural_ways -->
![Natural Ways example](examples/resources.natural_ways.png)

*Example (`assets/examples/resources.natural_ways.terrane`): Where people and boats pass easily on an island: easy ground, passes and harbours.*
<!-- /example -->

Finds where the land lets people and boats pass easily: easy ground, passes, calm harbours and
rivers for boats. It makes no roads. Road Network makes roads after the settlements.

The output Map shows the easy ways, and the harbours, landings and passes as dots. The output
Natural Ways is the best of the four outputs after it. Resource Places has the harbours,
the landings on rivers and lakes, and the passes as points.

Settings:

- **Harbours**: more or fewer natural harbours. 0 gives none.
- **Passes**: more or fewer passes. 0 gives none. A value above 1 also takes lower saddles, and passes
  that are nearer to each other.
- **Boat river**: smaller rivers carry no boats, in cubic meters of water per second.

Limits:

- The land outside the map is not known. The node takes it as the mirror picture of the land inside,
  so easy ground does not end at the map edge.
- No place is directly at the map edge.
- Nobody walks over ground steeper than 30 degrees, so very steep mountains have no pass.

<!-- guide-tips -->
Tips:

- Connect Exposure of Coastal Fetch to find the calm parts of the coast.
- Connect Natural Ways and Resource Places to Resource Map.
- Use Road Network for real roads, after Settlements.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node sends many walks over the land, and each walk takes the easiest ground. Where many walks pass, walking is easy. A pass is the easiest place to cross a mountain range. A harbour needs a calm shore and flat land. A river needs enough water for boats.
effect harbours_amount: A high value gives more harbours, also at less good places. A low value keeps only the best ones, and 0 gives none.
effect passes_amount: A high value gives more passes, also those that few walks use. A low value keeps only the important ones, and 0 gives none.
effect boat_river: A low value lets boats use small rivers. A high value leaves only the large rivers.
port height: The ground. Use the same ground as for the other resource nodes.
port masks: The water from the nodes before. Without a wire the node estimates the water. Connect Mask set of Mineral Deposits, or Mask set of Water Bodies.
port rainfall: Rain in a year, in mm. Without a wire it is 800 mm.
port snowfall: Snow in a year, as mm of water. Connect it together with Rainfall.
port temperature: The mean temperature of the year. Without a wire it is 12 degrees. Warm land loses more water, so its rivers are smaller.
port exposure: How strong the waves are, from Coastal Fetch. Do not connect Sun Exposure here.
port map: A picture of the easy ways, with harbours, landings and passes as dots.
port ways: The best of the next four outputs. Connect it to Natural Ways of Resource Map.
port easy_walking: Ground where many easy ways pass.
port harbours: Calm shore with flat land.
port passes: The easiest places to cross a mountain range.
port boat_rivers: Rivers that are large enough for boats.
port places: Harbours, landings and passes as points. Connect them to Harbours and Passes of Resource Map.
port masks: All masks from before, and the new ones. Connect it to the next node.
when: Use it before Resource Map, when trade and travel matter on your map.
not: Do not use it to draw roads. Road Network makes roads, because it knows where people live.
similar route.road_network: Makes roads between towns.
similar resources.resource_map: Shows the easy ways together with all other needs.
look: The easy ground follows the valleys. The passes are between the mountains, and the harbours are in the bays.
try harbours_amount: 0
<!-- /guide-page -->

## Resource Map

<!-- example: resources.resource_map -->
![Resource Map example](examples/resources.resource_map.png)

*Example (`assets/examples/resources.resource_map.terrane`): The total of all needs on an island. Dark places are good for people.*
<!-- /example -->

Shows how well people can live at each place. It counts water, food, firewood, building material
and land. The weakest of these five sets the total. Metals, salt and easy ways only add to it.

Settings:

- **Show**: what the Map output shows.
- **Values**: *Within reach* counts the ground around each place. *At the place* shows the
  ground itself. Fish and coal always count within reach.
- **Reach**: how far people walk for food and wood. 0 sets it from the size of the world.
- **Farm slope** (Rules): steeper ground has no fields, in percent.
- **Building slope** (Rules): steeper ground has no houses, in degrees.
- **Height above water** (Rules): ground lower than this above the nearest water can flood.
- **People on best fields** (Rules): people that one square kilometer of the best fields can feed.
  Settlements has its own values.
- **Temperature** and **Rainfall** (Climate): used everywhere when the input has no wire.
- **Simulation resolution** (Simulation): pixels across the world for the calculation. 0 is best.
  Other values can move the places.

<!-- guide-tips -->
Tips:

- Start with Height only, then add Water Bodies and Plant Cover.
- Set Show to one need to see why a place is weak.
- Connect Mask set and Resource Places to Settlements.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node gives each place a value for each need, from 0 to 1. The smallest of water, food, firewood, building material and land sets the total. Good land without water stays weak. Metals, salt and easy ways can only help.
effect show: Chooses the picture of the Map output. The other outputs do not change. Look at one need after the other to find the weakest one.
effect values: Within reach counts the ground around each place, so the picture is smooth. At the place shows the ground itself, with sharp borders. Fish and coal always count within reach. The outputs use Within reach.
effect reach: A high value lets people use ground that is far away. A low value makes the ground near the place more important. 0 sets it from the size of the world.
effect farm_slope: A high value allows fields on steep ground, so there is more food. A low value keeps the fields on flat ground.
effect building_slope: A high value allows houses on steep ground. A low value keeps them on flat ground.
effect height_above_water: A high value keeps houses further above the rivers and lakes. A low value allows houses near the water, where a flood can come.
effect people_on_best_fields: A high value gives more people for the same fields. It does not change where the fields are.
effect temperature_value: Cold ground has little food. This value has no effect when the input Temperature has a wire.
effect rainfall_value: Dry ground has little food and fewer trees. This value has no effect when the input Rainfall has a wire.
effect sim_res: A low value is faster and has less detail. Other values than 0 can move the springs and the other places.
port height: The ground. This is the only wire that the node needs.
port masks: Water, trees and rock from the nodes before. Without a wire the node estimates them. Connect Mask set of the last node before this one: Natural Ways, Mineral Deposits or Plant Cover.
port soil: How deep the soil is. Deep soil gives good fields. Connect Soil of Soil Cover. Do not connect plants.
port rainfall: Rain in a year, in mm. Without a wire the setting Rainfall is used.
port snowfall: Snow in a year, as mm of water. Connect it together with Rainfall.
port temperature: The mean temperature of the year. Without a wire the setting Temperature is used.
port mineral_places: Ore places for mines. Connect Resource Places of Mineral Deposits.
port harbours_and_passes: Harbours, landings and passes, from Natural Ways.
port natural_ways: How easily people can pass, from Natural Ways.
port map: The picture of the value that Show names. Light is little and dark is much.
port water: How easy it is to get fresh water. It is not a map of the lakes.
port food: How many people fields, animals and fish can feed.
port firewood_and_coal: How many people the wood, the peat and the coal can keep warm.
port building_material: Wood, stone and clay for houses.
port land: Flat, dry and safe ground for houses.
port metals_and_salt: How near metals and salt are.
port natural_ways: How easily people can pass here.
port total: The weakest of the five needs sets it. Metals and easy ways add to it.
port people_possible: How many people the ground around a place can feed.
port places: Springs, ore, harbours and passes as points. Connect them to Mineral Places of Settlements.
port masks: All masks from before, and the new ones. Connect it to Mask set of Settlements.
when: Use it to find good places for people, by hand or with Settlements.
not: Do not use Water as a mask of lakes and rivers. Use the outputs of Water Bodies for that.
similar resources.settlements: Uses this map and lets villages grow over the years.
similar life.habitat_layers: Shows where plants can live, not people.
look: The dark places are flat ground near fresh water. High mountains and dry land stay light.
try show: water
try show: food
try values: place
<!-- /guide-page -->

## Settlements

<!-- example: resources.settlements -->
![Settlements example](examples/resources.settlements.png)

*Example (`assets/examples/resources.settlements.terrane`): Villages, fields and forest on an island after 800 years.*
<!-- /example -->

Lets villages and towns begin, grow and trade over the years. Water, food, firewood, building
material and land set the limit. Metals, salt and trade help them grow. History here is much
faster than real history.

**Before a build:** set Simulation resolution to 1024 in the erosion node and in Water Bodies. Then
the preview and the build have the same places. With 0, these nodes can make other ground in the
build, and other villages. Keep places also prevents this.

Places has all villages, towns and ruins as points, in the order of their beginning. A ruin is a
place where nobody lives now. Trade Links says who trades with whom. These lines are not roads:
connect Places and Trade Links to Road Network to get roads.

Settings:

- **Years**: the year of the map. Year 0 shows the first settlers.
- **First places**: number of places in year 0, My places too. 0 sets it from the size of the
  land.
- **Seed**: another seed makes other choices between places that are nearly equal.
- **Growth** (Growth): how fast people increase. 1 is at most 1.5 percent in a year.
- **Smallest distance** (Growth): no new place is nearer than this. 0 sets it from the size of the
  world.
- **Start level** (Level): what people know in year 0: *Gatherers*, *First farmers*, *Bronze*, *Iron*
  or *Early machines*. See the table below.
- **Trade** (Trade): places send food, wood, metals and salt to each other.
- **Outside trade** (Trade): metals and salt that come from beyond the map. 0 brings nothing.
- **Places come from** (Places): *History* or *My places only*. With *My places only* no place begins
  by itself.
- **My places** (Places): places that you put on the map. *Kind* and *People* set how large a place
  is. With the kind *By itself* and no number, it grows and shrinks like the others. With the kind
  *Deleted* no place begins there.
- **Show** (Map): what the Map output shows.
- **Draw as** (Map): *Houses and fields*, or *Dots* with one round mark for each place.
- **Draw towns** (Map): turn it off to get a map with land, forest, fields and mines, but without
  places. Then put Town Layer on it with Color Layers.

| Level | What people need for it | What it gives |
|---|---|---|
| Gatherers | nothing | camps of about 25 people, no fields; each camp uses the ground up to 10 km away |
| First farmers | 150 years as gatherers, and ground for fields | villages with fields |
| Bronze | 300 years of learning, copper and tin | two times the food from the same fields |
| Iron | 600 years of learning, and iron | three times the food |
| Early machines | 2,200 years of learning, iron, coal, 250 people, and a trade link or an easy way | eight times the food; coal comes from far away |

A large place with many links learns up to 1.5 years in one year. So people who start at Iron have
machines after about 1,100 years at the earliest. These times are the speed of a game, not real
history. The number of gatherers comes from real groups: half of 312 groups had less than 0.12 people
on each square kilometer. On a coast more people can live. A small map has only one to three camps.
Without new metal or coal a level is lost after some hundred years.

**The Map output.** With *Settlements* it is a picture of an old land from the air. What you see
depends on the size of the pixels:

| Pixels | What you see |
|---|---|
| up to 6 m | houses, gardens, streets, a square, a church, walls with towers and gates, fields in strips, ruins |
| up to 30 m | the same, but houses are small red-brown points; no small bridges from 12 m |
| larger | each place is a small red-brown sign with a light edge, on ground with fields; no ruins |

Roofs are straw, wood or tile. Fields are yellow, green or brown strips that follow the slope of the
ground. Pale brown and green ground is cut forest. A ruin is darker green ground with the low walls
of its houses; after 100 years only the outline of the place is left. A mine is bare ground with small
heaps. Rivers are darker blue than lakes.

A hamlet has some houses at a path. A village has rows of houses, gardens and a church. A town has
blocks, a square and a wall. A city also has a keep. Only places of 1,000 people or more have a wall,
and only from the level Bronze. Gatherers live in tents around a fire.

The places are drawn larger than they are, so that you can see them. The number of houses is only a
picture too. The output Buildings has the true size of each place.

**Town Layer** has only the places. The rest of the picture is transparent. Turn Draw towns off, then
connect Map to Base and Town Layer to Layers of Color Layers. Put roads or boats below the towns. Now
you can turn each layer on and off, and the history does not start again.

With *Scarcest need* the ground has the color of the need that is weakest there. The color is paler
where no village uses the ground.

| Need | Color |
|---|---|
| Water | blue |
| Food | yellow |
| Firewood and Coal | dark brown |
| Building Material | red-brown |
| Land | gray |

The button **Edit settlements** starts a tool in the view, also in the view from the top. The button is
near the top of the inspector and above the list My places. The key T starts the tool too. You can
also click the ground with the right mouse button: *Add settlement here* puts a place there. On a place,
*Edit settlement* opens its card. The tool shows all places of this year.

- Click free ground to add a place. The bar at the bottom says what a click adds.
- Click a place to see its card. Drag a settlement to move it.
- In the card, choose *Hamlet* (40 people), *Village* (250), *Town* (2,000) or *City* (10,000), or
  type a number of people. The place always has this number, and its mark has a ring.
- A selected place has a ring with two handles. Drag the handle on the ring to change the number of
  people. Drag the handle outside the ring to turn the streets and houses; Ctrl (Cmd on a Mac) gives
  steps of 15 degrees.
- In the card, *Turn* is the same angle as a number, and *New look* draws the place in another way.
  With *Draw as* set to *Dots*, they do nothing.
- *By itself* lets the place grow and shrink. The card also shows how many people the land and the
  trade can feed.
- The arrow keys select the next place in their direction.
- Press Delete to delete the place. A red cross shows that no place begins there. Click the cross,
  and then *Allow settlements here*, to end this.

The caption at the bottom right shows X, Y and the height of the ground under the pointer. X and Y
are the same numbers as in the list My places.

All other places stay where they are. The tool writes them to My places when you change something.
Each change is one step for Undo.

The button **Keep places** writes all places of this year to My places, also ruins. After this,
a change of the ground moves none of them.
You can then change single places. After the kept year, new places come by themselves again.

**My places.** Each row is one place:

| Kind and People | What the place does |
|---|---|
| *By itself*, no number | begins in year 0, then grows and shrinks |
| *Hamlet*, *Village*, *Town* or *City*, no number | always has 40, 250, 2,000 or 10,000 people |
| any kind, with a number | always has this many people |
| *Deleted* | no place begins here by itself, up to half of the smallest distance |

A place with a fixed number never ends. It trades, and it can send people to new places. A notice
says when places have many more people than their land can feed. The picture is correct in this case
too.

With *My places only* there is no history. Years then changes nothing but the age of ruins. A place
*By itself* has the people of the kept year, or 250. Trade Links join all places that people can
reach, first on land, so that Road Network can make roads.

Keep places also holds the places in a build that has other ground than the preview.

An ore place does not last forever. When half of the ore is gone, a mine gives less each year.
People melt old metal and use it again, so a town becomes smaller over 200 to 300 years.

Not in this version: war, illness, tired soil and a climate that changes.

<!-- guide-tips -->
Tips:

- Connect Mask set and Resource Places of Resource Map.
- Move Years to see how the villages grow.
- Connect Places and Trade Links to Road Network to get roads.
<!-- /guide-tips -->

<!-- guide-page -->
how: The first people take the best places. Each village grows until one need is too small. Then some people leave and begin a new village. Trade brings food, wood, metals and salt, so some villages can become towns. Water cannot come by trade.
effect years: Year 0 shows the first settlers. Later years show more and larger places. Some places can become ruins.
effect first_places: A high value starts with more villages. My places count too. 0 sets the number from the size of the land.
effect seed: Another seed changes the choice between places that are nearly equal. Very good places stay in use.
effect growth: A high value fills the land sooner. A low value keeps the villages small for a longer time. With 0 no village grows.
effect distance: A high value gives fewer places that are far from each other. A low value allows many places. 0 sets it from the size of the world.
effect start_level: Gatherers live in a few camps without fields. Each higher level gets more food from the same fields. Early machines need coal and iron.
effect trade: Without trade each place lives only from its own ground. Fewer places become towns.
effect outside: A high value brings more metals and salt from beyond the map. With 0 people have only the ore of this map.
effect come_from: With History places begin, grow and end by themselves. With My places only you see just the places that you put on the map.
effect my_places: Each row is a place. A place with a number of people always keeps it. A deleted place stays empty.
effect show: Settlements shows villages, fields and forest. Scarcest need shows for each place which need is the weakest.
effect draw_as: Houses and fields draws each village as from the air. Dots draws one round mark for each place.
effect draw_towns: Off shows the land and the fields without places. Town Layer always has the places.
port height: The ground. Use the same ground as for Resource Map.
port masks: Water, plants, ore and good land from the nodes before. Connect Mask set of Resource Map. With other masks the node estimates the resources.
port mineral_places: Ore places for mines. Connect Resource Places of Resource Map.
port area: Where people can live. White is yes and black is no. Connect Paint Mask to draw this area. Do not connect Land of Resource Map, because Mask set has it already.
port map: A picture of the villages, the fields and the forest.
port places: Villages, towns and ruins as points, with the number of people. Connect them to Towns of Road Network.
port buildings: Ground with houses, in true size.
port fields: Ground with fields.
port forest_left: Share of the forest that is still there.
port trade_links: Lines between places that trade. They are not roads. Connect them to Trade Links of Road Network.
port people_per_km2: People on each square kilometer.
port masks: All masks from before, and the new ones.
port town_layer: Only the villages and towns. The rest is transparent. Connect it to Layers of Color Layers.
when: Use it after Resource Map to fill your map with villages and towns.
not: Do not use it for real history. The years here go much faster than in real history.
similar resources.resource_map: Shows where people can live, but places no village.
similar route.road_network: Makes the roads between the places.
look: The villages are on good ground near fresh water. Large places are far from each other, with small ones between them.
try years: 0
try years: 1500
try show: need
<!-- /guide-page -->
