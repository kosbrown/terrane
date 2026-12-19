# M1 verification: threads and GPU

Adversarial check of the M1 app shell for threads and GPU (thread names and counts while the app
runs, no direct rayon, no blocking on the UI thread, GP1b robustness in the app, determinism of the
engine bridge against the CLI). Verifier, 2026-12-19. Machine: 4 cores, no GPU, lavapipe, Xvfb.

Method: the app was run under `xvfb-run` (window host) and `--offscreen`, its threads were listed
from `/proc/<pid>/task/*/comm` and `stat` (nice), and gdb was attached to find who made the unnamed
threads.

## Defects found and fixed

| Defect | Evidence | Fix (commit) |
|---|---|---|
| The rayon global pool was never set up: 4 unnamed rayon threads (C) in every app run | gdb: `rayon_core::registry::global_registry` first called from `terrane_light::sky::SkyLighting::new` via `terrane_view` `Renderer::new` (default light) in `render_bridge::install`, on the UI thread, through `ops::par::map_chunks` | `main` calls `threads::init_global_pool()` first (1 thread `terrane-global`) ("app threads follow the plan") |
| `--threads N` and `TERRANE_THREADS` were ignored by the preview: `terrane-app --threads 2` ran 3 evaluation threads (Auto) while the status line said 2 | `/proc` thread list: `terrane-eval-0..2` | `record::app_state` sets `ThreadOverrides::from_process(args.threads)` on the bridge |
| `--compute auto|cpu|gpu` was ignored by the preview (the bridge read only the prefs) | code: `AppState::new` default prefs, nothing read `host.compute` | `record::app_state` sets `prefs.perf.compute` and the bridge prefs |
| A second evaluation pool lived for the whole run: the render bridge asked the *bare* engine for a pool before the first request, which made a nice-0 `terrane-eval` pool next to the engine's (6 evaluation threads at Auto, 4 at `--threads 2`); it also never followed a thread change or the build child's solo pool | `/proc`: two sets of `terrane-eval-N` | `EngineBridge::eval_pool()` (engine's own pool, solo pool while a build runs; builds the engine once, never makes a pool); the render bridge refreshes it every frame |
| The status bar's compute chip said "GPU <adapter>" with the setting CPU only and after GPU compute was switched off for the session (two device losses) | `statusbar::compute_chip` looked only at the adapter caps | `EngineBridge::gpu_in_use()`, `statusbar::shown_compute` ("compute chip shows CPU when the GPU is not in use") |

After the fixes (`--offscreen`, Auto on 4 cores): `terrane-eval-0..2` (nice 5), `terrane-solo-0`
(nice 5), `terrane-global`, `terrane-io-0/1`, `terrane-coord`; the rest are lavapipe/llvmpipe
driver threads (`llvmpipe-N`, `terrane:disk$0`, unnamed driver workers).

## Checked, holds

- Determinism: the bridge preview of `trial-landscape` at 512 (CPU only, preview cap "Same as
  build") is bit-equal for 1 and 3 threads and bit-equal to `terrane eval --node 8 --res 512
  --compute cpu --threads 3` (EXR read back, rows north-up; 262,144 values). Guarded by
  `crates/terrane-app-core/tests/bridge_determinism.rs` (engine with the CLI's `eval_opts`).
- No direct rayon or `std::thread` in kernels; app threads are named (`terrane-retire`,
  `terrane-action`, IO, coordinator). UI-thread waits: only in tests/automation
  (`run_until_idle`), screenshot read-back, and A0's test scene (below).

## Not fixed (reported)

- In the M1 app no node ever runs on the GPU: kernels need a passed self-test (`SelfTest::Pending`
  until GP2 stores one), so GP1b's loss/OOM/timeout fallback is reachable in the app only through
  the mock-executor tests of A1. Not a defect of M1 scope; GP2 must add the app's self-test.
- The app's `WgpuExecutor` gets no `set_ram_budget` / `set_lost_callback` and `eval_pool: None`
  (GP1b and A0 notes): `gx.cpu` closures then run on the GPU lane and their `ops::par` on the
  1-thread global pool. Needs host plumbing (the executor opens before the engine's budget/pools
  exist); to do with GP2.
- A0's 150k-triangle test scene (`gpu::ViewportDriver`) is still created and rendered once with a
  blocking wait on the UI thread at start (800 x 500, since the real viewport panel never sets
  `viewport_size`), although A7's renderer replaced it. One-time cost; A0 should drop the scene
  and keep only the lost-signal part.
- `node_actions::start` calls `engine.pool_for(opts.threads)`; right after a thread change and
  before the next preview request this can make one extra pool on the old engine.

## Test commands

```sh
tools/agent-env.sh V app -- cargo test -p terrane-app --features trial-nodes --test app_threads
tools/agent-env.sh V app -- cargo test -p terrane-app --features trial-nodes record::tests::the_command_line
tools/agent-env.sh V headless -- cargo test -p terrane-app-core --test bridge_determinism
tools/agent-env.sh V headless -- cargo test -p terrane-app-core --lib engine_bridge
tools/agent-env.sh V headless -- cargo test -p terrane-panel-sidebar --lib statusbar
```
