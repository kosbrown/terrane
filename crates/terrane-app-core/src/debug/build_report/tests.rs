//! From the facts to the report: each way in which a build can end.

use super::store::{self, KEEP, PREFIX};
use super::*;
use crate::debug::private::{self, SharedPrivate};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const GB: u64 = 1 << 30;

fn fact(t: f64, what: What) -> String {
    serde_json::to_string(&Fact { t, what }).expect("a line")
}

fn memory(t: f64, build: u64, free: u64) -> String {
    let m = Sample {
        build,
        app: GB,
        free: Some(free),
        total: Some(64 * GB),
        ..Sample::default()
    };
    fact(t, What::Memory(m))
}

/// The lines of a build until its second 120: two nodes ran, one runs.
fn lines(resume: bool) -> Vec<String> {
    let start = Start {
        version: "1.2.9".into(),
        boot: "a boot".into(),
        app: 77,
        at: 1_800_000_000.0,
        size: [8192, 4096],
        resume,
        system: vec!["Terrane 1.2.9 (release build)".into()],
        settings: vec![("Threads".into(), "20".into())],
        nodes: vec![
            (1, "noise".into(), "Noise".into()),
            (2, "erosion".into(), "Erosion".into()),
        ],
    };
    let plan = Plan {
        tiles: 4,
        layers: 2,
        tile: 2048,
        seconds: Some(60.0),
        memory_peak: Some(20 * GB),
        ..Plan::default()
    };
    let phase = |p: &str| What::Phase { phase: p.into() };
    vec![
        fact(0.0, What::Start(Box::new(start))),
        fact(0.1, What::Process { pid: 99 }),
        fact(0.2, phase("load")),
        fact(1.0, phase("plan")),
        fact(1.5, What::Plan(plan)),
        fact(2.0, phase("sweep")),
        fact(2.0, What::Begin { node: 1 }),
        memory(3.0, 2 * GB, 40 * GB),
        fact(12.0, What::Ran { node: 1, s: 10.0 }),
        fact(12.0, What::Begin { node: 2 }),
        memory(12.5, 2 * GB, 40 * GB),
        memory(60.0, 30 * GB, 20 * GB),
        memory(120.0, 31 * GB, 19 * GB),
    ]
}

fn done(t: f64, outcome: &str, message: &str) -> String {
    let (outcome, message) = (outcome.into(), message.into());
    let d = Done {
        outcome,
        message,
        ..Done::default()
    };
    fact(t, What::Done(d))
}

fn end(t: f64, signal: Option<i32>, code: Option<i32>) -> String {
    let e = End {
        signal,
        code,
        ..End::default()
    };
    fact(t, What::End(e))
}

fn report_of(lines: &[String]) -> (Facts, String) {
    let f = Facts::read(&lines.join("\n"));
    let text = text::report(&f);
    (f, text)
}

fn has(text: &str, all: &[&str]) {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    for want in all {
        assert!(flat.contains(want), "{want} in\n{text}");
    }
}

#[test]
fn a_complete_build_has_its_steps_nodes_and_memory() {
    let mut l = lines(false);
    l.push(fact(130.0, What::Ran { node: 2, s: 118.0 }));
    l.push(fact(
        130.0,
        What::Tiles {
            done: 2,
            total: 8,
            skipped: 0,
        },
    ));
    l.push(fact(
        140.0,
        What::Short {
            runs: vec![(1, 30, 5.0)],
        },
    ));
    l.push(fact(
        140.0,
        What::Tiles {
            done: 8,
            total: 8,
            skipped: 0,
        },
    ));
    l.push(memory(141.0, 8 * GB, 30 * GB));
    l.push(fact(
        150.0,
        What::Phase {
            phase: "export".into(),
        },
    ));
    l.push(done(160.0, "complete", ""));
    let e = End {
        code: Some(0),
        files: vec![("png".into(), 3 << 20)],
        ..End::default()
    };
    l.push(fact(161.0, What::End(e)));
    let (f, text) = report_of(&l);
    assert_eq!(f.ending(), Ending::Complete);
    let names: Vec<_> = f.steps.iter().map(|s| (s.name, s.seconds)).collect();
    assert_eq!(names[2], (PREPARE, 128.0));
    assert_eq!(names[3], ("Tiles", 20.0));
    assert_eq!(names[4].0, "Files");
    assert_eq!((f.steps[2].build, f.steps[3].build), (31 * GB, 8 * GB));
    assert_eq!((f.nodes[&1].runs, f.nodes[&1].seconds), (31, 15.0));
    assert_eq!((f.nodes[&1].build, f.nodes[&2].build), (8 * GB, 31 * GB));
    assert_eq!(f.slowest()[0].0, 2);
    has(
        &text,
        &[
            "Result: The build is complete.",
            "Time: 2 min 41 s",
            "Most memory: build 31.0 GiB, app 1.0 GiB",
            "Lowest free memory: 19.0 GiB of 64.0 GiB",
            "Image size: 8192 x 4096 px",
            "Time 1 min 00 s 2 min 41 s",
            "Expected Real",
            "Memory of the build 20.0 GiB 31.0 GiB",
            "Prepare, first tile 0:00:02 2 min 08 s 31.0 GiB 19.0 GiB",
            "Tiles: 4 of 4 ready, the last one at 0:02:20",
            "Nodes, first to last tile",
            "1 min 58 s 1 31.0 GiB Erosion (node 2, erosion)",
            "3 MiB png",
            "Swap: not used.",
        ],
    );
    assert!(!text.contains("Likely cause"), "{text}");
    assert!(View::of(&f).cause.is_none());
}

/// A frame can have the name "Outputs": its name is private, the word of the report is not.
#[test]
fn a_private_name_takes_no_word_of_the_report_out() {
    let mut l = lines(false);
    l.push(fact(
        121.0,
        What::Note {
            text: "Lonely Hill is ready".into(),
        },
    ));
    let private = SharedPrivate::default();
    private::with(&private, |p| {
        p.word("Settings");
        p.word("Lonely Hill");
    });
    let (facts, _) = report_of(&l);
    let text = super::text::report(&facts.without_names(&private));
    has(&text, &["Settings --------", "<removed> is ready"]);
}

#[test]
fn a_cancelled_build_has_no_cause() {
    let mut l = lines(false);
    l.push(fact(121.0, What::Cancel));
    l.push(done(122.0, "cancelled", "cancelled"));
    l.push(end(122.0, None, Some(2)));
    let (f, text) = report_of(&l);
    assert_eq!(f.ending(), Ending::Cancelled);
    has(
        &text,
        &[
            "The user cancelled the build. 0 of 4 tiles were ready.",
            "Erosion (node 2, erosion) (not ready)",
        ],
    );
    assert!(!text.contains("Likely cause"), "{text}");
    // a build that did not listen was ended by a signal
    let n = l.len();
    l.drain(n - 2..);
    l.push(end(130.0, Some(9), None));
    assert_eq!(report_of(&l).0.ending(), Ending::Cancelled);
}

#[test]
fn a_stop_by_the_memory_guard_says_so() {
    let mut l = lines(false);
    l.push(memory(121.0, 58 * GB, GB));
    let why = "The computer had only 1.0 GiB of free memory left.";
    l.push(done(122.0, "stopped", why));
    l.push(done(122.0, "failed", "the build stopped"));
    l.push(end(122.0, None, Some(1)));
    let (f, text) = report_of(&l);
    assert_eq!(f.ending(), Ending::Stopped);
    has(
        &text,
        &[
            "Likely cause: too little memory. Only 1.0 GiB of 64.0 GiB was free. Terrane stopped",
            why,
            "Then click Resume. If this does not help, build a smaller image.",
        ],
    );
    assert!(View::of(&f).cause.is_some_and(|c| c.told));
    // the memory of a graphics card is not the memory of the computer
    let n = l.len();
    l.drain(n - 3..);
    l.push(done(122.0, "stopped", "A GPU kernel failed."));
    l.push(end(122.0, None, Some(1)));
    has(
        &report_of(&l).1,
        &["Likely cause: A GPU kernel failed. Also possible: too little memory."],
    );
}

#[test]
fn a_sigkill_names_the_memory_only_when_the_facts_show_it() {
    let killed = |more: &[String]| {
        let mut l = lines(false);
        l.extend_from_slice(more);
        l.push(end(125.0, Some(9), None));
        report_of(&l)
    };
    let (f, text) = killed(&[]);
    assert_eq!(f.ending(), Ending::Killed);
    has(
        &text,
        &[
            "(SIGKILL, 9)",
            "Likely cause: not known.",
            "In the last 30 s, at least 19.0 GiB of 64.0 GiB was free.",
            "step Prepare, first tile, for 2 min 03 s; running: Erosion (node 2, erosion)",
            "Click Resume. If the build stops again, send this report to the developer.",
            "Expected Until the stop",
            "End of the build process: signal SIGKILL, 9",
        ],
    );
    let (_, text) = killed(&[memory(124.0, 60 * GB, GB)]);
    has(
        &text,
        &[
            "Likely cause: too little memory. Only 1.0 GiB of 64.0 GiB was free. The build had 60.0 GiB",
        ],
    );
    let (_, text) = killed(&[
        memory(121.0, 32 * GB, 18 * GB),
        memory(124.0, 46 * GB, 5 * GB),
    ]);
    has(
        &text,
        &["rose by 15.0 GiB in the last 5 seconds, and 5.0 GiB was free"],
    );
    let mut l = lines(false);
    let e = End {
        signal: Some(9),
        kills: Some(1),
        ..End::default()
    };
    l.push(fact(125.0, What::End(e)));
    has(
        &report_of(&l).1,
        &["too little memory. The system stopped a program to get memory."],
    );
}

/// The system needs time to take the memory of a large process back. What is read in that time
/// says nothing about the cause.
#[test]
fn a_look_after_the_kill_does_not_hide_the_cause() {
    for (top, want) in [
        (
            memory(124.0, 60 * GB, GB),
            "too little memory. Only 1.0 GiB of 64.0 GiB was free. The build had 60.0 GiB",
        ),
        (memory(124.0, 48 * GB, 12 * GB), "rose by 17.0 GiB"),
    ] {
        let mut l = lines(false);
        l.push(memory(121.0, 31 * GB, 20 * GB));
        l.push(top);
        l.push(memory(125.0, 0, 30 * GB));
        l.push(memory(126.0, 0, 55 * GB));
        l.push(end(126.5, Some(9), None));
        has(&report_of(&l).1, &[want]);
    }
    let mut l = lines(false);
    l.push(memory(124.0, 32 * GB, 6 * GB));
    l.push(end(126.5, Some(9), None));
    has(
        &report_of(&l).1,
        &["not known, but too little memory is possible. Only 6.0 GiB of 64.0 GiB was free."],
    );
}

/// A kill for memory long before the end was of another program.
#[test]
fn only_a_kill_near_the_end_counts() {
    let killed = |t: f64| {
        let m = Sample {
            build: 9 * GB,
            free: Some(50 * GB),
            total: Some(64 * GB),
            kills: Some(1),
            ..Sample::default()
        };
        let mut l = lines(false);
        l.push(fact(t, What::Memory(m)));
        l.push(memory(200.0, 9 * GB, 50 * GB));
        l.push(end(201.0, Some(9), None));
        report_of(&l).1
    };
    has(&killed(125.0), &["Likely cause: not known. In the last"]);
    has(&killed(190.0), &["The system stopped a program to get"]);
}

/// SIGTERM ends the build process like a cancel, but the user did nothing.
#[test]
fn a_stop_from_outside_is_no_cancel_of_the_user() {
    let mut l = lines(false);
    l.push(done(122.0, "cancelled", "cancelled"));
    l.push(end(122.0, None, Some(2)));
    let (f, text) = report_of(&l);
    assert!(f.ending().is_bad());
    has(
        &text,
        &[
            "Result: The system or another program asked the build to stop. 0 of 4",
            "Likely cause: not known.",
        ],
    );
}

#[test]
fn the_memory_goes_to_the_node_and_the_step_that_had_it() {
    let work = |node: u64, s: f64| What::Work {
        nodes: vec![(node, s)],
    };
    let mut l = lines(false);
    // erosion had 40 GB and ended; then noise worked
    l.push(fact(120.8, work(2, 0.8)));
    l.push(fact(120.8, What::Peak { build: 40 * GB }));
    l.push(fact(120.9, What::Begin { node: 1 }));
    l.push(fact(121.0, work(1, 0.2)));
    l.push(memory(121.0, 10 * GB, 20 * GB));
    l.push(end(121.0, Some(9), None));
    let (f, text) = report_of(&l);
    assert_eq!((f.nodes[&2].build, f.nodes[&1].build), (40 * GB, 10 * GB));
    assert_eq!(f.steps[2].build, 40 * GB);
    assert_eq!(f.memory.last().map(|m| m.memory.build), Some(40 * GB));
    assert!(f.knows_work());
    has(&text, &["Nodes, the slowest first"]);
}

#[test]
fn the_newest_events_stay() {
    let mut l = lines(false);
    for i in 0..300 {
        let text = format!("notice {i}.");
        l.push(fact(121.0, What::Note { text }));
    }
    let (f, text) = report_of(&l);
    assert_eq!(f.events.len(), 200);
    has(&text, &["notice 0.", "notice 299.", "100 older events"]);
}

#[test]
fn a_build_of_variants_says_which_one_ran() {
    let mut l = lines(false);
    let plan = Plan {
        tiles: 4,
        seconds: Some(60.0),
        ..Plan::default()
    };
    l.push(fact(121.0, What::Variant { index: 3, count: 3 }));
    l.push(fact(121.0, What::Plan(plan)));
    l.push(end(130.0, Some(9), None));
    has(
        &report_of(&l).1,
        &[
            "It was variant 3 of 3. 0 of 4 tiles were ready.",
            "Time 3 min 00 s 2 min 10 s",
            "Tiles of variant 3: 0 of 4 ready",
        ],
    );
}

#[test]
fn a_resume_says_what_was_ready() {
    let mut l = lines(true);
    l.push(fact(
        121.0,
        What::Tiles {
            done: 4,
            total: 8,
            skipped: 4,
        },
    ));
    let (f, text) = report_of(&l);
    assert_eq!(f.ending(), Ending::Running);
    assert_eq!(f.step().map(|s| s.name), Some(PREPARE), "no new tile");
    has(
        &text,
        &[
            "Ready before: 2 tiles of an earlier build",
            "2 of them before this build",
            "Erosion (node 2, erosion) (runs now)",
        ],
    );
}

fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    std::fs::create_dir_all(dir).expect("a folder");
    let path = dir.join(format!("{PREFIX}{name}.jsonl"));
    std::fs::write(&path, text).expect("a file");
    path
}

/// The app stopped in the middle, and its last line is not whole.
#[test]
fn the_next_start_makes_a_report_of_a_build_without_an_end() {
    let d = tempfile::tempdir().expect("a folder");
    let private = SharedPrivate::default();
    private::with(&private, |p| p.word("Emma"));
    let log = What::Log {
        text: "a line of Emma".into(),
    };
    let text = format!(
        "{}\n{}\n{{\"t\":121.0,\"fact\":\"mem",
        lines(false).join("\n"),
        fact(120.5, log)
    );
    let path = write(d.path(), "20270101000000-77", &text);
    let lost = store::recover(d.path(), &private);
    assert_eq!(lost.len(), 1);
    assert_eq!(lost[0].app, 77);
    let text = std::fs::read_to_string(&lost[0].path).expect("the report");
    has(
        &text,
        &[
            "The app or the computer stopped during the build.",
            "the computer stopped or started again during the build",
            "Lines of the facts that cannot be read: 1",
            "a line of <removed>",
            "Time: 2 min",
        ],
    );
    assert!(store::recover(d.path(), &private).is_empty(), "one time");
    // a full disk left an empty report: it is made again, and no app was lost
    let ended = format!("{}\n{}", lines(false).join("\n"), end(121.0, None, Some(1)));
    let other = write(d.path(), "20270101000001-77", &ended).with_extension("txt");
    std::fs::write(&other, "").expect("a file");
    assert!(store::recover(d.path(), &private).is_empty());
    assert!(std::fs::metadata(&other).is_ok_and(|m| m.len() > 0));
    std::fs::remove_file(other.with_extension("jsonl")).expect("one less");
    // the facts have an end now, after the broken line
    let facts = Facts::read(&std::fs::read_to_string(path).expect("facts"));
    assert_eq!((facts.ending(), facts.damaged), (Ending::Lost, 1));
    let all = store::earlier(d.path());
    assert_eq!((all.len(), all[0].memory), (1, 31 * GB));
}

fn recorder(dir: &Path, private: &SharedPrivate) -> Arc<Recorder> {
    let start = Start {
        size: [64, 64],
        nodes: vec![(1, "noise".into(), "Noise".into())],
        settings: vec![("Profile".into(), "Emma".into())],
        ..Start::default()
    };
    Recorder::new(Some(dir.into()), dir, private.clone(), start)
}

#[test]
fn a_build_that_runs_has_its_facts_in_the_file_and_a_report_at_its_end() {
    let d = tempfile::tempdir().expect("a folder");
    let dir = d.path().join("builds");
    let private = SharedPrivate::default();
    private::with(&private, |p| p.word("Emma"));
    // old builds, and a file of the user
    for i in 0..KEEP + 5 {
        let text = format!("{}\n{}", lines(false).join("\n"), end(121.0, None, Some(1)));
        let path = write(&dir, &format!("202501010000{i:02}-5"), &text);
        std::fs::write(path.with_extension("txt"), "old").expect("a report");
    }
    std::fs::write(dir.join("my notes.txt"), "x").expect("a file");
    let r = recorder(&dir, &private);
    r.begin();
    r.started(std::process::id());
    r.line(r#"{"event":"phase","phase":"sweep"}"#);
    r.line(r#"{"event":"start","tiles":1,"layers":1,"tile":64,"threads":2,"backend":"cpu","estimate_seconds":1.5}"#);
    r.line(r#"{"event":"notice","message":"Emma has a notice"}"#);
    r.line(r#"{"event":"pause","free":5}"#);
    r.line(r#"{"event":"nodes","nodes":[[1,"running",40]]}"#);
    // longer than one look at the memory
    std::thread::sleep(Duration::from_millis(1300));
    assert!(store::recover(&dir, &private).is_empty(), "it is locked");
    let newest = |kind: &str| {
        let all = std::fs::read_dir(&dir).expect("the folder").flatten();
        let all = all.map(|e| e.path()).filter(|p| {
            p.extension().is_some_and(|e| e == kind) && p.to_string_lossy().contains(PREFIX)
        });
        let mut all: Vec<_> = all.collect();
        all.sort();
        (all.len(), all.pop().expect("a file"))
    };
    let (n, path) = newest("jsonl");
    assert_eq!(n, KEEP);
    assert_eq!(newest("txt").0, KEEP - 1);
    assert!(dir.join("my notes.txt").exists());
    let facts = Facts::read(&std::fs::read_to_string(&path).expect("facts"));
    assert_eq!(facts.ending(), Ending::Running);
    assert!(facts.memory.iter().any(|m| m.memory.build > 0), "{facts:?}");
    assert_eq!(facts.ran_at(facts.memory.last().expect("one")), [(1, 40)]);
    assert!(r.view().is_some_and(|v| v.nodes[0].id == 1));
    r.cancel();
    r.line(r#"{"event":"error","message":"cancelled","exit_code":2}"#);
    let code = Some(2);
    r.end(End {
        code,
        ..End::default()
    });
    // the second end is none
    r.closed();
    let text = std::fs::read_to_string(newest("txt").1).expect("the report");
    assert_eq!(text, r.report());
    has(
        &text,
        &[
            "Result: The user cancelled the build.",
            "<removed> has a notice",
            "pause: free 5",
            "Profile: <removed>",
            "code 2",
        ],
    );
    assert!(!text.contains("Emma"));
}

#[test]
fn an_app_that_closes_ends_the_report_and_a_panic_does_not() {
    let d = tempfile::tempdir().expect("a folder");
    let private = SharedPrivate::default();
    let r = recorder(d.path(), &private);
    r.begin();
    r.closed();
    assert!(r.report().contains("The user closed Terrane"));
    let r = recorder(d.path(), &private);
    r.begin();
    struct Close(Arc<Recorder>);
    impl Drop for Close {
        fn drop(&mut self) {
            self.0.closed();
        }
    }
    let close = Close(r.clone());
    let lost = std::thread::spawn(move || {
        let _close = close;
        panic!("a test");
    });
    assert!(lost.join().is_err());
    assert_eq!(r.view().map(|v| v.ending), Some(Ending::Running));
    r.end(End::default());
}
