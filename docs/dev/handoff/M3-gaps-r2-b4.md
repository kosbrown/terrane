# M3 gap fixer, round 2, batch 4 (HL15, HL19)

## Fixed

- **HL19, "screenshot goldens looked at"**: `tests/ui/card_preview.jsonl` now checks the graph
  editor pane against goldens per tier, dark and light:
  `tests/ui/golden/card_preview/<a|b>/editor_dark.png` and `editor_light.png` (1056 x 381 px,
  default tolerance: at most 1% of the pixels may differ by more than 12 in a channel). The
  goldens show all five modes (Histogram on Foothills, Grey on Mountain Range and Water Bodies,
  Color ramp on Hydraulic Erosion, Slope and elevation on Thermal Erosion, a colour picture on
  Palette Map). Before the light golden the script waits 2.5 s, so the "Light theme" caption has
  faded out (the first bless had it in the picture). All four goldens were looked at.
  The run-time labels on the cards ("451 ms") vary between runs; they cover well under 1% of the
  pane, inside the tolerance. HL19's handoff note names the goldens.
- Disk was at 11 GB free; old files in `target*/*/deps` (not modified for 2 hours) were deleted as
  the rules allow (32 GB free after).

## Not fixed (needs the user)

- **HL15**: `docs/names.md` row "Build tab seed variants (HL15) | Variants ...; output folders
  variant-01, variant-02 ..." is still *proposed*.
- **HL19**: `docs/names.md` row "Node menu items (new) | Card preview; its modes Grey, Color ramp,
  Hillshade, Histogram, Slope and elevation" is still *proposed*.

Only the user can approve names (docs/names.md, "Rule for later work"); an agent must not flip the
status. The lead should put both rows to the user before the M3 merge, with the other proposed
rows of the file (`grep -n '| proposed' docs/names.md`).

## Test command

```sh
TERRANE_PACKAGE=M3-gaps-r2-b4 tests/ui/_harness/run.sh tests/ui/card_preview.jsonl   # tier A and B pass
```
