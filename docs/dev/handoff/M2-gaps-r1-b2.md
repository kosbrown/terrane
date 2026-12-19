# Handoff M2 gaps, round 1, batch 2 (N06, N16, GP2)

Three definition-of-done gaps closed. Commits: "M2 gaps: ..." (one per gap).

## 1. N06 Surface Style: Expand replaces the node and rewires it

Plan 3.6: Expand "returns a GraphPatch that replaces the node by the equivalent chain". Before,
the action did not know its own node, so it returned the unwired chain and the app put it next
to the node.

- **Contract (additive, change log row 13 of `docs/node-contract.md`).** `ActionCtx::target:
  Option<ActionTarget>` with `ActionTarget { node: NodeId, graph: Arc<GraphDoc> }`, the helpers
  `ActionCtx::node()` and `ActionCtx::graph()`, and the builder
  `MemBackend::with_action_target(node, graph)`; `MemBackend::run_action` hands it to the action.
  `None` when the caller does not give it (old callers and tests are unchanged).
- **Pack.** `SurfaceStyle::run_action("expand")` returns `expand_replacement(graph, node)` (chain
  with fresh ids, the `height` input into the first stage, `mask` into every stage, every wire
  out of the node from the last stage, the node removed) when it has a target, else the old
  unwired `expand_patch`. A target that is not a Surface Style node is an error.
- **App.** `terrane-app-core/src/node_actions.rs::start` gives the action its node and a copy of
  the snapshot's graph. `apply_result` was already right for a replacement patch (fresh ids only
  for clashing `AddNode` ids; positions set by the pack are kept): one undo step.
- **CLI.** `terrane eval --action` gives the target too, so the printed patch is the replacement.
- Tests: `terrane-core` `ctx::tests::action_target_reaches_the_action`; surface
  `surface_style::tests::expand_action_replaces_its_node_when_it_knows_it`; app-core
  `node_actions::tests::expand_replaces_the_node_and_rewires_it` (runs the real action through
  `start`, applies the result as the app does, checks the node is gone, input, output and stages
  are wired, `GraphDoc::check` is clean, and undo restores the graph).

## 2. N16: default display gradients are used by the viewport

Plan 3.16: a default display gradient for each standard output.

- `terrane-pack-datamaps::display::display_rgba(output, &Field) -> Option<Vec<u8>>` (new): RGBA8
  sRGB of a field through the output's default display (gradient through a 1024 LUT over 0..1 for
  masks and the finite min..max for other kinds; `flow_dir` through the Direction Hue table,
  faded to grey toward zero length). `None` for outputs without a display or fields that do not
  fit (colour fields, a one-channel `flow_dir`).
- `terrane-nodes` re-exports the module as `terrane_nodes::data_display` (the app does not
  depend on packs directly).
- `terrane-app/src/render_bridge.rs`: `output_colors_for(port, f)` (default display, else the
  old grey) and `prepare_scene_for(shown, port, ..)`; `RenderBridge::show_rung_of(.., port, ..)`
  (added by batch 1 for the V2 overlays; the app reaches it through `show_output` with the viewed
  output's port) now prepares the scene with that port. `prepare_scene` keeps its signature
  (port "": grey as before; test only in the binary).
- Tests: datamaps `display::tests::display_rgba_follows_the_gradient_and_the_hue`; app
  `render_bridge::tests::standard_outputs_take_their_default_display` and
  `gpu_a_standard_output_is_drawn_with_its_gradient` (lavapipe, Albedo: the `snow_depth` image
  differs from the grey one).
- Not done: the inspector thumbnails (no thumbnail of data outputs exists yet), and a `MaskSet`
  output (`Data::Masks`) shows its first map in grey (its port id is not a standard output).

## 3. GP2: the measured cost model is installed

The app and the CLI now use the stored calibration.

- `terrane-gpu::calibrate::install(&WgpuExecutor, Option<&GpuStore>) -> Installed { cost,
  calibration, bench_report, store_error }` (+ `is_measured()`, `note()`): loads the adapter's
  record once; a usable calibration gives `MeasuredCost` and its strip height (hardware only,
  `apply_strip_rows`), else `StaticCost`; a bad file is reported and ignored.
- `WgpuExecutor::set_bench_report(bool)`; `status().bench_report` reports it (was always
  `false`).
- `terrane-app-core::ctx::ComputeHandles` gets `cost: Arc<dyn CostModel>`, `ComputeHandles::new`
  (static model) and `with_cost`; `setup(policy)` uses it. Literal constructions in
  `engine_bridge.rs` and `terrane-panel-sidebar/src/statusbar.rs` tests now use `new` (edits in
  files of A3/A4 owners, test code only).
- `terrane-app/src/gpu.rs::open_compute` opens the store once, calls `install`, logs the note
  ("compute: cost model measured|static (...)"), and hands the store to the self-test.
- `terrane-cli` `gpu_setup` calls `install` with `GpuStore::from_env()` (read only).
- Calibration itself still runs only when called (GP6 `terrane gpu bench`, M3); with no stored
  calibration the static rule stays, as before.
- Tests: `terrane-gpu/tests/policy.rs::install_gives_the_engine_the_stored_calibration`
  (lavapipe: none / empty / stored / bench report / bad file); app
  `gpu::tests::a_stored_calibration_gives_the_engine_the_measured_cost_model` (a stored
  calibration that favours the CPU turns the Auto plan of Basic Noise at 2048 px from GPU to
  `CpuReason::Cost`).

## Edits outside owned files

`crates/terrane-core/src/ctx.rs`, `docs/node-contract.md` (row 13),
`crates/terrane-app-core/{Cargo.toml (dev-dep terrane-pack-surface), src/ctx.rs,
src/node_actions.rs, src/engine_bridge.rs}`, `crates/terrane-cli/src/{main.rs, cmd/eval.rs}`,
`crates/terrane-app/src/{gpu.rs, render_bridge.rs}`, `crates/terrane-nodes/src/lib.rs`,
`crates/panels/terrane-panel-sidebar/src/statusbar.rs` (test), `crates/terrane-gpu/src/
{executor.rs, calibrate.rs}`, `crates/terrane-gpu/tests/policy.rs`, `Cargo.lock` (one line).

## Test commands

```
source tools/agent-env.sh M2-gaps headless
cargo test -p terrane-core --lib ctx::
cargo test -p terrane-app-core -p terrane-pack-surface -p terrane-pack-datamaps -p terrane-nodes
tools/agent-env.sh M2-gaps gpu -- cargo test -p terrane-gpu --test policy -- --test-threads=1
xvfb-run -a tools/agent-env.sh M2-gaps app -- cargo test -p terrane-app --bin terrane-app -- render_bridge:: gpu::tests::a_stored
```
