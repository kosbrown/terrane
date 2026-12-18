# Handoff notes

Every work package of `docs/plan.json` ends with a handoff note `docs/dev/handoff/<ID>.md`
(for example `E0a.md`). The next agents read the notes of the packages they depend on **before**
they start; the integrator reads all of them at a merge.

## What a note contains

1. **Status**: done, partial or blocked, and the commit(s).
2. **What was built**: the public API in brief, with signatures (types, traits, functions,
   CLI commands, files), and where it lives.
3. **How to use it**: the smallest working example or command.
4. **Deviations from the plan** and why (one line each, with the plan section).
5. **Contract change requests**: changes you need in a contract you do not own (node contract,
   GPU contract, thread rules). Also file them in `requests/<ID>.toml` when a manifest or a module
   list must change.
6. **Edits outside the owned files**: every file of another package you had to touch, the smallest
   edit, and the reason.
7. **Known issues** and open ends: what is not done, what is fragile, what was not measured.
8. **Test command(s)**: exactly what to run (with `tools/agent-env.sh`) and the expected result.

## Rules

- Write it in plain English, short sentences; numbers that were not measured say "estimate".
- Do not repeat the plan: link the section instead.
- Update the note when a later fix changes your package's API, and add a dated line at the end.
- A note is part of the package: commit it with the package's last commit.
