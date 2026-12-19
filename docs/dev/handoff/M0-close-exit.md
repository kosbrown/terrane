# Handoff M0 close: exit check

Status: done. Commit: "M0 close: M0 complete". Date 2026-12-18 (runs ended shortly after midnight).

## What changed

- `docs/dev/m0-report.md`: M0 COMPLETE at the top (date, commit 0066887, CI numbers); section 1
  and section 3 now give the exit check (3.1) next to the first check (3.2); the end of section 4
  points to the new numbers; section 7 rewritten to list only what is still open, each with its
  owner package or milestone; new section 8 "Changes in the M0 close" (commits, before/after
  numbers); "How to build" is now section 9.
- `docs/dev/m0-report.html` (new): one self-contained page (no network requests, checked with
  Playwright; system fonts after "Inter"; colours of `docs/mockup/theme.css`): header card,
  SVG crate-layer diagram, 22 packages with commits, test and bench tables, open items, next
  milestones.
- No code changed. Nothing failed, so there is no "M0 close: exit: ..." fix commit.

## Measurements (exit check at commit 0066887)

| Run | Tests | Time |
|---|---|---:|
| `cargo xtask ci --full` (release, full tier, lavapipe) | 901 passed, 0 failed, 0 ignored; all 15 steps ok | 1373 s |
| `cargo xtask ci --tsan`: quick tier, all crates (debug) | 901 passed, 0 failed | 1411 s |
| same, TSan step (nightly 1.102.0) | 587 passed (504 core lib + 58 core integration + 25 gpu lib); 0 reports, 0 suppressed | 214 s |

Before the close: the release full tier had never run to the end (disk), and TSan was "skipped".
Free disk stayed above 25 GB (37 GB at the start, 28 GB after the TSan run), so no cache was deleted.
Logs were kept in the scratchpad only (not committed).

## DoD re-check (commits 3dcb06b..HEAD)

Only E0a (xtask tsan), E0b (resample, pyramid), E3 (noise), E9 (CLI), Q1a (bench tool and
baseline docs) and MT1a (`kernel_threads.rs`, threads.md) files changed. Their definitions of done
still hold: the far-corner, derivative, no-f64, 1/4-thread and tiling tests of E3 pass; the
MT1a thread tests (incl. `only_named_threads_exist`, RAYON_NUM_THREADS) pass in the release run;
E9's golden PNG and 1 vs 4 thread tests pass; `baseline.json` still has three thread counts per
kernel; `cargo xtask ci` and the one-wgpu / no-wgpu checks pass (E0a). The devlog and README
commits touch no package file.

## Test commands

```sh
source tools/agent-env.sh <you> headless
cargo xtask ci --full    # about 23 min here
cargo xtask ci --tsan    # about 27 min here (quick tier on every crate + 3.5 min TSan)
```

## Edits in other packages' files

None besides the lead's report files above.

## Remaining issues

See `docs/dev/m0-report.md` section 7 (10 items, each with an owner). `devlog.md` was not touched.
