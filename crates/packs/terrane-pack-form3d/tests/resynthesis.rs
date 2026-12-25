//! HL26: Terrain Resynthesis through the conformance harness and the engine (definition of done
//! of plan.json HL26):
//!
//! - conformance rules 1-11 in the quick and the full tier (`TERRANE_TIER=full`), rule 3b
//!   included (the coarse-to-fine path of a Global node); rules 8 and 11 do not apply, and rule
//!   4 is the node's structural test at one layout (see `TerrainResynthesis::conformance`);
//! - the same bits at 1 and 4 threads and across tiles (rules 2 and 3, and an engine run here);
//! - no visible seam: the steps of the result are no steeper than the input's own.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use std::sync::Arc;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::Field;
use terrane_core::node::Node;
use terrane_core::params::{ParamValue, Params};
use terrane_pack_form3d::resynthesis::TerrainResynthesis;
use terrane_testkit::cfg::Tier;
use terrane_testkit::conformance::{Checker, Rule};
use terrane_testkit::fixtures::Terrain;

const TYPE_ID: &str = "form3d.terrain_resynthesis";

fn defaults() -> Params {
    Params::defaults(registry().spec(TYPE_ID).unwrap().params)
}

#[test]
fn terrain_resynthesis_passes_the_harness() {
    let node: Arc<dyn Node> = Arc::new(TerrainResynthesis);
    let rep = Checker::new(node).tier(Tier::from_env()).run();
    println!("Terrain Resynthesis\n{}", rep.summary());
    assert!(rep.is_ok(), "{}", rep.summary());
    for rule in [
        Rule::OutputSize,
        Rule::Determinism,
        Rule::TilesA,
        Rule::TilesB,
        Rule::Cancel,
        Rule::HiddenState,
        Rule::Finite,
        Rule::Bypass,
        Rule::DeclaredRegions,
    ] {
        assert!(rep.passed(rule), "rule {rule:?} did not run");
    }
}

/// The steps between x and y neighbours, sorted.
fn sorted_steps(f: &Field) -> Vec<f32> {
    let (w, h) = (f.region.w, f.region.h);
    let mut steps = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let here = f.get(x, y, 0).unwrap();
            if x > 0 {
                steps.push((here - f.get(x - 1, y, 0).unwrap()).abs());
            }
            if y > 0 {
                steps.push((here - f.get(x, y - 1, 0).unwrap()).abs());
            }
        }
    }
    steps.sort_by(f32::total_cmp);
    steps
}

#[test]
fn resynthesised_ridges_show_no_seam_and_match_at_1_and_4_threads() {
    let e = engine();
    let w = world(4096.0, 4096.0);
    let r = w.grid_region(256);
    let p = defaults().with("seed", ParamValue::Seed(3));
    let rig = rig(TYPE_ID, &p, Some(Terrain::Ridges));
    let at = |threads: u32| {
        let pool = EvalPool::new("hl26", threads, 0).unwrap();
        pool.install(|| eval(&e, &rig.doc, rig.node, "height", r, &w))
    };
    let one = at(1);
    assert!(one.bits_eq(&at(4)), "1 and 4 threads differ");
    let parts = tiled(&e, &rig.doc, rig.node, "height", r, &w);
    assert!(one.bits_eq(&parts), "tiles differ from the whole");
    let input = source(&e, Terrain::Ridges, r, &w);
    assert!(!one.bits_eq(&input), "the terrain was not reshuffled");
    let (got, want) = (sorted_steps(&one), sorted_steps(&input));
    let quantile = |v: &[f32], q: f64| v[((v.len() - 1) as f64 * q) as usize];
    for q in [0.5, 0.99, 0.999, 1.0] {
        println!(
            "step quantile {q}: result {:.2} m, input {:.2} m",
            quantile(&got, q),
            quantile(&want, q)
        );
    }
    assert!(quantile(&got, 0.999) <= quantile(&want, 0.999) * 1.25);
    assert!(quantile(&got, 1.0) <= quantile(&want, 1.0) * 1.5);
}
