//! The squares of a running preview through the engine bridge: counts and states while the
//! request runs, a new request, a failure, a cancel and a build.

#[path = "common/gate_nodes.rs"]
mod gate_nodes;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gate_nodes::{OPEN, OPEN_PX, SERIAL};
use terrane_app_core::engine_bridge::EngineBridge;
use terrane_app_core::squares::{NodeSquare, SHOW_AFTER, SHOW_AT_LEAST};
use terrane_app_core::state::document::Document;
use terrane_app_core::state::prefs::{PerfPrefs, PreviewPrefs};
use terrane_core::eval::progress::NodeRun;
use terrane_core::eval::threads::ThreadSetting;
use terrane_core::graph::{GraphDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;

const WAIT: Duration = Duration::from_secs(30);

fn bridge(res_cap: u32) -> EngineBridge {
    let mut r = Registry::new();
    gate_nodes::register(&mut r);
    let mut b = EngineBridge::new(Arc::new(r));
    b.set_cores(4);
    let preview = PreviewPrefs {
        res_cap,
        ..PreviewPrefs::default()
    };
    let perf = PerfPrefs {
        threads: ThreadSetting::Count(3),
        ..PerfPrefs::default()
    };
    b.set_prefs(&perf, &preview);
    b
}

fn doc(g: GraphDoc) -> Document {
    let mut d = Document::new("t");
    d.project.graph = g;
    d
}

fn request(b: &mut EngineBridge, d: &Document, target: NodeId) {
    b.request_preview(d, Some(PortRef::new(target, "height")), false)
        .expect("a request");
}

/// The squares after the delay, once `ok` holds for them.
fn wait(b: &mut EngineBridge, ok: impl Fn(&[NodeSquare]) -> bool) -> Vec<NodeSquare> {
    let end = Instant::now() + WAIT;
    loop {
        b.poll();
        let now = Instant::now();
        if let Some(s) = b.node_squares(now, false).filter(|s| ok(s)) {
            return s;
        }
        assert!(now < end, "{:?}", b.node_squares(now, false));
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn count(s: &[NodeSquare], run: NodeRun) -> usize {
    s.iter().filter(|n| n.0 == run).count()
}

#[test]
fn the_squares_count_the_nodes_that_run_and_the_finished_ones() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    OPEN.store(5, Ordering::SeqCst);
    let mut b = bridge(64);
    let (g, ids) = gate_nodes::graph(11);
    let mut d = doc(g);
    let start = Instant::now();
    request(&mut b, &d, ids[10]);
    while start.elapsed() < SHOW_AFTER - Duration::from_millis(40) {
        b.poll();
        assert_eq!(b.node_squares(Instant::now(), true), None, "too early");
        std::thread::sleep(Duration::from_millis(5));
    }
    let s = wait(&mut b, |s| {
        count(s, NodeRun::Done) == 5 && count(s, NodeRun::Running) > 0
    });
    assert_eq!(s.len(), 11);
    assert!(count(&s, NodeRun::Running) <= 3, "one for each strand");
    assert_eq!(count(&s, NodeRun::Failed), 0);
    let mut categories: Vec<&str> = s.iter().map(|n| n.1).collect();
    assert_eq!(categories.last(), Some(&"output"), "the target is last");
    categories.sort();
    categories.dedup();
    assert_eq!(categories.len(), 10);
    // while a build runs its line is there, not the squares
    b.set_build_running(true);
    assert_eq!(b.node_squares(Instant::now(), true), None);
    b.set_build_running(false);

    // another request: only the changed node and what is after it run
    let last = d.project.graph.nodes.get_mut(&ids[10]).expect("node");
    last.params.set("order", ParamValue::Int(100));
    request(&mut b, &d, ids[10]);
    OPEN.store(5, Ordering::SeqCst);
    let s = wait(&mut b, |s| {
        s.len() < 11 && count(s, NodeRun::Done) == 5 && count(s, NodeRun::Running) > 0
    });
    assert_eq!(s.len(), 6, "five results come from the cache");
    assert!(matches!(s.last(), Some((NodeRun::Running, "output", _))));
    OPEN.store(1000, Ordering::SeqCst);
    assert!(b.wait_idle(WAIT));
    // finished: full for a moment in a window, gone for the automation
    let now = Instant::now();
    let after = b.node_squares(now, true);
    assert!(after.is_none_or(|s| s.iter().all(|n| n.0 == NodeRun::Done)));
    assert_eq!(b.node_squares(now, false), None);
    assert_eq!(b.node_squares(now + SHOW_AT_LEAST, true), None);
}

#[test]
fn a_failure_is_shown_while_other_nodes_run_and_a_cancel_ends_the_squares() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    OPEN.store(4, Ordering::SeqCst);
    let mut b = bridge(64);
    let (mut g, ids) = gate_nodes::graph(11);
    let bad = g.nodes.get_mut(&ids[4]).expect("node");
    bad.params.set("fail", ParamValue::Bool(true));
    let d = doc(g);
    request(&mut b, &d, ids[10]);
    let s = wait(&mut b, |s| {
        count(s, NodeRun::Running) > 0 && count(s, NodeRun::Failed) > 0
    });
    assert_eq!(count(&s, NodeRun::Done), 3);
    b.cancel();
    assert_eq!(b.node_squares(Instant::now(), true), None);
    b.poll();
    assert_eq!(b.node_squares(Instant::now(), true), None);
}

#[test]
fn the_next_rung_has_squares_of_its_own() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    OPEN.store(1000, Ordering::SeqCst);
    // the first rung is quick, the second one waits
    OPEN_PX.store(256, Ordering::SeqCst);
    let mut b = bridge(512);
    let (g, ids) = gate_nodes::graph(3);
    let d = doc(g);
    request(&mut b, &d, ids[2]);
    let s = wait(&mut b, |s| count(s, NodeRun::Running) == 1);
    assert_eq!(b.latest().map(|r| r.res), Some(256));
    assert_eq!((s.len(), count(&s, NodeRun::Done)), (3, 0));
    OPEN_PX.store(i64::MAX, Ordering::SeqCst);
    assert!(b.wait_idle(WAIT));
    assert_eq!(b.latest().map(|r| r.res), Some(512));
}

/// A build is another process: it tells its nodes, and they show at once.
#[test]
fn a_build_has_squares_too() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    OPEN.store(1000, Ordering::SeqCst);
    OPEN_PX.store(i64::MAX, Ordering::SeqCst);
    let mut b = bridge(64);
    let (g, ids) = gate_nodes::graph(3);
    let d = doc(g);
    request(&mut b, &d, ids[2]);
    assert!(b.wait_idle(WAIT));
    let now = Instant::now();
    let nodes = [
        (ids[0], NodeRun::Done, 100),
        (ids[1], NodeRun::Running, 40),
        (ids[2], NodeRun::Waiting, 0),
    ];
    b.cancel();
    b.set_build_nodes(&nodes);
    assert_eq!(b.node_squares(now, false), None, "no build runs");
    b.set_build_running(true);
    assert_eq!(b.node_squares(now, false), None, "not known yet");
    b.set_build_nodes(&nodes);
    let s = b.node_squares(now, false).expect("the nodes of the build");
    assert_eq!((s.len(), (s[1].0, s[1].2)), (3, (NodeRun::Running, 40)));
    assert!(s.iter().all(|n| !n.1.is_empty()), "each has its category");
    b.set_build_running(false);
    assert_eq!(b.node_squares(now, false), None);
}
