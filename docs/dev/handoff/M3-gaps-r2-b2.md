# M3 gaps, round 2, batch 2 (names for user approval)

## Fixed

**N20: render option labels had no `docs/names.md` row.** Added the row
"Render node options (new)" (status *proposed*) to the table "Proposed option names" of
`docs/names.md`, and the same row with option ids and where each label is shown to
`docs/dev/m3/names-for-approval.md`. Names, grouped by parameter: Camera From (Orbit, 3D View),
Projection (Perspective, Orthographic), Samples (1, 4, 16), Passes (Beauty Only, All Passes),
Bounces (Off, One, Two), Sun From (Direction, Time of Day; the same labels as Sun Shadow,
`datamaps`, which were approved with that node at G1), Format (PNG and EXR, PNG 16-bit, EXR).

Tests in `crates/terrane-nodes/tests/names.rs`:
- `OPTION_TARGETS` has the new row (targets `render.light_bake` and `render.camera_view`), so
  `proposed_option_rows_have_a_target` passes and the strict check sees these labels.
- New `render_option_labels_have_a_names_row`: every Enum option label of the render pack is
  named by a row of "Option names inside nodes" or "Proposed option names" (any status, so it
  still passes after approval moves the row); with the row cut out of the text it reports
  `Beauty Only` and `Two`. `PACKS_WITH_OPTION_ROWS` lists the packs this applies to.

## Not fixable by an agent

**HL13 (and N20, HL10, A9, HL15, HL2, HL19): approval.** Only the user can approve the
*proposed* rows. They are all listed, with ids and where they are shown, in
`docs/dev/m3/names-for-approval.md`. Until approval,
`TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` fails on `GLB mesh` and the
render node options (expected); the app rows (HL13's Copy parameters, Paste parameters, Add
note, Edit note, and the others) are `Target::App` and are not checked by the strict test.
After approval: set each row's status to `approved` in `docs/names.md`.

## Test

    tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names
    tools/agent-env.sh <you> headless -- cargo xtask names

Both pass; clippy `-p terrane-nodes --tests -D warnings` is clean.
