//! Tests of Settlements: the test worlds of docs/dev/v127/P3.md (without trade), the walks, and
//! the node.

#![allow(clippy::unwrap_used)]

mod common;
mod settle_worlds;

use common::worlds::{self, TestWorld};
use glam::DVec2;
use settle_worlds::{GOOD, Site, Values, estimate, hand_made, natural, natural_dry};
use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_pack_resources::land::WorkGrid;
use terrane_pack_resources::names::{class, column};
use terrane_pack_resources::settle::ground::WorkGround;
use terrane_pack_resources::settle::model::{
    History, LEVEL_FIRST_FARMERS, LEVEL_IRON, NEED_FOOD, NEED_WATER, NEED_WOOD, SettleSettings,
};
use terrane_pack_resources::settle::numbers::{DIRECTIONS_16, WOOD_REACHES, built_ha};
use terrane_pack_resources::settle::walk::{Walks, cost_of, metres_of};
use terrane_pack_resources::settlements::{SPEC, SettleState, Settlements};

/// Without trade and without bad years, so that the arithmetic can be checked.
fn quiet(years: f64) -> SettleSettings {
    SettleSettings {
        years,
        trade: false,
        bad_years: 0.0,
        ..SettleSettings::default()
    }
}

/// [`quiet`] with one place and no other one ever.
fn alone(years: f64) -> SettleSettings {
    SettleSettings {
        first_places: 1,
        distance: 1e6,
        ..quiet(years)
    }
}

fn drawn(points: &[(f64, f64)]) -> PathSet {
    let knots = points
        .iter()
        .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
        .collect();
    PathSet {
        paths: vec![PathCurve {
            knots,
            ..PathCurve::default()
        }],
    }
}

fn good_plain() -> Site {
    hand_made(worlds::good_plain().land(), |_, _| GOOD)
}

/// Metres from each living place to the nearest other one.
fn nearest(h: &History) -> Vec<f64> {
    let living: Vec<DVec2> = h
        .places
        .iter()
        .filter(|p| p.ended.is_none())
        .map(|p| p.pos)
        .collect();
    let mut d: Vec<f64> = living
        .iter()
        .enumerate()
        .map(|(i, a)| {
            let others = living.iter().enumerate().filter(|(j, _)| *j != i);
            others.fold(f64::INFINITY, |m, (_, b)| m.min(a.distance(*b)))
        })
        .collect();
    d.sort_by(f64::total_cmp);
    d
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

// ---- Test worlds -----------------------------------------------------------------------------

#[test]
fn one_village_on_the_good_plain_has_the_people_of_its_circle() {
    // away from the river, so that all of the circle is on one side
    let s = SettleSettings {
        drawn_places: drawn(&[(4000.0, 8000.0)]),
        ..alone(1500.0)
    };
    let h = good_plain().run(&s, 1);
    assert_eq!(h.places.len(), 1);
    // 12.6 km2 x (30 x 0.7 + 10 x 0.3)
    let people = h.places[0].people;
    assert!((people - 302.0).abs() < 0.05 * 302.0, "{people}");
    assert_eq!(h.places[0].scarce, NEED_FOOD);
}

#[test]
fn villages_fill_the_good_plain() {
    let site = good_plain();
    let start = site.run(&quiet(0.0), 1);
    let people: Vec<f64> = start.places.iter().map(|p| p.people).collect();
    assert_eq!(people, [40.0, 40.0]);

    let h = site.run(&quiet(800.0), 1);
    let n = h.places.len();
    assert!((20..=32).contains(&n), "{n} places");
    assert!(nearest(&h)[0] >= 0.7 * 2400.0);
    let people: Vec<f64> = h.places.iter().map(|p| p.people).collect();
    assert!(h.stats.largest <= 4.0 * median(people));
}

#[test]
fn without_trade_no_village_becomes_a_town_even_at_iron() {
    let s = SettleSettings {
        start_level: LEVEL_IRON,
        ..quiet(1500.0)
    };
    let h = good_plain().run(&s, 1);
    assert!(h.stats.largest <= 850.0 && h.stats.largest > 400.0);
    assert_eq!(h.stats.towns, 0);
    assert!(h.places.iter().all(|p| p.level == LEVEL_IRON));
}

#[test]
fn in_a_dry_land_people_live_only_at_the_river() {
    let river = 8000.0;
    let site = hand_made(worlds::dry_river().land(), |x, _| {
        let d = (x - river).abs();
        let water = (1.0 - d / 1500.0).max(0.0) as f32;
        Values {
            fields: if d < 1000.0 { 0.7 } else { 0.0 },
            wild: if d < 1000.0 { 1.0 } else { 0.0 },
            drink: 5000.0 * water,
            needs: [water, 0.5, 0.9, 0.9, 1.0],
            ..GOOD
        }
    });
    let s = SettleSettings {
        start_level: LEVEL_IRON,
        ..quiet(800.0)
    };
    let h = site.run(&s, 1);
    assert!(h.places.len() >= 3);
    for p in &h.places {
        assert!((p.pos.x - river).abs() < 1500.0, "{}", p.pos);
        assert!([NEED_WATER, NEED_FOOD].contains(&p.scarce));
    }
    let people = median(h.places.iter().map(|p| p.people).collect());
    assert!((50.0..=500.0).contains(&people), "{people}");
}

/// World 4: wood grows only on 1 km2 beside the one place.
#[test]
fn a_place_shrinks_when_its_old_forest_is_used() {
    let place = (6000.0, 8000.0);
    let site = hand_made(worlds::good_plain().land(), |x, y| {
        let forest = (x - 7000.0).abs() < 500.0 && (y - 8000.0).abs() < 500.0;
        Values {
            fields: if forest { 0.0 } else { 0.7 },
            wood: f32::from(forest),
            ..GOOD
        }
    });
    let s = SettleSettings {
        start_level: LEVEL_IRON,
        drawn_places: drawn(&[place]),
        ..alone(1000.0)
    };
    let (h, curve) = site.watch(&s, 1);
    let people = |year: usize| curve[year / 10].people;
    let most = curve.iter().fold(0.0, |m: f64, v| m.max(v.people));
    // the forest is half used before more people are born
    assert!(most > 320.0, "{most}");
    assert!((200.0..=330.0).contains(&people(600)), "{}", people(600));
    assert_eq!(h.places[0].scarce, NEED_WOOD);
    for year in (710..=1000).step_by(10) {
        let change = people(year) / people(year - 10);
        assert!((change - 1.0).abs() < 0.05, "{year}: {change}");
    }
    let forest = h.sample(&h.forest_left, DVec2::new(7000.0, 8000.0));
    assert!((0.2..=0.42).contains(&forest), "{forest}");

    let free = SettleSettings { wood_use: 0.0, ..s };
    assert!(site.run(&free, 1).places[0].people >= 750.0);
}

#[test]
fn small_long_and_large_worlds() {
    let of = |w: TestWorld, years: f64| hand_made(w.land(), |_, _| GOOD).run(&quiet(years), 1);
    let small = of(worlds::small(), 800.0);
    assert!(
        (2..=8).contains(&small.places.len()),
        "{}",
        small.places.len()
    );
    assert!(small.places.iter().all(|p| p.people <= 60.0));

    let long = of(worlds::long(), 400.0);
    assert!(nearest(&long)[0] >= 0.7 * 2400.0);

    let large = of(worlds::large(), 400.0);
    assert!(large.villages_for_each_place() > 1.5);
    assert!(large.places.iter().all(|p| p.people <= 850.0));
    assert!(large.places.iter().any(|p| p.around > p.people));
}

// ---- Rules -----------------------------------------------------------------------------------

#[test]
fn people_grow_by_the_logistic_curve_when_nothing_changes() {
    let (_, curve) = good_plain().watch(&alone(400.0), 1);
    let limit = curve_limit(&curve[1].people, &curve[0].people);
    for v in &curve {
        let e = fmath::exp64(-0.015 * v.year);
        let exact = limit / (1.0 + (limit / 40.0 - 1.0) * e);
        assert!((v.people - exact).abs() < 1e-6 * exact, "{}", v.year);
    }
}

/// The limit of a logistic curve from two values ten years apart.
fn curve_limit(after: &f64, before: &f64) -> f64 {
    let e = fmath::exp64(-0.15);
    (1.0 - e) / (1.0 / after - e / before)
}

#[test]
fn a_shorter_history_is_the_start_of_a_longer_one() {
    let site = estimate(natural(3).land());
    let s = |years| SettleSettings {
        years,
        trade: false,
        ..SettleSettings::default()
    };
    let (short, a) = site.watch(&s(300.0), 5);
    let (long, b) = site.watch(&s(800.0), 5);
    assert_eq!(a[..], b[..a.len()]);
    for (p, q) in short.places.iter().zip(&long.places) {
        assert_eq!((p.pos, p.founded, p.mother), (q.pos, q.founded, q.mother));
    }
}

#[test]
fn the_history_is_equal_with_any_number_of_threads() {
    let w = natural(4);
    let run = |threads| {
        let pool = EvalPool::new("settle", threads, 0).unwrap();
        pool.install(|| estimate(w.land()).run(&quiet(500.0), 2))
    };
    let one = run(1);
    for threads in [2, 4, 7] {
        assert!(run(threads) == one, "{threads} threads");
    }
}

#[test]
fn places_stand_on_building_ground_and_far_enough_from_each_other() {
    for w in [natural(1), natural_dry(2)] {
        let site = estimate(w.land());
        let h = site.run(&quiet(800.0), 3);
        let ground = WorkGround::new(&site.ground(), &|| Ok(())).unwrap();
        assert!(h.places.len() > 3);
        for p in &h.places {
            let c = site.land.cell_of(p.pos).unwrap();
            assert!(site.land.land[c]);
            assert!(ground.site_ground[h.grid.block_of(c)] >= 0.498);
        }
        assert!(nearest(&h)[0] >= 0.7 * 2400.0);
        let share = h.field_share.iter().zip(&ground.fields);
        assert!(share.into_iter().all(|(used, can)| used <= can));
    }
}

#[test]
fn another_seed_makes_other_choices() {
    let site = good_plain();
    let first = |seed| {
        let h = site.run(&quiet(0.0), seed);
        h.places
            .iter()
            .map(|p| p.pos.to_array())
            .collect::<Vec<_>>()
    };
    let all: Vec<_> = (1..=20).map(first).collect();
    let pairs = (0..20).flat_map(|i| (0..i).map(move |j| (i, j)));
    let equal = pairs.filter(|&(i, j)| all[i] == all[j]).count();
    assert!(equal < 10, "{equal} of 190 pairs are equal");
}

#[test]
fn drawn_places_come_first_and_count() {
    let s = SettleSettings {
        first_places: 3,
        drawn_places: drawn(&[(3000.0, 3000.0), (12_000.0, 12_500.0), (-50.0, 3.0)]),
        ..quiet(0.0)
    };
    let h = good_plain().run(&s, 1);
    assert_eq!(h.places.len(), 3);
    assert_eq!(h.places[0].pos, DVec2::splat(3000.0));
    assert_eq!(h.places[1].pos, DVec2::new(12_000.0, 12_500.0));
    assert!(h.places[0].drawn && !h.places[2].drawn);
    assert_eq!(h.places[0].people, 40.0);
    assert_eq!(h.drawn_in_water(), 1);
}

#[test]
fn a_place_without_food_becomes_a_ruin() {
    let poor = |x: f64| x < 6000.0;
    let site = hand_made(worlds::good_plain().land(), |x, _| Values {
        fields: if poor(x) { 0.0 } else { 0.7 },
        wild: if poor(x) { 0.05 } else { 1.0 },
        ..GOOD
    });
    let s = SettleSettings {
        drawn_places: drawn(&[(2000.0, 8000.0)]),
        first_places: 2,
        ..quiet(300.0)
    };
    let h = site.run(&s, 1);
    let ruin = &h.places[0];
    assert!(ruin.ended.is_some_and(|y| y > 0.0 && y <= 100.0));
    assert_eq!(ruin.people, 0.0);
    assert_eq!(h.stats.ruins, 1);
    assert!(h.places[1..].iter().all(|p| p.ended.is_none()));
    assert!(h.owner.iter().all(|o| *o != 0));
}

/// Food alone is not enough: else one group after the other would settle, end and make a ruin.
#[test]
fn no_group_goes_where_one_need_is_missing() {
    let site = hand_made(worlds::good_plain().land(), |x, _| Values {
        wood: if x < 8000.0 { 0.6 } else { 0.0 },
        drink: if x < 4000.0 { 5.0 } else { 1000.0 },
        ..GOOD
    });
    let h = site.run(&quiet(2000.0), 1);
    assert_eq!(h.stats.ruins, 0);
    assert!(h.places.len() > 3);
    assert!(h.places.iter().all(|p| (4000.0..9500.0).contains(&p.pos.x)));
}

/// Keep places writes the founding year, the year of the button and the mother; the same ground
/// then gives the same history.
#[test]
fn kept_places_repeat_the_history() {
    let site = estimate(natural(2).land());
    let first = site.run(&quiet(400.0), 6);
    let knots = first
        .places
        .iter()
        .map(|p| Knot {
            attrs: [
                0.0,
                p.founded,
                400.0,
                p.mother.map_or(0.0, |m| m as f32 + 1.0),
            ],
            ..Knot::at(p.pos)
        })
        .collect();
    let kept = PathSet {
        paths: vec![PathCurve {
            knots,
            ..PathCurve::default()
        }],
    };
    for years in [0.0, 200.0, 400.0, 800.0] {
        let free = site.run(&quiet(years), 6);
        let s = SettleSettings {
            drawn_places: kept.clone(),
            ..quiet(years)
        };
        let again = site.run(&s, 6);
        let key = |h: &History| -> Vec<_> {
            h.places
                .iter()
                .map(|p| (p.pos.to_array(), p.founded, p.ended, p.people.to_bits()))
                .collect()
        };
        assert_eq!(key(&again), key(&free), "{years}");
    }
}

// ---- Walks -----------------------------------------------------------------------------------

fn walks_of(site: &Site) -> (WorkGround, Walks) {
    let g = WorkGround::new(&site.ground(), &|| Ok(())).unwrap();
    let w = Walks::new(&g);
    (g, w)
}

#[test]
fn a_walk_on_level_ground_reaches_a_circle() {
    let mut w = worlds::flat_rock();
    w.name = "level";
    let (g, walks) = walks_of(&hand_made(w.land(), |_, _| GOOD));
    let middle = g.len() / 2 + g.grid.w as usize / 2;
    for radius in [2000.0, 4000.0] {
        let n = walks
            .within(middle, cost_of(radius), &|| Ok(()))
            .unwrap()
            .len();
        let km2 = n as f64 * g.block_km2;
        let circle = std::f64::consts::PI * radius * radius * 1e-6;
        assert!((km2 / circle - 1.0).abs() < 0.03, "{km2} {circle}");
    }
}

#[test]
fn owners_do_not_depend_on_the_order_and_are_the_nearest_place() {
    let site = estimate(natural(5).land());
    let (g, walks) = walks_of(&site);
    let land: Vec<usize> = (0..g.len()).filter(|b| g.land[*b]).collect();
    let places: Vec<(u16, usize)> = (0..9u16)
        .map(|i| (i, land[(usize::from(i) + 1) * land.len() / 11]))
        .collect();
    let never = || Ok(());
    let all = walks.owners(places.iter().copied(), &never).unwrap();
    let mut one_by_one = walks.owners([], &never).unwrap();
    for p in places.iter().rev() {
        walks.add(&mut one_by_one, [*p], &never).unwrap();
    }
    assert!(all == one_by_one);

    let single: Vec<_> = places
        .iter()
        .map(|p| walks.owners([*p], &never).unwrap())
        .collect();
    for b in land {
        let Some(o) = all.on_foot(b) else { continue };
        for s in &single {
            assert!(s.on_foot(b).is_none_or(|s| s.cost >= o.cost));
        }
    }
}

#[test]
fn neighbours_have_the_shortest_way_between_them() {
    let (g, walks) = walks_of(&good_plain());
    let w = g.grid.w as usize;
    let row = 100 * w;
    let never = || Ok(());
    // three places in a row: the outer two are no neighbours of each other
    let o = walks
        .owners([(0, row + 40), (1, row + 60), (2, row + 100)], &never)
        .unwrap();
    let pairs = walks.neighbours(&o);
    let near = pairs.iter().find(|p| (p.a, p.b) == (0, 1)).unwrap();
    let far = pairs.iter().find(|p| (p.a, p.b) == (1, 2)).unwrap();
    assert!(!near.by_boat);
    let px = g.grid.region.px;
    assert!((metres_of(near.cost) / (20.0 * px) - DIRECTIONS_16).abs() < 0.02);
    assert!(far.cost > near.cost);
}

/// A lake 4 km wide: the way over it is by boat, and nobody owns the other shore.
#[test]
fn a_boat_crosses_a_lake_but_the_other_shore_is_not_owned() {
    let (g, walks) = walks_of(&hand_made(worlds::salt_basin().land(), |_, _| GOOD));
    let w = g.grid.w as usize;
    let at = |x: f64, y: f64| (y / g.grid.region.px) as usize * w + (x / g.grid.region.px) as usize;
    let (west, east) = (at(5500.0, 8000.0), at(10_500.0, 8000.0));
    let never = || Ok(());
    let o = walks.owners([(0, west)], &never).unwrap();
    assert!(o.on_foot(at(5000.0, 8000.0)).is_some());
    // on foot around the lake is longer than two boardings and 0.8 km
    let limit = cost_of(6000.0);
    assert!(
        walks
            .within(west, limit, &never)
            .unwrap()
            .contains(&(east as u32))
    );
    assert!(o.on_foot(east).is_none());
}

// ---- The node --------------------------------------------------------------------------------

const NODE_SEED: u64 = 11;

/// A backend with the mask set that Resource Map would give for `site`.
fn node(w: &TestWorld, site: &Site, params: &[(&str, ParamValue)]) -> MemBackend {
    let r = site.land.region;
    let mut masks = w.masks(r);
    for (k, v) in settle_worlds::keys_of(site) {
        let f = Field::from_vec(FieldKind::Mask, r, 1, &v).unwrap();
        masks.insert(k, f.into()).unwrap();
    }
    let mut p = Params::defaults(SPEC.params);
    for (id, v) in params {
        p.set(*id, v.clone());
    }
    let height = Field::from_vec(FieldKind::Height, r, 1, &site.land.h).unwrap();
    MemBackend::new(&SPEC, r)
        .with_world(w.info.clone())
        .with_seed(NODE_SEED)
        .with_params(&p)
        .unwrap()
        .input("height", height)
        .input("masks", masks)
}

/// Runs `prepare` and gives its state to `f`.
fn run<T>(b: &mut MemBackend, f: impl Fn(&SettleState) -> T) -> T {
    let state = b.run_prepare(&Settlements).unwrap();
    f(state.get::<SettleState>().unwrap())
}

#[test]
fn the_node_reads_the_keys_of_resource_map() {
    let w = natural(1);
    let site = estimate(w.land());
    let mut b = node(&w, &site, &[("trade", ParamValue::Bool(false))]);
    let (history, places) = run(&mut b, |s| (s.history.clone(), s.places.clone()));
    let s = SettleSettings {
        trade: false,
        ..SettleSettings::default()
    };
    let mut same = estimate(w.land());
    terrane_pack_resources::settle::ground::through_the_codes(&mut same.resources);
    // the seed of the node with the setting Seed 0
    let seed = terrane_core::ops::hash::combine_seeds(NODE_SEED, 0);
    let direct = same.run(&s, seed);
    assert!(*history == direct);
    assert_eq!(b.warnings().len(), 1);
    assert!(b.warnings()[0].starts_with("No ore places."));

    let p = &places;
    assert!(p.is_consistent() && p.len() == history.places.len());
    let col = |name: &str| p.extra.column(name).unwrap();
    assert!(
        p.class
            .iter()
            .all(|c| (class::HAMLET..=class::RUIN).contains(c))
    );
    assert!(col(column::ENDED).contains(&-1.0));
    assert!(
        col(column::LEVEL)
            .iter()
            .all(|l| *l == f32::from(LEVEL_FIRST_FARMERS))
    );
    assert!(col(column::FOUNDED).is_sorted());
}

#[test]
fn a_world_without_people_gives_empty_outputs_and_one_notice() {
    let nobody = |w: TestWorld, v: Values, area: Option<f32>| {
        let site = hand_made(w.land(), |_, _| v);
        let mut b = node(&w, &site, &[]);
        if let Some(a) = area {
            b = b.input(
                "area",
                Field::from_fn(FieldKind::Mask, site.land.region, |_, _, _| a),
            );
        }
        let stats = run(&mut b, |s| {
            assert!(s.history.places.is_empty() && s.places.is_empty());
            s.history.stats
        });
        assert_eq!(stats.people_total, 0.0, "{}", w.name);
        assert_eq!(b.warnings().len(), 1);
        b.warnings()[0].clone()
    };
    let text = nobody(worlds::all_sea(), GOOD, None);
    assert_eq!(text, "No land, so nobody can live here.");
    let steep = Values {
        building_ground: 0.0,
        needs: [0.8, 0.5, 0.9, 0.9, 0.0],
        ..GOOD
    };
    let text = nobody(worlds::mountains(), steep, None);
    assert_eq!(text, "No place is good enough. Good land is missing.");
    let bare = Values {
        fields: 0.0,
        wild: 0.0,
        drink: 0.0,
        wood: 0.0,
        needs: [0.0, 0.0, 0.0, 0.5, 1.0],
        ..GOOD
    };
    let text = nobody(worlds::flat_rock(), bare, None);
    assert_eq!(text, "No place is good enough. Water is missing.");
    nobody(worlds::good_plain(), GOOD, Some(0.0));
}

#[test]
fn grass_feeds_only_hamlets() {
    let grass = Values {
        fields: 0.0,
        ..GOOD
    };
    let s = SettleSettings {
        drawn_places: drawn(&[(4000.0, 8000.0)]),
        ..alone(1500.0)
    };
    let h = hand_made(worlds::good_plain().land(), |_, _| grass).run(&s, 1);
    let people = h.places[0].people;
    assert!((people - 126.0).abs() < 0.06 * 126.0, "{people}");
}

#[test]
fn the_maps_of_the_history_add_up() {
    let site = estimate(natural(1).land());
    let h = site.run(&quiet(600.0), 1);
    let block_km2 = h.grid.region.px * h.grid.region.px * 1e-6;
    let sum: f64 = h.people_per_km2().iter().map(|d| f64::from(*d)).sum();
    let people = h.stats.people_total;
    assert!((sum * block_km2 / people - 1.0).abs() < 1e-4);
    assert!(h.forest_left.iter().all(|v| (0.0..=1.0).contains(v)));
    assert_eq!(h.grid, WorkGrid::new(site.land.region));
    for (owner, walk) in h.owner.iter().zip(&h.walk_m) {
        assert!(usize::from(*owner) < h.places.len() || *owner == u16::MAX);
        assert!(f64::from(*walk) <= WOOD_REACHES * 2000.0);
    }
    let p = &h.places[0];
    assert!((p.built_ha - built_ha(p.people)).abs() < 1e-12);
}

#[test]
fn it_stops_soon_after_a_cancel() {
    let w = worlds::good_plain();
    let mut b = node(&w, &good_plain(), &[]);
    b.cancel_flag()
        .store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(b.run_prepare(&Settlements).is_err());
}

/// Prints how fast large worlds fill.
#[test]
#[ignore = "prints numbers for the report"]
fn growth_of_large_worlds() {
    for km in [16.0, 50.0, 200.0, 1000.0] {
        let mut w = worlds::flat_rock();
        w.info.rect.max = DVec2::splat(km * 1000.0);
        let site = hand_made(w.land_at(1024), |_, _| GOOD);
        let (_, curve) = site.watch(&quiet(2000.0), 1);
        for v in curve.iter().filter(|v| v.year % 400.0 == 0.0) {
            println!(
                "{km} km, year {}: {} places, {:.0} people",
                v.year, v.places, v.people
            );
        }
    }
}

/// `cargo test --release -p terrane-pack-resources --test settlements -- --ignored --nocapture time`
#[test]
#[ignore = "prints the times for the report"]
fn time_of_a_long_history() {
    for (w, s) in [
        (natural(1), 1024),
        (worlds::good_plain(), 1024),
        (worlds::large(), 1024),
    ] {
        let land = w.land_at(s);
        assert_eq!(land.region.w, prepare_region(&w.info, s).w.min(s));
        let site = hand_made(land, |_, _| GOOD);
        let pool = EvalPool::new("settle", 1, 0).unwrap();
        for years in [400.0, 2000.0] {
            let t = std::time::Instant::now();
            let h = pool.install(|| site.run(&quiet(years), 1));
            println!(
                "{} {years} years: {:?}, {} places",
                w.name,
                t.elapsed(),
                h.places.len()
            );
        }
    }
}

/// The look at growth without trade (docs/dev/v127/P3.md, section 11): seeds 1 to 20 on a wet and
/// a dry world of 16 km. Writes the curves and the maps as CSV files into `TERRANE_SETTLE_OUT`.
///
/// `TERRANE_SETTLE_OUT=/tmp/x cargo test --release -p terrane-pack-resources --test settlements --
/// --ignored twenty_seeds`
#[test]
#[ignore = "writes files for the report"]
fn twenty_seeds() {
    use std::fmt::Write as _;
    let Ok(out) = std::env::var("TERRANE_SETTLE_OUT") else {
        return;
    };
    let out = std::path::PathBuf::from(out);
    let mut curves = String::from("world,level,seed,year,people,places,ruins,largest,w,f,o,b,l\n");
    let mut places = String::from("world,level,seed,year,x,y,people,founded,ended,scarce\n");
    let mut distances =
        String::from("world,level,seed,land_km2,median_m,spread,near_land,near_people,ratio\n");
    for (name, w) in [("wet", natural(1)), ("dry", natural_dry(1))] {
        let site = estimate(w.land_at(1024));
        let land_km2 = site.land.land.iter().filter(|l| **l).count() as f64
            * (site.land.px * site.land.px * 1e-6);
        let water: Vec<bool> = (0..site.land.len())
            .map(|i| site.land.sea[i] || (site.land.stream[i] && site.land.area_km2[i] >= 8.0))
            .collect();
        let near = settle_worlds::distance(&site.land, &water, 1500.0);
        let near: Vec<bool> = near.iter().map(|d| *d <= 1000.0).collect();
        let land = || (0..near.len()).filter(|&i| site.land.land[i]);
        let near_land = land().filter(|&i| near[i]).count() as f64 / land().count() as f64;
        for (level, start_level) in [("farmers", LEVEL_FIRST_FARMERS), ("iron", LEVEL_IRON)] {
            let s = |years| SettleSettings {
                years,
                start_level,
                trade: false,
                ..SettleSettings::default()
            };
            for seed in 1..=20 {
                let (h, curve) = site.watch(&s(2000.0), seed);
                for v in curve {
                    let [a, b, c, d, e] = v.scarce;
                    writeln!(
                        curves,
                        "{name},{level},{seed},{},{},{},{},{},{a},{b},{c},{d},{e}",
                        v.year, v.people, v.places, v.ruins, v.largest
                    )
                    .unwrap();
                }
                let d = nearest(&h);
                let mean = d.iter().sum::<f64>() / d.len() as f64;
                let spread = d.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>();
                let spread = (spread / d.len() as f64).sqrt() / mean;
                // people and places within 1 km of the coast or of a river
                let is_near = |p: DVec2| near[site.land.cell_of(p).unwrap()];
                let living = || h.places.iter().filter(|p| p.ended.is_none());
                let all: f64 = living().map(|p| p.people).sum();
                let beside = living().filter(|p| is_near(p.pos));
                let (n, people) = beside.fold((0.0, 0.0), |(n, s), p| (n + 1.0, s + p.people));
                let others = (all - people) / (living().count() as f64 - n);
                writeln!(
                    distances,
                    "{name},{level},{seed},{land_km2},{},{spread},{near_land},{},{}",
                    median(d),
                    people / all,
                    people / n / others
                )
                .unwrap();
            }
            for years in [0.0, 100.0, 200.0, 400.0, 800.0, 2000.0] {
                let h = site.run(&s(years), 1);
                for p in &h.places {
                    writeln!(
                        places,
                        "{name},{level},1,{years},{},{},{},{},{},{}",
                        p.pos.x,
                        p.pos.y,
                        p.people,
                        p.founded,
                        p.ended.unwrap_or(-1.0),
                        p.scarce
                    )
                    .unwrap();
                }
                let bytes = |v: &[f32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>();
                let file = |map: &str| out.join(format!("{name}-{level}-{years}-{map}.f32"));
                std::fs::write(file("fields"), bytes(&h.field_share)).unwrap();
                std::fs::write(file("forest"), bytes(&h.forest_left)).unwrap();
                std::fs::write(file("people"), bytes(h.people_per_km2())).unwrap();
                let need: Vec<f32> = h.need.iter().map(|n| f32::from(*n)).collect();
                std::fs::write(file("need"), bytes(&need)).unwrap();
            }
        }
        let bytes: Vec<u8> = site.land.h.iter().flat_map(|v| v.to_le_bytes()).collect();
        std::fs::write(out.join(format!("{name}-height.f32")), bytes).unwrap();
        let water: Vec<u8> = (0..site.land.len())
            .map(|i| match i {
                _ if site.land.sea[i] => 1,
                _ if site.land.lake[i] => 2,
                _ => u8::from(site.land.stream[i]) * 3,
            })
            .collect();
        std::fs::write(out.join(format!("{name}-water.u8")), water).unwrap();
        for (n, v) in [
            ("total_food", &site.resources.food),
            ("water", &site.resources.water),
        ] {
            let mean = v.iter().map(|v| f64::from(*v)).sum::<f64>() / v.len() as f64;
            println!("{name} {n} {mean:.2}");
        }
    }
    std::fs::write(out.join("curves.csv"), curves).unwrap();
    std::fs::write(out.join("places.csv"), places).unwrap();
    std::fs::write(out.join("distances.csv"), distances).unwrap();
}
