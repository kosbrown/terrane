# M3 gaps, round 1, batch 1

| Gap | Result |
|---|---|
| HL10 (HG2): `GLB mesh` and the other M3 rows (A9 build profile settings, HL15 Variants, HL13 node menu items, HL2 preset menu, HL19 card preview modes) are only *proposed* in `docs/names.md`; the strict names test fails on `GLB mesh`. | **Not fixed: needs the user's approval.** An agent must not approve names. No code change is right here: the names are in use and correct as proposed. I wrote the review table `docs/dev/m3/names-for-approval.md` (every row, where it is shown, option ids) and checked that each proposed name is in use in `crates/` or `assets/presets/` (all are). |

## For the lead

- Ask the user to approve (or rename) the rows in `docs/dev/m3/names-for-approval.md` before the M3 merge.
- After approval: change the six rows' status to `approved` in `docs/names.md`, then run the test below; it must pass.
- The strict test only checks node and option names. The UI labels of A9, HL15, HL13, HL2 and HL19 are not covered by any test; that is a known limit, unchanged here.

## Test

```
TERRANE_NAMES_STRICT=1 tools/agent-env.sh <you> headless -- cargo test -p terrane-nodes --test names
```

Today: 9 passed, 1 failed (`strict_no_used_name_is_only_proposed`: `GLB mesh`). Without the
variable all 10 pass.

No files other than these two notes were changed.
