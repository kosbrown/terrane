# Handoff M0 close: verify parallel-resample

Status: done. This is an adversarial check of commit a663f74 ("parallel resample and pyramid
through ops::par"). The change holds up. The fixes are small and only touch docs and a doc comment.

## What was checked

- **Bit-identity against the old code, checked separately.** I extracted d9f0a42 (before the
  change) with `git archive` into a scratch directory and copied the new
  `tests/kernel_threads.rs` into it. Then I ran `resample_and_pyramid` there against the shared
  target, and `cargo -v` showed that terrane-core was rebuilt from the old sources. All 14 FNV
  checksums match, so the checksums really come from the single-threaded code. The test also
  passes on the current tree.
- **Code review.** The vertical pass still starts each value at 0.0 and adds `w * t` in tap order,
  and Rust does not contract that into an FMA. In the horizontal pass, `map_chunks(h, 32)` and the
  lookup `tmp_row(j)` (`j / 32`, `j % 32`) agree. The residual-transfer slices are safe because
  the channel counts were checked first and `down`/`up` have the regions of `delta`/`out`. There
  are no locks, no blocking and no direct rayon. No caller holds a lock while it resamples
  (`TileStore::read_region`, `tile::pyramid`, `eval::engine`).
- **Tests.** `tcargo test -p terrane-core -p terrane-testkit -p terrane-pack-trial` passes in full
  (goldens, far-corner and thread tests, 504 lib tests), and so does `tcargo test --manifest-path
  tools/bench/Cargo.toml`. Commit a663f74 touches no golden, no `#[ignore]`, no tolerance and no
  frozen contract.
- **Lint.** `tcargo clippy -p terrane-core --all-targets -- -D warnings` and clippy on
  `tools/bench` are clean, and rustfmt is clean.
- **Bench re-run (release).** The machine was loaded. `resample_area_down2` gave 9.10 / 5.07 /
  4.43 ns/px at 1T / 2T / 4T (2.05x), against the claimed 7.96 / 3.93 / 3.65 (2.18x).
  `pyramid_downsample2` gave 1.68 / 1.00 / 0.98 and `pyramid_build4` 2.51 / 1.88 / 1.90, at a
  load average of 7-8. The speed-ups go the same way as claimed, but the 4T points are noisier than
  the table. I could not reproduce them within noise under this load.

## Fixes (commit "M0 close: verify parallel-resample: ...")

- `crates/terrane-core/tests/kernel_threads.rs`: the doc comment of `resample_and_pyramid` said the
  test covers the tile store's off-grid read, but it has no case for it. The comment now says so
  and names the test that covers it (`tile::store::read_region_resamples_like_the_whole_field`).
- `docs/perf/m0/baseline.md` (Q1a): the appendix said as a fact that 4T scaling is "limited by
  memory bandwidth". The author's own report calls that an unconfirmed guess, so the appendix now
  says it is one. I added the verifier re-run numbers and a warning about how the bench writes its
  output (next section).
- `docs/dev/handoff/M0-close-parallel-resample.md`: the same wording fix ("memory bound" is now
  "likely, not confirmed").

## Remaining issues (not fixed)

- `terrane-bench` writes `docs/perf/m0/baseline.{json,md}` by default (`--out` defaults to
  `docs/perf/m0`), even with `--only`, and rewrites both files from scratch. That silently removes
  the appended "After M0 close" sections and the `after_m0_close*` keys. This was already the case
  before this change, in Q1a's tool. During this check it happened once by accident, and I restored
  both files byte for byte from HEAD with `git show HEAD:<file> > <file>`. Pass `--out <scratch>`
  when re-running. A durable fix (keep unknown keys and sections, or require `--out`) belongs to
  Q1a's tool.
- The tile store's off-grid `read_region` has no checksum case against the old code. It reuses
  `resample`, which does have one.
- m0-report sections 4 and 7.4 still say resampling is single-threaded. That is for the lead.
