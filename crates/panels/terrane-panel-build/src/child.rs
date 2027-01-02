//! The child-process runner: one `terrane plan` or `terrane build` process and its output.
//!
//! [`ChildRun::start`] hands everything that touches the disk or waits to a background thread
//! (`terrane-build-o`, an IO thread in the sense of plan 2.9: it only makes system calls): it
//! writes the document snapshot and the profile file, starts the child with its standard output
//! and error piped, reads the output line by line, and after the child has ended checks the
//! files the build reported and reads `complete` from its manifest. A second thread
//! (`terrane-build-e`) reads the standard error. The UI thread only calls [`ChildRun::poll`],
//! which never blocks, and [`ChildRun::cancel`].
//!
//! Cancel sends SIGINT (`kill -INT`), which the command turns into its build cancel: the
//! journal stays resumable and the manifest says `"complete": false` (exit code 2, plan 5).
//! A cancel before the child runs is sent when it does. A child that has not ended
//! [`KILL_AFTER`] the cancel is stopped with SIGKILL: the journal also survives that. But not
//! while it writes the files: a half file would take the place of a good one.
//! Dropping a run that is still going cancels it the same way.

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use serde_json::Value;
use terrane_app_core::debug::build_report::{End, Recorder};
use terrane_core::project::format::SaveJob;

/// Name of the thread that starts the child and reads its standard output (at most 15 bytes,
/// the kernel's limit for thread names).
pub const OUT_THREAD: &str = "terrane-build-o";
/// Name of the thread that reads the child's standard error.
pub const ERR_THREAD: &str = "terrane-build-e";
/// File name of the profile written next to the snapshot.
pub const PROFILE_FILE: &str = "profile.json";
/// File name of the build manifest in the output folder (B2).
pub const MANIFEST_FILE: &str = "manifest.json";

/// The time a child has to end after a cancel.
pub const KILL_AFTER: Duration = Duration::from_secs(5);

/// What the runner reports to the UI thread.
#[derive(Clone, Debug, PartialEq)]
pub enum ChildEvent {
    /// The child process runs with this process id.
    Started(u32),
    /// One line of standard output (a JSON object for `plan --json` and `--progress json`).
    Line(String),
    /// One line of standard error (the command's log lines).
    Log(String),
    /// The output files the `done` event listed, each with whether it exists.
    Files(Vec<(String, bool)>),
    /// The child ended: its exit code (`None` when killed by a signal) and the manifest's
    /// `complete` (`None` when there is no manifest).
    Exited {
        code: Option<i32>,
        manifest_complete: Option<bool>,
    },
    /// This signal ended the child; [`ChildEvent::Exited`] follows.
    Signal(i32),
    /// The child could not be started or its output could not be read.
    Failed(String),
}

/// Everything a run needs: the command, its arguments and the files to write first.
#[derive(Clone, Debug)]
pub struct ChildSpec {
    pub program: PathBuf,
    pub args: Vec<std::ffi::OsString>,
    /// The document snapshot to write before the child starts.
    pub snapshot: SaveJob,
    /// The profile file and its text.
    pub profile_path: PathBuf,
    pub profile_json: String,
    /// The output folder (files and manifest are read from it after the run).
    pub out_dir: PathBuf,
    /// The report of a build; a plan has none.
    pub report: Option<Arc<Recorder>>,
}

/// A running (or finished) child.
pub struct ChildRun {
    events: Receiver<ChildEvent>,
    pid: Option<u32>,
    started: Instant,
    finished: bool,
    /// When the cancel was asked for.
    cancel_asked: Option<Instant>,
    cancel_sent: bool,
    killed: bool,
    /// The child writes the output files.
    exporting: bool,
    report: Option<Arc<Recorder>>,
}

impl ChildRun {
    /// Start the run on its own thread; returns at once.
    pub fn start(spec: ChildSpec) -> Result<Self, String> {
        let (tx, rx) = channel();
        let report = spec.report.clone();
        std::thread::Builder::new()
            .name(OUT_THREAD.into())
            .spawn(move || run(spec, &tx))
            .map_err(|e| format!("The build thread could not start: {e}"))?;
        Ok(Self {
            events: rx,
            pid: None,
            started: Instant::now(),
            finished: false,
            cancel_asked: None,
            cancel_sent: false,
            killed: false,
            exporting: false,
            report,
        })
    }

    /// The events since the last call (never blocks).
    pub fn poll(&mut self) -> Vec<ChildEvent> {
        let mut out = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(e) => {
                    match &e {
                        ChildEvent::Started(pid) => self.pid = Some(*pid),
                        ChildEvent::Line(l) => {
                            if let Some(phase) = phase_of(l) {
                                self.exporting = phase == "export";
                            }
                        }
                        ChildEvent::Exited { .. } | ChildEvent::Failed(_) => self.finished = true,
                        _ => {}
                    }
                    out.push(e);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !self.finished {
                        self.finished = true;
                        out.push(ChildEvent::Failed("The build thread ended early.".into()));
                    }
                    break;
                }
            }
        }
        self.follow_cancel();
        out
    }

    /// Sends a cancel that came before the child ran, and ends a child that does not stop.
    fn follow_cancel(&mut self) {
        let (Some(asked), Some(pid)) = (self.cancel_asked, self.pid) else {
            return;
        };
        if self.finished {
            return;
        }
        if !self.cancel_sent {
            self.cancel_sent = signal("-INT", pid);
        } else if !self.killed && !self.exporting && asked.elapsed() >= KILL_AFTER {
            self.killed = signal("-KILL", pid);
        }
    }

    /// The child's process id once it runs.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Seconds since [`ChildRun::start`].
    pub fn elapsed_s(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Whether the child has ended (or never started).
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Whether a cancel was sent.
    pub fn cancel_sent(&self) -> bool {
        self.cancel_sent
    }

    /// Whether a cancel was asked for.
    pub fn cancelling(&self) -> bool {
        self.cancel_asked.is_some()
    }

    /// Ask the child to stop (SIGINT). Returns false when there is no child to ask yet: it gets
    /// the cancel when it starts.
    pub fn cancel(&mut self) -> bool {
        if self.finished {
            return false;
        }
        self.cancel_asked.get_or_insert_with(Instant::now);
        if let Some(r) = &self.report {
            r.cancel();
        }
        self.follow_cancel();
        self.cancel_sent
    }
}

impl Drop for ChildRun {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // the app closes: nobody waits for the end of the child
        if let Some(r) = &self.report {
            r.closed();
        }
        if !self.cancel_sent {
            self.cancel();
        }
    }
}

/// Send a signal to `pid` through the system's `kill` command (no unsafe code in the app).
fn signal(name: &str, pid: u32) -> bool {
    Command::new("kill")
        .arg(name)
        .arg(pid.to_string())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The body of the runner thread.
fn run(spec: ChildSpec, tx: &Sender<ChildEvent>) {
    let report = spec.report.as_deref();
    if let Some(r) = &spec.report {
        r.begin();
    }
    let mut child = match write_inputs(&spec).and_then(|()| spawn(&spec)) {
        Ok(c) => c,
        Err(e) => {
            if let Some(r) = report {
                r.failed(&e);
            }
            let _ = tx.send(ChildEvent::Failed(e));
            return;
        }
    };
    if let Some(r) = report {
        r.started(child.id());
    }
    let _ = tx.send(ChildEvent::Started(child.id()));
    let err_reader =
        (child.stderr.take()).and_then(|e| read_log(e, tx.clone(), spec.report.clone()));
    let mut done_files = None;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            if let Some(files) = done_files_of(&line) {
                done_files = Some(files);
            }
            if let Some(r) = report {
                r.line(&line);
            }
            let _ = tx.send(ChildEvent::Line(line));
        }
    }
    let status = child.wait().ok();
    let signal = status.and_then(|s| std::os::unix::process::ExitStatusExt::signal(&s));
    if let Some(s) = signal {
        let _ = tx.send(ChildEvent::Signal(s));
    }
    let code = status.and_then(|s| s.code());
    if let Some(h) = err_reader {
        let _ = h.join();
    }
    // before the last event: the tab finds the whole report
    if let Some(r) = report {
        let files = done_files.as_deref().unwrap_or_default();
        r.end(End {
            signal,
            code,
            files: file_sizes(&spec.out_dir, files),
            ..End::default()
        });
    }
    if let Some(files) = done_files {
        let _ = tx.send(ChildEvent::Files(check_files(&spec.out_dir, &files)));
    }
    let _ = tx.send(ChildEvent::Exited {
        code,
        manifest_complete: manifest_complete(&spec.out_dir),
    });
}

/// Write the document snapshot and the profile file.
fn write_inputs(spec: &ChildSpec) -> Result<(), String> {
    if let Some(dir) = spec.snapshot.path.parent() {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("The build folder {} could not be made: {e}", dir.display()))?;
    }
    spec.snapshot
        .clone()
        .run()
        .map_err(|e| format!("The document snapshot could not be written: {e}"))?;
    std::fs::write(&spec.profile_path, &spec.profile_json)
        .map_err(|e| format!("The build profile could not be written: {e}"))
}

fn spawn(spec: &ChildSpec) -> Result<Child, String> {
    Command::new(&spec.program)
        .args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} could not start: {e}", spec.program.display()))
}

/// Read standard error on its own thread, one [`ChildEvent::Log`] a line.
fn read_log(
    err: impl Read + Send + 'static,
    tx: Sender<ChildEvent>,
    report: Option<Arc<Recorder>>,
) -> Option<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name(ERR_THREAD.into())
        .spawn(move || {
            for line in BufReader::new(err).lines() {
                let Ok(line) = line else { break };
                if let Some(r) = &report {
                    r.text(&line);
                }
                let _ = tx.send(ChildEvent::Log(line));
            }
        })
        .ok()
}

/// The phase of a `phase` progress line.
fn phase_of(line: &str) -> Option<String> {
    let v: Value = serde_json::from_str(line).ok()?;
    Some(v.get("phase")?.as_str()?.to_string())
}

/// The `files` of a `done` progress line.
fn done_files_of(line: &str) -> Option<Vec<String>> {
    let v: Value = serde_json::from_str(line).ok()?;
    if v.get("event")?.as_str()? != "done" {
        return None;
    }
    Some(
        v.get("files")?
            .as_array()?
            .iter()
            .filter_map(|f| f.as_str().map(str::to_string))
            .collect(),
    )
}

/// Each reported file (relative to the output folder) with whether it exists.
fn check_files(out_dir: &Path, files: &[String]) -> Vec<(String, bool)> {
    files
        .iter()
        .map(|f| (f.clone(), out_dir.join(f).is_file()))
        .collect()
}

/// The type and the size of each file. The user gives the files their names, so a report has none.
fn file_sizes(out_dir: &Path, files: &[String]) -> Vec<(String, u64)> {
    let size = |f: &String| {
        let path = out_dir.join(f);
        let kind = path.extension().unwrap_or_default().to_string_lossy();
        Some((kind.into_owned(), std::fs::metadata(&path).ok()?.len()))
    };
    files.iter().filter_map(size).collect()
}

/// `complete` of the output folder's manifest.
fn manifest_complete(out_dir: &Path) -> Option<bool> {
    let text = std::fs::read(out_dir.join(MANIFEST_FILE)).ok()?;
    let v: Value = serde_json::from_slice(&text).ok()?;
    v.get("complete")?.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use terrane_core::project::format::Project;

    /// A fake command: a shell script that prints `stdout` and `stderr` lines.
    fn script(dir: &Path, body: &str) -> PathBuf {
        let p = dir.join("fake-terrane");
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).expect("write script");
        let mut perm = std::fs::metadata(&p).expect("meta").permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
        std::fs::set_permissions(&p, perm).expect("chmod");
        p
    }

    fn spec(dir: &Path, program: PathBuf) -> ChildSpec {
        let snapshot = Project::new("t")
            .save_job(dir.join("src/t.terrane"))
            .expect("job");
        ChildSpec {
            program,
            args: vec![],
            snapshot,
            profile_path: dir.join("src").join(PROFILE_FILE),
            profile_json: "{}".into(),
            out_dir: dir.join("out"),
            report: None,
        }
    }

    /// Poll until the run has finished (at most 20 s).
    fn finish(run: &mut ChildRun) -> Vec<ChildEvent> {
        let mut all = Vec::new();
        for _ in 0..2000 {
            all.extend(run.poll());
            if run.finished() {
                return all;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the child did not finish: {all:?}");
    }

    #[test]
    fn a_child_that_a_signal_ends_says_which_one() {
        let dir = tempfile::tempdir().expect("tmp");
        let program = script(dir.path(), "kill -KILL $$");
        let mut run = ChildRun::start(spec(dir.path(), program)).expect("start");
        let all = finish(&mut run);
        assert!(all.contains(&ChildEvent::Signal(9)), "{all:?}");
        let last = all.last();
        assert!(matches!(last, Some(ChildEvent::Exited { code: None, .. })));
    }

    #[test]
    fn the_runner_reports_lines_logs_files_and_the_manifest() {
        let dir = tempfile::tempdir().expect("tmp");
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).expect("out");
        std::fs::write(out.join("a.png"), b"x").expect("a");
        std::fs::write(out.join(MANIFEST_FILE), br#"{"complete": true}"#).expect("m");
        let program = script(
            dir.path(),
            r#"echo '{"event":"phase","phase":"plan"}'
echo 'terrane: compute: cpu' >&2
echo '{"event":"done","outcome":"complete","files":["a.png","b.png"]}'"#,
        );
        let mut run = ChildRun::start(spec(dir.path(), program)).expect("start");
        let ev = finish(&mut run);
        assert!(matches!(ev[0], ChildEvent::Started(_)));
        assert!(ev.contains(&ChildEvent::Log("terrane: compute: cpu".into())));
        assert_eq!(
            ev.iter()
                .filter(|e| matches!(e, ChildEvent::Line(_)))
                .count(),
            2
        );
        assert!(ev.contains(&ChildEvent::Files(vec![
            ("a.png".into(), true),
            ("b.png".into(), false)
        ])));
        assert_eq!(
            ev.last(),
            Some(&ChildEvent::Exited {
                code: Some(0),
                manifest_complete: Some(true)
            })
        );
        // the snapshot and the profile were written before the child started
        assert!(dir.path().join("src/t.terrane").is_file());
        assert!(dir.path().join("src").join(PROFILE_FILE).is_file());
    }

    #[test]
    fn cancel_interrupts_the_child() {
        let dir = tempfile::tempdir().expect("tmp");
        let program = script(
            dir.path(),
            "trap 'echo cancelled >&2; exit 2' INT\necho '{\"event\":\"phase\",\"phase\":\"sweep\"}'\n\
             i=0; while [ $i -lt 200 ]; do sleep 0.1; i=$((i+1)); done",
        );
        let mut run = ChildRun::start(spec(dir.path(), program)).expect("start");
        let mut seen = Vec::new();
        while !seen.iter().any(|e| matches!(e, ChildEvent::Line(_))) {
            seen.extend(run.poll());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(run.cancel());
        assert!(run.cancel_sent());
        let ev = finish(&mut run);
        assert!(
            ev.contains(&ChildEvent::Exited {
                code: Some(2),
                manifest_complete: None
            }),
            "{ev:?}"
        );
        assert!(run.elapsed_s() < 15.0);
    }

    /// A cancel that comes before the child runs is not lost, and a child that does not listen is
    /// stopped.
    #[test]
    fn an_early_cancel_ends_a_child_that_does_not_listen() {
        let dir = tempfile::tempdir().expect("tmp");
        let program = script(dir.path(), "trap '' INT\nexec sleep 60");
        let mut run = ChildRun::start(spec(dir.path(), program)).expect("start");
        run.cancel();
        assert!(run.cancelling());
        let ev = finish(&mut run);
        assert!(run.cancel_sent());
        assert!(
            matches!(ev.last(), Some(ChildEvent::Exited { code: None, .. })),
            "{ev:?}"
        );
        assert!(run.elapsed_s() < KILL_AFTER.as_secs_f64() + 10.0);
    }

    /// A child that writes its files when the cancel comes can end the file.
    #[test]
    fn a_child_that_writes_files_is_not_killed() {
        let dir = tempfile::tempdir().expect("tmp");
        let program = script(
            dir.path(),
            "trap '' INT\necho '{\"event\":\"phase\",\"phase\":\"export\"}'\nsleep 7\nexit 2",
        );
        let mut run = ChildRun::start(spec(dir.path(), program)).expect("start");
        while !run.exporting {
            run.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
        run.cancel();
        let ev = finish(&mut run);
        assert!(
            matches!(ev.last(), Some(ChildEvent::Exited { code: Some(2), .. })),
            "{ev:?}"
        );
    }

    #[test]
    fn a_missing_command_is_a_failure_not_a_panic() {
        let dir = tempfile::tempdir().expect("tmp");
        let mut run = ChildRun::start(spec(dir.path(), dir.path().join("nothing"))).expect("start");
        let ev = finish(&mut run);
        assert!(matches!(ev.last(), Some(ChildEvent::Failed(m)) if m.contains("could not start")));
        assert!(!run.cancel(), "no child to cancel");
    }
}
