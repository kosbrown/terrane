//! Places that a person puts on the map (docs/dev/v127/P6.md) get main routes: Settlements with
//! "My places only" into Road Network.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::PathSet;
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;
use terrane_pack_resources::settle::own::{self, Kind, OwnPlace};
use terrane_pack_resources::settlements::Settlements;
use terrane_pack_route::network::RoadNetwork;

const RES: u32 = 256;

fn hills(r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(i64::from(x), i64::from(y)) / 2000.0;
        (30.0 * fmath::sin64(p.x) * fmath::cos64(0.8 * p.y) + 100.0) as f32
    })
}

/// The places and the roads for these own places.
fn places_and_roads(own: &[OwnPlace]) -> (PointSet, PathSet, Vec<String>) {
    let w = WorldInfo::default();
    let p = Params::new()
        .with("come_from", ParamValue::Enum("mine".into()))
        .with(own::MY_PLACES, own::write(own));
    let backend = |r: Region| {
        MemBackend::new(Settlements.spec(), r)
            .with_world(w.clone())
            .with_params(&p)
            .unwrap()
            .input("height", hills(r))
    };
    let state = backend(prepare_region(&w, RES))
        .run_prepare(&Settlements)
        .unwrap();
    let r = w.grid_region(RES);
    let mut b = backend(r).global(state);
    b.run(&Settlements).unwrap();
    let points = |id| b.output(id).and_then(|d| d.as_points()).unwrap();
    let places = PointSet::clone(points("places"));
    let links = b.output("trade_links").and_then(|d| d.as_paths()).unwrap();
    let mut b = MemBackend::new(RoadNetwork.spec(), r)
        .with_world(w.clone())
        .coarse_input("height", hills(r))
        .input("trade_links", PathSet::clone(links))
        .input("towns", places.clone());
    b.run(&RoadNetwork).unwrap();
    let roads = b.output("roads").and_then(|d| d.as_paths()).unwrap();
    (places, PathSet::clone(roads), b.warnings().to_vec())
}

/// Two, three and five places, two of them side by side: a road goes to each one, and all roads
/// are one net.
#[test]
fn own_places_get_main_routes() {
    let all = [
        (4000.0, 4000.0, Kind::Town, 0),
        (12_000.0, 5000.0, Kind::Village, 0),
        (8000.0, 12_000.0, Kind::City, 0),
        (11_000.0, 4400.0, Kind::Hamlet, 0),
        (2500.0, 13_000.0, Kind::ByItself, 730),
    ]
    .map(|(x, y, kind, people)| OwnPlace {
        kind,
        people,
        ..OwnPlace::at(DVec2::new(x, y))
    });
    for n in [2, 3, 5] {
        let (places, roads, notices) = places_and_roads(&all[..n]);
        assert_eq!(places.len(), n, "only the own places are there");
        assert!(notices.is_empty(), "{notices:?}");
        let ends: Vec<[DVec2; 2]> = roads
            .paths
            .iter()
            .map(|c| [c.knots[0].pos, c.knots[c.knots.len() - 1].pos])
            .collect();
        assert!(!ends.is_empty(), "{n} places without a road");
        let mut seen = ends[0].to_vec();
        for _ in 0..ends.len() {
            for e in &ends {
                if e.iter().any(|p| seen.contains(p)) {
                    seen.extend(e);
                }
            }
        }
        for own in &all[..n] {
            assert!(seen.contains(&own.pos), "{n} places, no road to {own:?}");
        }
        for c in &roads.paths {
            assert!(c.knots[0].width >= 4.0);
        }
    }
}
