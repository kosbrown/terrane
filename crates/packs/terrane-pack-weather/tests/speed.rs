//! Speeds of the weather nodes for the docs page (`docs/nodes/weather.md`), one thread:
//!
//! `cargo test -p terrane-pack-weather --release --test speed -- --ignored --nocapture`
//!
//! - `prepare` + a request on the simulation grid at S = 512 and 1024 (ns per pixel of S).
//! - The tile phase: a 256 x 256 request 4x finer than S = 256 once the state is cached
//!   (ns per requested pixel).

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
    terrane_pack_color::register(&mut r);
    terrane_pack_weather::register(&mut r);
    Arc::new(r)
}

/// Ridged noise mountains, coloured by height, into the node.
fn graph(type_id: &str, sim_res: i64) -> (Project, NodeId, Vec<NodeId>) {
    let mut p = Project::new("N18 speed");
    let mut n = NodeDoc::new("basic.noise");
    n.params.set("kind", ParamValue::Enum("ridged".into()));
    n.params.set("amplitude", ParamValue::Float(2200.0));
    n.params.set("period", ParamValue::Float(7000.0));
    let src = p.graph.add_node(n);
    let colors = p.graph.add_node(NodeDoc::new("color.palette_map"));
    let mut e = NodeDoc::new(type_id);
    e.params.set("sim_res", ParamValue::Int(sim_res));
    let id = p.graph.add_node(e);
    for (from, out, to, inp) in [
        (src, "height", colors, "value"),
        (src, "height", id, "height"),
        (colors, "color", id, "color"),
    ] {
        p.graph
            .connect(Edge {
                from: PortRef::new(from, out),
                to: PortRef::new(to, inp),
                slot: 0,
            })
            .unwrap();
    }
    (p, id, vec![src, colors])
}

fn eval(engine: &Engine, doc: &Project, port: PortRef, r: Region, ctx: u32) -> f64 {
    let snap = GraphSnapshot::new(doc.graph.clone(), 0);
    let opts = EvalOpts {
        world: doc.world.clone(),
        threads: Some(1),
        ..EvalOpts::build(ctx)
    };
    let t = Instant::now();
    engine
        .evaluate(&snap, &port, r, &opts, &CancelToken::new())
        .unwrap();
    t.elapsed().as_secs_f64()
}

#[test]
#[ignore = "speed measurement for the docs page"]
fn node_speeds() {
    for t in ["weather.pigment_transport", "weather.mineral_staining"] {
        for s in [512u32, 1024] {
            let (doc, id, src) = graph(t, s as i64);
            let engine = Engine::new(registry(), Budget::new(4 << 30));
            // the sources alone first (not part of the node's time)
            let p = terrane_core::eval::global::prepare_region(&doc.world, s);
            eval(&engine, &doc, PortRef::new(src[0], "height"), p, s);
            eval(&engine, &doc, PortRef::new(src[1], "color"), p, s);
            let secs = eval(
                &engine,
                &doc,
                PortRef::new(id, "color"),
                doc.world.grid_region(s),
                s,
            );
            println!(
                "{t} S={s}: prepare + S grid {:.0} ns/px",
                secs * 1e9 / (s as f64 * s as f64)
            );
        }
        let (doc, id, src) = graph(t, 256);
        let engine = Engine::new(registry(), Budget::new(4 << 30));
        let g = doc.world.grid_region(1024);
        let [gx, gy] = g.world_px();
        let a = Region::on_grid(g.px, gx + 256, gy + 256, 256, 256);
        let b = Region::on_grid(g.px, gx + 512, gy + 512, 256, 256);
        let _ = eval(&engine, &doc, PortRef::new(id, "color"), a, 1024);
        // the sources of the second tile first
        eval(&engine, &doc, PortRef::new(src[0], "height"), b, 1024);
        eval(&engine, &doc, PortRef::new(src[1], "color"), b, 1024);
        let secs = eval(&engine, &doc, PortRef::new(id, "color"), b, 1024);
        println!(
            "{t} tile phase 4x above S=256: {:.0} ns/px",
            secs * 1e9 / (256.0 * 256.0)
        );
    }
}
