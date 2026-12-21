# Handoff HA1: water shows with the height view (View > Water)

Status: done. The M2 known issue "Water is drawn only when the `water_depth` output itself is
viewed" is fixed. Commit: "M2.5 HA1: Water shows with the height view (View > Water)".

## What was built

New rule: with View > Water on, when the viewed output is a height of a node that also has a
`water_depth` output (Water Bodies, River Channel), or a mask set output (which may hold a
`water_depth` map), the preview asks for that output **in the same request**. The engine runs the
node once per rung and hands back both outputs; the render bridge draws the water depth on the
height. With Water off the request carries nothing more, and there is no extra request. A node
without water shows no water and no error. The View tab in the inspector says where the water
comes from ("Water from Water Bodies").

### `crates/terrane-app-core/src/engine_bridge.rs` (owned)

- `WATER_DEPTH_PORT`, `water_outputs(g, reg, target) -> Vec<String>` (the further outputs to ask
  for: the node's `water_depth` height when `target` is a height output other than the water
  depth itself, else its first mask set output, else none), `holds_water(port, &Data)`.
- `PreviewResult.also: Vec<(String, Data)>`: the further outputs of the rung. A tiled rung (above
  4096) has none of its own and keeps the lower rung's (the viewport caps water at 4096 anyway).
- `EngineBridge::set_water_wanted(on, &doc) -> bool` (true: ask for the preview again, only when
  Water was switched on and the last request's output has water), `water_wanted()`,
  `water_source() -> Option<NodeId>`, `water_note(&doc) -> Option<String>`.
- `request_preview` fills `PreviewRequest::also` from `water_outputs` while Water is on.

### `crates/terrane-app/src/render_bridge.rs` (owned)

- `RenderBridge::update` calls `set_water_wanted(view.water)` each frame and schedules a preview
  when it returns true.
- `take_rung` passes the rung's further outputs to the new `show_output_with(generation, res,
  port, revision, data, also)`: `show_output` as before, then for a viewed height with Water on
  the water among `also` is put on the terrain (`water_of(also, view)`, a job as before), once per
  rung; a rung without water removes it. Switching Water off clears it (as before); switching it
  on again applies the latest rung's water at once.
- `BackendStatus.water_nodes` is filled from the renderer's `feature_stats().water_nodes` (probe
  `/panels/viewport/backend/water_nodes`: terrain nodes the water pass drew in the last frame).
- `WATER_DEPTH_PORT` is now the app-core constant (same value).

### `crates/panels/terrane-panel-viewport/src/view_tab.rs` (owned)

`view_tab_ui_with(ui, v, water_from)` and `shared_view_tab_ui_with(ui, ext, water_from)`: the
note in caption style, secondary colour, under the Water switch while it is on. The old
`view_tab_ui` / `shared_view_tab_ui` pass `None`. The Water tooltip now says both cases.

### Tests

- `crates/terrane-core/src/eval/preview.rs`: `also_outputs_come_from_the_same_evaluation` (cache
  bypassed: `report.computed == 1` per rung, the further output is right, unknown ports and the
  target port itself are left out).
- `engine_bridge.rs`: `water_outputs_follow_the_viewed_port`,
  `water_comes_with_the_height_from_one_evaluation_per_rung` (a counting test node with height and
  water depth: Water off 2 rungs = 2 evaluations and no further output; Water on 2 rungs = 2
  evaluations with the water depth on each rung; the note "Water from Lake"; a node without water
  gives no water and no issue; switching on with a dry node asks for nothing).
- `render_bridge.rs`: `water_is_found_among_the_further_outputs`,
  `gpu_water_comes_with_the_viewed_height` (lavapipe: Water off 0 water nodes, on > 0 and the
  image changes by > 0.2 mean, the same rung again keeps it, off/on again, a height without water
  goes dry, no error).
- `view_tab.rs`: `the_water_note_shows_only_with_water_on` (also checks HIG rule 2: no undersized
  targets in the View tab).
- `tests/ui/water_view.jsonl` (tiers A and B): N12 fixture, Water Bodies (node 9) height with
  Water off (probe 0), click Water in the inspector's View tab (probe >= 1), node 0 (no water:
  probe 0, no error), back to node 9 (probe >= 1), Water off (probe 0).
- `crates/terrane-app/tests/water_view.rs`: runs that script in tier A and checks the screenshots
  (water on vs off: mean difference > 0.2 and at least 500 more water-coloured pixels).

## Screenshots (looked at)

Before (main's release binary, Water on, Water Bodies height): no lakes. After: the lakes of
Water Bodies on its height, and "Water from Water Bodies" under the switch; node 0 dry. Files:
`m25-HA1-before-water-on.png`, `m25-HA1-after-water-on.png`, `m25-HA1-after-water-on-tierB.png`,
`m25-HA1-after-water-off.png`, `m25-HA1-after-dry-node.png` in the session scratchpad (not
committed; lavapipe images). No golden file is committed: the script checks the probe, the Rust
test compares the two screenshots.

## Edits outside the owned files (small, additive)

- `crates/terrane-core/src/eval/engine.rs` (E1): `Engine::evaluate_with_also` (one run, every
  output of the target step; `evaluate_full` calls it with no extras); `run` split into
  `run_outputs` (returns the target step's outputs) and `run` (picks the port). No result changes.
- `crates/terrane-core/src/eval/preview.rs` (E1): `PreviewRequest::also` and
  `PreviewEvent::Rung { also }`; direct rungs use `evaluate_with_also`; tiled rungs send none;
  `also` is ignored while another node is pinned. Needed for "one request, two wanted outputs":
  the session evaluated a single port.
- `crates/panels/terrane-panel-viewport/src/backend.rs` (A7): `BackendStatus.water_nodes` (the
  probe the definition of done asks for).
- `crates/terrane-app/src/panels.rs` (A0): the inspector's View tab passes
  `app.bridge.water_note(&app.doc)` to `shared_view_tab_ui_with`.

## Deviations

- The viewport's own View popover (the display mode chip, `lib.rs`, not owned) still calls
  `view_tab_ui` without the note; the inspector's View tab shows it.
- The 8K rung (tiled) carries the 4096 rung's water instead of an 8K one (the water map is capped
  at `WATER_CAP` = 4096, so nothing is lost on screen).
- Switching Water on asks for the preview again; the rungs come from the cache (no node runs)
  unless the cache dropped them.

## For the M2.5 report

Close the M2 known issue (m2-report.md, "Water is drawn only when the `water_depth` output itself
is viewed ...") with: "Fixed in HA1: with View > Water on, the height of Water Bodies or River
Channel shows its water (one request, one evaluation per rung, two outputs); the View tab names
the source." Done in the draft `docs/dev/m25-report.md` (gap fixer r2-b1); the lead completes
that report at the merge.

## Measured

The extra output costs no node run (`report.computed` stays 1 per rung). The water map job is the
same as before (V2). The UI script runs in about 25 s virtual / 40 s wall in tier A here.

## Known issues

- Clippy of `terrane-app` with dependencies currently fails in `terrane-pack-erosion/src/creep.rs`
  (another agent's work in progress, not HA1). `--no-deps` clippy of terrane-app and clippy of
  terrane-core, terrane-app-core and terrane-panel-viewport are clean.

## Test commands

```
tools/agent-env.sh HA1 headless -- cargo test -p terrane-core --lib -- eval::preview eval::engine
tools/agent-env.sh HA1 headless -- cargo test -p terrane-app-core --lib -- engine_bridge
tools/agent-env.sh HA1 headless -- cargo test -p terrane-panel-viewport
tools/agent-env.sh HA1 app -- cargo test -p terrane-app --features trial-nodes --bin terrane-app -- render_bridge --test-threads=1
tools/agent-env.sh HA1 app -- cargo test -p terrane-app --features trial-nodes --test water_view
TERRANE_PACKAGE=HA1 tests/ui/_harness/run.sh tests/ui/water_view.jsonl
```
