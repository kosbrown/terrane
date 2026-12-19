# Handoff M0 close: noise speed

Status: done. Commit: "M0 close: noise speed (row path, bit-identical)". Task: m0-report section 4
and section 7 item 4 (fBm kernels at 194-327 ns/px on one thread; plan 2.3 rule 11 asks for at
most 100 ns per pixel per core for pointwise work, or a note in the docs). Code owner: E3.

## What changed

No output bit changed. The documented fixed-point steps (`noise/value.rs` steps 1-8,
`noise/simplex.rs` steps 1-6) are the same; the WGSL port (GP3) needs nothing new.

New public API (all additive, all in `crates/terrane-core/src/noise/`):

```rust
// value.rs
pub struct KeyHash;            // NoiseKey::hash2 split into parts (same integers)
KeyHash::new(NoiseKey); .col(cx) -> u32; KeyHash::row(cy) -> RowWords; .at(col, row) -> u32;
    .hash2(cx, cy); .quad(cx, cy) -> [u32; 4]
pub struct RowWords;
pub struct QuadCache<T = u32>; .get(&KeyHash, cx, cy, conv: Fn(u32) -> T) -> [T; 4]
pub fn value2_h(&KeyHash, &LPos2); value2_corners([u32; 4], [f32; 2]); value2_values([f32; 4], [f32; 2])
// gradient.rs
pub fn gradient2_h(&KeyHash, &LPos2); gradient2_corners([u32; 4], t); gradient2_dirs([[f32; 2]; 4], t)
// simplex.rs
pub fn simplex2_h(&KeyHash, &LPos2); simplex2_cached(&KeyHash, &mut QuadCache<[f32; 2]>, &LPos2)
pub struct SimplexCell { i, j, lower, x0 }; simplex2_cell(&LPos2); simplex2_corners(..)
pub fn simplex2_kernel(g, lower: bool, x0); simplex2_kernel_f(g, i1: f32, x0)
// cellular.rs
pub fn cellular2_many(key, freq, jitter, ps: &[WPos], out: &mut [CellSample])
// fbm.rs
Basis::sample_h(&KeyHash, &LPos2); Octave { .., kh: KeyHash, .. } (new pub field); Octave::axis(a, q)
FbmPlan::eval_many(&self, ps: &[WPos], out: &mut [f32])
pub fn render_many(out: &mut Field, f: impl Fn(&[WPos], &mut [f32]) + Sync) -> Result<(), NodeError>
// warp.rs
Warp::apply_many(&self, ps: &[WPos], out: &mut [WPos])
```

How the speed comes (each measured, see below):

1. **Hash in parts.** `ops::hash::hash` mixes `seed_lo, seed_hi, salt, x_lo, x_hi, y_lo, y_hi,
   round`. The state after the first three words is per key (kept in `Octave::kh`), the state
   after the x words per lattice column, the transformed y words per row, the transformed round
   word per key. A corner then costs three half-rounds and the finaliser instead of eight rounds.
2. **Cell cache (row path).** `QuadCache` keeps the four corners of the last lattice cell (as
   values, directions or hashes); a step of one cell east computes two new corners.
3. **Two passes per chunk of 64 positions** (`fbm.rs`, `Chunk`): an integer pass (lattice
   position, cache) and a branch-free float pass that calls the same basis functions
   (`value2_values`, `gradient2_dirs`, `simplex2_kernel_f`). LLVM vectorises the float pass at
   the thin-LTO stage (checked in the bench binary: `mulps`, `addps`). Octaves are outer, so
   the sum adds the octaves in the same order as `eval` (same bits).
4. **Simplex corner without a branch** in the row path: the `t <= 0` case is a bit mask
   (`+0.0` exactly as before); the one-position path keeps the early return (`corner2::<true>`).
5. **Simplex skew in i64** for cells within +-2^29 (`simplex2_cell`): the same integers as the
   i128 `skew2` (proof in the doc comment, test `cell_i64_form_equals_skew2`).
6. **No derivative work in `FbmPlan::eval`** (`sum::<false>`); `eval_d` uses `sum::<true>`.
   The value expression is unchanged, so the value bits are too.
7. **y lattice axis reused** while consecutive positions share `w.y` (a pixel row).
8. Cellular: a 5 x 5 window of feature points; `cellular2_many` shifts it one column on an east
   step. Pointwise `cellular2` uses the split hash.

Steps on the way (1T ns/px, value / gradient / simplex, measured on the loaded machine): split
hash alone in the pointwise path gave no clear gain for fBm (hashing was not the bottleneck);
a first row path that cached hashes and evaluated pixel by pixel gave 146 / 133 / 216; chunked
two-pass loops with cached corner values gave 48 / 59 / 140; then the i64 skew, the inline hit
path of `QuadCache::get` and the branch-free simplex corner gave 39 / 48 / 78. The simplex float
pass was not vectorised while its corner had an `if` (seen in the disassembly of the bench
binary; the bit mask fixed it).

## How to use it

```rust
use terrane_core::noise::fbm::{render_many, Basis, Fbm, FbmMode};
let plan = Fbm::new(key, Basis::Simplex, FbmMode::Ridged, 800.0, 8, 2.0, 0.5)?.plan()?;
// The same bits as render(&mut out, |w| plan.eval(w)), about 3-5x faster:
render_many(&mut out, |ps, row| {
    plan.eval_many(ps, row);
    for v in row.iter_mut() { *v = 2000.0 + 1500.0 * *v; }
})?;
// Warped: warp.apply_many(ps, &mut qs); plan.eval_many(&qs, row);
// Cellular: cellular2_many(key, freq, jitter, ps, &mut samples);
```

## Deviations from the plan

None. Plan 2.3 rule 11 is met by the row path for 8 octaves; the costs are written in the
`noise::fbm` module docs ("Speed").

## Contract change requests

None (no contract file touched; the node and GPU contracts are unchanged).

## Measurements

`cargo bench -p terrane-core --bench noise`, release, 512^2, ns per pixel. Each side twice,
interleaved, quieter run shown (all runs in `docs/perf/m0/baseline.json`, key
`after_m0_close_noise`; the machine had load about 3 from another agent in every run).

| Kernel | 1T before | 1T after, one position | 1T after, many | 4T before | 4T after, one position | 4T after, many |
|---|---:|---:|---:|---:|---:|---:|
| fBm 8 value | 182 | 179 | 38 | 46.7 | 46 | 12.0 |
| fBm 8 gradient | 195 | 190 | 48 | 53.8 | 51 | 13.1 |
| fBm 8 simplex | 245 | 231 | 75 | 61.6 | 63 | 20.5 |
| cellular F1 | 239 | 183 | 58 | 60.9 | 51 | 16.0 |
| warp + fBm 4 | 306 | 316 | 66 | 78.9 | 83 | 18.2 |

The row path ("many") is 3.3-4.8x faster than before and below 100 ns per pixel per core for
every kernel (at 4T per core: 48-82 ns). The one-position path is 1-24 % faster (warp within
noise: 306/328 before, 326/316 after). The costs and the octave scaling are documented in the
module docs of `noise/fbm.rs` ("Speed"), which is what rule 11 asks for until node docs pages
exist.

## Tests

New (`noise::fbm::bit_identity`, with verbatim copies of the M0 E3 scalar code that hashes every
corner with `NoiseKey::hash2`):
- `key_hash_equals_hash2` (20,000 random keys and cells, including cells at the i64 ends),
  `quad_cache_equals_quad_on_walks` (stay / east / near / jump walks).
- `bases_equal_the_old_scalar_code`: value2, gradient2, simplex2, cellular2 (all fields, five
  jitters including NaN) on 20,000 random lattice positions.
- `fbm_paths_equal_the_old_scalar_code_on_random_regions`: every basis x mode, 12 random regions
  (pixel 1/16-8 m, corners to +-2^29 m, the 256K far corner), random plans; `render` + `eval` and
  `render_many` + `eval_many` against the old sum, bit for bit; `eval_d` value and derivatives.
- `eval_many_on_scattered_points_and_short_outputs`, `cellular_many_equals_the_old_scalar_code`,
  `warp_many_equals_apply` (1-3 iterations), `render_many_is_thread_independent` (1, 2, 3, 4,
  7 threads).
- `noise::simplex::tests::cell_i64_form_equals_skew2` (edges of the limit, 50,000 random cells).

Unchanged and passing: all E3 noise tests (far-corner word steps, no banding at 256K, no f64,
thread and tile identity), `tests/kernel_threads.rs`, the whole terrane-core suite.

```sh
source tools/agent-env.sh <you> headless
cargo test -j 3 -p terrane-core --lib -- noise::          # 44 tests
cargo test -j 3 -p terrane-core                           # everything
cargo clippy -j 3 -p terrane-core --all-targets -- -D warnings
cargo bench -j 3 -p terrane-core --bench noise -- 'fbm|cellular|warp'
```

## Edits in other packages' files

- `docs/perf/m0/baseline.md` and `baseline.json` (Q1a): appended the section "After M0 close:
  noise speed" and the key `after_m0_close_noise`; nothing removed or changed (the other
  `after_m0_close` entries are from the resample task).
- `docs/dev/handoff/E3.md`: one dated line at the end pointing to this note (handoff rule).
- Everything else is E3's: `crates/terrane-core/src/noise/{value,gradient,simplex,cellular,fbm,
  warp}.rs`, `crates/terrane-core/benches/noise.rs` (new `_many` bench ids next to the old ones).

## Remaining issues

- The one-position path (`render(|w| plan.eval(w))`) is still 180-320 ns per pixel: the i128
  lattice step and the float work per corner remain per pixel. Nodes must fill fields with
  `render_many` / `eval_many`; `eval` is for scattered lookups.
- `terrane-bench` (Q1a, `tools/bench/src/main.rs`) times the one-position path only; its noise
  rows will not show the gain until a `_many` kernel is added there (not done: Q1a's file).
- `tests/kernel_threads.rs` (MT1a) has no `render_many` case; the thread counts 1, 2, 3, 4 and 7
  are covered by `render_many_is_thread_independent` in `noise/fbm.rs`.
- 3D noise (`value3`, `gradient3`, `simplex3`), the damped mode's derivative, and scatter were
  not changed. Simplex sums with about 12 octaves or more exceed 100 ns per pixel per core even
  on the row path (documented).
- Bench numbers are not load-controlled (shared machine, load about 3); treat as +-5 %.
- Unrelated, seen while checking docs: `cargo doc -p terrane-core` with `-D warnings` fails on a
  broken intra-doc link to `RasterImage` in `crates/terrane-core/src/io/common.rs:10` (not
  touched).
- `docs/dev/m0-report.md` section 4 / section 7 item 4 still state the old numbers (the lead's
  file).
