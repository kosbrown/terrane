//! The fixed projects of the performance check load, run without a warning of the graph check, and
//! give a time for each node.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};
use terrane_core::eval::request::CancelToken;
use terrane_core::perf_check::{Board, CHECKS, Config, End, SIZES, run};
use terrane_core::registry::Registry;

fn config(sizes: &[u32]) -> Config {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    Config {
        reg: Arc::new(r),
        threads: 2,
        compute: None,
        sizes: sizes.to_vec(),
    }
}

#[test]
fn every_check_times_every_node_at_every_size() {
    let cfg = config(&[32, 64]);
    let board = Board::default();
    for c in &CHECKS {
        let p = c.project(&cfg.reg).expect(c.name);
        assert!(p.graph.check(&cfg.reg).is_empty(), "{}", c.name);
        let r = run(c, &cfg, &board, &CancelToken::new());
        assert_eq!(r.runs.len(), 2, "{}", r.table());
        for s in &r.runs {
            assert_eq!(s.end, End::Done, "{}", r.table());
            assert_eq!(s.nodes.len(), p.graph.nodes.len(), "{}", r.table());
            assert!(s.total_ms > 0.0 && s.highest > 0);
            assert!(s.nodes.iter().all(|n| !n.gpu));
        }
        let table = r.table();
        for word in ["32 px", "64 px", "Output", "CPU", "Total", "Highest memory"] {
            assert!(table.contains(word), "{word} in\n{table}");
        }
    }
    let names: Vec<_> = board.results().iter().map(|r| r.name).collect();
    assert_eq!(names, CHECKS.each_ref().map(|c| c.name));
    // a second run takes the place of the first
    run(&CHECKS[0], &cfg, &board, &CancelToken::new());
    assert_eq!(board.results().len(), CHECKS.len());
}

#[test]
fn a_running_check_says_what_it_does_and_stops() {
    let board = Arc::new(Board::default());
    assert!(board.start(vec![&CHECKS[4], &CHECKS[0]], config(&SIZES)));
    assert!(
        !board.start(vec![&CHECKS[0]], config(&SIZES)),
        "one at a time"
    );
    let end = Instant::now() + Duration::from_secs(60);
    while board.now().is_none_or(|n| n.running().is_empty()) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    let now = board.now().expect("it runs");
    assert_eq!((now.name, now.res), ("Everything", 512));
    assert!(now.count().1 > 10);
    board.cancel();
    while board.is_running() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!board.is_running() && board.now().is_none());
    let results = board.results();
    assert_eq!(results.len(), 1, "the next check did not start");
    assert_eq!(results[0].runs[0].end, End::Cancelled);
}
