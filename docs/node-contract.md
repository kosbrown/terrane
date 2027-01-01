# Terrane node contract

**Status: FROZEN** (written by E0b in M0, frozen by the contract trial E1b; see section 13,
"Freeze", and the change log at the end). From now on changes are **additive only** (new
methods with defaults, new optional fields reached through `..Default`/`for_locality`, new
`#[non_exhaustive]` enum variants, new modules) and go through I0. The thread rules (section 8)
are frozen with the contract.

Source of truth for the types: `crates/terrane-core/src/` (`region`, `world`, `field`, `data`,
`paths`, `points`, `maskset`, `params`, `spec`, `node`, `ctx`, `registry`, `error`, `graph`,
`variation`, `ops/{hash,fmath,resample,pyramid}`). Plan references: 2.2 (data model), 2.3 (node
contract), 2.4 (evaluator), 2.5 (Global nodes), 2.9 (threads), 2.10 (GPU).

## 1. Coordinates and grids

- World coordinates are f64 metres. +X east, +Y north, +Z up. Sun azimuth: degrees clockwise
  from north.
- `Region { origin: DVec2, px: f64, w: u32, h: u32 }` lies on the **world pixel grid** of size
  `px`: grid pixel `(i, j)` covers `[i*px, (i+1)*px) x [j*px, (j+1)*px)`; `origin = world_px * px`
  is the min-x, min-y corner of the region's pixel `(0, 0)`. Build regions with
  `Region::on_grid(px, ix, iy, w, h)`; `region.world_px()` gives `[ix, iy]` back exactly.
- Fields are row-major with interleaved channels; **row 0 is the southern-most row**. Image
  export flips. The centre of pixel `(x, y)` is `origin + ((x + 0.5) px, (y + 0.5) px)`.
- Helpers: `expand_px(n)`, `align_to(a)`, `is_aligned(a)`, `offset_of`, `contains_region`,
  `intersect`, `coarsen(f)`, `refine(f)`, `rect()`, `pixel_center`. `DRect { min, max }`.
- `WorldInfo { rect, height_range, sea_level, seed }`; default 16,384 m square at the origin,
  heights 0 to 4,096 m, sea level 0. `height_span()`, `px_for_res(res)`, `grid_region(res)`.

## 2. Data

| Type | Content |
|---|---|
| `FieldKind` | `Height` (m, 1 ch), `Mask` (0..1, 1 ch), `Scalar` (any, `unit` tag, 1 ch), `Vector2` (2 ch), `Color` (linear Rec.709 RGBA, 4 ch) |
| `Unit` | `None Metres Kilometres Millimetres Ratio Percent Degrees Radians MetresPerSecond Celsius Seconds Years Pixels Count` |
| `Field` | `kind, region, channels, unit` + 64-byte aligned f32 storage (`AlignedVec`, no unsafe). `new, with_channels, filled, from_vec, from_fn, data, data_mut, index, get, get_clamped, set, row, row_mut, crop, paste, min_max, all_finite, bits_eq, bytes` |
| `PathSet` / `PathCurve` / `Knot` / `CurveKind` | Bezier or polyline curves; knot `pos, handle_in, handle_out` (offsets), `elevation, width, strength, corner, attrs[4]`. `flatten(tol)` via kurbo: drawing `draw_tolerance(px) = max(0.25 px, 0.05 m)`, global work `GLOBAL_TOLERANCE_M = 0.5` |
| `PointSet` / `Point` | columns `pos [f64;2], z, scale, yaw, class u16, color [u8;4]` of equal length |
| `MaskSet` | `BTreeMap<Cow<'static, str>, Arc<Field>>`. Fixed keys `FIXED_KEYS` (snow, snow_depth, water, water_depth, fresh_water, salt_water, sea, sand, sand_depth, ice, ice_depth, debris, debris_depth, trees, vegetation, wear, deposit, flow); open keys `user.<seg>(.<seg>)*` with `a-z 0-9 _ -`. `insert` rejects other keys |
| `Data` | `Field(Arc<Field>) Paths(Arc<PathSet>) Points(Arc<PointSet>) Masks(Arc<MaskSet>)`; `From` for owned and `Arc` values |
| `PortKind` | `Height Mask Scalar Vector2 Color Path Points Masks`; `connect_to` gives `Direct`, `Implicit` (Mask to Scalar, Height to Scalar) or `NeedsConvert` (the canvas inserts the node tagged `convert`) |
| `ResourceId(u64)` / `Resource` | `Field`, `Bytes{name, bytes}`, `Text`, `Json` (draft; the store is E6's `project::resources`) |

Standard output names: `height mask flow flow_dir wear deposit sediment soil_flow debris
snow_depth water_depth water_type (0 none, 1 river, 2 lake, 3 sea,
4 salt lake) points masks`.

## 3. Parameters (`params.rs`)

- `ParamKind`: `Float{min,max,soft_min,soft_max,default,step,unit,log}`, `Int{min,max,default}`,
  `Bool{default}`, `Enum{options:&[(id,label)], default:id}`, `Seed`, `Vec2{default}`,
  `Vec3{default}`, `Angle{default}` (degrees), `Color{default}` (linear RGBA), `Gradient`,
  `Curve1D`, `Text`, `FilePath{filters}`, `Transform2D`, `Transform3D`, `Region`,
  `Paths{closed:Option<bool>, per_knot}`, `Paint{kind}`, `PaletteRef`,
  `LayerList{item:&[ParamSpec], inputs:&[&str]}` (several parallel variadic inputs: connection
  `i` of each named input belongs to item `i`), `Table{columns, max_rows}`.
- `ParamSpec { id, label, group, kind, ui: UiHint, help, visible_when: Option<Cond>, mutation: Option<f32> }`
  with const builders `new`, `float`, `.group() .help() .ui() .visible_when() .mutation()`.
  `UiHint`: `Auto Slider LogSlider Drag Dial Dropdown Segmented Multiline Hidden`. `Cond`: `Is IsNot
  Greater Less All Any` over `CondValue::{Bool, Int, Enum}`.
- `ParamValue` (JSON tagged `{"t":..,"v":..}`): `Float(f64) Int(i64) Bool Enum(String) Seed(u64)
  Vec2 Vec3 Angle Color([f32;4]) Gradient(GradientValue) Curve1D(Vec<[f32;2]>) Text FilePath
  Transform2D Transform3D Region(Option<DRect>) Paths(PathSet) Paint(Option<ResourceId>)
  PaletteRef(Option<String>) List(Vec<Params>)` (LayerList items and Table rows).
- `Params`: ordered map id to value. `Params::defaults(specs)`; `Params::normalize(specs, raw)`
  checks every value (`ParamSpec::check`: wrong type and non-finite numbers are errors, numbers
  are clamped to the hard range, gradients and curves sorted, path closure forced), fills
  defaults and drops unknown ids. Evaluators hand nodes normalised params. Typed getters return
  `Result<_, NodeError>` (`float, float32, int, bool, choice, seed, vec2, vec3, angle_deg, color,
  gradient, curve, text, file_path, transform2d, transform3d, region, paths, paint, palette_ref,
  list`), so nodes use `?` and never panic on a parameter.
- Rule 9: params round-trip through JSON bit-exactly (`serde_json` with `float_roundtrip`);
  `canonical_bytes()` (ordered JSON) is the form hashed into cache keys.

## 4. NodeSpec (`spec.rs`)

```rust
pub struct NodeSpec {
  pub type_id: &'static str,          // "pack.name", a-z 0-9 _, never changes
  pub label, category, help: &'static str,
  pub tags: &'static [&'static str],  // roles: "convert", "paint-mask", "output", "combine"
  pub impl_version: u32,              // starts at 1; raised on any change of the result
  pub inputs: &'static [InputSpec],   // {id, label, kind: PortKind, required, variadic, combine}
  pub outputs: &'static [OutputSpec], // {id, label, kind, upsample: Upsample}
  pub params: &'static [ParamSpec],
  pub actions: &'static [ActionSpec], // {id, label, help, needs: ActionNeeds{inputs_res, viewport, out_dir}}
  pub locality: Locality,             // Pointwise | Halo | Pull | Global{base_res, default_res, max_res} | Vector
  pub maskable: bool,                 // framework mask blend; needs `primary`
  pub primary: Option<(&'static str, &'static str)>,   // (input, output) of the same kind
  pub context_inputs: &'static [&'static str],         // read with ctx.coarse
  pub cost: NodeCost,                 // {ns_per_px, mem_layers}; Q1b replaces with measurements
  pub detail: bool,                   // exempt from resolution coherence
  pub output_adjust: bool,            // Output-adjust group on the first height output (HL18; default true)
}
```

`NodeSpec::new(type_id, label, category)` is a const base for struct-update syntax.
`NodeSpec::validate()` lists every problem: type_id form, empty label, impl_version 0, no
outputs, duplicate ids, `DeltaOf` naming a non-field input, a Vector node with a non-Path
output, primary kinds, maskable without primary, unknown context inputs, Global resolutions
out of order, LayerList inputs that are not variadic, float/int/enum defaults out of range.
`Registry::add` refuses invalid specs.

`InputSpec.combine` says what a second wire on an input that takes one wire means, for example
`Combine::Ground` for two shapes or `Combine::One` when no combination has a meaning. `Auto` is
enough for a mask, a color, a mask set and a height that is required or primary; every other input
must say its rule (change log row 19).

`Upsample`: `Smooth` (Catmull-Rom up, area average down), `DeltaOf(input)` (residual transfer
`out_hi = in_hi + up(out_lo - down(in_hi))`, `down` a box/area filter), `Nearest` (id maps).
Implemented in `ops::resample::{resample, resample_smooth, upsample}` and
`ops::pyramid::residual_transfer`, all in world coordinates. `Smooth` and `Nearest` are
tile-invariant. `DeltaOf` is tile-invariant too when its input carries the margin the transfer
reads: `ops::resample::delta_margin_region(dst, coarse_px)` (the coarse cells covering `dst` plus
`DELTA_MARGIN_COARSE_PX` = 2 on every side, on `dst`'s grid). `upsample` runs the transfer on
the whole input it gets and cuts the result to `dst`, and the engine plans the `DeltaOf` input
on that margin for the Halo fallback, resolution overrides and the refine levels of Global nodes
(so on a refine level `ctx.field(input)` of a `DeltaOf` input can be larger than its halo
region: read it through `offset_of`). For `ctx.apply_coarse` the margin is the node's own halo
on that input. (Until verification fixed this, the engine cropped the input first and was not
tile-invariant within about 8 px of a tile edge; E1b's `trial.thermal` still does its transfer
itself, which stays valid.)

**Framework names** (`spec::framework`, kept equal to the evaluator's constants by a test):
`fx.mask` (the mask input every `maskable` node gets; `NodeSpec::framework_input(port)` gives
its kind, and `GraphDoc::check` accepts one wire into it), `fx.strength` (the mask blend
strength parameter), `fx.preview_sim_res` and `sim_res` (Global simulation resolution params), and the Output-adjust group `fx.adjust.*`
(HL18, `eval::adjust`; change log row 15). Packs never declare ports or params with these names.

## 5. The Node trait (`node.rs`)

```rust
pub trait Node: Send + Sync + 'static {
  fn spec(&self) -> &'static NodeSpec;
  fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 { 0.0 }          // metres per input; ceil to px
  fn align_px(&self, p: &Params) -> u32 { 1 }                                 // input regions aligned on the world grid
  fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan { InputPlan::FromHalo } // pure
  fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError>  // Global only
  fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError>;               // writes outputs exactly on ctx.region()
  fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError>
  fn action_inputs_res(&self, id: &str, p: &Params) -> Option<u32>   // default: needs.inputs_res
  fn conformance(&self) -> ConformanceCfg { ConformanceCfg::for_locality(self.spec().locality) }
}
```

- `halo_m`, `align_px` and `input_regions` run in the planner, before any eval: they must be
  cheap and pure; a panic in them fails the node's step (`NodeError::Panic`), and a halo that
  is not finite fails it with `Contract`.
- `InputPlan::{FromHalo, Explicit(Vec<InputRequest{input, region, lod}>)}`. `FromHalo` means:
  for every input, `out.expand_px(halo_px(halo_m, px)).align_to(align_px)`
  (`node::default_input_requests`, `node::plan_inputs`; `halo_px` is a ceil that ignores float
  noise below 1e-9 px).
- `GlobalState(Arc<dyn SimState>)`; `SimState: Any + Send + Sync { fn bytes(&self) -> u64;
  fn field(&self, id: &str) -> Option<&Field> { None } }`; read in the tile phase with
  `ctx.global::<T>()`, or by name with `ctx.global_field(id)` (row 12).
- `ActionResult::{ParamEdits(Vec<ParamEdit{param, value}>), GraphEdits(GraphPatch),
  FileWritten(PathBuf), Paths(PathSet), Palette(terrane_color::Palette),
  ResourceEdit(ResourceId, Resource), Image(Field)}`; the app applies one result as one undo step.
- `ConformanceCfg { size, sim_res, param_sets_quick, param_sets_full, iteration_scale, tile_tol,
  coherence_rms, max_ns_per_px, volume, far_field, structural }` (`far_field`: the node is a
  far-field approximation, tile tolerance `FAR_FIELD_TILE_TOL` = 4/255; `structural:
  Option<StructuralTest>`, e.g. `StructuralTest::stream_overlap(output, threshold)` with
  `STREAM_OVERLAP_DILATE` = 2 cells and `STREAM_OVERLAP_MIN_COVER` = 0.8; both off by default). Defaults (`for_locality`): Pointwise 1024, tile_tol 0
  (bit-exact), 100 ns/px; Halo and Pull 512, 1e-5 of range; Global 256 with simulation
  resolution 64-128 and `iteration_scale` 0.25, structural coherence test; Vector 512; 4
  parameter sets in the quick tier and 16 in the full tier; coherence RMS 2 % of range.

## 6. Contexts (`ctx.rs`)

`EvalCtx<'a> { backend: &'a mut dyn CtxBackend }`. E1 supplies the real backend; E0b ships
`MemBackend`. Methods:

| Method | Meaning |
|---|---|
| `region() world() world_px() p() seed() quality()` | request region, world, its pixel (0,0) in world pixels, normalised params, node seed, `Quality::{Draft, Preview, Final}` |
| `field(id) fields(id)` | input field(s) on that input's own padded, aligned region; `fields` in slot order (variadic) |
| `paths(id) points(id) masks(id)` | other inputs |
| `coarse(id)` | whole-world input at the simulation resolution (Global inputs, and the `context_inputs` of any node) |
| `global::<T>()` | `prepare` result |
| `parent(output)` | Global nodes: this node's output one refine level below, upsampled onto this region (at most 4x). Only for a node whose spec sets `reads_parent`; without it, the call fails the step |
| `level()` | `LevelInfo { ratio_to_parent, is_final }` (`LevelInfo::FINAL` for direct requests) |
| `fetch(id, r)` | lookup of a region declared in `input_regions`; anything else is `NodeError::Contract` |
| `resource(id)` | `Option<Arc<Resource>>` |
| `wants(output)` | skip outputs nobody wants |
| `alloc(kind) try_alloc(kind) scratch(w,h,c)` | zero fields on the region (`try_alloc` reports the budget) |
| `apply_coarse(&CoarseOutputs)` | outputs computed coarse; the backend brings each onto the region by its `Upsample` rule |
| `set(id, impl Into<Data>)` | set an output; fields must cover exactly `region()` |
| `stat(key, v) warn(msg)` | statistics and notices |
| `cancelled() -> Result<(), NodeError>` | `Err(Cancelled)` once cancelled |
| `progress(f)` | 0..1 |

`PrepareCtx` (inputs at S on the world plus 5 % margin) and `ActionCtx` (plus `view: ViewInfo`
with sun azimuth/elevation and camera, `out_dir`, and `target` with `node()` / `graph()`, row 13) share the read methods, `alloc`, `stat`,
`warn`, `cancelled`, `progress`.

`CtxBackend: Send` is object safe. Besides the lookups above it has `discard_outputs()` (drop
every output set so far: used after a failed GPU attempt or a failed eval), `eval_thread()`
(the thread that entered `eval`, for the debug check), `try_alloc` (budget hook) and
`cancel_handle() -> Option<Arc<AtomicBool>>` (default `None`; the request's cancel flag, which
the GPU attempt passes to `GpuExecutor::run_cancellable`).

`MemBackend::new(spec, region)` with builders `with_world, with_params (normalises),
with_seed, with_quality, with_level, input(id, data), coarse_input, parent_output, global,
fetch_source, declare, declare_plan(node), resource, want`; runners `run(node)` (eval inside
`catch_unwind`, then `validate_outputs`, outputs discarded on any error), `run_prepare`,
`run_action`; readers `outputs, output, output_field, take_outputs, stats, warnings,
last_progress, cancel_flag`.

## 7. Rules for node authors

1. **Output size**: every output field equals `ctx.region()` (checked by the backend).
2. **Determinism**: the same bits for every thread count on the CPU path. Randomness only from
   `ops::hash::hash(seed, salt, ix, iy, round)` keyed by world cell; a stream (`BlockRng`) is
   seeded per world-aligned block, never per thread or band. Parallel updates are Jacobi or
   merged in a fixed order. Maths that affects results uses `ops::fmath` (libm), never the std
   `sin/exp/powf/mul_add ...` (clippy enforces it).
3. **No hidden state**: no statics, no file writes outside `ctx`, no panic on a missing optional
   input. Return `NodeError`; never panic across the node boundary (a panic becomes
   `NodeError::Panic` but is a bug).
4. **Pull nodes** declare every region they read in `input_regions`; `ctx.fetch` is a lookup.
5. **Global nodes**: rotated or resampled working grids only in `prepare`; the tile phase works
   on the world pixel grid.
6. **Local pyramids**: a node that builds one in its tile phase returns `align_px` = the coarsest
   factor, so coarse levels sit on the same lattice in every tile (`ops::pyramid` refuses
   unaligned regions).
7. **Packs do not depend on other packs.** Each pack has `pub fn register(r: &mut Registry)`
   calling `r.add(node)`; problems are collected in `Registry::problems()`.
8. **Bypass** passes `primary` through, and the mask set input to the mask set output; **mask blend** of `maskable` nodes is done by the
   framework (`out = lerp(primary_in, out, mask * strength)`).
9. **impl_version** is raised on any change of the result.
10. **Paths and points are not region-bound** (the harness and the tiled request pass them
    through, never crop or merge them): a node that makes points or paths makes the same set for
    every request region of a world, reading whole-world inputs through `context_inputs` /
    `ctx.coarse` (trial: `trial.points`).
11. **Scatter halo**: a node that scatters with `ops::scatter` declares `halo_m =
    ScatterCfg::halo_m()` (5 r) for the inputs its density reads, so tiles keep the same points.

## 8. Thread rules (plan 2.9)

- `eval` and `prepare` may be called for different regions **at the same time** on different
  threads. Nodes hold no mutable state.
- Parallel loops use **`ops::par` only** (`BAND_ROWS = 32`, `for_rows`, `for_rows_mut`,
  `for_rows_mut_n`, `map_reduce`, `for_blocks`, `for_blocks_collect`, `for_each_chunk`,
  `map_chunks`, `join`, `sort_by_key`; owner MT1a). Direct rayon calls, thread spawns,
  thread-locals that affect results and reading the thread count are contract errors; a clippy
  `disallowed-methods` rule checks this in terrane-core (except `ops/par.rs` and `eval/`),
  terrane-light and every pack crate.
- `ctx.fetch`, `ctx.coarse` and `ctx.parent` are called **only from the thread that entered
  `eval`**, before any parallel section (debug assertion on the thread id when the backend
  reports it; `MemBackend::run` does).
- `CtxBackend` is `Send`: the engine can move a context to another thread (the GPU lane).
- `ctx.cancelled()` is checked **at least once per band, chunk or iteration**; cancel latency
  for a node is 100 ms.
- Reductions (sums, means, volume) use the ordered reductions of `ops::par`
  (`map_reduce`, `map_chunks`, `for_blocks_collect`); no atomics on float data.

## 9. GPU hook

A node never needs a GPU and holds no GPU code; `Node` and `NodeSpec` do not change for the
GPU. Kernels are attached by `type_id` in the `GpuRegistry` and name the `impl_version` they
match. `ops::hash` uses 32-bit word operations only and exports `TEST_VECTORS` (cells below and
above 2^32 and negative cells), so the WGSL copy gives the same integers. The engine side (backend
choice, backend tag in the cache key, attempt wrapper with CPU fallback, `CtxBackend: Send`,
`discard_outputs`) and the kernel side are described in **`docs/gpu-contract.md`** (owner GP0).

## 10. Graph, registry, variations

- `Registry`: `add`, `try_add`, `get`, `spec`, `iter` (type_id order), `by_tag`, `by_category`,
  `problems`.
- `GraphDoc { nodes: BTreeMap<NodeId, NodeDoc>, edges: Vec<Edge>, next_id }`,
  `NodeDoc { type_id, params, bypass, override_res, label, pos, note }` (`note`: HL13, change
  log row 16),
  `Edge { from: PortRef, to: PortRef, slot }`. `add_node, insert_node, remove_node, connect`
  (refuses loops: "This would create a loop", occupied slots), `disconnect, incoming, outgoing,
  upstream, topo_order` (deterministic), `check(&Registry)` (unknown types and ports, kinds that
  need Convert, missing required inputs, several wires into a single input, invalid params, loops).
- `GraphPatch { ops: Vec<GraphOp> }` with `AddNode RemoveNode Connect Disconnect SetParam
  SetBypass`; `apply` is atomic and returns the inverse; `with_fresh_ids(doc)` renumbers the
  local ids of an action's patch.
- `GraphSnapshot`: shared read-only copy with a revision; `inputs(node, port)` in slot order.
- `variation::propose(graph, registry, selection, strength, rng) -> GraphPatch`: new seeds for
  every `Seed` param of the selected nodes plus jitter of params that declare `mutation`
  (Float/Int within the soft range, Angle, Vec2/Vec3, Color, Bool, Enum), deterministic.

## 11. Errors

`NodeError::{Contract(String), MissingInput(String), BadParam{id, msg}, Cancelled,
OutOfBudget{bytes}, Io(String), Panic(String), Failed(String)}`; `GraphError::{NoNode,
NodeExists, Cycle, Occupied, NoEdge}`.

## 12. Conformance rules

The harness (`terrane_testkit::conformance`, E7) checks rules 1-11 of plan 2.3 with the sizes of
`ConformanceCfg`; rule 12 (GPU parity) is `terrane-testkit-gpu` (GP1c). Summary: output size;
determinism at 1 and 4 threads (2 and 7 in the full tier); tile invariance (a) 3 x 3 tiles at an
odd non-zero offset and (b) the coarse path with forced context resolution and a 32 px halo cap,
bounds Pointwise bit-exact, Halo/Pull/Global 1e-5 of range, far-field 4/255; resolution
coherence (RMS 2 % or a structural test; `detail` nodes exempt); cancel within 100 ms; no hidden
state; finite output including the far corner of a 256K grid; volume; bypass and JSON
round-trip; declared regions; speed guideline 100 ns/px for Pointwise.

## 13. Freeze (E1b)

The contract trial (pack `terrane-pack-trial`, feature `trial-nodes` of `terrane-nodes`) ran one
node per contract feature through the conformance harness in both tiers, at 1, 2, 4 and 7
threads, direct and tiled: Pointwise noise, Halo blur (maskable), Pull rotated placement, Global
thermal (prepare, tile phase, one refine level, `for_rows_mut_n`, two regions at the same time),
a Vector path node, a Points producer, a Masks pass-through, a layer stack with two variadic
inputs, a table node with open mask keys and fixed layer outputs, a node with one action per
`ActionResult` kind, and one fixture node per `ParamKind` (a `convert` node and a `paint-mask`
node among them). Two trial GPU kernels (noise, blur) passed rule 12 on lavapipe, direct, tiled
and with forced fallback. Fixture documents for UI scripts are in `tests/fixtures/`.

**Stream-overlap target: confirmed** at 80 % of the fine result's stream pixels inside the
coarse stream mask dilated by 2 coarse cells (`STREAM_OVERLAP_MIN_COVER`,
`STREAM_OVERLAP_DILATE`). Trial evidence (thermal deposit, S = 128 against 256, three iteration
counts): 0.96-0.99 without dilation, 1.0 with 1 or 2 cells. The thermal deposit is broad, not
channelled, so the erosion pack measures it again on real streams and may ask for an additive
per-node override (the field is per node already).

The contract is **frozen** with the change log below. Later changes are additive only.

## Change log

Rows 1-7 applied by E1b at the freeze (the requests came from the M0 handoff notes); later rows are fixes from the M0 verification.

| # | Change | Files | Asked by |
|---|---|---|---|
| 1 | `spec::framework` names (`fx.mask`, `fx.strength`, `fx.preview_sim_res`, `sim_res`) and `NodeSpec::framework_input`; a test keeps them equal to the evaluator's constants | `spec.rs` | E1 |
| 2 | `GraphDoc::check` accepts one wire into `fx.mask` of a maskable node (and reports several) | `graph.rs` | E1 |
| 3 | `GpuExecutor::run_cancellable(reserve, cancel, job)` (default calls `run`); `CtxBackend::cancel_handle()` (default `None`, `MemBackend` and the engine's step backend give the request flag); the GPU attempt passes it; `WgpuExecutor` overrides it with `run_with_cancel` | `gpu/types.rs`, `ctx.rs`, `eval/backend.rs`, `eval/engine.rs`, `terrane-gpu/src/executor.rs` | GP1a, GP1c |
| 4 | `ConformanceCfg::far_field`, `ConformanceCfg::structural`, `StructuralTest::StreamOverlap`, `FAR_FIELD_TILE_TOL`, `STREAM_OVERLAP_MIN_COVER`, `STREAM_OVERLAP_DILATE` (off by default; the harness may use them additively) | `node.rs` | E7 |
| 5 | `Resource` is `#[non_exhaustive]`, so a `Resource::Paint` variant can be added later without a breaking change (the variant itself is deferred: paint layers stay `Bytes` "paint.tpaint") | `data.rs` | E6 |
| 6 | Rules 10 (paths and points are not region-bound) and 11 (scatter halo = `ScatterCfg::halo_m()`) written down | this file | E1b, E3 |
| 7 | `DeltaOf` tile variance recorded as a known issue (section 4) with the node-side workaround | this file | E1b |
| 8 | `DeltaOf` tile variance fixed: `upsample` keeps the input's margin, the engine plans the `DeltaOf` input on `ops::resample::delta_margin_region` (new, additive); `WorldInfo::grid_region` ignores float noise (49 px across gave 50 rows); the mask blend is exact at t = 0 and 1 for non-finite values and treats a NaN mask as 0 | `ops/resample.rs`, `eval/engine.rs`, `world.rs`, `eval/mask_blend.rs`, this file | M0 verification (engine) |
| 9 | The planner calls `halo_m`, `align_px` and `input_regions` inside `catch_unwind`: a panic there fails the node's step with `NodeError::Panic` (it used to unwind through `evaluate`). An infinite halo, or an input region above `eval::engine::MAX_INPUT_SIDE_PX` (2^22) px a side, fails the step with `Contract`. `GraphDoc::topo_order` no longer reports an edge from a missing node as a loop; `Field::get_clamped` of an empty field gives 0; `Params::normalize` also rejects non-finite `Region` and `Paths` values (section 3) | `eval/engine.rs`, `graph.rs`, `field.rs`, `params.rs` | M0 verification (engine) |
| 10 | `Engine::with_pool(self, Arc<EvalPool>) -> Self` (the engine uses a process's own evaluation pool for requests of its size) and `Engine::pool_for(&self, threads) -> Result<Arc<EvalPool>, EvalError>` (public form of the internal pool lookup; 0 threads counts as 1). Additive; the CLI keeps one pool per process and hands it to the GPU executor (`ExecutorOptions::eval_pool`) | `eval/engine.rs` | M0 gaps round 2 (E9, GP1a) |
| 11 | `EvalCtx`, `PrepareCtx` and `ActionCtx` get `cancel_handle() -> Option<Arc<AtomicBool>>` (reads `CtxBackend::cancel_handle`), so a node can hand the request's cancel flag to the terrane-light kernels (`horizon_scan`, `sun_shadow`, `CoarseShadow::compute`), which check it inside their parallel loops. Additive | `ctx.rs` | N16 |
| 12 | `SimState::field(&self, id) -> Option<&Field>` (default `None`), `GlobalState::field(id)` and `EvalCtx::global_field(id)`: named fields of the `prepare` state, for the node's GPU kernel, which lives in another crate and cannot name the state type. Additive | `node.rs`, `ctx.rs` | GP4b |
| 13 | `ActionCtx::target: Option<ActionTarget>` (`ActionTarget { node: NodeId, graph: Arc<GraphDoc> }`), `ActionCtx::node()`, `ActionCtx::graph()` and `MemBackend::with_action_target(node, graph)`: an action can know its own node and read its graph, so it can return a `GraphPatch` that edits its own node (Surface Style's Expand replaces the node by its chain and rewires it). `None` when the caller does not give them; the app and the CLI give them. Additive | `ctx.rs`, `terrane-app-core/src/node_actions.rs`, `terrane-cli/src/cmd/eval.rs` | N06 (M2 gaps round 1) |
| 14 | Hidden links (HL14): new module `graph::links` (type ids of Send, Receive and Wire Point, `CHANNEL_PARAM`, `PASS_PORT`, `hidden_edges`, `resolved_edges`, `is_hidden_input`, ...). `GraphDoc::upstream` and `GraphDoc::topo_order` count the hidden link `Send.height -> Receive.height` of a channel, so `connect` refuses a loop through it; new `GraphDoc::edges_with_links` and `GraphDoc::set_param` (refuses a channel change that closes a loop; `GraphOp::SetParam` and the app's `Edit::SetParam` use it); `GraphOp::RemoveNode` refuses removing a Send whose channel another Send would take over into a loop; `GraphDoc::check` counts hidden links for required inputs and reports link problems; `GraphSnapshot::inputs` resolves sources through Send, Receive and Wire Point (a pass-through node without a resolution override is skipped), so a graph with a hidden link plans the same cache keys as with a direct wire. Additive: graphs without these nodes behave as before | `graph.rs`, `graph/links.rs`, `terrane-app-core/src/edits.rs` | HL14 (M3) |
| 15 | Output-adjust group (HL18): new field `NodeSpec::output_adjust: bool` (default `true` through `NodeSpec::new`; the volume-rule nodes, i.e. the Surface pack nodes, Gully Carve, Detail Transfer and Debris Settle, set it to `false`; so do the pass-through nodes Send, Receive and Wire Point, which evaluation skips, so a group on them would never reach the nodes after them), new framework name `spec::framework::FX_ADJUST_PREFIX` (`fx.adjust.`), new module `eval::adjust` (`PARAMS`, `Adjust`, `adjusted_output`, `mix_input`, `supports`) and new field `eval::engine::Step::adjust`. The evaluator applies the group pointwise to the node's first height output after `eval` and before the mask blend, on the final level only; a set group enters the step's cache key. An absent or all-default group is skipped, so every existing result and cache key stays bit-equal. Additive | `spec.rs`, `eval/adjust.rs`, `eval/engine.rs`, `eval/exec.rs` (test literal), nine volume-rule specs in the surface, rock, compose and erosion packs | HL18 (M3) |
| 16 | Node note (HL13): new field `NodeDoc::note: Option<String>` (`#[serde(default, skip_serializing_if = "Option::is_none")]`; the project file reads and writes the node key `note` only when it is set). The evaluator never reads it, so no result or cache key changes; a file without notes loads and saves unchanged (test `fixture_files_save_unchanged`). The app's `Edit::SetNote` changes it (trimmed, at most `NOTE_MAX_CHARS` = 200 characters). Additive | `graph.rs`, `project/format.rs`, `terrane-app-core/src/edits.rs` | HL13 (M3) |
| 17 | Tile-phase offload (GP7): new module `node::offload` (`TileOffload` with `host` and `jacobi`, `JacobiJob`, `CpuOnly`, `on_host`, `run_jacobi`), new method `SimState::tile_phase(&self, ctx, off) -> Option<Result<(), NodeError>>` (default `None`) and `EvalCtx::global_state() -> Option<GlobalState>`. A Global node can run its own tile phase for its GPU kernel, which lives in another crate: the node gives its Jacobi loops (by loop id and constant layout) to the offload and runs the rest through `host`; the CPU path calls the same code with `CpuOnly`, so CPU results stay bit-equal. Additive | `node.rs`, `node/offload.rs`, `ctx.rs` | GP7 (M5) |
| 18 | Empty slots of a variadic input keep their number: new `CtxBackend::slots(&self, id) -> &[u32]` (the slot of each field of `fields(id)`, in the same order), `EvalCtx::slots(id)` and `EvalCtx::slot_fields(id)` (the fields by slot; the same on `PrepareCtx` and `ActionCtx`), `MemBackend::input_at(id, slot, data)` (`input` appends as before), `GraphSnapshot::input_slots(id, port)` and `InputBinding::slots`. A node whose list or second input belongs to a slot (Color Layers, Layer Stack, Switch, the Splat layers of Output) must use the slot, not the position in `fields`. Wires with the same slot number, from old files, take one slot after the other. The slots enter the cache key only when one is empty, so the keys of all other graphs stay | `ctx.rs`, `graph.rs`, `eval/engine.rs`, `eval/backend.rs`, `build/plan.rs`, `build/export_splat.rs` | v1.1.3 |
| 19 | What a second wire on an input means: new field `InputSpec::combine: Combine` with the const builder `.combine(..)`, the enum `spec::Combine` (`Auto`, `Ground`, `Add`, `Max`, `Union`, `Overlap`, `Mix`, `Same`, `Collect`, `Own`, `Choose`, `One`) and `InputSpec::combine_rule(primary)`, which gives the usual meaning of the kind for `Auto` and `None` where the node must say it. `InputSpec::new` sets `Auto`, so old specs compile. Evaluation and cache keys do not read it. The test `terrane-nodes/tests/combine_rules.rs` fails for an input without a rule. New tag `combine`: a node that the app can add for a second wire, or that takes one more wire itself | `spec.rs` | v1.1.3 |
| 20 | Parameters that only the tile phase uses: new method `Node::eval_only_params(&self) -> &'static [&'static str]` (default: none). The planner gives `prepare` the default values of these parameters, so a change of one keeps the state, and `prepare` cannot read the real value. List a parameter only with a test that `prepare` is a cache hit and the bits equal a run with an empty cache. `CacheValue::State` also keeps the warnings and statistics of `prepare`, and a request that takes the state from the cache reports them again. Additive | `node.rs`, `eval/engine.rs`, `eval/exec.rs`, `eval/cache.rs`, `eval/request.rs` | 1.1.7 |
| 21 | Salt water: the fixed mask key `salt_water` (`FIXED_KEYS` has 18 keys now; the mask set nodes read the list) and the value 4 (salt lake) of the output `water_type`. A file without them reads as before. Additive | `maskset.rs` | 1.2.7 |
| 22 | `NodeSpec::plain_prepare: bool` (default `false`): `prepare` always reads its inputs directly on the grid S. Without it, a request finer than S gives `prepare` the box-filtered inputs of a 2x supersample, so a preview and a build get slightly different numbers. For nodes that place things (villages, ore), which must not move. Off, every result and cache key stays. Additive | `spec.rs`, `eval/engine.rs` | 1.2.7 |
| 23 | `ConformanceCfg::no_primary: bool` (default `false`): rule 9 gives a note, not a fault, for a node without a primary pair on purpose (its first output is a picture or a new map). Muted, such a node gives zeros, as before. Additive | `node.rs`, `terrane-testkit/src/conformance.rs` | 1.2.7 |
| 24 | Extra number columns of points: new field `PointSet::extra: PointExtra` (`names`, `values`; -1 = `points::NOT_KNOWN`). `push` and `FromIterator` fill -1; `get` does not read them; `is_consistent` checks them. A node that filters points keeps the columns in step (`PointExtra::select`) or drops all of them. CSV and PLY write them after the known columns; USD leaves them out. A set without extra columns saves and exports the same bytes as before, but for the PLY comment, which now says that the yaw is in degrees. Additive | `points.rs`, `data.rs`, `io/points_out.rs` | 1.2.7 |
| 25 | `UiHint::LogSlider`: a Float slider with equal steps for equal factors, for a value of a very wide range. The track goes from `soft_min` (above 0) to `soft_max`; when the hard minimum is 0, the first 2 % of the track are 0. A typed number can be anything in the hard range. The field `log` of `ParamKind::Float` is still not read. Additive | `params.rs`, `terrane-ui-kit/src/widgets/slider_field.rs`, `terrane-panel-inspector/src/{model,param_ui}.rs` | 1.2.7 |
| 26 | `NodeSpec::reads_parent: bool` (default `false`): a Global node sets it when its tile phase reads `ctx.parent`. Without it, a request finer than S runs only the level of the request, not the levels below it; `ctx.parent` then fails the step with `Contract`. Input regions and results stay, also for an output with `DeltaOf`; the cache keys of such a level change. With companions in the request, the planner still plans the levels below, because a companion can read their inputs, but runs only what a companion takes. Of the nodes of the package only the Trial Thermal node sets it | `spec.rs`, `eval/engine.rs` | after 1.2.8 |
| 27 | A bypassed node with a mask set input and output (`PortKind::Masks`) hands the mask set on. Before, its mask set was empty. No change for its other outputs | `eval/engine.rs` | 1.2.8 |

Deferred (not contract, or additive later; owners named in the E1b handoff): preview and
sliding-window changes of the executor (E1c, E1d), one-call reservations in the scheduler and
`EvalPool::spawn` (MT1b), a process-owned GPU lane, a crop helper and per-GPU-step report
entries (GP1a, GP1c: kernel side, still draft), `Rgba` as the core colour type (E8: declined,
colour params stay `[f32; 4]`).
