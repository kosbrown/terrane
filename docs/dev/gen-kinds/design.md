# Generate heightmap: six new kinds (design)

Owner request: "add to the heightmap generator the next types: uniform, continent, archipelago,
atoll, world, equirectangular".

This document fixes, for each new kind, the chain of existing nodes, its values and how they
scale, the id, the label and the description, the place in `GenKind::ALL`, the aspect rules,
the sheet and the tests. Code: `crates/terrane-app-core/src/generate.rs` (chains, settings,
records), `crates/panels/terrane-panel-sidebar/src/generate_flow.rs` (the sheet).

Ground rules kept (docs/dev/agents.md 3.1, docs/node-contract.md):

- **No new node type and no new node option.** Every chain below uses existing nodes and
  existing parameters only (checked against the specs on main 995faad). Nothing in a pack
  changes, so no `impl_version`, no conformance run and no node-contract change.
- **The five old kinds stay bit-equal**: ids, order in `GenKind::ALL`, labels, chains, values,
  seeds, sea levels, colour node and the `generate.heightmap` record. A golden test fixes this
  before any other change (section 8.1).
- Original design: the kinds are generic geography words; no name of another product.

## 1. What each kind means (the choice)

| Kind | Meaning chosen | Sea |
|---|---|---|
| Uniform | Even relief of one character over the whole world: no sea, no central shape, the four edges join (the terrain tiles). | none |
| Continent | One large landmass with a ragged coast, lowlands inside and one mountain range that stays on the land, sea all around. | yes |
| Archipelago | Many islands of different sizes in a sea, densest near the middle and thinning out towards the edges; most are low, the largest have mountains. | yes |
| Atoll | A ring reef, broken into low islets, around a shallow lagoon, in a deep sea. | yes |
| World | A flat world map: several continents and islands, about 30 % land, oceans; the map wraps east-west (and, because of the node used, also north-south). | yes |
| Equirectangular | A planet map in the equirectangular (longitude-latitude) projection: made on a sphere, so the east and west edges join and the poles are right. Needs a world twice as wide as it is deep. | yes |

Uniform vs Hills: Hills is one large-period fBm (0.35 of the edge) that can leave a big hill
or hollow in the middle; Uniform has smaller, even features (0.2 of the edge) and joins its
edges. World vs Equirectangular: World is a flat map (any aspect, wrap by blending the edges);
Equirectangular is a projected sphere (exact wrap, correct poles, 2:1 only).

## 2. Ids, labels, descriptions, place in `GenKind::ALL`

Appended after Island; the old five keep their positions 0..4.

| # | Variant | id | Label | Description (ASD-STE100, one sentence) |
|---|---|---|---|---|
| 5 | `Uniform` | `uniform` | Uniform | Even relief over all of the world, with edges that join with no seam. |
| 6 | `Continent` | `continent` | Continent | A large land with mountains and lowlands, in the sea. |
| 7 | `Archipelago` | `archipelago` | Archipelago | Many islands of different sizes in the sea. |
| 8 | `Atoll` | `atoll` | Atoll | A ring of low islands around a shallow lagoon, in a deep sea. |
| 9 | `World` | `world` | World map | Continents and islands in oceans, with east and west edges that join. |
| 10 | `Equirectangular` | `equirectangular` | Equirectangular | A planet map in longitude and latitude, with east and west edges that join. |

- The id `world` follows the owner's word. The **label is "World map"**, not "World": the app
  already uses "World" for the world settings (size, height range, sea level), and the
  inspector line of a generated chain ("World map, seed 3.") must not read like a world
  setting. If the owner prefers "World", only `GenKind::label` and the names row change.
- `serde(rename_all = "snake_case")` gives exactly these ids, so the document record and
  `file.generate_heightmap` (`GenKind::parse`) need no other change. The error text of a bad
  `kind` lists all eleven ids by itself.
- `save_name` gives `equirectangular-1.png`, `world-1.png` and so on.

## 3. Shared notation and helpers

- `E` = the shorter world edge (`min(width, depth)`), `W` = the world width, `h` = High, all
  metres, from the clamped settings (as today).
- `S` = the sea level of the generated world = `sea_share(kind) * h` (section 5).
- Every node of a chain gets `seed = node_seed(seed, index)` (unchanged rule, also on nodes
  without a seed parameter: normalisation drops it there, as for Island's Water Bodies today).
- `turn(seed)` = `(next_seed(seed) % ISLAND_TURNS) * 30` degrees: the Island rule, reused so
  New seed gives a new orientation. Continent's range uses `turn(seed) + RANGE_TURN_DEG`.
  New seed (`reseed`) on a new kind also moves these seed values (the turn, the side of
  Continent's range) to the new seed's values, unless the user has changed them, so "<Kind>,
  seed <n>" is the terrain the sheet makes for that seed (verify step; before, the turn of
  the first seed stayed). Island keeps New seed of M4 (only the node seeds).
- New constants, each with a doc comment (unit and reason), as in the existing file.

### 3.1 Chain builder: one extra wire

Today `chain()` builds steps `(NodeDoc, Option<input>)`, each fed by the node before it. The
new chains are linear too, except Continent, whose range also reads the continent's footprint
mask. The step becomes a small struct:

```rust
struct Step {
    node: NodeDoc,
    /// The input of this node that takes the height of the node before it.
    input: Option<&'static str>,
    /// More wires into this node: (from index, output, input).
    extra: Vec<(usize, &'static str, &'static str)>,
}
```

Wires are emitted in the old order (the height wire of step i, then its extra wires), so the old
kinds produce the same `Chain` (same nodes, same wire list). `Chain`, `add_chain`,
`replace_plan`, `reseed`, `Generated::end()` (the last node is still the height end) and the
Refine chips need no change.

### 3.2 The land-and-sea curve (Archipelago, World, Equirectangular)

A **Remap** with a monotone `Curve1D` (Fritsch-Carlson, `ops::curve`) turns a noise height into
sea floor, shelf, coast, lowland and mountain. One helper builds it:

```rust
/// Remap curve points (input share, output share): deep floor, shelf, coast at
/// `(coast_in, sea_out)`, flat lowland, then steep highland up to (1, 1).
fn land_sea_curve(coast_in: f32, sea_out: f32) -> Vec<[f32; 2]>
```

Points (x = input share, y = output share), with `c = coast_in`, `s = sea_out`:

| point | x | y | meaning |
|---|---|---|---|
| 1 | 0 | 0 | deepest floor |
| 2 | `0.72 c` | `0.45 s` | foot of the shelf |
| 3 | `0.94 c` | `0.85 s` | shelf edge |
| 4 | `c` | `s` | coast (sea level) |
| 5 | `c + 0.13 (1 - c)` | `s + 0.04` | coastal lowland (flat) |
| 6 | `c + 0.48 (1 - c)` | `s + 0.15` | inland lowland |

(Implementation: the two lowland points are placed in shares of the land's raw span `1 - c`,
so Archipelago's high coast (0.72) keeps room for its mountains; for `c` = 0.54 they are the
first values `c + 0.06` and `c + 0.22`.)
| 7 | 1 | 1 | highest summits |

`Remap` params: `in_min = 0`, `in_max = raw top`, `out_min = 0`, `out_max = h`, `clamp = true`.
Because the curve passes through `(c, s)` and Remap is monotone, the coast is exactly where the
raw height crosses `c * raw top`, and the sea level is exactly `s * h`. The land share is then
the share of raw values above `c`: `c` is the calibration constant of each kind (section 7).

## 4. The chains

Values are the starting values; the three `*_COAST_IN` constants and the atoll rim are
calibrated once during implementation (section 7) and then fixed by tests.

### 4.1 Uniform (2 nodes, no sea)

| # | Node | Wiring | Values |
|---|---|---|---|
| 0 | Noise `basic.noise` | - | kind `fbm`, period `0.2 E`, octaves 8, roughness 0.5, amplitude `h`, base 0 |
| 1 | Seamless Tile `compose.seamless_tile` | 0.height -> height | mode `cross_fade` (was `best_cut`, see look round 1 below), border 20 (%), simulation resolution default |

- Sea share 0 (the sea at the lowest point; no water), like Hills.
- Seamless Tile makes the output a function of the world pixel index modulo the world size, so
  the result repeats exactly with no seam in x and y. Best cut keeps the contrast of the relief
  in the border band (a cross-fade would flatten it there, which a reader sees as a smooth
  frame). Border 20 % is the node default; the middle 60 % is the plain noise.
- **Look round 1** (seeds 1 to 3 at 1,024 px): the best cut left short streaks along the rows
  and smooth smears in the border band (the cut steps from row to row, and on even relief the
  two copies differ everywhere, so the feather shows). The cross-fade over the whole 20 % band
  shows no frame and no streaks; it is now `cross_fade` (`UNIFORM_TILE_MODE`). Test
  `uniform_border_band_has_no_streaks` (streak ratio under 1.25; the best cut gave 1.3 to 2.9).
- Notes: Noise "Even relief. Period sets the size of the hills, Amplitude their height.";
  Seamless Tile "Joins the edges, so copies of the terrain fit side by side."

### 4.2 Continent (4 nodes)

| # | Node | Wiring | Values |
|---|---|---|---|
| 0 | Noise | - | `fbm`, period `0.3 E`, amplitude `0.08 h`, base 0, roughness 0.5 (the sea floor) |
| 1 | Landform `landform.landform` | 0.height -> base | kind `isle`, size `0.33 E`, height `0.22 h`, placement rotate `turn(seed)`, scale `[1.3, 0.85]`; profile `plateau`; irregularity 0.75, irregularity scale `0.1 E`; warp amount `0.1 E`, warp scale `0.3 E`, warp octaves 3; roughness 0.45, detail scale `0.08 E` |
| 2 | Landform | 1.height -> base; **1.mask -> profile_mask** | kind `range`, size `0.17 E`, height `1.0 h`, placement rotate `turn(seed) + 20`, scale `[1.0, 1.0]`, translate `range_offset(seed, E)`; ridge sharpness 0.7, roughness 0.65, detail scale `0.1 E` |
| 3 | Water Bodies `water.water_bodies` | 2.height -> height | defaults (sea at the world sea level, lakes fill) |

- Sea share **0.12**. The floor (0 to 0.08 h) stays under the sea; the Plateau profile rises in
  the outer 30 % of the footprint and is flat inside, so the coast is steep, then lowlands at
  about 0.26 to 0.30 h (0.14 h above the sea) cover the inside.
- The range is a Range landform (long: its own aspect is 2 x 0.5, so length about `0.68 E`) on
  the lowlands. Its **Profile mask is the continent's footprint mask**, so the range fades out
  at the coast and never stands in the sea. Summits: about `0.28 h + 0.6 * 1.0 h` = 0.88 h
  (above the Palette Map's snow line 0.78, as Mountains).
- `range_offset(seed, E)`: the range moves `0.08 E` along the continent's long axis, to one side
  or the other by `next_seed(next_seed(seed)) % 2`, so the mountains are not always in the
  middle (a coastal range on one side, wide lowlands on the other).
- Footprint along the long axis: `0.33 E * 1.3 = 0.43 E` plus warp, so the coast stays about
  `0.05 E` from the edges and the sea joins the map edge all round (Water Bodies needs that).
- Notes: Noise "The sea floor around the continent."; Landform "The continent. Size and Height
  shape it; Seed gives another coast."; range "The mountains of the continent. They stay on
  the land."; Water Bodies uses the approved note "The sea at the world's sea level, plus lakes
  inland."

### 4.3 Archipelago (4 nodes)

| # | Node | Wiring | Values |
|---|---|---|---|
| 0 | Noise | - | `fbm`, period `0.09 E`, amplitude `0.6 h`, base 0, roughness 0.55, octaves 8 |
| 1 | Landform | 0.height -> base | kind `dome`, size `0.45 E`, height `0.12 h` (was 0.3 h, see below), mode `add`, placement rotate `turn(seed)`, scale `[1.2, 0.9]`; irregularity 0.5, irregularity scale `0.15 E`; warp amount `0.08 E`, warp scale `0.3 E`; skirt `0.1 E`; roughness 0.3, detail scale `0.1 E` |
| 2 | Remap `basic.remap` | 1.height -> height | `in 0 .. 0.58 h` (was 0.9 h), `out 0 .. h`, curve `land_sea_curve(ARCHIPELAGO_COAST_IN, 0.25)`, clamp on |
| 3 | Water Bodies | 2.height -> height | defaults |

- Sea share **0.25**. The islands are the high points of a small-period fBm. A low, wide dome
  lifts the middle by up to 0.3 h, so islands are many in the middle and few towards the edges
  (a group, not a uniform scatter), and the edges are sea.
- Start value `ARCHIPELAGO_COAST_IN = 0.69` (raw coast `0.62 h`): in the middle land where the
  noise share `u > 0.54` (about 40 %), at half radius `u > 0.79` (a few %), at the edges none.
- **Measured (implementation)**: with the 0.3 h dome the middle islands joined into one land of
  50 to 90 % of all land (seed 1: 2,025 of 2,400 land pixels in one piece). The dome is now
  `0.12 h` (about 1.5 standard deviations of the noise): seeds 1 to 16 at 128 px give 25 to 44
  islands of 4 px or more, the largest 18 to 58 % of the land, 96 to 100 % of the border sea.
  The land share is 12 % (not 15 %: at 15 % the largest island holds up to 68 %). The highest
  raw value is 0.54 to 0.59 h, so the Remap's raw top is `0.58 h` and the coast is
  `ARCHIPELAGO_COAST_IN = 0.72` (seed values 0.714 to 0.733).
- The Remap curve keeps the coastal lowland flat and only the top raw values steep, so most
  islands are low and the few largest get mountains (up to about 0.86 h).
- Notes: Noise "The islands: the high points of the noise are above the sea."; Landform "Lifts
  the middle, so the islands come together there."; Remap "Keeps most islands low and makes the
  high ones into mountains."; Water Bodies approved note.

### 4.4 Atoll (3 nodes)

| # | Node | Wiring | Values |
|---|---|---|---|
| 0 | Noise | - | `fbm`, period `0.3 E`, amplitude `0.08 h`, base 0, roughness 0.5 (the deep floor) |
| 1 | Landform | 0.height -> base | kind `isle`, size `0.28 E`, height `0.58 h`, placement rotate `turn(seed)`, scale `[1.15, 0.9]`; profile `custom`, profile curve `ATOLL_PROFILE`; irregularity 0.3, irregularity scale `0.06 E`; warp amount `0.03 E`, warp scale `0.2 E`; roughness 0.35, ridge sharpness 0.3, detail scale `0.03 E` |
| 2 | Water Bodies | 1.height -> height | defaults |

`ATOLL_PROFILE` (u = 0 at the footprint edge, 1 at the centre; values times Height):

| u | 0 | 0.08 | 0.16 | 0.20 | 0.26 | 0.34 | 1.0 |
|---|---|---|---|---|---|---|---|
| value | 0 | 0.45 | 0.96 | 1.0 | 0.93 | 0.87 | 0.87 |

- Sea share **0.6** (a deep sea: the ocean floor is about 0.56 h below the sea).
- The rim top is about `0.04 h + 0.58 h = 0.62 h`, only `0.02 h` above the sea; the lagoon
  floor is `0.04 h + 0.58 * 0.87 h = 0.545 h`, about `0.055 h` under the sea (44 m at the
  default 800 m High).
- **Measured (implementation)**: at `0.58 h` the land share was too small (about 0.5 % at
  0.6 h); the Height is `0.62 h` (`ATOLL_HEIGHT_SHARE`): seeds 1 to 16 give 1.5 to 2.1 % land,
  13 to 29 islets, and the lagoon is sea for every seed (0.64 h closes the ring into 3 to 12
  pieces). The outer reef slope is steep (0 to 0.96 over 16 % of the radius).
- The Landform's own detail (Isle: ridged detail, Roughness 0.35, Detail scale `0.03 E`) moves
  the rim up and down by more than its 0.02 h freeboard, so the ring breaks into islets with
  passes between them. The passes join the lagoon to the open sea, so Water Bodies marks the
  lagoon as sea (not as a lake at the spill level). Calibration and a test check this (7, 8.2).
- `profile_curve` is a `Curve1D` value: the node already normalises and sorts its points; the
  monotone interpolation puts a flat top at u = 0.2 (a local maximum), with no overshoot.
- Notes: Noise "The deep sea floor."; Landform "The reef ring. The curve makes the rim and the
  lagoon; Height puts the rim near the sea."; Water Bodies approved note.

### 4.5 World map (4 nodes)

| # | Node | Wiring | Values |
|---|---|---|---|
| 0 | Noise | - | `fbm`, period `0.28 E` (was `0.35 E`), amplitude `h`, base 0, roughness 0.55, warp `0.06 E`, octaves 8 |
| 1 | Seamless Tile | 0.height -> height | mode `best_cut`, border 15 (%) |
| 2 | Remap | 1.height -> height | `in 0 .. 0.76 h` (`WORLD_RAW_TOP`; was `h`), `out 0 .. h`, curve `land_sea_curve(WORLD_COAST_IN, 0.3)`, clamp on |
| 3 | Water Bodies | 2.height -> height | defaults |

- Sea share **0.3**. Measured value `WORLD_COAST_IN = 0.54` (seeds 1 to 16: 0.527 to 0.565,
  median 0.543). Start value `WORLD_COAST_IN = 0.58` (about the 70th percentile of an
  8-octave fBm share), so about 30 % of the map is land: several continents (period 0.35 E gives
  about three large features across the shorter edge) and islands from the fine octaves.
- **Wrap**: Seamless Tile comes before Remap, on the smooth noise, where its join is hardest to
  see; Remap is pointwise and Water Bodies passes the height through (no dam, no lake shapes),
  so the end height wraps exactly as the tile does. Seamless Tile joins both axes: the map also
  wraps north-south (a torus). That is accepted and written in the guide; a flat world map has
  no poles to keep.
- Aspect: any; the sheet sets 2:1 when World map is picked (section 6.3), as world maps
  usually are.
- Notes: Noise "The continents and oceans."; Seamless Tile "Joins the edges, so the map wraps
  from east to west."; Remap "Makes the coasts, the shelf and the mountains from the noise.";
  Water Bodies approved note.

- **Look round 1** (seeds 1 to 3 at 2,048 x 1,024 px): the land had no mountains (summits
  under 0.45 h: the 2D noise never reaches its full amplitude, so with the Remap's raw top at
  `h` the steep top of the curve was never used) and the land share was 31 to 40 %. Now the
  raw top is `WORLD_RAW_TOP = 0.76` (the highest raw value of seeds 1 to 16 is 0.71 to 0.81),
  the period `0.28 E` (the seed-to-seed spread of the 70th percentile is about half), and
  `WORLD_COAST_IN = 0.71` (seed values 0.704 to 0.733, median 0.711). Seeds 1 to 8 at 128 px
  give 28 to 39 % land, mean 32 %. Tests `map_kinds_have_mountains` and
  `map_kinds_land_share_is_near_a_third_for_every_seed`.

### 4.6 Equirectangular (3 nodes)

| # | Node | Wiring | Values |
|---|---|---|---|
| 0 | Sphere Noise `form3d.sphere_noise` | - | mode `fbm`, period `0.1 W` (was `0.2 W`), octaves 8, gain (Roughness) 0.55, lacunarity 2, warp `0.03 W`, amplitude `h`, base `0.5 h` |
| 1 | Remap | 0.height -> height | `in 0 .. 0.73 h` (`EQUIRECT_RAW_TOP`; was `h`), `out 0 .. h`, curve `land_sea_curve(EQUIRECT_COAST_IN, 0.3)`, clamp on |
| 2 | Water Bodies | 1.height -> height | defaults |

- Sea share **0.3**. Sphere Noise gives `base + 0.5 * amplitude * n` with `n` in -1..1, so
  0..h. Its sphere has the world width as circumference: the period is metres at the equator,
  and `0.2 W` gives about five large features around the equator (continents).
- Measured value `EQUIRECT_COAST_IN = 0.53` (seeds 1 to 16: 0.510 to 0.555, median 0.525).
  Start value `EQUIRECT_COAST_IN = 0.58`; calibrated on its own (3D noise on a sphere has
  another spread than 2D fBm).
- **Wrap and poles are exact by construction**: the longitude is `x.rem_euclid(width)`, the noise
  is read on the sphere (no pinch at the poles; a whole top row maps to one point, so it has one
  value up to the pixel's latitude). Remap is pointwise; Water Bodies passes the height through.
- Aspect: 2:1 needed for true shapes (section 6.3).
- Notes: Sphere Noise "Noise on a sphere: the map wraps and the poles are right."; Remap as
  World map; Water Bodies approved note.

- **Look round 1**: as World map, no mountains (summits under 0.4 h), and the land share went
  from 25 to 49 % for seeds 1 to 3: an equirectangular map stretches the pole rows over many
  pixels, so with period `0.2 W` a few large polar features weighed much in the pixel share.
  Now period `0.1 W` (about ten large features round the equator), `EQUIRECT_RAW_TOP = 0.73`
  (the highest raw value of seeds 1 to 16 is 0.67 to 0.74; 0.71 clamped one polar summit of
  seed 3 into a large flat white plateau) and `EQUIRECT_COAST_IN = 0.73` (seed values 0.713 to
  0.751, median 0.730). Seeds 1 to 8 at 128 px give 23 to 37 % land, mean 29 %. The pole rows
  are stretched east-west, as the projection must; there is no pinch.

### 4.7 Summary

| Kind | `node_types()` | Sea share | Colour node |
|---|---|---|---|
| Uniform | Noise, Seamless Tile | 0 | Palette Map Natural |
| Continent | Noise, Landform, Landform, Water Bodies | 0.12 | Natural |
| Archipelago | Noise, Landform, Remap, Water Bodies | 0.25 | Natural |
| Atoll | Noise, Landform, Water Bodies | 0.6 | Natural |
| World map | Noise, Seamless Tile, Remap, Water Bodies | 0.3 | Natural |
| Equirectangular | Sphere Noise, Remap, Water Bodies | 0.3 | Natural |

New type-id constants: `SEAMLESS_TILE_TYPE = "compose.seamless_tile"`,
`REMAP_TYPE = "basic.remap"`, `SPHERE_NOISE_TYPE = "form3d.sphere_noise"`. `available()` and the
error "`<Kind>: the node <t> is not installed.`" cover a build without the compose or form3d pack.

All values scale with `E` (or `W`) and `h` only, so every kind fills any world from 1,024 m to
65,536 m and any High from 50 m to 8,000 m. Clamps: every metre value stays inside the node's
hard range over the sheet's ranges (largest: Landform size `0.45 * 65,536 = 29,491 m` of
200,000; irregularity scale `0.15 E` at most 9,830 m of 50,000; Sphere period `0.1 W` at most
13,107 m of 1e8). A unit test checks every chain at the four corners of the size and height
ranges against `GraphDoc::check` (no out-of-range warning).

## 5. Sea level and the world

- `sea_share(kind)`: Island 0.1 (unchanged), Continent 0.12, Archipelago 0.25, Atoll 0.6,
  World map 0.3, Equirectangular 0.3, the others 0. A new `GenKind::has_sea()` is
  `sea_share > 0`.
- `GenSettings::world()` is unchanged in form (it already uses `sea_share`).
- `GenSettings::applied_to` (into an open document): Island keeps its rule (its sea level only
  when the document has none). **The five new sea kinds always set their own sea level**: their
  shape is built around it (an atoll's rim is 0.02 h above it), and a chain that replaces the
  Import node is the document's terrain, so the sea must follow it. It is part of the same undo
  step (`Edit::SetWorld`). The old kinds keep their rule exactly.
- `show_result` turns the Water layer on for every kind with `has_sea()` (today: Island only).

## 6. The sheet (Generate heightmap)

### 6.1 Kind grid

Eleven labels do not fit a segmented control (HIG: a segmented control is for a few, short,
equal choices). The Kind row becomes a **grid of selectable thumbnails** (the kit's
`Thumbnail`, already used for output previews: picture, caption under it, accent border when
selected, focus ring, `HitRole::Thumbnail`, AccessKit role Image with selected state):

```text
+- Generate heightmap ------------------------------------------------+
| Make a terrain without a height image.                             |
| Kind                                                               |
| [Hills ] [Mountains] [Ridged range] [Dunes      ]                  |
| [Island] [Uniform  ] [Continent   ] [Archipelago]                  |
| [Atoll ] [World map] [Equirectangular]                             |
| A ring of low islands around a shallow lagoon, in a deep sea.      |
| +-----------+  Width  [-] 8192 m [+]                               |
| | preview   |  Depth  [-] 8192 m [+]                               |
| |           |  High   [-]  800 m [+]                               |
| +-----------+  Seed   [-]    1 [+]  [New seed]                     |
| (note, Equirectangular only, see 6.3)                              |
|                                            [Cancel]  [Generate]    |
+--------------------------------------------------------------------+
```

- Four columns, three rows, in `GenKind::ALL` order (the order is the stable list; reading left
  to right, top to bottom). Tile picture 104 x 64 points (wide, as the two map kinds are), gap
  8 points: `4 * 104 + 3 * 8 = 440` points, inside the sheet's 560 point width, which stays.
  The widest caption, "Equirectangular", is expected to fit 104 points on one line at the
  Caption size; a kittest checks that no caption is wider than its tile (the kit wraps a
  caption only between words). If it does not fit, the tiles become 112 points wide
  (`4 * 112 + 24 = 472`, still inside the sheet).
- Every tile is a 104 x 80 target (well above 24 x 24), reachable with Tab; Space or a click
  selects; the selected kind has the accent border. The focus still starts on Generate, so Enter
  generates (HIG checklist 9; unchanged). The kind's description stays the caption under the
  grid (and is the tile's hover text).
- **Tile pictures** illustrate the kind, not the current seed: each is the kind's chain at a
  fixed reference (the default world, its kind aspect, seed 1, High 800 m) at 48 x 48 pixels on
  a worker thread, made once per app session when the sheet first opens (one job at a time,
  after the big preview), and kept by the controller. Until a picture is there the tile shows
  the kit's placeholder. This keeps the sheet light (eleven Global evaluations once, not on
  every change) and reads like the template grid.
- The **big preview** stays live for the current settings (`THUMB_PX` 96, as today).
- Pictures with a sea show it: a new `shaded_thumbnail_rgb(f, range, sea_level)` draws pixels
  below the sea level in a dark blue-grey mixed with the same relief shading, land as today's
  grey. The tiles and the big preview both use it (the big preview of the old kinds without a
  sea looks as before; Island's now shows its sea). `shaded_thumbnail` stays for its test.

### 6.2 Probe and scripts

`/panels/generate` keeps `kind` (the id) and adds `tiles` (number of tile pictures ready, 0 to
11) and `aspect_note` (true while the Equirectangular note shows). The UI script
`tests/ui/generate_heightmap.jsonl` changes its two asserts `{"label": "Mountains", "role":
"segment"}` and `{"label": "Island", "role": "segment"}` and its click to the role `thumbnail`;
nothing else in it changes.

### 6.3 Aspect

- `GenKind::preferred_aspect()` gives `Some(2.0)` (width / depth) for World map and
  Equirectangular, `None` for the others.
- When the user **picks** one of these two in the sheet, the sheet sets Depth to Width / 2 once
  (if Width / 2 is below the smallest edge, 1,024 m, Width becomes 2,048 m first). The user can
  change the fields afterwards. Picking another kind does not change the size back.
- `GenSettings::for_kind(kind)`: the default settings with that aspect (8,192 x 4,096 m for the
  two map kinds, else the default 8,192 x 8,192 m). `file.generate_heightmap` without
  `width`/`depth` into a new document uses it; with them, they win. Into an open document the
  world is shared and kept as the sheet shows it.
- Equirectangular with another aspect still works (the map is then stretched); the sheet shows
  a caption under the fields while `|width / depth - 2| > 0.01`: "Use a world twice as wide as
  it is deep for true shapes." (the wording of the Sphere Noise help). It is a caption in the
  secondary text colour with the warning status icon, not a blocking alert (HIG: a sheet blocks
  only for decisions).
- World map with another aspect is fine (a flat map); no note.

## 7. Calibration (once, during implementation)

Three coast constants and the atoll rim are set by measurement, then fixed by tests:

1. For seeds 1..16 on the default world (World map and Equirectangular at 8,192 x 4,096 m),
   evaluate the chain's raw height before the Remap at 128 px and take the quantile that leaves
   the wanted land share above it: World map 0.30, Equirectangular 0.30. Archipelago: choose
   `ARCHIPELAGO_COAST_IN` so the median land share is 0.15 and the median island count (8.2) is
   at least 8. Round to two decimals; write the measured medians in the constant's comment.
2. Atoll: with seeds 1..16, check that the rim breaks (at least 3 islets) and that the lagoon
   centre is sea (`water_type == TYPE_SEA`). If some seeds close the ring, lower the rim (Height
   0.58 h to 0.57 h) or raise Roughness by 0.05 steps until all 16 pass; never change the node.
3. A scratch tool for this lives in the test module (`#[ignore]` test that prints the shares),
   not in the product.

## 8. Tests

### 8.1 Old kinds unchanged (written first, on main, before any other change)

- `old_kinds_are_bit_equal_to_m4`: for Hills, Mountains, Ridged range, Dunes, Island and seeds
  1 and 22465: a 64-bit FNV-1a hash of the `serde_json` of `starter()`'s project (graph, world,
  settings) and of the 48 px CPU height bits. The expected hashes are recorded on main 995faad
  and written as constants. The test passes before and after every commit of this work.
- `GenKind::ALL[..5]` is `[Hills, Mountains, RidgedRange, Dunes, Island]`; their ids, labels and
  descriptions are the approved strings (a table test).
- A document fixture made on main with a generated Island (`generate.heightmap` record) still
  reads (`generated_all`) and New seed on it gives the same transaction as on main.
- `applied_to` of the old kinds: the existing tests stay as they are.

### 8.2 Per new kind (`crates/terrane-app-core/src/generate/tests.rs`)

The existing loops over `GenKind::ALL` cover all eleven kinds at once: valid wired document
(`GraphDoc::check` empty, `node_types()` order, Palette Map and Outputs wired, seeds
`seed + index`), natural colours, relief inside the world heights, same seed bit-identical and
another seed different, reseed in one undo step. New tests, on the CPU at 128 px unless noted,
seeds 1, 7 and 22465 (the two map kinds on 8,192 x 4,096 m):

| Kind | Test | Rule |
|---|---|---|
| all six | `new_kinds_build_valid_chains_at_the_range_corners` | world 1,024 / 65,536 m and High 50 / 8,000 m: `check` has no error or out-of-range warning |
| Uniform | `uniform_has_no_sea_and_no_central_shape` | no pixel below the sea level; the mean height of each quarter is within 0.1 h of the others, and the middle third's mean within 0.1 h of the border's |
| Uniform | `uniform_tiles_in_both_axes` | seam step: mean abs difference between the first and last column (and row) under 1.25 times the 90th percentile of the steps of neighbouring columns (rows) inside (implementation: one column pair varies with the ground, so the mean of all steps was too tight, World map seed 22465 gave 1.57 times the mean with an exact join); control: the noise before Seamless Tile gives more than 2 |
| Continent | `continent_is_one_landmass_in_the_sea` | land share 0.2..0.55; the largest 8-connected land component holds at least 80 % of the land; at least 95 % of the border pixels are sea; the top is above the snow line 0.78 h |
| Archipelago | `archipelago_has_many_islands_of_different_sizes` | land share 0.06..0.3; at least 6 land components of 4 px or more; the largest holds less than 60 % of the land; the largest is at least 4 times the median (different sizes); at least 95 % of the border is sea; the top is above 0.6 h (some mountains) |
| Atoll | `atoll_is_a_ring_around_a_shallow_lagoon` | radial profile around the world centre in the footprint's frame (the test reads `turn(seed)` and the stretch): mean height of the lagoon (normalised radius < 0.6) is under the sea and above `S - 0.15 h`; the ring band (0.7..0.9) has the highest mean; outside (> 1.3) the mean is under `S - 0.3 h`; land share 0.003..0.08 |
| Atoll | `atoll_rim_breaks_into_islets_and_the_lagoon_is_sea` | at least 3 land components; the Water Bodies `water_type` at the centre pixel is `TYPE_SEA` (the lagoon joins the open sea) |
| World map | `world_map_is_a_third_land_and_wraps` | land share 0.2..0.4; at least 2 land components of 1 % of the map or more (several continents, counted on the torus); east-west and north-south seam step as Uniform |
| Equirectangular | `equirectangular_is_a_third_land_and_wraps` | land share 0.2..0.4; east-west seam step as Uniform |
| Equirectangular | `equirectangular_poles_are_one_point` | the standard deviation of the top row and of the bottom row is below 0.25 times that of the equator row (implementation: a pixel row is half a pixel from the pole, a small circle, so the finest octaves still vary along it) |
| Equirectangular | `equirectangular_new_document_is_two_to_one` | `GenSettings::for_kind` gives 8,192 x 4,096 m; `GenerateArgs` without size into a new document gives the same |
| sea kinds | `sea_kinds_set_their_sea_level_in_an_open_document` | `applied_to` sets `sea_share * h` for the five new sea kinds, also over a document sea; Island keeps its old rule |
| all six | `new_kind_ids_parse_and_round_trip` | `GenKind::parse(id)`, serde of the record, `save_name` |

Land is `height > S`; components are 8-connected (on the torus for World map). The helpers
(`land_share`, `components`, `seam_step`, `radial_means`) are small functions in the test
module.

### 8.3 Sheet (`crates/panels/terrane-panel-sidebar/tests/generate_heightmap.rs`, kittest)

- `the_kind_grid_shows_eleven_tiles_in_order`: labels in `GenKind::ALL` order, role thumbnail,
  every target at least 24 x 24 (`undersized_targets()` empty), no caption wider than its tile,
  in light and dark.
- `picking_a_tile_selects_its_kind`: click and Tab + Space; the probe's `kind`; Enter still
  generates.
- `picking_equirectangular_makes_the_world_two_to_one`: Depth becomes Width / 2; changing Depth
  shows the note (`aspect_note` true); picking Hills keeps the size.
- `tile_pictures_arrive_once`: `tiles` reaches 11; reopening the sheet does not start new jobs.

### 8.4 UI script

`tests/ui/generate_kinds.jsonl` (new; run with `tests/ui/_harness/run.sh`, tier A and B): open
the sheet from the Welcome sheet, wait for `tiles` = 11, screenshot the grid (dark and light),
pick Atoll and generate (Water layer on, screenshot), pick Equirectangular from the script
action (`depth` 4096, screenshot of the 3D view and the 2D map), pick Continent with New seed.
`tests/ui/generate_heightmap.jsonl` changes as in 6.2.

### 8.5 Names

`docs/names.md`: one new row with status *proposed*, "Generate heightmap kinds (new)": the six
labels (Uniform, Continent, Archipelago, Atoll, World map, Equirectangular), their ids, the six
descriptions (section 2), the node notes (section 4), the note "Use a world twice as wide as it
is deep for true shapes.", the probe keys `tiles` and `aspect_note`; and a change note on the
approved row "Generate heightmap command (new)": the Kind segmented control became a grid of
thumbnails. No node or node option is added, so `crates/terrane-nodes/tests/names.rs` and
`cargo xtask names --strict` see no new entry; both must still pass (the deny-list scan covers
the new strings).

## 9. Documents to update with the code

- `generate.rs` module doc table (11 rows), `generate_flow.rs` module doc picture.
- `docs/dev/m4/guide/generate-heightmap.md`: the kinds table, the sheet, the sea rule of 5,
  the World map torus note, the Equirectangular aspect.
- A devlog entry (`docs/dev/DEVLOG.md`).

## 10. Commits (plan)

1. Golden test of the old kinds (8.1), on the unchanged code.
2. Chain builder `Step` with extra wires (old kinds bit-equal).
3. The six kinds, `sea_share`, `has_sea`, `applied_to`, `for_kind`, `preferred_aspect`, the
   land-and-sea curve, calibration (7) and the core tests (8.2).
4. Sheet: kind grid, tile pictures, sea-tinted thumbnails, aspect handling, kittests (8.3).
5. UI scripts (8.4), names row (8.5), guide and devlog (9).

## 11. Risks

- **Calibration drifts with world size**: all lengths scale with the edge, so the shares hold;
  only the pixel grid changes. The tests run at two sizes for World map and Archipelago.
- **Best-cut seam visible** on Uniform or World map: border and feather are the node's own
  parameters; if a seam shows in the screenshots, raise the border to 25 % (no node change).
- **Global nodes in previews** (Seamless Tile, Water Bodies): their `prepare` runs at the
  simulation resolution; the tile pictures are made once and one at a time, so the sheet stays
  responsive. The live preview has the same cost as Island today.
- **Refine after a map kind**: erosion and other neighbourhood nodes do not wrap, so a refined
  World map or Equirectangular loses its exact seam. The guide says so; no change to the nodes.
- **Atoll lagoon as a lake** if a seed closes the ring: calibration (7.2) and the test
  `atoll_rim_breaks_into_islets_and_the_lagoon_is_sea` over the test seeds.
