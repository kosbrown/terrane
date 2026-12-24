# M4 gaps, round 2, batch 1: recorded name approvals applied

## What was fixed

- **X1, names rule.** The rows "Output Tempestarium layout (new)" (option Tempestarium of
  Layout of Output) and "Tempestarium export (new)" (flags and files of
  `terrane export tempestarium`) in `docs/names.md` now have the status *approved*. The user's
  approval is recorded in `docs/dev/m4/names-approval.md` (2026-12-23, "Approve all names").
- **D2, names rule.** The row "Explainer and video commands (new)" now has the status
  *approved* (same record).

Only the status cell of these three rows changed. The other M4 rows still marked *proposed*
(viewport layers, examples, USD options, Linux package, import, refine) belong to other
batches and were not touched.

## Test

New test `recorded_m4_approvals_are_applied` in `crates/terrane-nodes/tests/names.rs` checks
that the three rows read `approved`. The strict check now passes:

    TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names   # 12 passed
    cargo xtask names --strict                                        # names: ok

## Notes

- `docs/names.md` had uncommitted edits by another agent (a moved "Splat presets" row); the
  commit stages only the three status changes, that edit stays in the working tree.
- Files touched outside a package's own list: `crates/terrane-nodes/tests/names.rs` (one test
  and one constant added).
- The first commit (9fffab7) staged a patch made against an older HEAD and set the Linux
  package row (approved by another batch in 3ab69cc) back to *proposed*; the next commit
  restores it. HEAD now has the Linux package row and the three rows above as *approved*.
