# M0 gaps, round 1, batch 2

Three gaps: the full tier in CI, the file-write part of conformance rule 6, and the quick-tier
kernel selection of rule 12.

## 1. `cargo xtask ci --full` runs the full tier (E1b / E7 / E0a)

`xtask/src/ci.rs`: every cargo step gets `TERRANE_TIER` (`quick`, or `full` with `--full`). That
covers the headless, app and GPU groups, the trial GPU kernel step (rule 12, where a stale kernel
fails in the full tier) and the CLI binary step. The `$ ...` lines of the CI log show the variables.

- `pub const TIER_ENV`, `pub const GPU_KERNELS_ENV`
- `pub fn tier_name(opts: &Opts) -> &'static str`
- `pub fn step_env(opts: &Opts, kind: Kind, gpu_kernels: Option<&str>) -> Vec<(&'static str, Option<String>)>`
  (`None` = the variable is removed from the step's environment)

Run times are in `docs/dev/agents.md` section 4.

## 2. Rule 6 checks file writes outside ctx (E7)

New module `crates/terrane-testkit/src/sandbox.rs`. After its in-process checks, rule 6 runs the
same evaluations again in a child process. The child is the same libtest binary, run with
`--exact <name of the current test thread>`. Its cwd, `TMPDIR`/`TMP`/`TEMP`, `HOME`, the `XDG_*`
directories and `XDG_RUNTIME_DIR` all point into a fresh temporary directory. The child lists that
directory before and after the evaluations. A new, changed or removed file or directory there fails
rule 6, and the failure lists the paths.

In the child, the earlier `Checker::run` calls of the test return the reports the parent already
computed. The parent hands them over as JSON through a thread-local history of runs, so
`NodeReport`, `RuleResult`, `Outcome`, `Rule` and `metrics::Accuracy` now derive serde. As a
result, a test with several checks behaves in the child exactly as in the parent, and nothing is
computed twice.

The target run then writes its result and the child calls `process::exit`. The check is skipped,
with a note and no failure, in these cases:
- the harness runs outside a cargo test binary (`.../deps/`)
- the current thread has no test name
- the child does not reach the node
- `TERRANE_RULE6_FILES=off` is set

When a node passes the check, rule 6 adds the note "no file written in the sandbox ...". The old
note "file writes outside ctx are not checked" is gone.

Public API (`terrane_testkit::sandbox`):
- `Snapshot::take(root)`, `Snapshot::changes_since(&before) -> Vec<String>`
- `run_child(type_id, prior_json) -> ChildOutcome { Checked(Vec<String>), NotChecked(String), TimedOut }`
- `child_target() -> Option<ChildTarget>`, plus `ChildTarget::{prior, finish, finish_unreached}`
- helpers: `is_test_binary`, `test_name`, `sandbox_env`, `encode_result`, `decode_result`,
  `decode_prior`
- env constants: `CHILD_ENV`, `OUT_ENV`, `ROOT_ENV`, `PRIOR_ENV`, `FILES_ENV`, `CHILD_TIMEOUT` (300 s)

Sample node: `tests/broken_nodes.rs` has `sample.file_leak`, which writes a file in
`std::env::temp_dir()` on every eval. The test asserts that rule 6 is its only failure and that the
failure names the file. It also asserts that a clean node passes rule 6 with the sandbox check
really done. Every one of the 32 trial nodes passes the check.

Known limits:
- Writes to absolute paths outside the sandbox (a hard-coded `/tmp/x`) are not seen.
- The node's other rules write in the parent's real environment, so the sample test deletes its
  own leak file.
- Cost: one child process per checked node, about +11 % on the trial quick tier.

`crates/terrane-testkit/Cargo.toml`: `tempfile` moved into `[dependencies]` too (the testkit is
dev-only).

## 3. Rule 12 only for changed kernels in the quick tier (GP1c / E0a)

`xtask/src/ci.rs`, for the quick tier against a base ref (not with `--all` or `--full`):
- `pub fn is_kernel_file(path) -> bool` matches `crates/terrane-gpu-kernels/src/<kernel>.rs` (but
  not `lib.rs`) and `crates/packs/<pack>/src/gpu.rs` (the trial pack's GPU module).
- `pub fn kernel_ids_in_source(text) -> BTreeSet<String>` returns the literal of every
  `GpuKernelSpec::new("<id>", ..)`.
- `pub fn is_gpu_path_crate(name) -> bool` is true for core, light, color, testkit, testkit-gpu,
  gpu, gpu-kernels and packs.
- `pub fn gpu_kernel_selection(files, pkgs, read) -> Option<BTreeSet<String>>` collects the ids of
  the changed kernel files. Any other change on the GPU path, a global file, or an empty selection
  gives `None`, which means all kernels.

When the selection is not `None`, the GPU steps get `TERRANE_GPU_KERNELS=<ids>`. Otherwise the
variable is removed from their environment.

Edit outside my files: `crates/packs/terrane-pack-trial/tests/gpu_kernels.rs` (E1b). The test that
asserted "both trial kernels checked" now expects exactly the kernels that `TERRANE_GPU_KERNELS`
selects in the quick tier, and all of them in the full tier. Without this change, a quick CI run
with one changed kernel would have failed.

## Tests

```sh
cargo test -p xtask                       # step_env, kernel file mapping, selection
cargo test -p terrane-testkit             # sandbox unit tests, broken_nodes incl. sample.file_leak
cargo test -p terrane-pack-trial --test conformance
tools/agent-env.sh x gpu -- env TERRANE_GPU_KERNELS=trial.noise cargo test -p terrane-pack-trial \
  --features gpu-tests --test gpu_kernels -- --test-threads=1
```
