//! Speeds of the erosion nodes for the docs page (`docs/nodes/erosion.md`), one thread:
//!
//! `cargo test -p terrane-pack-erosion --release --test speed -- --ignored --nocapture`
//!
//! - Global nodes: `prepare` + a request on the simulation grid at S = 512 and 1024 (ns per
//!   pixel of S), and the tile phase: a 256 x 256 request 4x finer than S = 256 once the state
//!   is cached (ns per requested pixel, with the halo).
//! - Halo nodes: a 512 x 512 request (ns per pixel, with the halo).

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::Instant;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::graph::{Edge, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::params::ParamValue;
use terrane_core::project::format::Project;
use terrane_core::region::Region;
use terrane_core::registry::Registry;

fn registry() -> Arc<Registry> {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_erosion::register(&mut r);
    Arc::new(r)
}

fn graph(type_id: &str, sim_res: Option<i64>) -> (Project, NodeId) {
    let mut p = Project::new("N11 speed");
    let mut n = NodeDoc::new("basic.noise");
    n.params.set("kind", ParamValue::Enum("ridged".into()));
    n.params.set("amplitude", ParamValue::Float(2200.0));
    n.params.set("period", ParamValue::Float(7000.0));
    let src = p.graph.add_node(n);
    let mut e = NodeDoc::new(type_id);
    if let Some(s) = sim_res {
        e.params.set("sim_res", ParamValue::Int(s));
    }
    let id = p.graph.add_node(e);
    p.graph
        .connect(Edge {
            from: PortRef::new(src, "height"),
            to: PortRef::new(id, "height"),
            slot: 0,
        })
        .unwrap();
    (p, id)
}

/// Seconds of one evaluation of `height` on `r` (the source is evaluated and cached first).
fn time(engine: &Engine, doc: &Project, id: NodeId, r: Region, ctx: u32) -> f64 {
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        threads: Some(1),
        ..EvalOpts::build(ctx)
    };
    let t = Instant::now();
    engine
        .evaluate(
            &snap,
            &PortRef::new(id, "height"),
            r,
            &opts,
            &CancelToken::new(),
        )
        .unwrap();
    t.elapsed().as_secs_f64()
}

#[test]
#[ignore = "speed measurement for the docs page"]
fn node_speeds() {
    for t in [
        "erosion.hydraulic_erosion",
        "erosion.thermal_erosion",
        "erosion.talus_apron",
        "erosion.cut_deepen",
    ] {
        for s in [512u32, 1024] {
            let (doc, id) = graph(t, Some(s as i64));
            let engine = Engine::new(registry(), Budget::new(4 << 30));
            // the source alone first (not part of the node's time)
            let src = *doc.graph.nodes.keys().next().unwrap();
            let snap = GraphSnapshot::new(doc.graph.clone(), 0);
            let opts = EvalOpts {
                world: doc.world.clone(),
                threads: Some(1),
                ..EvalOpts::build(s)
            };
            let p = terrane_core::eval::global::prepare_region(&doc.world, s);
            engine
                .evaluate(
                    &snap,
                    &PortRef::new(src, "height"),
                    p,
                    &opts,
                    &CancelToken::new(),
                )
                .unwrap();
            let secs = time(&engine, &doc, id, doc.world.grid_region(s), s);
            println!(
                "{t} S={s}: prepare + S grid {:.0} ns/px",
                secs * 1e9 / (s as f64 * s as f64)
            );
        }
        let (doc, id) = graph(t, Some(256));
        let engine = Engine::new(registry(), Budget::new(4 << 30));
        let g = doc.world.grid_region(1024);
        let [gx, gy] = g.world_px();
        let a = Region::on_grid(g.px, gx + 256, gy + 256, 256, 256);
        let b = Region::on_grid(g.px, gx + 512, gy + 512, 256, 256);
        let _ = time(&engine, &doc, id, a, 1024); // prepare at 256 + first tile
        let secs = time(&engine, &doc, id, b, 1024);
        println!(
            "{t} tile phase 4x above S=256: {:.0} ns/px",
            secs * 1e9 / (256.0 * 256.0)
        );
    }
    for t in ["erosion.debris_settle", "erosion.rill_lines"] {
        let (doc, id) = graph(t, None);
        let engine = Engine::new(registry(), Budget::new(4 << 30));
        let g = doc.world.grid_region(1024);
        let [gx, gy] = g.world_px();
        let a = Region::on_grid(g.px, gx + 256, gy + 256, 512, 512);
        let b = Region::on_grid(g.px, gx + 128, gy + 128, 512, 512);
        let _ = time(&engine, &doc, id, a, 1024); // warm (source cached)
        let secs = time(&engine, &doc, id, b, 1024);
        println!(
            "{t} 512 x 512 at 16 m: {:.0} ns/px",
            secs * 1e9 / (512.0 * 512.0)
        );
    }
}
