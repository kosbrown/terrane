# Handoff E0a: workspace, module lists, spikes, CI and deny-list

Status: done (see the definition-of-done list at the end). Commit: "M0 E0a: workspace, module lists, spikes, CI and deny-list".

## What was built

- **Workspace** (`Cargo.toml`, resolver 3, edition 2024, rust-version 1.97): 45 members, exactly
  the crates of plan 2.1 plus `tools/spikes`. `[workspace.package]` sets version 0.1.0,
  `license = "LicenseRef-Proprietary"`, `publish = false`. Every crate uses `[lints] workspace = true`
  (`unsafe_code = "deny"`, `clippy::unwrap_used = "warn"`, `clippy::dbg_macro = "warn"`,
  `cfg(loom)` declared). All third-party crates of plan 2.1 are in `[workspace.dependencies]`
  (plus ash 0.38, resvg 0.51, image-webp, pollster 1, tempfile, loom 0.7); internal crates too.
- **Profiles** as plan 2.1: dev opt 1 + line tables, dependencies opt 2, core/light/color/21 packs
  opt 3 (debug assertions stay on), release thin LTO, 4 codegen units, `panic = "unwind"`.
- **Crates and module lists** (all stubs compile; every stub file names its owner package):
  - terrane-core: `field region world data paths points maskset params spec node ctx registry error
    graph variation paint gpu ops noise eval io tile build project`; `gpu::{types,registry,cost,wgsl}`,
    `ops::{hash,fmath,resample,pyramid,blur,gradient,distance,sdf,curve,smooth,raster,scatter,volume,par,flow}`,
    `ops::flow::{priority_flood,flats,routing,streams}`, `noise::{value,gradient,simplex,cellular,fbm,warp}`,
    `eval::{engine,cache,budget,request,global,levels,fuse,mask_blend,resample_adapter,preview,tiled,threads,sched,exec,backend,cost}`,
    `io::{common,image_in,image_out,raw,mesh_in,mesh_out,points_out,tiles_out,manifest,tempestarium}`,
    `tile::{store,codec,pyramid}`, `build::{profile,plan,driver,journal,estimate,export}`,
    `project::{format,migrate,resources}`. Benches `par tile ops_filters noise flow`.
    Dev-deps loom, criterion, proptest, tempfile. Deps include rayon, glam, bytemuck, blake3, serde,
    serde_json, thiserror, crossbeam-channel, libm, half, kurbo, image, png, tiff, exr, zstd,
    lz4_flex, tobj, gltf, stl_io and terrane-color.
  - terrane-color (E8 owns it whole): `oklab gradient palette library generator kmeans`.
  - terrane-testkit (E7 owns it whole): `conformance cfg fixtures seams golden images metrics`.
  - terrane-light: `pyramid horizon sun_sweep sun_pos sky pick` (L1), `bake camera_render passes tonemap fog` (L2); bench `kernels`.
  - 21 packs `crates/packs/terrane-pack-<name>` (basic ... render, trial): `pub fn register() {}` stub,
    one bench each named after the pack; deps core, color, libm (light for datamaps, carto, render);
    dev-deps testkit, criterion, proptest, tempfile.
  - terrane-nodes: `pub fn register_all()` calls every pack's `register()`; feature `trial-nodes`
    pulls terrane-pack-trial.
  - terrane-view: `renderer cdlod pages camera lighting` (V1), `water points overlay lines modes mesh_proxy reference` (V2).
  - terrane-gpu: `adapter caps device executor readback error` (GP1a), `pool watchdog recover fault heap` (GP1b), `selftest calibrate store` (GP2).
  - terrane-gpu-kernels: `noise blur thermal horizon erosion_tile snow sand bake sun_shadow`, each with
    `pub(crate) fn attach()`, all called from `pub fn attach()` in lib.rs. Deps core and light only;
    dev-deps terrane-gpu, terrane-testkit-gpu, terrane-testkit and packs basic, erosion, datamaps,
    aeolian, render.
  - terrane-testkit-gpu (GP1c owns it whole): `parity faulty runner`.
  - terrane-ui-kit: `tokens theme fonts icons hit system_theme widgets`; `widgets::{16 K1 widgets, color_well curve_editor gradient_editor dial layer_list table_editor}`.
  - terrane-app-core: `core panel ctx file_browser action edits dispatch keymap menus command_palette engine_bridge node_actions state automation`.
  - 8 panels `crates/panels/terrane-panel-<name>`; viewport has `backend camera_ctrl picking overlay options_bar view_tab tools variations`,
    `tools::{navigate,transform,path,paint,region,reference}`.
  - terrane-cli: bin `terrane`; `cmd::{eval,info,nodes,build,plan,bench,convert,cache,render,palette,gpu,export_tempestarium}`;
    features `default = ["gpu"]`, `gpu` (terrane-gpu, terrane-gpu-kernels), `trial-nodes`.
  - terrane-app: bin `terrane-app`; modules `cli eframe_host kittest_host gpu panels record render_bridge`;
    features `native-dialogs` (rfd), `trial-nodes`; dev-dep egui_kittest (`wgpu`, `snapshot`).
- **Clippy rules** (`clippy.toml` + determinism copies in `crates/terrane-core/`, `crates/terrane-light/`,
  `crates/packs/`): libm-type float methods, direct rayon calls, thread spawns,
  `available_parallelism` and `thread_local!` disallowed; `ops/par.rs` and `eval/` exempt via an
  `#[allow]` on their `mod` line. Verified: planted `x.sin()`, `f64::powf`, `mul_add`,
  `thread::spawn`, `thread_local!` in a pack and `par_iter_mut`/`rayon::join` in `ops/blur.rs` are
  reported; the same rayon call in `ops/par.rs` is not.
- **tools/agent-env.sh**: `source tools/agent-env.sh <ID> [headless|app|gpu]` or
  `tools/agent-env.sh <ID> [kind] -- <cmd>`; target dirs `target/` (or `target-agents/<ID>/` with
  `TERRANE_TARGET_MODE=per-package`, limit 8), `target-app/` and `target-gpu/` with flock locks
  `target-app.lock`, `target-gpu.lock`; `CARGO_BUILD_JOBS=3`, lavapipe ICD and `LP_NUM_THREADS=2`
  for app/gpu; `tcargo` wrapper.
- **xtask** (`cargo xtask ...`, alias in `.cargo/config.toml`): `ci [--full] [--tsan] [--all]
  [--base <ref>] [--dry-run]` and `names`; stubs `golden package bench` (D1) and `explainer video` (D2)
  that print "not written yet". Public helpers in `xtask/src/names.rs`: `words`, `parse_deny`,
  `match_line`, `scan`, `repo_files`, `check`; in `ci.rs`: `Opts::parse`, `kind_of`,
  `must_be_wgpu_free`, `packages`, `changed_packages`, `wgpu_versions_in_lock`, `tree_has_wgpu`,
  `clippy_shared_lines`, `run`.
- **Deny-list** `tools/names/deny.txt`: 32 names of terrain products and makers. Matching is
  case-insensitive over word runs (spaces, `_`, `-`, `.`, camelCase or joined).
- **Docs**: `docs/dev/agents.md` (rules, build set-up, quality bar, CI, spike results),
  `requests/README.md`, `docs/dev/handoff/README.md`.
- **Spikes** in `tools/spikes` (crate `terrane-spikes`): `spike-tiff`, `spike-zstd` (default
  features), `spike-compute` (feature `gpu`), `spike-window`, `spike-kittest` (feature `ui`).
  Results in `docs/dev/agents.md` section 6.

## How to use it

```sh
source tools/agent-env.sh E3            # headless target, 3 jobs
cargo test -p terrane-core
cargo xtask ci                          # quick tier
tools/agent-env.sh GP1a gpu -- cargo test -p terrane-gpu -- --test-threads=1
xvfb-run -a tools/agent-env.sh A0 app -- cargo run -p terrane-app
```

## Deviations from the plan, and why

- **Extra clippy.toml copies** in `crates/terrane-core`, `crates/terrane-light`, `crates/packs`:
  clippy has no per-crate rule scoping; it reads the nearest `clippy.toml`. CI checks the copies.
  Exemption of `ops/par.rs` and `eval/` is an `#[allow(clippy::disallowed_methods, clippy::disallowed_macros)]`
  on their `mod` lines, so the libm rule is not enforced inside `eval/` (it does not compute
  result maths; reviewers check it).
- **`tools/spikes/` crate** (not in any ownsFiles) holds the spike programs so they share the
  lock file and target dirs and stay reproducible. It is a workspace member; default features
  build no wgpu. I0 may drop it from the workspace later.
- **`.gitignore`** created (no owner): ignores the target dirs, lock files and `tools/spikes/out/`.
- **Stub signatures without contract types**: `terrane_pack_*::register()`,
  `terrane_nodes::register_all()` and `terrane_gpu_kernels::attach()` take no arguments because
  `Registry` (E0b) and `GpuRegistry` (GP0) do not exist yet. When they do: packs change their own
  `register(reg: &mut Registry)` (they own their crates), I0 updates `terrane-nodes/src/lib.rs` and
  the `attach(reg: &mut GpuRegistry)` line in `terrane-gpu-kernels/src/lib.rs`; the kernel
  owners change their own `attach` functions.
- **Shared headless target by default**: the orchestrator asked for shared target dirs on this
  machine; the per-agent target of plan 2.1 is available with `TERRANE_TARGET_MODE=per-package`.
- **Testkit, color and testkit-gpu module lists** are first proposals; their owners own the whole
  crate and may change them.
- **terrane-light for three packs** (datamaps, carto, render), not two: render needs L2 bake and
  camera render (plan 3.20, N20 depends on L2).
- **Climate crates (M5)** are not in the workspace yet (not in E0a's crate list); I0 adds them with
  a clippy.toml copy (`crates/terrane-climate/`, `crates/terrane-nodes-climate/`).
- **io::tempestarium** (X1) is declared now in `io/mod.rs` so X1 needs no list edit.
- **eframe** uses `default-features = false` with `accesskit, default_fonts, wgpu_no_default_features,
  x11, wayland`, so wgpu stays Vulkan-only in the app's own dependency; egui_kittest still enables
  wgpu `gles` in target-app (see agents.md 6.1).

## Contract change requests

None. Proposals for GP1a/GP1b from the compute spike: compile every kernel once in the
self-test before any timed work; do not count the first dispatch of a new pipeline against the
watchdog or the 1 s cancel gate on software adapters (cold compile of a 300-line shader takes
about 1.3 s, a 1,100-line one about 12 s); keep kernels small.

## Known issues

- `rust-toolchain.toml` (`1.97.0`) made rustup install a toolchain named 1.97.0 once, next to the
  existing `stable` 1.97.0 (same compiler build). It works offline now.
- The plan's 3-4 GB estimate for target-gpu is not confirmed or refuted: with stubs it is 2.0 GB.
- `cargo xtask ci --tsan` reports "skipped" on this machine: no nightly toolchain is installed.
  Not gating, as planned.
- `cargo xtask ci --full` was not run to the end here (release build of every crate in three
  targets); its steps are the quick tier's with `--release` and all crates.
- The deny-list is a starting list; gate G1 extends it.

## Test command

```sh
cargo xtask ci --all          # all checks; clippy and tests of every crate in its target
cargo test -p xtask           # deny-list matcher incl. the planted-name test, CI helpers
cargo xtask names             # exit 0; planting any name of tools/names/deny.txt in a file makes it exit 1
```
