# M4 gaps, round 2, batch 2

## Fixed

1. **HL25 names row approved.** `docs/names.md` row "Output USD scene options (new)" (Up Axis;
   Z up, Y up; Curves) now has the status *approved*, following the user's recorded approval in
   `docs/dev/m4/names-approval.md` ("Approve all names", 2026-12-23). Only this row was changed
   by this batch; the other M4 rows are flipped by their own batches. The strict names test no
   longer reports "option `Z up` ... only proposed".
2. **Names test green again.** `crates/terrane-nodes/tests/names.rs`: `OPTION_TARGETS` gets
   entries for "Import heightmap command (new)", "Import settings (new)" and "Refine chips (new)"
   (all `Target::App`: File menu command, file browser, sheet and inspector sections of the app,
   not Enum options of a node). `proposed_option_rows_have_a_target` passes.

## Test

    tools/agent-env.sh gaps-r2-b2 headless -- cargo test -j 2 -p terrane-nodes --test names
    TERRANE_NAMES_STRICT=1 tools/agent-env.sh gaps-r2-b2 headless -- cargo test -j 2 -p terrane-nodes --test names
    tools/agent-env.sh gaps-r2-b2 headless -- cargo xtask names

All three pass (11 tests, 12 tests in strict mode, "names: ok"), run against the working tree.

## Notes

- `docs/names.md` had uncommitted edits by other agents (other rows set to approved, Splat
  presets row moved). This batch committed only its own one-line change: the staged blob is
  HEAD's file with the HL25 status changed, so the other edits stay uncommitted for their owners.
- The strict check passes on the whole tree only once the other batches commit their row
  approvals (for example "Output Tempestarium layout (new)", also used by `basic.output`).
