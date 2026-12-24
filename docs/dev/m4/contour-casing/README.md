# Contour casing on the coloured drape

Review finding (low, docs/dev/handoff/M4-viewport-layers-ui.md section 9): the contour lines on
the coloured drape have no casing. A dark line is hard to read on a dark colour (shaded rock,
forest green).

## Change

`crates/terrane-view/shaders/overlay.wgsl`, `v2_overlays`:

- A light casing on both sides of the dark line: half width + 0.9 px, colour (0.85, 0.85, 0.82),
  opacity 0.55 (values of the handoff patch).
- The dark line does not change. The crowd fade stays `smoothstep(2, 4)` (the handoff patch
  used `smoothstep(4, 7)`; that removed many lines in the default views, see below).
- The casing has its own fade. It shows only where the lines are about 7 px apart or more
  (`smoothstep(6, 9)`), measured with fwidth of the height and with `v2_dh_coarse`: the height
  change on both sides of the pixel, two page levels above the pixel's level (4 x 4 pixels).
- The casing also needs `dh` (fwidth of the height) to be about equal to the coarse value
  (ratio 0.4 to 2.5). On rough ground, on small hill tops and on terrace steps the two do not
  agree, and there the line spreads or breaks up.
- `v2_overlays` gets `dxy` (fwidth of the ground position) and the pixel level from its two
  callers (`v2_finish`, `fs_flat`).

Why not the patch as it was: in the zoomed-out views (Glacial Valley isometric and top) the
patch showed many light specks on the green and rock areas and removed the dense contour bands
on the slopes. With fwidth alone as the gate, there were still many specks. The coarse slope
removed most of them, and the ratio gate removed some more.

## Sheets (before = the HEAD shader, last changed in d0861a0; after = this change)

Captured with a tier A UI script (Canyon, Glacial Valley; Contour overlay on; isometric, top,
top zoomed in; dark and light theme). Each row: viewport before | after | diff.

- `app-canyon_color.png`: contours on the Canyon colour drape.
- `app-canyon_grey.png`: contours on the grey base (Color off).
- `app-glacial_color.png`: contours on the Glacial Valley colour drape (snow, rock, forest).
- `app-canyon_topographic.png`: Topographic display mode. No change (0 pixels differ in the
  viewport): Topographic draws its own lines.
- `golden-contour_overlay_iso.png`, `golden-slope_mask_contours_persp.png`: the two re-blessed
  terrane-view V2 goldens (3x). The diff is the casing alone (the outer contour ring and the
  dome top).

## What we saw

- Zoomed in: the lines are easier to read on dark rock, shaded slopes and green. On snow and
  light sand the casing is almost not visible; the dark line stays readable there as before.
- The line width does not change. The casing adds about 1 px of light rim on each side.
- Light and dark app theme: the viewport is the same (the theme does not change the drape).
- Known limit: zoomed out on rough or terraced ground (Glacial Valley forest, the Canyon rim and
  the foot of the canyon wall), some short line pieces get a light rim. Before, these pieces
  were dark on dark and almost not visible. There are fewer of them than with the patch.
- `flat2d_tiling` (named in the handoff) does not change: its contours are too close for the
  casing.

## Review fixes

Two review findings on the change above.

1. Performance (important). `v2_dh_coarse` read the height 5 times for each fragment (5
   page-table reads and 20 texel loads, more when a page is not resident). The contour pass took
   about 36 ms in place of about 25 ms.
2. Speckle (medium). On Island and Coast, zoomed out (default isometric view and top view), the
   casing made a dotted light rim along the shoreline and on the shelf contours under the sea.

Fix (`overlay.wgsl`, `v2_overlays`):

- `v2_dh_coarse` and the ratio gate (`even`) are removed. The casing reads no more heights than
  the dark line. `v2_overlays` gets the pixel level again, but not `dxy`.
- New gate by zoom: the casing shows only where a pixel is about as small as a terrain pixel or
  smaller. Full casing at page level -0.5 of the pixel size (0.7 terrain pixel), no casing at
  0.5 (1.4 terrain pixels) (`CONTOUR_CASING_LEVEL_FULL`, `CONTOUR_CASING_LEVEL_NONE`). On larger
  pixels the terrain changes from pixel to pixel, the lines break up into short pieces, and a
  casing around them shows as light specks. The room gate (lines about 7 px apart or more, by
  fwidth of the height) does not change.
- In perspective views the casing fades out with distance, where the pixels get larger than a
  terrain pixel.

Timing (`software_frame_times_of_the_features`, 400 x 250, median of 6 frames, 3 runs each,
machine load 2 to 4, noisy):

| shader | contours (ms) |
|---|---|
| no casing (d0861a0) | 26.0, 24.1, 23.7 |
| 5-tap casing (3808c24) | 34.8, 38.3, 35.6 |
| review fixes | 28.3, 27.4, 27.7 |

The gate by zoom reads no height. The remaining difference to "no casing" is in the noise of the
machine (the "terrain" pass, which does not change, moved by 3 to 5 ms between runs).

Goldens (terrane-view tests/golden/v2):

- `contour_overlay_iso`, `slope_mask_contours_persp`: re-blessed. In these small views a pixel is
  about 1 terrain pixel, so the casing is weaker (iso) or shows only near the camera (persp).
- New `contour_casing_top_near`: top view zoomed in on the hill (a pixel is about 1/3 of a
  terrain pixel). The test also asks for more than 200 pixels that are lighter than the drape
  without contours, so the casing has a check of its own.

Sheets (before = 3808c24, after = the review fixes; tier A UI script, Contour overlay on):

- `fix-app-island.png`: Island and Coast isometric, top, coast, zoomed in. The light rim and the
  specks on the coast and the shelf are gone. Zoomed in, the casing stays.
- `fix-app-island_off_on.png`: Island and Coast isometric with the Contour overlay off and on.
- `fix-app-glacial.png`, `fix-app-glacial_zoom2.png`: Glacial Valley. Zoomed out, no casing (and
  no specks on the forest and the snow). Zoomed in more, the casing shows.
- `fix-app-canyon.png`: Canyon. The specks on the rim and at the foot of the wall are gone. In
  the zoomed-in top view the casing stays, a little weaker.
- `fix-golden-*.png`: the goldens (3x), before | after | diff, and the new golden.

Changes to "What we saw" above: the known limit (light rims on rough or terraced ground, zoomed
out) does not apply now: zoomed out there is no casing. The casing now helps only in zoomed-in
views. Zoomed out, a dark line on a dark drape is as hard to read as before the casing.
