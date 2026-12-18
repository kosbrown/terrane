# Handoff M0 close: parallel resample and pyramid

Status: done. Closes the part of m0-report section 4 / known issue 7.4 that says "Resampling and
pyramid code is still single-threaded". Base commit d9f0a42.

## What changed

- `crates/terrane-core/src/ops/resample.rs` (E0b): `resample` runs both passes through `ops::par`.
  The horizontal pass is `par::map_chunks(src_h, BAND_ROWS, ..)`: one f64 buffer per 32-row band
  of source rows (row `j` lives in buffer `j / 32`, no concatenation). The vertical pass is
  `par::for_rows_mut` over the output; it now accumulates a whole output row tap by tap into an
  f64 row buffer. Every value still starts at 0.0 and adds `w * t` in tap order, so the bits are
  the same as the old per-pixel loop (and the loop vectorises: about 1.8x faster at one thread for
  Catmull-Rom). Module doc updated.
- `crates/terrane-core/src/ops/pyramid.rs` (E0b): `downsample` writes its output in 32-row bands
  through `par::for_rows_mut` (same inner loop). `residual_transfer` runs its two pointwise passes
  (`delta -= down`, `out = in + up`) through `par::for_rows_mut`; its two `resample` calls are
  parallel through the change above. `Pyramid::build` is parallel per level through `downsample`.
- Covered through these: `eval::resample_adapter` (`adapt_field`, `box_down`, `adapt_outputs`),
  `resample::upsample` (`Smooth`, `Nearest`, `DeltaOf`), `TileStore::read_region` off-grid reads,
  `tile::pyramid::downsample_tile` (the tile pyramid builder already ran the tiles of a row in
  parallel; each tile's downsample is now banded too, nested in the same pool), the LOD path of
  `ops::blur::low_pass`.

Threshold for small calls: the rule every other kernel uses, i.e. fixed 32-row bands; a call of at
most 32 output (or source) rows is one band and runs as one job on the calling pool. There is no
other size threshold in `ops/` (checked: blur, gradient, smooth, raster use `for_rows_mut` without
one), so I added none.

Thread rules: only `ops::par` helpers (no rayon, no threads), no locks, no blocking, no reductions
across bands (every output value is produced by exactly one band). No cancellation point was added:
these functions take no `ctx` (unchanged API).

## Tests

- New `resample_and_pyramid` in `crates/terrane-core/tests/kernel_threads.rs`: 14 cases (resample
  with all four filters up and down, one and two channels, a one-band call; `downsample` by 2 and
  4; `box_down` of an unaligned field; `Pyramid::build` levels 2 and 5; `residual_transfer`;
  `upsample` `DeltaOf`; `adapt_field` Smooth) at 1, 2, 3, 4 and 7 threads, plus FNV-1a checksums of
  every result that were taken from the single-threaded code at d9f0a42 **before** the change, so
  the test proves the parallel code gives the old bits, not only bits independent of the thread
  count. Listed in `docs/dev/threads.md`.
- Unchanged and passing: all goldens, far-corner values and thread tests:
  `cargo test -p terrane-core -p terrane-testkit -p terrane-pack-trial` (all ok, incl. the
  trial pack goldens and `threads.rs`).
- `cargo clippy -p terrane-core --all-targets -- -D warnings` clean; clippy of `tools/bench`
  (release, all targets) clean; rustfmt clean.

```sh
source tools/agent-env.sh <you> headless
tcargo test -p terrane-core --test kernel_threads resample_and_pyramid
tcargo test -p terrane-core -p terrane-testkit -p terrane-pack-trial
```

## Measurements (release, 4 cores, ns/px, median of 40 runs)

`terrane-bench --only resample --attempts 8` and `--only low_pass`; "before" is the same bench
binary built before the core change (two new kernels added to the bench first).

| Kernel | 1T before | 4T before | 1T after | 2T after | 4T after | 4T/1T after |
|---|---:|---:|---:|---:|---:|---:|
| resample_catmull_rom_up2 | 5.20 | 5.37 | 2.92 | 1.91 | 1.74 | 1.68x |
| resample_area_down2 | 9.32 | 9.34 | 7.96 | 3.93 | 3.65 | 2.18x |
| pyramid_downsample2 | 1.33 | 1.34 | 1.42 | 0.73 | 0.54 | 2.61x |
| pyramid_build4 (new) | 2.44 | 2.47 | 2.42 | 1.54 | 1.71 | 1.41x |
| residual_transfer_4x (new) | 8.34 | 8.19 | 5.31 | 2.69 | 2.26 | 2.34x |
| low_pass_sigma64 | 29.9 | 19.2 | 20.6 | 11.4 | 8.51 | 2.42x |

Recorded in `docs/perf/m0/baseline.md` (section "After M0 close") and `baseline.json` (key
`after_m0_close`). The `low_pass_sigma64` points ran while another agent's benchmark used about one
core (before and after alike): indicative only.

## Edits in other packages' files

- `crates/terrane-core/src/ops/resample.rs`, `crates/terrane-core/src/ops/pyramid.rs` (E0b): the
  change itself.
- `crates/terrane-core/tests/kernel_threads.rs` (M0 threads verifier): one new test and two
  helpers (`fnv`, `terrain2`) appended.
- `tools/bench/src/main.rs` (Q1a): two kernels added (`pyramid_build4`, `residual_transfer_4x`);
  the notes "the code has no ops::par loop yet" of the three resample kernels replaced. The main
  baseline table was **not** regenerated (the new rows are an appendix), so the old table rows
  still carry the old note text.
- `docs/perf/m0/baseline.md`, `docs/perf/m0/baseline.json` (Q1a): appended section / key only.
- `docs/dev/threads.md` (MT1a): one list item.

## Remaining issues

- Scaling at 4T is below the plan's pointwise estimate (3.4-3.8x): 1.4-2.6x. The likely cause
  (not confirmed by a measurement) is memory bandwidth: f64 intermediate of the separable filter,
  4-8 MB per call, on a shared VM.
  `Pyramid::build` also copies level 0 on the calling thread (its API returns level 0 as a field);
  avoiding that copy would need an API change. A fused band-local two-pass resample (horizontal
  rows computed per output band, f32 or smaller scratch) would cut memory traffic; not done.
- m0-report sections 4 and 7.4 still say resampling is single-threaded; the lead should update them
  (not edited here, the report is not mine).
- Not measured: the tile pyramid builder (`tile::pyramid::build_level`) end to end; it was already
  parallel across the tiles of a row.
