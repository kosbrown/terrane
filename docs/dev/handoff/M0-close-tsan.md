# Handoff M0-close-tsan: ThreadSanitizer run (`cargo xtask ci --tsan`)

Status: done. Closes m0-report section 7, item 7. Commits: "M0 close: ThreadSanitizer step of cargo
xtask ci --tsan" (b674a52, code) and "M0 close: tsan note and docs" (this note, agents.md, m0-report).

## What changed and why

- **`xtask/src/tsan.rs` (new).** The old step (`cargo +nightly test ...` in `target-agents/tsan`,
  only "finished with <status>") never ran here and could not count anything. The step now:
  - checks that the nightly toolchain *and* rust-src are installed (clear "skipped: ..." line
    otherwise);
  - runs `rustup run nightly cargo test --offline -Zbuild-std --target x86_64-unknown-linux-gnu
    --no-fail-fast` with `RUSTFLAGS=RUSTDOCFLAGS=-Zsanitizer=thread` (std rebuilt with the sanitizer,
    so std's own locks and atomics are understood: no std lazy-init false positives), removes
    variables that would override the flags or pin the stable toolchain (`CARGO_ENCODED_RUSTFLAGS`,
    `RUSTUP_TOOLCHAIN`, `RUSTC`, wrappers, ...);
  - target directory **`target/tsan/`** under the shared target root (neither the plan nor agents.md
    defined one; now documented in agents.md section 4);
  - `TSAN_OPTIONS=halt_on_error=0 exitcode=0 print_suppressions=1 second_deadlock_stack=1
    suppressions=<root>/tools/tsan/suppressions.txt log_path=<root>/target/tsan/reports/tsan`:
    every process writes its reports to `tsan.<pid>`, so reports of the child processes the tests
    start (`in_child` in par_determinism) are counted too; `exitcode=0` keeps test failures and
    reports apart;
  - two runs: terrane-core (`--lib` + every `tests/*.rs` target except `sched_loom`, `--skip
    only_named_threads_exist`) and terrane-gpu `--lib` (25 unit tests, no device);
  - reads the logs and ends with one line, also repeated in the CI summary as `info`:
    `tsan: N report(s), M suppressed, K unsuppressed; test runs: ok|FAILED <crate>; T s (reports
    only, does not gate)`, plus one `tsan: report: <SUMMARY line>` per distinct report. It never
    changes the exit status of `cargo xtask ci`.
- **`tools/tsan/suppressions.txt` (new).** Header only, no entries (nothing to suppress). The step
  refuses to run (and says so, not gating) when an entry lacks a comment line right above it or has
  an unknown type; a unit test checks the committed file.
- **`xtask/src/ci.rs`**: the old tsan block replaced by a call to `tsan::run`, summary line added;
  module doc updated. **`xtask/src/main.rs`**: `mod tsan;` and the usage text (E0a's module list:
  one line).

## Left out under TSan (printed by the step, with the reason)

- `terrane-core` test target `sched_loom`: loom runs model threads as coroutines on one OS thread and
  explores interleavings itself, so TSan has nothing to check; under TSan two models had not
  finished after more than 5 minutes (12 s without). It still runs in every normal tier.
- `terrane-core` test `only_named_threads_exist` (par_determinism): asserts the exact thread list
  of the process; TSan's runtime starts its own background thread (named after the binary), so the
  test fails under TSan whatever the code does ("unexpected threads before start:
  [par_determinism, par_determinism, only_named_thre]"). Not a race; it still runs in every
  normal tier.
- terrane-gpu `tests/` (lavapipe): Mesa's LLVM threads are not instrumented, so reports there would
  only be noise. Not attempted.

## Results (2026-12-18, nightly 1.102.0 2026-12-17, 4 cores, another agent building)

| Run | Tests | TSan reports | Suppressed |
|---|---|---|---|
| terrane-core lib + 7 integration targets | 552 passed, 0 failed | 0 | 0 |
| terrane-gpu `--lib` | 25 passed, 0 failed | 0 | 0 |

Triage: nothing to triage; no data race in M0 code was found, no suppression was needed.

Pipeline check (scratch worktree, not committed): a planted test with two racy `static mut`
writers, one of them in the suppression file, gave `tsan: 2 report(s), 1 suppressed, 1
unsuppressed` and the report's SUMMARY line, so counting through `log_path` (and suppression
matching) works end to end.

Run time:
- cold build (std + all deps + terrane-core with the sanitizer): 4 min 53 s; terrane-gpu (wgpu, naga
  ...) on top: 2 min 28 s.
- `cargo xtask ci --tsan --base HEAD` (tsan step with warm dependencies, workspace crates rebuilt):
  tsan step 321 s, whole command 328 s. Of that, test execution is about 2.5 min (terrane-core unit
  tests 129 s; the 8K tiled peak-memory test is the slow one).
- `target/tsan/` size: 3.4 GB.
- Before: the step printed "skipped" (no nightly) and would have run an uncounted `cargo +nightly
  test` in `target-agents/tsan`.

## Test commands

```sh
source tools/agent-env.sh <you> headless
cargo test -p xtask                       # 7 tsan tests: log tally, summary line, suppression rules,
                                          # committed file valid, run selection, args/env
cargo clippy -p xtask --all-targets -- -D warnings
cargo xtask ci --tsan --dry-run           # prints the two nightly commands
cargo xtask ci --tsan                     # quick tier + tsan (about 5.5 min for the tsan step)
```

## Edits in other packages' files

- `xtask/src/ci.rs`, `xtask/src/main.rs` (E0a): as above.
- `docs/dev/agents.md` (E0a): section 4, the `--tsan` line and one paragraph on the step and
  `target/tsan/`.
- `docs/dev/m0-report.md`: section 7 item 7 marked closed.

## Remaining issues

- Nightly warns that `AtomicU64::fetch_update` (terrane-core `eval/budget.rs`) is deprecated in
  favour of `try_update`. Only on nightly; stable 1.97 clippy is the gate. Will matter when the pin
  moves.
- The first `--tsan` run on a new machine needs the std dependencies of `-Zbuild-std` in the cargo
  cache (`--offline`); here they were fetched by the first run. On a fresh machine run the printed
  command once without `--offline`.
- Not run: sched_loom and the lavapipe GPU tests under TSan (reasons above). No nightly CI job
  exists to run `--tsan` on a schedule; it is run by hand.
- While I worked the other agent had uncommitted, not-compiling noise changes in terrane-core, so
  the runs were made on committed code (a `git archive` copy, then a detached worktree at b674a52,
  removed afterwards, with the target directories linked to the shared ones).
