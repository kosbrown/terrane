# Handoff: Topographic display mode (M2.5, user request 2026-12-20)

The user asked for a "Topographic" viewport look ("one of my favourite viewport look is the
topographic") as a new display mode. View > Display mode now lists **Topographic** right after
Height ramp (View tab, viewport context menu and every list built from `DisplayMode::ALL`).

## What changed

- `crates/terrane-color/src/topographic.rs` (new): the topographic colours (paper, land tint
  stops, tint mix, sea, contour and index contour colours and opacities, depth, coast, water,
  water line, grid, text) and `land_gradient()`. One place for both users: terrane-view must not
  depend on a node pack, and both already depend on terrane-color.
- `crates/packs/terrane-pack-carto/src/style.rs`: the Map Sheet's "topographic" style reads those
  constants (same values: Map Sheet output is bit-equal; carto tests pass).
- `crates/terrane-view`:
  - `src/topographic.rs` (new): `TopographicLook` (land tint table of 16 entries sampled from the
    Oklab gradient and mixed over the paper, sea, contour colours), `TopographicLevels` (sea
    level, land range from sea level up, depth span), the uniform block.
  - `shaders/topographic.wgsl` (new, composed after overlay.wgsl): `v2_topographic`.
  - `src/modes.rs`: `DisplayMode::Topographic` (shader id 8, label "Topographic", after
    HeightRamp in `ALL`), `DisplaySettings::map_look`, `DisplaySettings::sea_level_m`,
    `DisplaySettings::shading()`, flag `WATER_TINT`, the `topo` block in `FeatureUniform`.
  - `shaders/overlay.wgsl`: the `Topographic` block in `Features`, `MODE_TOPOGRAPHIC`,
    `FLAG_WATER_TINT`, a `v2_line_alpha` helper (the Contour overlay uses it, same maths),
    `case 8u` in `v2_finish`, the map look in `fs_flat`. `v2_finish` takes the pixel's
    fractional page level `pixel_level` (terrain.wgsl passes it; the normal's level is its floor).
  - Cargo: dependency on terrane-color; dev-dependency on naga (shader validation test).
- `crates/panels/terrane-panel-viewport/src/view_tab.rs`: `DisplayMode::Topographic` (serde
  `topographic`), `ViewOptions::map_look` and the "Map look" checkbox (enabled in Flat 2D only,
  like Tiling preview).
- `crates/terrane-app/src/render_bridge.rs`: Topographic maps onto the renderer's mode; light maps
  (AO only, no shadow map); no colour pages; `view_settings` takes the world sea level (times the
  exaggeration) and passes the map look in Flat 2D.
- `docs/PLAN.md` and `docs/plan.json` (`planMarkdown`): the display mode list; `view` depends on
  core and color. `docs/plan.html` does not list the display modes.

## The look (per pixel)

1. **Tint** by a generalised height (three page levels above the pixel's, 8 x the pixel size, a
   4-sample tent; the level is fractional and blends two page levels with `height_lod`, so lines
   do not jump where the pixel size crosses a page level in perspective or while zooming): land from sea level (or the lowest height) to the top through the Map Sheet's
   land tint over the paper; tint mix 0.85 instead of the sheet's 0.55, which looked washed out on
   screen. Below the world sea level: the sea tint by depth (pale blue). With View > Water on and a
   water depth shown: the water blue (and in 3D the water surface draws as usual on top).
2. **Relief** on land: the Map Sheet's three-light hillshade (45 degrees elevation, lights 60
   degrees apart around the sun's azimuth, so the View tab's sun azimuth turns it), weight 0.6,
   brightening capped at +12 % so pale tints do not clip to white, times 30 % of the AO.
3. **Contours** in brown every contour interval (`ContourStyle`, auto: about 20 lines over the
   height range); every `major_every` (5) line wider (2.4 vs 1.4 screen pixels) in the darker
   index colour; blue depth lines under the sea; the coastline (2 px). Widths are in screen
   pixels (the uniform carries the render scale) and lines are drawn by their pixel coverage (a
   one-pixel box filter), so in software mode (render scale 0.5) a thin line draws fainter
   instead of twice as wide. Lines fade where they crowd closer than 3 to 6 screen pixels and on
   flat ground at a contour height. The Contour overlay switch (`contours.always`) does not
   add its own lines in this mode.

Colours are display-linear (no tone curve, no fog or aerial perspective), so every camera preset
shows the same map colours; the Top preset reads as a flat map.

## Flat 2D

Flat 2D is its own pass (`fs_flat`) and always shaded like Lit. The smallest clean change: a
**Map look** option of Flat 2D (`ViewOptions::map_look` -> `DisplaySettings::map_look`).
`DisplaySettings::shading()` returns Topographic for Flat 2D with the map look, its shader id goes
to the uniform, and `fs_flat` calls the same `v2_topographic`. Flat 2D keeps its tiling preview
and picking; without the map look it is unchanged (golden `flat2d` still matches). A separate
mode "Topographic 2D" was not added: it would double the mode list for one projection.

## Tests (2026-12-21, lavapipe; numbers before the review fixes, see below for after)

- terrane-view: lib 67 passed (new: menu order after Height ramp, label and shader id, shading of
  Flat 2D, own contours, `scene_module_parses_and_validates` (naga), WGSL mode numbers, the
  topographic module's tint table, levels and uniform); features 11 passed (new
  `topographic_goldens`: `topographic_iso`, `topographic_top`, `flat2d_map_look`, blessed alone,
  manifest unchanged; every older golden matches); render 11 passed.
- terrane-panel-viewport 68 passed; terrane-app 65 + 2 + 1 + 1 passed; terrane-color and
  terrane-pack-carto passed. clippy `-D warnings` clean on all five crates; rustfmt; `xtask names` ok.
- UI scripts (`tests/ui/_harness/run.sh`, tiers A and B): new `viewport_topographic_golden.jsonl`
  (goldens in `tests/ui/golden/viewport_topographic/<a|b>/`) ok; `viewport_terrain`,
  `viewport_navigate`, `water_view` ok. `viewport_presets_golden` FAILS on both tiers (1.49 % of
  pixels > 12 on `orthographic_isometric_sw`): the goldens still show the box side walls that
  commit d30437f ("show the terrain as a surface, without box side walls") removed; the
  difference is exactly the side walls. Not caused by this change, not reblessed here.

## Review fixes (2026-12-21, commit "Viewport: Topographic mode review fixes")

- Lines and tints follow a height blended between two page levels (fractional level), not one
  whole level per pixel: no more breaks or blobs at level seams in perspective (checked with a
  zoomed perspective view of HR6).
- Line widths and crowd thresholds in screen pixels, coverage-drawn lines: at the whole-terrain
  framing in software mode the plain contours now show as thin lines between the index lines
  instead of fading to specks.
- One way to do a thing: `terrane_color::topographic` now also holds `DEPTH_CONTOUR_ALPHA`,
  `MIN_DEPTH_SPAN_INTERVALS` and `depth_span()`, used by the Map Sheet and the viewport (Map
  Sheet output bit-equal); the viewport's tint mix is `SCREEN_TINT_MIX`. The CPU-only
  `TopographicLook::land_tint` is gone; a test checks the WGSL table size against `LAND_STOPS`.
- `topographic_goldens` split into `topographic_iso_and_top_goldens`,
  `topographic_shows_the_sea_below_sea_level` and `flat_2d_map_look_golden`.
- The new renderer goldens and the `viewport_topographic` UI goldens were re-blessed (only
  those); every older golden matches.
- Tests after the fixes: terrane-view lib 68, features 13, render 11 passed; terrane-color and
  terrane-pack-carto passed (Map Sheet goldens unchanged); terrane-panel-viewport 68,
  terrane-app 65 + 2 + 1 + 1 passed; clippy `-D warnings` and rustfmt clean; `xtask names` ok.
  UI tiers A and B: `viewport_topographic_golden`, `viewport_terrain`, `viewport_navigate`,
  `water_view` ok; `viewport_presets_golden` still fails only on the old side-wall goldens.

## Known limits

- The contour interval is the global auto interval (about 20 lines over the height range), not
  adapted to the zoom.
- Index lines still break for a few pixels where they run along flat ground at their own height
  (the flat-ground fade, as in the Contour overlay).
