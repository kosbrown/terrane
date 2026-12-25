//! `cargo xtask ci`: the quick and full CI tiers (plan 2.1, 2.9, 2.10, 9).
//!
//! Quick tier (default): `cargo fmt --check`; name deny-list; clippy config copies in step;
//! one wgpu in Cargo.lock and in `cargo tree -d`; no wgpu in the normal dependency tree of
//! terrane-core, terrane-light, terrane-gpu-kernels, terrane-color, every pack and the CLI
//! without its `gpu` feature; then clippy `-D warnings` and tests of the crates changed against
//! the base ref; last, the examples smoke step renders the example project of every node type
//! at 128 px with the CLI without GPU support (HL24).
//! Full tier (`--full`): the same checks, clippy and tests of all crates in the release
//! profile; GPU crates run on lavapipe with `--test-threads=1`.
//! `--tsan`: ThreadSanitizer on the terrane-core tests and the terrane-gpu unit tests with the
//! nightly toolchain ([`crate::tsan`]); reports only, ends with `tsan: N report(s), M suppressed`.
//!
//! Every cargo step gets `TERRANE_TIER` (`quick`, or `full` with `--full`), so the conformance
//! tests (rules 1-11) and rule 12 on the GPU run the tier of the CI run; in the full tier a stale
//! GPU kernel fails (plan 2.10). In the quick tier against a base ref, the GPU steps get
//! `TERRANE_GPU_KERNELS`: the type ids of the kernels whose source files changed
//! ([`gpu_kernel_selection`]); it is unset (all kernels) with `--all`, `--full`, or when anything
//! else on the GPU path changed.
//!
//! Crates are built in three target directories (tools/agent-env.sh): headless crates in the
//! caller's CARGO_TARGET_DIR (default `target/`), wgpu crates in `target-app/` and
//! `target-gpu/` under their lock files.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::names;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Opts {
    pub full: bool,
    pub tsan: bool,
    pub all: bool,
    pub dry_run: bool,
    pub base: Option<String>,
}

impl Opts {
    pub fn parse(args: &[String]) -> Result<Opts, String> {
        let mut o = Opts::default();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--full" => o.full = true,
                "--tsan" => o.tsan = true,
                "--all" => o.all = true,
                "--dry-run" => o.dry_run = true,
                "--base" => o.base = Some(it.next().ok_or("--base needs a git ref")?.clone()),
                other => return Err(format!("ci: unknown option `{other}`")),
            }
        }
        Ok(o)
    }
}

/// Where a crate is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Headless,
    App,
    Gpu,
}

/// Crates that link wgpu (directly, through eframe/kittest, or in their tests).
pub fn kind_of(name: &str) -> Kind {
    match name {
        "terrane-gpu" | "terrane-gpu-kernels" | "terrane-testkit-gpu" | "terrane-cli" => Kind::Gpu,
        "terrane-view" | "terrane-app" => Kind::App,
        _ => Kind::Headless,
    }
}

/// Crates whose normal dependency tree must not contain wgpu.
pub fn must_be_wgpu_free(name: &str) -> bool {
    matches!(
        name,
        "terrane-core"
            | "terrane-light"
            | "terrane-gpu-kernels"
            | "terrane-color"
            | "terrane-climate"
            | "terrane-nodes-climate"
    ) || name.starts_with("terrane-pack-")
}

/// Whether the trial pack's GPU kernel tests (feature `gpu-tests`) run for these crates: the
/// pack itself, the GPU runtime and conformance crates, and terrane-core (the GPU hook).
pub fn runs_trial_gpu_kernels(selected: &BTreeSet<String>) -> bool {
    [
        "terrane-pack-trial",
        "terrane-gpu",
        "terrane-testkit-gpu",
        "terrane-core",
    ]
    .iter()
    .any(|n| selected.contains(*n))
}

/// Whether the CLI's binary-level tests (`tests/cli.rs`, feature `trial-nodes`: golden PNG at 1
/// and 4 threads, nodes JSON, strict GPU run, actions, exit codes) run for these crates. They
/// need the feature, so the plain `cargo test -p terrane-cli` of the GPU group skips them.
pub fn runs_cli_binary_tests(selected: &BTreeSet<String>) -> bool {
    selected.contains("terrane-cli")
}

/// Environment variable of the conformance tier (terrane-testkit `cfg::TIER_ENV`).
pub const TIER_ENV: &str = "TERRANE_TIER";
/// Environment variable of the quick-tier kernel selection of rule 12 (terrane-testkit-gpu
/// `parity::KERNELS_ENV`).
pub const GPU_KERNELS_ENV: &str = "TERRANE_GPU_KERNELS";

/// Environment variable of the rule-6 file-write check (terrane-testkit `sandbox::FILES_ENV`);
/// CI sets it to `require`, so a check that could not run fails rule 6 instead of passing.
pub const RULE6_FILES_ENV: &str = "TERRANE_RULE6_FILES";

/// The `cargo test` arguments of the test step of one target kind: `release` (empty or
/// `--release`) and `sel` (`-p` pairs). `--no-fail-fast`: one failing test binary must not hide
/// the results of every crate after it in the group (one `cargo test` runs all headless crates).
pub fn test_args(kind: Kind, release: &[String], sel: &[String]) -> Vec<String> {
    let mut test = strings(&["test", "--offline", "--no-fail-fast"]);
    test.extend(release.iter().cloned());
    test.extend(sel.iter().cloned());
    if kind == Kind::Gpu {
        test.extend(strings(&["--", "--test-threads=1"]));
    }
    test
}

/// The value of `TERRANE_TIER` for the CI run.
pub fn tier_name(opts: &Opts) -> &'static str {
    if opts.full { "full" } else { "quick" }
}

/// The tier, rule-6 and kernel-selection variables of a cargo step (`None` = remove the
/// variable).
pub fn step_env(
    opts: &Opts,
    kind: Kind,
    gpu_kernels: Option<&str>,
) -> Vec<(&'static str, Option<String>)> {
    let mut v = vec![
        (TIER_ENV, Some(tier_name(opts).to_string())),
        (RULE6_FILES_ENV, Some("require".to_string())),
    ];
    if kind == Kind::Gpu {
        let k = if opts.full || opts.all {
            None
        } else {
            gpu_kernels.map(str::to_string)
        };
        v.push((GPU_KERNELS_ENV, k));
    }
    v
}

/// Files that hold GPU kernels: `crates/terrane-gpu-kernels/src/<kernel>.rs` (not `lib.rs`) and a
/// pack's GPU module `crates/packs/<pack>/src/gpu.rs` (the trial pack's kernels).
pub fn is_kernel_file(path: &str) -> bool {
    if let Some(rest) = path.strip_prefix("crates/terrane-gpu-kernels/src/") {
        return rest.ends_with(".rs") && !rest.contains('/') && rest != "lib.rs";
    }
    if let Some(rest) = path.strip_prefix("crates/packs/") {
        return rest
            .split_once('/')
            .is_some_and(|(pack, tail)| !pack.is_empty() && tail == "src/gpu.rs");
    }
    false
}

/// The kernel type ids a kernel source declares: the string literal of every
/// `GpuKernelSpec::new("<type_id>", ...)`.
pub fn kernel_ids_in_source(text: &str) -> BTreeSet<String> {
    let pat = "GpuKernelSpec::new(";
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find(pat) {
        rest = &rest[i + pat.len()..];
        let t = rest.trim_start();
        if let Some(lit) = t.strip_prefix('"')
            && let Some(end) = lit.find('"')
            && end > 0
        {
            out.insert(lit[..end].to_string());
        }
    }
    out
}

/// Crates whose changes can change what rule 12 sees for every kernel.
pub fn is_gpu_path_crate(name: &str) -> bool {
    matches!(
        name,
        "terrane-core"
            | "terrane-light"
            | "terrane-color"
            | "terrane-testkit"
            | "terrane-testkit-gpu"
            | "terrane-gpu"
            | "terrane-gpu-kernels"
    ) || name.starts_with("terrane-pack-")
}

/// Quick tier: the kernels rule 12 checks, from the changed files. Kernel files
/// ([`is_kernel_file`]) add the type ids they declare (`read` gives a file's current text; a
/// deleted file adds none). Any other change on the GPU path ([`is_global_file`] or a file of a
/// [`is_gpu_path_crate`] crate) means all kernels (`None`), as does an empty selection. Files of
/// other crates and outside crates do not count.
pub fn gpu_kernel_selection(
    files: &[String],
    pkgs: &[Package],
    read: impl Fn(&str) -> Option<String>,
) -> Option<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for f in files {
        if is_global_file(f) {
            return None;
        }
        if is_kernel_file(f) {
            if let Some(text) = read(f) {
                ids.extend(kernel_ids_in_source(&text));
            }
            continue;
        }
        let owners = changed_packages(std::slice::from_ref(f), pkgs);
        if owners.iter().any(|n| is_gpu_path_crate(n)) {
            return None;
        }
    }
    if ids.is_empty() { None } else { Some(ids) }
}

#[derive(Debug, Clone)]
pub struct Package {
    pub name: String,
    pub dir: PathBuf,
}

/// Workspace members from `cargo metadata --no-deps`.
pub fn packages(root: &Path) -> Result<Vec<Package>, String> {
    let o = Command::new("cargo")
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cargo metadata: {e}"))?;
    if !o.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&o.stderr)
        ));
    }
    let v: serde_json::Value =
        serde_json::from_slice(&o.stdout).map_err(|e| format!("cargo metadata json: {e}"))?;
    let mut out = Vec::new();
    for p in v["packages"]
        .as_array()
        .ok_or("cargo metadata: no packages")?
    {
        let name = p["name"]
            .as_str()
            .ok_or("package without name")?
            .to_string();
        let manifest = PathBuf::from(
            p["manifest_path"]
                .as_str()
                .ok_or("package without manifest")?,
        );
        let dir = manifest
            .parent()
            .map(Path::to_path_buf)
            .ok_or("manifest without parent")?;
        let dir = dir.strip_prefix(root).map(Path::to_path_buf).unwrap_or(dir);
        out.push(Package { name, dir });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

/// Files that make every crate "changed".
pub fn is_global_file(path: &str) -> bool {
    matches!(
        path,
        "Cargo.toml" | "Cargo.lock" | "clippy.toml" | "rust-toolchain.toml"
    ) || path.starts_with(".cargo/")
        || path.ends_with("/clippy.toml")
}

/// Maps changed files to the packages that contain them (longest directory prefix).
pub fn changed_packages(files: &[String], pkgs: &[Package]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for f in files {
        if is_global_file(f) {
            return pkgs.iter().map(|p| p.name.clone()).collect();
        }
        let best = pkgs
            .iter()
            .filter(|p| {
                let d = p.dir.to_string_lossy();
                !d.is_empty() && (f.as_str() == d || f.starts_with(&format!("{d}/")))
            })
            .max_by_key(|p| p.dir.as_os_str().len());
        if let Some(p) = best {
            out.insert(p.name.clone());
        }
    }
    out
}

fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    command_stdout("git", args, root)
}

/// Base ref: --base, TERRANE_CI_BASE, the merge base with `main`, else HEAD.
fn base_ref(root: &Path, opts: &Opts) -> String {
    if let Some(b) = &opts.base {
        return b.clone();
    }
    if let Ok(b) = std::env::var("TERRANE_CI_BASE") {
        return b;
    }
    git(root, &["merge-base", "HEAD", "main"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "HEAD".into())
}

fn changed_files(root: &Path, base: &str) -> Result<Vec<String>, String> {
    let mut v: Vec<String> = git(root, &["diff", "--name-only", base])?
        .lines()
        .map(str::to_string)
        .collect();
    v.extend(
        git(root, &["ls-files", "--others", "--exclude-standard"])?
            .lines()
            .map(str::to_string),
    );
    v.sort();
    v.dedup();
    Ok(v)
}

/// Counts the wgpu versions in a Cargo.lock text.
pub fn wgpu_versions_in_lock(lock: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut lines = lock.lines();
    while let Some(l) = lines.next() {
        if l.trim() == "name = \"wgpu\""
            && let Some(v) = lines
                .next()
                .and_then(|v| v.trim().strip_prefix("version = "))
        {
            out.push(v.trim_matches('"').to_string());
        }
    }
    out
}

/// True when a `cargo tree --prefix none` output contains a wgpu crate.
pub fn tree_has_wgpu(tree: &str) -> bool {
    tree.lines().any(|l| {
        let n = l.split_whitespace().next().unwrap_or("");
        n == "wgpu" || n == "wgpu-core" || n == "wgpu-hal"
    })
}

/// The settings every clippy.toml copy shares with the root one (non-comment lines).
pub fn clippy_shared_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Default `CARGO_BUILD_JOBS` of the cargo steps; mirrors tools/agent-env.sh (agents.md
/// section 2: other agents build on the same machine).
const DEFAULT_BUILD_JOBS: &str = "3";
/// Default `TERRANE_LOCK_WAIT`, seconds to wait for the app or gpu target lock; mirrors
/// tools/agent-env.sh.
const DEFAULT_LOCK_WAIT_S: &str = "3600";
/// Default `LP_NUM_THREADS` (lavapipe threads) of the app and gpu steps; mirrors
/// tools/agent-env.sh.
const DEFAULT_LP_THREADS: &str = "2";
/// The directories where [`lavapipe_icd`] looks for the lavapipe Vulkan driver manifest when
/// `TERRANE_ICD_DIRS` is unset; mirrors tools/lavapipe-icd.sh.
const ICD_DIRS: [&str; 2] = ["/usr/share/vulkan/icd.d", "/etc/vulkan/icd.d"];

/// The lavapipe Vulkan driver manifest (ICD file), used when `VK_ICD_FILENAMES` is unset; the
/// same search as tools/lavapipe-icd.sh. Distributions use different names: `lvp_icd.json`
/// (Debian, Ubuntu) and `lvp_icd.<arch>.json` (Fedora, Bazzite). In each directory of `dirs`, it
/// looks first for `lvp_icd.json`, then `lvp_icd.<arch>.json`; then for any `lvp_icd*.json`.
/// `None` when lavapipe is not installed.
pub fn lavapipe_icd(dirs: &[PathBuf], arch: &str) -> Option<PathBuf> {
    let names = ["lvp_icd.json".to_string(), format!("lvp_icd.{arch}.json")];
    let exact = dirs
        .iter()
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file());
    exact.or_else(|| dirs.iter().find_map(|dir| any_lavapipe_icd_in(dir)))
}

/// The first `lvp_icd*.json` file in `dir` (by name), or `None`.
fn any_lavapipe_icd_in(dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("lvp_icd") && name.ends_with(".json") && path.is_file()
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// [`lavapipe_icd`] in `TERRANE_ICD_DIRS` (space-separated) or else in [`ICD_DIRS`], for the
/// architecture of this build.
fn lavapipe_icd_here() -> Option<PathBuf> {
    let dirs: Vec<PathBuf> = match std::env::var("TERRANE_ICD_DIRS") {
        Ok(list) => list.split_whitespace().map(PathBuf::from).collect(),
        Err(_) => ICD_DIRS.iter().map(PathBuf::from).collect(),
    };
    lavapipe_icd(&dirs, std::env::consts::ARCH)
}

impl Kind {
    /// The suffix of the target directory `target-<name>/` and its lock `target-<name>.lock`;
    /// `None` for headless crates (the caller's target directory, cargo's own lock).
    fn target_dir_name(self) -> Option<&'static str> {
        match self {
            Kind::Headless => None,
            Kind::App => Some("app"),
            Kind::Gpu => Some("gpu"),
        }
    }
}

/// The result of one CI step, for the summary.
struct StepResult {
    name: String,
    result: Result<(), String>,
    secs: f64,
}

struct Ctx<'a> {
    root: &'a Path,
    opts: &'a Opts,
    log: Vec<StepResult>,
    /// Quick tier: `TERRANE_GPU_KERNELS` of the GPU steps (comma-separated type ids).
    gpu_kernels: Option<String>,
}

impl Ctx<'_> {
    fn step(&mut self, name: &str, f: impl FnOnce(&mut Self) -> Result<(), String>) {
        println!("\n=== ci: {name}");
        let t = Instant::now();
        let result = f(self);
        let secs = t.elapsed().as_secs_f64();
        match &result {
            Ok(()) => println!("=== ci: {name}: ok ({secs:.1} s)"),
            Err(e) => println!("=== ci: {name}: FAILED ({secs:.1} s): {e}"),
        }
        self.log.push(StepResult {
            name: name.to_string(),
            result,
            secs,
        });
    }

    fn target_env(&self, kind: Kind, cmd: &mut Command) {
        match kind.target_dir_name() {
            None => {
                if std::env::var_os("CARGO_TARGET_DIR").is_none() {
                    cmd.env("CARGO_TARGET_DIR", self.root.join("target"));
                }
            }
            Some(dir) => {
                cmd.env("CARGO_TARGET_DIR", self.root.join(format!("target-{dir}")));
                // terrane-testkit-gpu's placement test enforces target-gpu/ only when asked.
                cmd.env("TERRANE_CHECK_PLACEMENT", "1");
                cmd.env(
                    "LP_NUM_THREADS",
                    std::env::var("LP_NUM_THREADS").unwrap_or_else(|_| DEFAULT_LP_THREADS.into()),
                );
                if std::env::var_os("VK_ICD_FILENAMES").is_none()
                    && let Some(icd) = lavapipe_icd_here()
                {
                    cmd.env("VK_ICD_FILENAMES", icd);
                }
            }
        }
        if std::env::var_os("CARGO_BUILD_JOBS").is_none() {
            cmd.env("CARGO_BUILD_JOBS", DEFAULT_BUILD_JOBS);
        }
        for (k, v) in step_env(self.opts, kind, self.gpu_kernels.as_deref()) {
            match v {
                Some(v) => cmd.env(k, v),
                None => cmd.env_remove(k),
            };
        }
    }

    /// Runs cargo with `args` for the given target kind (under its lock for app and gpu).
    fn cargo(&self, kind: Kind, args: &[String]) -> Result<(), String> {
        let mut cmd = match kind.target_dir_name() {
            None => Command::new("cargo"),
            Some(dir) => {
                let mut c = Command::new("flock");
                c.arg("-w").arg(
                    std::env::var("TERRANE_LOCK_WAIT")
                        .unwrap_or_else(|_| DEFAULT_LOCK_WAIT_S.into()),
                );
                c.arg(self.root.join(format!("target-{dir}.lock")))
                    .arg("cargo");
                c
            }
        };
        cmd.args(args).current_dir(self.root);
        self.target_env(kind, &mut cmd);
        let env: Vec<String> = step_env(self.opts, kind, self.gpu_kernels.as_deref())
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| format!("{k}={v}")))
            .collect();
        println!("$ [{kind:?}] {} cargo {}", env.join(" "), args.join(" "));
        if self.opts.dry_run {
            return Ok(());
        }
        let st = cmd.status().map_err(|e| format!("cargo: {e}"))?;
        if st.success() {
            Ok(())
        } else {
            Err(format!(
                "cargo {} exited with {st}",
                args.first().map(String::as_str).unwrap_or("")
            ))
        }
    }

    fn cargo_out(&self, args: &[&str]) -> Result<String, String> {
        command_stdout("cargo", args, self.root)
    }

    /// `--release` in the full tier, else nothing.
    fn release_args(&self) -> Vec<String> {
        if self.opts.full {
            strings(&["--release"])
        } else {
            Vec::new()
        }
    }
}

/// Runs `program args` in `root` and returns its stdout; the error names the program, the
/// arguments and the trimmed stderr.
fn command_stdout(program: &str, args: &[&str], root: &Path) -> Result<String, String> {
    let o = Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("{program}: {e}"))?;
    if !o.status.success() {
        return Err(format!(
            "{program} {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&o.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

/// Runs the CI tier chosen by `opts`.
pub fn run(root: &Path, opts: &Opts) -> Result<(), String> {
    let t0 = Instant::now();
    let pkgs = packages(root)?;
    let mut cx = Ctx {
        root,
        opts,
        log: Vec::new(),
        gpu_kernels: None,
    };
    println!(
        "ci: {} tier, {} workspace crates",
        tier_name(opts),
        pkgs.len()
    );

    cx.step("fmt", check_fmt);
    cx.step("names (deny-list)", check_names);
    cx.step("clippy config copies", check_clippy_copies);
    cx.step("one wgpu", check_one_wgpu);
    cx.step(
        "no wgpu in core, light, gpu-kernels, color, packs, cli --no-default-features",
        |c| check_wgpu_free(c, &pkgs),
    );

    let selected = select_crates(&mut cx, &pkgs)?;
    lint_and_test_groups(&mut cx, &selected);

    // The trial pack's GPU kernels (rule 12 on the device) build only with its feature
    // `gpu-tests`, so neither the headless group nor `cargo test --workspace` runs them.
    if runs_trial_gpu_kernels(&selected) {
        feature_steps(
            &mut cx,
            ["clippy trial GPU kernels", "test trial GPU kernels"],
            &[
                "--offline",
                "-p",
                "terrane-pack-trial",
                "--features",
                "gpu-tests",
                "--test",
                "gpu_kernels",
            ],
            &[],
            &[],
        );
    }

    // The CLI end to end with the trial nodes (feature `trial-nodes`; default features keep
    // `gpu`, so the strict software-GPU run is part of it).
    if runs_cli_binary_tests(&selected) {
        feature_steps(
            &mut cx,
            [
                "clippy CLI with trial nodes",
                "test CLI binary (tests/cli.rs)",
            ],
            &[
                "--offline",
                "-p",
                "terrane-cli",
                "--features",
                "trial-nodes",
            ],
            &["--all-targets"],
            &["--test", "cli"],
        );
    }

    cx.step(
        "examples smoke (terrane examples render, every node type)",
        examples_smoke,
    );

    let tsan_line = opts.tsan.then(|| run_tsan(root, opts));
    print_summary(opts, t0, &cx.log, tsan_line.as_deref())
}

fn check_fmt(c: &mut Ctx) -> Result<(), String> {
    c.cargo(Kind::Headless, &strings(&["fmt", "--all", "--", "--check"]))
}

fn check_names(c: &mut Ctx) -> Result<(), String> {
    let n = names::report(c.root)?;
    if n == 0 {
        Ok(())
    } else {
        Err(format!("{n} deny-listed name(s)"))
    }
}

/// The clippy.toml copies of the restricted crates are identical and hold the root settings
/// and the determinism rules (plan 2.9).
fn check_clippy_copies(c: &mut Ctx) -> Result<(), String> {
    let base = std::fs::read_to_string(c.root.join("clippy.toml"))
        .map_err(|e| format!("clippy.toml: {e}"))?;
    let shared = clippy_shared_lines(&base);
    let mut first: Option<(&str, String)> = None;
    for p in [
        "crates/terrane-core/clippy.toml",
        "crates/terrane-light/clippy.toml",
        "crates/packs/clippy.toml",
        "crates/terrane-climate/clippy.toml",
        "crates/terrane-nodes-climate/clippy.toml",
    ] {
        let t = std::fs::read_to_string(c.root.join(p)).map_err(|e| format!("{p}: {e}"))?;
        // The determinism rules are the same in every restricted crate (plan 2.9).
        match &first {
            None => first = Some((p, t.clone())),
            Some((q, u)) if clippy_shared_lines(u) != clippy_shared_lines(&t) => {
                return Err(format!("{p} differs from {q}; keep the copies identical"));
            }
            Some(_) => {}
        }
        let lines = clippy_shared_lines(&t);
        if let Some(m) = shared.iter().find(|l| !lines.contains(l)) {
            return Err(format!("{p} lacks the root setting `{m}`"));
        }
        if !t.contains("disallowed-methods") {
            return Err(format!("{p} lacks the determinism rules"));
        }
    }
    Ok(())
}

/// One wgpu version in Cargo.lock and no duplicate wgpu crate in `cargo tree -d`.
fn check_one_wgpu(c: &mut Ctx) -> Result<(), String> {
    let lock = std::fs::read_to_string(c.root.join("Cargo.lock"))
        .map_err(|e| format!("Cargo.lock: {e}"))?;
    let v = wgpu_versions_in_lock(&lock);
    if v.len() != 1 {
        return Err(format!("Cargo.lock has {} wgpu versions: {v:?}", v.len()));
    }
    let d = c.cargo_out(&[
        "tree",
        "--workspace",
        "-d",
        "--depth",
        "0",
        "--prefix",
        "none",
        "--offline",
        "-e",
        "normal,build,dev",
    ])?;
    if tree_has_wgpu(&d) {
        return Err("cargo tree -d lists a wgpu crate twice".into());
    }
    println!("wgpu {}", v[0]);
    Ok(())
}

/// No wgpu in the normal dependency tree of the [`must_be_wgpu_free`] crates and of the CLI
/// without default features.
fn check_wgpu_free(c: &mut Ctx, pkgs: &[Package]) -> Result<(), String> {
    let mut bad = Vec::new();
    for p in pkgs.iter().filter(|p| must_be_wgpu_free(&p.name)) {
        let t = c.cargo_out(&[
            "tree",
            "-e",
            "normal",
            "--prefix",
            "none",
            "--offline",
            "-p",
            &p.name,
        ])?;
        if tree_has_wgpu(&t) {
            bad.push(p.name.clone());
        }
    }
    if pkgs.iter().any(|p| p.name == "terrane-cli") {
        let t = c.cargo_out(&[
            "tree",
            "-e",
            "normal",
            "--prefix",
            "none",
            "--offline",
            "-p",
            "terrane-cli",
            "--no-default-features",
        ])?;
        if tree_has_wgpu(&t) {
            bad.push("terrane-cli --no-default-features".into());
        }
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("wgpu found under: {}", bad.join(", ")))
    }
}

/// The crates to lint and test: all of them with `--full` or `--all`, else the crates changed
/// against the base ref. In the quick tier this also sets the rule-12 kernel selection.
fn select_crates(cx: &mut Ctx, pkgs: &[Package]) -> Result<BTreeSet<String>, String> {
    if cx.opts.full || cx.opts.all {
        return Ok(pkgs.iter().map(|p| p.name.clone()).collect());
    }
    let root = cx.root;
    let base = base_ref(root, cx.opts);
    let files = changed_files(root, &base)?;
    let changed = changed_packages(&files, pkgs);
    println!(
        "\nci: base {base}: {} changed file(s), crates: {}",
        files.len(),
        if changed.is_empty() {
            "none".to_string()
        } else {
            changed.iter().cloned().collect::<Vec<_>>().join(" ")
        }
    );
    if let Some(k) =
        gpu_kernel_selection(&files, pkgs, |f| std::fs::read_to_string(root.join(f)).ok())
    {
        let k = k.into_iter().collect::<Vec<_>>().join(",");
        println!("ci: rule 12 only for the changed kernels: {GPU_KERNELS_ENV}={k}");
        cx.gpu_kernels = Some(k);
    }
    Ok(changed)
}

/// One clippy step and one test step per target kind, for the selected crates of that kind.
fn lint_and_test_groups(cx: &mut Ctx, selected: &BTreeSet<String>) {
    for kind in [Kind::Headless, Kind::App, Kind::Gpu] {
        let group: Vec<&String> = selected.iter().filter(|n| kind_of(n) == kind).collect();
        if group.is_empty() {
            continue;
        }
        let mut sel = Vec::new();
        for n in &group {
            sel.push("-p".to_string());
            sel.push((*n).clone());
        }
        let release = cx.release_args();
        let mut clippy = strings(&["clippy", "--all-targets", "--offline"]);
        clippy.extend(release.iter().cloned());
        clippy.extend(sel.iter().cloned());
        clippy.extend(strings(&["--", "-D", "warnings"]));
        cx.step(&format!("clippy {kind:?}"), |c| c.cargo(kind, &clippy));
        let test = test_args(kind, &release, &sel);
        cx.step(&format!("test {kind:?}"), |c| c.cargo(kind, &test));
    }
}

/// A clippy step and a test step on the GPU target with a feature set the plain groups do not
/// build: `cargo clippy [--release] <base> <clippy_extra> -- -D warnings` and
/// `cargo test [--release] <base> <test_extra> -- --test-threads=1`.
fn feature_steps(
    cx: &mut Ctx,
    [clippy_label, test_label]: [&str; 2],
    base: &[&str],
    clippy_extra: &[&str],
    test_extra: &[&str],
) {
    let release = cx.release_args();
    let mut clippy = strings(&["clippy"]);
    clippy.extend(release.iter().cloned());
    clippy.extend(strings(base));
    clippy.extend(strings(clippy_extra));
    clippy.extend(strings(&["--", "-D", "warnings"]));
    cx.step(clippy_label, |c| c.cargo(Kind::Gpu, &clippy));
    let mut test = strings(&["test"]);
    test.extend(release);
    test.extend(strings(base));
    test.extend(strings(test_extra));
    test.extend(strings(&["--", "--test-threads=1"]));
    cx.step(test_label, |c| c.cargo(Kind::Gpu, &test));
}

/// Pixels across of the examples smoke step: small, so all node examples run in about a minute.
pub const EXAMPLES_SMOKE_RES: &str = "128";

/// The `cargo` arguments of the examples smoke step (HL24): the CLI without GPU support renders
/// the example project of every node type (`assets/examples`) into `out`.
pub fn examples_smoke_args(release: &[String], out: &Path) -> Vec<String> {
    let mut args = strings(&["run", "--offline"]);
    args.extend(release.iter().cloned());
    args.extend(strings(&[
        "-p",
        "terrane-cli",
        "--no-default-features",
        "--",
        "examples",
        "render",
    ]));
    args.extend(strings(&["--res", EXAMPLES_SMOKE_RES, "--out"]));
    args.push(out.display().to_string());
    args
}

/// Runs every node example once (HL24): a node that fails or panics on its example fails CI.
/// The pictures go to a scratch folder; the docs pictures are written by hand
/// (`terrane examples render`).
fn examples_smoke(c: &mut Ctx) -> Result<(), String> {
    let out = std::env::temp_dir().join("terrane-ci-examples");
    let args = examples_smoke_args(&c.release_args(), &out);
    c.cargo(Kind::Headless, &args)
}

/// ThreadSanitizer (xtask/src/tsan.rs): reports only; never gates. Returns its summary line.
fn run_tsan(root: &Path, opts: &Opts) -> String {
    println!("\n=== ci: tsan (reports, does not gate)");
    let l = crate::tsan::run(root, opts.dry_run);
    println!("{l}");
    l
}

/// Prints one line per step (and the tsan line); fails when a step failed.
fn print_summary(
    opts: &Opts,
    t0: Instant,
    log: &[StepResult],
    tsan_line: Option<&str>,
) -> Result<(), String> {
    println!(
        "\n=== ci summary ({} tier, {:.0} s)",
        tier_name(opts),
        t0.elapsed().as_secs_f64()
    );
    let mut failed = 0;
    for StepResult { name, result, secs } in log {
        println!(
            "{:<6} {name} ({secs:.1} s)",
            if result.is_ok() { "ok" } else { "FAILED" }
        );
        if result.is_err() {
            failed += 1;
        }
    }
    if let Some(l) = tsan_line {
        println!("info   {l}");
    }
    if failed == 0 {
        Ok(())
    } else {
        Err(format!("{failed} CI step(s) failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lavapipe_icd_under_the_debian_and_the_fedora_name() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let dirs = [a.path().to_path_buf(), b.path().to_path_buf()];
        assert_eq!(lavapipe_icd(&dirs, "x86_64"), None);
        // Fedora, Bazzite: lvp_icd.<arch>.json.
        let fedora = b.path().join("lvp_icd.x86_64.json");
        std::fs::write(&fedora, "{}").unwrap();
        assert_eq!(lavapipe_icd(&dirs, "x86_64"), Some(fedora.clone()));
        // An other architecture still finds the file by the lvp_icd*.json search.
        assert_eq!(lavapipe_icd(&dirs, "aarch64"), Some(fedora));
        // Debian, Ubuntu: lvp_icd.json; an exact name comes before the lvp_icd*.json search.
        let debian = b.path().join("lvp_icd.json");
        std::fs::write(&debian, "{}").unwrap();
        std::fs::write(a.path().join("lvp_icd.i686.json"), "{}").unwrap();
        assert_eq!(lavapipe_icd(&dirs, "x86_64"), Some(debian));
    }

    fn pk(name: &str, dir: &str) -> Package {
        Package {
            name: name.into(),
            dir: PathBuf::from(dir),
        }
    }

    #[test]
    fn examples_smoke_runs_every_example_with_the_cli_without_gpu() {
        let args = examples_smoke_args(&strings(&["--release"]), Path::new("/tmp/x"));
        assert_eq!(
            args.join(" "),
            "run --offline --release -p terrane-cli --no-default-features -- examples render \
             --res 128 --out /tmp/x"
        );
        // no --only: every example runs
        assert!(!args.iter().any(|a| a == "--only"));
    }

    #[test]
    fn parse_options() {
        let o = Opts::parse(&strings(&[
            "--full",
            "--tsan",
            "--base",
            "main",
            "--dry-run",
        ]))
        .expect("parse");
        assert_eq!(
            o,
            Opts {
                full: true,
                tsan: true,
                all: false,
                dry_run: true,
                base: Some("main".into())
            }
        );
        assert!(Opts::parse(&strings(&["--base"])).is_err());
        assert!(Opts::parse(&strings(&["--nope"])).is_err());
        assert_eq!(Opts::parse(&[]).expect("empty"), Opts::default());
    }

    #[test]
    fn trial_gpu_kernels_run_for_the_gpu_path_crates() {
        let set = |v: &[&str]| v.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
        assert!(runs_trial_gpu_kernels(&set(&["terrane-pack-trial"])));
        assert!(runs_trial_gpu_kernels(&set(&[
            "terrane-color",
            "terrane-gpu"
        ])));
        assert!(runs_trial_gpu_kernels(&set(&["terrane-testkit-gpu"])));
        assert!(runs_trial_gpu_kernels(&set(&["terrane-core"])));
        assert!(!runs_trial_gpu_kernels(&set(&[
            "terrane-color",
            "terrane-view"
        ])));
        assert!(!runs_trial_gpu_kernels(&set(&[])));
    }

    #[test]
    fn cli_binary_tests_run_when_the_cli_is_selected() {
        let set = |v: &[&str]| v.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
        assert!(runs_cli_binary_tests(&set(&["terrane-cli"])));
        assert!(runs_cli_binary_tests(&set(&[
            "terrane-core",
            "terrane-cli"
        ])));
        assert!(!runs_cli_binary_tests(&set(&[
            "terrane-gpu",
            "terrane-pack-trial"
        ])));
        assert!(!runs_cli_binary_tests(&set(&[])));
    }

    #[test]
    fn test_steps_run_every_crate_after_a_failure() {
        let sel = strings(&["-p", "a", "-p", "b"]);
        let h = test_args(Kind::Headless, &[], &sel);
        assert_eq!(
            h,
            strings(&["test", "--offline", "--no-fail-fast", "-p", "a", "-p", "b"])
        );
        let g = test_args(Kind::Gpu, &strings(&["--release"]), &sel);
        assert_eq!(
            &g[..4],
            &strings(&["test", "--offline", "--no-fail-fast", "--release"])[..]
        );
        assert_eq!(&g[g.len() - 2..], &strings(&["--", "--test-threads=1"])[..]);
    }

    #[test]
    fn tier_and_kernel_env_of_the_steps() {
        let quick = Opts::default();
        let full = Opts {
            full: true,
            ..Opts::default()
        };
        let all = Opts {
            all: true,
            ..Opts::default()
        };
        let parsed = Opts::parse(&strings(&["--full"])).expect("parse");
        assert_eq!(tier_name(&parsed), "full");
        assert_eq!(tier_name(&quick), "quick");
        let get = |v: &[(&'static str, Option<String>)], k: &str| {
            v.iter().find(|(n, _)| *n == k).map(|(_, x)| x.clone())
        };
        // --full: every step, the GPU ones included, runs the full tier, all kernels
        for kind in [Kind::Headless, Kind::App, Kind::Gpu] {
            let e = step_env(&full, kind, Some("trial.noise"));
            assert_eq!(get(&e, TIER_ENV), Some(Some("full".into())), "{kind:?}");
        }
        // every step, in every tier: a skipped rule-6 file-write check fails
        for o in [&quick, &full, &all] {
            for kind in [Kind::Headless, Kind::App, Kind::Gpu] {
                let e = step_env(o, kind, None);
                assert_eq!(get(&e, RULE6_FILES_ENV), Some(Some("require".into())));
            }
        }
        assert_eq!(
            get(
                &step_env(&full, Kind::Gpu, Some("trial.noise")),
                GPU_KERNELS_ENV
            ),
            Some(None)
        );
        // quick: the selection goes to the GPU steps only
        let e = step_env(&quick, Kind::Gpu, Some("trial.noise"));
        assert_eq!(get(&e, TIER_ENV), Some(Some("quick".into())));
        assert_eq!(get(&e, GPU_KERNELS_ENV), Some(Some("trial.noise".into())));
        assert_eq!(
            get(&step_env(&quick, Kind::Gpu, None), GPU_KERNELS_ENV),
            Some(None)
        );
        assert_eq!(
            get(
                &step_env(&quick, Kind::Headless, Some("x.y")),
                GPU_KERNELS_ENV
            ),
            None
        );
        // --all: all kernels
        assert_eq!(
            get(
                &step_env(&all, Kind::Gpu, Some("trial.noise")),
                GPU_KERNELS_ENV
            ),
            Some(None)
        );
    }

    #[test]
    fn kernel_files_and_their_type_ids() {
        assert!(is_kernel_file("crates/terrane-gpu-kernels/src/noise.rs"));
        assert!(is_kernel_file(
            "crates/terrane-gpu-kernels/src/sun_shadow.rs"
        ));
        assert!(!is_kernel_file("crates/terrane-gpu-kernels/src/lib.rs"));
        assert!(!is_kernel_file(
            "crates/terrane-gpu-kernels/src/wgsl/noise.wgsl"
        ));
        assert!(!is_kernel_file("crates/terrane-gpu-kernels/Cargo.toml"));
        assert!(is_kernel_file("crates/packs/terrane-pack-trial/src/gpu.rs"));
        assert!(!is_kernel_file(
            "crates/packs/terrane-pack-trial/src/noise.rs"
        ));
        assert!(!is_kernel_file(
            "crates/packs/terrane-pack-trial/tests/gpu_kernels.rs"
        ));
        let src = "const A: GpuKernelSpec = GpuKernelSpec {\n    ..GpuKernelSpec::new(\"trial.noise\", 1, 1)\n};\n\
                   const B: GpuKernelSpec = GpuKernelSpec::new(\n    \"trial.blur\",\n 1, 1);\n\
                   GpuKernelSpec::new(TYPE_ID, 1, 1); GpuKernelSpec::new(\"\", 1, 1)";
        assert_eq!(
            kernel_ids_in_source(src).into_iter().collect::<Vec<_>>(),
            strings(&["trial.blur", "trial.noise"])
        );
        assert!(kernel_ids_in_source("pub(crate) fn attach(_reg: &mut GpuRegistry) {}").is_empty());
    }

    #[test]
    fn changed_kernel_files_map_to_their_type_ids() {
        let p = vec![
            pk("terrane-core", "crates/terrane-core"),
            pk("terrane-gpu-kernels", "crates/terrane-gpu-kernels"),
            pk("terrane-pack-trial", "crates/packs/terrane-pack-trial"),
            pk("terrane-view", "crates/terrane-view"),
            pk("xtask", "xtask"),
        ];
        let read = |f: &str| -> Option<String> {
            match f {
                "crates/packs/terrane-pack-trial/src/gpu.rs" => Some(
                    "..GpuKernelSpec::new(\"trial.noise\", 1, 1)\n..GpuKernelSpec::new(\"trial.blur\", 1, 1)".into(),
                ),
                "crates/terrane-gpu-kernels/src/noise.rs" => {
                    Some("GpuKernelSpec::new(\"basic.noise\", 2, 1)".into())
                }
                "crates/terrane-gpu-kernels/src/snow.rs" => Some("fn attach() {}".into()),
                _ => None,
            }
        };
        let sel = |f: &[&str]| {
            gpu_kernel_selection(&strings(f), &p, read).map(|v| v.into_iter().collect::<Vec<_>>())
        };
        // kernel files only (docs, xtask and app crates do not count)
        assert_eq!(
            sel(&[
                "crates/packs/terrane-pack-trial/src/gpu.rs",
                "docs/PLAN.md",
                "xtask/src/ci.rs",
                "crates/terrane-view/src/lib.rs",
            ]),
            Some(strings(&["trial.blur", "trial.noise"]))
        );
        assert_eq!(
            sel(&[
                "crates/terrane-gpu-kernels/src/noise.rs",
                "crates/terrane-gpu-kernels/src/snow.rs",
            ]),
            Some(strings(&["basic.noise"]))
        );
        // a stub, a deleted kernel file, or no change: no selection (all kernels)
        assert_eq!(sel(&["crates/terrane-gpu-kernels/src/snow.rs"]), None);
        assert_eq!(sel(&["crates/terrane-gpu-kernels/src/gone.rs"]), None);
        assert_eq!(sel(&[]), None);
        // anything else on the GPU path: all kernels
        for other in [
            "crates/terrane-core/src/gpu/types.rs",
            "crates/terrane-gpu-kernels/src/lib.rs",
            "crates/packs/terrane-pack-trial/src/noise.rs",
            "crates/packs/terrane-pack-trial/tests/gpu_kernels.rs",
            "Cargo.lock",
        ] {
            assert_eq!(
                sel(&["crates/packs/terrane-pack-trial/src/gpu.rs", other]),
                None,
                "{other}"
            );
        }
    }

    #[test]
    fn kinds() {
        assert_eq!(kind_of("terrane-core"), Kind::Headless);
        assert_eq!(kind_of("terrane-pack-basic"), Kind::Headless);
        assert_eq!(kind_of("terrane-view"), Kind::App);
        assert_eq!(kind_of("terrane-gpu-kernels"), Kind::Gpu);
        assert!(must_be_wgpu_free("terrane-pack-trial"));
        assert!(must_be_wgpu_free("terrane-gpu-kernels"));
        assert!(!must_be_wgpu_free("terrane-gpu"));
        // The climate kernel and its pack (N21a, N21b, M5) are wgpu-free like the packs.
        assert!(must_be_wgpu_free("terrane-climate"));
        assert!(must_be_wgpu_free("terrane-nodes-climate"));
    }

    #[test]
    fn changed_files_map_to_crates() {
        let p = vec![
            pk("terrane-core", "crates/terrane-core"),
            pk("terrane-pack-basic", "crates/packs/terrane-pack-basic"),
            pk("xtask", "xtask"),
        ];
        let c = changed_packages(
            &strings(&[
                "crates/terrane-core/src/lib.rs",
                "docs/PLAN.md",
                "xtask/src/ci.rs",
            ]),
            &p,
        );
        assert_eq!(
            c.into_iter().collect::<Vec<_>>(),
            strings(&["terrane-core", "xtask"])
        );
        let c = changed_packages(&strings(&["crates/terrane-core-extra/x.rs"]), &p);
        assert!(c.is_empty());
        let c = changed_packages(&strings(&["Cargo.lock"]), &p);
        assert_eq!(c.len(), 3);
        let c = changed_packages(&strings(&["crates/packs/clippy.toml"]), &p);
        assert_eq!(c.len(), 3);
    }

    #[test]
    fn wgpu_lock_and_tree_checks() {
        let lock = "[[package]]\nname = \"wgpu\"\nversion = \"30.0.2\"\n\n[[package]]\nname = \"wgpu-core\"\nversion = \"30.0.2\"\n";
        assert_eq!(wgpu_versions_in_lock(lock), strings(&["30.0.2"]));
        let two = format!("{lock}[[package]]\nname = \"wgpu\"\nversion = \"31.0.1\"\n");
        assert_eq!(wgpu_versions_in_lock(&two).len(), 2);
        assert!(tree_has_wgpu("terrane-gpu v0.1.0\nwgpu v30.0.2\n"));
        assert!(tree_has_wgpu("wgpu-hal v30.0.2 (*)\n"));
        assert!(!tree_has_wgpu("terrane-core v0.1.0\nwgpu-types-like v1\n"));
    }

    #[test]
    fn clippy_shared() {
        assert_eq!(
            clippy_shared_lines("# c\n\na = 1\n  b = 2\n"),
            strings(&["a = 1", "b = 2"])
        );
    }
}
