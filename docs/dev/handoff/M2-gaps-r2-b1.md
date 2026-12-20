# Handoff M2 gaps, round 2, batch 1 (N11)

One definition-of-done gap: the conformance test of `erosion.cut_deepen` failed once under load
and passed on reruns. The failing rule was not in the log. Commit: "M2 gaps: erosion cancel
checks between the long steps (cut_deepen flaky rule 5)".

## Diagnosis

- Only two rules of the harness depend on time: rule 5 (cancel 20 ms after the start, return
  within 100 ms) and the 300 s limit of the rule-6 child process. Rule 11 (speed) is skipped for
  Global nodes. The engine makes no time-based choices, so rules 1-4 and 6-10 give the same
  result under load.
- I measured the cancel latency at every point of a Cut Deepen request (1 thread, harness set-up,
  machine at load 14): worst **17 ms**, at the start of the tile phase. The cause is four B-spline
  copies of the simulation state (`common::onto_smooth`, single-threaded, 16 taps per pixel and
  channel) with no cancel check between them. At the harness size (316 x 316 work region) that is
  about 15 ms of CPU. Under heavier load (19 pack test binaries, `-j 3` builds of another agent,
  4 test threads with their own pools) the same stretch can pass 100 ms. At app sizes it is
  hundreds of ms even with no load.
- The same sweep found a bigger gap in **Hydraulic Erosion**: the droplet detail ran one whole
  round (one cancel check) and took **185 ms** on the loaded thread. Its conformance did not fail
  only because the harness cancels at 20 ms, before the droplets start.
- Two loaded runs of the six erosion conformance tests (6 busy-loop threads plus the tests)
  passed before and after the fix, so the original failure could not be reproduced. The fix
  removes the only time-sensitive weakness I found, and the new test catches it.

## Fix (crates/packs/terrane-pack-erosion, owned by N11)

- `common::Cancel` (new; the request's cancel flag from `ctx.cancel_handle()`, readable inside
  parallel bands; same shape as the compose pack's helper).
- `common::onto_smooth(f, r, &Cancel) -> Result<Field, NodeError>`: the B-spline copy now runs in
  bands through `ops::par::for_rows_mut` (same bits for every thread count; a test compares it
  with the old pixel-by-pixel loop). Every band checks the flag first. A cancelled copy returns
  `NodeError::Cancelled`.
- `hydraulic::local_passes`: cancel checks before and after the copies and before the incision.
  `eval_impl` and `prepare_impl`: one more check each before the final per-pixel work.
- `droplets::run_with(r, h, loose, cfg, &Cancel, cancel)` (new; `run` calls it with no flag):
  every 64 px block of droplets checks the flag, and `cancel(round)` is also called between the
  bands of both passes and before the limits. A cancelled run returns `Cancelled`, never a
  partial result. Hydraulic Erosion, Debris Settle and Rill Lines use `run_with`.
- `stream::solve`: `cancel` is called between the steps of each iteration (route, drainage area,
  stream power, deposition, collapse) and in each collapse step (before: once per iteration, and
  the collapse relax had no check at all).
- No result changed (no new goldens). The fixture and golden tests, `nodes.rs` (1 vs 4 threads,
  volume) and all six conformance tests pass.

## Measured (one thread, worst point of 20, machine under load 14-16)

| node | before | after |
|---|---|---|
| erosion.cut_deepen | 17 ms | 2-7 ms |
| erosion.hydraulic_erosion | 185 ms | 6-20 ms |
| thermal, talus apron, debris settle, rill lines | not measured | 1-33 ms (requests of 0.2-8 s) |

## Tests

- `tests/cancel.rs` (new): every erosion node is cancelled at 20 points spread over one whole
  request (harness set-up, required inputs from the harness sources, 1 thread). The latency must
  be at most 1/16 of the request time plus 2 ms, and at most 50 ms (half the rule-5 bound). It is
  robust against load spikes: a point is tried again (up to 3 times) only when it is over the
  bound, and the smallest try counts. A stretch with no check fails every try; a spike fails only
  once. The old code fails it for Hydraulic Erosion (185 ms); for Cut Deepen the old 17 ms gap
  (measured under load) is above its 15.7 ms bound, close to the edge.
- `common::tests::onto_smooth_is_banded_exact_and_cancellable`,
  `droplets::tests::run_with_reads_the_cancel_flag` (same bits as `run`, check count per round,
  `Cancelled` with the flag set), `stream::tests::cancel_is_asked_between_the_steps_of_an_iteration`.

Test command:

```
source tools/agent-env.sh <you> headless
cargo test --release -p terrane-pack-erosion            # lib (incl. conformance), cancel, nodes, fixture
cargo test --release -p terrane-pack-erosion --test cancel -- --nocapture   # the latencies
```

## Known issues / not done

- The original failure was not reproduced, so I cannot prove it was rule 5. The rule-6 child
  limit (300 s) is the only other time-based check. The child repeats only the rule-6
  evaluations (a few seconds without load), so it is far from the limit.
- `thermal.rs` (Thermal Erosion, Talus Apron) has the same tile-phase structure but no B-spline
  copies; its measured latency is low, so it is unchanged.
- No contract change.
