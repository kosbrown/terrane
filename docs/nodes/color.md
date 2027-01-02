# Pack color (N17)

Nodes that turn maps into color: a value-to-color ramp with a natural terrain mode, a lookup
from two maps, a layer stack with blend modes, colors taken from a photo, water tint and lava
tint. All nodes run on the CPU; the CPU result is the reference. Colors are linear RGB with straight
alpha.

**Auto ranges.** Palette Map, Lookup Map and Photo Gradient can find their value range on their
own (Range = Auto). They read the lowest and highest value of the **whole world** at the context
resolution (not of the tile being computed), so every tile of a large build uses the same range
and there are no seams. A build at a different resolution can shift the range a little.

**Palettes.** The Palette setting lists the built-in library (curated and generated palettes).
Palettes you add to a document are not yet visible to the nodes: pick the built-in palette, or
copy the colours into the node's own Colors. The Make palette actions save colours to the
document's library.

Speeds are for one CPU core, 1024 x 1024 pixels of 16 m, measured on the 4-core development
machine (`cargo test -p terrane-pack-color --test speed -- --ignored --nocapture`, the dev
profile the tests use; a release build is faster). The guideline (plan 2.3, rule 11) is 100 ns
per pixel per core for point-by-point nodes.

| Node | Type id | Locality | Speed (test build) | Notes |
|---|---|---|---|---|
| Palette Map | `color.palette_map` | Halo (1 px in Natural mode) | 16 ns/px Gradient, 91 ns/px Natural | action Make palette |
| Lookup Map | `color.lookup_map` | Pointwise | 18 ns/px | |
| Color Layers | `color.color_layers` | Pointwise, maskable | 23 ns/px with 2 layers, 208 ns/px with 16 | about 12 ns/px per layer |
| Photo Gradient | `color.photo_gradient` | Pointwise | 17 ns/px plus the colour extraction per tile | actions Make palette, Make lookup |
| Water Tint | `color.water_tint` | Pointwise, maskable | 26 ns/px (80 % water) | |
| Lava Tint | `color.lava_tint` | Pointwise, maskable | about 550 ns/px on lava, 22 ns/px with Cracks 0 | slower than the guideline; pixels without lava are nearly free |

Color Layers is slower than the guideline with many layers: each layer costs about 12 ns per
pixel. Photo Gradient takes its colours again for every tile (at most 16,384 pixels, 24
rounds of clustering, a few milliseconds).

## Palette Map

<!-- example: color.palette_map -->
![Palette Map example](examples/color.palette_map.png)

*Example (`assets/examples/color.palette_map.terrane`): Natural colours from height, slope and water flow.*
<!-- /example -->

Turns values into colours. Connect a height (or any map) to Value.

- **Mode**: Gradient colours each value along one ramp. Natural mode paints rock, scree, soil,
  low and dense plants, sediment, sand and snow from height, slope and flow.
- **Palette**: a palette from the library. Gradient mode uses its ramp, Natural mode its swatch
  roles. None uses Colors (Gradient mode) or a temperate forest palette (Natural mode).
- **Colors**, **Reverse** (Gradient mode): the ramp used without a palette, and running it from
  high to low.
- **Range**, **Low**, **High**: which values reach the ends of the ramp. Auto uses the lowest and
  highest value of the whole world, World heights uses the world's height range, Manual uses
  Low and High. Land heights (Palette Map only) starts at the sea level and spreads the colours
  over the heights that the land has: half of the inland ground is in the lower half of the ramp,
  and 88 % of it is below 78 % of the ramp. So a high plain stays green and the snow stays on the
  peaks. The range is at least 500 m high; a low land then has no snow.
- Natural mode settings (the range sets what "low" and "high" mean):
  - **Snow Line**, **Tree Line**, **Beach**: parts of the range (0 bottom, 1 top). Snow lies
    above the snow line, plants below the tree line, sand below the beach line.
  - **Rock Slope**: bare rock on slopes steeper than this; scree starts 14 degrees below it.
  - **Stream Strength**: how strongly the Flow input paints sediment.
  - **Softness**: width of the blends between classes.
  - **Ramp**: how much lighter each class gets from low to high ground.
- Input **Flow** (optional, a mask such as the `flow` output of Hydraulic Erosion): where water
  runs. Without it there is no sediment.
- Inputs **Salt water** and **Fresh water** (optional masks, from Water Bodies): water in its own
  color over the ramp or the natural colors. The settings **Salt water** and **Fresh water** hold the
  two colors.
- Input **Water depth** (optional, metres): the water is lighter than its color in shallow water and
  darker in deep water, darkest from **Full depth** metres. The scale is logarithmic.
- Action **Make palette**: saves the colours in use as a new palette (the ramp, or the eight
  role swatches in Natural mode).

How it is computed: the ramp is baked into a table of 1,024 colours (Oklab interpolation); the
table matches the exact gradient within 1/1024 (cells with a stop, a clamp or a strong bend are
computed exactly). Natural mode gives each class a weight from smooth steps of altitude and
slope (Horn gradient), in a fixed order (snow, rock, sand, sediment, scree, dense plants, low
plants, soil), and mixes the role colours in Oklab. Details: `crates/packs/terrane-pack-color/src/natural.rs`.

<!-- guide-tips -->
Tips:

- Connect the final height to Value, and Flow of Hydraulic Erosion to Flow to color the stream beds.
- Set Mode to Natural mode to color rock, grass, snow and sediment.
- Connect Salt water and Fresh water of Water Bodies to give the sea and the lakes their own colors.
- Connect Color to Water Tint, then to an Output.
<!-- /guide-tips -->

<!-- guide-page -->
how: Gradient mode gives each value one color from a row of colors, from low to high. Natural mode looks at the height and the slope. It paints sand, plants, soil, loose stones, rock and snow where they fit. Below, "the range" goes from the lowest value to the highest value that Range sets.
effect mode: Gradient shows one row of colors from low to high. A new node goes from black to white. Natural mode paints the ground: sand low, plants above it, then soil and snow, and rock on steep ground.
effect palette: Gives other colors to all of the terrain. Gradient mode uses the row of colors of the palette. Natural mode uses its rock, plant, sand and snow colors. With None, Gradient mode uses Colors.
effect colors: Only when Mode is Gradient and Palette is None. The left color goes on the lowest values, the right color on the highest values.
effect reverse: Only when Mode is Gradient. On turns the row of colors around. Low ground then gets the color of high ground.
effect range: Auto uses the lowest and highest value of this terrain, so all colors show. World heights uses the height range of the world. A low terrain then shows only the low colors. Land heights starts at the sea level, so green plains and white peaks show on most maps. Manual uses Low and High.
effect low: Only when Range is Manual. All ground below this value gets the lowest color. A higher value makes more ground sand in Natural mode.
effect high: Only when Range is Manual. A higher value moves the colors up. The top of a low mountain then loses its snow. A lower value gives more snow.
effect snow_line: Only when Mode is Natural mode. A lower value brings the snow farther down. A value near 1 leaves almost no snow.
effect tree_line: Only when Mode is Natural mode. A lower value makes the green belt smaller and shows more brown soil. A higher value takes the green up to the snow.
effect beach: Only when Mode is Natural mode. A higher value makes the low sand area larger. With 0 there is almost no sand.
effect rock_slope: Only when Mode is Natural mode. A lower value shows gray rock also on gentle ground, and the plants go away. A high value hides the rock.
effect stream: Only when Mode is Natural mode and Flow has a wire. A higher value draws more and stronger stream lines. With 0 there are no stream lines.
effect softness: Only when Mode is Natural mode. With 0 the colors have sharp borders. A high value mixes them softly, and a little snow color reaches lower ground.
effect ramp: Only when Mode is Natural mode. A higher value makes low ground darker and high ground lighter. The snow does not change.
effect salt_water: Only when the input Salt water has a wire. The color of the sea and the salt lakes.
effect fresh_water: Only when the input Fresh water has a wire. The color of the lakes and rivers.
effect full_depth: Only when the input Water depth has a wire. At this depth the water has its darkest color. A lower value makes small lakes darker.
port value: The numbers that become colors. This is usually the final height. A mask or a slope also works in Gradient mode.
port flow: White where water runs. Natural mode paints stream lines there. Connect Flow of Hydraulic Erosion. When a volcano comes after the erosion, connect Flow of Water Bodies.
port salt_water: White on the sea and the salt lakes. They get the color Salt water. Connect Salt water of Water Bodies.
port fresh_water: White on lakes and rivers. They get the color Fresh water. Connect Fresh water of Water Bodies.
port water_depth: The depth of the water, in metres. Shallow water gets lighter and deep water gets darker. Connect Water depth of Water Bodies.
port color: One color for each point. The height does not change.
when: Use it as the first color node after the height is ready. Use Natural mode for real ground. Use Gradient for a height map or to show any other value.
not: Do not use it when two values must decide the color. Lookup Map does that. Do not use Natural mode on a mask, because it needs a real height for the slopes.
similar color.lookup_map: Uses two values, for example the height and the slope.
similar color.photo_gradient: Also uses one row of colors, but takes it from a picture.
similar life.plant_cover: Its colors come from a climate and from plants.
look: Low ground is the color of sand or plants. The steep ground is gray and the tops are white.
try snow_line: 0.4
try rock_slope: 30
<!-- /guide-page -->

## Lookup Map

<!-- example: color.lookup_map -->
![Lookup Map example](examples/color.lookup_map.png)

*Example (`assets/examples/color.lookup_map.terrane`): Colour from height (X) and slope (Y): green lowlands, grey steep rock.*
<!-- /example -->

Colours the terrain from two maps at once, for example height (X) and slope or moisture (Y).

- **Lookup**: Two gradients (Bottom Colors along X at the lowest Y, Top Colors at the highest Y,
  mixed in between) or an Image file (left to right is X, bottom to top is Y; resized to
  256 x 256).
- **X Range**, **Y Range** with Low and High: which values reach the edges of the table, as in
  Palette Map.
- Input **Y** is optional; without it the bottom row is used.

The file is read again at every evaluation. Paths are used as written (absolute paths are safest).

<!-- guide-tips -->
Tips:

- Connect a height to X and a slope to Y.
- X selects the column and Y selects the row of the color table.
- Use it when the color must change with two values, for example height and slope.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node has a square table of colors. The value of X selects the place from left to right. The value of Y selects the place from bottom to top. Each point of the ground gets the color at that place.
effect source: Two gradients makes the table from Bottom Colors and Top Colors. Image file uses a picture as the table. Without a file, the node shows a notice and uses the two gradients.
effect bottom: Only when Lookup is Two gradients. The colors where Y is low. The left color is for low X, the right color for high X.
effect top: Only when Lookup is Two gradients. The colors where Y is high. Between the two rows, the colors mix. Without a wire on Y you do not see them.
effect file: Only when Lookup is Image file. Selects the picture. Its left side is low X and its bottom is low Y.
effect x_range: Auto uses the lowest and highest X of this terrain. World heights uses the height range of the world. Manual uses X Low and X High.
effect x_low: Only when X Range is Manual. All X values below it get the left color. A higher value makes more ground the left color.
effect x_high: Only when X Range is Manual. A lower value makes the right color start lower. A higher value keeps most ground near the left color.
effect y_range: Auto uses the lowest and highest Y. Use Manual when Y is a slope or a mask. World heights is for a height. With a slope it shows almost only Bottom Colors.
effect y_low: Only when Y Range is Manual. All Y values below it get Bottom Colors. A higher value keeps more ground in Bottom Colors.
effect y_high: Only when Y Range is Manual. A lower value gives Top Colors to more ground. When it is too low, all ground gets Top Colors.
port x: The first value. Usually this is the height.
port y: The second value, for example Slope or Wetness. Without a wire, all ground gets Bottom Colors.
port color: One color for each point.
when: Use it when the color must change with two values. For example, show high ground and steep ground in different colors.
not: Do not use it when only the height decides the color. Palette Map is simpler. Do not use it to put a color in a drawn area. Color Layers does that.
similar color.palette_map: Uses one value. Its Natural mode also reads the slope of the height.
similar color.color_layers: Mixes full color maps with masks.
look: Dry ground is light brown and wet ground is green. High ground is grayer than low ground.
try x_high: 800
try y_range: world
<!-- /guide-page -->

## Color Layers

<!-- example: color.color_layers -->
![Color Layers example](examples/color.color_layers.png)

*Example (`assets/examples/color.color_layers.terrane`): Lays a snow colour over the natural colours where the ground is high.*
<!-- /example -->

Stacks up to 16 colour layers on a base colour. Connect colours to Layers and, in the same
order, masks to Layer Masks.

- Each layer has **Blend** (Normal, Multiply, Screen, Overlay, Soft Light, Add, Subtract,
  Darken, Lighten, Difference), **Opacity**, **Visible** and **Solo** (when any layer is Solo,
  only Solo layers show).
- **Name** gives a layer its own name in the list. Without a name it is Layer 1, Layer 2 and so on.
- A layer shows where its mask is white and its own alpha is 1. A missing mask means the whole
  layer.
- Layer 3 always uses the third entry of the list and the third slot of Layer Masks. When a slot
  is empty, the slots after it do not move.
- Without a Base the stack starts transparent.

Blending works on linear colour, so Overlay and Soft Light look a little different from image
editors, which blend gamma-encoded values.

<!-- guide-tips -->
Tips:

- Connect a base color, then a layer and a mask for each extra color.
- Use it to put snow, sand or plant colors on a Palette Map result.
- Each layer has its own opacity and blend mode.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node starts with the color from Base. Then it puts the layers on it, one after the other. A layer shows only where its mask is white. Only the first 16 layers are used.
effect layers: The list has one entry for each wire. Name changes only the name in the list. Blend: Normal covers the color below. Multiply and Darken make it darker. Screen, Add and Lighten make it lighter. Overlay and Soft Light change the ground color less than Normal. Subtract with a light layer gives black. Difference gives colors that are not natural. Opacity: a lower value lets the color below show through. Visible off hides the layer. Solo hides all layers without Solo, but the Base stays.
port base: The color below all layers. Without a wire, the ground without a layer is transparent and can look black.
port layers: The extra colors. The first wire is the bottom layer. This input takes many wires.
port layer_masks: One mask for each layer, in the same order. White shows the layer. A layer without a mask covers all of the ground. This input takes many wires.
port fx.mask: Shows the layers only where the mask is white. In the black areas you see the Base.
port color: The Base with all layers on it.
when: Use it to add snow, sand, plants or rock to a color map. Use it to join two or more color nodes.
not: Do not use it to color water. Water Tint makes deep water darker. Do not use it for heights. Layer Stack does that.
similar color.water_tint: Puts only water on a color map, and uses the depth.
similar compose.layer_stack: Does the same for heights.
similar weather.pigment_transport: Mixes the colors along the water, without a mask.
look: Plant colors cover the ground where plants grow. The rock keeps its rust-colored lines.
<!-- /guide-page -->

## Photo Gradient

<!-- example: color.photo_gradient -->
![Photo Gradient example](examples/color.photo_gradient.png)

*Example (`assets/examples/color.photo_gradient.terrane`): A gradient taken from a picture (the planet map of a template), applied by height.*
<!-- /example -->

Takes the main colours of a photo or bitmap, from dark to light, and colours a map with them.

- **Image**: the file to read. A connected **Image** input (any colour map) is used instead; it
  is read for the whole world and averaged to 128 x 128 first.
- **Method**: Clusters finds the main colours (k-means++ in Oklab); Lightness steps averages
  equal bands from dark to light.
- **Colors**: how many colours (2 to 16). **Seed**: another start for Clusters.
- **Range**, **Low**, **High**: as in Palette Map.
- Inputs and settings **Salt water** and **Fresh water**, input **Water depth**, setting **Full
  depth**: as in Palette Map.
- Actions: **Make palette** saves the colours as a palette; **Make lookup** writes the image as
  `photo-lookup.png` (256 x 256) into a folder you choose, for Lookup Map's Image file.

Without an image the ramp is black to white, with a notice. The same image and settings always
give the same colours.

<!-- guide-tips -->
Tips:

- Set Image to a photo with the colors that you want.
- Connect the height to Value.
- Colors sets how many colors the node takes from the image.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node finds the main colors of a picture. It puts them in a row from dark to light. Low ground gets the dark colors and high ground gets the light colors. The place of a color in the picture does not matter.
effect file: Selects the picture. A wire on Image is used instead of the file. With no picture, the ground goes from black to white and the node shows a notice.
effect method: Clusters finds the colors that the picture uses most. Lightness steps takes the mean color of each step from dark to light. It mixes different colors with the same brightness. With many colors, the two look almost the same.
effect count: With 2 the ground has one soft change from dark to light. A higher value shows more bands of different colors.
effect seed: Only when Method is Clusters. Starts the search again and can find slightly different colors. Some values change almost nothing. A higher value is not better.
effect range: Auto shows all colors on this terrain. World heights uses the height range of the world, so a low terrain shows mainly the dark colors. Manual uses Low and High.
effect low: Only when Range is Manual. All ground below this value gets the darkest color. A higher value makes the dark area larger.
effect high: Only when Range is Manual. A lower value brings the light colors farther down. A higher value makes most of the terrain dark.
effect salt_water: Only when the input Salt water has a wire. The color of the sea and the salt lakes.
effect fresh_water: Only when the input Fresh water has a wire. The color of the lakes and rivers.
effect full_depth: Only when the input Water depth has a wire. At this depth the water has its darkest color. A lower value makes small lakes darker.
port value: The numbers that become colors. Usually this is the final height.
port image: A color map as the picture. It is used instead of the file.
port salt_water: White on the sea and the salt lakes. They get the color Salt water. Connect Salt water of Water Bodies.
port fresh_water: White on lakes and rivers. They get the color Fresh water. Connect Fresh water of Water Bodies.
port water_depth: The depth of the water, in metres. Shallow water gets lighter and deep water gets darker. Connect Water depth of Water Bodies.
port color: One color for each point.
when: Use it when you have a photo with the colors that you want. A photo with a few clear colors works best.
not: Do not use it to put the photo itself on the ground. The Color output of Import does that. Do not use it when each color needs its own height. Palette Map does that.
similar color.palette_map: Uses colors that you select, and can read the slope.
similar color.lookup_map: Uses a picture as a table for two values.
look: The low ground has the dark plant colors. The high ground has the light ones.
try count: 2
<!-- /guide-page -->

## Water Tint

<!-- example: color.water_tint -->
![Water Tint example](examples/color.water_tint.png)

*Example (`assets/examples/color.water_tint.terrane`): Tints the colours under the lakes and the sea by water depth.*
<!-- /example -->

Tints rivers, lakes and the sea over a colour map in one pass.

- Inputs: **Color** (the map to tint), **Water Depth** in metres (0 or less is dry), **Water
  Type** (optional: 0 none, 1 river, 2 lake, 3 sea, 4 salt lake, like the `water_type` output of the water
  nodes).
- **Rivers**, **Lakes**, **Sea**, **Salt lakes**: a look per water type: Clear, Alpine, Tropical, Deep ocean,
  Murky, Glacial milk, Peat brown, Night Sea (very clear water that turns a very dark blue over
  some hundreds of metres; over a dark blue sea floor it gives the depth-graded sea of a map,
  lighter over a wide shelf),
  Bright Lake (saturated light blue fresh water). In a new node, Rivers and Lakes
  are Bright Lake, so fresh water is lighter than the sea. A node of an older project keeps Clear and
  Alpine.
- **Water Type**: the kind of all water when the Water Type input is not connected.
- **Clarity**: higher values let you see deeper. **Turbidity**: mud and silt, browner water.
- **Shore Band**, **Foam**: water shallower than Shore Band metres turns lighter towards foam.
- **Depth Shading**, **Full Depth**: the deep-water colour is lighter in shallow water and darker in
  deep water, darkest from Full Depth metres. The scale is logarithmic: a pond and an ocean both
  show their depth. A node of an older project has Depth Shading 0 (off).

How it is computed: per colour channel, light is absorbed on the way down and back up
(Beer-Lambert): `T = exp(-2 d (a + 3 turbidity) / clarity)` and `out = base T + deep (1 - T)`,
with the preset's absorption `a` and deep colour (mixed towards silt by Turbidity). Dry pixels
keep their colour exactly.

<!-- guide-tips -->
Tips:

- Connect Color of Palette Map to Color.
- Connect Water depth and Water type of Water Bodies to Water Depth and Water Type.
- Use Clarity and Turbidity to make the water clear or muddy.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node looks at the depth of the water. In shallow water you still see the ground. Deep water shows only the color of the water. Dry ground does not change.
effect river: The color of the rivers. Tropical is blue-green, Glacial milk is light gray-blue, Murky is green-brown and Peat brown is dark brown. In a far view, rivers are thin and you see only a small change.
effect lake: The color of the lakes, with the same nine choices. Alpine is dark blue-green.
effect sea: The color of the sea. Deep ocean is dark blue, Tropical is blue-green and Bright Lake is strong light blue. Night Sea shows more of the sea floor and then becomes almost black.
effect salt_lake: The color of the salt lakes, with the same nine choices. Water Bodies finds salt lakes only when Climate is connected to it.
effect water_type: Only when Water Type has no wire. All water then gets the color of this kind.
effect clarity: A higher value lets you see the ground through deeper water. You see it at the shore and in rivers. Deep water changes little. Below 1 the change is very small.
effect turbidity: A higher value makes all water brown, as after much rain. With 0 the water has a clean, dark color.
effect shore: Makes the water light where it is less deep than this value. A higher value gives a wider light band along the shore. With 0 there is no band. The normal value is hard to see on a large map.
effect foam: A higher value makes the shore band whiter. With 0 there is no band. It needs a Shore Band above 0.
effect depth_shading: Shallow water gets lighter and deep water gets darker. With 0 deep water has one color. Night Sea does not change, because it shows the depth itself.
effect full_depth: At this depth the water has its darkest color. A lower value makes small lakes darker.
port color: The color map of the land.
port water_depth: The depth of the water, in metres. Connect Water depth of Water Bodies. Do not connect Water surface.
port water_type: Which kind of water is at each point. Connect Water type of Water Bodies. Without a wire, the sea, lakes and rivers all have the same color.
port fx.mask: Colors only the water in the white areas of the mask. The other water keeps the ground color.
port color: The color map with the water on it.
when: Use it as the last color node, so that the water is on top of all ground colors.
not: Do not use it when there is no water depth. Do not add it before Map Sheet, because the map draws its own water.
similar color.lava_tint: Does the same for lava, by its heat.
similar color.color_layers: Puts any color on a mask, but does not know the depth.
similar water.water_bodies: Makes the water and its depth. It gives no color.
look: The sea is dark blue. Shallow water is lighter than deep water.
try sea: tropical
try turbidity: 0.5
try shore: 20
<!-- /guide-page -->

## Lava Tint

<!-- example: color.lava_tint -->
![Lava Tint example](examples/color.lava_tint.png)

*Example (`assets/examples/color.lava_tint.terrane`): Lava glows near the crater and turns to dark rock with white steam at the sea.*
<!-- /example -->

Colors lava over a color map in one pass. Hot lava glows from dark red to orange and yellow. Cooler
lava has a dark crust with glowing cracks.

- Inputs: **Color** (the map to color), **Lava** (a mask), **Heat** (a mask, optional; without a
  wire all lava has a heat of 0.5), **Steam** (a mask, optional). Lava Flow gives Lava, Heat and
  Steam. Steam lies over the water, so put Water Tint before this node. The Water layer of the 3D
  view draws its water over the colors, so there you see only the steam on the rock.
- **Glow**: how much of the lava is hot. 0.5 uses the Heat map as it is, 0 is cold rock, 1 is all
  molten.
- **Colors**: **Hot Color** (the hottest lava; cooler lava turns orange, then dark red) and **Cool
  Color** (the crust; the start value is dark basalt).
- **Crust**: **Cracks** (0 gives a smooth glow without a crust) and **Crust Scale** (the size of
  the plates between the cracks, in metres; only with Cracks above 0).

How it is computed: Glow moves the heat, `t = clamp(heat + 2 glow - 1)`. The glow follows a ramp
like that of a hot body: green and blue fall faster than red when `t` gets lower. The crust is made
of plates (the cells of a Voronoi pattern, bent by a little noise). The cracks between the plates
get wider and brighter with `t`, and near `t = 1` the surface is open melt. The pattern belongs to
the world, so tiles equal the whole. When a plate is only two to four pixels large, the pattern
fades to its mean color. White steam goes on top of the lava and of the water. Pixels without lava and
steam keep their color exactly.

**Lava Tint is slower than the 100 ns per pixel guideline of plan 2.3 rule 11.** The two plate
patterns and two noises need about 550 ns for each pixel with lava. Pixels without lava do not
compute them, and lava usually covers only a small part of the world.

<!-- guide-tips -->
Tips:

- Connect Color of Palette Map or Water Tint to Color.
- Connect Lava, Heat and Steam of Lava Flow to Lava, Heat and Steam.
- Use Glow to choose between fresh and cold lava.
- Use a larger Crust Scale when you see no cracks.
<!-- /guide-tips -->

<!-- guide-page -->
how: The node looks at the heat of the lava. Hot lava gets the glow color. Cold lava gets a dark crust. Between the two, the crust breaks into plates and the cracks glow. Ground without lava does not change.
effect glow: A higher value makes more of the lava hot. With 0 all lava is dark rock. With 1 all lava is bright and has no crust.
effect hot_color: The color of the hottest lava. Cooler lava gets a darker and redder color from it.
effect cool_color: The color of the crust and of old lava. The normal color is almost black.
effect cracks: A higher value makes a darker crust with clearer cracks. With 0 the lava has a smooth glow.
effect crust_scale: Only when Cracks is above 0. A higher value makes larger plates with wider cracks. Plates smaller than about three pixels do not show.
port color: The color map of the ground and the water.
port lava: Where the lava is. Connect Lava of Lava Flow.
port heat: How hot the lava is at each point. Connect Heat of Lava Flow. Without a wire all lava is half hot.
port steam: Where white steam lies, on land and on water. Connect Steam of Lava Flow. Without a wire there is no steam.
port fx.mask: Colors only the lava in the white areas of the mask. The other lava keeps the ground color.
port color: The color map with the lava on it.
when: Use it as the last color node, after Water Tint, so that the lava is on top of all other colors.
not: Do not use it when there is no lava mask. Do not use it for snow, sand or plants. Color Layers does that.
similar color.color_layers: Puts one even color on a mask, but does not know the heat.
similar color.water_tint: Does the same for water, by its depth.
similar landform.lava_flow: Makes the lava and its heat. It gives no color.
look: The lava is bright near the crater. Farther down it is dark, with thin glowing cracks.
try glow: 0.8
try cracks: 0
try crust_scale: 400
<!-- /guide-page -->
