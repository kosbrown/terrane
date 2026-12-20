//! N16 definition of done: Occlusion and Sun Shadow (and Sun Exposure) pass rule 3b within 4/255
//! in the set-up the app really uses, and report the full-resolution accuracy.
//!
//! The conformance harness (`check_pack`) runs rule 3b with the halo cap lowered to 32 px, so the
//! scans also go through the evaluator's halo fallback. This test adds the set-up of a real build:
//! the default halo cap (512 px, so the full 256 px halo is used), a mountain terrain from the
//! fixture project, 1024 x 1024 pixels of 16 m (the 16 km world; the 256 px halo is 4 km), an
//! occlusion radius of 6 km and a sun at 8 degrees (shadows up to about 18 km long), and the
//! context field at 1024 / 4 = 256 and 1024 / 16 = 64. For each context resolution it evaluates the whole request
//! and the 3 x 3 tile layout at odd offsets (testkit `tile_layout`) through the engine, checks
//! tiles against whole within 4/255, and prints the difference of the whole result to the
//! full-resolution result (context = request resolution).
//!
//! ```sh
//! cargo test -p terrane-pack-datamaps --test far_field -- --nocapture
//! ```

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::Field;
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::FAR_FIELD_TILE_TOL;
use terrane_core::params::ParamValue;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_testkit::cfg::tile_layout;
use terrane_testkit::metrics::field_diff;

const RES: u32 = 1024;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_datamaps::register(&mut r);
    Arc::new(r)
}

fn add(g: &mut GraphDoc, type_id: &str, set: &[(&str, ParamValue)]) -> NodeId {
    let mut n = NodeDoc::new(type_id);
    for (k, v) in set {
        n.params.set(*k, v.clone());
    }
    g.add_node(n)
}

fn wire(g: &mut GraphDoc, from: NodeId, out: &str, to: NodeId, input: &str) {
    g.connect(Edge {
        from: PortRef::new(from, out),
        to: PortRef::new(to, input),
        slot: 0,
    })
    .unwrap();
}

/// Mountains + hills (as in the fixture) and the three far-field nodes.
fn graph() -> (GraphDoc, Vec<(&'static str, NodeId, &'static str)>) {
    let mut g = GraphDoc::new();
    let m = add(
        &mut g,
        "basic.noise",
        &[
            ("kind", ParamValue::Enum("ridged".into())),
            ("seed", ParamValue::Seed(23)),
            ("period", ParamValue::Float(7000.0)),
            ("warp", ParamValue::Float(800.0)),
            ("amplitude", ParamValue::Float(2200.0)),
            ("base", ParamValue::Float(300.0)),
        ],
    );
    let h = add(
        &mut g,
        "basic.noise",
        &[
            ("seed", ParamValue::Seed(5)),
            ("period", ParamValue::Float(2500.0)),
            ("amplitude", ParamValue::Float(260.0)),
        ],
    );
    let t = add(
        &mut g,
        "basic.field_math",
        &[("operation", ParamValue::Enum("add".into()))],
    );
    wire(&mut g, m, "height", t, "a");
    wire(&mut g, h, "height", t, "b");
    let occ = add(
        &mut g,
        "datamaps.occlusion",
        &[("radius", ParamValue::Float(6000.0))],
    );
    let sh = add(
        &mut g,
        "datamaps.sun_shadow",
        &[
            ("azimuth", ParamValue::Angle(285.0)),
            ("elevation", ParamValue::Float(8.0)),
        ],
    );
    let ex = add(
        &mut g,
        "datamaps.sun_exposure",
        &[("samples", ParamValue::Int(8))],
    );
    for n in [occ, sh, ex] {
        wire(&mut g, t, "height", n, "height");
    }
    (
        g,
        vec![
            ("Occlusion", occ, "mask"),
            ("Sun Shadow", sh, "mask"),
            ("Sun Exposure", ex, "mask"),
        ],
    )
}

fn eval(e: &Engine, s: &GraphSnapshot, id: NodeId, port: &str, r: Region, ctx: u32) -> Field {
    let opts = EvalOpts {
        world: WorldInfo::default(),
        ..EvalOpts::build(ctx)
    };
    let d = e
        .evaluate(s, &PortRef::new(id, port), r, &opts, &CancelToken::new())
        .unwrap();
    d.as_field().unwrap().as_ref().clone()
}

#[test]
fn far_field_tiles_within_bound_and_accuracy_reported() {
    let (g, nodes) = graph();
    let engine = Engine::new(registry(), Budget::new(3 << 30));
    let snap = GraphSnapshot::new(g, 0);
    let world = WorldInfo::default();
    let region = world.grid_region(RES);
    let tiles = tile_layout(&region);
    assert_eq!(tiles.len(), 9);
    for (name, id, port) in nodes {
        let full = eval(&engine, &snap, id, port, region, RES);
        for ctx in [RES / 4, RES / 16] {
            let whole = eval(&engine, &snap, id, port, region, ctx);
            let mut tiled = Field::new(whole.kind, region);
            for t in &tiles {
                tiled
                    .paste(&eval(&engine, &snap, id, port, *t, ctx))
                    .unwrap();
            }
            let d = field_diff(&whole, &tiled).unwrap();
            let a = field_diff(&full, &whole).unwrap();
            println!(
                "{name} context {ctx}: tiles vs whole max {:.2e}; whole vs full resolution rms {:.4} max {:.4}",
                d.max_abs, a.rms, a.max_abs
            );
            assert!(
                d.max_abs <= FAR_FIELD_TILE_TOL as f64,
                "{name} context {ctx}: tiles differ by {}",
                d.max_abs
            );
            assert_eq!(d.nonfinite_mismatch, 0);
        }
    }
}
