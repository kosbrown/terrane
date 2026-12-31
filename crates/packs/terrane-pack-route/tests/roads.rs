//! The roads of Road Network, stored as a hash of all bits of all knots. A new input or a faster
//! search must not change the roads of an old project; a change on purpose needs a new
//! `impl_version` and new numbers here (the test prints them).

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::path::Path;
use std::sync::Arc;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_core::points::{Point, PointSet};
use terrane_core::project::format::Project;
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_pack_route::network::{RoadNetwork, SPEC};

/// Hash, curves and knots of the roads of version 1.1.7.
const EXAMPLE: (u64, usize, usize) = (2_484_669_108_525_443_578, 32, 158);
const N04: (u64, usize, usize) = (11_306_468_738_332_118_942, 44, 269);

/// FNV-1a over all bits of the curves, and the number of curves and knots.
fn hash(set: &PathSet) -> (u64, usize, usize) {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |v: u64| {
        for b in v.to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for c in &set.paths {
        add(c.knots.len() as u64);
        add(u64::from(c.closed));
        for k in &c.knots {
            for p in [k.pos, k.handle_in, k.handle_out] {
                add(p.x.to_bits());
                add(p.y.to_bits());
            }
            for v in [k.width, k.strength].into_iter().chain(k.attrs) {
                add(u64::from(v.to_bits()));
            }
            add(u64::from(k.corner));
            add(k.elevation.map_or(u64::MAX, |e| u64::from(e.to_bits())));
        }
    }
    let knots = set.paths.iter().map(|c| c.knots.len()).sum();
    (h, set.paths.len(), knots)
}

fn load(path: &str) -> Project {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(path);
    Project::load(&path).unwrap().project
}

/// The roads of the node `id` of a project.
fn roads(doc: &Project, id: NodeId) -> PathSet {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_path::register(&mut r);
    terrane_pack_route::register(&mut r);
    let engine = Engine::new(Arc::new(r), Budget::new(1 << 30));
    let opts = EvalOpts {
        world: doc.world.clone(),
        ..EvalOpts::build(512)
    };
    let d = engine
        .evaluate(
            &GraphSnapshot::new(doc.graph.clone(), 0),
            &PortRef::new(id, "roads"),
            doc.world.grid_region(512),
            &opts,
            &CancelToken::new(),
        )
        .unwrap();
    PathSet::clone(d.as_paths().unwrap())
}

#[test]
fn the_example_keeps_its_roads() {
    let doc = load("assets/examples/route.road_network.terrane");
    let (id, _) = doc
        .graph
        .nodes
        .iter()
        .find(|(_, n)| n.type_id == "route.road_network")
        .unwrap();
    assert_eq!(hash(&roads(&doc, *id)), EXAMPLE);
}

/// The project N04 has no Road Network. The test adds one on its hills, with a town at every knot
/// of its three roads.
#[test]
fn the_hills_of_n04_keep_their_roads() {
    let mut doc = load("tests/fixtures/m2/N04.terrane");
    let mut towns = PathCurve::default();
    for n in doc.graph.nodes.values() {
        if n.type_id != "path.path" {
            continue;
        }
        for c in &n.params.paths("paths").unwrap().paths {
            towns.knots.extend(c.knots.iter().map(|k| Knot::at(k.pos)));
        }
    }
    let hills = doc
        .graph
        .nodes
        .iter()
        .find(|(_, n)| n.type_id == "basic.noise")
        .map(|(id, _)| *id)
        .unwrap();
    let mut network = NodeDoc::new("route.road_network");
    let towns = PathSet { paths: vec![towns] };
    network.params.set("drawn_towns", ParamValue::Paths(towns));
    let network = doc.graph.add_node(network);
    doc.graph
        .connect(Edge {
            from: PortRef::new(hills, "height"),
            to: PortRef::new(network, "height"),
            slot: 0,
        })
        .unwrap();
    assert_eq!(hash(&roads(&doc, network)), N04);
}

/// 64 towns of different size at random places on 16 km.
fn random_towns(height_is_read: bool) -> Vec<(u64, usize, usize)> {
    let w = WorldInfo::default();
    assert_eq!(w.rect.size(), DVec2::splat(16_384.0));
    let r = w.grid_region(512);
    let height = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(i64::from(x), i64::from(y)) / 1000.0;
        (400.0 * fmath::sin64(1.3 * p.x) * fmath::cos64(0.9 * p.y)
            + 90.0 * fmath::sin64(4.1 * p.y + p.x)
            + 300.0) as f32
    });
    let towns: PointSet = (0..64)
        .map(|i| {
            let u = |salt| f64::from(hash_unit(7, salt, i, 0, 0));
            let mut p = Point::at([u(1) * 16_384.0, u(2) * 16_384.0]);
            p.scale = (1.0 + 20.0 * u(3) * u(3)) as f32;
            p
        })
        .collect();
    let mut got = Vec::new();
    for (grid, neighbours) in [(128, 3), (256, 1), (256, 3), (256, 6), (512, 3)] {
        let p = Params::new()
            .with("grid_res", ParamValue::Int(grid))
            .with("neighbours", ParamValue::Int(neighbours));
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w.clone())
            .with_params(&p)
            .unwrap()
            .input("towns", towns.clone());
        b = match height_is_read {
            true => b.coarse_input("height", height.clone()),
            // not the context input that the node reads: its ground is flat
            false => b.input("height", height.clone()),
        };
        b.run(&RoadNetwork).unwrap();
        got.push(hash(b.output("roads").and_then(|d| d.as_paths()).unwrap()));
    }
    got
}

#[test]
fn random_towns_keep_their_roads() {
    let want = [
        (13_334_114_535_650_539_122, 139, 317),
        (16_769_604_244_953_289_615, 63, 181),
        (3_179_916_031_714_368_915, 140, 327),
        (754_309_257_399_045_355, 203, 446),
        (70_368_720_581_037_953, 144, 337),
    ];
    assert_eq!(random_towns(false), want);
}

/// The same towns on hills. The numbers are from the code before trade routes.
#[test]
fn random_towns_on_hills_keep_their_roads() {
    let want = [
        (17_252_887_533_047_919_973, 210, 658),
        (8_851_989_254_952_610_578, 116, 603),
        (11_287_953_034_766_702_396, 218, 828),
        (4_616_374_476_347_249_855, 354, 1140),
        (9_450_776_025_109_482_280, 265, 1288),
    ];
    assert_eq!(random_towns(true), want);
}
