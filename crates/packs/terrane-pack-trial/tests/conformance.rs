//! E1b: every trial node through the conformance harness (rules 1-11, tier from `TERRANE_TIER`),
//! at 1, 2, 3, 4 and 7 threads, and through the direct and the tiled request mode (E1c).
//!
//! `cargo test -p terrane-pack-trial --test conformance -- --nocapture` prints the reports;
//! `TERRANE_TIER=full` runs the full tier.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Instant;
use terrane_core::data::{Data, PortKind};
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::Field;
use terrane_core::graph::PortRef;
use terrane_core::node::ConformanceCfg;
use terrane_core::ops::par;
use terrane_core::params::Params;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::{Checker, Rule, check_pack};
use terrane_testkit::metrics::{field_diff, stream_overlap};
use terrane_testkit::sandbox::FilesMode;

#[test]
fn every_trial_node_passes_every_rule() {
    let tier = Tier::from_env();
    let t = Instant::now();
    let rep = check_pack(terrane_pack_trial::register, tier);
    println!("{}", rep.summary());
    println!("tier {tier:?}: {:.1} s", t.elapsed().as_secs_f64());
    rep.assert_ok();
    assert_eq!(rep.nodes.len(), 32);
    // Rule 6 really ran its file-write check on every node (a skipped check passes with a note
    // only; this keeps it from being switched off silently). `TERRANE_RULE6_FILES=off` skips it.
    if FilesMode::from_env() != FilesMode::Off {
        for n in &rep.nodes {
            let r6 = n.results.iter().find(|r| r.rule == Rule::HiddenState);
            let checked = r6.is_some_and(|r| {
                r.notes
                    .iter()
                    .any(|t| t.starts_with("no file written in the sandbox"))
            });
            assert!(
                checked,
                "rule 6 file-write check did not run:\n{}",
                n.summary()
            );
        }
    }
}

#[test]
fn every_trial_node_gives_the_same_bits_at_1_2_3_4_and_7_threads() {
    let mut reg = Registry::new();
    terrane_pack_trial::register(&mut reg);
    for n in reg.iter() {
        // Full tier: parameter set 0 at 1, 4, 2, 3 and 7 threads; set 1 at 1 and 4.
        let cfg = ConformanceCfg {
            param_sets_full: 2,
            ..n.conformance()
        };
        let r = Checker::new(n.clone())
            .tier(Tier::Full)
            .cfg(cfg)
            .only(&[Rule::Determinism])
            .run();
        assert!(r.is_ok(), "{}", r.summary());
        assert!(r.passed(Rule::Determinism), "{}", r.summary());
        let notes = &r.results[0].notes;
        assert!(notes.iter().any(|n| n.contains("[2, 3, 7]")), "{notes:?}");
    }
}

fn compare(a: &Data, b: &Data, tol: f32, what: &str) {
    let check = |x: &Field, y: &Field, name: &str| {
        let d = field_diff(x, y).unwrap();
        assert!(
            d.within(tol),
            "{what} `{name}`: direct and tiled differ by {:.3e} of the range (tolerance {tol:e})",
            d.rel_max()
        );
    };
    match (a, b) {
        (Data::Field(x), Data::Field(y)) => check(x, y, "field"),
        (Data::Masks(x), Data::Masks(y)) => {
            assert_eq!(x.keys().collect::<Vec<_>>(), y.keys().collect::<Vec<_>>());
            for (k, f) in &x.maps {
                check(f, y.get(k).unwrap(), k);
            }
        }
        _ => panic!("{what}: kinds differ"),
    }
}

#[test]
fn direct_and_tiled_requests_agree_for_every_node() {
    let reg = common::registry();
    let exec = ParallelExecutor::new(Arc::new(common::engine()));
    let region = Region::on_grid(16.0, 37, 61, 300, 260);
    let mut checked = 0;
    for spec in reg.iter().map(|n| n.spec()) {
        if !spec.type_id.starts_with("trial.") {
            continue;
        }
        let node = reg.get(spec.type_id).unwrap();
        let tol = node.conformance().tile_tol;
        let (g, id) = common::graph_for(spec, Params::new());
        // S = 256 for Global nodes: the 1024 request has one refine level (ratio 4)
        let opts = EvalOpts {
            threads: Some(3),
            ..EvalOpts::build(256)
        };
        for o in spec.outputs {
            if matches!(o.kind, PortKind::Path | PortKind::Points) {
                continue;
            }
            let target = PortRef::new(id, o.id);
            let direct = exec
                .evaluate(&g, &target, region, &opts, &CancelToken::new())
                .result
                .unwrap_or_else(|e| panic!("{} `{}` direct: {e}", spec.type_id, o.id));
            let topts = TiledOpts {
                tile_px: 128,
                force: true,
                ..TiledOpts::default()
            };
            let out = tiled::evaluate(
                &exec,
                &g,
                &target,
                region,
                &opts,
                &topts,
                &CancelToken::new(),
            );
            assert!(
                out.stats.tiles > 4,
                "{}: {} tiles",
                spec.type_id,
                out.stats.tiles
            );
            let t = out
                .result
                .unwrap_or_else(|e| panic!("{} `{}` tiled: {e}", spec.type_id, o.id));
            compare(&direct, &t, tol, spec.type_id);
            checked += 1;
        }
    }
    assert!(checked >= 30, "{checked} outputs compared");
}

#[test]
fn thermal_evaluates_two_regions_at_the_same_time() {
    let engine = common::engine();
    let (g, id) = common::graph_for(&terrane_pack_trial::thermal::SPEC, Params::new());
    let opts = EvalOpts::build(128);
    let target = PortRef::new(id, "height");
    let (ra, rb) = (
        Region::on_grid(32.0, 10, 20, 200, 150),
        Region::on_grid(32.0, 150, 100, 180, 200),
    );
    let run = |r: Region| {
        engine
            .evaluate_full(&g, &target, r, &opts, &CancelToken::new())
            .result
            .unwrap()
    };
    let (a, b) = par::join(|| run(ra), || run(rb));
    let (sa, sb) = (run(ra), run(rb));
    let f = |d: &Data| d.as_field().unwrap().clone();
    assert!(f(&a).bits_eq(&f(&sa)));
    assert!(f(&b).bits_eq(&f(&sb)));
    let overlap = Region::on_grid(32.0, 150, 100, 60, 70);
    assert!(
        f(&a)
            .crop(&overlap)
            .unwrap()
            .bits_eq(&f(&b).crop(&overlap).unwrap())
    );
}

/// The structural test of rule 4 for the Global trial node (contract 6.4): the deposit streams of
/// the whole world at S = 128, dilated by two cells, cover at least 80 % of those at S = 256.
#[test]
fn thermal_deposit_streams_overlap_between_two_resolutions() {
    use terrane_core::node::{Node, StructuralTest};
    let engine = common::engine();
    let node = terrane_pack_trial::thermal::TrialThermal;
    let Some(StructuralTest::StreamOverlap {
        output,
        threshold,
        dilate_cells,
        min_cover,
    }) = node.conformance().structural
    else {
        panic!("trial.thermal declares no structural test");
    };
    let mut covers = Vec::new();
    for iterations in [20i64, 40, 80] {
        let p = Params::new().with(
            "iterations",
            terrane_core::params::ParamValue::Int(iterations),
        );
        let (g, id) = common::graph_for(&terrane_pack_trial::thermal::SPEC, p);
        let target = PortRef::new(id, output);
        let run = |res: u32| {
            let opts = EvalOpts {
                bypass_cache: true,
                ..EvalOpts::build(res)
            };
            let r = opts.world.grid_region(res);
            engine
                .evaluate_full(&g, &target, r, &opts, &CancelToken::new())
                .result
                .unwrap()
                .as_field()
                .unwrap()
                .clone()
        };
        let (coarse, fine) = (run(128), run(256));
        let streams = fine.data().iter().filter(|v| **v > threshold).count();
        let frac = streams as f64 / fine.data().len() as f64;
        let mx = fine.data().iter().cloned().fold(0.0f32, f32::max);
        println!("iterations {iterations}: {streams} stream pixels ({frac:.3}), max {mx}");
        let cover = stream_overlap(&coarse, &fine, threshold, dilate_cells).unwrap();
        // the test is not vacuous: the fine result has streams, but not everywhere
        assert!(frac > 0.005 && frac < 0.5, "stream fraction {frac}");
        covers.push(cover);
    }
    println!("trial.thermal deposit stream cover 128 against 256: {covers:?}");
    for c in covers {
        assert!(c >= min_cover as f64, "cover {c} below {min_cover}");
    }
}
