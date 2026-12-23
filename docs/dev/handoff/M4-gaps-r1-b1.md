# M4 gaps, round 1, batch 1

## Q3: new_template viewport golden out of date

**Gap.** `tools/ui-golden.sh --tier a --repeat 2` failed in pass 1 at `tests/ui/new_template.jsonl`
line 39: 251646 of 549080 pixels of `viewport_top.png` differed. The Q3 goldens (e69263c) were
recorded before 8772ba9 "M4 viewport layers: colour drape and layer toggles", which made the
viewport show the Color layer by default (the Dune Field template's sand palette drape) and added
the "Layers" chip to the viewport header. The golden was never re-blessed after that commit.

**Fix.** Re-blessed `tests/ui/new_template.jsonl` in both tiers
(`tools/ui-golden.sh --tier both --bless tests/ui/new_template.jsonl`) and looked at every review
sheet:

- `viewport_top.png` (tier A and B): old grey Lit look vs. new sand-coloured drape plus the new
  "Layers" chip; nothing else changed. Expected; committed.
- `editor_dark.png` / `editor_light.png` (tier A and B): about 750 pixels changed (0.1 %, within
  the 1 % tolerance): node timing texts and the Palette Map / colour Output status now reading
  "OK" instead of "Stale" (the drape evaluates the colour). They pass against the old goldens, so
  they were restored to HEAD to keep the change minimal.
- `templates_*.png`: unchanged.

Files changed: `tests/ui/golden/new_template/{a,b}/viewport_top.png`. `MESA.txt` was rewritten by
the bless with identical content.

**Test.** `TERRANE_PACKAGE=M4-gaps-r1-b1 tools/ui-golden.sh --tier both --repeat 2` (the whole
end-to-end suite: new_template.jsonl and every e2e_*.jsonl, two passes in a row). Result: see
"Verification" below.

**Caveat.** The app binary was built from the shared working tree, which also held other agents'
staged, uncommitted edits in terrane-panel-viewport and terrane-app-core (viewport layers
follow-up: "No color for this height" chip text). The Dune Field template has a colour, so that
change does not show in this golden; if a later commit changes the default viewport look again,
this golden must be re-blessed again.

## Verification

`tools/ui-golden.sh --tier both --repeat 2` on 2026-12-23: both passes passed, all six scripts
(new_template, e2e_build_export, e2e_edit_undo, e2e_paint, e2e_path_route, e2e_save_reopen) in
tier A (offscreen, lavapipe) and tier B (window under xvfb, llvmpipe). Wall time 25 min 44 s for
the two passes on this 4-core machine.

8ba1532 "M4: neutral grey base mesh" landed during that run. Re-checked afterwards with a binary
that cargo reported up to date with the tree holding that commit:
`tools/ui-golden.sh --tier both --repeat 2 tests/ui/new_template.jsonl` passed both passes in
both tiers. The grey base only touches terrain without colour; this golden shows the sand drape.
