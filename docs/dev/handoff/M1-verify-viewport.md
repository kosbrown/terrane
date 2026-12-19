# Handoff M1 verify viewport (adversarial verifier, lens "viewport")

Checked: default Isometric camera (orthographic, azimuth 45, elevation 35.264), orbit, pan, zoom,
presets, perspective switch, CDLOD levels, the L1 light kernels against analytic cases, viewport
responsiveness while the engine evaluates (preview ladder, 8K tiled rung), cancel on edit.
Machine: lavapipe (Mesa 25.2.8), Xvfb for tier B.

## Fixed (each with a test)

| Commit | Defect | Files (owner) |
|---|---|---|
| soft-shadow penumbra | The two-limb sweep interpolated the limb shadow heights; the upper limb's maximum is the ground just up-sun, so penumbrae came out nearly black (0.06 instead of 0.32 behind a 100 m wall, 2-degree disc). Now uses the elevation of the limbs' dominant occluders. Test `penumbra_follows_the_visible_part_of_the_disc`. | `terrane-light/src/sun_sweep.rs` (L1) |
| cancel on edit / fill | An edit's rung during a tiled fill left the fill busy forever ("Tiles 0 of 4", viewport busy); a late lower rung of the same request stopped the fill; a prepared scene compared layouts with the previous scene, not the renderer (0 of 16 pages resident after a fill); light/colour results of the seed terrain stayed as the filled rung's light maps. Three GPU tests in `render_bridge::tests`. | `terrane-app/src/render_bridge.rs` (A7) |
| Computing nodes | Nodes of a replaced or cancelled preview request stayed "Computing" forever. Test `a_cancelled_request_leaves_no_node_computing`. | `terrane-app-core/src/engine_bridge.rs` (A1) |
| UI-thread work | A 4096 rung (software caps) cost 212 ms on the UI thread when prepared (pages cut there) and 200-250 ms per frame of uploads; a mode change uploaded all colour pages in one frame (122 ms). Pages are now cut in the job, uploaded as texels (new additive `ViewRenderer::set_terrain_page_texels`) within a per-frame texel budget, colours coarsest first. Now 0.2 ms and 13-45 ms per frame. Tests `gpu_large_pages_upload_over_several_frames`, `texel_pages_render_like_field_pages`. | `render_bridge.rs` (A7), `terrane-view/src/renderer.rs`, `tests/render.rs` (V1) |
| perspective framing | The perspective Frame/preset used the bounding-sphere distance (terrain on ~55 % of the view width). Now the tightest distance that keeps the 8 box corners inside the 5 % margin. Test `perspective_frame_fills_the_view`; 3 lavapipe goldens re-blessed. | `terrane-panel-viewport/src/camera_ctrl.rs` (A7), goldens |

New UI script: `tests/ui/viewport_edit_cancel.jsonl` (edit + orbit during the 8K fill; passes in
tier A and tier B).

## Not fixed / not proved

- Applying light maps still converts the 2048-px AO and lit fields to R8 on the UI thread
  (38-57 ms once per sun or softness change at a 4096 rung, lavapipe). Needs a V1 API that takes
  prepared R8 maps.
- No crack test without skirts (V1 known issue). By inspection the forced edge morph and the
  position-only height function make shared edges identical; not proved pixel by pixel.
- `CameraState::frame` (panel) and `terrane_view::camera::Camera::frame` now differ for
  perspective (the renderer's is only used by tests and `Camera::isometric`).
- CDLOD uses `z_ref` (mid height) for the LOD metric, so close perspective views of high peaks
  get a coarser level than their true depth needs (design choice, not changed).

## Test commands

```
tools/agent-env.sh verify-viewport headless -- cargo test -p terrane-light -p terrane-panel-viewport -p terrane-app-core
tools/agent-env.sh verify-viewport app -- cargo test -p terrane-view -- --test-threads=1
tools/agent-env.sh verify-viewport app -- cargo test -p terrane-app --features trial-nodes -- --test-threads=1
TERRANE_PACKAGE=verify-viewport tests/ui/_harness/run.sh tests/ui/viewport_edit_cancel.jsonl
```
