//! Rule 6, "no file writes outside ctx" (plan 2.3 rule 6): the evaluations of rule 6 run once
//! more in a child process whose working directory, `TMPDIR`, `HOME` and `XDG_*` directories all
//! point into a fresh temporary directory; that directory is listed before and after the
//! evaluations and any new, changed or removed file or directory is a failure.
//!
//! Owner: E7 (added by the M0 gap fixer).
//!
//! How the child is made: the harness runs inside a libtest binary (`target/<profile>/deps/`),
//! whose test threads are named after their test. The parent re-runs its own executable with
//! `--exact <test name>` and [`CHILD_ENV`] set to the node's `type_id`, and hands it the reports
//! of the earlier [`crate::conformance::Checker::run`] calls of the test ([`PRIOR_ENV`]). In the
//! child those calls return the parent's reports at once (so the test goes on exactly as in the
//! parent, without computing them again); the next call, the target, runs the rule-6 evaluations
//! between two listings of the sandbox, writes the differences to [`OUT_ENV`] and ends the
//! process. A child that does not reach the node (the harness runs outside a libtest binary or
//! on a thread without the test's name, or the test does something else in the child) is
//! reported as a note, not as a failure.
//!
//! Not seen: writes to absolute paths outside the sandbox (for example a hard-coded `/tmp/x`).
//! Set [`FILES_ENV`]`=off` to skip the check, or [`FILES_ENV`]`=require` to fail rule 6 whenever
//! the check could not run (`cargo xtask ci` sets `require`; see [`FilesMode`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// Set in the child: the `type_id` of the node whose rule-6 evaluations it runs.
pub const CHILD_ENV: &str = "TERRANE_RULE6_CHILD";
/// Set in the child: the file the child writes its result to (outside the sandbox).
pub const OUT_ENV: &str = "TERRANE_RULE6_OUT";
/// Set in the child: the sandbox directory it lists.
pub const ROOT_ENV: &str = "TERRANE_RULE6_ROOT";
/// Set in the child: a JSON file with the reports of the parent's earlier runs on the thread.
pub const PRIOR_ENV: &str = "TERRANE_RULE6_PRIOR";
/// `off` switches the file-write check of rule 6 off; `require` makes a skipped check a failure.
pub const FILES_ENV: &str = "TERRANE_RULE6_FILES";
/// The child must finish within this time, unless [`TIMEOUT_ENV`] sets another one.
pub const CHILD_TIMEOUT: Duration = Duration::from_secs(300);
/// A whole number of seconds that replaces [`CHILD_TIMEOUT`], for a node whose rule-6
/// evaluations take longer (the Climate node replays its model years in the child).
pub const TIMEOUT_ENV: &str = "TERRANE_RULE6_TIMEOUT_S";

/// The child timeout for a value of [`TIMEOUT_ENV`]: a positive whole number of seconds, or
/// [`CHILD_TIMEOUT`] when the value is missing, zero or not a number.
pub fn parse_child_timeout(value: Option<&str>) -> Duration {
    match value.and_then(|v| v.trim().parse::<u64>().ok()) {
        Some(s) if s > 0 => Duration::from_secs(s),
        _ => CHILD_TIMEOUT,
    }
}

/// The child timeout of this process ([`TIMEOUT_ENV`]).
pub fn child_timeout() -> Duration {
    parse_child_timeout(std::env::var(TIMEOUT_ENV).ok().as_deref())
}
/// First line of a child's result file.
const RESULT_HEADER: &str = "terrane-rule6-child v1";

/// One entry of a directory listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub dir: bool,
    pub len: u64,
    pub modified: Option<SystemTime>,
}

/// A recursive listing of a directory (paths relative to it; symbolic links are not followed).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub entries: BTreeMap<PathBuf, Entry>,
}

impl Snapshot {
    /// Lists `root` recursively. Unreadable entries are left out.
    pub fn take(root: &Path) -> Snapshot {
        let mut s = Snapshot::default();
        let mut stack = vec![root.to_path_buf()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                let Ok(m) = std::fs::symlink_metadata(&p) else {
                    continue;
                };
                let rel = p
                    .strip_prefix(root)
                    .map(Path::to_path_buf)
                    .unwrap_or(p.clone());
                let dir = m.is_dir();
                s.entries.insert(
                    rel,
                    Entry {
                        dir,
                        len: if dir { 0 } else { m.len() },
                        modified: if dir { None } else { m.modified().ok() },
                    },
                );
                if dir {
                    stack.push(p);
                }
            }
        }
        s
    }

    /// The differences from `before` to `self`: `new <path>`, `changed <path>`, `removed <path>`
    /// (sorted by path). Directories count only when they appear or disappear.
    pub fn changes_since(&self, before: &Snapshot) -> Vec<String> {
        let mut out = Vec::new();
        for (p, e) in &self.entries {
            match before.entries.get(p) {
                None => out.push(format!("new {}", p.display())),
                Some(b) if b != e => out.push(format!("changed {}", p.display())),
                Some(_) => {}
            }
        }
        for p in before.entries.keys() {
            if !self.entries.contains_key(p) {
                out.push(format!("removed {}", p.display()));
            }
        }
        out.sort_by(|a, b| {
            let k = |s: &str| {
                s.split_once(' ')
                    .map(|x| x.1.to_string())
                    .unwrap_or_default()
            };
            k(a).cmp(&k(b)).then(a.cmp(b))
        });
        out
    }
}

/// The child side: the target node, the parent's earlier reports and where to write the result.
#[derive(Clone, Debug, PartialEq)]
pub struct ChildTarget {
    pub type_id: String,
    pub out: PathBuf,
    pub root: PathBuf,
    /// The reports of the parent's earlier runs (JSON values); the target is run number
    /// `prior.len()` of the thread.
    pub prior: Vec<serde_json::Value>,
    /// The index of the target run.
    pub index: usize,
}

/// In a rule-6 child process: its target (from [`CHILD_ENV`], [`OUT_ENV`], [`ROOT_ENV`],
/// [`PRIOR_ENV`]). A child whose prior file cannot be read ends at once with an unreached result.
pub fn child_target() -> Option<ChildTarget> {
    let mut t = child_target_from(
        std::env::var(CHILD_ENV).ok(),
        std::env::var_os(OUT_ENV).map(PathBuf::from),
        std::env::var_os(ROOT_ENV).map(PathBuf::from),
    )?;
    let prior = std::env::var_os(PRIOR_ENV)
        .ok_or_else(|| format!("{PRIOR_ENV} is not set"))
        .and_then(|p| std::fs::read_to_string(p).map_err(|e| format!("{PRIOR_ENV}: {e}")))
        .and_then(|s| decode_prior(&s));
    match prior {
        Ok(p) => {
            t.index = p.len();
            t.prior = p;
            Some(t)
        }
        Err(e) => t.finish_unreached(&e),
    }
}

/// [`child_target`] from given values (all three must be present and non-empty; no prior runs).
pub fn child_target_from(
    type_id: Option<String>,
    out: Option<PathBuf>,
    root: Option<PathBuf>,
) -> Option<ChildTarget> {
    let type_id = type_id.filter(|t| !t.trim().is_empty())?;
    let out = out.filter(|p| !p.as_os_str().is_empty())?;
    let root = root.filter(|p| !p.as_os_str().is_empty())?;
    Some(ChildTarget {
        type_id,
        out,
        root,
        prior: Vec::new(),
        index: 0,
    })
}

/// The parent's earlier reports: a JSON array.
pub fn decode_prior(text: &str) -> Result<Vec<serde_json::Value>, String> {
    serde_json::from_str(text).map_err(|e| format!("{PRIOR_ENV}: {e}"))
}

/// The text of the result file of a child that did not reach its target.
pub fn encode_unreached(reason: &str) -> String {
    format!("{RESULT_HEADER}\nunreached {}\n", reason.replace('\n', " "))
}

/// The text of a child's result file.
pub fn encode_result(eval_error: Option<&str>, changes: &[String]) -> String {
    let mut s = format!("{RESULT_HEADER}\n");
    match eval_error {
        None => s.push_str("eval ok\n"),
        Some(e) => s.push_str(&format!("eval error {}\n", e.replace('\n', " "))),
    }
    for c in changes {
        s.push_str(&format!("{c}\n"));
    }
    s
}

/// The changes listed in a child's result file (`Err`: the child did not reach its target, and
/// why); `None` when the text is not a result file.
pub fn decode_result(text: &str) -> Option<Result<Vec<String>, String>> {
    let mut lines = text.lines();
    if lines.next()? != RESULT_HEADER {
        return None;
    }
    let ev = lines.next()?;
    if let Some(r) = ev.strip_prefix("unreached ") {
        return Some(Err(r.to_string()));
    }
    if !ev.starts_with("eval ") {
        return None;
    }
    Some(Ok(lines
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect()))
}

impl ChildTarget {
    /// The parent's report of run `i` (before the target).
    pub fn prior<T: serde::de::DeserializeOwned>(&self, i: usize) -> Option<T> {
        serde_json::from_value(self.prior.get(i)?.clone()).ok()
    }

    /// Writes the result and ends the child process (exit code 0).
    pub fn finish(&self, eval_error: Option<&str>, changes: &[String]) -> ! {
        self.exit_with(&encode_result(eval_error, changes))
    }

    /// Writes an "unreached" result and ends the child process.
    pub fn finish_unreached(&self, reason: &str) -> ! {
        self.exit_with(&encode_unreached(reason))
    }

    fn exit_with(&self, text: &str) -> ! {
        let code = match std::fs::write(&self.out, text) {
            Ok(()) => 0,
            Err(_) => 3,
        };
        std::process::exit(code)
    }
}

/// What the parent learned from the child.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChildOutcome {
    /// The child ran the evaluations; these files were written (empty: none).
    Checked(Vec<String>),
    /// The check could not run (the reason, for a note).
    NotChecked(String),
    /// The child did not finish in time.
    TimedOut,
}

/// Whether `exe` looks like a cargo test binary (`.../deps/<name>-<hash>`).
pub fn is_test_binary(exe: &Path) -> bool {
    exe.parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "deps")
}

/// The libtest name of the current thread, when it can be one.
pub fn test_name(thread_name: Option<&str>) -> Option<String> {
    let n = thread_name?.trim();
    if n.is_empty() || n == "main" {
        return None;
    }
    Some(n.to_string())
}

/// The environment of the child: `HOME`, `TMPDIR` and the `XDG_*` directories inside `root`.
pub fn sandbox_env(root: &Path) -> Vec<(&'static str, PathBuf)> {
    let home = root.join("home");
    vec![
        ("HOME", home.clone()),
        ("TMPDIR", root.join("tmp")),
        ("TMP", root.join("tmp")),
        ("TEMP", root.join("tmp")),
        ("XDG_CONFIG_HOME", home.join(".config")),
        ("XDG_CACHE_HOME", home.join(".cache")),
        ("XDG_DATA_HOME", home.join(".local/share")),
        ("XDG_STATE_HOME", home.join(".local/state")),
        ("XDG_RUNTIME_DIR", root.join("run")),
    ]
}

/// What rule 6 does with the file-write check ([`FILES_ENV`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesMode {
    /// Not set (or any other value): run the check; when it cannot run, pass with a note.
    Auto,
    /// `off`: do not run the check (pass with a note).
    Off,
    /// `require`: run the check; when it cannot run, rule 6 fails.
    Require,
}

impl FilesMode {
    /// The mode for a value of [`FILES_ENV`] (case and surrounding blanks ignored).
    pub fn parse(value: Option<&str>) -> FilesMode {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("off") => FilesMode::Off,
            Some("require") => FilesMode::Require,
            _ => FilesMode::Auto,
        }
    }

    /// The mode of this process ([`FILES_ENV`]).
    pub fn from_env() -> FilesMode {
        FilesMode::parse(std::env::var(FILES_ENV).ok().as_deref())
    }
}

/// Runs the rule-6 evaluations of `type_id` in a sandboxed child process (parent side);
/// `prior` is the JSON array of the reports of the earlier runs on this thread.
pub fn run_child(type_id: &str, prior: &str) -> ChildOutcome {
    if FilesMode::from_env() == FilesMode::Off {
        return ChildOutcome::NotChecked(format!("{FILES_ENV}=off"));
    }
    let Some(name) = test_name(std::thread::current().name()) else {
        return ChildOutcome::NotChecked("not on a libtest thread".into());
    };
    let exe = match std::env::current_exe() {
        Ok(e) if is_test_binary(&e) => e,
        Ok(e) => {
            return ChildOutcome::NotChecked(format!("{} is not a test binary", e.display()));
        }
        Err(e) => return ChildOutcome::NotChecked(format!("current_exe: {e}")),
    };
    let dirs = match SandboxDirs::prepare(prior) {
        Ok(d) => d,
        Err(why) => return ChildOutcome::NotChecked(why),
    };
    let (Ok(so), Ok(se)) = (
        std::fs::File::create(dirs.io.join("stdout")),
        std::fs::File::create(dirs.io.join("stderr")),
    ) else {
        return ChildOutcome::NotChecked("cannot create the child's output files".into());
    };
    let mut cmd = child_command(&exe, &name, type_id, &dirs);
    cmd.stdout(so).stderr(se);
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return ChildOutcome::NotChecked(format!("spawn {}: {e}", exe.display())),
    };
    match wait_with_timeout(child) {
        Ok(status) => read_outcome(&dirs, status),
        Err(outcome) => outcome,
    }
}

/// How often the parent looks whether the child has ended.
const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Lines of the child's stderr quoted when it did not reach the node.
const STDERR_TAIL_LINES: usize = 3;

/// The directories of one child run, inside a temporary directory that is removed on drop:
/// `sandbox/` (the child's cwd and environment directories, watched for files) and `io/`
/// (the prior reports, the result and the child's output, not watched).
struct SandboxDirs {
    _base: tempfile::TempDir,
    root: PathBuf,
    io: PathBuf,
    cwd: PathBuf,
    env: Vec<(&'static str, PathBuf)>,
    out: PathBuf,
    prior_file: PathBuf,
}

impl SandboxDirs {
    /// Makes the directories and writes `prior` to the prior file.
    fn prepare(prior: &str) -> Result<SandboxDirs, String> {
        let base = tempfile::Builder::new()
            .prefix("terrane-rule6-")
            .tempdir()
            .map_err(|e| format!("temporary directory: {e}"))?;
        let root = base.path().join("sandbox");
        let io = base.path().join("io");
        let cwd = root.join("cwd");
        let env = sandbox_env(&root);
        for d in env
            .iter()
            .map(|(_, p)| p.as_path())
            .chain([cwd.as_path(), io.as_path()])
        {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let out = io.join("result");
        let prior_file = io.join("prior.json");
        std::fs::write(&prior_file, prior).map_err(|e| format!("{}: {e}", prior_file.display()))?;
        Ok(SandboxDirs {
            _base: base,
            root,
            io,
            cwd,
            env,
            out,
            prior_file,
        })
    }
}

/// The child command: this test binary, only the test `name`, in the sandbox, told which node
/// to run and where to write. stdout and stderr are set by the caller.
fn child_command(exe: &Path, name: &str, type_id: &str, dirs: &SandboxDirs) -> Command {
    let mut cmd = Command::new(exe);
    cmd.args(["--exact", name, "--include-ignored", "--test-threads=1"])
        .current_dir(&dirs.cwd)
        .env(CHILD_ENV, type_id)
        .env(OUT_ENV, &dirs.out)
        .env(ROOT_ENV, &dirs.root)
        .env(PRIOR_ENV, &dirs.prior_file)
        .env_remove(FILES_ENV)
        .stdin(Stdio::null());
    for (k, v) in &dirs.env {
        cmd.env(k, v);
    }
    cmd
}

/// Waits for the child; kills it after [`child_timeout`].
fn wait_with_timeout(mut child: Child) -> Result<ExitStatus, ChildOutcome> {
    let t0 = Instant::now();
    let limit = child_timeout();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if t0.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ChildOutcome::TimedOut);
            }
            Ok(None) => std::thread::sleep(POLL_INTERVAL),
            Err(e) => return Err(ChildOutcome::NotChecked(format!("wait: {e}"))),
        }
    }
}

/// The outcome from the child's result file, or the tail of its stderr when it wrote none.
fn read_outcome(dirs: &SandboxDirs, status: ExitStatus) -> ChildOutcome {
    match std::fs::read_to_string(&dirs.out)
        .ok()
        .as_deref()
        .and_then(decode_result)
    {
        Some(Ok(changes)) => ChildOutcome::Checked(changes),
        Some(Err(why)) => ChildOutcome::NotChecked(format!("the child process: {why}")),
        None => {
            let err = std::fs::read_to_string(dirs.io.join("stderr")).unwrap_or_default();
            let tail = stderr_tail(&err, STDERR_TAIL_LINES);
            ChildOutcome::NotChecked(format!(
                "the child process did not reach the node ({status}){}",
                if tail.is_empty() {
                    String::new()
                } else {
                    format!(": {tail}")
                }
            ))
        }
    }
}

/// The last `lines` lines of `text`, joined with ` / `.
fn stderr_tail(text: &str, lines: usize) -> String {
    let mut tail: Vec<&str> = text.lines().rev().take(lines).collect();
    tail.reverse();
    tail.join(" / ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_timeout_reads_whole_seconds_and_falls_back_to_the_default() {
        assert_eq!(parse_child_timeout(None), CHILD_TIMEOUT);
        assert_eq!(parse_child_timeout(Some(" 900 ")), Duration::from_secs(900));
        assert_eq!(parse_child_timeout(Some("0")), CHILD_TIMEOUT);
        assert_eq!(parse_child_timeout(Some("-5")), CHILD_TIMEOUT);
        assert_eq!(parse_child_timeout(Some("ten")), CHILD_TIMEOUT);
    }

    #[test]
    fn snapshot_sees_new_changed_and_removed_files() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        std::fs::write(r.join("keep"), b"a").unwrap();
        std::fs::write(r.join("edit"), b"a").unwrap();
        std::fs::write(r.join("gone"), b"a").unwrap();
        std::fs::create_dir(r.join("sub")).unwrap();
        let before = Snapshot::take(r);
        assert_eq!(before.entries.len(), 4);
        assert!(before.changes_since(&before).is_empty());
        std::fs::write(r.join("edit"), b"abc").unwrap();
        std::fs::remove_file(r.join("gone")).unwrap();
        std::fs::write(r.join("sub/new"), b"x").unwrap();
        std::fs::create_dir_all(r.join("deep/er")).unwrap();
        let after = Snapshot::take(r);
        assert_eq!(
            after.changes_since(&before),
            vec![
                "new deep".to_string(),
                "new deep/er".to_string(),
                "changed edit".to_string(),
                "removed gone".to_string(),
                "new sub/new".to_string(),
            ]
        );
    }

    #[test]
    fn snapshot_of_a_missing_directory_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Snapshot::take(&d.path().join("nope")), Snapshot::default());
    }

    #[test]
    fn result_round_trip() {
        let c = vec!["new tmp/x".to_string(), "changed home/y".to_string()];
        assert_eq!(decode_result(&encode_result(None, &c)), Some(Ok(c.clone())));
        assert_eq!(
            decode_result(&encode_result(Some("bad\nthing"), &[])),
            Some(Ok(vec![]))
        );
        assert_eq!(
            decode_result(&encode_unreached("run 2\nis x")),
            Some(Err("run 2 is x".into()))
        );
        assert_eq!(decode_prior("[1, {\"a\": 2}]").map(|v| v.len()), Ok(2));
        assert!(decode_prior("{").is_err());
        assert_eq!(decode_result(""), None);
        assert_eq!(decode_result("other\neval ok\n"), None);
        assert_eq!(decode_result(&format!("{RESULT_HEADER}\nx\n")), None);
    }

    #[test]
    fn child_target_needs_all_three_values() {
        let p = || Some(PathBuf::from("/x"));
        assert_eq!(
            child_target_from(Some("a.b".into()), p(), p()),
            Some(ChildTarget {
                type_id: "a.b".into(),
                out: "/x".into(),
                root: "/x".into(),
                prior: Vec::new(),
                index: 0,
            })
        );
        assert_eq!(child_target_from(None, p(), p()), None);
        assert_eq!(child_target_from(Some(" ".into()), p(), p()), None);
        assert_eq!(child_target_from(Some("a".into()), None, p()), None);
        assert_eq!(
            child_target_from(Some("a".into()), p(), Some(PathBuf::new())),
            None
        );
    }

    #[test]
    fn test_binary_and_thread_names() {
        assert!(is_test_binary(Path::new("/t/target/debug/deps/x-0123")));
        assert!(!is_test_binary(Path::new("/usr/bin/terrane")));
        assert!(!is_test_binary(Path::new("x")));
        assert_eq!(test_name(Some("mod::t")), Some("mod::t".into()));
        assert_eq!(test_name(Some("main")), None);
        assert_eq!(test_name(Some(" ")), None);
        assert_eq!(test_name(None), None);
    }

    #[test]
    fn sandbox_env_stays_inside_the_root() {
        let r = Path::new("/sb");
        let env = sandbox_env(r);
        assert!(env.iter().all(|(_, p)| p.starts_with(r)));
        for k in [
            "HOME",
            "TMPDIR",
            "XDG_CACHE_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
        ] {
            assert!(env.iter().any(|(n, _)| *n == k), "{k}");
        }
    }

    #[test]
    fn files_mode_parses_off_require_and_everything_else_as_auto() {
        assert_eq!(FilesMode::parse(None), FilesMode::Auto);
        assert_eq!(FilesMode::parse(Some("")), FilesMode::Auto);
        assert_eq!(FilesMode::parse(Some("on")), FilesMode::Auto);
        assert_eq!(FilesMode::parse(Some("off")), FilesMode::Off);
        assert_eq!(FilesMode::parse(Some(" OFF ")), FilesMode::Off);
        assert_eq!(FilesMode::parse(Some("require")), FilesMode::Require);
        assert_eq!(FilesMode::parse(Some("Require\n")), FilesMode::Require);
    }

    #[test]
    fn switched_off_by_the_environment_or_outside_a_test_thread() {
        // run on a thread without a libtest name: never spawns
        let r = std::thread::Builder::new()
            .name("main".into())
            .spawn(|| run_child("a.b", "[]"))
            .unwrap()
            .join()
            .unwrap();
        assert!(matches!(r, ChildOutcome::NotChecked(_)), "{r:?}");
    }
}
