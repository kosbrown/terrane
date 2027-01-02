use terrane_core::eval::progress::NodeProgress;

use super::*;

const WAIT: Duration = Duration::from_secs(20);

fn running_files(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let name = |p: &PathBuf| {
        p.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    all.map(|e| e.path())
        .filter(|p| name(p).starts_with(PREFIX))
        .collect()
}

fn until(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + WAIT;
    while !done() {
        assert!(Instant::now() < end, "too slow");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn watch(dir: &Path, private: &SharedPrivate, live: Live) -> Watch {
    let live = Arc::new(Mutex::new(live));
    let w = Watch::start(dir, private.clone(), live, Arc::default(), false).expect("a thread");
    let written = |p: &PathBuf| p.metadata().is_ok_and(|m| m.len() > 0);
    until(|| running_files(dir).first().is_some_and(written));
    w
}

/// A state file that no process holds.
fn leave(dir: &Path, state: &State) {
    std::fs::create_dir_all(dir).expect("a folder");
    let name = format!("{PREFIX}{}-1.json", state.pid);
    let text = serde_json::to_string(state).expect("JSON");
    // what a longer state left behind
    std::fs::write(dir.join(name), text + "facts\":[]}").expect("a file");
}

fn state(pid: u32) -> State {
    State {
        version: "1.2.8".into(),
        pid,
        boot: boot_id(),
        started: 1000.0,
        at: 1600.0,
        memory: 24 << 30,
        highest: 25 << 30,
        free: Some(300 << 20),
        lowest: Some(300 << 20),
        total: Some(31 << 30),
        work: "Preview 1024 px, 5 of 12 nodes".into(),
        ..State::default()
    }
}

#[test]
fn a_clean_end_leaves_nothing_and_a_running_app_is_no_lost_run() {
    let d = tempfile::tempdir().expect("a folder");
    let private = SharedPrivate::default();
    let (a, b) = (
        watch(d.path(), &private, Live::default()),
        Watch::start(
            d.path(),
            private.clone(),
            Arc::default(),
            Arc::default(),
            false,
        ),
    );
    until(|| running_files(d.path()).len() == 2);
    assert!(
        find(d.path(), &private, &mut Vec::new()).is_empty(),
        "both windows are open"
    );
    drop((a, b));
    assert!(running_files(d.path()).is_empty());
    assert!(find(d.path(), &private, &mut Vec::new()).is_empty());
}

#[test]
fn the_state_says_what_runs_without_private_names() {
    let d = tempfile::tempdir().expect("a folder");
    let private = SharedPrivate::default();
    private::with(&private, |p| p.word("Emma"));
    let id = NodeId(4);
    let live = Live {
        facts: vec!["Display adapter: card of Emma".into()],
        preview: Some(PreviewNow {
            res: 1024,
            progress: Arc::new(NodeProgress::of_nodes([id])),
            nodes: Arc::new([(id, "basic.noise (node 4)".to_string())].into()),
        }),
        build: Some(BuildNow {
            pid: Some(std::process::id()),
            res: 4096,
            phase: "tiles".into(),
            done: 3,
            total: 9,
        }),
        lowest: None,
    };
    let w = watch(d.path(), &private, live);
    let text = std::fs::read_to_string(&running_files(d.path())[0]).expect("the file");
    drop(w);
    let s: State = serde_json::from_str(&text).expect("JSON");
    assert_eq!(
        s.work,
        "Build 4096 px, tiles, 3 of 9 steps; Preview 1024 px, 0 of 1 nodes"
    );
    assert!(s.build.is_some_and(|b| b > 0) && s.memory > 0 && s.free.is_some());
    assert_eq!(s.facts, ["Display adapter: card of <removed>"]);
    assert!(!text.contains("Emma"));
}

#[test]
fn a_lost_run_gives_one_report_with_its_state_its_log_and_the_cause() {
    let d = tempfile::tempdir().expect("a folder");
    let private = SharedPrivate::default();
    private::with(&private, |p| p.word("Bernd"));
    leave(d.path(), &state(77));
    let line = |pid: u32, ts: f64, msg: &str| serde_json::json!({"ts": ts, "level": "info", "target": "t", "msg": msg, "pid": pid});
    let lines = [
        line(77, 10.0, "an older app"),
        line(77, 1500.0, "mine for Bernd"),
        line(78, 1501.0, "the other window"),
    ];
    let text = lines.map(|l| l.to_string()).join("\n");
    std::fs::write(d.path().join(log::LOG_FILE), text).expect("a log");
    // the crash file of another process
    let crash = d.path().join(crash::CRASH_FILE);
    std::fs::write(&crash, "Process: 78\nPanic: no").expect("a file");

    let found = find(d.path(), &private, &mut Vec::new());
    assert_eq!(found.len(), 1);
    let text = std::fs::read_to_string(&found[0]).expect("the report");
    for want in [
        "The last run ended without a clean end.",
        report::STAYS_HERE,
        "Likely cause: too little memory. Only 0.3 GB of 31.0 GB was free.",
        "What ran: Preview 1024 px, 5 of 12 nodes",
        "Memory of Terrane: 24.0 GB now, 25.0 GB highest",
        "info t: mine for <removed>",
    ] {
        assert!(text.contains(want), "{want} in\n{text}");
    }
    for no in ["Bernd", "other window", "an older app", "Panic: no"] {
        assert!(!text.contains(no), "{no} in\n{text}");
    }
    assert!(running_files(d.path()).is_empty());
    assert!(
        find(d.path(), &private, &mut Vec::new()).is_empty(),
        "only once"
    );
}

#[test]
fn the_cause_is_said_only_when_it_is_clear() {
    let ok = State {
        free: Some(9 << 30),
        lowest: Some(8 << 30),
        ..state(1)
    };
    assert!(cause(&ok, false).starts_with("not known"));
    assert!(cause(&ok, true).contains("an error in Terrane"));
    let boot = State {
        boot: "another".into(),
        ..ok
    };
    assert!(cause(&boot, false).starts_with("the computer stopped or started again"));
    let both = State {
        boot: "another".into(),
        ..state(1)
    };
    let text = cause(&both, false);
    assert!(text.starts_with("too little memory") && text.contains("started again"));
}

#[test]
fn a_panic_keeps_the_state_and_the_next_start_adds_the_crash_file() {
    let d = tempfile::tempdir().expect("a folder");
    let private = SharedPrivate::default();
    let end = |clean: bool| {
        let (dir, private) = (d.path().to_path_buf(), private.clone());
        let lost = std::thread::spawn(move || {
            let mut w = watch(&dir, &private, Live::default());
            if clean {
                w.end_clean();
            }
            panic!("a test");
        });
        assert!(lost.join().is_err());
    };
    end(true);
    assert!(running_files(d.path()).is_empty(), "the app knew this end");
    end(false);
    let text = format!("{}{}\nPanic: here", crash::PROCESS, std::process::id());
    std::fs::write(d.path().join(crash::CRASH_FILE), text).expect("a file");
    let found = find(d.path(), &private, &mut Vec::new());
    assert_eq!(found.len(), 1);
    let text = std::fs::read_to_string(&found[0]).expect("the report");
    assert!(text.contains("Likely cause: an error in Terrane"), "{text}");
    assert!(text.contains("Panic: here"), "{text}");
}

#[test]
fn a_damaged_state_gives_a_report_and_a_new_empty_one_waits() {
    let d = tempfile::tempdir().expect("a folder");
    let private = SharedPrivate::default();
    std::fs::write(d.path().join("running-5-1.json"), "{\"vers").expect("a file");
    std::fs::write(d.path().join("running-6-1.json"), "").expect("a file");
    let found = find(d.path(), &private, &mut Vec::new());
    assert_eq!(found.len(), 1);
    let text = std::fs::read_to_string(&found[0]).expect("the report");
    assert!(text.contains("The last state cannot be read."), "{text}");
    assert_eq!(running_files(d.path()).len(), 1, "it can start just now");
}

#[test]
fn only_the_newest_reports_stay() {
    let d = tempfile::tempdir().expect("a folder");
    for pid in 0..15 {
        write_report(d.path(), "x", 10 + pid).expect("a report");
    }
    let n = std::fs::read_dir(d.path()).expect("the folder").count();
    assert_eq!(n, KEEP);
}

#[test]
fn the_log_line_about_a_build_names_the_signal() {
    let end = BuildEnd {
        signal: Some(9),
        code: None,
        report: "the facts".into(),
    };
    assert_eq!(
        build_line(&end),
        "The build ended without a result. The system or another program stopped it (SIGKILL, 9)."
    );
}

#[test]
fn the_report_about_a_run_has_the_build_that_ran() {
    let d = tempfile::tempdir().expect("a folder");
    let (logs, builds) = (d.path().join("logs"), d.path().join("builds"));
    std::fs::create_dir_all(&logs).expect("a folder");
    std::fs::create_dir_all(&builds).expect("a folder");
    let run = state(77);
    leave(&logs, &run);
    for (app, n) in [(77, 1), (5, 2)] {
        let line = serde_json::json!({"t": 0.0, "fact": "start", "app": app, "at": run.started + 9.0, "size": [64 * n, 64]});
        let name = format!("terrane-build-2027010100000{n}-{app}.jsonl");
        std::fs::write(builds.join(name), format!("{line}\n")).expect("facts");
    }
    let crash = format!("{}5\nPanic: here", crash::PROCESS);
    std::fs::write(logs.join(crash::CRASH_FILE), crash).expect("a file");
    let found = find_all(&logs, &SharedPrivate::default());
    assert_eq!(
        found,
        Found { runs: 1, builds: 1 },
        "the other build has its own report"
    );
    let other = builds.join("terrane-build-20270101000002-5.txt");
    let other = std::fs::read_to_string(other).expect("the report");
    assert!(other.contains("Panic: here"), "one file to send: {other}");
    let report = std::fs::read_dir(&logs)
        .expect("logs")
        .flatten()
        .find(|e| e.path().extension().is_some_and(|x| x == "txt"))
        .expect("a report");
    let text = std::fs::read_to_string(report.path()).expect("the report");
    assert!(
        text.contains("The build that ran") && text.contains("64 x 64 px"),
        "{text}"
    );
    assert!(!text.contains("128 x 64 px"));
}

#[test]
fn a_signal_that_the_start_of_the_app_ignores_stays_ignored() {
    // `nohup`: bit 0 is signal 1
    let status = "SigBlk:\t0000000000000000\nSigIgn:\t0000000000001001\nSigCgt:\t0\n";
    assert!(ignored(status, 1) && ignored(status, 13));
    assert!(!ignored(status, 2) && !ignored(status, 15));
    assert!(!ignored("", 1));
}
