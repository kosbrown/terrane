//! Tests of the output Boat Routes of Road Network: the ways of the links by boat on the sea, on
//! lakes and on wide rivers.
//!
//! `TERRANE_BLESS=1 cargo test -p terrane-pack-route --test boats` rewrites the golden. A changed
//! route is a changed result: raise `impl_version` of the node.

#![allow(clippy::unwrap_used)]

use glam::DVec2;
use terrane_core::ctx::MemBackend;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_core::points::{Point, PointSet};
use terrane_core::world::WorldInfo;
use terrane_pack_route::network::{RoadNetwork, SPEC};
use terrane_pack_route::trade::PEOPLE_COLUMN;
use terrane_testkit::golden::Golden;

/// The world is 16,384 m wide.
struct Run {
    places: Vec<(f64, f64)>,
    /// The two places, and true for a boat.
    links: Vec<(usize, usize, bool)>,
    water: fn(DVec2) -> bool,
    /// False: the water is ground below the sea level, and Lakes and Rivers has no wire.
    wire: bool,
    res: u32,
    grid: i64,
    small_tracks: bool,
}

struct Out {
    boats: PathSet,
    roads: PathSet,
    links: Option<f64>,
    without_water: Option<f64>,
}

impl Run {
    fn new(
        places: &[(f64, f64)],
        links: &[(usize, usize, bool)],
        water: fn(DVec2) -> bool,
    ) -> Self {
        Self {
            places: places.to_vec(),
            links: links.to_vec(),
            water,
            wire: true,
            res: 1024,
            grid: 256,
            small_tracks: true,
        }
    }

    fn go(&self) -> Out {
        self.want(&["roads", "boat_routes"])
    }

    fn want(&self, outputs: &[&str]) -> Out {
        let w = WorldInfo::default();
        let r = w.grid_region(self.res);
        let mut towns: PointSet = self
            .places
            .iter()
            .map(|&(x, y)| Point {
                class: 302,
                ..Point::at([x, y])
            })
            .collect();
        let people = (0..self.places.len()).map(|i| 200.0 + i as f32);
        towns.extra.set(PEOPLE_COLUMN, people.collect());
        let knot = |i: usize, boat| Knot {
            attrs: [0.0, f32::from(boat), 100.0, 0.0],
            ..Knot::at(DVec2::from(self.places[i]))
        };
        let paths = self.links.iter().map(|&(a, b, boat)| PathCurve {
            knots: vec![knot(a, boat), knot(b, boat)],
            ..PathCurve::default()
        });
        let field = |kind, wet: f32, dry: f32| {
            let mut f = Field::filled(kind, r, dry);
            for y in 0..r.h {
                for x in 0..r.w {
                    if (self.water)(r.pixel_center(x.into(), y.into())) {
                        f.data_mut()[(y * r.w + x) as usize] = wet;
                    }
                }
            }
            f
        };
        let height = if self.wire {
            Field::filled(FieldKind::Height, r, 50.0)
        } else {
            field(FieldKind::Height, -30.0, 50.0)
        };
        let p = Params::new()
            .with("grid_res", ParamValue::Int(self.grid))
            .with("small_tracks", ParamValue::Bool(self.small_tracks));
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w)
            .with_params(&p)
            .unwrap()
            .coarse_input("height", height)
            .input("towns", towns)
            .input(
                "trade_links",
                PathSet {
                    paths: paths.collect(),
                },
            )
            .want(outputs);
        if self.wire {
            b = b.coarse_input("lakes_and_rivers", field(FieldKind::Mask, 1.0, 0.0));
        }
        b.run(&RoadNetwork).unwrap();
        let get = |id| {
            b.output(id)
                .and_then(|d| d.as_paths().map(|p| PathSet::clone(p)))
        };
        let stat = |id| b.stats().iter().find(|s| s.0 == id).map(|s| s.1);
        Out {
            boats: get("boat_routes").unwrap_or_default(),
            roads: get("roads").unwrap_or_default(),
            links: stat("boat_links"),
            without_water: stat("boat_links_without_water"),
        }
    }
}

/// Points along the curves, 8 for each piece.
fn along(set: &PathSet) -> Vec<DVec2> {
    let mut out = Vec::new();
    for c in &set.paths {
        for k in c.knots.windows(2) {
            let (a, d) = (k[0].pos, k[1].pos);
            let (b, c) = (a + k[0].handle_out, d + k[1].handle_in);
            for i in 0..=8 {
                let t = f64::from(i) / 8.0;
                let (ab, bc, cd) = (a.lerp(b, t), b.lerp(c, t), c.lerp(d, t));
                out.push(ab.lerp(bc, t).lerp(bc.lerp(cd, t), t));
            }
        }
    }
    out
}

fn ends(set: &PathSet) -> Vec<DVec2> {
    let end = |c: &PathCurve| [c.knots[0].pos, c.knots[c.knots.len() - 1].pos];
    set.paths.iter().flat_map(end).collect()
}

/// The sea in the south, with a cape in the middle that reaches far into it.
fn cape(p: DVec2) -> bool {
    p.y < 7000.0 && !((p.x - 8192.0).abs() < 1500.0 && p.y > 3000.0)
}

const HARBOURS: [(f64, f64); 2] = [(4000.0, 7150.0), (12_400.0, 7150.0)];

#[test]
fn a_boat_goes_round_the_cape_and_not_over_land() {
    for wire in [true, false] {
        let mut run = Run::new(&HARBOURS, &[(0, 1, true)], cape);
        run.wire = wire;
        let out = run.go();
        assert_eq!((out.links, out.without_water), (Some(1.0), Some(0.0)));
        assert!(out.roads.paths.is_empty());
        assert_eq!(out.boats.paths.len(), 1);
        let line = along(&out.boats);
        assert!(line.iter().all(|p| cape(*p)), "wire {wire}");
        // away from the end of the cape, but not far out
        let south = line.iter().fold(f64::MAX, |m, p| m.min(p.y));
        assert!((2000.0..2900.0).contains(&south), "{south}");
        // from the shore beside one place to the shore beside the other one
        for (end, place) in ends(&out.boats).iter().zip(HARBOURS) {
            assert!(end.distance(DVec2::from(place)) < 250.0, "{end}");
        }
    }
}

/// The sea with a thin wall of land from the south-west to the north-east, open at one end.
fn wall(p: DVec2) -> bool {
    p.x < 1000.0 || (p.y - p.x).abs() > 60.0
}

#[test]
fn a_boat_never_crosses_a_thin_strip_of_land() {
    // both places are on the wall, 100 m from each other, and far from its end
    let places = [(9000.0, 9120.0), (9100.0, 8980.0)];
    let mut run = Run::new(&places, &[(0, 1, true)], wall);
    // a cell is as wide as the wall, so its cells touch only at their corners
    run.grid = 192;
    let out = run.go();
    assert_eq!(out.links, Some(1.0));
    let line = along(&out.boats);
    let bad: Vec<_> = line.iter().filter(|p| !wall(**p)).collect();
    assert!(
        bad.is_empty(),
        "{} of {}: {bad:?} {:?}",
        bad.len(),
        line.len(),
        ends(&out.boats)
    );
    assert!(line.iter().any(|p| p.x < 1000.0));
}

#[test]
fn the_roads_do_not_change_and_each_output_works_alone() {
    let mut places = HARBOURS.to_vec();
    places.extend([(3000.0, 12_000.0), (13_000.0, 12_000.0)]);
    let links = [(0, 1, true), (0, 2, false), (2, 3, false), (1, 3, false)];
    let run = Run::new(&places, &links, cape);
    let (both, roads, boats) = (run.go(), run.want(&["roads"]), run.want(&["boat_routes"]));
    assert!(both.roads.paths.len() >= 3);
    assert_eq!(both.roads, roads.roads);
    assert_eq!(both.boats, boats.boats);
    // the boats are not computed when nobody reads them
    assert_eq!((roads.links, roads.boats.paths.len()), (None, 0));
    assert!(boats.roads.paths.is_empty());
}

#[test]
fn a_link_without_a_way_on_water_has_no_route() {
    // two lakes, and a place far from both
    let lakes = |p: DVec2| (p.y - 8000.0).abs() < 1500.0 && (p.x - 8192.0).abs() > 1500.0;
    let places = [
        (2000.0, 9600.0),
        (6000.0, 9600.0),
        (11_000.0, 9600.0),
        (8000.0, 15_000.0),
    ];
    let links = [(0, 1, true), (1, 2, true), (0, 3, true)];
    let out = Run::new(&places, &links, lakes).go();
    assert_eq!((out.links, out.without_water), (Some(1.0), Some(2.0)));
    assert!(along(&out.boats).iter().all(|p| lakes(*p) && p.x < 6700.0));
}

/// A river with bends from the west to the east.
fn river<const WIDTH: i32>(p: DVec2) -> bool {
    let turn = |x: f64| 8000.0 + 1500.0 * fmath::sin64(x / 1500.0);
    let slope = fmath::cos64(p.x / 1500.0);
    let across = (p.y - turn(p.x)).abs() / (1.0 + slope * slope).sqrt();
    across < 0.5 * f64::from(WIDTH)
}

#[test]
fn only_a_wide_river_carries_boats() {
    let at = |x: f64| (x, 8000.0 + 1500.0 * fmath::sin64(x / 1500.0) + 100.0);
    let places = [at(1000.0), at(8000.0), at(15_000.0)];
    let links = [(0, 1, true), (1, 2, true)];
    for (res, grid) in [(1024, 256), (2048, 256), (2048, 512), (1024, 1024)] {
        let go = |water| {
            let mut run = Run::new(&places, &links, water);
            (run.res, run.grid) = (res, grid);
            run.go()
        };
        let wide = go(river::<70>);
        assert_eq!(wide.links, Some(2.0), "{res} {grid}");
        // on the river, as well as the cells of the grid can say it
        let near = |p: &DVec2| {
            let cell = 16_384.0 / grid as f64;
            (-9..=9).any(|k| river::<70>(*p + DVec2::Y * f64::from(k) * 0.2 * cell))
        };
        let line = along(&wide.boats);
        let off = line.iter().filter(|p| !near(p)).count();
        assert!(off == 0, "{res} {grid}: {off} of {}", line.len());
        let brook = go(river::<18>);
        assert_eq!(brook.links, Some(0.0), "{res} {grid}");
    }
}

#[test]
fn boats_share_their_ways() {
    // three places in the west and three in the east, each with a link to each
    let y = [2000.0, 4000.0, 6000.0];
    let sea = |p: DVec2| (3000.0..13_000.0).contains(&p.x);
    let places: Vec<_> = (0..6)
        .map(|i| (if i < 3 { 2900.0 } else { 13_100.0 }, y[i % 3]))
        .collect();
    let links: Vec<_> = (0..9).map(|i| (i / 3, 3 + i % 3, true)).collect();
    let mut run = Run::new(&places, &links, sea);
    let length = |set: &PathSet| -> f64 {
        let step = |c: &PathCurve| -> f64 {
            c.knots
                .windows(2)
                .map(|k| k[0].pos.distance(k[1].pos))
                .sum()
        };
        set.paths.iter().map(step).sum()
    };
    let all = run.go();
    assert_eq!(all.links, Some(9.0));
    assert!(
        length(&all.boats) < 5.0 * 10_000.0,
        "{}",
        length(&all.boats)
    );
    run.small_tracks = false;
    let main = run.go();
    assert!(length(&main.boats) <= length(&all.boats));
    assert!(main.boats.paths.iter().all(|c| c.knots[0].width >= 4.0));
    assert!(main.boats.paths.iter().any(|c| c.knots[0].attrs[1] == 1.0));
}

#[test]
fn boat_routes_match_their_golden() {
    let places = [
        HARBOURS[0],
        HARBOURS[1],
        (1000.0, 7150.0),
        (8200.0, 3200.0),
        (15_500.0, 7150.0),
    ];
    let links = [
        (0, 1, true),
        (0, 2, true),
        (1, 3, true),
        (3, 0, true),
        (4, 2, true),
    ];
    let mut list = String::from("small_tracks,route,x,y,width,traffic,first_year\n");
    for small_tracks in [false, true] {
        let mut run = Run::new(&places, &links, cape);
        run.small_tracks = small_tracks;
        for (i, route) in run.go().boats.paths.iter().enumerate() {
            for k in &route.knots {
                let [_, traffic, year, _] = k.attrs;
                let (DVec2 { x, y }, width) = (k.pos, k.width);
                list += &format!("{small_tracks},{i},{x:.2},{y:.2},{width},{traffic:.4},{year}\n");
            }
        }
    }
    Golden::for_crate(env!("CARGO_MANIFEST_DIR"))
        .check_bytes("boat_routes.csv", list.as_bytes())
        .unwrap();
}

#[test]
fn without_links_there_are_no_boats() {
    let run = Run::new(&HARBOURS, &[(0, 1, false)], cape);
    let out = run.go();
    assert!(out.boats.paths.is_empty());
    assert_eq!((out.links, out.without_water), (Some(0.0), Some(0.0)));
}

/// 2,000 places on the shores of an island sea, 3,000 links by boat.
#[test]
#[ignore = "measures the time; run it alone in release"]
fn time_of_three_thousand_links() {
    let sea = |p: DVec2| (p.x / 700.0).floor() as i64 % 2 == 0 || (p.y % 4000.0) < 600.0;
    let places: Vec<_> = (0..2000)
        .map(|i| {
            (
                150.0 + 320.0 * f64::from(i % 50),
                200.0 + 400.0 * f64::from(i / 50),
            )
        })
        .collect();
    let links: Vec<_> = (0..3000)
        .map(|i| (i % 1900, i % 1900 + 1 + 50 * (i / 1900), true))
        .collect();
    for small_tracks in [true, false] {
        let mut run = Run::new(&places, &links, sea);
        run.small_tracks = small_tracks;
        let start = std::time::Instant::now();
        let out = run.want(&["boat_routes"]);
        println!(
            "{small_tracks} {:?} {:?} {:?}",
            out.links,
            out.without_water,
            start.elapsed()
        );
    }
}
