# Generate heightmap: six new kinds

The owner asked: "add to the heightmap generator the next types: uniform, continent,
archipelago, atoll, world, equirectangular". This folder has the design (`design.md`) and the
proof sheet (`overview.png`). This file tells you what each kind makes, how to use the kinds,
which names are proposed and which tests check them.

![The sheet and three seeds of each new kind](overview.png)

## What each kind makes

Each kind is a chain of nodes that are already in Terrane. No node type and no node option is
new. The values scale with the world size and with High.

| Kind (id) | What it makes | Chain |
|---|---|---|
| Uniform (`uniform`) | Even relief over all of the world. It has no sea and no central shape. The four edges join, so copies of the terrain fit side by side. | Noise, Seamless Tile (cross-fade) |
| Continent (`continent`) | One large land with a ragged coast, flat lowlands and one mountain range. The sea is all around the land. | Noise (sea floor), Landform Isle (plateau), Landform Range (on the land mask), Water Bodies |
| Archipelago (`archipelago`) | Many islands of different sizes in a sea. Most islands are low; the largest have mountains. The islands are many near the middle and few near the edges. | Noise, Landform Dome, Remap (land-and-sea curve), Water Bodies |
| Atoll (`atoll`) | A ring reef that breaks into low islets around a shallow lagoon, in a deep sea. | Noise (deep floor), Landform Isle (ring profile), Water Bodies |
| World map (`world`) | A flat world map: continents, islands and oceans, about 30 % land. The east and west edges join (the north and south edges also join). | Noise (warped), Seamless Tile (best cut), Remap, Water Bodies |
| Equirectangular (`equirectangular`) | A planet map in longitude and latitude. The noise is on a sphere, so the east and west edges join and the poles are correct. | Sphere Noise, Remap, Water Bodies |

The label of the `world` kind is "World map", not "World": the app uses "World" for the world
settings.

## How to use the kinds

1. Click File > Generate heightmap... (or "Generate heightmap" on the Welcome sheet, or in an
   Import node that has no file).
2. Select a kind tile. Use a click, or use Tab to go to the tile and push Space.
3. Set Width, Depth, High and Seed. "New seed" gives a different terrain of the same kind.
4. Click Generate.

World map and Equirectangular set the world to twice its depth in width (8,192 x 4,096 m in a
new document) when you select them. Equirectangular needs this shape for correct shapes. If
you change the shape, the sheet shows the note "Use a world twice as wide as it is deep for
true shapes."

A kind with a sea sets the sea level of the world and shows the Water layer. When you generate
into an open document (in the place of an Import node without a file), the chain takes the
place of the Import node and the Refine chips continue to work after the chain.

If a node of a kind is not installed, the tile of that kind is grey and you cannot select it.

## Proposed names

These names are in `docs/names.md`, row "Generate heightmap kinds (new)", with the status
"proposed". They need the approval of the owner.

- Labels and ids: Uniform (`uniform`), Continent (`continent`), Archipelago (`archipelago`),
  Atoll (`atoll`), World map (`world`), Equirectangular (`equirectangular`).
- Captions (one sentence each):
  - "Even relief over all of the world, with edges that join with no seam."
  - "A large land with mountains and lowlands, in the sea."
  - "Many islands of different sizes in the sea."
  - "A ring of low islands around a shallow lagoon, in a deep sea."
  - "Continents and islands in oceans, with east and west edges that join."
  - "A planet map in longitude and latitude, with east and west edges that join."
- Node notes: "Even relief. Period sets the size of the hills, Amplitude their height.",
  "Joins the edges, so copies of the terrain fit side by side.", "The sea floor around the
  continent.", "The continent. Size and Height shape it; Seed gives another coast.", "The
  mountains of the continent. They stay on the land.", "The islands: the high points of the
  noise are above the sea.", "Lifts the middle, so the islands come together there.", "Keeps
  most islands low and makes the high ones into mountains.", "The deep sea floor.", "The reef
  ring. The curve makes the rim and the lagoon; Height puts the rim near the sea.", "The
  continents and oceans.", "Joins the edges, so the map wraps from east to west.", "Makes the
  coasts, the shelf and the mountains from the noise.", "Noise on a sphere: the map wraps and
  the poles are right."
- The sheet's note: "Use a world twice as wide as it is deep for true shapes."
- Probe keys of `/panels/generate`: `tiles`, `aspect_note`.
- A change to the approved row "Generate heightmap command (new)": the Kind control is a grid
  of picture tiles (kit Thumbnail), not a segmented control.

## Tests

All tests are in the repository. Run them with the commands in `docs/dev/agents.md`.

- `crates/terrane-app-core/src/generate/tests.rs`:
  - `old_kinds_are_bit_equal_to_m4`: the five kinds of M4 make the same document and the same
    heights as on main 995faad (hashes recorded before the change).
  - Per new kind: a valid chain at the corners of the size and height ranges; the shape
    (Uniform has no sea and no central shape; Continent is one land; Archipelago has many
    islands of different sizes; Atoll is a ring with a lagoon that is sea; the two map kinds
    are about 30 % land and have mountains); the joins (Uniform both ways, World map both
    ways, Equirectangular east to west) at 128 px and 512 px and on a world twice as large;
    the Equirectangular pole rows; evaluation at 256 and 1,024 px (4,096 px with `--ignored`);
    scale with world size and High; the same seed gives the same heights.
  - `new_kinds_replace_an_import_take_the_refine_chips_and_a_new_seed`: each new kind takes the
    place of an Import node without a file, takes all five Refine chips and a new seed, and the
    graph stays valid.
  - `new_seed_gives_the_terrain_of_the_new_seed`: New seed on a new kind gives the terrain of
    the new seed (also the turn of the outline); Island keeps New seed of M4.
  - `new_kinds_save_as_heightmap` (`--ignored`, slow): Save as heightmap writes each new kind
    as a 16-bit PNG that imports again with the same world.
- `crates/panels/terrane-panel-sidebar/tests/generate_heightmap.rs` (kittest): eleven tiles in
  order, keyboard and click selection, the 2:1 rule and the note, pictures made once, light
  and dark pictures, and a grey tile for a kind whose node is not installed.
- `tests/ui/generate_heightmap.jsonl` and `tests/ui/generate_kinds.jsonl`: UI scripts in tier A
  and tier B.
- `crates/terrane-nodes/tests/names.rs` and `cargo xtask names --strict`: the names.
