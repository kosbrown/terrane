//! Tests of the trade routes of Road Network: which points are towns, the links of Settlements,
//! lakes and rivers, and the traffic. The roads of old projects are in `roads.rs`.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use terrane_core::ctx::MemBackend;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::DRect;
use terrane_core::world::WorldInfo;
use terrane_pack_route::network::{RoadNetwork, SPEC};
use terrane_pack_route::trade::PEOPLE_COLUMN;

/// Places as Settlements gives them: position, people and class.
fn places(list: &[(f64, f64, f32, u16)]) -> PointSet {
    let mut set: PointSet = list
        .iter()
        .map(|&(x, y, _, class)| Point {
            class,
            ..Point::at([x, y])
        })
        .collect();
    set.extra
        .set(PEOPLE_COLUMN, list.iter().map(|p| p.2).collect());
    set
}

/// A link of Trade Links: the two places, by boat or not, and the first year.
fn link(set: &PointSet, a: usize, b: usize, boat: bool, year: f32) -> PathCurve {
    let knot = |i: usize| Knot {
        attrs: [0.0, f32::from(boat), year, 0.0],
        ..Knot::at(DVec2::from(set.pos[i]))
    };
    PathCurve {
        knots: vec![knot(a), knot(b)],
        ..PathCurve::default()
    }
}

struct Run {
    world: WorldInfo,
    towns: PointSet,
    links: Option<Vec<PathCurve>>,
    water: Option<fn(DVec2) -> bool>,
    /// Pixels across the world of the request and of the inputs.
    res: u32,
    grid: i64,
    small_tracks: bool,
}

impl Run {
    fn new(towns: PointSet) -> Self {
        Self {
            world: WorldInfo::default(),
            towns,
            links: None,
            water: None,
            res: 512,
            grid: 256,
            small_tracks: true,
        }
    }

    fn go(&self) -> (PathSet, Vec<String>) {
        let w = self.world.clone();
        let r = w.grid_region(self.res);
        let p = Params::new()
            .with("grid_res", ParamValue::Int(self.grid))
            .with("small_tracks", ParamValue::Bool(self.small_tracks));
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w)
            .with_params(&p)
            .unwrap()
            .coarse_input("height", Field::filled(FieldKind::Height, r, 50.0))
            .input("towns", self.towns.clone());
        if let Some(links) = &self.links {
            b = b.input(
                "trade_links",
                PathSet {
                    paths: links.clone(),
                },
            );
        }
        if let Some(water) = self.water {
            let mask = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
                f32::from(water(r.pixel_center(i64::from(x), i64::from(y))))
            });
            b = b.coarse_input("lakes_and_rivers", mask);
        }
        b.run(&RoadNetwork).unwrap();
        let roads = b.output("roads").and_then(|d| d.as_paths()).unwrap();
        (PathSet::clone(roads), b.warnings().to_vec())
    }
}

/// The road that passes nearest to `p`, and its distance.
fn near(roads: &PathSet, p: DVec2) -> (f64, &PathCurve) {
    roads
        .paths
        .iter()
        .map(|c| {
            let pieces = c.knots.windows(2).map(|k| {
                let (a, b) = (k[0].pos, k[1].pos);
                let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
                p.distance(a + (b - a) * t)
            });
            (pieces.fold(f64::INFINITY, f64::min), c)
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .unwrap()
}

fn length(roads: &PathSet) -> f64 {
    let pieces = roads.paths.iter().flat_map(|c| c.knots.windows(2));
    pieces.map(|k| k[0].pos.distance(k[1].pos)).sum()
}

#[test]
fn only_living_places_get_a_road() {
    let towns = places(&[
        (2000.0, 2000.0, 300.0, 302),
        (6000.0, 2000.0, 80.0, 301),
        (2000.0, 9000.0, 0.0, 305),
        (9000.0, 9000.0, -1.0, 105),
        (9000.0, 12_000.0, -1.0, 109),
    ]);
    let (roads, notices) = Run::new(towns.clone()).go();
    assert_eq!(roads.paths.len(), 1);
    assert_eq!(notices, ["2 points are not towns, so they get no road."]);
    // ruins alone give no notice, else each map of Settlements would have one
    let mut only_ruins = towns;
    only_ruins.class[3] = 305;
    only_ruins.class[4] = 305;
    assert_eq!(Run::new(only_ruins).go().1, [""; 0]);
}

#[test]
fn a_road_goes_round_a_lake() {
    let towns = places(&[(3000.0, 8000.0, 300.0, 302), (13_000.0, 8000.0, 300.0, 302)]);
    let lake = |p: DVec2| (p - DVec2::new(8000.0, 8500.0)).abs().max_element() < 2500.0;
    let mut run = Run::new(towns);
    let straight = length(&run.go().0);
    run.water = Some(lake);
    let (roads, _) = run.go();
    for c in &roads.paths {
        for k in c.knots.windows(2) {
            for t in 0..=20 {
                let p = k[0].pos.lerp(k[1].pos, f64::from(t) / 20.0);
                let inside = (p - DVec2::new(8000.0, 8500.0)).abs().max_element();
                assert!(inside > 2400.0, "{p}");
            }
        }
    }
    let round = length(&roads);
    assert!(round > 1.05 * straight && round < 1.5 * straight);
}

/// Three rivers, each 16 m wide, between the towns. With a gap 0.5 km from the straight way the
/// road takes the gap; when the gap is 3 km away three bridges cost less.
#[test]
fn a_thin_river_is_found_at_every_size_of_the_request() {
    let towns = places(&[(6000.0, 8000.0, 300.0, 302), (10_000.0, 8000.0, 300.0, 302)]);
    fn on_line(p: DVec2, gap: std::ops::Range<f64>) -> bool {
        // one pixel at 512 and at 1024, four at 4096
        [7608.0, 8008.0, 8408.0]
            .iter()
            .any(|x| (p.x - x).abs() <= 8.0)
            && !gap.contains(&p.y)
    }
    let passes_gap = |res, water| {
        let run = Run {
            water: Some(water),
            res,
            ..Run::new(towns.clone())
        };
        near(&run.go().0, DVec2::new(8008.0, 8550.0)).0 < 250.0
    };
    for res in [512, 1024, 4096] {
        assert!(passes_gap(res, |p| on_line(p, 8400.0..8700.0)), "{res}");
        assert!(
            !passes_gap(res, |p| on_line(p, 11_000.0..11_300.0)),
            "{res}"
        );
    }
}

#[test]
fn trade_links_say_who_gets_a_road() {
    let towns = places(&[
        (2000.0, 2000.0, 300.0, 302),
        (6000.0, 2000.0, 300.0, 302),
        (6000.0, 9000.0, 300.0, 302),
        (2000.0, 9000.0, 300.0, 302),
    ]);
    let mut run = Run::new(towns.clone());
    run.links = Some(vec![
        link(&towns, 0, 1, false, 0.0),
        link(&towns, 1, 2, true, 0.0),
    ]);
    let (roads, _) = run.go();
    // one road, and none for the boats or for the fourth place
    assert_eq!(roads.paths.len(), 1);
    assert!((length(&roads) - 4000.0).abs() < 200.0);
    run.links = Some(Vec::new());
    assert!(run.go().0.paths.is_empty());
}

#[test]
fn the_oldest_link_is_built_first() {
    // the way 0 - 1 - 2 makes the direct road 0 - 2 needless, when it is there first
    let towns = places(&[
        (2000.0, 8000.0, 10.0, 301),
        (8000.0, 9000.0, 10.0, 301),
        (14_000.0, 8000.0, 9000.0, 304),
        (2000.0, 7000.0, 9000.0, 304),
    ]);
    let count = |direct_year: f32| {
        let mut run = Run::new(towns.clone());
        run.links = Some(vec![
            link(&towns, 0, 1, false, 100.0),
            link(&towns, 1, 2, false, 100.0),
            link(&towns, 0, 2, false, direct_year),
        ]);
        let (roads, _) = run.go();
        let d = near(&roads, DVec2::new(8000.0, 8000.0)).0;
        let years: Vec<f32> = roads.paths.iter().map(|c| c.knots[0].attrs[2]).collect();
        (d < 300.0, years)
    };
    let (direct, years) = count(300.0);
    assert!(!direct);
    assert!(years.iter().all(|y| *y == 100.0), "{years:?}");
    let (direct, years) = count(20.0);
    assert!(direct);
    assert!(years.contains(&20.0));
}

#[test]
fn traffic_is_highest_beside_the_largest_town() {
    let towns = places(&[
        (8000.0, 8000.0, 6000.0, 304),
        (11_000.0, 8000.0, 400.0, 302),
        (14_000.0, 8000.0, 100.0, 301),
        (8000.0, 12_000.0, 200.0, 302),
        (8000.0, 15_000.0, 50.0, 301),
    ]);
    let mut run = Run::new(towns.clone());
    run.links = Some(
        [(0, 1), (1, 2), (0, 2), (0, 3), (3, 4)]
            .map(|(a, b)| link(&towns, a, b, false, 200.0))
            .to_vec(),
    );
    let (roads, _) = run.go();
    let at = |x, y| near(&roads, DVec2::new(x, y)).1.knots[0];
    let (city, far) = (at(9500.0, 8000.0), at(12_500.0, 8000.0));
    assert_eq!(city.attrs[1], 1.0);
    assert!(far.attrs[1] < 1.0 && far.attrs[1] > 0.0);
    assert_eq!(city.width, 6.0);
    assert_eq!(at(8000.0, 13_500.0).width, 2.0);
    for k in roads.paths.iter().flat_map(|c| &c.knots) {
        // Route Grade and Profile Sweep read these two
        assert_eq!((k.attrs[0], k.strength), (0.0, 1.0));
        assert_eq!(k.attrs[2], 200.0);
    }
}

#[test]
fn without_people_and_links_the_knots_stay_plain() {
    let mut towns = places(&[(2000.0, 2000.0, 300.0, 0), (6000.0, 2000.0, 80.0, 0)]);
    towns.extra = Default::default();
    let mut run = Run::new(towns);
    run.water = Some(|_| false);
    for k in run.go().0.paths.iter().flat_map(|c| &c.knots) {
        assert_eq!((k.width, k.strength, k.attrs), (1.0, 1.0, [0.0; 4]));
    }
}

/// Points along the curves, close to each other.
fn points_on(roads: &PathSet) -> Vec<DVec2> {
    let mut out = Vec::new();
    for k in roads.paths.iter().flat_map(|c| c.knots.windows(2)) {
        let p = [
            k[0].pos,
            k[0].pos + k[0].handle_out,
            k[1].pos + k[1].handle_in,
            k[1].pos,
        ];
        for i in 0..=16 {
            let t = f64::from(i) / 16.0;
            let ab = [0, 1, 2].map(|j| p[j].lerp(p[j + 1], t));
            let abc = [ab[0].lerp(ab[1], t), ab[1].lerp(ab[2], t)];
            out.push(abc[0].lerp(abc[1], t));
        }
    }
    out
}

/// A road between directions of 45 degrees was a straight piece, a corner and a slanting piece.
#[test]
fn a_trade_route_over_a_plain_is_straight_in_every_direction() {
    for (x, y) in [
        (8000.0, 4000.0),
        (3000.0, 8000.0),
        (9000.0, 1500.0),
        (7000.0, 5000.0),
    ] {
        let towns = places(&[
            (3000.0, 3000.0, 300.0, 302),
            (3000.0 + x, 3000.0 + y, 300.0, 302),
        ]);
        let mut run = Run::new(towns.clone());
        run.links = Some(vec![link(&towns, 0, 1, false, 0.0)]);
        let (roads, _) = run.go();
        let points = points_on(&roads);
        let far: f64 = points.windows(2).map(|p| p[0].distance(p[1])).sum();
        let straight = DVec2::new(x, y).length();
        assert!(far < 1.03 * straight, "({x}, {y}): {far} for {straight}");
    }
}

#[test]
fn a_round_line_stays_out_of_the_lake() {
    let lake = |p: DVec2| (p - DVec2::new(8000.0, 8500.0)).abs().max_element() < 2500.0;
    let towns = places(&[(3000.0, 8000.0, 300.0, 302), (13_000.0, 8000.0, 300.0, 302)]);
    let mut run = Run::new(towns.clone());
    run.links = Some(vec![link(&towns, 0, 1, false, 0.0)]);
    run.water = Some(lake);
    let points = points_on(&run.go().0);
    assert!(!points.is_empty());
    for p in points {
        // a cell of the search grid is 64 m; a cell half in the lake is no lake
        let inside = (p - DVec2::new(8000.0, 8500.0)).abs().max_element();
        assert!(inside > 2500.0 - 64.0, "{p}");
    }
}

/// Twenty villages in a row with a city at each end: only trade between the cities makes the
/// middle of the row a main road.
#[test]
fn the_way_between_two_cities_is_one_main_road() {
    let list: Vec<(f64, f64, f32, u16)> = (0..20)
        .map(|i| {
            let people = if i == 0 || i == 19 { 20_000.0 } else { 100.0 };
            (1000.0 + 750.0 * f64::from(i), 8000.0, people, 302)
        })
        .collect();
    let towns = places(&list);
    let mut run = Run::new(towns.clone());
    run.links = Some(
        (0..19)
            .map(|i| link(&towns, i, i + 1, false, 0.0))
            .collect(),
    );
    let (roads, _) = run.go();
    for c in &roads.paths {
        assert_eq!(c.knots[0].width, 6.0, "{}", c.knots[0].pos);
        assert_eq!(c.knots[0].attrs[2], 0.0);
    }
}

// ---- main routes ----

/// Villages on a grid with a step of 1 km, each with a link to the next ones, and four towns.
fn villages() -> Run {
    let town = |i: u32| matches!(i, 17 | 27 | 117 | 208);
    let list: Vec<(f64, f64, f32, u16)> = (0..225)
        .map(|i| {
            let at = |k: u32| 1200.0 + 1000.0 * f64::from(k);
            let (people, class) = if town(i) { (2000.0, 303) } else { (100.0, 302) };
            (at(i % 15), at(i / 15), people, class)
        })
        .collect();
    let towns = places(&list);
    let mut run = Run::new(towns.clone());
    let mut links = Vec::new();
    for i in 0..225 {
        if i % 15 < 14 {
            links.push(link(&towns, i, i + 1, false, 100.0));
        }
        if i < 210 {
            links.push(link(&towns, i, i + 15, false, 250.0));
        }
    }
    run.links = Some(links);
    run.small_tracks = false;
    run
}

/// The places that a road ends at.
fn hubs(run: &Run, roads: &PathSet) -> Vec<DVec2> {
    let ends: Vec<DVec2> = roads
        .paths
        .iter()
        .flat_map(|c| [c.knots[0].pos, c.knots[c.knots.len() - 1].pos])
        .collect();
    let places = run.towns.pos.iter().map(|p| DVec2::from(*p));
    places.filter(|p| ends.contains(p)).collect()
}

#[test]
fn only_a_few_main_routes_are_there_at_first() {
    let mut run = villages();
    let (main, notices) = run.go();
    assert!(notices.is_empty(), "{notices:?}");
    let hubs = hubs(&run, &main);
    assert!((6..=10).contains(&hubs.len()), "{hubs:?}");
    for i in [17, 27, 117, 208] {
        assert!(hubs.contains(&DVec2::from(run.towns.pos[i])), "town {i}");
    }
    for (k, a) in hubs.iter().enumerate() {
        assert!(hubs[k + 1..].iter().all(|b| a.distance(*b) > 2500.0));
    }
    // no tracks, and the first year of the ways that they use
    for c in &main.paths {
        assert!(c.knots[0].width >= 4.0);
        assert!([100.0, 250.0].contains(&c.knots[0].attrs[2]));
    }
    assert!(main.paths.iter().any(|c| c.knots[0].width == 6.0));
    run.small_tracks = true;
    let (all, _) = run.go();
    assert!(length(&main) < 0.35 * length(&all));
}

/// Places set by hand: all of them are on the main routes, also the two that are side by side.
#[test]
fn a_few_places_all_get_a_main_route() {
    let all = [
        (4000.0, 4000.0, 2000.0, 303),
        (12_000.0, 5000.0, 250.0, 302),
        (11_000.0, 4400.0, 40.0, 301),
        (8000.0, 12_000.0, 10_000.0, 304),
        (2500.0, 13_000.0, 250.0, 302),
    ];
    for n in [2, 3, 5] {
        let towns = places(&all[..n]);
        let mut run = Run::new(towns.clone());
        let pairs = (0..n).flat_map(|a| (a + 1..n).map(move |b| (a, b)));
        run.links = Some(pairs.map(|(a, b)| link(&towns, a, b, false, 0.0)).collect());
        run.small_tracks = false;
        let (roads, notices) = run.go();
        assert_eq!(hubs(&run, &roads).len(), n);
        assert!(is_one_net(&roads), "{n} places");
        assert!(notices.is_empty(), "{notices:?}");
    }
}

fn is_one_net(roads: &PathSet) -> bool {
    let ends = |c: &PathCurve| [c.knots[0].pos, c.knots[c.knots.len() - 1].pos];
    let mut seen = ends(&roads.paths[0]).to_vec();
    for _ in 0..roads.paths.len() {
        for c in &roads.paths {
            if ends(c).iter().any(|p| seen.contains(p)) {
                seen.extend(ends(c));
            }
        }
    }
    roads.paths.iter().all(|c| seen.contains(&ends(c)[0]))
}

/// From each hub a way leads to each other one.
#[test]
fn the_main_routes_are_one_net() {
    assert!(is_one_net(&villages().go().0));
}

#[test]
fn two_places_with_a_link_always_get_a_road() {
    let towns = places(&[(3000.0, 3000.0, 80.0, 301), (3900.0, 3000.0, 80.0, 301)]);
    let mut run = Run::new(towns.clone());
    run.links = Some(vec![link(&towns, 0, 1, false, 30.0)]);
    run.small_tracks = false;
    assert_eq!(hubs(&run, &run.go().0).len(), 2);
    // a link by boat only: no road, and no notice
    run.links = Some(vec![link(&towns, 0, 1, true, 30.0)]);
    let (roads, notices) = run.go();
    assert!(roads.paths.is_empty() && notices.is_empty(), "{notices:?}");
}

/// A cell of the search grid is 1,000 m here, and the world is only 200 m high.
#[test]
fn no_road_leaves_a_very_flat_world() {
    let list: Vec<(f64, f64, f32, u16)> = (0..6)
        .map(|i| {
            (
                3000.0 + 11_000.0 * f64::from(i),
                40.0 + 20.0 * f64::from(i),
                500.0,
                302,
            )
        })
        .collect();
    let towns = places(&list);
    let mut run = Run::new(towns.clone());
    run.world.rect = DRect::new(DVec2::ZERO, DVec2::new(64_000.0, 200.0));
    run.grid = 64;
    run.links = Some((0..5).map(|i| link(&towns, i, i + 1, false, 0.0)).collect());
    for small_tracks in [false, true] {
        run.small_tracks = small_tracks;
        let (roads, _) = run.go();
        assert!(!roads.paths.is_empty());
        for k in roads.paths.iter().flat_map(|c| &c.knots) {
            assert!((0.0..=200.0).contains(&k.pos.y), "{}", k.pos);
        }
    }
}

/// The check box is for trade routes only.
#[test]
fn small_tracks_have_no_effect_without_trade_links() {
    let mut run = villages();
    run.links = None;
    let off = run.go().0;
    run.small_tracks = true;
    assert_eq!(off, run.go().0);
}

/// 2,000 towns with 3,000 links on hills with rivers. Goal: 2 s.
/// `cargo test --release -p terrane-pack-route --test trade -- --ignored --nocapture`
#[test]
#[ignore = "prints the time for the report"]
fn time_of_two_thousand_towns() {
    let side = 200_000.0;
    let w = WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::splat(side)),
        ..WorldInfo::default()
    };
    let list: Vec<(f64, f64, f32, u16)> = (0..2000)
        .map(|i| {
            let u = |salt| f64::from(hash_unit(3, salt, i, 0, 0));
            let people = 50.0 + 5000.0 * u(3) * u(3) * u(3);
            (u(1) * side, u(2) * side, people as f32, 302)
        })
        .collect();
    let towns = places(&list);
    let pos: Vec<DVec2> = towns.pos.iter().map(|p| DVec2::from(*p)).collect();
    let mut pairs = terrane_pack_route::network::candidate_links(&pos, 2);
    pairs.truncate(3000);
    let links = pairs
        .iter()
        .enumerate()
        .map(|(k, &(a, b))| link(&towns, a, b, false, (k % 800) as f32))
        .collect();
    let r = w.grid_region(1024);
    let height = Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let p = r.pixel_center(i64::from(x), i64::from(y)) / 9000.0;
        (400.0 * fmath::sin64(1.3 * p.x) * fmath::cos64(0.9 * p.y) + 500.0) as f32
    });
    let water = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
        f32::from((x + y / 3).is_multiple_of(90) || (x / 60 + y / 70).is_multiple_of(11))
    });
    let links = PathSet { paths: links };
    for (grid, small_tracks) in [(256, true), (256, false), (1024, true), (1024, false)] {
        let p = Params::new()
            .with("grid_res", ParamValue::Int(grid))
            .with("small_tracks", ParamValue::Bool(small_tracks));
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w.clone())
            .with_params(&p)
            .unwrap()
            .coarse_input("height", height.clone())
            .input("towns", towns.clone())
            .input("trade_links", links.clone())
            .coarse_input("lakes_and_rivers", water.clone());
        let start = std::time::Instant::now();
        b.run(&RoadNetwork).unwrap();
        println!(
            "grid {grid}, small tracks {small_tracks}, {} links: {:?} {:?}",
            pairs.len(),
            start.elapsed(),
            b.stats()
        );
    }
}
