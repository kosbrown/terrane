# Pack life (N15)

Rock fragments on the ground, plant cover, and tools for mask sets.

**Where it runs.** All nodes run on the CPU. Results do not depend on the thread count or on
the tiling: a tile of a region gives the same result as the same part of the whole region.

| Node | Type id | Locality | Inputs | Outputs |
|---|---|---|---|---|
| Fragment Scatter | `life.fragment_scatter` | Halo | height, density (optional), masks (optional) | height, debris, debris_depth, color, points, masks |
| Rock Scatter | `life.rock_scatter` | Halo | as Fragment Scatter | as Fragment Scatter |
| Plant Cover | `life.plant_cover` | Halo | height, wetness, fresh water, snow, sand, dead zone, masks (all but height optional) | density, biome, canopy_height, color, points, masks, species_0..7 |
| Habitat Layers | `life.habitat_layers` | Halo | as Plant Cover | layer_0..3, points, density, masks |
| Mask Set Merge | `life.mask_collector` | Pointwise | up to six mask sets | masks |
| Mask Set Split | `life.mask_split` | Pointwise | masks | one output per standard key, depth, selected |

**Points.** The points of a node are the same for every view and every tile. They are placed
on the whole world from a coarse copy of the inputs. A world can hold at most about one
million scatter cells (world area divided by the spacing squared). For a larger world, or a
smaller spacing, the points output is empty and the node shows a notice. Example: a 4 km
world needs a spacing of at least 4 m.

**Masks.** Every node with a masks input passes the set through and adds its own masks. Masks
with the same key take the larger value. Depths (keys that end in `_depth`) are added.
Plant Cover and Habitat Layers only pass on snow, sand and water in Mask set. Connect them to their own
inputs to remove plants.

## Fragment Scatter

<!-- example: life.fragment_scatter -->
![Fragment Scatter example](examples/life.fragment_scatter.png)

*Example (`assets/examples/life.fragment_scatter.terrane`): Boulders and blocks on the steep ground of a small mesa.*
<!-- /example -->

Scatters rock fragments (debris) over the ground. Fragments roll downhill and then lie on the
ground as round boulders, boxy blocks or flat slabs.

How it works:

1. Possible places are spread evenly, never closer than the **Spacing**. A place gets a
   fragment with a chance of **Amount** x the **Distribution** x the density input.
2. Each fragment rolls downhill while the ground is steeper than the **Friction angle**, for
   at most the **Roll distance**. So fragments that start on a cliff pile up at its foot.
3. Each fragment is a rounded or boxy solid of its own size and turn. It lies on the slope and
   sinks into the ground by **Embed**. Where fragments overlap, the highest one shows. The
   order of the fragments does not matter.

Settings:

- **Spacing**: smallest distance between two fragments (default 6 m).
- **Amount**: share of the places that get a fragment (0..1, default 0.6).
- **Size**: typical width of a fragment (default 3 m).
- **Size variation**: how much sizes differ (0..1, default 0.5).
- **Type**: Boulders (round), Blocks (boxy), Slabs (flat), or Mixed (default).
- **Height**: height of a fragment as a part of its width (default 0.6).
- **Distribution**: where fragments start: Even, Steep ground (default), Flat ground, or
  Hollows and channels.
- **Friction angle**: fragments roll until the ground is less steep than this (default 34°).
- **Roll distance**: how far a fragment may roll (default 25 m; 0 means no rolling).
- **Embed**: how deep fragments sink into the ground (0..1 of their height, default 0.3).
- **Colour dark**, **Colour light**: each fragment takes a colour between these two.
- **Seed**: picks another random layout.

Outputs:

- **height**: the ground with the fragments on it. It is never lower than the input.
- **debris**: 1 where a fragment lies, 0 elsewhere (fixed mask key `debris`).
- **debris_depth**: how far the fragments stand above the ground, in metres (key
  `debris_depth`).
- **color**: the fragment colour, with alpha = debris.
- **points**: one point per fragment: position, ground height, size (scale), turn (yaw in
  degrees), type (class 0 boulder, 1 block, 2 slab) and colour.
- **masks**: the input masks plus `debris` and `debris_depth`.

Limits:

- Rolling and the start chance read a coarse copy of the height (its pixel is the pixel of the
  view, at most 1/4096 of the world). The fragments sit on the fine height.
- When even the largest fragment is smaller than a pixel, the node draws the expected average
  instead of single fragments: debris is the expected share of covered ground, and the height
  rises by the average fragment volume per area. Zoom in to see single fragments.
- Speed: about 0.3-1 µs per pixel with single fragments (more with many small fragments), plus
  the points of the whole world (see Points above).

<!-- guide-tips -->
Tips:

- Connect a mask to Density to put fragments in one area only.
- Type sets the shape of the fragments.
- Connect Points to an Output to export the fragment positions.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node puts single pieces of rock on the ground. Each piece starts at a place that Distribution selects. Then it rolls down while the ground is steep. At the end it lies on the slope and goes a little into the ground.
effect spacing: A higher value gives fewer pieces that stand farther apart. A low value gives many pieces. In the example, 3 m gave about four times more pieces than 6 m.
effect amount: A higher value gives more pieces. With 0 there are none. Near 1 the number changes only a little.
effect size: A higher value makes larger and higher pieces. The number stays the same. Large pieces can cover all of the slope.
effect size_variation: With 0 all pieces have the same size. With 1 there are very small pieces and pieces of two times the size.
effect type: Boulders are round. Blocks have flat sides and are the highest. Slabs are thin and lie flat. Mixed uses all three.
effect flatness: A higher value makes higher pieces with the same width. A low value makes flat pieces.
effect distribution: Even puts pieces everywhere. Steep ground puts them on slopes. Flat ground puts them on level land. Hollows and channels puts them in low places.
effect friction: A low value lets the pieces roll farther, so they lie below the slope. A high value keeps them on the slope where they start.
effect roll: The longest way that a piece can roll. With 0 the pieces stay where they start. A larger value than the slope needs changes almost nothing.
effect embed: A higher value puts the pieces deeper into the ground, so they look lower. With 0 they lie on the ground.
effect color_a: The color of the darkest pieces. It changes only the Colour output.
effect color_b: The color of the lightest pieces. It changes only the Colour output.
effect seed: Puts the pieces at other places. The number stays about the same.
port height: The ground for the pieces.
port density: Pieces start only where the mask is white. Gray ground gets fewer pieces. Pieces can roll out of the white area.
port masks: A mask set from an earlier node. The node adds the rock masks to them.
port height: The ground with the pieces on it.
port debris: White where a piece lies. Use it to color the pieces. In a far view it is a soft gray.
port debris_depth: How high the pieces stand above the ground, in metres.
port color: The color of the pieces. It is transparent where there is no piece.
port points: One point for each piece, with its size and direction. Connect it to Output to write a file.
port masks: The mask set with the pieces and their depth.
when: Use it for blocks below a cliff, stones on a plain or slabs on a slope. Use Density to put them in one area.
not: Do not use it first for usual rocks below cliffs. Rock Scatter is easier. Do not look for the pieces in a far view. A piece smaller than one pixel only lifts the ground a little.
similar life.rock_scatter: Has fewer settings and two ready set-ups.
similar surface.rock_joints: Breaks the ground itself into blocks.
look: Go closer. Pieces of different shapes lie on the steep ground.
try size: 30
try distribution: even
<!-- /guide-page -->

## Rock Scatter

<!-- example: life.rock_scatter -->
![Rock Scatter example](examples/life.rock_scatter.png)

*Example (`assets/examples/life.rock_scatter.terrane`): Rocks at the foot of a small mesa's cliffs; drawn as points over the hillshade.*
<!-- /example -->

A ready-made setting of Fragment Scatter with fewer controls.

- **Setting**: Talus (default): blocks and boulders start on steep ground and roll a long way
  (40 m, friction angle 33°), so they pile up at the foot of slopes and cliffs. Channel:
  rounded boulders start in hollows and stream beds and roll a short way (15 m, 12°).
- **Spacing** (default 8 m), **Amount** (0.7), **Size** (4 m), **Size variation** (0.6),
  **Embed** (0.25), **Colour dark**, **Colour light**, **Seed**: as in Fragment Scatter.

Outputs and limits as Fragment Scatter.

<!-- guide-tips -->
Tips:

- Use it on talus slopes and in stream beds.
- Connect a mask to Density to put rocks in one area only.
- Use Fragment Scatter when you need more settings.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node puts single rocks on the ground. In the Talus setting they start on steep ground and roll down to its foot. In the Channel setting they start in low lines, where streams can run. It is a simple form of Fragment Scatter.
effect setting: Talus puts rocks on steep ground and at its foot. Channel puts flat, round rocks in hollows and none on very steep ground.
effect spacing: A higher value gives fewer rocks that stand farther apart. A low value gives many rocks. In the example, 3 m gave about seven times more rocks than 8 m.
effect amount: A higher value gives more rocks. With 0 there are none.
effect size: A higher value makes larger and higher rocks. The number of rocks stays the same. Large rocks can cover all of the slope.
effect size_variation: With 0 all rocks have the same size. With 1 there are very small rocks and rocks of two times the size.
effect embed: A higher value puts the rocks deeper into the ground, so they look lower. With 0 they lie on the ground.
effect color_a: The color of the darkest rocks. It changes only the Colour output.
effect color_b: The color of the lightest rocks. It changes only the Colour output.
effect seed: Puts the rocks at other places. The number stays about the same.
port height: The ground for the rocks.
port density: Rocks start only where the mask is white. Gray ground gets fewer rocks. Rocks can roll out of the white area.
port masks: A mask set from an earlier node. The node adds the rock masks to them.
port height: The ground with the rocks on it.
port debris: White where a rock lies. Use it to color the rocks. In a far view it is a soft gray.
port debris_depth: How high the rocks stand above the ground, in metres.
port color: The color of the rocks. It is transparent where there is no rock.
port points: One point for each rock, with its size and direction. Connect it to Output to write a file.
port masks: The mask set with the rocks and their depth.
when: Use it below cliffs, and in stream beds. Use it near the end, after erosion.
not: Do not use it for a smooth slope of small stones. Talus Apron makes that. Do not look for the rocks in a far view. A rock smaller than one pixel only lifts the ground a little.
similar life.fragment_scatter: Has more settings, for example the shape and the rolling.
similar rock.rock_masses: Puts very large rocks with flat sides on the ground.
similar erosion.talus_apron: Makes a smooth slope of loose rock below cliffs.
look: Go closer. Single rocks lie on the steep ground and at its foot.
try size: 30
try setting: channel
<!-- /guide-page -->

## Plant Cover

<!-- example: life.plant_cover -->
![Plant Cover example](examples/life.plant_cover.png)

*Example (`assets/examples/life.plant_cover.terrane`): Temperate forest, shrubs and grass by height, slope and moisture.*
<!-- /example -->

Covers the ground with the plants of a biome.

How it works:

1. **Temperature** falls with height: sea-level temperature of the biome + **Warmth**, minus
   the **Lapse rate** per kilometre above sea level.
2. **Moisture** is **Rainfall**, plus **Wetness effect** x (wetness - 0.5), plus **Water
   effect** x nearness to fresh water. Wetness is the wetness input, or, if none is wired,
   flat ground (blurred over the **Wetness scale**). Nearness to water is the fresh water input
   blurred over the **Water reach**.
3. Each species grows best at one temperature and one moisture and less further away. It does
   not grow on ground steeper than its largest slope. Ground below sea level is bare.
4. Water, snow, sand and the dead zone remove plants where they are 1.
5. Species sit in layers: trees, shrubs, ground plants. Where the plants of one layer would
   add up to more than full cover, they thin out. Taller layers shade the layers below them
   (**Shade**).
6. Plant points are spread evenly, never closer than the **Spacing**. Each point gets a
   species by the species densities there. Plants are smaller where the stand is crowded.

Biomes (the species, from tall to low):

| Biome | Sea-level temperature | Species |
|---|---|---|
| Temperate | 13 °C | oak, beech, pine; hazel, heather; fern, grass, moss |
| Boreal | 4 °C | spruce, fir, birch, larch; willow; blueberry, moss, lichen |
| Tropical | 27 °C, wetter | broadleaf, palm, cloud_forest; bamboo, shrub; fern, grass |
| Arid | 24 °C, drier | acacia, date_palm; saltbush, cactus, scrub; bunchgrass |
| Alpine | 8 °C | stone_pine, larch; dwarf_pine, juniper; dwarf_willow, sedge, cushion, lichen |
| Mediterranean | 17 °C, drier | holm_oak, cypress, aleppo_pine, olive; maquis, lavender; dry_grass |

Settings: **Biome**, **Warmth** (°C, default 0), **Lapse rate** (default 6.5 °C per km),
**Rainfall** (0..1, default 0.5), **Wetness effect** (0.4), **Water effect** (0.5),
**Wetness scale** (30 m), **Water reach** (60 m), **Amount** (overall density, 0.85),
**Shade** (0.6), **Spacing** (8 m), **Seed**.

Outputs:

- **density**: total plant cover (0..1).
- **biome**: the number of the species with the most cover (1 = first species of the biome),
  0 for bare ground (less than 5 % cover).
- **canopy_height**: height of the plant tops above the ground, in metres. Each plant is a
  dome of its height. When crowns are smaller than a pixel, this is the average height
  (density x height x 0.6).
- **color**: the mixed colour of the species, with alpha = cover.
- **points**: one point per plant: position, ground height, plant height (scale), turn (yaw in
  degrees), species number (class) and species colour.
- **masks**: the input masks plus `vegetation` (total), `trees` (the tallest layer) and
  `user.species.<name>` for each species.
- **species_0** ... **species_7**: the density of each species of the biome, in the order of
  the table above (0 when the biome has fewer species).

Limits: the climate model is simple and local (no rain shadow, no sun exposure). Points and
crowns read coarse copies of the inputs. Speed: about 0.5 µs per pixel plus the crowns and the
points.

<!-- guide-tips -->
Tips:

- Connect the final height.
- Connect Fresh water of Water Bodies to Fresh water.
- Set Biome to the climate that you want.
- Connect Points to an Output to export the plants.
<!-- /guide-tips -->

<!-- guide-page -->
how: High ground is cold and flat ground is wet. Each plant has a best temperature and a best wetness. It grows where the ground is near these values and not too steep. Trees give shade, so fewer small plants grow under them. No plants grow below sea level.
effect biome: Changes the plants and the climate. Boreal is dark green, with pale plants on high ground. Arid is yellow-brown and has low plants. Tropical has the tallest trees. Alpine leaves most low ground thin.
effect warmth: A higher value moves the plants up the mountain. The low ground becomes too hot and loses plants. A lower value fills the low ground and makes the tops bare. 6 degrees is already a large change.
effect lapse: A higher value makes high ground colder, so the tops lose plants. With 0, the height does not change the temperature. The low ground stays almost the same.
effect rainfall: The plants cover most ground at a middle value. A low value gives thin, low plants. A very high value also removes plants, because the ground becomes too wet for them.
effect wet_gain: A higher value makes a larger difference between wet and dry ground. In a dry climate, wet ground gets more plants. In a wet climate, it becomes too wet and loses plants.
effect water_gain: Only when Fresh water has a wire. A higher value makes the ground near lakes and rivers wetter. In a dry climate, green areas grow along the water. In a wet climate the change is small.
effect wet_scale: Only when Wetness has no wire. A low value shows each small flat place. A high value makes the plant pattern smoother. In a far view the change is very small.
effect water_reach: Only when Fresh water has a wire. A higher value makes the green area along the water wider.
effect amount: A higher value gives more plants. A low value makes the cover thin and lets more ground show.
effect shade: A higher value removes small plants under the trees, and the color becomes darker. With 0, more shrubs and grass grow. The trees do not change.
effect spacing: Changes only the plant points and the crowns in a near view. Half the value gives four times more points. The color and the masks stay the same. A small value in a large world gives no points. Then the node shows a notice.
effect seed: Puts the plant points at other places. The number of points stays about the same. The color and the masks do not change.
port height: The ground where the plants grow. Use the final height.
port wetness: White is wet ground. Without a wire, flat ground is wet. Do not connect Water of Water Bodies. Use the input Fresh water for that.
port water: White where rivers and lakes are. No plants grow in the water. The ground near it becomes wetter. Connect Fresh water of Water Bodies.
port snow: White where snow lies. No plants grow there.
port sand: White where sand lies. No plants grow there.
port dead_zone: White where nothing must grow. Connect Paint Mask to draw this area.
port masks: A mask set from an earlier node. The node only adds its plant masks to them. Snow in this set does not remove plants. Use the Snow input for that.
port density: White where plants cover all of the ground. Use it as the mask for Colour in Color Layers.
port biome: The number of the plant that covers most ground. 0 is bare ground.
port canopy_height: The height of the plants above the ground, in metres. In a far view it is an average.
port color: The mixed color of the plants. It is transparent where nothing grows.
port points: One point for each plant, with its size and its kind. Connect it to Output to write a file.
port masks: The mask set with all plants, the trees, and one mask for each plant.
port species_0: Where the first plant of the biome grows. In Temperate it is oak.
port species_1: Where the second plant grows. In Temperate it is beech.
port species_2: Where the third plant grows. In Temperate it is pine.
port species_3: Where the fourth plant grows. In Temperate it is hazel.
port species_4: Where the fifth plant grows. In Temperate it is heather.
port species_5: Where the sixth plant grows. In Temperate it is fern.
port species_6: Where the seventh plant grows. In Temperate it is grass. In Arid it is black.
port species_7: Where the eighth plant grows. In Temperate it is moss. In Tropical, Arid and Mediterranean it is black.
when: Use it near the end, after erosion, water and snow. Use it to give the terrain plant colors. Use it to write plant points for a game engine.
not: Do not use it when you want to set each plant yourself. Habitat Layers does that. Do not connect the height before erosion, because the plants then stand at wrong places.
similar life.habitat_layers: Uses your own table of plants and gives one mask for each plant layer.
similar color.palette_map: Its Natural mode also paints green ground, but it makes no plants and no points.
look: The low and gentle ground is green. The tops and the steep walls have other plants or none.
try biome: arid
try warmth: 4
try amount: 0.3
<!-- /guide-page -->

## Habitat Layers

<!-- example: life.habitat_layers -->
![Habitat Layers example](examples/life.habitat_layers.png)

*Example (`assets/examples/life.habitat_layers.terrane`): Tree, shrub and grass layers (the built-in table); shown is the tree layer.*
<!-- /example -->

The same plant engine with your own species table.

- **Species** (table, up to 16 rows, at most 4 per layer): **Name** (mask key
  `user.species.<name>`, letters a-z, digits, `_` and `-`), **Layer** (0 tallest .. 3),
  **Best temperature**, **Temperature range**, **Best moisture**, **Moisture range**,
  **Largest slope**, **Height**, **Colour**, **Weight**. An empty table uses tree, shrub and
  grass.
- **Sea-level temperature** (default 12 °C), and the climate settings of Plant Cover.
- **Dead zone weight**, **Water weight**, **Sand weight**, **Snow weight** (0..1): how
  strongly each input removes plants. 1 removes them fully where the input is 1; 0 ignores
  the input.
- **Amount**, **Shade**, **Spacing**, **Seed**: as in Plant Cover.

Outputs: **layer_0** ... **layer_3** (the cover of each layer), **points**, **density**, and
**masks** (the input masks plus `vegetation`, `trees`, `user.layer.<k>` for each used layer
and `user.species.<name>`).

<!-- guide-tips -->
Tips:

- Fill the Species table with your own plants.
- Connect the Snow, Sand and Fresh water masks to remove plants there.
- Connect Points to an Output to export the plants.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node uses the same rules as Plant Cover: temperature, wetness and slope. You write the plants in a table. Each plant is in a layer, and a taller layer gives shade to the layers below it. An empty table gives trees, shrubs and grass.
effect species: Your own plants, up to four in each of four layers. Each row sets a name, a layer, the best climate, the largest slope, a height and a color. Layer 0 in the table is the tallest and goes to the Layer 1 output. A layer without a plant is black. Use a name only once, with small letters.
effect temp_sea: The temperature at sea level. With 0 the trees almost disappear from the high ground and the cover becomes thin. With 20 the low ground loses most plants and they stay on the mountain. Near 30 almost nothing grows with the usual table.
effect lapse: A higher value makes high ground colder, so the tops lose plants. With 0, the height does not change the temperature.
effect rainfall: The usual trees grow best at a middle value. A low or a very high value removes most trees. The grass changes less.
effect wet_gain: A higher value makes a larger difference between wet and dry ground. With the usual table and Rainfall, 1 makes flat ground too wet and removes most trees there.
effect water_gain: Only when Fresh water has a wire. A higher value makes the ground near the water wetter. The change is only in a line along the shore.
effect wet_scale: Only when Wetness has no wire. A high value makes the plant pattern smoother. A low value shows each small flat place.
effect water_reach: Only when Fresh water has a wire. A higher value makes the wet area along the water wider.
effect dead_zone_weight: Only when Dead zone has a wire. 1 removes all plants in the white area. 0.5 leaves a thinner cover. 0 ignores the input.
effect water_weight: Only when Fresh water has a wire. 1 removes all plants from the water. 0 lets plants grow in the water, for example reeds.
effect sand_weight: Only when Sand has a wire. 1 removes all plants from the sand. The default leaves a thin cover. 0 ignores the sand.
effect snow_weight: Only when Snow has a wire. 1 removes all plants from the snow. 0.5 leaves a thinner cover. 0 ignores the snow.
effect amount: A higher value gives more plants in all layers. A low value makes the cover thin.
effect shade: A higher value removes shrubs and grass under the trees. With 0 they grow under the trees too. The tallest layer does not change.
effect spacing: Changes only the plant points. Half the value gives four times more points. The masks stay the same. A small value in a large world gives no points. Then the node shows a notice.
effect seed: Puts the plant points at other places. The masks do not change.
port height: The ground where the plants grow. Use the final height.
port wetness: White is wet ground. Without a wire, flat ground is wet.
port water: White where rivers and lakes are. Water weight sets how many plants grow there.
port snow: White where snow lies. Snow weight sets how many plants grow there.
port sand: White where sand lies. Sand weight sets how many plants grow there.
port dead_zone: White where nothing must grow. Dead zone weight sets how strong this is.
port masks: A mask set from an earlier node. The node only adds its plant masks to them. They do not remove plants.
port layer_0: Where the tallest plants grow. With the usual table these are the trees.
port layer_1: Where the plants of the second layer grow. With the usual table these are the shrubs.
port layer_2: Where the plants of the third layer grow. With the usual table this is the grass.
port layer_3: Where the plants of the fourth layer grow. It is black with the usual table.
port points: One point for each plant, with its size and its kind. Connect it to Output to write a file.
port density: White where plants of any layer cover all of the ground.
port masks: The mask set with all plants, and one mask for each layer and each plant.
when: Use it when you know which plants you want. Use it to put separate trees, shrubs and grass on the ground in a game engine.
not: Do not use it when you want only a quick green color. Plant Cover has ready plants and a color output. This node has no color output.
similar life.plant_cover: Has six ready sets of plants and also gives a color.
similar datamaps.soil_cover: Shows where soil lies, without plants.
look: Trees stand on the low and gentle ground. Shrubs and grass go higher and stand on steeper ground.
try temp_sea: 0
try amount: 0.3
<!-- /guide-page -->

## Mask Set Merge

<!-- example: life.mask_collector -->
![Mask Set Merge example](examples/life.mask_collector.png)

*Example (`assets/examples/life.mask_collector.terrane`): Collects the snow and water masks into one set; each key gets its own colour.*
<!-- /example -->

Merges up to six mask sets into one. For each key, masks take the largest value and depths
(keys that end in `_depth`, or open keys whose last part is `depth`) are added. The order of
the inputs does not matter. No settings.

<!-- guide-tips -->
Tips:

- Connect the Mask set outputs of several nodes.
- Connect the result to Mask Set Split, or to the Mask set input of the next node.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node takes up to six mask sets and gives one set. When two sets have a mask with the same name, the whiter value wins. Depths with the same name are added. The order of the inputs does not matter. It has no settings.
port masks: The first mask set, for example Mask set of Snow Cover.
port masks_2: The second mask set, for example Mask set of Water Bodies.
port masks_3: The third mask set. Leave it open when you do not need it.
port masks_4: The fourth mask set. Leave it open when you do not need it.
port masks_5: The fifth mask set. Leave it open when you do not need it.
port masks_6: The sixth mask set. Leave it open when you do not need it.
port masks: All masks in one wire. Connect it to Mask Set Split, or to the Mask set input of the next node.
when: Use it when masks come from two or more nodes and you want one wire. Use it to join the snow of two Snow Cover nodes.
not: Do not use it for one mask set. Do not use it when the nodes follow each other in one line. The Mask set input of the next node does the same.
similar life.mask_split: Does the opposite: it takes single masks out of a set.
similar color.color_layers: Puts colors together with a mask for each color.
look: The one wire has the snow and the water. Mask Set Split after it gives both masks.
<!-- /guide-page -->

## Mask Set Split

<!-- example: life.mask_split -->
![Mask Set Split example](examples/life.mask_split.png)

*Example (`assets/examples/life.mask_split.terrane`): Takes the snow mask out of the mask set of Snow Cover.*
<!-- /example -->

Takes the masks out of a mask set: one output per standard key (snow, snow_depth, water,
water_depth, fresh_water, salt_water, sea, sand, sand_depth, ice, ice_depth, debris, debris_depth, trees,
vegetation, wear, deposit, flow), **depth** (the sum of all depths in the set), and
**selected** (the key named in **Key**, for example `user.species.oak`). A key that is not in
the set gives 0.

<!-- guide-tips -->
Tips:

- Connect a Mask set output, for example of Water Bodies.
- Use each output as a usual mask.
- Set Key to take out one more mask by its name.
<!-- /guide-tips -->

<!-- guide-page -->
how: A mask set is one wire with many masks. Each mask has a name. The node gives each usual mask its own output. A mask that is not in the set is black, and its depth is 0.
effect key: Selects the mask for the Selected output. The other outputs do not change. An empty field makes Selected black. Write a usual name, such as snow, or a name that starts with user. For example, write user.species.oak. Another word stops the node with an error.
port masks: The mask set. Many nodes have an output with the name Mask set, for example Snow Cover, Water Bodies and Plant Cover.
port snow: White where snow lies.
port snow_depth: The depth of the snow, in metres.
port water: White where water is: sea, lakes and streams.
port water_depth: The depth of the water, in metres.
port fresh_water: White on lakes and streams, but not on the sea. Connect it to Fresh water of Plant Cover.
port salt_water: White on the sea and on salt lakes. Connect it to Salt water of Palette Map.
port sea: White on the sea.
port sand: White where sand lies.
port sand_depth: The depth of the sand, in metres.
port ice: White where ice lies.
port ice_depth: The depth of the ice, in metres.
port debris: White where loose rock lies.
port debris_depth: The depth of the loose rock, in metres.
port trees: White where many trees grow.
port vegetation: White where many plants of any kind grow.
port wear: How much rock the water took away, in metres.
port deposit: How much loose material the water put down, in metres.
port flow: High where much water flows.
port depth: All depths in the set added together, in metres. For example, snow and water.
port selected: The mask with the name that you write in Key.
when: Use it to get one mask from a node that gives only a set. Use it to get one plant from Plant Cover by its name.
not: Do not use it when the first node has the mask as its own output. Connect that output directly.
similar life.mask_collector: Does the opposite: it puts mask sets together.
similar basic.band_select: Makes a new mask from the height or the slope.
look: The Snow output is white where the snow lies. An output without a mask in the set is all black.
try key: snow
<!-- /guide-page -->
