# M4 gaps, round 2, batch 4

## Fixed

- **D1, names rule: the "Linux package (new)" row was still "proposed".** The user approved
  all M4 names on 2026-12-23 (`docs/dev/m4/names-approval.md`, which lists the Linux package
  row by name). The row in `docs/names.md` now has the status "approved"; its text is unchanged.
  - Test: `package::tests::the_package_names_are_approved_in_names_md` in
    `xtask/src/package.rs` reads `docs/names.md`, finds the row, checks that it names the
    flags `--no-build`, `--out`, `--third-party` and `--uninstall`, and that its status is
    "approved".

## Not fixed

Nothing in this batch. Other M4 rows that are still "proposed" belong to other batches.

## Notes

- `docs/names.md` had uncommitted edits of other batches at the same time; only the Linux
  package line was committed here (staged as a single-line patch).

## Test command

```
tools/agent-env.sh <you> headless -- cargo test -j 2 -p xtask package::tests
tools/agent-env.sh <you> headless -- cargo xtask names
```
