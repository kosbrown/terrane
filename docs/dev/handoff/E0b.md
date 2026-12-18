# Handoff E0b: types and contract draft

Status: done. Commit: "M0 E0b: types and contract draft".

## What was built

All in `crates/terrane-core/src/`; the full list of types and rules is `docs/node-contract.md`
(marked DRAFT; frozen by E1b).

- `region.rs`: `DRect { min, max }`; `Region { origin, px, w, h }` on the world pixel grid with
  `on_grid(px, ix, iy, w, h)`, `world_px() -> [i64; 2]`, `rect`, `pixel_center`, `expand_px`,
  `align_to`, `is_aligned`, `offset_of`, `contains_region`, `intersect`, `coarsen`, `refine`.
  Convention: origin = min corner of pixel (0,0); **row 0 is south** (smallest y).
- `world.rs`: `WorldInfo { rect, height_range, sea_level, seed }` (default 16,384 m, 0..4096 m),
  `height_span`, `px_for_res`, `grid_region(res)`.
- `field.rs`: `FieldKind` (+ `channels()`), `Unit`, `AlignedVec` (64-byte aligned, no unsafe),
  `Field { kind, region, channels, unit, data }` with `new, with_channels, filled, from_vec,
  from_fn, data(_mut), index, get, get_clamped, set, row(_mut), crop, paste, min_max,
  all_finite, bits_eq, bytes`.
- `paths.rs` (`PathSet, PathCurve, Knot, CurveKind`, kurbo `flatten`, `draw_tolerance`,
  `GLOBAL_TOLERANCE_M`), `points.rs` (`PointSet` columns, `Point`), `maskset.rs` (`MaskSet`,
  `FIXED_KEYS`, `is_valid_key` for `user.*` keys).
- `data.rs`: `Data`, `PortKind` (`connect_to -> Connect::{Direct, Implicit, NeedsConvert}`),
  `ResourceId`, `Resource`.
- `params.rs`: `ParamKind` (all kinds of plan 2.3 incl. `LayerList{item, inputs}` with several
  inputs and `Table`), `ParamSpec` (const builders), `UiHint`, `Cond`/`CondValue`,
  `ParamValue`, `GradientValue` (+ `to_color_gradient()` into terrane-color), `Transform2D/3D`,
  `Params` (`defaults`, `normalize`, typed getters returning `Result<_, NodeError>`,
  `canonical_bytes`, JSON).
- `spec.rs`: `NodeSpec` (+ `validate()`), `InputSpec`, `OutputSpec`, `Upsample`, `ActionSpec`,
  `ActionNeeds`, `Locality`, `NodeCost`.
- `node.rs`: `trait Node` exactly as plan 2.3, `InputPlan`, `InputRequest`, `halo_px`,
  `default_input_requests`, `plan_inputs`, `SimState`, `GlobalState`, `ParamEdit`,
  `ActionResult` (with `terrane_color::Palette`, re-exported as `node::Palette`),
  `ConformanceCfg::for_locality`.
- `ctx.rs`: `trait CtxBackend: Send` (object safe; `discard_outputs()`, `eval_thread()`,
  `try_alloc()`), `EvalCtx`, `PrepareCtx`, `ActionCtx`, `Quality`, `LevelInfo`,
  `CoarseOutputs`, `ViewInfo`, and **`MemBackend`** (builders, `run(node)` with `catch_unwind` +
  output validation + discard on error, `run_prepare`, `run_action`, `validate_outputs`).
- `registry.rs`: `Registry` (`add` collects problems, `try_add`, `get`, `spec`, `iter`,
  `by_tag`, `by_category`, `problems`).
- `graph.rs`: `NodeId`, `NodeDoc`, `PortRef`, `Edge`, `GraphDoc` (connect with loop check,
  `topo_order`, `upstream`, `check(&Registry)`), `GraphOp`, `GraphPatch` (atomic `apply`
  returning the inverse, `with_fresh_ids`), `GraphSnapshot`, `GraphError`, `GraphIssue`.
- `variation.rs`: `propose(graph, reg, selection, strength, rng) -> GraphPatch`.
- `ops/hash.rs`: `hash(seed, salt, ix, iy, round) -> u32` in 32-bit word operations only
  (MurmurHash3 rounds over 8 words), `hash_words` (the exact WGSL form), `cell_words`,
  `u64_words`, `mix`, `fmix`, `hash_word`, `combine_seeds`, `to_unit`, `to_signed`, `hash_unit`,
  `BlockRng`, and `TEST_VECTORS` (20 entries; computed by an independent Python implementation;
  cells below and above 2^32, negative cells, the 256K far corner, i64::MIN/MAX).
- `ops/fmath.rs`: libm wrappers (f32 plain names, f64 with suffix `64`), `powi` by squaring,
  `fma`, `lerp`, `saturate`, `smoothstep`, `to_radians`, `fract`.
- `ops/resample.rs`: `Filter::{Nearest, Bilinear, CatmullRom, Area}`, `resample`,
  `resample_smooth`, `upsample(coarse, dst, Upsample, delta_input)`, `sample_nearest/bilinear/bicubic`,
  `catmull_rom_weights`. World-coordinate based, so tiles equal whole.
- `ops/pyramid.rs`: `downsample(f, factor)` (box, requires world alignment), `Pyramid::build`,
  `residual_transfer(in_hi, out_lo)` (the `DeltaOf` rule), `coarse_region`.

## How to use it

```rust
use terrane_core::{ctx::*, node::*, spec::*, data::PortKind, field::*, region::Region};
static SPEC: NodeSpec = NodeSpec { outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
                                   ..NodeSpec::new("pack.flat", "Flat", "landform") };
struct Flat;
impl Node for Flat {
    fn spec(&self) -> &'static NodeSpec { &SPEC }
    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), terrane_core::error::NodeError> {
        let f = ctx.alloc(FieldKind::Height);
        ctx.set("height", f);
        Ok(())
    }
}
let mut b = MemBackend::new(&SPEC, Region::on_grid(1.0, 0, 0, 64, 64));
b.run(&Flat)?;                       // validated outputs in b.outputs()
```

The test `ctx::tests::pointwise_node_runs_on_mem_backend` is the hand-written Pointwise node of
the definition of done (hash noise per world cell); `pointwise_tiled_equals_whole_bit_exact`
runs it as 3 x 3 tiles at an odd offset; `ctx_moves_to_another_thread_and_outputs_can_be_discarded`
moves an `EvalCtx` and a `MemBackend` to other threads and calls `discard_outputs`.

## Deviations from the plan, and why

- `variation::propose` takes a `&Registry` as well (plan 3.x signature has none): it needs the
  param specs to know which params declare `mutation`.
- `ParamKind::{Vec2, Vec3, Angle, Color}` carry a `default` (the plan lists them bare); every
  kind needs a default value. `Enum.default` is the option id.
- `EvalCtx::try_alloc` added next to the infallible `alloc` (budget errors, plan 2.4).
- `ParamValue::Gradient` uses a small `GradientValue` (stops of linear RGBA) rather than
  `terrane_color::Gradient`, so params stay plain data; `to_color_gradient()` converts.
- `Resource`/`ResourceId` are defined in `data.rs` (contract types; E6 owns the store).
- `MemBackend` debug-asserts the thread of `fetch/coarse/parent` only while `run()` is active
  (it records the entering thread); E1's backend should do the same through `eval_thread()`.

## Contract change requests

None (this package owns the contract draft).

## Edits outside the owned files

- `crates/terrane-core/Cargo.toml`: `glam` with feature `serde` (paths and params serialise
  `DVec2`), `serde_json` with feature `float_roundtrip` (rule 9: bit-exact JSON round trip).
- `Cargo.lock`: glam now lists `serde_core` as a dependency (consequence of the feature; no new
  package).

## Known issues

- Resampling and pyramid code is single-threaded; it should move to `ops::par` bands once MT1a
  has landed (results will not change: fixed order per pixel).
- The palette type in `ActionResult::Palette` is terrane-color's `Palette` (E8 landed during this
  package); no placeholder remains.
- `Registry::add` cannot report errors through the pack's `register` signature; the harness must
  check `Registry::problems()`.

## Test command

```sh
source tools/agent-env.sh E0b
cargo test -p terrane-core --lib            # 79 tests pass
cargo clippy -p terrane-core --all-targets -- -D warnings
cargo xtask names
```
