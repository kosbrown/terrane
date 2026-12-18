# Handoff E1b: Contract trial, fixtures and freeze

Status: done. Commit: "M0 E1b: Contract trial, fixtures and freeze".

## What was built

### Trial pack `crates/packs/terrane-pack-trial` (feature `trial-nodes` of terrane-nodes)

`pub fn register(r: &mut Registry)` adds 32 nodes: 10 trial nodes and 22 fixture nodes.

| Node | Contract feature tried |
|---|---|
| `trial.noise` | Pointwise source: value noise on hashed world-cell lattices (1-4 octaves), per-row lattice cache, bit-exact tiles (`noise::{NoiseParams, axis_table, lattice, render, value_at}`) |
| `trial.blur` | Halo, maskable: separable box mean in f32, fixed order, one multiply by `inv_count` (`blur::{radius_px, inv_count, box_mean}`) |
| `trial.place` | Pull: rotated, offset placement, bilinear; `input_regions` = `Explicit` bounding box of the transformed region (`place::Placement`) |
| `trial.thermal` | Global `{64, 256, 8192}`: `prepare` = Jacobi thermal relaxation at S on world + 5 % with `ops::par::for_rows_mut_n` (height and deposit in one pass); tile phase `height = input + bilinear(state delta)`, deposit from the state (first level) or `ctx.parent` (refine level); structural rule-4 test (`thermal::{relax, ThermalState, DEPOSIT_SCALE_M, DEPOSIT_STREAM_THRESHOLD}`) |
| `trial.path` | Vector: rings with jittered knots, `Paths` param with per-knot `width`, optional Path input |
| `trial.points` | Points producer (not region-bound: whole-world set, `z` from the `context_inputs` coarse height) and a Pointwise `density` mask |
| `trial.masks` | Masks pass-through (optional invert) |
| `trial.stack` | Layer stack: `base`, two variadic inputs (`layers`, `layer_masks`), `LayerList` param (mode, opacity) |
| `trial.table` | Table param with open mask keys (`user.<key>`) and fixed layer outputs `snow`, `sand` |
| `trial.actions` | One action per `ActionResult` kind: ParamEdits, GraphEdits, FileWritten, Paths, Palette, ResourceEdit, Image |
| `trial.param_<kind>` (21) | One fixture node per `ParamKind`; output `value` (Scalar) = the param's scalar + a small ramp. `trial.param_paint` is tagged `paint-mask` and outputs the rendered stroke mask; `trial.param_layer_list` sums an optional variadic input |
| `trial.convert_color` | Tagged `convert`: Colour to Height |

Tests (`crates/packs/terrane-pack-trial/tests/`):

- `conformance.rs`: `check_pack` on all 32 nodes (tier from `TERRANE_TIER`); determinism at
  1, 2, 4 and 7 threads for every node; direct (`ParallelExecutor`) against tiled
  (`eval::tiled`, forced 128 px tiles) for every output of every node; `trial.thermal` evaluated
  for two regions at the same time (`par::join`) equals sequential and agrees on the overlap;
  the thermal stream-overlap test (rule 4, structural).
- `gpu_kernels.rs` (feature `gpu-tests`): the two trial GPU kernels, `trial.noise` (CPU builds the
  axis tables, the kernel hashes the lattice corners with the shared WGSL hash) and `trial.blur`
  (two dispatches: horizontal sums over the grown rows, vertical sums times `inv_count`),
  attached through a `GpuRegistry`; `check_gpu_kernels(register, attach, tier)` runs every
  rule-12 check (CPU parity, tiled against whole, second run, far corner, cancel, mask chain,
  injected faults = forced fallback, fault at tile 5 of 16), plus a per-kernel tiled/fallback run.
  Parity on lavapipe: blur bit-exact, noise max 2.4e-4 m (tolerance `GpuTol::SMOOTH`).
- `fixture_docs.rs`: builds, loads, checks and evaluates the fixture documents.

### Fixture documents `tests/fixtures/` (workspace root)

`trial-empty.terrane`, `trial-landscape.terrane` (10 nodes, every locality, a paint resource),
`trial-params.terrane` (23 nodes: every param kind, the `convert` node unconnected on purpose).
See `tests/fixtures/README.md`. `TERRANE_BLESS=1` rewrites them.

### Contract freeze

`docs/node-contract.md` is marked **FROZEN** with section 13 (trial summary, stream-overlap
decision) and a change log; the thread rules (section 8) are frozen with it.
`docs/gpu-contract.md`: part A (engine) **FROZEN**, part B (kernel) **DRAFT**, change-log entry.

## Contract change requests collected and applied (edits in other packages' files)

All additive; each is in the change log of `docs/node-contract.md`.

| # | Change | File (owner) | Asked by |
|---|---|---|---|
| 1 | `pub mod spec::framework` (`FX_MASK`, `FX_STRENGTH`, `FX_PREVIEW_SIM_RES`, `SIM_RES`), `NodeSpec::framework_input(port)`; test that they equal `eval::mask_blend` / `eval::global` constants | `terrane-core/src/spec.rs` (E0b) | E1 |
| 2 | `GraphDoc::check` accepts one wire into `fx.mask` of a maskable node, reports several | `terrane-core/src/graph.rs` (E0b) | E1 |
| 3 | `GpuExecutor::run_cancellable(reserve, &dyn CancelFlag, job)` (default calls `run`) | `terrane-core/src/gpu/types.rs` (GP0) | GP1a, GP1c |
| 3 | `CtxBackend::cancel_handle() -> Option<Arc<AtomicBool>>` (default `None`; `MemBackend` returns its flag) | `terrane-core/src/ctx.rs` (E0b) | GP1a, GP1c |
| 3 | The attempt wrapper passes the request's flag (`HandleCancel`) to `run_cancellable`; test `attempt_passes_the_request_cancel_flag_to_the_executor` | `terrane-core/src/eval/backend.rs` (GP0) | GP1a, GP1c |
| 3 | The engine's step backend returns its cancel flag (3 lines) | `terrane-core/src/eval/engine.rs` (E1) | GP1a, GP1c |
| 3 | `WgpuExecutor` overrides `run_cancellable` with `run_with_cancel` | `terrane-gpu/src/executor.rs` (GP1a) | GP1a |
| 4 | `ConformanceCfg::{far_field, structural}`, `StructuralTest::StreamOverlap` + `stream_overlap(..)`, `FAR_FIELD_TILE_TOL`, `STREAM_OVERLAP_MIN_COVER` (0.8), `STREAM_OVERLAP_DILATE` (2) | `terrane-core/src/node.rs` (E0b) | E7 |
| 5 | `#[non_exhaustive]` on `Resource` (a `Paint` variant can come later additively) | `terrane-core/src/data.rs` (E0b) | E6 |

Other edits outside the owned files:

- `crates/terrane-nodes/src/lib.rs` (I0): `register_all` called `terrane_pack_trial::register()`
  without arguments; the trial pack now has the contract signature, so the call passes a fresh
  `Registry` (one line, feature `trial-nodes` only; `register_all` itself is still I0's stub).
- `Cargo.lock`: `glam` and the optional `terrane-testkit-gpu` in the trial pack's entry.

Deferred or declined (not contract, or additive later): E1c/E1d preview and sliding-window
changes (E1's executor), MT1b one-call reservation and `EvalPool::spawn`, a process-owned GPU
lane, GP1a's crop helper and GP1c's per-GPU-step report entries (kernel side stays draft),
E6's `Resource::Paint` variant itself (made possible by #5), E8's `Rgba` core colour type
(declined: colour params stay `[f32; 4]`).

## Findings of the trial (new requests)

- **(E1, engine) `DeltaOf` is not tile-invariant.** `ops::resample::upsample` crops `in_hi` to
  the destination before `residual_transfer`, so `down(in_hi)` is edge-clamped on the parent's
  margin; the result differs within ~8 px of a tile edge (trial: 23 m worst, refine ratio 2,
  2414 of 7310 pixels). `Smooth` is exact. Fix proposal: plan the `DeltaOf` input on the
  parent's region refined (or the destination grown by 2 coarse px plus the Catmull-Rom
  support), run the transfer on that, then crop. `trial.thermal` declares `height` `Smooth`
  and does the transfer itself (pointwise bilinear sample of the world-lattice state delta).
- **(E7, testkit)** Rule 4 skips nodes with `coherence_rms: None`; it could run
  `ConformanceCfg::structural` itself (the fields exist now). The trial runs it in the pack.
- **(E7, testkit)** `random_params` never randomises `sim_res`, Paint, Paths, Table, LayerList;
  the trial fixtures cover those kinds through their defaults and the fixture documents.

## Stream-overlap target

Confirmed: 80 % cover, dilation 2 coarse cells. Trial thermal deposit, S 128 against 256,
iterations 20/40/80, threshold 0.5: 0.966-0.972 undilated, 1.0 at 1 and 2 cells (stream
fraction 20-33 %). Thermal deposits are broad, so erosion (real channels) must measure again.

## How to use it

```rust
let mut reg = terrane_core::registry::Registry::new();
terrane_pack_trial::register(&mut reg);           // 32 nodes
// fixture documents for UI scripts:
let doc = terrane_core::project::format::Project::load("tests/fixtures/trial-landscape.terrane".as_ref())?;
```

## Deviations

- The GPU kernel test needs `terrane-testkit-gpu`, which a pack cannot depend on normally
  (wgpu). It is an **optional normal dependency** behind the feature `gpu-tests`, with
  `[[test]] gpu_kernels required-features = ["gpu-tests"]`; the default tree stays wgpu-free.
- `trial.thermal`'s `height` output uses `Smooth` instead of `DeltaOf` (finding above).
- Rule 4 for `trial.thermal` is the pack's own structural test (the harness skips it).

## Known issues

- `DeltaOf` tile variance in the engine (above); no trial node uses `DeltaOf` now.
- Both tiers pass (quick ~2 min, full ~4.5 min for the conformance test file). The GPU test
  ran on lavapipe only.
- Most of the work was built in a private copy of the tree while another package had the shared
  checkout's terrane-core mid-edit; the final runs (full tier, fixture docs, core lib, clippy)
  were in the shared checkout at the commit's parent plus these files.

## Test command

```sh
tools/agent-env.sh E1b -- cargo test -p terrane-pack-trial                    # lib 46, conformance 5, fixture_docs 1
TERRANE_TIER=full tools/agent-env.sh E1b -- cargo test -p terrane-pack-trial --test conformance
tools/agent-env.sh E1b gpu -- cargo test -p terrane-pack-trial --features gpu-tests --test gpu_kernels -- --test-threads=1
tools/agent-env.sh E1b -- cargo test -p terrane-core --lib                    # 484
```
