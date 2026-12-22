# HG2: Names for the new nodes (name gate) - handoff

Status: preparation done. **Not done: user approval** (the gate itself). No row was marked approved.

## What was built

- `docs/names.md`: the proposed rows (23 nodes, 24 option rows, decision N1) were already in the file (plan commit 9402293). HG2 added one sentence in the section "Proposed names (gate HG2)" that names the strict check and the approval page.
- `crates/terrane-nodes/tests/names.rs`:
  - The parser now reads table rows under their `##`/`###` headings. Approved nodes come from "Nodes by pack" (and from rows of the proposed table whose status is changed to `approved` in place); proposed nodes from "Proposed nodes" (and from any "Nodes by pack" row whose status starts with `proposed`); proposed options from "Proposed option names" (names split on `,` and `;`, a trailing remark in brackets dropped).
  - `registered_nodes_match_the_approved_names`: a registered node needs an approved **or proposed** row with the same label. Approved rows of a registering pack must be registered (unchanged); proposed rows need not be (HL packages come later).
  - `OPTION_TARGETS`: for every proposed option row, the node(s) and parameter id where its names are used (`Nodes(&[], ..)` = every node; param `None` = every Enum option, output label and action label of the node). `proposed_option_rows_have_a_target` keeps the table and docs/names.md in sync, both ways.
  - `strict_no_used_name_is_only_proposed`: with `TERRANE_NAMES_STRICT=1` it fails if a registered node still has only a proposed row, or if a name of a proposed option row is used at its target (or a proposed option row has no target). Without the variable it only prints the list to stderr.
  - `strict_check_fails_on_a_planted_proposed_row`: plants a proposed row for `basic.clamp` (normal check passes, strict fails) and a proposed option row `Planted modes | Talus` on `erosion.thermal_erosion` (strict fails; also fails without a target).
  - `the_proposed_rows_are_parsed`: sanity checks of the parser.
- `docs/dev/m25/names-for-approval.md`: the table of every proposed name (label, type id or option, package, one-line meaning) for the user.

## How to use it (build agents of M2.5)

Register nodes and option labels with exactly the proposed names. The normal test accepts them. If your package adds an option with a generic name to an existing node, narrow its `OPTION_TARGETS` entry to the parameter id (as done for `bedrock_mode`, `flood`, `flow_spread`, `kind`) so the strict check does not catch older options. A new proposed option row in docs/names.md needs a target entry.

## At the M2.5 merge

1. The user approves (or renames) the M2.5 rows; move them into the approved tables ("Nodes by pack" under their pack, options into "Option names inside nodes") with status `approved`, and apply renames in code, docs and names.md.
2. Run `TERRANE_NAMES_STRICT=1 cargo test -p terrane-nodes --test names` - must pass. HL rows stay proposed; they pass because nothing uses them yet.
3. `cargo xtask names` must stay green.

## Deviations / known issues

- Option rows are checked by label at the target nodes; app-level commands (row "Node actions (new)": Save as preset, Apply preset, Replace with; HL2/HL13) are `Target::App` and are not seen by this test. HL2/HL13 must check them by hand at their merge.
- Targets of HL option rows are best guesses from the plan (e.g. `Flow accumulation methods` on Water Bodies and Drainage Metrics, `Hydraulic Erosion routing options` scanned on every node). The HL package may narrow them.
- The strict check is not wired into `cargo xtask ci` (xtask is not an HG2 file); it is run by hand at the merge as the plan says.
- The definition-of-done items "user approved the M2.5 rows" and "strict check passes at the M2.5 merge" are open: they need the user's decision. Today the strict check passes only because no M2.5 node is registered yet.

## Papers

None (names only).

## Test command

```
tools/agent-env.sh HG2 headless -- cargo test -p terrane-nodes --test names
TERRANE_NAMES_STRICT=1 tools/agent-env.sh HG2 headless -- cargo test -p terrane-nodes --test names
tools/agent-env.sh HG2 headless -- cargo xtask names
```
Result 2026-12-20: 7 passed (both modes), names: ok, clippy -D warnings clean, rustfmt clean.
