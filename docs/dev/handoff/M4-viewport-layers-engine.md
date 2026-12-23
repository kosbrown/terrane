# M4 viewport layers, engine half: handoff

Design: `docs/dev/m4/viewport-layers-design.md` (sections 1 and 5.1, 5.2).

## 1. Status

Done (engine half). Commit "M4 viewport layers: the preview carries the colour with the
height". The UI half (layer toggles, render bridge drape, probes, names, goldens) is not done.

## 2. What was built

- **terrane-core** (additive, evaluator only; no node-contract change, no `impl_version` raise):
  - `Plan::roots: Vec<(StepId, String)>` and `Plan::is_root(step)`. `fuse` never fuses a root;
    the reference executor keeps every root's value.
  - `Engine::plan_with_companions(g, target, companions, region, opts, snap)
    -> Result<(Plan, Vec<Result<usize, EvalError>>), EvalError>`.
  - `Engine::evaluate_with_companions(g, target, also, companions, region, opts, cancel)
    -> CompanionOutcome` = `(EvalOutcome, Vec<(String, Data)>, Vec<(PortRef, Result<Data,
    EvalError>)>)`. `evaluate_with_also` calls it with no companions.
  - `PreviewRequest::companions: Vec<PortRef>`; `PreviewEvent::Rung::companions:
    Vec<(PortRef, Data)>` (direct rungs only; a failed companion is left out).
- **terrane-app-core**:
  - New module `view_pair`: `ViewPair { shape, color, water, color_choices }`,
    `pair_for(g, reg, target, color_from)`, `terrain_port`, `shape_of`, `has_colour`.
  - `EngineBridge::set_color_wanted(on, doc) -> bool`, `color_wanted()`,
    `set_color_from(Option<NodeId>, doc) -> bool`, `color_from()`, `view_pair()`,
    `last_viewed()`.
  - `PreviewResult` gets `viewed`, `pair`, `companions` and `color() -> Option<&Data>`.
  - `default_target` prefers a height Output that has a colour (design 1.4).

## 3. How to use it

```rust
if bridge.set_color_wanted(layers.color, &doc) { app.schedule_preview(false); }
if let Some(l) = bridge.latest() {
    let height = &l.data;            // the shape (l.target)
    let drape = l.color();           // Some(colour field) when the pair has one
}
```

With the Color layer off (the default of the bridge) the preview is exactly as before.

## 4. Deviations from the design

- An Output whose height input has no wire but whose colour input has one is viewed as its
  colour (the colour Output of a template then shows draped on the height Output). The design
  does not name this case.
- The shape walk goes through the primary input only when it is wired, else through the first
  wired input (Color Layers with no Base wire still finds its shape).
- Water rule 4 applies only with the Color layer on. With it off, Water works as in HA1, so
  no water golden changes now. A water depth of another node comes as a companion; the bridge
  moves it into `PreviewResult::also`, so the render bridge finds it there as before.
- A tiled rung (above 4096) keeps `also` and `companions` of the last direct rung of the same
  request (checked by `res > DIRECT_MAX_PX`).

## 5. Contract change requests

None. `view_pair.rs` needed one module line in `crates/terrane-app-core/src/lib.rs`, and the
template tests needed `terrane-nodes` as a dev-dependency of terrane-app-core (manifest and
`Cargo.lock`). Both are I0 files: please confirm.

## 6. Edits outside the owned files

- `crates/terrane-core/src/eval/exec.rs`: one test `Plan` literal gets `roots: Vec::new()`.

## 7. Known issues

- **Cost is higher than the design's estimate.** Measured with
  `tests/viewport_layers_perf.rs` (dev profile, packs at opt-level 3, 4 cores shared with
  another workflow, default prefs: ladder to 1024 px, simulation 1024 px, CPU, median of 3,
  empty cache):

  | Template | Color off | Color on | Extra |
  |---|---|---|---|
  | Canyon | 4.57 s | 9.16 s | +100 % |
  | Island and Coast | 11.20 s | 17.91 s | +60 % |
  | Glacial Valley | 13.80 s | 19.62 s | +42 % |

  Cause: Palette Map is a Halo node. It asks for its `value` input on a larger region (for
  example 1128 px for a 1024 px rung in Canyon), so the planner plans the whole height chain
  a second time on that larger region. Only steps on the same region are shared. The height
  bits are the same with and without the colour (checked in the perf test for all three).
  Lowering `DRAPE_MAX_PX` does not help at 1024 px. Options (a decision for the coordinator):
  1. send the height rung first and the colour after it (same total time, the height shows as
     fast as today);
  2. a planner change that evaluates a shared Halo chain once on the larger region and crops
     it (faster, but the target's bits then differ within the tile tolerance of rule 3, so it
     needs its own review);
  3. accept the cost.
- Default target (design 1.4): Planet / Material Tile now opens on the sphere height instead
  of the tile height. This is visible: the user must accept it. Until the UI half drapes the
  colour, the sphere shows without colour.
- `node_actions::tests::start_checks_on_the_calling_thread_and_runs_on_a_worker` failed once
  under load and passed on the next run (not changed here; timing of `job.poll`).

## 8. Test commands

```sh
tools/agent-env.sh <ID> headless -- cargo test -p terrane-core -- --test-threads=2
tools/agent-env.sh <ID> headless -- cargo test -p terrane-app-core -- --test-threads=2
tools/agent-env.sh <ID> headless -- cargo clippy -p terrane-core -p terrane-app-core --all-targets -- -D warnings
flock /tmp/terrane-bigeval.lock tools/agent-env.sh <ID> headless -- cargo test \
  -p terrane-app-core --test viewport_layers_perf -- --ignored --nocapture   # TEMPLATE=<stem>
```

Expected: all pass; clippy clean.
