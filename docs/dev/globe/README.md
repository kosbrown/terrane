# Globe view

The Globe view is an option of the 3D viewport. It wraps the terrain onto the outside of a
globe. Use it with a planet map: an equirectangular map that is two times as wide as it is high
(2:1). The design is in [design.md](design.md).

![Flat view and Globe view of the same planet, with the poles and the date line](before-after.png)

Video: [globe.mp4](globe.mp4) (12 s, one turn round the planet).

## How to use

1. Make a planet map. Use the Equirectangular kind of Generate heightmap, the Planet / Material
   Tile template, or a Sphere Noise node on a 2:1 world.
2. Switch the Globe view on. Do one of these steps:
   - Click View > Globe.
   - Push Alt+G.
   - Click Globe in the viewport toolbar.
   - In the inspector, open the View tab and click the Globe switch.
3. Move the camera:
   - Drag to turn the globe.
   - Scroll to come closer or to go away.
   - Double-click a point to go to it.
   - Push F (Frame) to see all of the globe again.
   - Push 5 for the north pole and 8 for the south pole. The other number keys go to the
     other camera presets.
4. Set the relief. In the View tab, the Auto switch is on by default: the heights then take
   3 % of the globe radius, and the Relief slider shows that value. Switch Auto off to set the
   Relief slider (x0.01 to x1000). The slider starts at the Auto value, so the globe does not
   change when you switch Auto off. The Globe section is at the end of the View tab: scroll
   down to see it.
5. Push Alt+G again to go back to the flat view. The flat camera does not change.

The project keeps the Globe switch, the relief and the globe camera. When you open the project
again, the viewport shows the same globe.

### What the globe shows

- The west edge of the map is longitude 180 W and the east edge is longitude 180 E. The south
  edge is the south pole and the north edge is the north pole.
- The globe radius is the map width divided by 2 pi. One metre at the equator is one metre of
  the map.
- The date line has no crack and no step. All the vertices of a pole row are one point, so the
  poles have no hole.
- The Water layer shows the sea as a shell at the radius of the sea level.
- The colour layers, the mask, the contours and the draped points and paths stay at their
  place on the map. Paths and grid lines are cut into pieces of 1 degree, so they follow the
  curved surface.
- The sun follows the view: the lit side is always the side that you look at.
- A map that is not 2:1 also wraps, but the shapes are stretched. The viewport toolbar then
  shows the hint "Best with a 2:1 planet map".

### Limits

- Only the Navigate tool works on the globe. Move, Rotate, Scale, Path, Paint and Region edit
  in flat map metres. They are disabled and say "<Tool>: not in the Globe view.".
- The Globe view does not work in the Flat 2D display mode ("Globe: not in the Flat 2D display
  mode.").
- Shadows are not drawn on the globe (the shadow map is for the flat map). The View tab says
  "Not in the Globe view." under Shadows.
- The background is the plain viewport colour. There is no sky, no atmosphere and no stars.
- The sun follows the view. A fixed sun (day and night) is not in this work.
- The camera always looks at the centre of the globe. You cannot look along the horizon.
- The exporters do not make a globe mesh. The Globe view is a way to look at the terrain; it
  does not change the nodes, their ports or their results.

## Names

These names are in `docs/names.md`, row "Globe view (new)". The owner approved them on
2026-12-25.

| Where | Name |
|---|---|
| View menu item, viewport toolbar button, View tab section and switch | Globe |
| Action id, shortcut | `view.globe`, Alt+G |
| Command palette text | Wrap the terrain onto a globe. |
| View tab slider (Auto is reused) | Relief |
| Hint in the viewport toolbar | Best with a 2:1 planet map |
| Disabled and toast texts | Globe: not in the Flat 2D display mode. / <Tool>: not in the Globe view. / Relief: set by Auto. |
| Caption under Shadows | Not in the Globe view. |
| Gesture hints | Drag to turn the globe · Scroll to zoom · Double-click to go to a point |
| Camera caption | Camera: globe, longitude 30° E, latitude 20.0° N |
| Hover texts | Wraps the terrain onto a globe. / Wraps the terrain onto a globe (Alt+G). / Sets the relief so the heights take 3 % of the globe radius. |
| Project settings | `viewport.view.globe`, `viewport.view.globe_relief`, `viewport.globe_camera` |
| Probe | `/panels/viewport/globe` |

## Tests

- **The flat view does not change.** Every flat golden of `crates/terrane-view/tests/render.rs`
  and `features.rs` also has a BLAKE3 hash in `tests/golden/flat-hashes.txt`. The hashes were
  recorded on main without the Globe view. Every flat render gives the same bytes.
  `the_flat_view_is_the_same_before_and_after_a_globe_render` checks that a globe render
  leaves no state behind.
- **Globe maths** (`crates/terrane-view/src/globe.rs`, unit tests): the corners of the map are
  the poles and the date line, the east edge is the west edge bit for bit, the pole rows are
  one point, the local frame, the normals, the Auto relief, the patch bounds, the horizon test,
  the camera and picking.
- **Globe renders** (`crates/terrane-view/tests/globe.rs`, software adapter): no hole from any
  side, colour pages keep their place, no colour or shading step at the date line, the sea
  shell is the Water layer, no second sea layer and no background at the edge of the globe,
  picking, a smooth outline without multisampling, two goldens (`tests/golden/globe/`) and a
  frame time test.
- **Panel** (`terrane-panel-viewport`, kittest): the Globe action, the saved globe camera, Flat
  2D keeps the globe off and says why, the Globe view ends other tools, drag, scroll and
  double-click move the globe camera, the Globe section in the dark and the light theme, Auto
  off keeps the relief on screen, the View tab scrolls to the Globe section in a short window,
  the Globe item and the 2:1 hint are in the viewport toolbar.
- **Menu** (`terrane-app-core`): the View > Globe item follows the stored view.
- **App** (`terrane-app`): the render bridge draws, reports and picks the globe; draped lines
  are cut for the globe.
- **UI scripts** (`tests/ui/`, tier A and tier B): `globe_view.jsonl` (Alt+G, drag, scroll, both
  poles, save and open again, the hint on a square terrain, back to the flat view) and
  `globe_controls.jsonl` (View > Globe, the toolbar item, Frame, Auto and Relief, the light and
  the dark theme). `crates/terrane-app/tests/globe_view.rs` runs `globe_view.jsonl` and checks
  the screenshots.
- **Look sheet and measurement** (`crates/terrane-view/tests/globe_look.rs`, ignored by
  default): the pictures of this page, the video frames and the frame time on a large map.

### Outline

The software adapter draws without multisampling, so the outline of the globe against the
background was a staircase. The shaders now give each fragment near the outline a coverage
(`globe_edge_coverage` in `shaders/globe.wgsl`): how far its view ray, past the fragment, dips
under the outer surface (the ground, or the sea where it is drawn), in pixels. The terrain pass
of the Globe view and the sea shell blend with that coverage, so the outline pixels are partly
globe and partly background, also where mountains make the outline. The flat and 3D views do
not use it. `the_outline_is_smooth_without_multisampling` measures 720 rays across the outline:
13 % were soft before, 96 to 99 % are soft now.

### Frame time

Software adapter (lavapipe, 2 threads), 800 x 500, Caps::software with the triangle budget of
the UI harness:

Map 4096 x 2048 pixels (Sphere Noise, 8192 m wide). Measured on a machine with other jobs running:

| Target | Flat view | Globe view | Nodes, triangles |
|---|---|---|---|
| 200 x 125 | 8.8 ms | 23.0 ms | 1 and 8 nodes |
| 800 x 500 | 74 to 87 ms | 110 to 142 ms | 8 nodes, 65,536 triangles |
| 1600 x 1000 | 226 ms | 302 ms | 8 nodes, 65,536 triangles |

Measured again at 800 x 500 after the smooth outline, four runs each on a busy machine: before
it, flat 70 to 100 ms and globe 95 to 123 ms (1.0 to 1.8 times); with it, flat 73 to 102 ms and
globe 130 to 143 ms (1.3 to 1.9 times). The outline adds work only to the pixels in a thin ring
at the edge of the globe.

At 800 x 500 the Globe view takes 1.3 to 1.9 times the time of the flat view. The design target
is 1.5 times; the measurement is not stable enough to say more. The globe shader does more work
for each pixel (the sphere frame and the seam and pole blends). With a hardware adapter both
views are far below the frame budget. To measure again:

```text
terrane eval planet.terrane --node form3d.sphere_noise --res 4096 --out height4096.exr --no-hillshade
TERRANE_GLOBE_TIME=<path>/height4096.exr TERRANE_GLOBE_TIME_WIDTH_M=8192 \
  cargo test -p terrane-view --test globe_look globe_frame_time -- --ignored --nocapture
```
