# Names for approval (gate HG2, M3)

The rows below have the status *proposed* in `docs/names.md`. The M3 packages already use them
(checked 2026-12-23 with grep over `crates/` and `assets/presets/`). Only the user can approve
them. Until then `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` fails on
`GLB mesh` and the render node options (N20); the other rows are UI labels, which the strict
test does not check.

**What I need from you:** write "approved", or give the names you want changed and the new names.

The *label* is what you see in the app. Option ids (in brackets) are stored in project files and
cannot change after the M3 merge.

| `docs/names.md` row | Names | Package | Where it is shown |
|---|---|---|---|
| Output formats (new) | GLB mesh (`glb`) | HL10 | Format of the Output node: an adaptive mesh as a binary glTF file. |
| Build profile settings (A9, Build tab) | On GPU failure: Default, Recompute, Stop; Area: Whole terrain, Region | A9 | Build tab, build profile editor. |
| Build tab seed variants (HL15) | Variants; output folders variant-01, variant-02 ... | HL15 | Build tab, Output section; folder names of a variants build. |
| Node menu items (new) | Copy parameters, Paste parameters, Add note..., Edit note... | HL13 | Right-click menu of a node card in the graph. |
| Preset menu (new) | Presets; Save as preset..., Delete preset..., Show folder; headings Built-in, Saved; built-in Noise presets Rolling hills, Sharp ridges, Branching valleys | HL2 | Inspector button and its menu. |
| Node menu items (new) | Card preview: Grey, Color ramp, Hillshade, Histogram, Slope and elevation | HL19 | Right-click menu of a node card; the small preview on the card. |
| Render node options (new) | Camera From: Orbit (`orbit`), 3D View (`view`); Projection: Perspective (`perspective`), Orthographic (`orthographic`); Samples: 1, 4, 16 (`one`, `four`, `sixteen`); Passes: Beauty Only (`beauty`), All Passes (`all`); Bounces: Off, One, Two (`off`, `one`, `two`); Sun From: Direction (`direction`), Time of Day (`time`), the same as Sun Shadow; Format: PNG and EXR (`png_exr`), PNG 16-bit (`png`), EXR (`exr`) | N20 | Inspector of Light Bake and Camera View (render pack). |

After approval, set the status of each row to `approved` in place in `docs/names.md`; then
`TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names`
must pass.

**Approved by the user on 2026-12-23** ("approve"): all rows in this table. Status in docs/names.md changed to *approved*.
