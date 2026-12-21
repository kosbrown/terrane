//! `cargo xtask ci --tsan`: ThreadSanitizer run of the terrane-core tests and the device-free unit
//! tests of terrane-gpu (plan 2.9: "a nightly job on the core tests that reports and does not
//! gate"; M0 close, m0-report section 7 item 7).
//!
//! The run uses `rustup run nightly cargo test -Zbuild-std --target x86_64-unknown-linux-gnu`
//! with `RUSTFLAGS=-Zsanitizer=thread` (std is rebuilt with the sanitizer, so its own atomics
//! and locks are seen), in its own target directory `target/tsan/` under the shared target root
//! (docs/dev/agents.md section 4). TSan writes every report to `target/tsan/reports/tsan.<pid>`
//! (`log_path`), child processes of the tests included, and the step ends with one summary line:
//! `tsan: N report(s), M suppressed ...`. Suppressions: `tools/tsan/suppressions.txt`; every entry
//! needs a comment line right above it that says why it is safe ([`check_suppressions`]).
//!
//! Left out on purpose (each with its reason, printed by the step):
//! - [`EXCLUDED_TARGETS`]: test targets TSan cannot check.
//! - [`SKIPPED_TESTS`]: tests whose assertion TSan's runtime itself breaks.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

/// The target triple (`-Zbuild-std` needs an explicit one).
pub const TRIPLE: &str = "x86_64-unknown-linux-gnu";
/// Target directory of the run, relative to the workspace root.
pub const TARGET_DIR: &str = "target/tsan";
/// Report directory (`log_path`), relative to the workspace root.
pub const REPORT_DIR: &str = "target/tsan/reports";
/// The suppression file, relative to the workspace root.
pub const SUPPRESSIONS: &str = "tools/tsan/suppressions.txt";

/// Test targets left out: (package, test target, reason).
pub const EXCLUDED_TARGETS: &[(&str, &str, &str)] = &[(
    "terrane-core",
    "sched_loom",
    "loom runs its model threads as coroutines on one OS thread and checks the interleavings \
     itself, so TSan sees no concurrency there; its exhaustive search did not finish in 5 min \
     under TSan (12 s without)",
)];

/// Tests skipped by name: (package, test name, reason).
pub const SKIPPED_TESTS: &[(&str, &str, &str)] = &[(
    "terrane-core",
    "only_named_threads_exist",
    "asserts the exact thread list of the process; TSan's runtime adds its own background \
     thread, so it fails under TSan whatever the code does (it runs in every normal CI tier)",
)];

/// One cargo invocation of the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub package: String,
    /// Target selection (`--lib`, `--test <name>` ...).
    pub targets: Vec<String>,
    /// Test names to skip (`-- --skip <name>`).
    pub skips: Vec<String>,
}

/// The test targets of a crate: `--lib` and one `--test <stem>` per `tests/*.rs` file (cargo's
/// auto-discovery), minus [`EXCLUDED_TARGETS`], sorted.
pub fn core_targets(package: &str, tests_dir: &Path) -> Vec<String> {
    let mut stems: Vec<String> = std::fs::read_dir(tests_dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "rs"))
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .collect()
        })
        .unwrap_or_default();
    stems.retain(|s| {
        !EXCLUDED_TARGETS
            .iter()
            .any(|(p, t, _)| *p == package && t == s)
    });
    stems.sort();
    let mut v = vec!["--lib".to_string()];
    for s in stems {
        v.push("--test".into());
        v.push(s);
    }
    v
}

/// The runs: every terrane-core test target but the excluded ones, and the unit tests of
/// terrane-gpu (`--lib`: they open no device; its `tests/` need lavapipe, whose LLVM threads are
/// not instrumented and would only give false reports).
pub fn runs(root: &Path) -> Vec<Run> {
    let skips = |pkg: &str| {
        SKIPPED_TESTS
            .iter()
            .filter(|(p, _, _)| *p == pkg)
            .map(|(_, t, _)| t.to_string())
            .collect::<Vec<_>>()
    };
    vec![
        Run {
            package: "terrane-core".into(),
            targets: core_targets("terrane-core", &root.join("crates/terrane-core/tests")),
            skips: skips("terrane-core"),
        },
        Run {
            package: "terrane-gpu".into(),
            targets: vec!["--lib".into()],
            skips: skips("terrane-gpu"),
        },
    ]
}

/// The `rustup` arguments of one run.
pub fn cargo_args(run: &Run) -> Vec<String> {
    let mut v: Vec<String> = [
        "run",
        "nightly",
        "cargo",
        "test",
        "--offline",
        "-Zbuild-std",
        "--target",
        TRIPLE,
        "--no-fail-fast",
        "-p",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.push(run.package.clone());
    v.extend(run.targets.iter().cloned());
    if !run.skips.is_empty() {
        v.push("--".into());
        for s in &run.skips {
            v.push("--skip".into());
            v.push(s.clone());
        }
    }
    v
}

/// `TSAN_OPTIONS`: keep going after a report, never change a test's exit status (reports are
/// counted from the log files, test failures stay test failures), list matched suppressions.
pub fn tsan_options(suppressions: &Path, report_dir: &Path) -> String {
    format!(
        "halt_on_error=0 exitcode=0 print_suppressions=1 second_deadlock_stack=1 \
         suppressions={} log_path={}",
        suppressions.display(),
        report_dir.join("tsan").display()
    )
}

/// Variables the run sets.
pub fn run_env(root: &Path) -> Vec<(String, String)> {
    let jobs = std::env::var("CARGO_BUILD_JOBS").unwrap_or_else(|_| "3".into());
    vec![
        ("RUSTFLAGS".into(), "-Zsanitizer=thread".into()),
        ("RUSTDOCFLAGS".into(), "-Zsanitizer=thread".into()),
        (
            "CARGO_TARGET_DIR".into(),
            root.join(TARGET_DIR).display().to_string(),
        ),
        ("CARGO_BUILD_JOBS".into(), jobs),
        (
            "TSAN_OPTIONS".into(),
            tsan_options(&root.join(SUPPRESSIONS), &root.join(REPORT_DIR)),
        ),
    ]
}

/// Variables removed: they would override `RUSTFLAGS` or pin the stable toolchain that runs
/// `cargo xtask`.
pub const ENV_REMOVED: &[&str] = &[
    "CARGO_ENCODED_RUSTFLAGS",
    "CARGO_BUILD_RUSTFLAGS",
    "CARGO_ENCODED_RUSTDOCFLAGS",
    "RUSTC",
    "RUSTDOC",
    "RUSTC_WRAPPER",
    "RUSTC_WORKSPACE_WRAPPER",
    "RUSTUP_TOOLCHAIN",
    "CARGO",
];

/// Checks the suppression file: every entry (`<type>:<pattern>`) must have a `#` comment line
/// right above it (the reason it is safe), and the type must be one TSan knows. Returns the
/// number of entries.
pub fn check_suppressions(text: &str) -> Result<usize, String> {
    const TYPES: &[&str] = &[
        "race",
        "race_top",
        "thread",
        "mutex",
        "signal",
        "deadlock",
        "called_from_lib",
    ];
    let mut entries = 0;
    let mut prev_comment = false;
    for (i, raw) in text.lines().enumerate() {
        let l = raw.trim();
        if l.is_empty() {
            prev_comment = false;
            continue;
        }
        if l.starts_with('#') {
            prev_comment = !l.trim_start_matches('#').trim().is_empty();
            continue;
        }
        let Some((ty, pat)) = l.split_once(':') else {
            return Err(format!("line {}: not `<type>:<pattern>`: {l}", i + 1));
        };
        if !TYPES.contains(&ty) || pat.trim().is_empty() {
            return Err(format!("line {}: bad suppression `{l}`", i + 1));
        }
        if !prev_comment {
            return Err(format!(
                "line {}: suppression `{l}` has no comment line above it saying why it is safe",
                i + 1
            ));
        }
        entries += 1;
        prev_comment = false;
    }
    Ok(entries)
}

/// What the TSan logs of a run say.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Tally {
    /// Reports printed (`WARNING: ThreadSanitizer: ...`).
    pub reports: usize,
    /// Reports matched by a suppression (sum of the hit counts after `Matched N suppressions`).
    pub suppressed: usize,
    /// The `SUMMARY:` lines of the reports, first occurrence order, without duplicates.
    pub summaries: Vec<String>,
}

/// Adds one TSan log text to the tally.
pub fn tally_log(t: &mut Tally, text: &str) {
    let mut in_matched = false;
    for l in text.lines() {
        if l.starts_with("WARNING: ThreadSanitizer:") {
            t.reports += 1;
            in_matched = false;
        } else if let Some(s) = l.strip_prefix("SUMMARY: ThreadSanitizer: ") {
            if !t.summaries.iter().any(|x| x == s) {
                t.summaries.push(s.to_string());
            }
        } else if l.starts_with("ThreadSanitizer: Matched ") {
            in_matched = true;
        } else if in_matched {
            // `<hits> <type>:<pattern>`
            match l
                .split_once(' ')
                .and_then(|(n, rest)| Some((n.parse::<usize>().ok()?, rest)))
            {
                Some((n, rest)) if rest.contains(':') => t.suppressed += n,
                _ => in_matched = false,
            }
        }
    }
}

/// Reads every `tsan.<pid>` file of the report directory.
pub fn tally_dir(dir: &Path) -> Tally {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).collect())
        .unwrap_or_default();
    files.sort();
    let mut t = Tally::default();
    for f in files {
        if let Ok(text) = std::fs::read_to_string(&f) {
            tally_log(&mut t, &text);
        }
    }
    t
}

/// The closing line of the step.
pub fn summary_line(t: &Tally, failed_runs: &[String], secs: f64) -> String {
    format!(
        "tsan: {} report(s), {} suppressed, {} unsuppressed; test runs: {}; {:.0} s (reports only, does not gate)",
        t.reports + t.suppressed,
        t.suppressed,
        t.reports,
        if failed_runs.is_empty() {
            "ok".to_string()
        } else {
            format!("FAILED {}", failed_runs.join(", "))
        },
        secs
    )
}

/// Whether the nightly toolchain with rust-src is installed (`Err` says what is missing).
fn nightly_ready() -> Result<(), String> {
    let o = Command::new("rustup")
        .args(["run", "nightly", "rustc", "--print", "sysroot"])
        .env_remove("RUSTUP_TOOLCHAIN")
        .output()
        .map_err(|e| format!("rustup: {e}"))?;
    if !o.status.success() {
        return Err("no nightly toolchain installed (rustup toolchain install nightly --component rust-src)".into());
    }
    let sysroot = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
    if !sysroot.join("lib/rustlib/src/rust/library").is_dir() {
        return Err(
            "nightly has no rust-src (rustup component add rust-src --toolchain nightly)".into(),
        );
    }
    Ok(())
}

/// Runs the step; returns the summary line (also when it could not run). Never fails CI.
pub fn run(root: &Path, dry_run: bool) -> String {
    let t0 = Instant::now();
    print_exclusions();
    let supp = root.join(SUPPRESSIONS);
    let entries = match std::fs::read_to_string(&supp)
        .map_err(|e| format!("{}: {e}", supp.display()))
        .and_then(|t| check_suppressions(&t))
    {
        Ok(n) => n,
        Err(e) => return format!("tsan: not run: suppression file: {e} (does not gate)"),
    };
    println!("tsan: {SUPPRESSIONS}: {entries} suppression(s)");
    if let Err(e) = nightly_ready() {
        return format!("tsan: skipped: {e} (does not gate)");
    }
    let env = run_env(root);
    let report_dir = root.join(REPORT_DIR);
    if !dry_run && let Err(e) = prepare_report_dir(&report_dir) {
        return format!("tsan: not run: {e} (does not gate)");
    }
    let mut failed = Vec::new();
    for r in runs(root) {
        if let Some(why) = run_package(root, &r, &env, dry_run) {
            failed.push(why);
        }
    }
    if dry_run {
        return "tsan: dry run, nothing run (does not gate)".into();
    }
    let t = tally_dir(&report_dir);
    for s in &t.summaries {
        println!("tsan: report: {s}");
    }
    if t.reports > 0 {
        println!("tsan: full reports in {}", report_dir.display());
    }
    summary_line(&t, &failed, t0.elapsed().as_secs_f64())
}

/// One line per test target and test the step leaves out, with the reason.
fn print_exclusions() {
    for (p, t, why) in EXCLUDED_TARGETS {
        println!("tsan: left out: {p} test target `{t}`: {why}");
    }
    for (p, t, why) in SKIPPED_TESTS {
        println!("tsan: skipped: {p} test `{t}`: {why}");
    }
}

/// An empty report directory: fresh logs for this run only.
fn prepare_report_dir(dir: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

/// Prints the command of one run and, unless `dry_run`, runs it. Returns the failure text
/// (`<package> (<status>)`) when the tests failed or could not start.
fn run_package(root: &Path, r: &Run, env: &[(String, String)], dry_run: bool) -> Option<String> {
    let args = cargo_args(r);
    let shown: Vec<String> = env.iter().map(|(k, v)| format!("{k}='{v}'")).collect();
    println!("$ {} rustup {}", shown.join(" "), args.join(" "));
    if dry_run {
        return None;
    }
    let mut cmd = Command::new("rustup");
    cmd.args(&args).current_dir(root);
    for k in ENV_REMOVED {
        cmd.env_remove(k);
    }
    for (k, v) in env {
        cmd.env(k, v);
    }
    match cmd.status() {
        Ok(st) if st.success() => None,
        Ok(st) => Some(format!("{} ({st})", r.package)),
        Err(e) => Some(format!("{} (could not start: {e})", r.package)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape TSan prints (taken from a real run of a planted race, nightly 2026-12-17).
    const LOG: &str = "==================
WARNING: ThreadSanitizer: data race (pid=20577)
  Write of size 8 at 0x5581 by thread T2:
    #0 tsan_demo::other_race src/main.rs:5:28
SUMMARY: ThreadSanitizer: data race src/main.rs:5:28 in tsan_demo::other_race
==================
ThreadSanitizer: reported 1 warnings
ThreadSanitizer: Matched 2 suppressions (pid=20577):
3 race:tsan_demo::racy_write
1 race:std::rt::lang_start
";

    #[test]
    fn tally_counts_reports_and_suppressed_hits() {
        let mut t = Tally::default();
        tally_log(&mut t, LOG);
        assert_eq!(t.reports, 1);
        assert_eq!(t.suppressed, 4);
        assert_eq!(
            t.summaries,
            vec!["data race src/main.rs:5:28 in tsan_demo::other_race".to_string()]
        );
        // A second process with the same report: counted, summary not repeated.
        tally_log(&mut t, LOG);
        assert_eq!((t.reports, t.suppressed, t.summaries.len()), (2, 8, 1));
        let mut empty = Tally::default();
        tally_log(&mut empty, "running 3 tests\ntest a ... ok\n");
        assert_eq!(empty, Tally::default());
    }

    #[test]
    fn tally_dir_reads_every_log_and_survives_a_missing_dir() {
        let d = tempfile::tempdir().expect("tempdir");
        std::fs::write(d.path().join("tsan.1"), LOG).expect("write");
        std::fs::write(d.path().join("tsan.2"), LOG).expect("write");
        let t = tally_dir(d.path());
        assert_eq!((t.reports, t.suppressed), (2, 8));
        assert_eq!(tally_dir(&d.path().join("nope")), Tally::default());
    }

    #[test]
    fn summary_line_says_counts_and_not_gating() {
        let t = Tally {
            reports: 2,
            suppressed: 3,
            summaries: Vec::new(),
        };
        let l = summary_line(&t, &[], 12.3);
        assert_eq!(
            l,
            "tsan: 5 report(s), 3 suppressed, 2 unsuppressed; test runs: ok; 12 s (reports only, does not gate)"
        );
        let l = summary_line(&Tally::default(), &["terrane-core (exit 101)".into()], 1.0);
        assert!(l.contains("0 report(s), 0 suppressed"), "{l}");
        assert!(l.contains("FAILED terrane-core (exit 101)"), "{l}");
    }

    #[test]
    fn suppressions_need_a_reason_each() {
        assert_eq!(check_suppressions("# header\n\n"), Ok(0));
        assert_eq!(
            check_suppressions("# std lazy init: guarded by Once\nrace:std::sync::Once\n"),
            Ok(1)
        );
        assert!(check_suppressions("race:foo\n").is_err());
        assert!(check_suppressions("# why\n\nrace:foo\n").is_err());
        assert!(check_suppressions("# a\nrace:foo\nrace:bar\n").is_err());
        assert!(check_suppressions("# a\nnotatype:foo\n").is_err());
        assert!(check_suppressions("# a\nrace:\n").is_err());
        assert!(check_suppressions("#\nrace:foo\n").is_err());
    }

    #[test]
    fn the_committed_suppression_file_is_valid() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map(PathBuf::from)
            .expect("workspace root");
        let text = std::fs::read_to_string(root.join(SUPPRESSIONS)).expect("suppression file");
        assert!(check_suppressions(&text).is_ok());
    }

    #[test]
    fn runs_cover_core_tests_without_loom_and_gpu_unit_tests() {
        let d = tempfile::tempdir().expect("tempdir");
        for f in ["sched_loom.rs", "b.rs", "a.rs", "notes.txt"] {
            std::fs::write(d.path().join(f), "").expect("write");
        }
        assert_eq!(
            core_targets("terrane-core", d.path()),
            ["--lib", "--test", "a", "--test", "b"]
        );
        // Another crate keeps a target of that name.
        assert!(core_targets("other", d.path()).contains(&"sched_loom".to_string()));
        assert_eq!(core_targets("x", &d.path().join("nope")), ["--lib"]);

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map(PathBuf::from)
            .expect("workspace root");
        let r = runs(&root);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].package, "terrane-core");
        assert!(r[0].targets.contains(&"exec_parallel".to_string()));
        assert!(!r[0].targets.contains(&"sched_loom".to_string()));
        assert_eq!(r[0].skips, ["only_named_threads_exist"]);
        assert_eq!(r[1].package, "terrane-gpu");
        assert_eq!(r[1].targets, ["--lib"]);
    }

    #[test]
    fn cargo_args_and_env_use_nightly_build_std_and_own_target_dir() {
        let run = Run {
            package: "terrane-core".into(),
            targets: vec!["--lib".into()],
            skips: vec!["t1".into()],
        };
        let a = cargo_args(&run);
        assert_eq!(&a[..3], ["run", "nightly", "cargo"]);
        for x in ["-Zbuild-std", "--target", TRIPLE, "--no-fail-fast"] {
            assert!(a.contains(&x.to_string()), "{x} in {a:?}");
        }
        assert_eq!(&a[a.len() - 3..], ["--", "--skip", "t1"]);
        let root = Path::new("/w");
        let env = run_env(root);
        let get = |k: &str| {
            env.iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert_eq!(get("RUSTFLAGS"), "-Zsanitizer=thread");
        assert_eq!(get("CARGO_TARGET_DIR"), "/w/target/tsan");
        let o = get("TSAN_OPTIONS");
        assert!(o.contains("exitcode=0"), "{o}");
        assert!(
            o.contains("suppressions=/w/tools/tsan/suppressions.txt"),
            "{o}"
        );
        assert!(o.contains("log_path=/w/target/tsan/reports/tsan"), "{o}");
        assert!(ENV_REMOVED.contains(&"CARGO_ENCODED_RUSTFLAGS"));
    }
}
