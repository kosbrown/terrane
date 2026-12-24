# Handoff M4 gaps, round 1, batch 2

Gap fixed: X1 "Output preset" (plan 5.1: "An Output preset and a CLI command"; warnings "in the
Build notices and in the settings file"). Only the CLI command `terrane export tempestarium`
existed. Commit: "M4 gaps: Tempestarium layout of the Output node".

## What was built

- **Layout "Tempestarium" of the Output node** (`basic.output`, option id `tempestarium`).
  It writes Height. Name, Format, Depth, Naming and Height Scale are hidden for it (the three
  files have the fixed names of plan 5.1). Another port is a problem ("Tempestarium writes
  Height.") shown on the node and refused by the plan.
- **`terrane_core::build::export_tempestarium`** (new module):
  - `eval_region(world)`, `cpu_only(opts)`, `square_width_km(world)`, `EVAL_SUPERSAMPLE`;
  - `InputSources`, `sea_level`, `latitude`, `export_inputs` (moved here from the CLI so the
    command and the build share them; a value given, i.e. a CLI flag, wins);
  - `output_export` (the export of an evaluated height of an Output), `notices` (one Build
    notice per warning, "Output <label> (Tempestarium): <warning>."), `write_files` (encoded in
    the evaluation pool, written atomically by the IO threads), `export_tempestarium` (the
    layout's writer, manifest entries with the typed values and warnings), `file_bytes`
    (preflight).
- **Build driver** (`build/driver.rs`, `export_all`): after the sweep, every Tempestarium output
  evaluates its Height once on the whole world at 2000 px along the longer side with the CPU
  kernels only (`compute: None`), makes the export in the evaluation pool, pushes the warnings
  as Build notices (`BuildReport::notices`, `BuildEvent::Notice`), then writes the three files.
- **Plan** (`build/plan.rs`): a second Tempestarium output in one build is refused (fixed file
  names); the preflight counts 1 MB plus 16 KiB for the files.
- **CLI** (`terrane-cli/src/cmd/export_tempestarium.rs`): now calls the shared core functions
  (same behaviour, same files; its tests for the sea level and latitude sources kept).

## How to use

In the app: add an Output node, wire the final height into Height, set Layout to Tempestarium,
build with any profile. The build folder gets `tempestarium-height.png`,
`tempestarium-settings.txt` and `tempestarium-settings.json`; the Build notices list the
warnings (the default 16.4 km world always gives the width warning).

## Deviations and why

- No sea-level field on the preset. Plan 5.1 says "from the Sea Level node when the graph has
  one, else from a field in the preset"; the "field" is the project's world sea level (Project
  settings), as for the command without `--sea-level`, so no new parameter name was needed and
  the command and the layout agree. The Water Bodies node (there is no node called Sea Level) is
  used when the graph has one.
- The sweep still stores the Output's Height at the build resolution (the scratch store refuses a
  build with no layer), but the files are made from a separate CPU evaluation at 2000 px, so they
  do not depend on the build size, region, thread count or compute setting. A Tempestarium-only
  build at 8K therefore costs an 8K sweep that is not used; a Draft 1K build is enough for it.
- The export covers the whole world even for a Region profile (Tempestarium reads the whole map).

## Edits outside X1's files (wiring)

- `crates/terrane-core/src/build/export.rs`: `OutLayout::Tempestarium`, `unavailable()` for a
  non-height port, `OutputInputs::tempestarium`, one dispatch line.
- `crates/terrane-core/src/build/plan.rs`, `driver.rs`, `mod.rs`: as above.
- `crates/packs/terrane-pack-basic/src/output.rs`: the option, visibility, problem, help text,
  one unit test. Results of existing layouts are unchanged (no impl_version change: a new option
  only; no golden moved).
- `docs/nodes/basic.md`: Layout row and a "Tempestarium (X1)" section.
- `docs/names.md`: one row, status **proposed**: "Output Tempestarium layout (new) |
  Tempestarium (option of Layout of Output)". The user approves it before the M4 merge.
  `crates/terrane-nodes/tests/names.rs`: its `OPTION_TARGETS` entry.
- `docs/dev/handoff/X1.md`: status and deviations updated.

## Measured

`tempestarium_build` tests (debug build with optimisation): five builds of a 64-160 px world plus
the 2000 x 2000 CPU evaluation each, 0.8 s in all. The export step itself is the 2000 px
evaluation (graph cost) plus tens of ms for the resample, mapping and PNG.

## Known issues

- See the deviation on the unused sweep at large build sizes.
- Not checked in the running app (no screenshot): the inspector draws the enum option and the
  hidden parameters from the spec like every other layout, and the Build panel shows the notice
  events of a build (`BuildEvent::Notice`, "notice" lines of `--progress json`).
- Test runs on the shared machine: `terrane-pack-basic --lib` had one failing noise conformance
  test per run, a different one each time (`octave_fade_passes_conformance`, then
  `new_kinds_pass_conformance`), both passing when run alone; `noise.rs` is not touched here, so
  this looks like a timing rule under the load of other agents' builds. `check_pack_conformance`
  (with the Output node) passed. `names` test: `proposed_option_rows_have_a_target` fails only
  for three uncommitted rows of another batch (Import heightmap command, Import settings, Refine
  chips); the Tempestarium row has its target. `cargo xtask names`: ok.

## Tests

```sh
tools/agent-env.sh <you> headless -- cargo test -j 2 -p terrane-core --test tempestarium_build --test tempestarium_export --lib build::
tools/agent-env.sh <you> headless -- cargo test -j 2 -p terrane-pack-basic output
tools/agent-env.sh <you> headless -- cargo test -j 2 -p terrane-cli export_tempestarium
tools/agent-env.sh <you> headless -- cargo test -j 2 -p terrane-nodes --test names
```

`crates/terrane-core/tests/tempestarium_build.rs` (5 tests): the build writes the three files and
the manifest lists them, the image reads back with the peak of the terrain; the width warning
becomes exactly one Build notice and is in the settings text; the PNG and JSON are byte-equal for
builds at 64 px / 1 thread and 160 px / 3 threads and equal the export of the CPU evaluation done
by hand (the command's path); sea level (Water Bodies, Custom) and latitude (a sun node) come
from the graph; the plan refuses two Tempestarium outputs and a Mask port. Unit tests in the new
module (square width and evaluation region, CPU forcing, default sources) and in `output.rs`
(problems, extension, hidden parameters).
