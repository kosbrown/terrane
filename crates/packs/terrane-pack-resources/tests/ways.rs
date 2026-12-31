//! Tests of Natural Ways: the walks, harbours, passes and boat rivers, and the outputs of the node.
//!
//! Pictures for a person: `cargo test --release -p terrane-pack-resources --test ways --
//! --ignored pictures`, with `TERRANE_PICTURES` = a folder.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/nature.rs"]
mod nature;

use common::worlds::{self, TestWorld};
use glam::DVec2;
use nature::natural;
use std::sync::Arc;
use terrane_core::ctx::{LevelInfo, MemBackend};
use terrane_core::data::Data;
use terrane_core::error::NodeError;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{GlobalState, Node};
use terrane_core::params::{ParamValue, Params};
use terrane_core::points::PointSet;
use terrane_core::region::Region;
use terrane_pack_resources::land::{Land, WorkGrid, reach_m};
use terrane_pack_resources::look::{HALO_PX, SEA, rgb, to_color};
use terrane_pack_resources::names::{class, color, notice};
use terrane_pack_resources::natural_ways::NaturalWays;
use terrane_pack_resources::ways::river::StreamFlow;
use terrane_pack_resources::ways::walk::walks;
use terrane_pack_resources::ways::{EDGE_CELLS, WayPlace, WaySettings, Ways, near_edge, ways};

fn go() -> impl Fn() -> Result<(), NodeError> {
    || Ok(())
}

fn run(l: &Land) -> Ways {
    ways(l, &WaySettings::default(), &go()).unwrap()
}

fn of_class(w: &Ways, c: u16) -> Vec<WayPlace> {
    w.places.iter().filter(|p| p.class == c).copied().collect()
}

/// The two valleys with a wall of a grade of 60 % on the whole ridge.
fn walled() -> TestWorld {
    let mut w = worlds::two_valleys();
    let ground = w.height.clone();
    w.height = Arc::new(move |x, y| ground(x, y) + (600.0 - 0.6 * (x - 8000.0).abs()).max(0.0));
    w
}

#[test]
fn the_ways_between_two_valleys_use_the_one_pass() {
    let l = worlds::two_valleys().land();
    let passes = of_class(&run(&l), class::PASS);
    assert_eq!(passes.len(), 1, "{passes:?}");
    let off = passes[0].pos.distance(DVec2::splat(8000.0));
    assert!(off <= 3.0 * l.px, "{off} m");
}

#[test]
fn nobody_walks_over_a_wall() {
    let passes = of_class(&run(&walled().land()), class::PASS);
    assert!(passes.is_empty(), "{passes:?}");
}

#[test]
fn a_harbour_is_in_the_bay_and_not_on_the_open_coast() {
    for w in [worlds::coast(), worlds::coast().bare()] {
        let l = w.land();
        let harbours = of_class(&run(&l), class::HARBOUR);
        assert!(!harbours.is_empty());
        for h in &harbours {
            assert!((h.pos.y - 8000.0).abs() < 1500.0, "{h:?}");
        }
    }
}

#[test]
fn the_wire_exposure_decides_about_calm_water() {
    let mut l = worlds::coast().land();
    // calm in the south, open in the north
    let calm: Vec<f32> = (0..l.len())
        .map(|i| f32::from(l.sea[i] && l.center(i).y > 8000.0))
        .collect();
    l.exposure = Some(calm);
    let harbours = of_class(&run(&l), class::HARBOUR);
    assert!(harbours.len() > 1);
    assert!(harbours.iter().all(|h| h.pos.y < 8000.0 + 3.0 * l.px));
}

/// Coastal Fetch gives 0.5 on an open straight coast: half of the directions are sea.
#[test]
fn an_open_straight_coast_has_no_harbour_with_the_wire() {
    let mut l = worlds::coast().land();
    l.exposure = Some(l.sea.iter().map(|s| 0.5 * f32::from(*s)).collect());
    assert!(of_class(&run(&l), class::HARBOUR).is_empty());
}

#[test]
fn more_harbours_and_passes_only_with_a_higher_setting() {
    let (sea, hills) = (worlds::coast().land(), natural(16.0).land());
    let count = |v: f64| {
        let s = WaySettings {
            harbours: v,
            passes: v,
            ..WaySettings::default()
        };
        let of = |l: &Land, c| of_class(&ways(l, &s, &go()).unwrap(), c).len();
        (of(&sea, class::HARBOUR), of(&hills, class::PASS))
    };
    let (none, one, most) = (count(0.0), count(1.0), count(3.0));
    println!("{one:?} {most:?}");
    assert_eq!(none, (0, 0));
    assert!(most.0 > one.0 && most.1 >= one.1 && one.1 > 0);
}

#[test]
fn a_lake_with_room_for_boats_has_landings() {
    let mut w = worlds::good_plain().bare();
    let ground = w.height.clone();
    let lake = DVec2::new(4500.0, 9000.0);
    w.height = Arc::new(move |x, y| {
        let d = DVec2::new(x, y).distance(lake);
        ground(x, y) - if d < 3200.0 { 40.0 } else { 0.0 }
    });
    let l = w.land();
    assert!(l.lake[l.cell_of(lake).unwrap()]);
    let landings = of_class(&run(&l), class::LANDING);
    let at_lake = landings
        .iter()
        .filter(|p| (p.pos.distance(lake) - 3200.0).abs() < 400.0);
    assert!(at_lake.count() >= 2, "{landings:?}");
}

#[test]
fn only_a_river_with_enough_flow_carries_boats() {
    let mut l = worlds::good_plain().land();
    let river = l.discharge.iter().fold(0.0f32, |m, v| m.max(*v));
    let flow = l.discharge.clone();
    let mut with = |m3: f32| {
        l.discharge = flow.iter().map(|v| v * m3 / river).collect();
        let w = run(&l);
        assert!((w.largest_river - f64::from(m3)).abs() < 0.01 * f64::from(m3));
        (w, l.clone())
    };
    let (small, _) = with(1.0);
    assert!(small.boat.iter().all(|v| *v == 0.0));
    assert!(of_class(&small, class::LANDING).is_empty());
    let (large, l) = with(5.0);
    let river = l.cell_of(DVec2::new(8000.0, 1000.0)).unwrap();
    assert_eq!(large.boat[river], 1.0);
    let (large, _) = with(50.0);
    let landings = of_class(&large, class::LANDING);
    println!("{landings:?}");
    // 16 km of river that leaves the map: one landing every 5 km
    assert!((2..=3).contains(&landings.len()));
    for p in &landings {
        let i = l.cell_of(p.pos).unwrap();
        assert!(l.land[i] && !l.stream[i] && (p.pos.x - 8000.0).abs() < 300.0);
    }
}

/// Water Bodies draws a river beside the lowest cells of the ground: it still has their flow.
#[test]
fn a_drawn_river_takes_the_flow_of_the_cells_beside_it() {
    let mut l = worlds::good_plain().land();
    let w = l.region.w as usize;
    l.discharge.fill(0.0);
    for y in 0..l.region.h as usize {
        let x = (0..w).find(|x| l.stream[y * w + x]).unwrap();
        l.discharge[y * w + x - 2] = 7.0;
    }
    let flow = StreamFlow::of(&l, &go()).unwrap();
    assert_eq!(flow.largest(), 7.0);
    let mut dry = l.clone();
    dry.given.water = false;
    assert_eq!(StreamFlow::of(&dry, &go()).unwrap().largest(), 0.0);
}

#[test]
fn every_place_is_on_dry_land_and_every_value_is_from_0_to_1() {
    for w in worlds::all()
        .into_iter()
        .chain([natural(16.0), natural(200.0)])
    {
        let l = w.land();
        let g = WorkGrid::new(l.region);
        let out = run(&l);
        for v in [&out.value, &out.easy, &out.harbour, &out.pass, &out.boat] {
            assert_eq!(v.len(), l.len());
            assert!(v.iter().all(|v| (0.0..=1.0).contains(v)), "{}", w.name);
        }
        for i in 0..l.len() {
            if !l.land[i] {
                assert_eq!(out.value[i], 0.0);
            }
            assert!(out.value[i] >= out.easy[i]);
        }
        for p in &out.places {
            let i = l.cell_of(p.pos).unwrap();
            assert!(l.land[i] && p.score > 0.0 && p.score <= 1.0, "{p:?}");
            let b = g.block_of(i) as u32;
            // a pass moves by less than a cell when its position is rounded
            assert!(!near_edge(&g, b % g.w, b / g.w), "{} {p:?}", w.name);
        }
        if w.name == "all_sea" {
            assert!(out.value.iter().all(|v| *v == 0.0) && out.places.is_empty());
        } else if w.name != "mountains" {
            // those sides of 40 degrees everywhere are too steep for people
            assert!(out.easy.iter().any(|v| *v > 0.5), "{}", w.name);
        }
    }
}

/// On these worlds the middle of the work block of a pass is water.
#[test]
fn a_pass_is_never_in_water() {
    for (km, passes) in [(400.0, 1.0), (400.0, 3.0), (800.0, 1.0)] {
        let l = natural(km).climate(1500.0, 12.0).land_at(512);
        let s = WaySettings {
            passes,
            ..WaySettings::default()
        };
        let found = of_class(&ways(&l, &s, &go()).unwrap(), class::PASS);
        assert!(found.len() > 20);
        for p in found {
            assert!(l.land[l.cell_of(p.pos).unwrap()], "{km} km: {p:?}");
        }
    }
}

/// Each part of the range of Passes does something.
#[test]
fn a_higher_setting_gives_more_passes() {
    for (km, res) in [(16.0, 256), (200.0, 512)] {
        let l = natural(km).climate(1500.0, 12.0).land_at(res);
        let count = |passes: f64| {
            let s = WaySettings {
                passes,
                ..WaySettings::default()
            };
            of_class(&ways(&l, &s, &go()).unwrap(), class::PASS).len()
        };
        let n = [0.0, 0.2, 1.0, 1.5, 3.0].map(count);
        assert!(n.is_sorted(), "{km} km: {n:?}");
        assert!(n[0] == 0 && n[2] > 0 && n[2] < n[3] && n[3] < n[4], "{n:?}");
    }
}

/// The land outside is not known, but level ground at the edge is as good as in the middle.
#[test]
fn easy_ground_does_not_fade_at_the_map_edge() {
    let l = worlds::good_plain().land();
    let easy = run(&l).easy;
    let (w, h) = (l.region.w as usize, l.region.h as usize);
    let band = w / 16;
    let mean = |edge: bool| {
        let cells = (0..l.len()).filter(|&i| {
            let (x, y) = (i % w, i / w);
            let d = x.min(y).min(w - 1 - x).min(h - 1 - y);
            l.land[i] && if edge { d < band } else { d > w / 4 }
        });
        let (sum, n) = cells.fold((0.0, 0), |(s, n), i| (s + easy[i], n + 1));
        sum / n as f32
    };
    let (edge, middle) = (mean(true), mean(false));
    println!("edge {edge}, middle {middle}");
    assert!(
        (edge / middle - 1.0).abs() < 0.15,
        "edge {edge}, middle {middle}"
    );
}

/// The trial had long ways along the edge of the map.
#[test]
fn no_way_follows_the_map_edge() {
    for w in [
        worlds::good_plain(),
        worlds::two_valleys(),
        worlds::mountains(),
        natural(16.0),
    ] {
        let l = w.land();
        let g = WorkGrid::new(l.region);
        let flow = StreamFlow::of(&l, &go()).unwrap();
        let reach = reach_m(0.0, l.side, l.px);
        let uses = walks(&l, &g, &flow, 1.0, reach, &go()).unwrap().half_uses;
        let used = |x: u32, y: u32| near_edge(&g, x, y) && uses[(y * g.w + x) as usize] > 0;
        // the longest row of used cells that lies along an edge
        let mut longest = 0;
        for along in 0..EDGE_CELLS {
            for (n, m, across) in [(g.w, g.h, true), (g.h, g.w, false)] {
                for line in [along, m - 1 - along] {
                    let mut now = 0;
                    for k in 0..n {
                        let hit = if across { used(k, line) } else { used(line, k) };
                        now = if hit { now + 1 } else { 0 };
                        longest = longest.max(now);
                    }
                }
            }
        }
        let metres = f64::from(longest) * g.region.px;
        println!("{}: {metres} m", w.name);
        assert!(metres <= 1000.0, "{}: {metres} m", w.name);
    }
}

#[test]
fn a_cancelled_run_stops() {
    let l = worlds::mountains().land_at(64);
    let r = ways(&l, &WaySettings::default(), &|| Err(NodeError::Cancelled));
    assert!(matches!(r, Err(NodeError::Cancelled)));
}

// ---- the node ----

fn params(v: &[(&str, f64)]) -> Params {
    let mut p = Params::default();
    for (k, v) in v {
        p.set(*k, ParamValue::Float(*v));
    }
    p
}

/// The state of `prepare` as the engine makes it: always on the grid S.
fn prepare(w: &TestWorld, p: &Params) -> GlobalState {
    let mut b = w
        .backend(NaturalWays.spec(), prepare_region(&w.info, 1024))
        .with_params(p)
        .unwrap();
    b.run_prepare(&NaturalWays).unwrap()
}

fn eval(w: &TestWorld, st: &GlobalState, r: Region) -> MemBackend {
    let mut b = MemBackend::new(NaturalWays.spec(), r)
        .with_world(w.info.clone())
        .global(st.clone())
        .input(
            "height",
            w.field(FieldKind::Height, r.expand_px(HALO_PX), &w.height),
        )
        .input("masks", w.masks(r));
    b.run(&NaturalWays).unwrap();
    b.validate_outputs().unwrap();
    b
}

fn points(b: &MemBackend) -> Arc<PointSet> {
    match b.output("places") {
        Some(Data::Points(p)) => p.clone(),
        other => panic!("{other:?}"),
    }
}

const MAPS: [(&str, &str); 5] = [
    ("ways", "user.way.value"),
    ("easy_walking", "user.way.easy_walking"),
    ("harbours", "user.way.harbours"),
    ("passes", "user.way.passes"),
    ("boat_rivers", "user.way.boat_rivers"),
];

#[test]
fn sizes_tiles_and_threads_give_the_same_result() {
    let w = natural(16.0);
    let state = |threads| {
        let pool = EvalPool::new("ways", threads, 0).unwrap();
        pool.install(|| {
            let st = prepare(&w, &Params::default());
            let b = eval(&w, &st, w.info.grid_region(1024));
            (st, b)
        })
    };
    let (st, one) = state(1);
    assert!(!points(&one).is_empty());
    for threads in [2, 4, 7] {
        let (_, b) = state(threads);
        assert_eq!(points(&b), points(&one));
        for (id, _) in MAPS {
            assert!(b.output_field(id) == one.output_field(id), "{id}");
        }
        assert!(b.output_field("map") == one.output_field("map"));
    }
    for res in [512, 1024, 4096] {
        let whole = w.info.grid_region(res);
        let b = eval(&w, &st, whole);
        assert_eq!(points(&b), points(&one), "{res}");
        let t = res / 4;
        let tile = Region::on_grid(whole.px, i64::from(t), i64::from(2 * t), t, t);
        let c = eval(&w, &st, tile);
        assert_eq!(points(&c), points(&one));
        for (id, _) in MAPS {
            let part = b.output_field(id).unwrap().crop(&tile).unwrap();
            assert!(part == **c.output_field(id).unwrap(), "{id} at {res}");
        }
        let part = b.output_field("map").unwrap().crop(&tile).unwrap();
        assert!(part == **c.output_field("map").unwrap(), "map at {res}");
    }
}

#[test]
fn an_output_and_its_mask_are_one_map_and_the_other_masks_stay() {
    let w = worlds::coast();
    let st = prepare(&w, &Params::default());
    for res in [1024, 512] {
        let b = eval(&w, &st, w.info.grid_region(res));
        let Some(Data::Masks(m)) = b.output("masks") else {
            panic!("no masks")
        };
        for (id, key) in MAPS {
            let (a, b) = (m.get(key).unwrap(), b.output_field(id).unwrap());
            assert!(Arc::ptr_eq(a, b), "{id}");
        }
        assert!(m.get("sea").is_some() && m.get("trees").is_some());
    }
}

/// The strongest line is dark, and the sea and the lakes have no line on them.
#[test]
fn the_map_shows_the_ways_on_land_only() {
    let w = natural(16.0);
    let st = prepare(&w, &Params::default());
    let r = w.info.grid_region(1024);
    let b = eval(&w, &st, r);
    let (map, l) = (b.output_field("map").unwrap(), w.land_at(1024));
    let ways = run(&l);
    let last = ways.lines.last().expect("lines");
    assert_eq!(last.strength, 1.0);
    let far = |p: DVec2| ways.places.iter().all(|q| q.pos.distance(p) > 12.0 * r.px);
    let at = |p: DVec2| {
        let c = ((p - r.origin) / r.px).floor();
        [0, 1, 2].map(|k| map.get_clamped(c.x as i64, c.y as i64, k))
    };
    let dark = ways.lines.iter().rev().take(50).map(|l| (l.a + l.b) / 2.0);
    let dark = dark.filter(|p| far(*p) && at(*p)[0] < 0.02).count();
    assert!(dark > 10, "{dark}");
    let sea = to_color(Region::on_grid(1.0, 0, 0, 1, 1), &[rgb(SEA)]).unwrap();
    let mut seen = 0;
    // not the cells at the coast: they are only partly sea
    let all_sea = |i: usize| {
        let (x, y) = (i % 1024, i / 1024);
        let near = |v: usize| v.saturating_sub(1)..=(v + 1).min(1023);
        near(y).all(|y| near(x).all(|x| l.sea[y * 1024 + x]))
    };
    for i in (0..l.len()).filter(|i| all_sea(*i)) {
        let p = l.region.pixel_center((i % 1024) as i64, (i / 1024) as i64);
        let here = at(p);
        // no line of the picture is nearly this blue
        if far(p) && here[2] < 0.9 * sea.data()[2] {
            seen += 1;
        }
    }
    assert_eq!(seen, 0);
}

#[test]
fn a_level_between_costs_nothing() {
    let w = worlds::good_plain();
    let st = prepare(&w, &Params::default());
    let r = w.info.grid_region(64);
    let level = LevelInfo {
        is_final: false,
        ..LevelInfo::FINAL
    };
    let mut b = w
        .backend(NaturalWays.spec(), r)
        .global(st)
        .with_level(level);
    b.run(&NaturalWays).unwrap();
    let f = |id: &str| b.output_field(id).unwrap().clone();
    assert!(Arc::ptr_eq(&f("ways"), &f("passes")));
}

#[test]
fn at_most_one_notice_and_the_right_one() {
    let notices = |w: &TestWorld| {
        let st = prepare(w, &Params::default());
        let b = eval(w, &st, w.info.grid_region(64));
        assert!(b.stats().iter().any(|(k, _)| *k == "largest_river"));
        b.warnings().to_vec()
    };
    assert_eq!(notices(&worlds::all_sea()), [notice::N4_NO_BOAT_RIVER]);
    assert_eq!(notices(&worlds::good_plain()), [""; 0]);
    assert_eq!(notices(&worlds::good_plain().bare()), [notice::N3_WATER]);
    // `large` has a climate but no water
    assert_eq!(notices(&worlds::large()), [notice::N3_WATER]);
    let mut wide = worlds::coast();
    wide.info.rect.max = DVec2::splat(200_000.0);
    assert_eq!(notices(&wide), [notice::N1_RAIN]);
}

#[test]
fn the_settings_reach_the_result() {
    let w = worlds::coast();
    let st = prepare(&w, &params(&[("harbours_amount", 0.0)]));
    let b = eval(&w, &st, w.info.grid_region(64));
    assert!(!points(&b).class.contains(&class::HARBOUR));
}

/// Goal: 0.6 s. `cargo test --release ... -- --ignored --nocapture time`
#[test]
#[ignore = "prints the time for the report"]
fn time_at_1024() {
    for w in [
        natural(16.0),
        natural(200.0),
        worlds::coast(),
        worlds::dry_river(),
        worlds::very_long(),
    ] {
        let l = w.land_at(1024);
        for threads in [1, 4] {
            let pool = EvalPool::new("ways", threads, 0).unwrap();
            let start = std::time::Instant::now();
            let n = pool.install(|| run(&l).places.len());
            println!(
                "{} {} km, {threads} threads: {n} places, {:?}",
                w.name,
                l.side / 1000.0,
                start.elapsed()
            );
            let st = pool.install(|| prepare(&w, &Params::default()));
            let r = w.info.grid_region(1024);
            let mut b = eval(&w, &st, r);
            let start = std::time::Instant::now();
            pool.install(|| b.run(&NaturalWays)).unwrap();
            println!("  all outputs at 1024: {:?}", start.elapsed());
        }
    }
}

/// The value over a grey relief, water in blue, and a disc at each place.
fn picture(l: &Land, v: &[f32], places: &[WayPlace]) -> Field {
    let w = l.region.w as usize;
    let mut f = Field::with_channels(FieldKind::Color, l.region, 4);
    let tint = [0.0, 0.16, 0.17];
    for (i, v) in v.iter().enumerate() {
        let east = l.h[if i % w + 1 < w { i + 1 } else { i }] - l.h[i];
        let north = l.h[if i + w < l.len() { i + w } else { i }] - l.h[i];
        let light = 0.62 + 0.5 * ((east - north) / l.px as f32).clamp(-0.9, 0.7);
        let c: [f32; 3] = if l.sea[i] || l.lake[i] {
            [0.42, 0.6, 0.75]
        } else if l.stream[i] {
            [0.1, 0.25, 0.7]
        } else {
            tint.map(|t| light * (1.0 - v) + t * light * 1.6 * v)
        };
        for (k, c) in c.into_iter().chain([1.0]).enumerate() {
            f.data_mut()[4 * i + k] = c;
        }
    }
    let s = i64::from(l.region.w) / 128;
    for p in places {
        let at = l.cell_of(p.pos).unwrap() as i64;
        let (x, y) = (at % w as i64, at / w as i64);
        let fill = color::of_class(p.class).map(|v| {
            let v = f32::from(v) / 255.0;
            v * v
        });
        for dy in -s..=s {
            for dx in -s..=s {
                let (tx, ty, d) = (x + dx, y + dy, dx * dx + dy * dy);
                let inside = tx >= 0 && ty >= 0 && tx < w as i64 && ty < i64::from(l.region.h);
                if d > s * s || !inside {
                    continue;
                }
                let c = if 10 * d > 6 * s * s { [1.0; 3] } else { fill };
                let i = 4 * (ty * w as i64 + tx) as usize;
                f.data_mut()[i..i + 3].copy_from_slice(&c);
            }
        }
    }
    f
}

#[test]
#[ignore = "writes pictures for a person"]
fn pictures() {
    let dir = std::path::PathBuf::from(std::env::var("TERRANE_PICTURES").unwrap());
    for w in [
        natural(2.0),
        natural(16.0),
        natural(200.0),
        natural(1000.0),
        worlds::two_valleys(),
        worlds::coast(),
    ] {
        let l = w.land_at(1024);
        let out = run(&l);
        let km = l.side / 1000.0;
        let count = |c| of_class(&out, c).len();
        println!(
            "{} {km} km: {} harbours, {} landings, {} passes, largest river {:.1}",
            w.name,
            count(class::HARBOUR),
            count(class::LANDING),
            count(class::PASS),
            out.largest_river
        );
        for (name, v) in [
            ("ways", &out.value),
            ("easy", &out.easy),
            ("harbours", &out.harbour),
            ("passes", &out.pass),
            ("boats", &out.boat),
        ] {
            let places = if name == "ways" { &out.places[..] } else { &[] };
            let f = picture(&l, v, places);
            let file = dir.join(format!("{}_{km}km_{name}.ppm", w.name));
            nature::save(&file, &f, nature::plain);
        }
    }
}
