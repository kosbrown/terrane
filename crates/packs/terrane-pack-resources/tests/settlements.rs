//! Tests of Settlements: the test worlds of docs/dev/v127/P3.md (without trade), the walks, and
//! the node.

#![allow(clippy::unwrap_used)]

mod common;
mod settle_worlds;

use common::worlds::{self, TestWorld};
use glam::DVec2;
use settle_worlds::{
    GOOD, Site, Values, hand_made, natural, natural_dry, natural_km, ore_of, valued,
};
use terrane_core::ctx::MemBackend;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::points::PointSet;
use terrane_pack_resources::land::WorkGrid;
use terrane_pack_resources::names::{class, column};
use terrane_pack_resources::settle::ground::WorkGround;
use terrane_pack_resources::settle::model::{
    History, LEVEL_BRONZE, LEVEL_FIRST_FARMERS, LEVEL_GATHERERS, LEVEL_IRON, LEVEL_MACHINES,
    NEED_FOOD, NEED_WATER, NEED_WOOD, Place, SettleSettings,
};
use terrane_pack_resources::settle::numbers::{DIRECTIONS_16, WOOD_REACHES, built_ha};
use terrane_pack_resources::settle::own::{self, Kind, OwnPlace};
use terrane_pack_resources::settle::walk::{Walks, cost_of, metres_of};
use terrane_pack_resources::settlements::{SPEC, SettleState, Settlements, kept_places};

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

fn drawn(points: &[(f64, f64)]) -> Vec<OwnPlace> {
    let place = |&(x, y): &(f64, f64)| OwnPlace::at(DVec2::new(x, y));
    points.iter().map(place).collect()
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
        my_places: drawn(&[(4000.0, 8000.0)]),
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
    let h = good_plain().with_iron_everywhere().run(&s, 1);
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
    })
    .with_iron_everywhere();
    let s = SettleSettings {
        start_level: LEVEL_IRON,
        my_places: drawn(&[place]),
        ..alone(1000.0)
    };
    let (h, curve) = site.watch(&s, 1);
    let people = |year: usize| curve[year / 10].people;
    let most = curve.iter().fold(0.0, |m: f64, v| m.max(v.people));
    // the forest is half used before more people are born
    assert!(most > 320.0, "{most}");
    assert!((200.0..=330.0).contains(&people(600)), "{}", people(600));
    eprintln!(
        "world 4: {:?}",
        curve.iter().map(|v| v.people as i64).collect::<Vec<_>>()
    );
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

/// The settings of the worlds with trade: people start with iron.
fn trade(years: f64) -> SettleSettings {
    SettleSettings {
        years,
        start_level: LEVEL_IRON,
        bad_years: 0.0,
        outside: 0.0,
        ..SettleSettings::default()
    }
}

/// World 2: the good plain with one large iron place.
#[test]
fn trade_makes_one_town_on_the_good_plain() {
    let forest = |x: f64, _: f64| Values {
        wood: 1.0,
        drink: if (x - 8000.0).abs() < 1000.0 {
            50_000.0
        } else {
            1000.0
        },
        ..GOOD
    };
    let site = hand_made(worlds::good_plain().land(), forest).with_ore(
        6000.0,
        6000.0,
        class::IRON,
        true,
        1e9,
    );
    let h = site.run(&trade(800.0), 1);
    let mut people: Vec<f64> = h.places.iter().map(|p| p.people).collect();
    people.sort_by(f64::total_cmp);
    assert!((1000.0..=2500.0).contains(&h.stats.largest));
    assert!((300.0..=800.0).contains(&median(people)));
    assert!((30.0..=70.0).contains(&(h.stats.people_total / 256.0)));
    assert!(h.links.len() + 1 >= h.places.len());
    let off = SettleSettings {
        trade: false,
        ..trade(800.0)
    };
    assert!(site.run(&off, 1).stats.largest <= 850.0);
}

/// Worlds 5 and 9: four villages with food, and a drawn place on poor ground beside iron.
fn mine_world(fields: f32, wild: f32) -> (Site, SettleSettings) {
    let mine = DVec2::new(8000.0, 8000.0);
    let towns = [
        (3500.0, 3500.0),
        (12_500.0, 3500.0),
        (3500.0, 12_500.0),
        (12_500.0, 12_500.0),
    ];
    let site = hand_made(worlds::good_plain().land(), |x, y| {
        let p = DVec2::new(x, y);
        let poor = p.distance(mine) < 3000.0;
        Values {
            fields: if poor { fields } else { 0.7 },
            wild: if poor { wild } else { 1.0 },
            wood: 1.0,
            ..GOOD
        }
    })
    .with_ore(8300.0, 8000.0, class::IRON, false, 1000.0);
    let mut places = vec![(mine.x, mine.y)];
    places.extend(towns);
    let s = SettleSettings {
        my_places: drawn(&places),
        first_places: 5,
        distance: 1e6,
        outside: 1.0,
        ..trade(800.0)
    };
    (site, s)
}

/// People of the drawn place in steps of 10 years.
fn years_of_the_mine(site: &Site, s: &SettleSettings) -> Vec<f64> {
    (0..=80)
        .map(|k| {
            let years = 10.0 * f64::from(k);
            site.run(&SettleSettings { years, ..s.clone() }, 1).places[0].people
        })
        .collect()
}

#[test]
fn a_mine_feeds_a_place_until_the_ore_ends() {
    let (site, s) = mine_world(0.1, 0.3);
    let people = years_of_the_mine(&site, &s);
    let most = people.iter().copied().fold(0.0, f64::max);
    assert!((180.0..=330.0).contains(&most), "{most}");
    let h = site.run(&s, 1);
    assert!(h.mines[0].empty && !h.mines[0].active);
    // the ground alone feeds 150, and a little barter
    assert!((140.0..=180.0).contains(&people[80]), "{}", people[80]);
    assert_eq!(h.stats.ruins, 0);
}

#[test]
fn people_leave_a_mine_on_very_poor_ground() {
    let (mut site, s) = mine_world(0.02, 0.3);
    site.ore[0].tonnes = 3000.0;
    let people = years_of_the_mine(&site, &s);
    let most = people.iter().copied().fold(0.0, f64::max);
    assert!(most > 130.0, "{most}");
    let h = site.run(&s, 1);
    assert!(h.places[0].ended.is_some());
    assert!(h.links.iter().all(|l| l.a != 0 && l.b != 0));
}

/// World 8e: a camp needs much ground, and a coast feeds more people than the inland.
#[test]
fn gatherers_live_in_a_few_camps() {
    let s = SettleSettings {
        start_level: LEVEL_GATHERERS,
        ..quiet(140.0)
    };
    for (fish, least, most) in [(0.0, 13.0, 31.0), (1.0, 60.0, 290.0)] {
        let site = hand_made(worlds::good_plain().land(), |_, _| Values { fish, ..GOOD });
        let h = site.run(&s, 1);
        assert!(
            (least..=most).contains(&h.stats.people_total),
            "{:?}",
            h.stats
        );
        assert!(h.places.iter().all(|p| p.level == LEVEL_GATHERERS));
        assert!(h.field_share.iter().all(|f| *f == 0.0));
        assert!(h.links.is_empty() && h.mines.is_empty());
    }
}

#[test]
fn gatherers_learn_to_farm_where_the_ground_allows_it() {
    let run = |fields: f32, years: f64| {
        let s = SettleSettings {
            start_level: LEVEL_GATHERERS,
            ..quiet(years)
        };
        let values = Values { fields, ..GOOD };
        hand_made(worlds::good_plain().land(), |_, _| values).run(&s, 1)
    };
    let levels = |h: &History| h.places.iter().map(|p| p.level).collect::<Vec<_>>();
    assert_eq!(levels(&run(0.7, 140.0)), [LEVEL_GATHERERS]);
    assert_eq!(levels(&run(0.7, 150.0)), [LEVEL_FIRST_FARMERS]);
    let later = run(0.7, 800.0);
    assert!(later.places.len() > 15 && later.stats.people_total > 3000.0);
    assert!(levels(&later).iter().all(|l| *l == LEVEL_FIRST_FARMERS));
    let poor = run(0.05, 800.0);
    assert!(levels(&poor).iter().all(|l| *l == LEVEL_GATHERERS));
    assert!(poor.stats.people_total < 40.0);
}

/// Machines stay while there is coal and iron, and feed more people. Without coal they are lost.
#[test]
fn machines_need_coal() {
    let run = |coal: bool, start_level: u8, years: f64| {
        let site = hand_made(worlds::good_plain().land(), |_, _| Values {
            wood: 1.0,
            ..GOOD
        });
        let mut site = site.with_ore(6000.0, 6000.0, class::IRON, true, 1e9);
        if coal {
            site = site.with_ore(9000.0, 9000.0, class::COAL, true, 1e9);
        }
        site.run(
            &SettleSettings {
                start_level,
                ..trade(years)
            },
            1,
        )
    };
    let machines = |h: &History| {
        h.places
            .iter()
            .filter(|p| p.level == LEVEL_MACHINES)
            .count()
    };
    let [with, without] = [true, false].map(|coal| run(coal, LEVEL_MACHINES, 1000.0));
    assert!(
        machines(&with) * 2 > with.places.len(),
        "{}",
        machines(&with)
    );
    assert_eq!(machines(&without), 0);
    assert!(without.places.iter().any(|p| p.level == LEVEL_IRON));
    assert!(with.stats.people_total > 1.3 * without.stats.people_total);
    // people at Iron learn it, but not in the first 1,000 years
    assert_eq!(machines(&run(true, LEVEL_IRON, 1000.0)), 0);
    assert!(machines(&run(true, LEVEL_IRON, 2000.0)) > 0);
    assert_eq!(machines(&run(false, LEVEL_IRON, 2000.0)), 0);
}

/// The level Early machines changes nothing in the first 1,000 years of the older levels.
#[test]
fn machines_do_not_change_the_first_1000_years() {
    let site = valued(natural_km(2, 200.0).land());
    assert!(site.ore.iter().any(|o| o.class == class::COAL));
    for start_level in [LEVEL_FIRST_FARMERS, LEVEL_BRONZE, LEVEL_IRON] {
        let [a, b] = [LEVEL_IRON, LEVEL_MACHINES].map(|highest_level| {
            let s = SettleSettings {
                years: 1000.0,
                start_level,
                highest_level,
                ..SettleSettings::default()
            };
            site.run(&s, 1)
        });
        assert_eq!(a, b);
    }
}

/// Tin is very rare in nature, so most worlds go from First farmers to Iron. With copper and a
/// small tin place there is Bronze.
#[test]
fn copper_and_tin_give_bronze() {
    let site = hand_made(worlds::good_plain().land(), |_, _| GOOD)
        .with_ore(8000.0, 8000.0, class::COPPER, true, 1e9)
        .with_ore(8000.0, 8300.0, class::TIN, false, 3.0);
    let s = SettleSettings {
        years: 600.0,
        bad_years: 0.0,
        outside: 0.0,
        ..SettleSettings::default()
    };
    let bronze = (300..=600).step_by(50).map(|y| {
        let h = site.run(
            &SettleSettings {
                years: y.into(),
                ..s.clone()
            },
            1,
        );
        let at_level = h.places.iter().filter(|p| p.level == LEVEL_BRONZE);
        (at_level.count(), h.places.len())
    });
    let bronze: Vec<_> = bronze.collect();
    assert!(bronze.iter().any(|b| b.0 > 0), "{bronze:?}");
}

/// When the only iron place runs out, old metal is melted and used again. The people of the map
/// become fewer over 200 to 300 years and not in one lifetime.
#[test]
fn the_end_of_the_iron_is_slow() {
    let site = hand_made(worlds::good_plain().land(), |_, _| GOOD).with_ore(
        8000.0,
        8000.0,
        class::IRON,
        false,
        6000.0,
    );
    let (_, curve) = site.watch(&trade(3000.0), 1);
    let most = curve.iter().map(|v| v.people).fold(0.0, f64::max);
    let last = curve[curve.len() - 1].people;
    assert!(most > 1.8 * last, "{most} {last}");
    // the years from 90 % to 10 % of the fall
    let below = |share: f64| {
        let line = last + share * (most - last);
        let at = curve.iter().rposition(|v| v.people > line).unwrap();
        f64::from(curve[at].year as f32)
    };
    let years = below(0.1) - below(0.9);
    assert!((150.0..=350.0).contains(&years), "{years}");
}

/// World 6: food in the west, forest in the east, a wall of 80 % with one pass between them. (Over
/// a wall of 60 % people walk in bends: 22 km, less than a day.)
#[test]
fn a_pass_joins_two_valleys() {
    let world = |open: bool| {
        let mut w = worlds::good_plain().bare();
        w.name = "two valleys";
        w.height = std::sync::Arc::new(move |x, y| {
            let wall = (1.0 - (x - 8000.0).abs() / 2000.0).max(0.0);
            let gap = if open {
                ((y - 8000.0).abs() / 700.0).min(1.0)
            } else {
                1.0
            };
            100.0 + 0.002 * y + 1600.0 * wall * gap
        });
        let site = hand_made(w.land(), |x, _| Values {
            fields: if x < 8000.0 { 0.8 } else { 0.25 },
            wood: if x < 8000.0 { 0.08 } else { 1.0 },
            // nobody lives on the wall
            building_ground: f32::from((x - 8000.0).abs() > 2000.0),
            ..GOOD
        });
        site.with_iron_everywhere()
    };
    let west = |site: &Site, trade_on: bool| {
        let s = SettleSettings {
            trade: trade_on,
            ..trade(800.0)
        };
        let h = site.run(&s, 1);
        let is_west = |p: &DVec2| p.x < 8000.0;
        let people: f64 = h
            .places
            .iter()
            .filter(|p| is_west(&p.pos))
            .map(|p| p.people)
            .sum();
        let over = h.links.iter().filter(|l| {
            is_west(&h.places[l.a as usize].pos) != is_west(&h.places[l.b as usize].pos)
        });
        (people, over.count())
    };
    let (open, closed) = (world(true), world(false));
    let (with, links) = west(&open, true);
    let (without, _) = west(&open, false);
    assert!(
        links > 0 && with > 1.2 * without,
        "{with} {without} {links}"
    );
    assert_eq!(west(&closed, true).1, 0);
}

#[test]
fn a_large_world_has_cities_but_no_giant() {
    for (km, years) in [(200.0, 800.0), (1000.0, 800.0)] {
        let mut w = worlds::flat_rock();
        w.info.rect.max = DVec2::splat(km * 1000.0);
        let site = hand_made(w.land(), |_, _| Values { drink: 1e5, ..GOOD }).with_iron_everywhere();
        let h = site.run(&trade(years), 1);
        let mut people: Vec<f64> = h.places.iter().map(|p| p.people).collect();
        people.sort_by(|a, b| b.total_cmp(a));
        assert!(
            (5000.0..=40_000.0).contains(&people[0]),
            "{km} km: {}",
            people[0]
        );
        assert!(people.len() <= 2000);
        // the second city is smaller than the first one, and most places are villages
        assert!(people[people.len() / 2] < 1100.0);
    }
}

/// Good soil in a strip along the river: the fields stretch along it and leave out poor ground.
#[test]
fn fields_take_the_best_ground_and_leave_the_rest() {
    let good = |y: f64| (y - 8000.0).abs() < 500.0;
    let site = hand_made(worlds::good_plain().land(), |_, y| Values {
        fields: if good(y) { 0.9 } else { 0.3 },
        ..GOOD
    });
    let s = SettleSettings {
        my_places: drawn(&[(8000.0, 8000.0)]),
        ..alone(400.0)
    };
    let h = site.run(&s, 1);
    let (mut inside, mut all, mut far) = ([0.0f64; 2], 0.0, 0.0f64);
    for (b, share) in h.field_share.iter().enumerate() {
        let p = (h.grid.region).pixel_center((b % 256) as i64, (b / 256) as i64);
        inside[usize::from(good(p.y))] += f64::from(*share);
        all += f64::from(*share);
        if *share > 0.0 {
            far = far.max((p.x - 8000.0).abs());
        }
    }
    assert!(inside[1] > 0.9 * all, "{inside:?}");
    // longer than wide
    assert!(far > 700.0, "{far}");
    // half a hectare for each person
    let km = h.grid.region.px * 1e-3;
    let km2 = all * km * km;
    let people = h.places[0].people;
    assert!(
        (km2 * 100.0 / people - 0.5).abs() < 0.15,
        "{km2} km2, {people}"
    );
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

/// Histories without trade, and with all that trade brings: ore, links, levels and ruins. And the
/// histories from the first and from the last level.
fn quiet_and_busy() -> [fn(f64) -> SettleSettings; 4] {
    fn from(start_level: u8, years: f64) -> SettleSettings {
        SettleSettings {
            years,
            start_level,
            outside: 1.0,
            ..SettleSettings::default()
        }
    }
    [
        quiet,
        |years| from(LEVEL_IRON, years),
        |years| from(LEVEL_GATHERERS, years),
        |years| from(LEVEL_MACHINES, years),
    ]
}

#[test]
fn a_shorter_history_is_the_start_of_a_longer_one() {
    let mut site = valued(natural(3).land());
    site.ore = ore_of(&site.land, 5);
    for s in quiet_and_busy() {
        let (short, a) = site.watch(&s(300.0), 5);
        let (long, b) = site.watch(&s(800.0), 5);
        assert_eq!(a[..], b[..a.len()]);
        for (p, q) in short.places.iter().zip(&long.places) {
            assert_eq!((p.pos, p.founded, p.mother), (q.pos, q.founded, q.mother));
        }
        for (l, m) in short.links.iter().zip(&long.links) {
            assert!(l.first_year <= 300.0 && m.first_year <= 800.0);
        }
    }
}

#[test]
fn the_history_is_equal_with_any_number_of_threads() {
    let w = natural(4);
    for s in quiet_and_busy() {
        let run = |threads| {
            let pool = EvalPool::new("settle", threads, 0).unwrap();
            pool.install(|| valued(w.land()).run(&s(500.0), 2))
        };
        let one = run(1);
        for threads in [2, 4, 7] {
            assert!(run(threads) == one, "{threads} threads");
        }
    }
}

#[test]
fn places_stand_on_building_ground_and_far_enough_from_each_other() {
    for w in [natural(1), natural_dry(2)] {
        let site = valued(w.land());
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
        my_places: drawn(&[(3000.0, 3000.0), (12_000.0, 12_500.0), (-50.0, 3.0)]),
        ..quiet(0.0)
    };
    let h = good_plain().run(&s, 1);
    assert_eq!(h.places.len(), 3);
    assert_eq!(h.places[0].pos, DVec2::splat(3000.0));
    assert_eq!(h.places[1].pos, DVec2::new(12_000.0, 12_500.0));
    assert!(h.places[0].row == Some(0) && h.places[2].row.is_none());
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
        my_places: drawn(&[(2000.0, 8000.0)]),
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

/// The same state with and without trade: nobody gets a lower limit.
/// A small ledge in steep mountains: a straight circle around it has food for some groups, but
/// people cannot walk that far. No group goes there, to leave again after some decades.
#[test]
fn nobody_settles_on_a_ledge_in_steep_mountains() {
    let ledge = DVec2::new(8100.0, 8000.0);
    // valleys of 400 m with sides of `up` metres
    let places = |up: f64| {
        let mut w = worlds::good_plain();
        w.height = std::sync::Arc::new(move |x, y| {
            let side = ((x / 400.0).rem_euclid(1.0) - 0.5).abs();
            30.0 + 0.005 * x + 0.01 * y + 2.0 * up * side
        });
        let grass = Values {
            fields: 0.0,
            wild: 0.8,
            ..GOOD
        };
        let mut site = hand_made(w.land(), |_, _| grass);
        let near = |i| site.land.center(i).distance(ledge) < 60.0;
        let area = (0..site.land.len()).map(|i| f32::from(u8::from(near(i))));
        site.area = Some(area.collect());
        site.run(&quiet(800.0), 1).places
    };
    // the same ledge in low hills has people
    let hills = places(5.0);
    assert_eq!(hills.len(), 1);
    assert_eq!(hills[0].ended, None);
    let mountains: Vec<_> = (places(140.0).iter())
        .map(|p| (p.founded, p.ended, p.people))
        .collect();
    assert!(mountains.is_empty(), "{mountains:?}");
}

#[test]
fn trade_never_makes_a_place_smaller() {
    let mut start = Vec::new();
    for (k, x) in [5000.0, 7500.0, 10_000.0].into_iter().enumerate() {
        for (j, y) in [3000.0, 6000.0, 9000.0, 12_000.0].into_iter().enumerate() {
            start.push(OwnPlace {
                people: 60 + 90 * ((3 * k + 5 * j) as u32 % 7),
                ..OwnPlace::at(DVec2::new(x, y))
            });
        }
    }
    for w in [natural(1), natural_dry(1)] {
        let site = valued(w.land());
        let run = |trade: bool| {
            let s = SettleSettings {
                trade,
                years: 10.0,
                first_places: 12,
                distance: 1e6,
                my_places: start.clone(),
                ..SettleSettings::default()
            };
            site.run(&s, 1)
        };
        let (on, off) = (run(true), run(false));
        assert!(!on.links.is_empty() && on.places.len() > 8);
        let mut more = 0;
        for (a, b) in on.places.iter().zip(&off.places) {
            assert!(a.can_feed >= b.can_feed - 1e-9, "{a:?} {b:?}");
            more += usize::from(a.can_feed > b.can_feed + 1e-6);
        }
        assert!(more > 0);
    }
}

#[test]
fn the_links_and_the_people_are_sound() {
    for w in [natural(1), natural_dry(2)] {
        let site = valued(w.land());
        for start_level in [LEVEL_FIRST_FARMERS, LEVEL_IRON] {
            let s = SettleSettings {
                start_level,
                years: 900.0,
                ..SettleSettings::default()
            };
            let h = site.run(&s, 4);
            assert!(!h.links.is_empty());
            for l in &h.links {
                assert!(l.a != l.b && l.cost_m > 0.0 && l.cost_m <= 25_000.0);
                assert!((0.0..=1.0).contains(&l.trade));
                assert!(h.places[l.a as usize].ended.is_none());
                assert!(h.places[l.b as usize].ended.is_none());
            }
            for p in &h.places {
                assert!(p.people.is_finite() && p.people >= 0.0 && p.around >= 0.0);
            }
            assert!(h.stats.people_total.is_finite());
        }
    }
}

/// Keep places writes the founding year, the year of the button and the mother; the same ground
/// then gives the same history.
#[test]
fn kept_places_repeat_the_history() {
    for settings in quiet_and_busy() {
        kept_places_repeat(settings);
    }
}

fn kept_places_repeat(settings: fn(f64) -> SettleSettings) {
    let site = valued(natural(2).land());
    let first = site.run(&settings(400.0), 6);
    let kept = kept_places(&first, &[]);
    for years in [0.0, 200.0, 400.0, 800.0] {
        let free = site.run(&settings(years), 6);
        let s = SettleSettings {
            my_places: kept.clone(),
            ..settings(years)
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

/// A copy of a kept row is a new place, and a person can delete a kept place.
#[test]
fn kept_places_can_be_deleted_and_new_ones_added() {
    let site = valued(natural(2).land());
    let first = site.run(&quiet(400.0), 6);
    let mut kept = kept_places(&first, &[]);
    let mother = |h: &History, i: usize| h.places[i].mother.map(|m| h.places[m as usize].pos);
    // a place that is nobody's mother
    let gone = (2..first.places.len())
        .find(|i| !first.places.iter().any(|p| p.mother == Some(*i as u32)))
        .unwrap();
    assert!(gone + 1 < first.places.len());
    let removed = kept.remove(gone);
    let new = OwnPlace {
        pos: removed.pos + DVec2::new(200.0, 0.0),
        ..*kept.last().unwrap()
    };
    kept.push(new);
    let s = SettleSettings {
        my_places: kept,
        ..quiet(400.0)
    };
    let again = site.run(&s, 6);
    assert_eq!(again.places.len(), first.places.len());
    for (i, p) in again.places.iter().enumerate() {
        if p.pos == new.pos {
            assert_eq!((p.founded, p.mother), (0.0, None), "the new place");
            continue;
        }
        let old = (first.places.iter()).position(|q| q.pos == p.pos).unwrap();
        assert_eq!(p.founded, first.places[old].founded);
        assert_eq!(mother(&again, i), mother(&first, old), "place {old}");
    }
}

// ---- My places -------------------------------------------------------------------------------

#[test]
fn a_deleted_place_does_not_come_back() {
    let site = valued(natural(2).land());
    for settings in quiet_and_busy() {
        let settings = |my_places| SettleSettings {
            my_places,
            distance: 1500.0,
            ..settings(800.0)
        };
        let first = site.run(&settings(Vec::new()), 6);
        for gone in [0, first.places.len() / 2] {
            let pos = first.places[gone].pos;
            let row = OwnPlace {
                kind: Kind::Deleted,
                ..OwnPlace::at(pos)
            };
            let h = site.run(&settings(vec![row]), 6);
            assert!(h.places.len() > 5);
            assert!(h.places.iter().all(|p| p.row.is_none()));
            let nearest = (h.places.iter().map(|p| p.pos.distance(pos))).fold(1e9, f64::min);
            assert!(nearest >= 750.0, "{nearest}");
        }
    }
}

#[test]
fn a_city_of_the_user_never_changes_and_sends_people() {
    let site = valued(natural(2).land());
    let first = site.run(&quiet(0.0), 6).places[0].pos;
    for trade in [false, true] {
        let s = SettleSettings {
            my_places: vec![OwnPlace {
                kind: Kind::City,
                ..OwnPlace::at(first)
            }],
            first_places: 1,
            trade,
            ..SettleSettings::default()
        };
        for years in [0.0, 100.0, 1500.0] {
            let h = site.run(&SettleSettings { years, ..s.clone() }, 6);
            let city = &h.places[0];
            assert_eq!((city.people, city.around), (10_000.0, 0.0));
            assert!(city.ended.is_none() && city.can_feed > 0.0 && city.can_feed < 10_000.0);
            assert!(years == 0.0 || h.places.iter().any(|p| p.mother == Some(0)));
            assert!(h.places.iter().all(|p| p.people.is_finite()));
        }
    }
}

/// With My places only, the map after Keep places is the same one, and no other place begins.
#[test]
fn only_my_places_shows_the_kept_map() {
    for km in [16.0, 200.0] {
        let site = valued(natural_km(2, km).land());
        for settings in quiet_and_busy() {
            for kept_year in [0.0, 1000.0] {
                only_my_places_shows(&site, settings, kept_year);
            }
        }
    }
}

fn only_my_places_shows(site: &Site, settings: fn(f64) -> SettleSettings, kept_year: f64) {
    let first = site.run(&settings(kept_year), 6);
    assert!(first.places.iter().any(|p| p.ended.is_none()));
    for years in [0.0, kept_year] {
        let s = SettleSettings {
            my_places: own::read(
                &Params::new().with(own::MY_PLACES, own::write(&kept_places(&first, &[]))),
            )
            .unwrap(),
            only_my_places: true,
            ..settings(years)
        };
        let h = site.run(&s, 6);
        assert_eq!(h.stats.steps, 0);
        assert_eq!(h.places.len(), first.places.len());
        for (a, b) in h.places.iter().zip(&first.places) {
            let key = |p: &Place| {
                let lives = (p.people.to_bits(), p.ended.is_none());
                (
                    p.pos.to_array(),
                    p.founded,
                    lives,
                    p.mother,
                    p.level,
                    p.fixed,
                )
            };
            assert_eq!(key(a), key(b));
            if b.ended.is_none() {
                assert!((a.around - b.around).abs() < 1e-6 * (1.0 + b.around));
            }
        }
        assert!((h.stats.people_total / first.stats.people_total - 1.0).abs() < 1e-9);
        let most = (h.field_share.iter().zip(&first.field_share))
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(most < 1e-4, "fields: {most}");
        let mean = (h.forest_left.iter().zip(&first.forest_left))
            .map(|(a, b)| (a - b).abs())
            .sum::<f32>()
            / h.forest_left.len() as f32;
        // Years counts for the forest, which no row can keep
        assert!(years < kept_year || mean < 0.05, "forest: {mean}");
    }
}

/// Keep places with My places only does not change the year of the rows: History goes on from there.
#[test]
fn a_second_keep_does_not_move_the_kept_year() {
    let site = valued(natural_km(2, 200.0).land());
    let run = |rows: &[OwnPlace], years: f64, only_my_places: bool| {
        let s = SettleSettings {
            years,
            my_places: rows.to_vec(),
            only_my_places,
            ..SettleSettings::default()
        };
        site.run(&s, 6)
    };
    let kept = kept_places(&run(&[], 400.0, false), &[]);
    let map = |h: &History| -> Vec<_> {
        let bits = |p: &Place| (p.pos.to_array(), p.people.to_bits(), p.ended.is_none());
        h.places.iter().map(bits).collect()
    };
    for (years, later) in [(200.0, 400.0), (600.0, 800.0)] {
        let again = kept_places(&run(&kept, years, true), &kept);
        assert!(again.iter().all(|r| r.kept == 400));
        assert_eq!(
            map(&run(&again, later, false)),
            map(&run(&kept, later, false))
        );
    }
}

/// A person can keep the places of year 0, and nothing comes in the place of a deleted one.
#[test]
fn places_kept_in_year_0_stay() {
    let site = valued(natural(2).land());
    let first = site.run(&quiet(0.0), 6);
    let mut rows = kept_places(&first, &[]);
    rows[0].kind = Kind::Deleted;
    let s = SettleSettings {
        my_places: rows,
        ..quiet(0.0)
    };
    assert_eq!(site.run(&s, 6).places.len(), first.places.len() - 1);
}

/// All kept places are deleted: the ground stays empty, and no notice says a wrong reason.
#[test]
fn all_places_deleted_gives_an_empty_map() {
    let w = natural(2);
    let site = valued(w.land());
    for kept_year in [0.0, 400.0] {
        let mut rows = kept_places(&site.run(&quiet(kept_year), 6), &[]);
        rows.iter_mut().for_each(|r| r.kind = Kind::Deleted);
        for from in ["history", "mine"] {
            let params = [
                ("my_places", own::write(&rows)),
                ("come_from", ParamValue::Enum(from.into())),
                ("years", ParamValue::Float(400.0)),
            ];
            let mut b = node(&w, &site, &params);
            assert_eq!(run(&mut b, |st| st.history.places.len()), 0);
            let text = b.warnings().first().cloned().unwrap_or_default();
            assert!(
                !text.contains("empty") && !text.contains("good enough"),
                "{text}"
            );
        }
    }
}

#[test]
fn trade_links_join_all_of_my_places() {
    let site = good_plain();
    let at = |x: f64, y: f64, kind: Kind| OwnPlace {
        kind,
        ..OwnPlace::at(DVec2::new(x, y))
    };
    let s = SettleSettings {
        my_places: vec![
            at(1500.0, 1500.0, Kind::City),
            at(14_500.0, 14_500.0, Kind::City),
            at(8000.0, 8200.0, Kind::Hamlet),
            at(14_000.0, 2000.0, Kind::Hamlet),
            at(2000.0, 12_000.0, Kind::ByItself),
        ],
        only_my_places: true,
        ..SettleSettings::default()
    };
    let h = site.run(&s, 1);
    let people: Vec<f64> = h.places.iter().map(|p| p.people).collect();
    assert_eq!(people, [10_000.0, 10_000.0, 40.0, 40.0, 250.0]);
    // every place is on the net
    let mut seen = vec![0u32];
    let mut k = 0;
    while k < seen.len() {
        for l in &h.links {
            for (a, b) in [(l.a, l.b), (l.b, l.a)] {
                if a == seen[k] && !seen.contains(&b) {
                    seen.push(b);
                }
            }
        }
        k += 1;
    }
    assert_eq!(seen.len(), 5, "{:?}", h.links);
    // the way between the cities goes through the hamlet in the middle and is the main one
    let trade = |a: u32, b: u32| {
        let l = (h.links.iter()).find(|l| (l.a, l.b) == (a, b) || (l.a, l.b) == (b, a));
        l.map_or(0.0, |l| l.trade)
    };
    let main = trade(0, 1).max(trade(0, 2).min(trade(1, 2)));
    assert!(main > 0.9, "{:?}", h.links);
    assert!(trade(0, 3) < 0.7 && trade(1, 3) < 0.7, "{:?}", h.links);
    let off = SettleSettings { trade: false, ..s };
    assert!(site.run(&off, 1).links.is_empty());
}

/// A road goes only along a link on land, so places that a walk joins do not depend on a boat.
#[test]
fn my_places_have_links_on_land() {
    let site = valued(natural(2).land());
    let (g, walks) = walks_of(&site);
    let w = g.grid.w as usize;
    // places on the shore, where a boat is the shortest way
    let shore: Vec<usize> = (w..g.len() - w)
        .filter(|b| g.land[*b] && g.water[*b - 1] | g.water[*b + 1])
        .collect();
    let blocks: Vec<usize> = shore.iter().copied().step_by(shore.len() / 8).collect();
    let s = SettleSettings {
        my_places: (blocks.iter()).map(|b| OwnPlace::at(g.spot[*b])).collect(),
        only_my_places: true,
        ..SettleSettings::default()
    };
    let h = site.run(&s, 6);
    let walks = walks.without_boats();
    let blocks = blocks.iter().enumerate().map(|(i, b)| (i as u16, *b));
    let owners = walks.owners(blocks, &|| Ok(())).unwrap();
    let groups = |pairs: &mut dyn Iterator<Item = (u32, u32)>| {
        let mut group: Vec<usize> = (0..h.places.len()).collect();
        for (a, b) in pairs {
            let (a, b) = (group[a as usize], group[b as usize]);
            group.iter_mut().filter(|g| **g == a).for_each(|g| *g = b);
        }
        group
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    };
    let walked = walks.neighbours(&owners);
    let can = groups(&mut walked.iter().map(|n| (n.a.into(), n.b.into())));
    let on_land = groups(&mut h.links.iter().filter(|l| !l.by_boat).map(|l| (l.a, l.b)));
    assert_eq!(on_land, can);
}

/// One notice for each case of My places.
#[test]
fn my_places_have_their_notices() {
    let w = natural(2);
    let site = valued(w.land());
    let land = site.run(&quiet(0.0), 6).places[0].pos;
    let notice = |rows: &[OwnPlace], from: &str| {
        let params = [
            ("my_places", own::write(rows)),
            ("come_from", ParamValue::Enum(from.into())),
            ("years", ParamValue::Float(0.0)),
        ];
        let mut b = node(&w, &site, &params);
        run(&mut b, |_| ());
        b.warnings().first().cloned().unwrap_or_default()
    };
    let city = OwnPlace {
        kind: Kind::City,
        ..OwnPlace::at(land)
    };
    let sea = OwnPlace::at(DVec2::splat(-500.0));
    for from in ["history", "mine"] {
        assert!(notice(&[city], from).starts_with("1 of My places has more people than its land"));
        assert!(notice(&[city, sea], from).starts_with("1 of My places is in water"));
        assert!(notice(&[sea, sea], from).starts_with("2 of My places are in water"));
    }
    assert!(notice(&[], "mine").starts_with("My places is empty."));
    assert_eq!(notice(&[OwnPlace::at(land)], "mine"), "");
}

/// People stay gatherers without fields, and lose their machines without coal.
#[test]
fn the_first_and_the_last_level_have_their_notices() {
    let w = natural(2);
    let site = valued(w.land());
    assert!(!site.ore.iter().any(|o| o.class == class::COAL));
    let mut no_fields = valued(w.land());
    no_fields.resources.fields.fill(0.0);
    let notice = |site: &Site, level: &str, years: f64| {
        let params = [
            ("start_level", ParamValue::Enum(level.into())),
            ("years", ParamValue::Float(years)),
        ];
        let mut b = node(&w, site, &params).input("mineral_places", PointSet::default());
        run(&mut b, |_| ());
        b.warnings().first().cloned().unwrap_or_default()
    };
    assert!(notice(&no_fields, "gatherers", 300.0).starts_with("No good ground for fields"));
    assert!(!notice(&site, "gatherers", 100.0).contains("fields"));
    assert!(notice(&site, "machines", 800.0).starts_with("No coal here"));
    assert!(!notice(&site, "machines", 50.0).contains("coal"));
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
    let site = valued(natural(5).land());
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
    let site = valued(w.land());
    let mut b = node(&w, &site, &[("trade", ParamValue::Bool(false))]);
    let (history, places) = run(&mut b, |s| (s.history.clone(), s.places.clone()));
    let s = SettleSettings {
        trade: false,
        ..SettleSettings::default()
    };
    let mut same = valued(w.land());
    // no wire on Mineral Places
    same.ore.clear();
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

/// A camp has no fields and no stone, so these are never the need that is missing.
#[test]
fn the_notice_names_what_a_camp_needs() {
    let bad = |v: Values| Values {
        needs: [0.8, 0.0, 0.9, 0.0, 1.0],
        fields: 0.0,
        ..v
    };
    let dry = Values {
        drink: 0.0,
        needs: [0.0, 0.0, 0.9, 0.0, 1.0],
        ..GOOD
    };
    let bare = Values {
        wood: 0.0,
        needs: [0.8, 0.0, 0.0, 0.0, 1.0],
        ..GOOD
    };
    let empty = bad(Values { wild: 0.0, ..GOOD });
    let steep = bad(Values {
        building_ground: 0.0,
        ..GOOD
    });
    let cases = [
        (dry, "Water"),
        (bare, "Firewood"),
        (empty, "Food"),
        (steep, "Good land"),
    ];
    for (values, need) in cases {
        let w = worlds::good_plain();
        let site = hand_made(w.land(), |_, _| values);
        let start = ParamValue::Enum("gatherers".into());
        let mut b = node(&w, &site, &[("start_level", start)]);
        let places = run(&mut b, |s| s.places.len());
        let text = format!("No place is good enough. {need} is missing.");
        assert_eq!((places, &b.warnings()[0]), (0, &text));
    }
}

/// The values of the needs can be good while the amounts are too small for a group.
#[test]
fn the_notice_names_what_keeps_first_farmers_away() {
    let bare = Values { wood: 0.0, ..GOOD };
    let dry = Values { drink: 0.5, ..GOOD };
    let hungry = Values {
        fields: 0.0,
        wild: 0.0,
        ..GOOD
    };
    let no_stone = Values {
        needs: [0.8, 0.5, 0.9, 0.0, 1.0],
        ..GOOD
    };
    // the smallest value of `needs` is the land, but people can build here
    let poor_land = |v: Values| Values {
        needs: [0.8, 0.5, 0.9, 0.9, 0.1],
        ..v
    };
    let steep = Values {
        building_ground: 0.0,
        ..GOOD
    };
    let cases = [
        (bare, "Firewood"),
        (poor_land(bare), "Firewood"),
        (dry, "Water"),
        (poor_land(dry), "Water"),
        (hungry, "Food"),
        (no_stone, "Building material"),
        (steep, "Good land"),
    ];
    for (values, need) in cases {
        let w = worlds::good_plain();
        let site = hand_made(w.land(), |_, _| values);
        let mut b = node(&w, &site, &[]);
        let places = run(&mut b, |s| s.places.len());
        let text = format!("No place is good enough. {need} is missing.");
        assert_eq!((places, &b.warnings()[0]), (0, &text));
    }
}

#[test]
fn grass_feeds_only_hamlets() {
    let grass = Values {
        fields: 0.0,
        ..GOOD
    };
    let s = SettleSettings {
        my_places: drawn(&[(4000.0, 8000.0)]),
        ..alone(1500.0)
    };
    let h = hand_made(worlds::good_plain().land(), |_, _| grass).run(&s, 1);
    let people = h.places[0].people;
    assert!((people - 126.0).abs() < 0.06 * 126.0, "{people}");
}

#[test]
fn the_maps_of_the_history_add_up() {
    let site = valued(natural(1).land());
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

/// How many of 20 different lands have metal in the year 800, for some values of Outside trade.
#[test]
#[ignore = "prints numbers for the report"]
fn metal_on_twenty_lands() {
    for (name, wet) in [("wet", true), ("dry", false)] {
        let sites: Vec<Site> = (1..=20)
            .map(|i| {
                let w = if wet { natural(i) } else { natural_dry(i) };
                let mut site = valued(w.land_at(1024));
                site.ore = ore_of(&site.land, i);
                site
            })
            .collect();
        for start_level in [LEVEL_FIRST_FARMERS, LEVEL_IRON] {
            for outside in [0.0, 0.1, 0.2, 0.3, 0.4, 0.6, 1.0] {
                let s = SettleSettings {
                    years: 800.0,
                    start_level,
                    outside,
                    ..SettleSettings::default()
                };
                let (mut lands, mut ruins, mut empty) = (0, 0, 0);
                let mut share = Vec::new();
                for (i, site) in (1..).zip(&sites) {
                    let h = site.run(&s, i);
                    let living = h.places.iter().filter(|p| p.ended.is_none());
                    let metal = living.clone().filter(|p| p.level > LEVEL_FIRST_FARMERS);
                    let (living, metal) = (living.count(), metal.count());
                    empty += usize::from(living == 0);
                    lands += usize::from(metal > 0);
                    ruins += usize::from(h.stats.ruins > 0);
                    share.push(metal as f64 / living.max(1) as f64);
                }
                println!(
                    "LANDS {name} level {start_level} outside {outside}: metal on {lands} of 20, median share of places {:.2}, ruins on {ruins}, no people on {empty}",
                    median(share)
                );
            }
        }
    }
}

/// The look at growth (docs/dev/v127/P3.md, section 11): seeds 1 to 20 on a wet and a dry world of
/// 16 km, with trade when `TERRANE_SETTLE_TRADE` is 1. Writes the curves and the maps as CSV files
/// into `TERRANE_SETTLE_OUT`. `TERRANE_SETTLE_OUTSIDE` sets Outside trade.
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
    let trade = std::env::var("TERRANE_SETTLE_TRADE").is_ok_and(|v| v == "1");
    let outside = std::env::var("TERRANE_SETTLE_OUTSIDE")
        .map_or(SettleSettings::default().outside, |v| v.parse().unwrap());
    let mut curves = String::from("world,level,seed,year,people,places,ruins,largest,w,f,o,b,l\n");
    let mut places = String::from("world,level,seed,year,x,y,people,founded,ended,scarce\n");
    let mut links = String::from("world,level,year,ax,ay,bx,by,trade\n");
    let mut distances =
        String::from("world,level,seed,land_km2,median_m,spread,near_land,near_people,ratio\n");
    let mut trades = String::from(
        "world,level,seed,land_km2,living,ruins,people,largest,towns,town_people,bronze,iron,links,link_m,mines\n",
    );
    for (name, w) in [("wet", natural(1)), ("dry", natural_dry(1))] {
        let mut site = valued(w.land_at(1024));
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
                trade,
                outside,
                ..SettleSettings::default()
            };
            for seed in 1..=20 {
                // each seed has its own ore
                site.ore = ore_of(&site.land, seed);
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
                let h8 = site.run(&s(800.0), seed);
                let living: Vec<_> = h8.places.iter().filter(|p| p.ended.is_none()).collect();
                let at_level = |l: u8| living.iter().filter(|p| p.level == l).count();
                let towns: f64 = (living.iter().map(|p| p.people).filter(|p| *p >= 1000.0)).sum();
                let way: Vec<f64> = h8.links.iter().map(|l| l.cost_m).collect();
                let way = if way.is_empty() { 0.0 } else { median(way) };
                writeln!(
                    trades,
                    "{name},{level},{seed},{land_km2},{},{},{},{},{},{towns},{},{},{},{way},{}",
                    living.len(),
                    h8.stats.ruins,
                    h8.stats.people_total,
                    h8.stats.largest,
                    h8.stats.towns,
                    at_level(LEVEL_BRONZE),
                    at_level(LEVEL_IRON),
                    h8.links.len(),
                    h8.mines.iter().filter(|m| m.active).count()
                )
                .unwrap();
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
            site.ore = ore_of(&site.land, 1);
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
                for l in &h.links {
                    let (a, b) = (h.places[l.a as usize].pos, h.places[l.b as usize].pos);
                    let (x, y, u, v) = (a.x, a.y, b.x, b.y);
                    writeln!(links, "{name},{level},{years},{x},{y},{u},{v},{}", l.trade).unwrap();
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
    std::fs::write(out.join("trade.csv"), trades).unwrap();
    std::fs::write(out.join("links.csv"), links).unwrap();
    std::fs::write(out.join("distances.csv"), distances).unwrap();
}
