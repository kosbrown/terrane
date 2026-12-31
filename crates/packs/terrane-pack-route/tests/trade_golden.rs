//! Goldens of the trade routes of Road Network: main routes and all roads between 60 places on
//! hills with a lake and a river. A changed road is a changed result: raise `impl_version` of the
//! node. The roads without Trade Links are in `roads.rs`.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-route --test trade_golden` rewrites them.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use std::fmt::Write;
use terrane_core::ctx::MemBackend;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_core::points::{Point, PointSet};
use terrane_core::world::WorldInfo;
use terrane_pack_route::network::{RoadNetwork, SPEC, candidate_links};
use terrane_pack_route::trade::PEOPLE_COLUMN;
use terrane_testkit::golden::Golden;

/// m, on the world of 16 km.
const LAKE: (DVec2, f64) = (DVec2::new(9000.0, 7000.0), 1500.0);
const RIVER_X: f64 = 5000.0;

fn is_water(p: DVec2) -> bool {
    p.distance(LAKE.0) < LAKE.1 || (p.x - RIVER_X - 400.0 * fmath::sin64(p.y / 1500.0)).abs() < 20.0
}

fn places() -> PointSet {
    let u = |salt, i| f64::from(hash_unit(7, salt, i, 0, 0));
    let mut set = PointSet::default();
    let mut people = Vec::new();
    for i in 0.. {
        let p = DVec2::new(u(1, i), u(2, i)) * 15_000.0 + 700.0;
        if is_water(p) {
            continue;
        }
        set.push(Point {
            class: 302,
            ..Point::at([p.x, p.y])
        });
        people.push((40.0 + 3000.0 * u(3, i) * u(3, i) * u(3, i)) as f32);
        if set.len() == 60 {
            break;
        }
    }
    set.extra.set(PEOPLE_COLUMN, people);
    set
}

/// Links to the nearest places; every ninth is by boat.
fn links(set: &PointSet) -> PathSet {
    let pos: Vec<DVec2> = set.pos.iter().map(|p| DVec2::from(*p)).collect();
    let pairs = candidate_links(&pos, 3).into_iter().enumerate();
    let paths = pairs.map(|(k, (a, b))| {
        let boat = f32::from(k % 9 == 4);
        let year = (k * 37 % 600) as f32;
        let knot = |i: usize| Knot {
            attrs: [0.0, boat, year, 0.0],
            ..Knot::at(pos[i])
        };
        PathCurve {
            knots: vec![knot(a), knot(b)],
            ..PathCurve::default()
        }
    });
    PathSet {
        paths: paths.collect(),
    }
}

#[test]
fn trade_routes_match_their_goldens() {
    let golden = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    let w = WorldInfo::default();
    let r = w.grid_region(512);
    let height = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(i64::from(x), i64::from(y)) / 1100.0;
        (250.0 * fmath::sin64(1.3 * p.x) * fmath::cos64(0.9 * p.y) + 400.0) as f32
    });
    let water = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
        f32::from(is_water(r.pixel_center(i64::from(x), i64::from(y))))
    });
    let towns = places();
    for (name, small_tracks) in [("main_routes", false), ("small_tracks", true)] {
        let p = Params::new().with("small_tracks", ParamValue::Bool(small_tracks));
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w.clone())
            .with_params(&p)
            .unwrap()
            .coarse_input("height", height.clone())
            .coarse_input("lakes_and_rivers", water.clone())
            .input("trade_links", links(&towns))
            .input("towns", towns.clone());
        b.run(&RoadNetwork).unwrap();
        let roads = b.output("roads").and_then(|d| d.as_paths()).unwrap();
        // to 1 cm: the bits of the roads are the same on each run, but nobody reads them
        let mut list = String::from("road,x,y,width,traffic,first_year\n");
        for (i, road) in roads.paths.iter().enumerate() {
            for k in &road.knots {
                let [_, traffic, year, _] = k.attrs;
                let (DVec2 { x, y }, width) = (k.pos, k.width);
                writeln!(list, "{i},{x:.2},{y:.2},{width},{traffic:.4},{year}").unwrap();
            }
        }
        golden
            .check_bytes(&format!("{name}.csv"), list.as_bytes())
            .unwrap();
    }
}
