# M4 gaps, round 2, batch 3

## Fixed

- **HL24, names rule.** The row "Examples command (new)" in `docs/names.md` had the status
  "proposed" although the user approved all M4 names on 2026-12-23
  (`docs/dev/m4/names-approval.md`, procedure: each proposed M4 row is approved before its
  merge). The row now has the status "approved". No name in the row changed.
- **Test:** `names_row_of_the_command_is_approved` in `crates/terrane-cli/src/cmd/examples.rs`
  reads `docs/names.md`, fails while the row is not "approved", and checks that the row still
  lists the setting and folders the code uses (`examples.show`, `assets/examples`,
  `docs/nodes/examples`).

## Notes

- Only the HL24 row was in this batch. Other M4 rows (X1, HL25, D1, D2, the guide rows) were
  being approved by another batch in the same working tree at the same time; this commit stages
  only the one HL24 line (through `git apply --cached`), so their edits stay theirs.

## Test command

    tools/agent-env.sh <you> headless -- cargo test -j 2 -p terrane-cli --bin terrane names_row
    tools/agent-env.sh <you> headless -- cargo xtask names
