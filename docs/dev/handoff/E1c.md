# Handoff E1c: Tiled request mode

Status: done. Commit: "M0 E1c: Tiled request mode".

## What was built

All in `crates/terrane-core/src/eval/tiled.rs` (plan 2.4 "Two request modes", 2.5 "Build driver"
points 2 and 3, 2.9 "Between tiles", 2.10 "Fallback").

```rust
pub const TILE_PX: u32 = 2048;  MAX_FOOTPRINT_ROWS: u32 = 4;  WORLD_FIELD_MAX_RES: u32 = 8192;
pub fn needs_tiled(r: &Region) -> bool;                               // w or h above 4096
pub struct TileSpec { index, col, row, tx: i64, ty: i64, region: Region }  // row-major from the south
pub fn tile_grid(clip: &Region, tile_px: u32) -> Vec<TileSpec>;       // aligned world tiles cut to clip
pub fn footprint_rows(r: &Region, tile_px: u32) -> u32;
pub fn bounding_region(regions: &[Region]) -> Option<Region>;
pub fn half_roundtrip(v: f32) -> f32;
pub struct StoredField;   // new(Arc<Field>, half), is_half, region, bytes, field() -> Arc<Field> (f32)
pub enum StoredData { Field(StoredField), Masks(Vec<(Cow<str>, StoredField)>) }  // new(&Data, half) -> Option, data(), bytes()
pub fn assemble<'a>(tiles: impl IntoIterator<Item=&'a StoredData>, region) -> Result<Data, NodeError>;
pub struct TiledOpts { tile_px, window: Option<u32>, force: bool, on_tile: Option<TileCallback> }  // Default
pub type TileCallback = Arc<dyn Fn(&TileReady) + Send + Sync>;
pub struct TileReady { tile: TileSpec, data: Data /* f32 */, done, total, attempt: u32 }
pub struct TiledResult { region, port, tiles: Vec<(TileSpec, StoredData)> }  // assemble(), tile_data(i), bytes()
pub struct TiledStats { tiles, tile_px, units, windows, max_window, materialised: Vec<NodeId>,
    materialised_tiles, world_fields: Vec<NodeId>, threads: BTreeSet<String>, peak_tile_cache,
    peak_reserved, restarts, backends: BTreeMap<NodeId, BTreeSet<BackendTag>>, half_colour, direct }
pub struct TiledOutcome { result: Result<TiledResult, EvalError>, report: EvalReport, stats: TiledStats }
pub struct RequestOutcome { result: Result<Data, EvalError>, report: EvalReport, stats: TiledStats }
pub fn evaluate_tiled(exec: &ParallelExecutor, g, target: &PortRef, region, opts: &EvalOpts,
                      topts: &TiledOpts, cancel: &CancelToken) -> TiledOutcome;
pub fn evaluate(/* same arguments */) -> RequestOutcome;   // direct up to 4096 (unless force), else tiled + assembled
```

How it works:

- **One snapshot, all tiles planned first.** The backend snapshot is taken once per attempt
  (largest job = `opts.largest_job`, else one tile). Every target tile is planned with
  `Engine::plan_with`; so a node has one backend in all tiles (`stats.backends`).
- **Materialisation rule** (2.5 point 2), decided on the target plans: a node other than the
  target, with a stored tile-phase step on the request grid (not in the context closure of a
  `prepare`), is materialised when a consumer node is Halo, Pull or Global or it has more than
  one consumer node. Its tiles (aligned blocks cut to the bounding box of what its readers need)
  are units of their own: planned with the node's port(s) as target. A step of the node inside
  another unit's plan is **substituted**: its outputs are assembled from the stored tiles, put
  into the engine cache under the step's key and pinned for the run, then removed. E1's pull pass
  then treats it as a hit and plans none of its inputs. Non-materialised nodes are fused or
  evaluated directly on the padded region by the planner (Pointwise upstream is never assembled).
- **World-field fallback** (2.5 point 3): a Pull step whose declared input region spans more than
  4 tile rows makes the node feeding it a world-field node: its outputs are evaluated once on
  `world.grid_region(min(8192, request res))` (recursively through `evaluate`, so tiled above
  4096) and every step of it on the request grid is substituted by a crop or resample of that
  field. A notice names the node.
- **Units and windows.** Units (target tiles and materialised tiles) are ordered depth-first from
  the target tiles in row-major order, so a materialised tile is made just before its first
  reader. They run in windows of at most `window` units (default: the request's thread count)
  through `ParallelExecutor::execute_batch`: tile jobs are jobs of E1d's scheduler on the one
  evaluation pool; nothing here starts a thread. A window never holds a unit and one it reads.
- **Tile cache with reference counts.** A materialised tile is kept (charged to the engine
  budget, evicting LRU cache entries first) until the last unit that reads it has run.
- **16-bit float colour.** For requests above 4096, colour tiles in the tile cache and in the
  result are stored as IEEE half floats; nodes and callbacks see f32. At or below 4096 (forced
  tiling) everything stays f32.
- **Callback.** `on_tile` runs on the calling (coordinator) thread for every finished target tile,
  in row-major order, with the decoded f32 data.
- **GPU fault.** A window whose batch reports a re-plan ends the attempt: the request starts again
  with a fresh snapshot (the kernel is off now), all tiles of the attempt are dropped, callbacks
  are sent again with `attempt + 1`. E1d's executor removes the failed kernel's cache entries.

## How to use it

```rust
use terrane_core::eval::tiled::{self, TiledOpts, TileReady};
let exec = ParallelExecutor::new(Arc::new(engine));
let topts = TiledOpts { on_tile: Some(Arc::new(|t: &TileReady| { /* upload t.data to the page of t.tile */ })),
                        ..TiledOpts::default() };
let out = tiled::evaluate(&exec, &graph, &target, opts.world.grid_region(8192), &opts, &topts, &cancel);
let data = out.result?;                        // assembled f32 (8K height: 256 MiB)
// or keep the tiles (colour as half floats) without assembling:
let t = tiled::evaluate_tiled(&exec, &graph, &target, region, &opts, &topts, &cancel).result?;
```

## Deviations from the plan, and why

- Materialised tiles are cut to the bounding box of the regions their readers need (2.5 point 2
  says "aligned tiles"): the ring of tiles outside the request is thin, not 2048 wide.
- Substitution goes through the engine cache (insert, pin, run, remove) rather than a new step
  kind, so E1's planner and executor stay unchanged. With `opts.bypass_cache` nothing is
  materialised and the Pull fallback is off (a notice says so); results are still correct.
- Windows run one after another (the next window starts when the slowest job of the previous one
  has finished), not as a sliding window of the scheduler's `.tile(true)` jobs. This uses E1d's
  public batch API as its handoff asked; a sliding window needs exec.rs changes (request below).
- The engine cache (E1) still stores f32 for tile steps; 16-bit float colour applies to the tile
  cache and the result of a tiled request (2.4 "Colour in the cache above 4096").
- The tile cache is RAM only (charged to the budget). Spilling to B1's `TileStore` is for the
  build driver (B2), which needs the disk directory anyway.
- All tiles are planned before the first one runs (plans are small; fine up to 64K; a 256K build
  would plan rows lazily - B2).

## Contract change requests

- E1 (`preview.rs`): answer rungs above 4096 with `tiled::evaluate_tiled` (with `on_tile` sending
  tiles to the viewport pages) instead of stopping at 4096.
- E1d (`exec.rs`, optional): a run that takes units over time (a sliding window of `.tile(true)`
  jobs with the IO ticket) would remove the barrier between windows; and a way to get all outputs
  of a target step (today a unit with several ports has one plan per port, merged by key).

## Edits outside the owned files

None.

## Known issues

- Peak memory is measured with the engine budget and the memory gate, not process RSS (the lib
  tests share one process). 8K colour stub graph, 6 layers, 4 threads, 4 GiB budget: budget peak
  about 1.66 GiB (the engine cache keeps tile entries until LRU evicts them), gate peak 320 MiB,
  tile cache peak 64 MiB, about 7 s for the whole tiled test module (opt-level 3).
- A substituted key overwrites a real cache entry with the same key for the window (then removes
  it); a concurrent request on exactly that padded region would recompute it.
- A materialised node whose read ports include paths or points is not materialised (evaluated on
  the padded region instead). Targets that are paths or points are answered directly by
  `evaluate` and refused by `evaluate_tiled`.
- Speed and the window barrier were not measured. GPU path tested only with `MockExecutor`.

## Test command

```sh
source tools/agent-env.sh E1c
cargo test -p terrane-core --lib -- eval::tiled          # 15 tests, about 7 s
cargo clippy -p terrane-core --all-targets -- -D warnings
```

Definition-of-done tests (`eval::tiled::tests`): `tiled_equals_direct_at_4096_on_three_stub_graphs`
(Pointwise chain bit-exact; Halo and Global with one refine level within 1e-5 of the range; real
2048 tiles), `tiled_equals_direct_at_an_odd_offset_with_small_tiles`,
`peak_memory_of_an_8k_tiled_colour_request_stays_under_4_gb`,
`tile_callbacks_come_in_row_major_order_once_per_tile`,
`never_more_threads_than_the_setting_and_equal_bits_for_1_and_4`, plus
`wide_pull_footprint_reads_a_world_field`, `gpu_fault_in_the_middle_restarts_the_request_on_the_cpu`.
