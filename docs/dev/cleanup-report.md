# Clean-code work: cleanup report

Branch `claude/terrane-refinements`. Range `1674db54..d5f4f4e` (76 refactor and fix commits, then this
report). Date 2026-12-21.

## 1. What the user asked

The user asked: "make sure the code is clean, easy to read". `docs/dev/agents.md` section 3.1
turns this into rules: names say what a thing is; functions are short (less than about 60 lines)
and do one job; constants have names, units and sources; comments say why; one way to do a thing;
types carry meaning; tests read like examples; no dead code.

One hard rule applied to all of the work: **a refactor never changes results.** All tests and all
goldens stay bit-equal. No golden was blessed, no `impl_version` was raised, and no node parameter,
id, default, label or file format changed.

## 2. Method

1. **Survey.** Six read-only agents surveyed six areas (core, app, view-gpu, packs-a, packs-b,
   tools). Each listed findings with a risk field and the test or golden that guards it:
   211 findings in total (core 32, app 40, view-gpu 34, packs-a 34, packs-b 35, tools 36).
   A script (`metrics.py`) recorded the baseline numbers.
2. **Refactor, two areas at a time.** Each area agent worked through its high and medium
   findings. It committed each change with explicit paths, and ran fmt, clippy `-D warnings`,
   the crate tests and the goldens before each commit. Where a test could not prove
   bit-equality, the agent added a temporary hash or side-by-side test of old against new
   output, then deleted it (terrane-light, terrane-color, bench, all packs-b kernels).
3. **Adversarial review.** A reviewer read the whole diff and looked for changes of result,
   wrong docs, and places where the code became harder to read. It reported 12 findings.
4. **Fix.** One commit (`d5f4f4e Clean code: review fixes`) fixed all 12 findings.
5. **CI.** `cargo xtask ci --all` on the final tree, plus a check that no golden file changed.

## 3. Before and after, per area

The counter counts non-test code in `src/` (it stops at the first `#[cfg(test)]` in a file) and
measures a function by its braces. "Lines" are all lines of that code, blank lines and comments included. The tools row covers terrane-cli,
terrane-testkit, terrane-testkit-gpu, terrane-color, terrane-io and xtask; `tools/bench` is not in
the counter.

| Area | Files | Lines | Functions | Over 60 lines | Over 120 lines | `allow(dead_code)` | Files without `//!` |
|---|---|---|---|---|---|---|---|
| core | 96 → 96 | 30,982 → 31,527 | 1,610 → 1,664 | 40 → 39 | 13 → 7 | 0 → 0 | 0 → 0 |
| app | 137 → 137 | 48,022 → 47,980 | 1,895 → 1,977 | 114 → 112 | 28 → 13 | 3 → 1 | 6 → 0 |
| view-gpu | 51 → 51 | 14,272 → 15,115 | 660 → 731 | 16 → 10 | 4 → 0 | 0 → 0 | 0 → 0 |
| packs-a | 77 → 77 | 27,702 → 28,836 | 910 → 1,019 | 31 → 27 | 14 → 4 | 0 → 0 | 0 → 0 |
| packs-b | 88 → 88 | 25,518 → 26,493 | 862 → 968 | 42 → 26 | 11 → 1 | 0 → 0 | 0 → 0 |
| tools | 48 → 48 | 10,872 → 11,241 | 452 → 498 | 18 → 7 | 1 → 0 | 0 → 0 | 0 → 0 |
| **All** | **497 → 497** | **157,368 → 161,192** | **6,389 → 6,857** | **261 → 221** | **71 → 25** | **3 → 1** | **6 → 0** |

Untagged TODOs: 0 before and 0 after. The code grew by 2.4 % (3,824 lines): most of it is new
function signatures, doc lines on new constants, and new tests.

Functions over 120 lines fell by 65 % (71 to 25). Functions over 60 lines fell by 15 % (261 to
221). The 60-line count falls less because a split of a 300-line function often leaves a 60 to
100-line driver. The longest function in the code is now 234 lines (`canvas::paint_card`); before
it was 423 lines (`param_ui::widget_ui`).

The one `allow(dead_code)` left in app `src/` is `terrane-panel-stack/src/test_nodes.rs`, a test
fixture module with a reason line.

### 3.1 Main splits

| Area | Before (lines) | After |
|---|---|---|
| core | `exec.rs::run_batch` (385) | `try_run_batch` with `collect_notices`, `merge_units`, `build_job_graph`, `add_sinks`, `merge_records`, `scheduler_error` and others; all "every plan failed" paths go through one `?` |
| core | `tiled.rs::attempt_inner` (311) | one function per numbered step (`plan_target_tiles` ... `store_target_tile`); a `Classification` struct replaces tuple types; two `type_complexity` allows removed |
| core | `engine.rs::run_step` (266), `run_outputs` (176) | named steps and a `RunCtx` struct; `too_many_arguments` allow removed |
| core | `distance.rs::edt_squared` | `column_distances` and a `LowerEnvelope` struct (fields map to the paper's v, f, z) |
| app | `param_ui::widget_ui` (423) | a dispatcher with one function per widget kind |
| app | `dispatch::dispatch` (319) | file, edit, view, graph, terrain and window groups tried in turn through `Routed::Handled` / `Routed::NotMine` |
| app | stack `row_ui` (340), `layer_list::show` (319), gradient editor (319), curve editor (286), viewport `ui` (298), `node_tab::single_ui` (287), Nodes tab (267), automation runner (246) | paint, layout and gesture helpers per widget |
| view-gpu | `horizon_scan` (346) | `Scanner`, `SampleGrid`, `HeightLookup`, `scan_raw`, `blur_raw`, `upsample`; named raw channels (`RAW_AO`, `RAW_VALID`, `RAW_HEIGHT`, `RAW_BENT`) |
| view-gpu | `ViewRenderer::new` (290) | named parts: bind group layouts, pipelines, buffers, placeholders, sampler |
| view-gpu | `sun_sweep::sweep` (157), `Picker::pick` (119), `FeaturePasses::prepare` (126) | named steps; `SweepOutput` enum replaces a `keep_s` bool |
| packs-a | erosion `stream::solve_ext` (359) | a `Solver` and a `Run` struct with `run_level`, `erode_iteration`, `route_step`, `stream_power_step`, `deposition_step` |
| packs-a | water `bodies::prepare_impl` (278), `river::prepare_impl` (228), `flood::fine_water` (199) | named steps (`carve_shape_lakes`, `body_table`, `centrelines`, `BlockFlood`, ...) |
| packs-a | landform `Renderer::rows` (182), `Landform::eval` (166), weather pigment routing (167), droplets `trace` (143) | named steps |
| packs-b | carto `export_svg` (263), `render` (195) | `SvgWriter` and `Painter` structs, `LabelGrid` |
| packs-b | form3d `pattern::sample` (167), paint `sketch_height::render` (155), contour `trace` (127) | one function per pattern kind; `BandRows`, `Naturalize`; `march_cells`, `stitch_chains` |
| packs-b | ice `carve` (136), `sia::run` (130), route `profile::solve` (125), Volume Displace eval (124) | `PlugFlow`, `Trough`, `Scratch`, `choose_time_step`, `target_profile`, three displace stages |
| tools | bench `kernels` (517), `real_main` (245), `light_kernels` (165), `Report::to_markdown` (127) | one list per kernel group with `Kernel::new`; `BenchInputs`; five `write_*` sections |
| tools | xtask `ci::run` (266) | a short list of named steps (`check_fmt`, `check_names`, ..., `print_summary`) |

### 3.2 Main named constants

All constants keep the exact literal value of the code they replace.

- **core:** `PX_RATIO_EPS` (one tolerance for pixel-size ratios, about 12 sites), `TAP_RADIUS_EPS`
  (Gaussian tap radius), `PASS_CHUNK`, `MASK_CHUNK`, `MAX_EVEN_ODD_BANDS`, `CONTOUR_CARDINAL`,
  `CONTOUR_DIAGONAL`, `MAX_REFINE_FACTOR` (Quinn et al. 1991), `UNREACHED`,
  `MAX_HALO_FALLBACK_FACTOR`, `BYTES_PER_SAMPLE`.
- **app:** `PREVIEW_RES_RANGE`, `MIN_CHROME_ZOOM`, toast width and margin, stack row layout and
  param_ui widget sizes.
- **view-gpu:** sun position (`AXIAL_TILT_DEG`, `COOPER_DAY_OFFSET`, `DAYS_PER_YEAR`,
  `DEG_PER_HOUR`; Cooper 1969), camera (`DEFAULT_ASPECT`, `FRAME_MARGIN`, `NEAR_SLACK`,
  `FAR_SLACK`, `MIN_NEAR_M`), `MSAA_SAMPLES`, `BIAS_STEP_LEVELS`, `DEFAULT_POINT_RADIUS_PX`,
  noise header word offsets `H_IX0..H_BIAS` (same as the WGSL).
- **packs-a:** erosion `HARDNESS_RESISTANCE` (shared by two kernels, with a test of its f32 value),
  `RELAX_RATE`, `COLLAPSE_STEPS`, `LOOSE_SATURATION_M`, `DEPOSIT_DONOR_SHARE`, `MIN_AREA_M2`;
  landform, water, life and noise warp constants.
- **packs-b:** aeolian slip-face and ripple constants, ice crevasse and glacier-cut constants, carto
  line widths, fonts, label placement and map furniture, form3d pattern salts and radii, route
  `GRADE_MARGIN`.
- **tools:** `MAX_CLUSTERS` (k-means), palette generator tuning (`VARIATION_L_MAX`, ...), sandbox
  `POLL_INTERVAL` and `STDERR_TAIL_LINES`, xtask defaults that mirror `tools/agent-env.sh`,
  conformance `VOLUME_ABS_TOL_M`, `SALT_STRIDE_PER_INPUT`.

### 3.3 Merged duplicates

- core: 4 `panic_message` copies and 6 `catch_unwind` sites become `error::panic_message` and
  `guarded_result`; 4 lock helpers become `eval::lock_unpoisoned`; the reference and parallel
  executors share one `pull_pass` and one `target_error`; `Region::union` replaces the planner's
  private union; `whole_ratio` replaces two copied checks.
- app: one `controls::paint_grip`; one `transform_rows<N>` for 2D and 3D transforms.
- view-gpu: one shared test harness for the two viewport render tests (`tests/common/mod.rs`); one
  `invalid()` in gpu-kernels (was 3); one `serial_device()` in testkit-gpu (was 3);
  one `probe_backends` for self-test and calibration; one `cancelled()` in terrane-light;
  `tex_entry` and `uniform_entry` shared by the renderer and the feature passes.
- packs-a: `relax_with_floor` and `creep_with_floor` replace 3 to 4 copied floor dispatch blocks;
  `par_pixels` replaces the copied cancellable row loop in water; `Grid::of` in talus and creep.
- packs-b: `Grid::of(&Region)` in aeolian; Color Layers uses `common::on_region`.
- tools: `write_raster` for the CLI PNG/EXR writes; `command_stdout` for xtask commands;
  `names::report` for both name-check callers; `feature_steps` for two CI step lists.

## 4. Review findings and what was done

The reviewer found no change of result. All 12 findings were real and were fixed in `d5f4f4e`.

| # | File | Finding | Done |
|---|---|---|---|
| 1 | core `ops/distance.rs` | New doc said the two `halo_px` functions "differ at exact ratios by design". False. | Doc now states the real differences (clamp, non-finite input, a band of about `PX_RATIO_EPS` above a whole ratio). |
| 2 | core `ops/blur.rs` | Gaussian tap radius used `PX_RATIO_EPS`, which ties blur bits to the grid tolerance. | Own constant `TAP_RADIUS_EPS = 1e-9`, with a doc that a change alters every blur result. |
| 3 | `terrane-color/src/generator.rs` | `VARIATION_L_STEP` doc called the largest shift a "step". | Renamed to `VARIATION_L_MAX`, doc corrected. |
| 4 | `xtask/src/ci.rs` | Module doc line had 110 characters. | Wrapped at 100. |
| 5 | `terrane-app-core/src/dispatch.rs` | Variants listed twice (routing match and group functions); a missed variant goes silently to "not available". | Each group returns `Routed::Handled` or `Routed::NotMine`; `dispatch` tries the groups in turn; each variant is in one place only. |
| 6 | `terrane-gpu/src/selftest.rs` | `KernelResult::new(.., true/false)` with a bare bool. | `KernelResult::ran_now` and `KernelResult::from_store`; the bool constructor is private. |
| 7 | sidebar `toolbar.rs` | Dead first value of `tools_enabled`. | Assigned once from the closure result. |
| 8 | inspector `param_ui.rs` | `float_ui` matched the Float kind again, with an unreachable branch. | Caller passes a `FloatRange` struct; the let-else is gone. |
| 9 | stack `panel.rs` | New helpers with 8 to 9 positional parameters under `too_many_arguments`. | `RowPaint` and `RowNode` structs; helpers have 4 to 6 parameters; three allows removed. |
| 10 | water `flood.rs` | `neighbours4` doc and test name gave the wrong compass order. | Doc and test name now say east, north, west, south. |
| 11 | form3d `pattern.rs`, surface `surface_style.rs` | id-to-variant lookup through two parallel arrays. | Explicit `match id { .. }` again. |
| 12 | ice `flow.rs` | One cancel check lost. | `ctx.cancelled()?` restored before `ice_and_crevasses`. |

## 5. Test results

All builds ran through `tools/agent-env.sh clean-final <kind> -- cargo ...` with at most 3 jobs.

**`cargo xtask ci --all`** (quick tier, all crates, 6,671 s):

| Step | Result | Passed | Failed | Ignored |
|---|---|---|---|---|
| fmt, names, clippy config copies, one wgpu, no wgpu | ok | | | |
| clippy `-D warnings`: Headless, App, Gpu, trial GPU kernels, CLI | ok | | | |
| test Headless (119 test binaries) | see note | 2,172 | 0 | 26 |
| test Headless, doc tests (rerun, 36 binaries) | ok | 1 | 0 | 0 |
| test App (8 binaries) | ok | 163 | 0 | 0 |
| test Gpu, lavapipe (17 binaries) | ok | 223 | 0 | 4 |
| test trial GPU kernels | ok | 2 | 0 | 0 |
| test CLI binary (`tests/cli.rs`) | ok | 10 | 0 | 0 |
| **Total** | | **2,571** | **0** | **30** |

Note on the Headless step. CI marked it FAILED. All 2,172 unit and integration tests passed. Only
the doc tests failed: rustdoc could not find the rlib files of 34 crates ("can't find crate").
These files went missing from the shared `target/debug/deps` while the tests ran (the folder fell
from 27 GB to 12 GB). This is an environment problem, not a code problem. A rerun of the same
command with `--doc` rebuilt the files and passed (exit 0).

**UI scripts, tier A** (`tests/ui/_harness/run.sh --tier a`, app kind; not part of `xtask ci`):
20 scripts, 17 pass, 3 fail. All 3 failures exist before this work:

- `viewport_presets_golden.jsonl`: 8,189 of 549,080 pixels differ (old goldens with box side
  walls). Known; waits for the user. Not re-blessed.
- `open_fixture.jsonl` and `verify_app_e2e.jsonl`: the scripts type "blur" and wait for
  `trial.blur`, but the search ranks `basic.blur` first. Pack basic (M2 N01) caused this, and
  `docs/dev/handoff/M2-gaps-r1-b1.md` section 3 fixed the same problem only in `keyboard_only`.
  The scripts last changed in M1. The clean-code work did not change them.

**Goldens.** `git status` of all 13 golden folders (`tests/golden`, `tests/ui/golden` and the
pack and view golden folders, 40 folders with their subfolders) is empty. The range
`1674db54..d5f4f4e` changes only `.rs` files: no golden file, script or data file changed.
No golden was blessed, and `TERRANE_BLESS` was never set.

**Timing.** The longest test binary is the life pack conformance test (1,274 s). This is normal:
`docs/dev/handoff/M2-verify-contract.md` records 2,561 s for it.

## 6. What was skipped, and why

Each skip keeps results safe or keeps an area agent inside its own area.

- **Order-sensitive code (risk of a change of result).** core `sched.rs` `run`, `pump` and
  `execute` (lock scopes and release-before-pump order); `priority_flood::flood_core` (heap
  push order sets the tie-break); `plan_eval` / `plan_global` (cache-key push order);
  `bounding_region` as a fold over `Region::union` (different overflow rule); gpu-kernels
  `thermal` `local_passes` and `compute` closures (host-side f32 order); packs-b
  `Region::pixel_center` in Ice Flow (different f64 rounding); view-gpu sRGB merges VG22 and
  VG23 (can change image bytes).
- **Changes of behaviour, not refactors.** app A17 (set of accepted inputs); tools T34 (a visible
  error message); packs-b Color Layers against Layer Stack "solo" rules (they behave
  differently on purpose or by mistake; only the user can decide).
- **Cross-area work.** Shared field helpers (`field_of`, `finite_copy`, `crop_vec`, `same_px`,
  `mask_on`) and the "crop only if the region differs" helper in about 7 packs (packs-a A13,
  packs-b F08, F09, F10); the fixture graph helpers (`node`, `wire`, `f`, `i`) in about 22 test
  files (packs-b F20, F28); app A14 (a state API used by other crates).
- **Time and low value.** core C7 rest, C10/C11 function splits, C21-C24, C28-C32; app A10
  directory split, A24 `paint_card` split and 13 low findings; view-gpu VG13 `PipelineSpec`,
  VG30, VG32; packs-a A14 rest, A21, A26, A28-A31; packs-b F16 rest, F25-F27, F30, F31, F34;
  tools T27, T29, T31 rest, T32 (test names quoted in a handoff note).
- **No change needed.** packs-b F35 (render stub already names its owner N20); tools T35 (a
  frozen spike record).

## 7. What remains (with owners)

| Item | Owner |
|---|---|
| `tests/ui/viewport_presets_golden.jsonl` fails: old goldens with box side walls. Decide whether to re-bless. | User |
| Color Layers treats only visible layers as solo; Layer Stack counts every solo layer. Decide which rule is right. | User, then packs-b (color, compose) |
| UI scripts `open_fixture` and `verify_app_e2e` type "blur" and expect `trial.blur`; the search ranks `basic.blur` first (since M2 N01). Change the scripts to type "trial blur", as `keyboard_only` does. | app (UI scripts) |
| 25 functions still over 120 lines (app 13, core 7, packs-a 4, packs-b 1). Longest: `canvas::paint_card` 234, `tools/path::frame` 208, `edits::Edit::apply` 178, `table_editor::show` 162, core `sched.rs::run` 160, path `roughen::meander` 151, carto `glyphs::glyph` 147. | app, core, packs-a, packs-b |
| core `sched.rs` split (C8) needs a line-by-line concurrency review first. | core |
| One shared pack helper module for field helpers and crop-to-region (A13, F08-F10), with every caller updated in one commit. | core, then packs-a and packs-b |
| One shared fixture graph builder for about 22 pack test files (F20, F28). | tools (terrane-testkit) |
| `PipelineEnv::pipeline` with a `PipelineSpec` for the terrain and sky pipelines (VG13). | view-gpu |
| sRGB helpers in `reference.rs` and the WGSL encode (VG22, VG23): add an equality test first. | view-gpu |
| `exr_channels` still in two CLI test files (T31); CLI test split (T32) waits on the handoff note `M0-close-cli-limits.md`. | tools |
| Doc tests failed in CI when rlib files went missing from the shared `target/` during the run. Check which job deletes files under `target/debug/deps`. | build environment |
| `docs/dev/handoff/E1.md` names the old test `error_and_blocked_states` (now six tests). Historical note; left as is. | none |

## 8. Commits

| Area | Commits |
|---|---|
| core | 6 |
| app | 18 |
| view-gpu | 9 |
| packs-a | 14 |
| packs-b | 16 |
| tools | 12 |
| review fixes | 1 (`d5f4f4e`) |
| **Total** | **76** |

`git log --oneline 1674db54..d5f4f4e` lists them. Each commit names its paths. No commit was pushed,
amended or rebased.
