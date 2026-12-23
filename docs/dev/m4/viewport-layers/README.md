# Viewport layers: screenshots and golden changes

Design: `../viewport-layers-design.md`. Script: `tests/ui/viewport_layers.jsonl` (tiers A and B
pass). All images are from tier B (the real window under xvfb-run, lavapipe, software mode),
cropped to the viewport.

## Templates with all layers on (the default view, zero clicks)

| File | Template | Colour draped |
|---|---|---|
| `canyon-all-layers.png` | Canyon | Palette Map (colour Output, node 7) on the height Output (node 6) |
| `glacial-valley-all-layers.png` | Glacial Valley | Color Layers (colour Output, node 9) on the height Output (node 8) |
| `dune-field-all-layers.png` | Dune Field | Palette Map (colour Output, node 4) on the height Output (node 3) |

## Each layer toggled

`canyon-layer-strip.png`: Canyon with the Layers pop-over open. One layer changes from the
default in each image: Shape off (flat), Color off (neutral albedo), Light off (even light, no
light maps), Water on, Points and curves off, Mask overlay on, Contour overlay on. Canyon has no
water, points or mask, so Water on, Points and curves off and Mask overlay on look the same as
the default image (the switches change, the terrain does not).

## Golden changes (not re-blessed: the user must approve)

| Golden | Change | Before and after |
|---|---|---|
| `tests/ui/golden/new_template/a/viewport_top.png` | Dune Field from the top: the sand colour of the colour Output is now draped on the height; the header has the new Layers chip. 44 % of the pixels differ (limit 1 %), so `new_template.jsonl` fails at line 39 until the golden is blessed again. | `new_template-viewport_top-a-before-after.png` |
| `tests/ui/golden/new_template/b/viewport_top.png` | The same in tier B. | `new_template-viewport_top-b-before-after.png` |

These existing viewport scripts pass without a change in tiers A and B:
`viewport_presets_golden`, `viewport_terrain`, `viewport_navigate`,
`viewport_topographic_golden`, `water_view`, `viewport_edit_cancel`. Their fixtures have no
colour Output, and the new Layers chip changes less than 1 % of the pixels of their goldens.

To bless the two `new_template` goldens after approval:

```sh
TERRANE_BLESS=1 tests/ui/_harness/run.sh --tier both tests/ui/new_template.jsonl
```
