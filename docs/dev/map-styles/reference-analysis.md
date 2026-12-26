# Map styles: analysis of the two reference pictures

The owner gave two pictures of the same archipelago, 2000 x 2000 px, as the target of the map
styles work: a **natural** colour map and an **inverse greyscale** map (dark land, light water).
The pictures are the owner's and are **not** in the repository; this page keeps only numbers and
descriptions. Side-by-side comparisons stay outside the repository.

Method: Python with numpy and Pillow (`tools/map-styles/map_stats.py`, the same script that the
Match phase runs on our renders, design part G), plus a first exploratory pass with the same
helpers. Colours are sRGB 0..255; L\*a\*b\* is CIE 1976 (D65). "px" is a pixel of the 2000 px
picture; "% of width" is relative to the picture width. Directions: 0 degrees is up (north), 90 is
right (east).

## 1. Natural reference

### 1.1 Overall

| Measure | Value |
|---|---|
| Land share | 0.348 |
| Sea share | 0.651 |
| Lake share (saturated bright blue) | 0.0009 (about 3,600 px, largest lake about 22 px across) |
| Global k-means (k = 10, RGB), by share | (1,15,43) 0.21, (0,31,66) 0.15, (1,38,71) 0.12, (1,20,54) 0.12, (118,117,56) 0.11, (146,141,82) 0.09, (82,85,36) 0.06, (2,28,60) 0.06, (41,43,20) 0.04, (181,171,121) 0.04 |

The picture is two families of colour: very dark, saturated blue water (red channel near 0) and
olive-green land with strong relief shading. There is no outline at the coast: land at 1 px from
the water is a mixed (61,72,63), at 2 px (101,108,74), at 3 px already land colour (115,119,67).

### 1.2 Sea

The sea is dark blue, R about 0, with large soft cloud-like variations of lightness that look
like a depth map of a noisy sea floor, not like noise laid on top.

| Distance to the coast (px) | Median L\* | Mean RGB |
|---|---:|---|
| 4 - 16 | 9.3 | (2, 26, 61) |
| 16 - 32 | 11.4 | (1, 28, 62) |
| 32 - 64 | 11.0 | (1, 27, 60) |
| 64 - 128 | 9.6 | (1, 25, 57) |
| 128 - 256 | 7.9 | (0, 25, 56) |
| 256 - 512 | 5.4 | (0, 22, 53) |
| more than 512 | 4.7 | (0, 14, 42) |

- **Shelf band**: a weak lighter band from about 16 to 64 px (0.8 to 3.2 % of the width) off the
  coast, about 1.5 to 2 L\* lighter than the sea at 64 - 128 px. The open sea darkens slowly
  further out (L\* 11 to 4.7). The shelf is *not* a bright turquoise band: it stays dark blue.
- **Sea lightness**: L\* p1/p25/p50/p75/p99 = 3.5 / 5.3 / 8.7 / 11.8 / 15.1. The darkest value
  (L\* 3.5, about (0,11,39)) is a floor that many pixels reach (a clamped end of the ramp).
- **Sea clusters** (k = 5): (0,11,39) 0.08, (1,16,45) 0.25, (1,21,55) 0.19, (1,31,65) 0.28,
  (1,37,71) 0.20.
- **Cloud size**: horizontal autocorrelation of the open sea (more than 96 px off the coast):
  0.95 at 16 px, 0.77 at 64 px, 0.59 at 128 px, 0.42 at 256 px: very low-frequency
  (features of 10 to 20 % of the width). Detail finer than 3 px is almost absent (high-pass
  std 0.16 L\*): the sea is smooth.

### 1.3 Lakes and rivers

- **Lakes**: saturated bright blue, mean (37,140,224), std (12,17,27); a 2 px rim of
  (53,109,134) blends into the land. Lakes are much lighter and more saturated than the sea
  (L\* about 56 against 9): they read as "fresh water", the sea as "deep water".
- **Rivers**: thin, low-contrast blue-green lines, mean (82,119,120), L\* 47, a\* -12, b\* -5;
  1 to 2 px wide (half-width p50 1 px, p99 2 px); about 0.05 % of the land by the strict colour
  test. They follow valley floors and reach the coast; they are visible but quiet.

### 1.4 Land colour

Land lightness L\* p1/p5/p25/p50/p75/p95/p99 = 5.4 / 11.4 / 36.5 / 48.9 / 56.8 / 68.7 / 78.4.

Land k-means (k = 8, Lab) from dark to light, share of land:

| Lab | RGB | Share | Reading |
|---|---|---:|---|
| (12, -1, 3) | (32,32,27) | 0.09 | shadow sides of mountains |
| (24, -7, 22) | (57,60,24) | 0.10 | dark valley and forest green |
| (39, -9, 31) | (92,94,38) | 0.16 | olive green in half shade |
| (45, -1, 13) | (113,105,85) | 0.06 | grey-brown rock and dry ground |
| (50, -12, 39) | (119,122,49) | 0.16 | grass green |
| (54, -6, 30) | (136,130,76) | 0.24 | lowland olive (the main colour) |
| (63, -14, 46) | (155,158,68) | 0.09 | lit yellow-green slopes |
| (68, -2, 26) | (178,164,118) | 0.10 | lit tan: dry lowland and lit rock |

Relief classes (the local spread of lightness in a 16 px window, after a 3 px blur; lowland
below 5, hills 5 to 10, mountains 10 and more):

| Class | Share of land | Mean RGB | Mean Lab | Clusters (Lab, share) |
|---|---:|---|---|---|
| Lowland | 0.15 | (131,126,69) | (52, -6, 31) | (33,-7,31) 0.13, (50,-6,31) 0.44, (54,-11,40) 0.16, (63,-4,28) 0.28 |
| Hills | 0.40 | (119,117,60) | (48, -8, 31) | (22,-5,17) 0.14, (43,-10,33) 0.37, (59,-14,44) 0.21, (59,-3,26) 0.28 |
| Mountains | 0.45 | (103,101,57) | (41, -6, 24) | (13,-2,5) 0.21, (34,-7,23) 0.25, (52,-10,37) 0.37, (64,-1,24) 0.17 |

- **Lowland** is olive with lighter tan patches (dry ground, about 28 %) and darker green
  patches: no flat single colour.
- **Rock**: only on the steep high ground. Lit rock is a pink-brown (157,137,118), Lab
  (58, 5, 14), about 2 to 4 % of the land; the hue (a\* > 0) is clearly warmer than the greens.
  Low-chroma grey ground (C\* < 10) is about 2 %. Most steep slopes keep a green cover: the
  colour mostly follows *altitude and slope together*, green to quite high, rock on the ridges.
- **Snow**: none.
- **Green dominates**: hue 95 - 140 with C\* > 20 is 74 % of the land; olive-yellow 8 %;
  tan-brown 2.5 %; pink rock 1 %; shadow (L\* < 25) 13.6 %.

### 1.5 Relief shading

- **Light direction**: lit relief pixels have their shadow on the far side most often for light
  from **40 to 60 degrees** (north-east, upper right); the score falls to its lowest for 130 to
  150 degrees and 300 degrees. Best estimate: azimuth **50 degrees**. Looking at the mountains
  agrees: dark faces on the west and south-west, lit pink-brown faces on the east and
  north-east.
- **Strength**: very strong. Shadow faces reach L\* 7 to 13 (near black, slightly olive
  (30,32,20)); 13 % of the rugged land is darker than L\* 20. Lit faces reach L\* 65 to 70.
  The mountain lightness spans p5 9.6 to p95 69.6 L\*. This is more than a soft map hillshade:
  it is close to a low sun with a dark ambient (no sky fill in the shadows).
- **Occlusion**: valley floors between ridges are darker than open lowland of the same colour
  (the dark green cluster of the hills): ambient occlusion or a valley-darkening term is part of
  the look.
- The lowland is lit almost evenly (it is flat).

### 1.6 Fine texture

- A fine, speckled grain on all land, like small trees and bushes seen from above: high-pass
  (minus a 2 px blur) std about 8 L\* over the lowland relief class. On the flattest ground
  (the speckle alone) the std is 2 to 4 L\*, with dark specks of 1 to 2 px.
- Mountain slopes show fine gully detail (erosion lines) at 2 to 6 px.
- The sea has no fine grain (std 0.16 L\*).

## 2. Inverse greyscale reference

### 2.1 Overall

| Measure | Value |
|---|---|
| Colour | pure grey (R = G = B in every pixel) |
| Land share (3 px blur below grey 110) | 0.346 |
| Water share (above 150) | 0.638 |
| Between (coastline stroke and its soft edges) | 0.016 |
| Grey histogram | two clear peaks: land 32 - 64, water 176 - 224; a small plateau 104 - 150 (stroke, rivers) |

The geography is the same archipelago as the natural reference.

### 2.2 Land: dark, mottled

| Measure | Value |
|---|---|
| Grey p1/p5/p25/p50/p75/p95/p99 | 30 / 35 / 43 / 49 / 56 / 66 / 94 |
| Mean, std | 50.5, 12.2 |
| Autocorrelation (2, 8, 32, 64, 128 px) | 0.66, 0.37, 0.17, 0.09, 0.06 |
| Detail finer than 1 / 3 / 8 px (std) | 5.0 / 7.4 / 9.6 |

The land is a dark stone-like mottle: noise at several scales at once, with a strong fine part
(much of the variance is below 8 px) and soft blotches of 30 to 60 px. It has no relief
shading. The 99th percentile (94) comes from the rivers and the inner glow of the coast.

### 2.3 Water: light, cloudy

| Measure | Value |
|---|---|
| Grey p1/p5/p25/p50/p75/p95/p99 | 178 / 187 / 201 / 210 / 215 / 222 / 226 |
| Mean, std | 207.7, 10.8 |
| Autocorrelation (2, 8, 32, 64, 128 px) | 0.94, 0.80, 0.41, 0.14, 0.07 |
| Detail finer than 1 / 3 / 8 px (std) | 1.6 / 2.8 / 4.6 |

The water is a soft cloud pattern: blotches of about 40 to 60 px (2 to 3 % of the width), little
fine detail. It does not change with the distance to the coast (the same 205 from 5 px out).

### 2.4 Coastline stroke

Mean grey across the coast (signed distance in px from the mid-grey boundary; minus is land):

| -8 | -6 | -5 | -4 | -3 | -2 | -1 | +1 | +2 | +3 | +4 | +5 | +6 | +8 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 54 | 59 | 67 | 84 | 109 | 132 | 136 | 129 | 123 | 144 | 182 | 199 | 203 | 205 |

- **Stroke**: a mid-grey line of about 125 - 136, centred on the coastline, about **5 px**
  solid (7 px including its soft edges; 0.25 to 0.35 % of the width). It is slightly darker on
  its water side (123) than on its land side (136).
- **Inner glow**: a soft lighter edge of about 3 px on the land side (84, 67, 59 at 4 - 6 px
  in), fading into the land mottle.
- No glow on the water side: the water reaches its light level 2 px after the stroke.

### 2.5 Rivers and lakes

- **Rivers**: light thin lines on the dark land, grey p50 129, p90 154, 1 to 3 px wide
  (half-width p50 1, p90 2); about 1 % of the land (wider in the picture than the colour test
  finds in the natural reference, because the line is drawn, not tinted). They run from inland
  to the coast and branch.
- **Lakes**: light holes in the land with the same cloudy water fill (median 199) and the same
  grey outline as the coast. Small lakes become a grey ring with a little light centre. About
  0.25 % of the picture is water enclosed by land (lakes and closed bays).

## 3. What this means for the design

1. Natural: a dark depth-graded sea (shelf only slightly lighter), bright saturated lakes, quiet
   blue-green rivers of 1 - 2 px, olive and green land with tan dry lowland and pink-brown rock
   only on steep high ground, a strong relief shade from the north-east with near-black shadow
   faces and valley occlusion, and a fine tree-speckle grain on the land. No coast outline.
2. Inverse: grey only; land 30 - 66 multi-scale mottle (median 49); water 180 - 225 soft clouds
   (median 210, blotches 2 - 3 % of the width); coastline stroke grey about 130, 5 px at 2000 px
   (0.25 % of the width), with a 3 px inner glow; light river lines 130 - 155, 1 - 3 px; lakes
   as light fill with the same stroke. No shading.
3. Every size above is relative to the picture width, so a style must scale its line widths,
   noise periods and bands with the export resolution (or with the world size in metres when
   the export covers the whole world).
