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
| Mask Collector | `life.mask_collector` | Pointwise | up to six mask sets | masks |
| Mask Split | `life.mask_split` | Pointwise | masks | one output per standard key, depth, selected |

**Points.** The points of a node are the same for every view and every tile. They are placed
on the whole world from a coarse copy of the inputs. A world can hold at most about one
million scatter cells (world area divided by the spacing squared). For a larger world, or a
smaller spacing, the points output is empty and the node shows a notice. Example: a 4 km
world needs a spacing of at least 4 m.

**Masks.** Every node with a masks input passes the set through and adds its own masks. Masks
with the same key take the larger value. Depths (keys that end in `_depth`) are added.
Plant Cover and Habitat Layers only pass on snow, sand and water in Masks. Connect them to their own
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

## Mask Collector

<!-- example: life.mask_collector -->
![Mask Collector example](examples/life.mask_collector.png)

*Example (`assets/examples/life.mask_collector.terrane`): Collects the snow and water masks into one set; each key gets its own colour.*
<!-- /example -->

Merges up to six mask sets into one. For each key, masks take the largest value and depths
(keys that end in `_depth`, or open keys whose last part is `depth`) are added. The order of
the inputs does not matter. No settings.

<!-- guide-tips -->
Tips:

- Connect the Masks outputs of several nodes.
- Connect the result to Mask Split, or to the Masks input of the next node.
<!-- /guide-tips -->

## Mask Split

<!-- example: life.mask_split -->
![Mask Split example](examples/life.mask_split.png)

*Example (`assets/examples/life.mask_split.terrane`): Takes the snow mask out of the mask set of Snow Cover.*
<!-- /example -->

Takes the masks out of a mask set: one output per standard key (snow, snow_depth, water,
water_depth, fresh_water, sea, sand, sand_depth, ice, ice_depth, debris, debris_depth, trees,
vegetation, wear, deposit, flow), **depth** (the sum of all depths in the set), and
**selected** (the key named in **Key**, for example `user.species.oak`). A key that is not in
the set gives 0.

<!-- guide-tips -->
Tips:

- Connect a Masks output, for example of Water Bodies.
- Use each output as a usual mask.
- Set Key to take out one more mask by its name.
<!-- /guide-tips -->
