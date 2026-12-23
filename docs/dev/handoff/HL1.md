# Handoff HL1: splat map and normal map export

Status: done. Commit: "M3 HL1: Splat map and normal map export".

## What was built

Two new layouts of the Output node (`basic.output`, parameter `layout`), written by the build
(B2 driver) through the new module `crates/terrane-core/src/build/export_splat.rs`.

- **Splat RGBA** (`layout = splat`). New variadic Mask input **Layers** (id `layers`): the masks
  wired into it, in slot order, are the material layers. Per pixel the weights are clamped to
  >= 0 (NaN = 0) and divided by their sum; a pixel whose weights are all 0 goes wholly to layer 0.
  8/16-bit PNG: largest-remainder (Hamilton) quantisation, ties to the lower layer index, so the
  values of a pixel over all files sum to exactly 255 / 65535. 32-bit float OpenEXR: the largest
  weight takes `1 - sum(others)` so the f64 sum of the stored f32 values is 1 within 1e-6.
  Presets (`splat_preset`) choose the file set:
  - Unity: `<name>_alphamap<i>.png`, RGBA, layers 4i..4i+3, unused channels 0.
  - Godot: `<name>_splat<i>.png`, same packing.
  - Unreal: `<name>_layer<k>.png`, one greyscale weightmap per layer.
  - Every set: `<name>_splat.json` (preset, format, depth, sum, size, and per layer the file,
    channel and source node/port).
  - EXR (f32): same stems with `.exr`, channels R/G/B/A (Y for Unreal).
- **Normal map** (`layout = normal_map`): `<name>_normal.png`, RGB 8 or 16-bit.
  - Write = Height: computed from the height by central differences (one-sided at the build
    border), `n = normalize(-s dh/dx, -s dh/dy, 1)`, `s` = Strength (`normal_strength`, 0..100,
    default 1), encoded `0.5 + 0.5 n`.
  - Write = Color: the wired colour is taken as an encoded normal in the OpenGL convention (Light
    Bake `normal`) and only re-encoded (green flipped for DirectX, Strength unused).
  - `normal_convention`: OpenGL (Y up, +G = north) or DirectX (Y down, G flipped).
- All files are linear: our own streaming PNG writer (`LinearPng`, `png` crate) writes no sRGB,
  gAMA, cHRM or iCCP chunk and never sRGB-encodes. Rows north first. Both layouts read the
  scratch store in bands of rows (at most 256 MiB of source values per band), so 16K builds stay
  bounded and a tiled build writes the same bytes as a direct one. Rows of a band are computed
  with `ops::par::map_chunks`.

New parameters of `basic.output` (appended; old graphs get the defaults through
`Params::normalize`, and the core reader also accepts graphs without them):

| Label | Id | Options / range | Visible when |
|---|---|---|---|
| Preset | `splat_preset` | Unity, Unreal, Godot | Layout = Splat RGBA |
| Convention | `normal_convention` | OpenGL (Y up), DirectX (Y down) | Layout = Normal map |
| Strength | `normal_strength` | 0 to 100 (slider 0 to 10), default 1 | Layout = Normal map |

Option labels are the approved rows of docs/names.md ("Output layouts (new)", "Splat presets",
"Normal map conventions"). The parameter labels Preset, Convention, Strength and the input label
Layers are plain words (names.md has no rows for parameter or port labels); please confirm them
before the M3 merge. `ExportSettings::problems` refuses: splat other than PNG 8/16 or EXR f32,
normal map other than PNG 8/16, normal map from Mask or Points; the Output node warns when Splat
RGBA has nothing wired into Layers. Output's results in the graph are unchanged (pass-through),
so `impl_version` stays 1.

## How to use it

In the app: Output node, Layout = Splat RGBA, wire masks into Layers, choose Preset and Depth
(8-bit) and Format PNG; or Layout = Normal map with Height wired. Then build (Build tab or
`terrane build`). Library:

```rust
use terrane_core::build::export_splat::{largest_remainder, normalize_weights, splat_images,
    normal_of_gradient, encode_normal, SplatPreset, NormalConvention};
```

## Edits outside owned files (all small, for wiring)

- `crates/terrane-core/src/build/export.rs` (B2): `OutLayout::{Splat, NormalMap}`; three new
  `OutputSettings` fields (`splat_preset`, `normal_convention`, `normal_strength`; derive `Eq`
  dropped because of the f64); `OutputLayer::source` (the port the sweep evaluates, so a splat
  layer reads the source wired into slot k; `None` keeps the old behaviour), `OutputLayer::splat`,
  `OutputLayer::target`, `SPLAT_INPUT`; `PlannedOutput::file_bytes_per_px`; dispatch to
  `export_splat`/`export_normal_map` at the top of `export_output`; `settings_error` made
  `pub(crate)`.
- `crates/terrane-core/src/build/plan.rs` (B2): splat layers from `graph.inputs(id, "layers")`;
  reference plans use `OutputLayer::target`; the output-size estimate counts the splat files.
- `crates/terrane-core/src/build/driver.rs` (B2): `run_block` evaluates `OutputLayer::target`.
- `crates/terrane-core/src/build/mod.rs`: `pub mod export_splat;`.

## Deviations and why

- The plan names the Output's existing inputs only; a splat map needs any number of masks, so
  the Output got a variadic input `layers` (label Layers). The build evaluates the sources wired
  into it directly (the Output node has no output per slot).
- Naming templates, tiles and Height Scale do not apply to these two layouts (fixed file names
  per preset, documented in docs/nodes/basic.md). Splat sets and normal maps are single images
  (PNG limit 16384 px per side; a larger build is refused with a message, build a region).
- Unity and Godot presets have the same packing (4 layers per RGBA image); they differ in file
  names only. Neither engine fixes a file name; the names follow the engines' own terms
  (alphamap, splat map).
- Strength is ignored when a normal colour is wired into Color (HL1 only encodes it, plan split
  with N20/L2).
- Float splat via OpenEXR only (in memory, capped at `MAX_IN_MEMORY_BYTES`); no f16 (it cannot
  meet the 1e-6 sum).

## Papers and sources

No paper. Unity Manual "TerrainData.SetAlphamaps" (alphamap layers whose weights sum to 1),
Unreal Engine "Landscape Technical Guide" (greyscale weightmaps per layer), largest-remainder
(Hamilton) apportionment, central differences (Burden and Faires, Numerical Analysis, 4.1). No
Hesiod or HighMap material was read.

## Measurements (4 cores, no GPU, shared machine)

- 2048 px build, 8-layer 8-bit Unity splat set + 16-bit normal map, stand-in sources, tile 512:
  3.9 s wall (evaluation, store and export), peak RSS 0.70 GB (`speed_at_2048`, ignored test).
- Export memory: one band of at most 256 MiB of source values plus one row per file.

## Tests

- `crates/terrane-core/src/build/export_splat.rs` unit tests: normalisation, largest remainder
  (ties, forced totals, proptest: sums to 255 and 65535 and each value within 1 of its share,
  float sums within 1e-6), file sets, normals and conventions, derivatives, bands.
- `crates/terrane-core/tests/splat_export.rs` (build driver end to end, files read back):
  every preset's file set and every pixel sums to 255 (8-bit) / 65535 (16-bit); EXR sums to 1
  within 1e-6; tiled build (tile 16) = direct build (same blake3 of every file); tilted plane
  gives the expected constant colour in both conventions (and with strength 4); a slope to the
  north flips green; a parabola decodes to unit normals matching the analytic normal within
  1e-4; a wired normal colour is only re-encoded; no PNG carries sRGB/gAMA/cHRM/iCCP.
- `crates/packs/terrane-pack-basic/src/output.rs`: settings round trips (new fields), format
  problems of the new layouts, the Layers warning.

Commands:

```
tools/agent-env.sh HL1 headless -- cargo test -p terrane-core --lib build::
tools/agent-env.sh HL1 headless -- cargo test -p terrane-core --test splat_export
tools/agent-env.sh HL1 headless -- cargo test -p terrane-pack-basic
```

## Known issues

- In a full `cargo test -p terrane-pack-basic` run on the loaded machine, the pack conformance
  test and two noise conformance tests failed on rule 5 (cancel latency, a timing bound) while
  other agents were building; `check_pack_conformance` passes when run alone (225 s). The noise
  tests belong to the noise node (not changed here).
- Not run against a real-terrain build (the real chain does not fit 4096 here, see B2); the
  export path is the same as for the stand-in graph.
- The app shows the new parameters and the Layers input through the generic inspector; no
  splat preview in the viewport (not in the plan).
