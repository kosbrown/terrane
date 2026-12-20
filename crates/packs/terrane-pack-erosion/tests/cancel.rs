//! Cancel latency of every erosion node across the whole request (rule 5 with margin).
//!
//! The conformance harness cancels once, 20 ms after the start. Under CPU load that point moves
//! to other phases of the request, so one long stretch without a cancel check anywhere (the
//! B-spline copies of the tile phase were one: about 15 ms on one loaded thread) can break the
//! 100 ms bound. This test cancels at many points over the whole request, on one thread, and
//! asks for a latency well below the bound everywhere: at most 1/16 of the request time (plus
//! 2 ms) and at most half the bound of rule 5.
//!
//! Robust against load spikes: a latency counts as the smallest of a few tries at the same
//! delay. A stretch without a check gives a long latency every time; a spike of the machine only
//! once.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};
use terrane_core::data::PortKind;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, PortRef};
use terrane_core::node::Node;
use terrane_core::params::ParamValue;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_testkit::cfg::{TestSetup, Tier};
use terrane_testkit::conformance::CANCEL_WITHIN;
use terrane_testkit::fixtures::{self, Terrain, source_type};

/// Cancel points per request.
const POINTS: u32 = 20;
/// Tries per cancel point (only while above the bound); the smallest latency counts.
const TRIES: u32 = 3;

/// The worst latency (smallest of `TRIES` per point) and its delay, over `POINTS` cancel points
/// spread across one uncancelled request of the harness set-up, on one thread.
// The request runs on its own thread while this one cancels it, as rule 5 of the harness does.
#[allow(clippy::disallowed_methods)]
fn worst_latency(node: Arc<dyn Node>) -> (Duration, Duration, Duration) {
    let spec = node.spec();
    let type_id = spec.type_id;
    let cfg = node.conformance();
    let mut reg = Registry::new();
    fixtures::register(&mut reg);
    reg.try_add(node).unwrap();
    let s = TestSetup::new(cfg, Tier::Quick, WorldInfo::default());
    let engine = Engine::new(Arc::new(reg), Budget::new(4 << 30));
    let mut g = GraphDoc::new();
    let target = g.add_node(NodeDoc::new(type_id));
    // the required inputs from the harness sources, wired as the harness wires them
    for (k, inp) in spec.inputs.iter().enumerate().filter(|(_, i)| i.required) {
        let mut src = NodeDoc::new(source_type(inp.kind));
        let variant = match inp.kind {
            PortKind::Height => Terrain::Rolling.variant(),
            _ => 0,
        };
        src.params.set("variant", ParamValue::Int(variant));
        src.params.set("salt", ParamValue::Int(k as i64 * 16 + 1));
        let sid = g.add_node(src);
        g.connect(Edge {
            from: PortRef::new(sid, "out"),
            to: PortRef::new(target, inp.id),
            slot: 0,
        })
        .unwrap();
    }
    let graph = GraphSnapshot::new(g, 0);
    let o = EvalOpts {
        world: s.world.clone(),
        bypass_cache: true,
        threads: Some(1),
        ..EvalOpts::build(s.sim_res)
    };
    let port = PortRef::new(target, spec.outputs[0].id);
    let t = Instant::now();
    engine
        .evaluate_full(&graph, &port, s.region, &o, &CancelToken::new())
        .result
        .unwrap();
    let full = t.elapsed();
    let bound = bound_for(full);
    let mut worst = (Duration::ZERO, Duration::ZERO);
    for k in 0..POINTS {
        let delay = full.mul_f64(k as f64 / POINTS as f64);
        let mut best = Duration::MAX;
        for _ in 0..TRIES {
            let token = CancelToken::new();
            let lat = std::thread::scope(|sc| {
                let h = sc.spawn(|| {
                    let r = engine.evaluate_full(&graph, &port, s.region, &o, &token);
                    (r.result.is_ok(), Instant::now())
                });
                std::thread::sleep(delay);
                token.cancel();
                let at = Instant::now();
                let (ok, end) = h.join().unwrap();
                // a request that finished before the cancel has nothing to measure
                if ok && end <= at {
                    Duration::ZERO
                } else {
                    end.saturating_duration_since(at)
                }
            });
            best = best.min(lat);
            if best <= bound {
                break;
            }
        }
        if best > worst.0 {
            worst = (best, delay);
        }
    }
    (worst.0, worst.1, full)
}

/// The latency bound for a request of `full` time: a check at least every 1/16 of the request
/// (plus a little for the thread hand-over), and at most half the bound of rule 5. It follows
/// the load of the machine through `full`.
fn bound_for(full: Duration) -> Duration {
    (full / 16 + Duration::from_millis(2)).min(CANCEL_WITHIN / 2)
}

fn check(node: Arc<dyn Node>) {
    let id = node.spec().type_id;
    let (lat, at, full) = worst_latency(node);
    println!(
        "{id}: worst cancel latency {:.1} ms at {:.0} ms of {:.0} ms (one thread)",
        lat.as_secs_f64() * 1e3,
        at.as_secs_f64() * 1e3,
        full.as_secs_f64() * 1e3
    );
    let bound = bound_for(full);
    assert!(
        lat <= bound,
        "{id}: a cancel at {:.0} ms returned after {:.1} ms (wanted at most {:.1} ms)",
        at.as_secs_f64() * 1e3,
        lat.as_secs_f64() * 1e3,
        bound.as_secs_f64() * 1e3
    );
}

#[test]
fn cut_deepen_stops_soon_after_a_cancel_anywhere() {
    check(Arc::new(terrane_pack_erosion::hydraulic::CutDeepen));
}

#[test]
fn hydraulic_erosion_stops_soon_after_a_cancel_anywhere() {
    check(Arc::new(terrane_pack_erosion::hydraulic::HydraulicErosion));
}

#[test]
fn thermal_erosion_stops_soon_after_a_cancel_anywhere() {
    check(Arc::new(terrane_pack_erosion::thermal::ThermalErosion));
}

#[test]
fn talus_apron_stops_soon_after_a_cancel_anywhere() {
    check(Arc::new(terrane_pack_erosion::thermal::TalusApron));
}

#[test]
fn debris_settle_stops_soon_after_a_cancel_anywhere() {
    check(Arc::new(terrane_pack_erosion::droplet_nodes::DebrisSettle));
}

#[test]
fn rill_lines_stops_soon_after_a_cancel_anywhere() {
    check(Arc::new(terrane_pack_erosion::droplet_nodes::RillLines));
}
