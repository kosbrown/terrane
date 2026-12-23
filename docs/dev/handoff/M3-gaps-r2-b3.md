# M3 gaps, round 2, batch 3

## Summary

This batch had two gaps. Neither one can be closed by an agent. Each needs the user
to approve names in `docs/names.md` (gate HG2 approval is the user's decision).
No code was changed. I did not mark these names as approved, because that would
mean deciding for the user.

| Package | Gap | Row in docs/names.md | Status | Action needed |
|---|---|---|---|---|
| A9 | Build profile settings labels | "Build profile settings (A9, Build tab)": On GPU failure: Default, Recompute, Stop; Area: Whole terrain, Region | proposed | User approves the names, or gives other names to use instead |
| HL2 | Preset menu labels | "Preset menu (new)": Presets; Delete preset, Show folder; headings Built-in, Saved; built-in Noise presets Rolling hills, Sharp ridges, Branching valleys | proposed | User approves the names, or gives other names to use instead |

Other rows that are still "proposed" (not in this batch, but they need the same
user decision before the M3 merge): HL15 "Variants" and the variant-NN folders;
HL13 node menu items Copy parameters, Paste parameters, Add note, Edit note;
HL19 Card preview and its modes.

## After the user decides

- Approved: change the status column from `proposed` to `approved` in those rows,
  then run `cargo xtask names`.
- Renamed: change the label in the code of the owning package (A9: Build tab; HL2:
  preset menu and built-in preset files), in the names.md row, and in the UI scripts
  and docs that use the label. Then run `cargo xtask names` and the UI scripts again.

## Test command

`tools/agent-env.sh <you> headless -- cargo xtask names` (no change in this batch).
