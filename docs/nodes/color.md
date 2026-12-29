# Pack color (N17)

Nodes that turn maps into colour: a value-to-colour ramp with a natural terrain mode, a lookup
from two maps, a layer stack with blend modes, colours taken from a photo, and water tint. All
nodes run on the CPU; the CPU result is the reference. Colours are linear RGB with straight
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
  Low and High.
- Natural mode settings (the range sets what "low" and "high" mean):
  - **Snow Line**, **Tree Line**, **Beach**: parts of the range (0 bottom, 1 top). Snow lies
    above the snow line, plants below the tree line, sand below the beach line.
  - **Rock Slope**: bare rock on slopes steeper than this; scree starts 14 degrees below it.
  - **Stream Strength**: how strongly the Flow input paints sediment.
  - **Softness**: width of the blends between classes.
  - **Ramp**: how much lighter each class gets from low to high ground.
- Input **Flow** (optional, a mask such as the `flow` output of Hydraulic Erosion): where water
  runs. Without it there is no sediment.
- Action **Make palette**: saves the colours in use as a new palette (the ramp, or the eight
  role swatches in Natural mode).

How it is computed: the ramp is baked into a table of 1,024 colours (Oklab interpolation); the
table matches the exact gradient within 1/1024 (cells with a stop, a clamp or a strong bend are
computed exactly). Natural mode gives each class a weight from smooth steps of altitude and
slope (Horn gradient), in a fixed order (snow, rock, sand, sediment, scree, dense plants, low
plants, soil), and mixes the role colours in Oklab. Details: `crates/packs/terrane-pack-color/src/natural.rs`.

<!-- guide-tips -->
Tips:

- Connect the final height to Value.
- Connect Flow of Hydraulic Erosion to Flow to color the stream beds.
- Set Mode to Natural mode to color rock, grass, snow and sediment.
- Connect Color to Water Tint, then to an Output.
<!-- /guide-tips -->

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

## Water Tint

<!-- example: color.water_tint -->
![Water Tint example](examples/color.water_tint.png)

*Example (`assets/examples/color.water_tint.terrane`): Tints the colours under the lakes and the sea by water depth.*
<!-- /example -->

Tints rivers, lakes and the sea over a colour map in one pass.

- Inputs: **Color** (the map to tint), **Water Depth** in metres (0 or less is dry), **Water
  Type** (optional: 0 none, 1 river, 2 lake, 3 sea, like the `water_type` output of the water
  nodes).
- **Rivers**, **Lakes**, **Sea**: a look per water type: Clear, Alpine, Tropical, Deep ocean,
  Murky, Glacial milk, Peat brown, Night Sea (very clear water that turns a very dark blue over
  some hundreds of metres; over a dark blue sea floor it gives the depth-graded sea of a map,
  lighter over a wide shelf),
  Bright Lake (saturated light blue fresh water).
- **Water Type**: the kind of all water when the Water Type input is not connected.
- **Clarity**: higher values let you see deeper. **Turbidity**: mud and silt, browner water.
- **Shore Band**, **Foam**: water shallower than Shore Band metres turns lighter towards foam.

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
