# Terrane: rules and set-up for agents

Written by E0a. Read this before you start a package, together with your entry in
`docs/plan.json`, the plan sections it names (`docs/PLAN.md`) and the handoff notes of the
packages you depend on (`docs/dev/handoff/`).

## 1. Ground rules

- **Licence**: all rights reserved. Every manifest has `publish = false` and
  `license = "LicenseRef-Proprietary"` through `[workspace.package]`. Do not add licence headers.
- **Linux only**, x86_64. Dark theme first.
- **Original names only.** Never use the name of an existing terrain product, its maker or its
  distinctive feature names. `tools/names/deny.txt` lists known ones; `cargo xtask names` and the
  CI step `names` fail on any match anywhere in the repository (code, comments, docs, tests).
  Gate G1 adds names; changes to the list go through I0.
- **Own files only.** Edit only the files your package owns (`ownsFiles` in `docs/plan.json`),
  your handoff note and, when your package writes code in a crate, a surgical edit of that crate's
  `Cargo.toml` to add a dependency (prefer `[workspace.dependencies]` in the root manifest). After
  E0a has handed over, manifests and module lists belong to I0: ask in `requests/<ID>.toml`
  (see `requests/README.md`). A real bug in another package's file: the smallest edit, recorded
  in your handoff note.
- **Module lists** (`lib.rs`, `mod.rs`) were written in full by E0a with one stub file per module.
  Fill the bodies of your modules; never edit a list. Re-exports at a crate root are a request.
  Exceptions: crates a package owns whole (`crates/terrane-color/**` E8, `crates/terrane-testkit/**`
  E7, `crates/terrane-testkit-gpu/**` GP1c, every pack crate, every panel crate except the
  viewport's listed files, `state/**` and `automation/**` in app-core) may change their own lists.
- **Git**: several agents share one checkout. Never `git add -A`, `git add .`, `git stash`,
  `git reset`, `git checkout` of other files or `git clean`. Commit explicit paths:
  `git add <your paths> && git commit -m "M0 <ID>: <title>" -m "<body>" -m "Co-Authored-By: ..."`.
  If `.git/index.lock` exists, wait 5 s and retry. Never push.
- **Merge only** (user rule, 2026-12-22): changes reach `main` only by merged pull requests.
  Never commit or push to `main` directly.
- **Handoff note**: `docs/dev/handoff/<ID>.md`, format in `docs/dev/handoff/README.md`.

## 2. Build environment

The toolchain is pinned in `rust-toolchain.toml` (1.97.0, rustfmt and clippy). Build jobs: at most
3 (`CARGO_BUILD_JOBS=3`), because other agents build at the same time; cargo waits on the build
lock of a shared target directory, which is normal and not a hang.

Always build through `tools/agent-env.sh`:

```sh
source tools/agent-env.sh <ID> [headless|app|gpu]     # sets CARGO_TARGET_DIR, jobs, lavapipe; defines tcargo
tcargo test -p terrane-core                           # cargo under the lock of the target kind
tools/agent-env.sh <ID> gpu -- cargo test -p terrane-gpu -- --test-threads=1   # one command
```

| Kind | Directory | Crates | Lock |
|---|---|---|---|
| `headless` (default) | `target/` (shared); `TERRANE_TARGET_MODE=per-package` gives `target-agents/<ID>/` (plan 2.1; at most 8; delete after merge) | color, core, testkit, light, packs, nodes, ui-kit, app-core, panels, `terrane-cli --no-default-features`, xtask | cargo's own |
| `app` | `target-app/` | terrane-view, terrane-app, anything with eframe or kittest | `target-app.lock` (flock) |
| `gpu` | `target-gpu/` | `-p terrane-gpu -p terrane-gpu-kernels -p terrane-testkit-gpu`, full `terrane-cli` (feature `gpu`) | `target-gpu.lock` (flock) |

Never create other target directories. `app` and `gpu` also export `VK_ICD_FILENAMES` (when unset)
and `LP_NUM_THREADS=2`. `VK_ICD_FILENAMES` is the lavapipe file that `tools/lavapipe-icd.sh` finds:
`lvp_icd.json` (Debian, Ubuntu) or `lvp_icd.<arch>.json` (Fedora, Bazzite), in
`/usr/share/vulkan/icd.d` or `/etc/vulkan/icd.d`. On a new checkout, run `cargo fetch` before the
GPU tests: the placement test runs `cargo tree --offline` and fails when crates are not downloaded.
Anything that opens a window runs under `xvfb-run -a`.
The file dialog tests of `terrane-app` start their own `dbus-daemon` (Debian and Fedora: package
`dbus-daemon`) and fail without it.

Profiles (root `Cargo.toml`): dev `opt-level = 1`, `debug = "line-tables-only"`; all dependencies
at `opt-level = 2`; terrane-core, terrane-light, terrane-color and every pack at `opt-level = 3`
with debug assertions; release `lto = "thin"`, `codegen-units = 4`, `panic = "unwind"`.

## 3. Quality bar

- Compile clean: no warnings in your crates; `cargo clippy --all-targets -- -D warnings` clean.
  Workspace lints: `unsafe_code = "deny"` (allow it per module only where a raw API needs it, with
  a `// SAFETY:` comment per block), `clippy::unwrap_used = "warn"` (allowed in tests),
  `clippy::dbg_macro = "warn"`.
- Unit tests for every public function, with analytic or property cases (proptest is a workspace
  dependency).
- No `unwrap()`/`expect()` on user or file input. No panic across the node boundary: a node returns
  `NodeError`; the release profile keeps `panic = "unwind"` so a panicking node becomes an error.
- Deterministic results: the same bits for every thread count on the CPU path (plan 2.9).
- **Determinism rules enforced by clippy** (plan 2.1, 2.9). In terrane-core, terrane-light and every
  pack crate (their own `clippy.toml` copies: `crates/terrane-core/clippy.toml`,
  `crates/terrane-light/clippy.toml`, `crates/packs/clippy.toml`):
  - `f32`/`f64` `sin cos tan asin acos atan atan2 sinh cosh tanh asinh acosh atanh sin_cos exp exp2
    exp_m1 ln ln_1p log log2 log10 powf powi cbrt hypot mul_add` are disallowed: use
    `terrane_core::ops::fmath` (libm). `sqrt`, `abs`, `floor`, `min`, `max` are fine (exact).
  - direct rayon calls, `std::thread::spawn/scope/Builder::spawn`, `available_parallelism` and
    `thread_local!` are disallowed: use `terrane_core::ops::par`.
  - Exempt: `ops/par.rs` and `eval/` in terrane-core (an `#[allow]` on their module declaration;
    they still use `fmath` for maths that affects results).
  - Clippy reads the first `clippy.toml` walking up from a crate, so the copies repeat the root
    settings; `cargo xtask ci` checks they stay in step. The climate crates of M5 get a copy when
    I0 adds them.
- No wgpu in terrane-core, terrane-light, terrane-gpu-kernels, terrane-color or any pack, nor in
  `terrane-cli --no-default-features` (checked by CI with `cargo tree -e normal`). One wgpu version
  in the workspace (30.0.2, the one egui-wgpu 0.38 uses), checked in `Cargo.lock` and `cargo tree -d`.

### 3.1 Clean, readable code (user rule, 2026-12-20)

The user asked for code that is clean and easy to read. Write code for the next reader, not only
for the compiler. Every package and every review checks these points.

- **Names say what a thing is.** Full words (`flow_accumulation`, not `fa`), units in the name
  where it helps (`radius_m`, `cell_px`). Short names only for tiny scopes (`x`, `y`, `i` in a loop).
  No names that hide meaning (`tmp2`, `data`, `do_it`).
- **Small functions with one job.** Aim for less than about 60 lines a function. Split a long kernel
  into named steps (`fill_depressions`, `route_flow`, `carve_channels`). Keep nesting shallow: return
  early instead of deep `if` towers.
- **No magic numbers.** Give a constant a name and a doc comment with its unit and its source (paper,
  measurement or reason): `const CRITICAL_SLOPE: f64 = 1.25; // Roering et al. 1999, S_c`.
- **Comments say why, not what.** A module starts with a `//!` paragraph: what it does, the method
  and the paper. A non-obvious step gets one line on why. Delete comments that repeat the code, and
  commented-out code.
- **One way to do a thing.** Use the shared kernels in `terrane_core::ops` and the helpers of your
  crate; do not copy a function to change one line. Three copies of the same block become one
  function.
- **Types carry meaning.** Use an `enum` for a mode, not a `u32` or a `bool` pair; a small struct for
  settings parsed once from the parameters (`Settings::from_params`), not loose locals passed around.
- **Errors are clear.** `NodeError` messages name the node, the parameter and the fix, in a short
  plain sentence.
- **Tests read like examples.** Test names say the behaviour (`flood_from_point_fills_only_its_basin`);
  one idea per test; shared set-up in a helper.
- **No dead code.** No unused functions, parameters, `#[allow(dead_code)]` without a reason, or stale
  TODOs (a TODO names its package: `// TODO(HL5): ...`).
- **rustfmt and clippy clean** (section 3), and the file reads top-down: public items first, helpers
  after them, tests last.

Refactoring for readability never changes results: the tests and goldens stay bit-equal, and a
change of result needs its own commit with an `impl_version` raise.

## 4. CI

```sh
cargo xtask ci            # quick tier: fmt, names, clippy copies, one wgpu, no-wgpu crates,
                          # clippy -D warnings + tests of crates changed against the merge base with main
cargo xtask ci --all      # quick tier on every crate
cargo xtask ci --full     # release profile, all crates, GPU tests on lavapipe (--test-threads=1)
cargo xtask ci --tsan     # adds ThreadSanitizer on terrane-core tests + terrane-gpu unit tests (nightly; reports, never gates)
cargo xtask ci --base <ref> | --dry-run
cargo xtask names         # the deny-list scan alone
```

`xtask` puts headless crates in `$CARGO_TARGET_DIR` (default `target/`) and wgpu crates in
`target-app/` and `target-gpu/` under their locks. GPU tests: one process, one device,
`--test-threads=1`, `LP_NUM_THREADS=2`; `TERRANE_GPU_ALLOW_SOFTWARE=1` lets runtime code use lavapipe.

ThreadSanitizer (`--tsan`, `xtask/src/tsan.rs`): `rustup run nightly cargo test -Zbuild-std --target
x86_64-unknown-linux-gnu` with `RUSTFLAGS=-Zsanitizer=thread` (needs `rustup toolchain install nightly
--component rust-src`; the pinned stable toolchain is untouched). Its own target directory is
**`target/tsan/`** (under the shared target root; nightly artifacts never mix with the stable ones;
about 3 GB). TSan writes every report, child processes included, to `target/tsan/reports/tsan.<pid>`;
the step ends with `tsan: N report(s), M suppressed, K unsuppressed; test runs: ok; T s` and never
fails CI. It runs every terrane-core test target but `sched_loom` (loom threads are coroutines on one
OS thread, nothing for TSan to see), skips `only_named_threads_exist` (TSan's runtime adds its own
thread), and the terrane-gpu unit tests (`--lib`; its `tests/` need lavapipe, whose threads are not
instrumented). Suppressions: `tools/tsan/suppressions.txt`, one comment line with the reason above
every entry (checked); only false positives from third-party crates or std lazy init go there, a race
in Terrane code is fixed. Run time on this machine: see `docs/dev/handoff/M0-close-tsan.md`.

Tiers: every cargo step of `xtask ci` gets `TERRANE_TIER` (`quick`; `full` with `--full`), so
`--full` runs the full conformance tier (rules 1-11) and rule 12 on lavapipe in the full tier, where
a stale GPU kernel is a failure (plan 2.10). In the quick tier against a base ref, the GPU steps get
`TERRANE_GPU_KERNELS` = the type ids declared (`GpuKernelSpec::new("<id>", ..)`) in the changed
kernel files (`crates/terrane-gpu-kernels/src/<kernel>.rs`, `crates/packs/<pack>/src/gpu.rs`); any
other change on the GPU path (core, light, color, testkit, testkit-gpu, gpu, gpu-kernels, packs, or
a global file) leaves it unset (all kernels), as do `--all` and `--full`.

Full-tier run time of the trial conformance test (`TERRANE_TIER=full cargo test -p
terrane-pack-trial --test conformance every_trial_node_passes_every_rule`, 4 cores, shared with
another build): debug 264.6 s before the rule-6 sandbox; release 234.9 s with it (all 32 nodes pass). The
rule-12 full tier of the two trial kernels on lavapipe takes about 5 s (debug). Rule 6 adds a sandboxed child process per node (the
file-write check, `terrane_testkit::sandbox`): about +11 % on the quick tier (114.7 s to 127.8 s);
`TERRANE_RULE6_FILES=off` skips it locally. Every cargo step of `xtask ci` sets
`TERRANE_RULE6_FILES=require`: a check that could not run (no libtest thread, child did not reach
the node) then fails rule 6 instead of passing with a note.

## 5. Workspace map (plan 2.1)

```
crates/terrane-color  terrane-core  terrane-testkit  terrane-light
crates/packs/terrane-pack-{basic,landform,path,route,paint,surface,rock,compose,import,form3d,erosion,
                          water,aeolian,ice,life,datamaps,color,weather,carto,render,trial}
crates/terrane-nodes (feature trial-nodes)  terrane-view  terrane-gpu  terrane-gpu-kernels  terrane-testkit-gpu
crates/terrane-ui-kit  terrane-app-core
crates/panels/terrane-panel-{graph,stack,inspector,sidebar,viewport,colors,build,shell}
crates/terrane-cli (bin `terrane`, default feature gpu)  terrane-app (bin `terrane-app`)
xtask/  tools/spikes/ (E0a spike programs)  tools/agent-env.sh  tools/names/deny.txt  requests/
```

Every stub module names its owner package in its first doc comment. Declared benches (empty
`fn main() {}` stubs, `harness = false`): terrane-core `par`, `tile`, `ops_filters`, `noise`,
`flow`; terrane-light `kernels`; one per pack named after the pack. Declared dev-dependencies
include `loom`, `criterion`, `proptest`, `tempfile`; terrane-gpu-kernels dev-depends on
terrane-gpu, terrane-testkit-gpu, terrane-testkit and the packs under test (basic, erosion,
datamaps, aeolian, render).

## 6. Spike results (E0a, measured on this machine on 2026-12-18)

Machine: 4 cores, 15 GB RAM, no GPU. Mesa 25.2.8 (LLVM 20.1.2): lavapipe/llvmpipe, 256-bit.
Programs: `tools/spikes/` (crate `terrane-spikes`; features `gpu` and `ui` select the GPU and
window spikes; default features build only the headless ones). Commands are in each file's header.

### 6.1 One wgpu version
- wgpu **30.0.2** is the version egui-wgpu / eframe / egui_kittest 0.38.1 require (`^30.0`; wgpu 31
  exists on crates.io and is not used). Declared once in `[workspace.dependencies]` with
  `default-features = false, features = ["std", "parking_lot", "wgsl", "vulkan"]`; ash 0.38 (the
  version wgpu-hal 30 uses) for the heap query.
- `Cargo.lock` holds one wgpu; `cargo tree --workspace -d` lists no wgpu crate. Note: egui_kittest
  turns on wgpu's `gles` (plus `metal`/`dx12`, inert on Linux) in target-app, so GL is compiled
  there too; the window still picked Vulkan.

### 6.2 TIFF f32 and BigTIFF (tiff 0.11.3)
- 1024 x 1024 f32 TIFF: written and read back **bit-exact** (4.19 MB, 4 ms).
- BigTIFF 33,000 x 33,000 f32 in 64-row strips: file **4,356,008,568 bytes (above 4 GiB)**,
  516 strips, all 1,089,000,000 values read back equal; write 1.6 s, read and verify 2.8 s
  (page cache warm). Decoding needs raised `Limits` (`decoding_buffer_size`); read per strip
  (`read_chunk`), never `read_image`, at this size.

### 6.3 zstd
- zstd 0.14 (bundled libzstd built with cc) builds and round-trips a byte-shuffled 1024 x 1024
  f32 field at level 3 (compress 1.5 ms, decompress 1.6 ms on a smooth test field; the ratio of
  that field is not representative).

### 6.4 lavapipe window under Xvfb
- An eframe 0.38.1 window with the wgpu renderer runs under `xvfb-run -a`: adapter
  `llvmpipe (LLVM 20.1.2, 256 bits)`, type Cpu, **backend Vulkan**, surface format Bgra8Unorm.
  90 frames of a small UI: median 2.3 ms per frame, first frame about 100 ms (dev profile).
  It also picks lavapipe/Vulkan when `VK_ICD_FILENAMES` is not set.
- libEGL prints two harmless DRI3 warnings (GL probing, compiled in because of kittest).

### 6.5 kittest with its own wgpu device
- `egui_kittest` 0.38.1 (`wgpu`, `snapshot`) with a `RenderState` created by
  `egui_kittest::wgpu::create_render_state(default_wgpu_setup(), ..)`: its own instance, adapter
  and device on lavapipe (Vulkan, type Cpu), created in about 80 ms; no X server needed. A 400 x 240
  UI rendered in about 100 ms (161 distinct colours); a widget was found through the AccessKit
  tree (`query_by_label`). The A0 kittest host can therefore own its device as planned (plan 2.8).

### 6.6 wgpu compute on lavapipe (plan 2.10)
- **Works.** A compute shader that reads one storage buffer and writes another, mapped back with
  `map_async`: 4096 values bit-exact.
- **Limits reported by lavapipe**: `max_storage_buffer_binding_size` 134,217,728 (128 MiB, the
  portable minimum), `max_buffer_size` 2,147,483,647, `max_storage_buffers_per_shader_stage` 48,
  compute workgroup size 1024 x 1024 x 1024, 1024 invocations per workgroup, 65,535 workgroups per
  dimension, `max_texture_dimension_2d` 16,384; `TIMESTAMP_QUERY` yes; `R32Float` storage yes and
  filterable yes (on lavapipe; not portable).
- **Shader compile time** (cold Mesa shader cache; lavapipe compiles with LLVM at pipeline
  creation and at the first dispatch). Generated shaders where every function inlines 13 noise
  calls:

  | Shader | WGSL lines | module | pipeline | first 64 x 64 dispatch | second dispatch |
  |---|---|---|---|---|---|
  | 4 functions | 92 | 0.9 ms | 35 ms | 222 ms | 0.8 ms |
  | 16 functions | 296 | 2.5 ms | 272 ms | 1.3 s | 2.7 ms |
  | 64 functions | 1,112 | 9.5 ms | 0.9 s | 11.9 s | 8.2 ms |
  | 256 functions | 4,376 | 45 ms | 12.8 s | 286 s | 75 ms |
  | 8-octave noise kernel (realistic) | about 40 | 0.4 ms | 3.8 ms | 50 ms | - |

  Compile time grows much faster than linearly with inlined code. Consequences: keep kernels small
  (no large unrolled loops; a few hundred lines at most), compile every kernel once in the
  self-test (warm-up) and never inside a timed or cancel-gated section, and do not let the
  watchdog count the first dispatch of a new pipeline on a software adapter.
- **One 1024 x 1024 dispatch** (8-octave hash value noise, workgroup 8 x 8, `LP_NUM_THREADS=2`):
  first 50 ms cold, then **13.8 ms** median per whole dispatch; as 16 strips of 64 rows 1.0 ms
  median per strip (1.3 ms max); readback of the 4 MiB result 3 ms. Proposal for GP1a/GP1b: the
  cancel gate of 1 s on software adapters is comfortable for kernels of this size once compiled;
  the 64-row strip rule holds.
- **Heap query: possible** with wgpu 30.0.2 through `Adapter::as_hal::<wgpu::hal::api::Vulkan>()`,
  `shared_instance().raw_instance()` (ash 0.38) and `raw_physical_device()`:
  `vkGetPhysicalDeviceMemoryProperties` lists one heap of 16,087 MiB, device-local (lavapipe reports
  host RAM); `VK_EXT_memory_budget` is present and `vkGetPhysicalDeviceMemoryProperties2` with the
  budget struct gives budget 16,087 MiB and usage about 530 MiB. Needs `unsafe` (allowed per module).
- **Compile time and size of target-gpu**: from clean, `cargo test --no-run -p terrane-gpu
  -p terrane-gpu-kernels -p terrane-testkit-gpu` (dev profile, stubs; wgpu, naga, core and its IO
  dependencies) took **2 min 20 s** with 3 jobs and **912 MB**; with the release build of the
  compute spike (50 s) the directory is **1.3 GB**; after the CI quick tier added the clippy and
  test builds of the full CLI (feature `gpu`) it is **2.0 GB**. This is below the plan's estimate
  of 3-4 GB because the crates are stubs; it will grow with real code and test binaries.

### 6.7 Workspace build figures
- `cargo check --workspace --all-targets` of all stubs (every crate, eframe, kittest, wgpu, IO
  crates) in target-app: **2 min 43 s** with 3 jobs from clean; 280 crates checked; no warnings.
- target-app after that check plus a dev build of the window and kittest spikes (5 min 17 s):
  2.8 GB; 3.2 GB after the CI quick tier. target/ (headless crates, clippy and tests of all of
  them, xtask, spikes): 1.9 GB.
- First `cargo xtask ci` on all crates from those states: 8 min 4 s (clippy and tests of the
  headless crates 3.5 min, app 2 min, gpu 2.5 min); a second run with nothing changed: 8 s.
- `cargo fetch` has been run; `Cargo.lock` locks 534 packages.

### 6.8 Toolchain note
- `rust-toolchain.toml` names `1.97.0`. rustup treats that as a toolchain separate from the
  installed `stable` (also 1.97.0, the same rustc build 2d8144b78), so it installed the 1.97.0
  toolchain once (about 620 MB, offline afterwards). No further download happens.
