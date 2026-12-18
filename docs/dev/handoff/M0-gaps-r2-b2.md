# M0 gaps, round 2, batch 2

Two gaps: pack registration takes the node `Registry` (plan 2.3, I0 change), and the trial
conformance test proves that rule 6's file-write check really ran.

## 1. Packs register into the `Registry` (E0a / I0 / E9)

I0 change (like the round-1 `terrane_gpu_kernels::attach` signature):

- Every pack stub (`crates/packs/terrane-pack-<name>/src/lib.rs`, all 20 except `trial`):
  `pub fn register(_r: &mut terrane_core::registry::Registry) {}` (no nodes yet).
- Each of those crates has the plan-2.3 test `tests::check_pack_conformance`:
  `check_pack(register, Tier::from_env()).assert_ok()`. It passes on zero nodes today and checks
  every node the N package adds later (only the pack's own nodes). The N owner keeps it.
- `terrane_nodes::register_all(r: &mut Registry)`: calls every pack with `r`, and
  `terrane_pack_trial::register(r)` with the feature `trial-nodes`. Tests: no registry problems,
  the trial nodes are all present with `trial-nodes`, the order is deterministic.
- `terrane-cli` `registry()`: `terrane_nodes::register_all(&mut reg)`; the separate trial call is
  gone. The CLI keeps its optional `terrane-pack-trial` dependency (feature `trial-nodes`) for
  `terrane_pack_trial::attach_gpu` (comment in `Cargo.toml` updated).

The E0a, E1b and E9 handoff notes still describe the old zero-argument stubs; this note supersedes
them on that point.

## 2. Rule 6 file-write check cannot be switched off silently (E1b / E7)

- `terrane_testkit::sandbox::FilesMode { Auto, Off, Require }`, `FilesMode::parse(Option<&str>)`,
  `FilesMode::from_env()` (reads `TERRANE_RULE6_FILES`; `off`, `require`, anything else = auto).
- Rule 6 (`conformance.rs`): when the check could not run (no libtest thread, not a test binary,
  child did not reach the node, earlier reports not serialisable) it passes with a note as before,
  but fails with `TERRANE_RULE6_FILES=require`. `off` still skips the check.
- `cargo xtask ci` (`xtask/src/ci.rs`, owner E0a, surgical edit): `step_env` adds
  `TERRANE_RULE6_FILES=require` to every cargo step (`pub const RULE6_FILES_ENV`); test extended.
  `docs/dev/agents.md` section 4 says so.
- `terrane-pack-trial/tests/conformance.rs` `every_trial_node_passes_every_rule`: asserts that
  every node's rule-6 result carries the note "no file written in the sandbox ...", unless
  `TERRANE_RULE6_FILES=off`.

Checked: `TERRANE_RULE6_FILES=require cargo test --workspace -j 3` is green (also the
`broken_nodes` and `terrane-testkit-gpu` tests with `--test-threads=1`, as the GPU CI group runs).

## Test command

    source tools/agent-env.sh <id> headless
    cargo test -j 3 -p terrane-nodes --features trial-nodes
    cargo test -j 3 -p terrane-pack-basic   # likewise every pack
    TERRANE_RULE6_FILES=require cargo test -j 3 -p terrane-pack-trial --test conformance
    cargo test -j 3 -p terrane-testkit --lib -p xtask
