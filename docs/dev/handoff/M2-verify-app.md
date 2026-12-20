# Handoff M2 verify app (adversarial verifier, lens "app")

Checked in the real binary (`terrane-app`, tier A `--offscreen` and tier B window under
`xvfb-run`, lavapipe/llvmpipe) with the real packs (74 nodes of N01-N19) through A2's automation:
the node library (groups, colours, labels against `docs/names.md`), insert by search and Enter
(Landform > Thermal Erosion > Snow Cover > Palette Map > Output; Landform > Hydraulic Erosion >
Water Bodies > Plant Cover), wires, the inspector of one node of every ParamKind the packs use
(Float, Int, Enum, Seed, Bool, Angle, Vec2, Color, Text, Curve1D, Gradient, FilePath, Transform2D,
Transform3D, LayerList, Table, Paint, Paths, PaletteRef), Add layer, Add row, Dice, text entry,
slider drags with undo/redo spam and a delete + undo while a long erosion preview runs, the
isometric and top previews, A8's Move, Path and Paint tools, the A10 Colors tab (search, apply
Alpine dawn with Enter), save, new, reopen (paths and paint strokes come back).
Screenshots: `m2-app-*.png` in the session scratchpad.

## Fixed (each with a test)

| Commit | Defect | Files (owner) |
|---|---|---|
| pack categories match without regard to case | The weather pack's category is `"Weather"` (compose and import also capitalise): Mineral Staining and Pigment Transport sat in their own grey "Weather" group instead of "Wind and snow", and their graph cards had no category colour. Tests `library::tests::pack_categories_match_without_regard_to_case`, `model::tests::categories_map_to_tokens_and_unknown_ones_are_neutral`. | `terrane-panel-sidebar/src/library.rs` (A6), `terrane-panel-graph/src/model.rs` (A3) |
| inspector fits in the window with the real packs | The outputs row never wrapped (egui's `horizontal_wrapped` does not wrap child `vertical`s): Layer Stack (9 outputs), Hydraulic Erosion, River Channel, Water Bodies, Plant Cover (14) and Mask Split (19) made the inspector content up to 900 px wide; the panel clipped it, so its left part (labels, sliders) was cut off. Habitat Layers' 10-column species table forced ~700 px. FilePath rows reserved 86 px for a ~100 px "Choose…" button. Rows now wrap by hand, tables scroll sideways, the button has room. Test `tests/real_packs.rs::every_real_node_inspector_fits_in_the_window` (inserts every real node). | `terrane-panel-inspector/src/node_tab.rs`, `param_ui.rs`, `Cargo.toml` (dev-dep `terrane-nodes`), `tests/real_packs.rs` (A5) |
| a new table row starts from the column defaults | Add row filled the row with the widget's zeros: a new Habitat Layers species had best temperature 0 °C, range 0.1 °C, weight 0. Tests `model::tests::tables_map_to_cells_and_back`, `tests/real_packs.rs::add_row_in_the_habitat_table_starts_from_the_column_defaults`. | `terrane-panel-inspector/src/param_ui.rs`, `model.rs` (A5) |
| a cached result keeps its node's warnings | `ctx.warn` messages reached Issues and the inspector banner only when the node ran; served from the cache, the warning vanished (Output "writes Height but nothing is connected there" disappeared when it was viewed again; Issues went 1 to 0). The bridge keeps each node's warnings with a signature of what it computes (type, params, bypass, override of the node and its upstream, their wires; not positions) and re-shows them for a cached result with the same signature. Test `engine_bridge::tests::warnings_of_a_cached_result_are_kept`. | `terrane-app-core/src/engine_bridge.rs` (A1/E-bridge) |

## Not fixed (reported)

- **Colour targets lie flat.** Viewing Palette Map (or any colour/mask output) shows the colours
  on a flat plane, "Height 0 to 1 m", not draped on the terrain as in the mockup ("Pinned:
  Palette Map"). Documented by A7 in M1 (`render_bridge.rs`); with the M2 colour packs it is the
  main gap against `screens-1.png`. Needs the upstream height as the colour target's relief
  (A7/V2).
- **A chain that ends in an Output with only Color wired shows a flat plane by default**: the
  default target is the Output's primary output (Height), which is empty. Viewing another node
  works.
- V2's Mask overlay, Contour, Flat 2D, Water and Grid are still disabled in the View tab (V2's
  own known issue; A7/A8 wiring).
- An unconnected required input shows red **"Error / Missing input `height`."** when the node is
  the preview target (engine error wins over the graph's "Needs input"); other unconnected nodes
  show the yellow "Needs input". Cosmetic inconsistency (A3 `canvas.rs` status order, or the
  evaluator could report Blocked).
- Table cells clip long numbers without an ellipsis (Path knot table: X 1151.0 shows as
  `1151.(`). The species table's Colour column shows the text "Color"
  (Table cells support only number, int, bool, text and choice; K2).
- `graph.insert` (automation) never wires to the selection, unlike the library's Enter insert.
- Help > Node Reference and F1 node help say "Not available yet" (A11, M3).
- The Output node's Name and Naming fields show the placeholder "Text".
- The graph's "Ports:" legend overlaps node cards near the bottom edge of the editor.
- The Region tool has no node to edit: no M2 pack uses `ParamKind::Region`.

## Edits outside owned files

All listed in the table (owners in brackets); the inspector's dev-dependency on `terrane-nodes`
adds one line to `Cargo.lock`. No contract change.

## Test command

```sh
tools/agent-env.sh verify-app headless -- cargo test -j 3 -p terrane-panel-inspector -p terrane-panel-sidebar -p terrane-panel-graph -p terrane-app-core
tools/agent-env.sh verify-app app -- cargo build -j 3 -p terrane-app --features trial-nodes   # then run the scripts in tier A/B
```
