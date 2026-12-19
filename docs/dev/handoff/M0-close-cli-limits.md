# Handoff M0 close: CLI limits of E9 (m0-report section 7 item 6)

Status: done. Commit: "M0 close: CLI mask-set EXR and PNG clip warning".

This task was started by an earlier attempt that a container restart stopped before it
committed. I reviewed its uncommitted edits (`Cargo.lock`, `crates/terrane-cli/`), found them
correct and complete, kept them unchanged, ran every check below and added the docs.

## What changed

### (a) Mask sets as one file

- Format: the plan names it. PLAN.md section 5 "Formats" lists **OpenEXR f32 / f16 for
  "height + masks"**, so a mask set (`Data::Masks`, output kind `Masks`) is written as **one
  multi-channel f32 OpenEXR** (ZIP, through `terrane_core::io::image_out::write_exr`). No JSON
  sidecar: the plan does not ask for one, and the channel names already carry the keys.
- One channel per mask key, named by the key (`snow`, `user.species.pine`, ...), in key order
  (the `BTreeMap` order of `MaskSet::maps`), values f32 as stored, north first. A map with
  several channels gets `.X .Y` (2) or `.R .G .B [.A]` suffixes. Every map must cover the same
  region (else exit 1 with a message naming both maps); an empty set is refused.
- Note for readers of the file: OpenEXR treats the last `.` of a channel name as the
  layer/channel separator, so tools such as Nuke or Blender show `user.species.pine` as layer
  `user.species`, channel `pine`. The full name is still stored unchanged.
- The JSON summary of a mask set has `size` and `channels: [{name, range}]`.
- A mask set to any other extension (`.png` ...) is a usage error (exit 1) that names `.exr`;
  no file is written.
- New public helpers in `cmd/eval.rs`: `maskset_channels`, `encode_maskset_exr`, `Written`
  (what `write_data` wrote: clipped pixels, mask channels, size). `write_data` now returns
  `Result<Written, CliError>` instead of `Result<(), CliError>` (callers in the crate updated;
  no other crate calls it).

### (b) Clipped PNG heights

- Behaviour of the encoding is unchanged (goldens untouched): 16-bit PNG still maps the world
  height range with `--norm world` (default) and clamps values outside it.
- New: `clipped_pixels(field, encoding)` counts the pixels the PNG/TIFF-u16 encoding clamps
  (below `lo` or above `hi` of its `Norm`; NaN is not counted, it is written as 0;
  infinities are counted). When the count is above 0 the CLI prints one line on stderr, e.g.

  ```text
  terrane: warning: w.png: 15428 of 16384 pixels (94.17 %) lie outside the world height range
  0..500 m and were clipped (values 107.46652..1739.2029 m); use --norm measured, widen the
  world height range, or write .exr to keep them
  ```

  and the JSON summary gets `"clipped": {count, total, png_range, range}`. The same check runs
  for `Image` results of `--action`. Masks out of 0..1 are reported the same way (without the
  `--norm` hint, which does not apply to masks).
- `--help` documents `--norm` in full (what `world` and `measured` do, that `world` clips with a
  warning, that masks, scalars and `.exr` are not affected); `--out` mentions the mask-set EXR.

## Measurements

| | before | after |
|---|---|---|
| `eval --node Masks --out m.exr` | exit 1, "a mask set cannot be written as one file yet" | exit 0, one EXR, 64x64, channel `user.lowland` |
| world range 0..500 m, `--node Stack --res 128 --out w.png` | silent clipping | warning: 15428 of 16384 px (94.17 %) clipped; `clipped` in JSON |
| extra work for the clip count | - | one pass over the field (a compare per pixel), inside the evaluation pool |

Mask-set EXR is byte-identical for `--threads 1` and `--threads 4`, and equal to the EXR of the
Table node's own `masks` output (binary test).

## Tests

- Unit (`cmd/eval.rs`): `clipped_pixels_counts_values_outside_the_png_range`,
  `maskset_exr_has_one_named_channel_per_key` (3 keys incl. a `user.` key and a scalar map,
  values read back with the `exr` crate, region mismatch and empty set refused),
  `eval_writes_a_mask_set_as_one_exr`.
- Binary (`tests/cli.rs`, feature `trial-nodes`):
  `eval_writes_a_mask_set_as_one_multichannel_exr` (a copy of the trial landscape fixture with
  three Table bands `user.low`, `user.mid`, `user.species.pine`, passed through the trial Masks
  node; channel names, 0..1 values, non-empty masks, 1 vs 4 threads byte-equal, same bytes as
  `Table:masks`, `.png` refused with exit 1) and `eval_warns_when_png_heights_clip` (fixture
  copy with world range 0..500 m: warning with the exact count from the JSON, count matches
  pixels at 0/65535, no warning with `--norm measured`, `.exr` or the default 0..4096 m range;
  `--help` documents `--norm`).
- New dev-dependency `exr` (workspace) for reading the EXR channels back in tests.

Commands (all passed):

```sh
tools/agent-env.sh M0-close-cli-limits headless -- cargo test -p terrane-cli --no-default-features --features trial-nodes  # 38 unit + 8 binary
tools/agent-env.sh M0-close-cli-limits gpu -- cargo test -p terrane-cli --features trial-nodes --test cli -- --test-threads=1  # 10 binary (lavapipe)
cargo clippy -p terrane-cli --no-default-features [--features trial-nodes] --all-targets -- -D warnings  # headless target
cargo clippy -p terrane-cli --features trial-nodes --all-targets -- -D warnings                          # gpu target
cargo fmt -p terrane-cli -- --check
cargo tree -p terrane-cli --no-default-features [--features trial-nodes] -e normal | grep -E "wgpu|naga"  # nothing
```

The existing goldens (`eval-landscape-stack-256{,.hillshade}.png`) pass unchanged.

## Edits in other packages' files

- `docs/dev/m0-report.md`: section 7 item 6 marked closed with a pointer to this note.
- `docs/dev/handoff/E9.md`: the two known-issue lines about mask sets and clipping now point here.
- `Cargo.lock`: `exr` in terrane-cli's dependency list (dev-dependency).

## Remaining issues

- Only f32 EXR for mask sets; the plan's f16 option and `--precision` are not offered by `eval`
  (the export node X-packages own that).
- Heights still clip in PNG by default (that is the plan's fixed-world-range rule); only the
  warning is new.
- No JSON sidecar with mask names: not required by the plan's format table; can be added if a
  consumer needs names that survive tools that rename EXR layers.

## Verification (adversarial check, M0 close)

Re-ran everything above: all passed (headless 38 unit + 8 binary, gpu 10 binary on lavapipe,
clippy clean on both targets with and without `trial-nodes`, rustfmt clean, no wgpu/naga with
`--no-default-features`). Goldens unchanged. Independent checks:

- The clip count is exact: with the 0..500 m fixture at 128 px, the warning and JSON say 15428 of
  16384; decoding the PNG by hand gives 15428 pixels at 65535 and none at 0 (heights
  107.47..1739.20 m).
- The mask-set EXR (three bands, 300 px) is byte-identical at 1, 2, 3, 4 and 7 threads; a 5000 px
  (tiled) mask set writes too.

Fixed: OpenEXR stores channels sorted by name, but `maskset_channels` and the JSON `channels`
list were in key order. For a single-channel mask set the two agree; for a field of several
channels in a set (`user.a.R`, `.G`, `.B`, `.A`) the JSON order did not match the file. Both are
now sorted by name (unit test with a colour map in a set). Doc fixes: the EXR is RLE-compressed
(the exr crate's FAST_LOSSLESS), not ZIP; 8-bit colour PNGs also clamp to 0..1 but are not
counted (only 16-bit grey PNGs warn).
