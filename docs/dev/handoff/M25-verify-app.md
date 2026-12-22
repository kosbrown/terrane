# Handoff M2.5 verify app (adversarial verifier, lens "app")

Checked in the real binary (`terrane-app` debug build with all M2.5 packages, tier B window
under `xvfb-run`, llvmpipe/lavapipe, and tier A `--offscreen` for probes) through the A2
automation scripts:

- **Library**: every new node is listed under its proposed label (docs/names.md, "Proposed
  names") in the right group: Frequency Bands (basic), Mask Morphology and Mask Regions (Mask),
  Path Roughen (Route and path), Coastal Fetch, Landform Classes, Terrain Metrics, Drainage
  Metrics, Map Clusters, Feature Select (Datamaps). Search + Enter inserts each one and wires it
  to the selection (Landform > Frequency Bands, Band Select > Mask Morphology / Mask Regions,
  Path > Path Roughen, Landform > the six datamaps nodes); the library help card shows the help
  text.
- **Inspector and previews** of every new node and of the changed ones on the M2.5 fixtures
  (`tests/fixtures/m25/HR2 ... HR14.terrane`): Frequency Bands weights (Bands hides unused
  weights), Mask Morphology (Grow / Shrink), Mask Regions (Remove small areas, Largest, Skeleton,
  Centre distance), Feature Select (all five modes, the mode-dependent rows switch), Landform
  Classes, Terrain Metrics, Drainage Metrics, Map Clusters, Coastal Fetch (wind direction dial),
  Path Roughen (Meander/Fractal segments), Landform new kinds, Noise new kinds, Water Bodies
  flood options, Hydraulic Erosion bedrock / creep, Flow spread.
- **Undo/redo** of a dropdown change and a slider drag (Mask Morphology), four Feature Select
  mode changes undone, delete + undo; a stress run on HR5 (Coastal Fetch, 18.5 s at 1K on llvmpipe) with a Max Fetch drag and Ctrl+Z while it computes (the value returns to 12000 m, no stale result), then delete + undo (3 nodes, 2 wires back), and HR3 Mask Regions at a 4096 preview; **save** (`file.save_to`) and **reopen** (the values come
  back; a project with all 13 inserted nodes and its 11 wires reopens).
- **HA1**: View > Water on, the height of River Channel (N12, chain-alpine), Water Bodies (N12,
  chain-import) and the HR10 flood nodes shows its water; the View tab says "Water from <node>".
- **HA2**: frame all on all 23 M2 fixtures: titles are drawn on every one (probe
  `/panels/graph/titles` >= 1); 17 are "larger" at 50 % with the notice, 6 fit.

Screenshots: `m25-app-*.png` in the session scratchpad (scripts and all shots in
`scratchpad/va25/`).

## Fixed (each with a test)

| Commit | Defect | Files (owner) |
|---|---|---|
| parameter dropdowns open on click | **No Enum parameter shown as a dropdown in the inspector opened on a mouse click** (Mask Morphology Operation, Mask Regions / Feature Select / Terrain Metrics Mode, Landform Kind with the new HR14 kinds, Noise Kind with the new HR12 kinds, Water Bodies Flood, Hydraulic Erosion bedrock mode ...). Each row attaches its Reset / Copy / Paste context menu to the dropdown's response; egui's `Popup::context_menu` uses the same default popup id as `PopupMenu` and closes it on every primary click, so the list opened and closed in the same pass. The toolbar's Preview menu (no context menu) worked. The pointer context menu now has its own id (`context_menu::pointer_menu_id`); `is_open` follows it. Test `widgets::dropdown_with_a_context_menu_opens_on_click` (fails without the fix). | `terrane-ui-kit/src/widgets/context_menu.rs`, `tests/widgets.rs` (K1) |
| two-line output captions are not covered | Output thumbnails reserved one 16 px caption line, but captions wrap at 56 px: Drainage Metrics "Wetness index" / "Valley width" (and Water Bodies "Water surface", "Shore distance") had their second line covered by the eye button. The widget now reserves the caption's height. Test `thumbnail::tests::a_two_line_caption_gets_its_whole_height`. | `terrane-ui-kit/src/widgets/thumbnail.rs` (K1) |
| Feature Select Seam without Height B says why | Switching Feature Select to Seam with only Height wired gave an all-black mask and no word (Issues 0). The node now warns "Seam compares Height with Height B: connect Height B, or the mask stays empty."; results are unchanged (no impl_version change). Test `feature_select::tests::seam_without_b_gives_a_notice`; `check_pack_conformance` of the datamaps pack passes. Pack page updated. | `terrane-pack-datamaps/src/feature_select.rs`, `docs/nodes/datamaps.md` (HR13) |
| HR10 fixture cards no longer overlap | Opening `tests/fixtures/m25/HR10.terrane` showed the five Water Bodies cards (~300 px tall, 200 px apart) and Smooth Area / Smooth Area Mask (150 px apart) on top of each other. Positions only (a column 330 px apart); no evaluation change. No automated test (card sizes live in the graph panel). | `tests/fixtures/m25/HR10.terrane` (HR10) |
| HR4, HR8 and HR9 fixture cards no longer overlap | Same check on every M2.5 fixture: HR4 (With Creep over Bedrock), HR9 (Fine Lake / Bias Lake over the cut deepen chain) and HR8 (the drainage chain) had cards on top of each other. Positions only; the HR4/HR9 fixture builders in the erosion tests carry the same positions, `creep_fixture_and_golden` and `bedrock_fixture_and_goldens` pass. | `tests/fixtures/m25/HR4,HR8,HR9.terrane`, `terrane-pack-erosion/tests/nodes.rs` (HR4, HR8, HR9) |
| Creep slider shows and reaches the useful values | Hydraulic Erosion's Creep slider ran 0 to 1 with two decimals and a 0.01 step: the HR4 fixture's 0.003 showed as "0.00" and the slider could not pick any value in the useful 0.002 to 0.01 band. Soft range now 0 to 0.05, step 0.0005; hard range 0 to 100 and default 0 unchanged (typed values still reach 100), results unchanged. Test `hydraulic::tests::creep_slider_covers_the_useful_values`; `conformance_hydraulic_erosion` and `conformance_cut_deepen` pass; clippy clean. A scan of every Float value in the M2 and M2.5 fixtures against the slider precision found no other value shown wrong among the new nodes. | `terrane-pack-erosion/src/hydraulic.rs`, `docs/nodes/erosion.md` (HR4) |

## Not fixed (reported)

- **Undo back to the saved state still counts as unsaved.** After four Feature Select changes and
  four undos the values are the saved ones, but opening another file asks "Discard changes to
  ...?". `Document::revision` counts undo and redo as edits by design (A1,
  `state/document.rs`). A design decision, not an M2.5 regression.
- **New mask and class outputs lie flat** (Mask Morphology, Mask Regions, Feature Select,
  Landform Classes Class, Map Clusters Class, Coastal Fetch, Terrain/Drainage Metrics): shown on
  a flat plane "Height 0 to 1 m", as all colour/mask targets since M1 (M2 known issue, A7/V2).
  Class maps (1..10) are drawn as grey levels, not as distinct colours.
- **Path Roughen shows no preview** ("Paths are drawn by a later viewport version"), as every
  path output since M1.
- **Several M2 fixtures overlap their own cards** (N12 Water Bodies / Fine Lakes, N13 Dune
  Detail / Snow Cover, chain-alpine River Channel / Water Tint). Pre-existing fixture layouts,
  not changed.
- **Inserting several nodes from one selection stacks them** with a small offset (the library's
  Enter insert places each new card next to the selected one), so a fan-out from one node
  needs Tidy (Ctrl+L). Pre-existing (A3/A6).
- **At 50 % (HA2's floor) the titles are drawn but small** (about 6 px text in the 1600 x 1000
  window, the editor pane is about 330 px high). Meets HA2's rule; the notice tells how to zoom.
- Memory: with another agent's 7 GB CLI runs on the 15 GB machine, the kernel killed the app
  once during the long fixture tour (an OOM kill, not an app error); the tour was rerun in parts.

## Edits outside owned files

All in the table (owners in brackets). No contract change, no node result change.

## Test command

```sh
tools/agent-env.sh verify-app headless -- cargo test -j 3 -p terrane-ui-kit -p terrane-panel-inspector
tools/agent-env.sh verify-app headless -- cargo test -j 3 -p terrane-pack-datamaps --lib feature_select
tools/agent-env.sh verify-app headless -- cargo test -j 3 -p terrane-pack-erosion --lib -- creep_slider
tools/agent-env.sh verify-app headless -- cargo test -j 3 -p terrane-pack-erosion --test nodes -- creep_fixture bedrock_fixture
tools/agent-env.sh verify-app app -- cargo build -j 3 -p terrane-app   # then the scripts in scratchpad/va25 (run.sh)
```
