# Handoff Q1b: measured estimates

Status: partial (see "Definition of done"). Commits: "M4 Q1b: 25 % regression gate in
terrane-bench", "M4 Q1b: measured node costs (ns_per_px) in 46 node specs", "M4 Q1b: measured
estimates in docs/perf/final" (with the last cost corrections after the chain benches).

## What was built

- `docs/perf/final/` (owned): `devbox.json` (machine-readable summary: machine, kernel table,
  builds with the estimate before and after, thread scaling of a tiled build, error factors,
  64K/256K projections, the 8K budget check, the gate check), `README.md` (the short summary
  D1's README reads), `node-costs.json` (measured cost per node type and what was declared
  before/after), `kernels/` (terrane-bench at 1, 2, 4 threads, this run), `gate-check/`
  (unchanged and artificially slowed kernel against the stored baseline), `raw/` (every run:
  command, exit, wall time, peak RSS, disk, load before/after/max), `scripts/`:
  - `projects.py`: the reference graphs (light = N01, dunes/canyon/alpine chains with a PNG
    Output added as in B4's tests, mountain = D3's template).
  - `measure.py nodes|build|plan|replan`: runs `terrane bench`, `terrane build` and `terrane
    plan` under `flock /tmp/terrane-bigeval.lock`, samples load and RSS every second, stops a
    build above 12 GiB RSS or a timeout, reaps the child with `wait4` for `ru_maxrss`.
  - `costs.py snapshot|derive|apply|check`: declared costs before, the fit, the rewrite of the
    `ns_per_px` literals in the packs, and the check against the rebuilt binary.
  - `summarize.py`: writes `devbox.json`.
- `tools/bench` (Q1a's crate, not in my ownsFiles; recorded here): new module `src/gate.rs`
  (the 25 % gate: median over thread counts of current / baseline ns/px; 6 unit tests) and
  flags in `src/main.rs`: `--milestone <name>`, `--gate <baseline.json>` (writes `gate.json`,
  `gate.md`; exit 1 on a regression), `--slow <kernel>=<n>` (runs a kernel n times per timed
  run: the artificial slow-down that proves the gate fails; never record such a report).
- Node costs: `ns_per_px` of 50 node types rewritten in 47 pack files (metadata only, plan 2.3:
  `impl_version` unchanged, results bit-equal). Each line carries
  `// Q1b: measured, docs/perf/final/node-costs.json`.

## Edits outside the owned files

- `tools/bench/src/{gate.rs (new), lib.rs (one `pub mod gate;`), main.rs}`: the gate.
- 47 files under `crates/packs/*/src/` (one or two `ns_per_px` literals each).
- `docs/PLAN.md` lines 23 and 363 (2.5 "Build time"): point to `docs/perf/final` and replace
  "256K hours unknown until Q1b" by the projection, marked as estimate. `docs/plan.html` was
  not regenerated.
- `docs/nodes/aeolian.md` line 71: "expect around 40 s" was an unmeasured time; now marked
  "estimate ... not measured".

## Method and deviations

- **Load.** Up to three other agents built and tested during the whole package; the load was
  3-15 and 2-3 foreign cores were busy at most kernel points. Waiting for load < 2 was tried
  (10 min, then 90 s per run) and given up: it never came. Every number carries its load in
  `raw/` and `devbox.json` (`load_marked` true above 2); all build rows are marked. 1-thread
  kernel times were a median 1.10x the quiet M0 baseline (0.94x-1.77x), 4-thread times were
  far off (4T speed-ups 0.9x-3.7x).
- **Cost fit.** Because 4-thread wall times measured the load, the declared cost is
  `t1 / (R^2 + S^2) x 4 / speedup_4(class)`: the single-thread node time from `terrane bench
  --res 1024 --threads 1` and the class speed-up of the **quiet** M0 kernel run (pointwise 3.93,
  halo and pull 2.67, global 1.25; vector nodes keep 0). Only types off by more than 1.5x were
  rewritten. Details in the docstring of `costs.py`.
- **Not applied:** `life.plant_cover` (1400 measured, 600 declared: its `COST` constant is shared
  with Habitat Layers, which measured 536). `basic.output` was applied last (1 -> 3), once
  another agent had committed its open edits of `output.rs`. 22 types have no fixture with them and were not
  measured (`node-costs.json` `not_measured`).
- **Estimate bound.** The plan names no bound; Q1b uses "within 2x either way".
- **Reference graphs / sizes.** 1K-16K builds of five graphs; 64K and 256K are plans only
  (`terrane plan`), projected with the graph's measured error factor. The 16K light build is
  the largest build run here (Q2 owns the scale runs).
- **Thread scaling.** Kernel tables at 1, 2, 4 threads (`kernels/`) and one tiled build at 1, 2,
  4 threads (light 4096). Both are measurements under load; the quiet M0 kernel table stays the
  reference for scaling. No GPU speed figure was taken (no GPU; the user's `terrane gpu bench`
  report does not exist yet).
- The alpine chain's own node bench was stopped after 23 min at 1 thread (its nodes are measured
  in the N fixtures); the mountain template has no node bench.

## Results in brief

- Builds (4 threads, loaded): measured / estimate after the update 0.34-3.0, median 0.83, 7 of
  12 within 2x (before: 1.7x-6.4x too low on light, dunes, canyon). Outside the bound: light at
  4 threads (load), alpine at 1024 and dunes at 4096 (estimate 2.6x and 2.9x too high: one
  `ns_per_px` per node covers both `prepare` at S and the tile phase; a separate prepare cost
  in `NodeCost` would be an additive node-contract change, not done here).
- **8K budget check: failed.** Mountain Range at 8192 (context 4096, budget 7152 MiB): OOM-killed
  at 11.66 GiB after 308 s (a compile ran at the same time); the plan itself predicts 17.8 GB
  peak. At 4096 (context 2048) it finishes in 356.5 s at 8.82 GiB.
- Light graph at 16K: 84 s but 10.7 GiB peak RSS with the default budget (half the RAM).
- Projections (estimates): 256K light about 6 h (loaded machine), alpine about 123 h; 256K
  outputs and scratch need 415-1889 GB of disk.
- Gate: unchanged kernel 0.62x (pass); slowed 2x kernel 1.79x (fail, exit 1).
- Disk rate with fsync measured 221 MB/s; B2's `DISK_RATE` constant is 400 MB/s (small term).

## Known issues

- Every measurement was taken under load from other agents; numbers at 4 threads are 1.5-3x
  slower than a quiet machine. Re-run `scripts/` on a quiet machine before a release figure.
- The gate baseline (`kernels/baseline.json`) was taken under load; a gate run on a quiet
  machine against it passes easily, and one at higher load can fail spuriously at 2 and 4
  threads (the median over thread counts dampens this). Re-take the baseline when quiet.
- Memory above the budget for real graphs (8K check failed; light 16K 10.7 GiB; alpine 2048
  8.7 GiB): engine / node `prepare` memory (B2, E4, N11, N12; M3 report section 10).
- The plan's peak-memory estimate does not follow the measured peaks at 4K-16K: measured / planned
  peak is 0.64x-5.2x (light 16K 5.2x; light and dunes at 4K below the plan). Corrected by the M4
  numbers verifier, checked by `docs/perf/final/scripts/check_numbers.py`.
- `life.plant_cover` cost not applied (above).
- The estimate formula charges a Global node's `prepare` and tile phase with one cost, so no
  single declared value fits both small and large builds (alpine 1024, dunes 4096).

## Test command

```sh
tools/agent-env.sh Q1b headless -- cargo test --release -j 2 --manifest-path tools/bench/Cargo.toml
tools/agent-env.sh Q1b headless -- cargo clippy --release -j 2 --manifest-path tools/bench/Cargo.toml --all-targets -- -D warnings
# the gate against the stored baseline (exit 1 = regression); --slow proves it fails
flock /tmp/terrane-bigeval.lock target/release/terrane-bench --quick --attempts 2 --only blur_gaussian_sigma16 \
  --slow blur_gaussian_sigma16=2 --out /tmp/gate --gate docs/perf/final/kernels/baseline.json
```
