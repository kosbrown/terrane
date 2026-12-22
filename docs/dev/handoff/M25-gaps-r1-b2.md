# M2.5 gaps, round 1, batch 2

Gap fixer for HG2, HR2-HR14, HA1. What was fixed in code, and what only a person can close.

## Fixed

1. **HG2: the strict check did not see the Landform Classes class labels.**
   `crates/terrane-nodes/tests/names.rs`: `used_labels` (with no parameter) now also collects
   `content_labels(type_id)`: for `datamaps.landform_classes` the labels of
   `terrane_pack_datamaps::landform_classes::CLASSES` (they are mask names and the legend, not
   Enum options). A node with similar non-option labels gets a line in `content_labels`.
2. **HG2 parser bug (HR3 Top-hat options never checked).** `proposed_options` cut every names
   cell at the first ` (`, so `Top-hat (bright), Top-hat (dark)` became `Top-hat` and
   `OpenGL (Y up), DirectX (Y down)` became `OpenGL`. New `split_names`: names are split at `,`
   / `;` outside brackets; a bracket is dropped only when it is a remark (holds a comma or more
   than three words, e.g. the Splat presets remark).
   Tests: `split_names_keeps_brackets_inside_names`,
   `strict_check_sees_class_labels_and_bracketed_options` (planted rows, robust after approval),
   and new asserts in `the_proposed_rows_are_parsed`.
   Effect: the strict run now lists **64** names in use that are only proposed (was 52: +10
   classes, +2 Top-hat).
3. **HR13: Curvature impl_version.** Commit b65b2c0 (M2.5 terrain verifier) did change results
   when the smoothing sigma is above 16 px (stencil `sigma / 8`), so `impl_version: 2` is
   correct; the plan's "keeps its impl_version" no longer holds. New test
   `curvature::tests::impl_version_2_because_wide_scales_changed`: the node output at 3.5 m
   px / 150 m sigma differs from the one-pixel stencil, at 4 m / 50 m it is bit-identical.
   `docs/dev/handoff/HR13.md` line 26 corrected (small edit to another package's note).
4. **HA1: no water_view golden.** `tests/ui/water_view.jsonl` now asserts the viewport against
   goldens `tests/ui/golden/water_view/<a|b>/water_off.png` and `water_on.png` (blessed with
   `TERRANE_BLESS=1 tests/ui/_harness/run.sh tests/ui/water_view.jsonl`, then re-run without
   bless, tiers A and B pass). I looked at all four: Water off shows the bare ground (with the
   fixture's path and point overlays); Water on shows the teal lakes of Water Bodies on the same
   height, same camera; tiers A and B look the same.

## Not fixable by a gap fixer (need a person)

- **HG2 strict check passes at the merge; HR2, HR3, HR8, HR9, HR12 "user approved the names".**
  The strict check fails by design until the user approves the rows of docs/names.md, section
  "Proposed names (gate HG2)". 64 names (nodes and options) wait. Command:
  `TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names`.
- **HR4, HR5, HR6, HR8, HR10, HR11, HR13, HR14: "the lead has looked at the hillshade images".**
  A lead's review step. Notes from a quick look (not a substitute): `hydraulic_creep` shows
  rounded interfluves between channels in the upper half; there are a few straight, parallel
  streaks near the bottom centre worth a second look. `rough_river_channel` and `rough_road`
  show a rough wavy line at the bottom of the contour fixture, as described.

## Test commands

    tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names
    tools/agent-env.sh <you> headless -- cargo test -p terrane-pack-datamaps --lib curvature
    tests/ui/_harness/run.sh tests/ui/water_view.jsonl
