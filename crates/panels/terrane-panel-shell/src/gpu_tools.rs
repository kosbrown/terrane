//! The GPU commands of Settings > Performance (plan 2.10, plan 5 "CLI"): `terrane gpu info`
//! for the adapter pop-up, `terrane gpu selftest` behind "Run self-test" and `terrane gpu bench`
//! behind "Run benchmark". Each runs as a child process of the `terrane` command (the one the
//! build panel starts, [`terrane_panel_build::launch::find_cli`]) on a thread of its own, so the
//! window never waits for it; [`GpuJob::poll`] picks the result up in a later frame.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Instant;

use serde_json::Value;

/// File name of the Markdown report `terrane gpu bench` writes into its `--out` folder.
pub const BENCH_REPORT_FILE: &str = "terrane-gpu-report.md";

/// Sub-folder of the data folder that receives the benchmark report.
pub const BENCH_DIR: &str = "gpu-report";

/// One of the GPU commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuCommand {
    /// `terrane gpu info --json`: adapters and the chosen adapter's limits.
    Info,
    /// `terrane gpu selftest --json`: every kernel against its CPU node.
    SelfTest,
    /// `terrane gpu bench --out DIR`: the user's GPU benchmark.
    Bench,
}

impl GpuCommand {
    /// The words after `terrane`.
    fn args(self) -> &'static [&'static str] {
        match self {
            GpuCommand::Info => &["gpu", "info", "--json"],
            GpuCommand::SelfTest => &["gpu", "selftest", "--json"],
            GpuCommand::Bench => &["gpu", "bench"],
        }
    }
}

/// How the adapter is chosen for a GPU command (the app's own choice, passed on).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdapterArgs {
    /// `--gpu-adapter`: the adapter the settings name.
    pub adapter: Option<String>,
    /// `--gpu-allow-software`: the app runs on a software adapter (tests only).
    pub allow_software: bool,
}

/// The full argument list of `command` with the adapter choice and, for the benchmark, the
/// report folder.
pub fn command_args(command: GpuCommand, adapter: &AdapterArgs, out: &Path) -> Vec<String> {
    let mut args: Vec<String> = command.args().iter().map(|a| a.to_string()).collect();
    if let Some(name) = &adapter.adapter {
        args.push("--gpu-adapter".into());
        args.push(name.clone());
    }
    if adapter.allow_software {
        args.push("--gpu-allow-software".into());
    }
    if command == GpuCommand::Bench {
        args.push("--out".into());
        args.push(out.display().to_string());
    }
    args
}

/// The folder that receives the benchmark report: `$XDG_DATA_HOME/terrane/gpu-report`, else
/// `$HOME/.local/share/terrane/gpu-report`; `None` without either.
pub fn bench_dir() -> Option<PathBuf> {
    bench_dir_from(
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// [`bench_dir`] from given values (a relative `XDG_DATA_HOME` is ignored).
pub fn bench_dir_from(data_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let base = match data_home {
        Some(p) if p.is_absolute() => p,
        _ => home.filter(|h| h.is_absolute())?.join(".local/share"),
    };
    Some(base.join("terrane").join(BENCH_DIR))
}

/// How a finished command ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Finished {
    /// The command succeeded (exit code 0).
    pub ok: bool,
    /// Its standard output parsed as JSON, when it was JSON.
    pub json: Option<Value>,
    /// The last line of its error output (the reason of a failure), or the start error.
    pub message: String,
    /// Seconds it ran.
    pub seconds: f64,
}

/// A GPU command: running, or finished with its result.
pub struct GpuJob {
    pub command: GpuCommand,
    started: Instant,
    receiver: Option<Receiver<Finished>>,
    result: Option<Finished>,
}

impl GpuJob {
    /// Start `cli args` on a thread of its own. A command that cannot start finishes at once
    /// with the reason.
    pub fn start(command: GpuCommand, cli: &Path, args: Vec<String>) -> Self {
        let (sender, receiver) = channel();
        let cli = cli.to_path_buf();
        let started = Instant::now();
        let spawned = std::thread::Builder::new()
            .name("terrane-gpu-command".into())
            .spawn(move || {
                let _ = sender.send(run_command(&cli, &args, started));
            });
        let mut job = Self {
            command,
            started,
            receiver: None,
            result: None,
        };
        match spawned {
            Ok(_) => job.receiver = Some(receiver),
            Err(e) => job.result = Some(failed(format!("cannot start a thread: {e}"), started)),
        }
        job
    }

    /// A job that finished without running (no `terrane` command found).
    pub fn not_started(command: GpuCommand, why: impl Into<String>) -> Self {
        let started = Instant::now();
        Self {
            command,
            started,
            receiver: None,
            result: Some(failed(why.into(), started)),
        }
    }

    /// Take the result when the command has finished; `true` when it finished in this call.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.receiver else {
            return false;
        };
        let done = match rx.try_recv() {
            Ok(f) => f,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => {
                failed("the command thread stopped".into(), self.started)
            }
        };
        self.result = Some(done);
        self.receiver = None;
        true
    }

    /// Still running.
    pub fn running(&self) -> bool {
        self.result.is_none()
    }

    /// Seconds since the start.
    pub fn elapsed_s(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// The result once finished.
    pub fn result(&self) -> Option<&Finished> {
        self.result.as_ref()
    }
}

fn failed(message: String, started: Instant) -> Finished {
    Finished {
        ok: false,
        json: None,
        message,
        seconds: started.elapsed().as_secs_f64(),
    }
}

/// Run the command to its end and describe the outcome.
fn run_command(cli: &Path, args: &[String], started: Instant) -> Finished {
    let output = match Command::new(cli).args(args).output() {
        Ok(o) => o,
        Err(e) => return failed(format!("cannot run {}: {e}", cli.display()), started),
    };
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let message = stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .trim()
        .to_string();
    Finished {
        ok: output.status.success(),
        json: serde_json::from_str(stdout.trim()).ok(),
        message,
        seconds: started.elapsed().as_secs_f64(),
    }
}

/// An adapter `terrane gpu info` listed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterListing {
    pub name: String,
    /// `Discrete`, `Integrated`, `Virtual`, `Software` or `Other`.
    pub kind: String,
    pub driver: String,
}

/// The adapters of a `terrane gpu info --json` answer (empty when it has none).
pub fn adapters_of(info: &Value) -> Vec<AdapterListing> {
    let Some(list) = info["adapters"].as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|a| {
            Some(AdapterListing {
                name: a["name"].as_str()?.to_string(),
                kind: a["kind"].as_str().unwrap_or("Other").to_string(),
                driver: a["driver"].as_str().unwrap_or_default().to_string(),
            })
        })
        .collect()
}

/// Passed and other (failed or not tested) kernel counts of a `terrane gpu selftest --json`
/// answer.
pub fn selftest_counts(answer: &Value) -> Option<(usize, usize)> {
    let kernels = answer["kernels"].as_array()?;
    let passed = kernels
        .iter()
        .filter(|k| k["outcome"].as_str() == Some("passed"))
        .count();
    Some((passed, kernels.len() - passed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_benchmark_gets_the_adapter_choice_and_its_report_folder() {
        let adapter = AdapterArgs {
            adapter: Some("Radeon".into()),
            allow_software: true,
        };
        let args = command_args(GpuCommand::Bench, &adapter, Path::new("/r"));
        assert_eq!(
            args,
            [
                "gpu",
                "bench",
                "--gpu-adapter",
                "Radeon",
                "--gpu-allow-software",
                "--out",
                "/r"
            ]
        );
        let info = command_args(GpuCommand::Info, &AdapterArgs::default(), Path::new("/r"));
        assert_eq!(info, ["gpu", "info", "--json"]);
    }

    #[test]
    fn the_report_folder_follows_the_data_folder_rules() {
        let d = bench_dir_from(Some("/d".into()), Some("/h".into()));
        assert_eq!(d, Some(PathBuf::from("/d/terrane/gpu-report")));
        let h = bench_dir_from(Some("rel".into()), Some("/h".into()));
        assert_eq!(h, Some(PathBuf::from("/h/.local/share/terrane/gpu-report")));
        assert_eq!(bench_dir_from(None, None), None);
    }

    #[test]
    fn adapters_and_selftest_counts_are_read_from_the_json_answers() {
        let info = json!({"adapters": [
            {"name": "llvmpipe", "kind": "Software", "driver": "llvmpipe"},
            {"kind": "Discrete"}
        ]});
        let list = adapters_of(&info);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, "Software");
        assert!(adapters_of(&json!({})).is_empty());
        let answer = json!({"kernels": [
            {"outcome": "passed"}, {"outcome": "failed"}, {"outcome": "passed"}
        ]});
        assert_eq!(selftest_counts(&answer), Some((2, 1)));
        assert_eq!(selftest_counts(&json!({})), None);
    }

    #[test]
    fn a_missing_command_finishes_with_its_reason() {
        let mut job = GpuJob::start(
            GpuCommand::Info,
            Path::new("/nonexistent/terrane"),
            Vec::new(),
        );
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        while job.running() && Instant::now() < deadline {
            job.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let r = job.result().expect("finished");
        assert!(!r.ok);
        assert!(r.message.contains("cannot run"), "{}", r.message);
        let n = GpuJob::not_started(GpuCommand::Bench, "no terrane command");
        assert!(!n.running());
    }
}
