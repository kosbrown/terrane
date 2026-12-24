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
