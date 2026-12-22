# M2.5 gap fixer, round 1, batch 1

Date: 2026-12-21. Branch `claude/terrane-refinements`. Closes the definition-of-done gaps of
HG2, HR8, HR10 and HR14 that can be closed in code. The rest need the user or the lead (below).

## What was fixed

| Package | Gap | Fix | Commit |
|---|---|---|---|
| HG2 | The strict check missed `Top-hat (bright)` and `Top-hat (dark)`: the parser cut each Names cell at the first ` (`. | Fixed by the other gap fixer working in this checkout at the same time (commit `f5aa899`, "strict names check sees Landform Classes classes and bracketed option names"): names are split at `,`/`;` outside brackets, only remark brackets are dropped, and the class labels of Landform Classes are checked. Checked here: `TERRANE_NAMES_STRICT=1` now lists 64 names, `Top-hat (bright)`, `Top-hat (dark)` and `Footslope` among them. | `f5aa899` (not mine) |
| HR14 (and HG2) | "The names test checks the new options once they are approved": only the old "Landform kinds" row was checked. | New test `approved_m25_option_names_are_used_by_the_nodes` in `crates/terrane-nodes/tests/names.rs`: every M2.5 row of the proposed option table whose status is `approved ...` (approval in place) must have each of its names used as an option, output, action or class label by its target node(s). It also runs on a copy of `docs/names.md` with all M2.5 option rows approved, so it already holds today (all M2.5 names are used), and a planted misspelt name (`Valley Hed`) is reported. HL rows are skipped (their nodes may not exist yet). | `2c472f5` |
| HR8 | "The stream mask test of a noise to Hydraulic Erosion graph is still bit-equal for --compute cpu and forced GPU" was checked only by hand. | New test `crates/terrane-cli/tests/stream_mask_gpu.rs` (feature `gpu`, the default): evaluates the erosion `flow` output of `tests/fixtures/m25/HR8.terrane` at 256 px with `--compute cpu` and with `--compute gpu --gpu-allow-software` (lavapipe), as f32 EXR, and requires every value bit-equal, the mask non-empty and `gpu_jobs > 0` (the Noise nodes ran on the GPU kernel). Without a Vulkan adapter it fails unless `TERRANE_GPU_TESTS=skip` (as `cli::eval_gpu_software_strict`). Also checked by hand at 512 px: bit-equal. Runs in 30 s (debug test profile). | `03eb896` |
| HR10 | "The point is a Vec2 parameter in world metres, moved with the Move tool": the Move tool could not move it. | `crates/panels/terrane-panel-viewport/src/tools/transform.rs`: a list `WORLD_POINTS` of `Vec2` parameters that are points in world metres (`water.water_bodies` / `flood_point`); `find_target(Move)` takes a transform first, else a listed point while it is shown (its `visible_when` holds, i.e. Flood = From point). New `Xf::Point { at, centre }`: the gizmo moves it (free square, X and Y axes, snapping as for transforms); it never turns or scales, so Rotate and Scale show the move gizmo for a point. The overlay draws a small ring and a tag with the point in metres; Reset puts the point back to its default. Probe: `point`. Tests: kittest `the_move_tool_moves_a_world_point` (refused while Flood = Fill basins; drag X and the centre in Rotate mode, one undo step each, undo restores), unit tests `a_point_only_moves`, `world_points_are_vec2_parameters_in_metres`. `docs/nodes/water.md` and the HR10 handoff updated. | `d2578ce` |

### Why a list and not a contract hint

`Vec2` parameters are also ranges (`slope_range`, height range of Surface) and fractions of the
world (Feature Select's reference point), so the Move tool cannot take every `Vec2`. The node
contract is frozen and has no hint for "world point"; adding a `UiHint` variant would be a
contract change (change log, inspector, every pack). The viewport keeps the list instead; a
later contract change can replace it with a hint. The test checks that each listed parameter is
a `Vec2` whose help says "world metres".

## Edits outside the files of a single package

- `crates/panels/terrane-panel-viewport/Cargo.toml`: dev-dependency `terrane-pack-water` (the
  tests register Water Bodies); `Cargo.lock` follows.
- `docs/nodes/water.md` (Flood point paragraph) and `docs/dev/handoff/HR10.md` (known issue
  struck through).
- New test file `crates/terrane-cli/tests/stream_mask_gpu.rs`.

## What could not be fixed here, and why

| Package | Gap | Why not |
|---|---|---|
| HG2, HR5, HR6, HR10, HR11, HR13, HR14 | The user approves the M2.5 rows of `docs/names.md` (or renames them). | Only the user can approve. The table for the review is `docs/dev/m25/names-for-approval.md`. After approval, set the status of each M2.5 row to `approved` in place (or move the rows into the approved tables); then `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` must pass, and the new test checks every approved name against the nodes. |
| HR2, HR3, HR7, HR9, HR12 | The lead looks at the hillshade images of the goldens. | A lead task. The images are next to the goldens: `crates/packs/terrane-pack-basic/tests/golden/{frequency_bands_*,mask_morphology_*,mask_regions_*}/*.hillshade.png`, `crates/packs/terrane-pack-erosion/tests/golden/{hydraulic_bedrock,hydraulic_outlets}/*.hillshade.png`, and for HR7/HR12, which added no goldens (their handoffs say the fixture projects `tests/fixtures/m25/HR7.terrane` and `HR12.terrane` reproduce the renders), hillshades from `terrane eval <fixture> --node <node> --res 1024 --out x.png` (writes `x.hillshade.png`). |
| HA1, HA2 | "The M2 report's known issue is closed in the M2.5 report." | The M2.5 report is written at the M2.5 merge; it does not exist yet, and writing a partial one here would collide with the lead's. Text for its known-issues section, ready to paste: "Closed from the M2 report (section 9): *Water is drawn only when the water_depth output itself is viewed* - HA1: with View > Water on, the preview requests the node's `water_depth` with its height in one request (kittest `crates/terrane-app/tests/water_view.rs`, UI script `tests/ui/water_view.jsonl`). *Graph frame all can zoom to about 28-41 %, where node titles are not drawn* - HA2: frame all never zooms below the title zoom; on a larger graph it centres on the viewed node and shows a notice in the graph pane (not the status bar, see HA2 handoff) (`cargo test -p terrane-panel-graph --test graph_panel frame`)." |
| HR7 | Scope deviation (fade smoothstep(1 px, 2 px), not (2 px, 4 px); not for Cellular or the damped kinds). | Documented deviation, not a DoD item; the lead decides whether it stays. |
| HA2 | Scope deviation: the notice is in the graph pane, not the status bar. | Documented deviation, not a DoD item; the status bar (`terrane-panel-sidebar`) has no message slot. |

## Test commands

```
tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names
TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names   # fails until approval (64 names)
tools/agent-env.sh <you> gpu -- cargo test -p terrane-cli --test stream_mask_gpu
tools/agent-env.sh <you> headless -- cargo test -p terrane-panel-viewport
```

All pass; clippy `-D warnings` is clean for `terrane-nodes`, `terrane-cli` and
`terrane-panel-viewport` (all targets); rustfmt applied.
