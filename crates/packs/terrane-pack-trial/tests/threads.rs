//! Thread-count determinism of every trial node through the parallel executor (the job
//! scheduler) and the tiled request mode, at 1, 2, 3, 4 and 7 threads (plan 2.9). Rule 2 of the
//! conformance harness covers the reference executor; this file covers the scheduler path,
//! where jobs finish in a different order for every thread count.
//!
//! Added by the M0 threads verifier.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use terrane_core::data::Data;
use terrane_core::eval::exec::ParallelExecutor;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::tiled::{self, TiledOpts};
use terrane_core::field::Field;
use terrane_core::graph::PortRef;
use terrane_core::params::Params;
use terrane_core::region::Region;

const THREADS: [u32; 5] = [1, 2, 3, 4, 7];

/// The value of `d` as something compared by bits (`-0.0`, `+0.0` and NaN payloads differ).
fn key(d: &Data) -> Vec<String> {
    let f = |x: &Field| {
        let h = x.data().iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| {
            (h ^ u64::from(v.to_bits())).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{:?} {} {h:016x}", x.region, x.channels)
    };
    match d {
        Data::Field(x) => vec![f(x)],
        Data::Masks(m) => m
            .maps
            .iter()
            .map(|(k, x)| format!("{k}: {}", f(x)))
            .collect(),
        Data::Paths(p) => vec![format!("{p:?}")],
        Data::Points(p) => vec![format!("{p:?}")],
    }
}

#[test]
fn every_trial_node_gives_the_same_bits_through_the_scheduler_and_tiles() {
    let reg = common::registry();
    let exec = ParallelExecutor::new(Arc::new(common::engine()));
    let region = Region::on_grid(16.0, 37, 61, 300, 260);
    let mut checked = 0;
    for spec in reg.iter().map(|n| n.spec()) {
        if !spec.type_id.starts_with("trial.") {
            continue;
        }
        let (g, id) = common::graph_for(spec, Params::new());
        for o in spec.outputs {
            let target = PortRef::new(id, o.id);
            let mut direct_first: Option<Vec<String>> = None;
            let mut tiled_first: Option<Vec<String>> = None;
            for t in THREADS {
                let opts = EvalOpts {
                    threads: Some(t),
                    bypass_cache: true,
                    ..EvalOpts::build(256)
                };
                let direct = exec
                    .evaluate(&g, &target, region, &opts, &CancelToken::new())
                    .result
                    .unwrap_or_else(|e| panic!("{} `{}` at {t} threads: {e}", spec.type_id, o.id));
                let k = key(&direct);
                match &direct_first {
                    None => direct_first = Some(k),
                    Some(a) => assert_eq!(
                        a, &k,
                        "{} `{}`: {t} threads differ from 1 thread",
                        spec.type_id, o.id
                    ),
                }
                if matches!(direct, Data::Paths(_) | Data::Points(_)) {
                    continue;
                }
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
                let tk = key(&out.result.unwrap_or_else(|e| {
                    panic!("{} `{}` tiled at {t} threads: {e}", spec.type_id, o.id)
                }));
                match &tiled_first {
                    None => tiled_first = Some(tk),
                    Some(a) => assert_eq!(
                        a, &tk,
                        "{} `{}` tiled: {t} threads differ from 1 thread",
                        spec.type_id, o.id
                    ),
                }
            }
            checked += 1;
        }
    }
    assert!(checked >= 30, "{checked} outputs compared");
}
