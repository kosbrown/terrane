//! Tests of Resource Map: the rules of docs/dev/v127/P2.md, "Tests that must pass".

#![allow(clippy::unwrap_used)]

mod common;

use common::worlds::{self, TestWorld};
use glam::DVec2;
use std::sync::Arc;
use terrane_core::ctx::{LevelInfo, MemBackend};
use terrane_core::data::Data;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::{DRect, Region};
use terrane_core::registry::Registry;
use terrane_core::world::WorldInfo;
use terrane_pack_resources::geology::OrePlace;
use terrane_pack_resources::land::{Land, STREAM_PEOPLE, reach_m};
use terrane_pack_resources::names::{class, key, notice};
use terrane_pack_resources::resource::places::{join, ore_places, ore_points};
use terrane_pack_resources::resource::sources::{Sources, Wires};
use terrane_pack_resources::resource::{
    MineralView, ResourceSettings, Resources, WayView, resources, stream_people,
};
use terrane_pack_resources::resource_map::ResourceMap;
use terrane_testkit::golden::Golden;

/// Common rock with a little clay and stone, and no ore.
fn rock(l: &Land) -> MineralView {
    let all = |v: f32| vec![v; l.len()];
    MineralView {
        wells: all(0.7),
        soil: all(1.0),
        clay: all(0.1),
        stone: all(0.2),
        peat: all(0.0),
        salt: all(0.0),
        places: Vec::new(),
    }
}

fn ways(l: &Land, v: f32) -> WayView {
    let all = |v: f32| vec![v; l.len()];
    WayView {
        value: all(v),
        harbour: all(0.0),
        pass: all(0.0),
        boat: all(0.0),
        places: Vec::new(),
    }
}

fn run(l: &Land, s: &ResourceSettings, m: &MineralView, w: &WayView) -> Resources {
    resources(l, s, m, w, &|| Ok(())).unwrap()
}

fn plain_run(l: &Land) -> Resources {
    run(l, &ResourceSettings::default(), &rock(l), &ways(l, 0.0))
}

/// The maps that hold 0 to 1.
fn shares(r: &Resources) -> [&Vec<f32>; 14] {
    [
        &r.water,
        &r.food,
        &r.firewood,
        &r.building,
        &r.land_value,
        &r.metals,
        &r.ways,
        &r.total,
        &r.fields,
        &r.wild,
        &r.wood,
        &r.wood_reach,
        &r.building_ground,
        &r.peat,
    ]
}

fn count_true(v: &[bool]) -> usize {
    v.iter().filter(|x| **x).count()
}

fn mean(v: &[f32], of: &[bool]) -> f64 {
    let (mut sum, mut n) = (0.0, 0);
    for (v, _) in v.iter().zip(of).filter(|(_, o)| **o) {
        sum += f64::from(*v);
        n += 1;
    }
    sum / f64::from(n.max(1))
}

fn ore(land: &Land, x: f64, y: f64, class: u16) -> OrePlace {
    OrePlace {
        pos: land.world.rect.min + DVec2::new(x, y),
        class,
        large: true,
        tonnes: 1000.0,
        appear: 0.0,
    }
}

#[test]
fn every_value_is_in_its_range_and_0_on_water() {
    let at_place = ResourceSettings {
        at_place: true,
        ..ResourceSettings::default()
    };
    for w in worlds::all() {
        let l = w.land_at(128);
        let mut m = rock(&l);
        m.places = vec![
            ore(&l, 900.0, 900.0, class::COAL),
            ore(&l, 1.0, 1.0, class::TIN),
        ];
        m.peat = vec![0.3; l.len()];
        m.salt = vec![0.4; l.len()];
        let r = run(&l, &at_place, &m, &ways(&l, 0.5));
        let p = r.place.as_ref().unwrap();
        let place = [&p.food, &p.firewood, &p.building, &p.land_value, &p.total];
        for v in shares(&r).into_iter().chain(place) {
            assert_eq!(v.len(), l.len(), "{}", w.name);
            for (i, v) in v.iter().enumerate() {
                assert!((0.0..=1.0).contains(v), "{} {v}", w.name);
                assert!(l.land[i] || *v == 0.0, "{}", w.name);
            }
        }
        for (v, max) in [(&r.fish, 26.0), (&r.people, 1e9), (&r.drink, 1e9)] {
            assert!(v.iter().all(|v| (0.0..=max).contains(v)), "{}", w.name);
        }
        assert!(r.cold.iter().all(|v| (0.5..=2.5).contains(v)));
        assert!(r.springs.iter().all(|p| w.info.rect.contains(*p)));
    }
    let l = worlds::all_sea().land_at(64);
    let r = plain_run(&l);
    assert!(shares(&r).iter().all(|v| v.iter().all(|v| *v == 0.0)));
    assert!(r.springs.is_empty());
}

#[test]
fn the_total_is_the_smallest_need_and_metals_and_ways_only_help() {
    for w in [worlds::good_plain(), worlds::mountains(), worlds::coast()] {
        let l = w.land_at(128);
        let s = ResourceSettings::default();
        let none = plain_run(&l);
        let least = |r: &Resources, i: usize| {
            [&r.water, &r.food, &r.firewood, &r.building, &r.land_value]
                .iter()
                .map(|v| v[i])
                .fold(1.0, f32::min)
        };
        for i in 0..l.len() {
            assert!((none.total[i] - least(&none, i) / 1.4).abs() < 1e-6);
        }
        // ore of every kind at one place on land, and good ways
        let mut m = rock(&l);
        let c = l.side * 0.3;
        m.places = [class::COPPER, class::TIN, class::IRON, class::SALT]
            .map(|k| ore(&l, c, c, k))
            .to_vec();
        let metals = run(&l, &s, &m, &ways(&l, 0.0));
        let both = run(&l, &s, &m, &ways(&l, 1.0));
        let better = (0..l.len())
            .filter(|&i| both.total[i] > none.total[i])
            .count();
        // few cells of the mountains are good at all
        assert!(better > 200, "{} {better}", w.name);
        for i in 0..l.len() {
            assert!(metals.total[i] >= none.total[i]);
            assert!(both.total[i] >= metals.total[i]);
            assert_eq!(least(&both, i), least(&none, i), "metals are no need");
        }
        // the land cell that is nearest to the ore
        let near = (0..l.len())
            .filter(|&i| l.land[i])
            .min_by(|&a, &b| {
                let d = |i| l.center(i).distance(m.places[0].pos);
                d(a).total_cmp(&d(b))
            })
            .unwrap();
        assert!(both.metals[near] > 0.99, "{}", w.name);
        let full = both.total[near] - least(&both, near);
        assert!(full.abs() < 0.01, "{full}");
    }
}

#[test]
fn no_land_value_on_slopes_above_building_slope() {
    let l = worlds::mountains().land();
    for slope in [5.0, 15.0, 30.0] {
        let s = ResourceSettings {
            building_slope: slope,
            at_place: true,
            ..ResourceSettings::default()
        };
        let r = run(&l, &s, &rock(&l), &ways(&l, 0.0));
        let place = &r.place.as_ref().unwrap().land_value;
        for (deg, v) in l.slope_deg.iter().zip(r.land_value.iter().zip(place)) {
            assert!(f64::from(*deg) <= slope || v == (&0.0, &0.0));
        }
        assert!(r.land_value.iter().any(|v| *v > 0.05), "{slope}");
    }
}

#[test]
fn steep_fields_follow_farm_slope() {
    let l = worlds::mountains().land();
    for farm in [1.0, 10.0, 25.0, 100.0] {
        let s = ResourceSettings {
            farm_slope: farm,
            ..ResourceSettings::default()
        };
        let r = run(&l, &s, &rock(&l), &ways(&l, 0.0));
        for i in 0..l.len() {
            let percent = 100.0 * fmath::tan64(f64::from(l.slope_deg[i]).to_radians());
            assert!(percent < farm * 1.0001 || r.fields[i] == 0.0);
        }
    }
}

/// In a desert, people have fields only beside a river that comes from far away.
#[test]
fn dry_land_has_fields_only_near_fresh_water() {
    let mut l = worlds::dry_river().land();
    // the runoff of this desert is 0: without a river from far away nobody can live here
    assert!(plain_run(&l).water.iter().all(|v| *v == 0.0));
    for i in 0..l.len() {
        if l.stream[i] {
            l.discharge[i] = 5.0;
        }
    }
    let r = plain_run(&l);
    let (mut fields, mut near) = (0, 0);
    for i in 0..l.len() {
        if r.fields[i] > 0.3 {
            fields += 1;
            near += usize::from((l.center(i).x - 8000.0).abs() < 1000.0);
        }
    }
    assert!(fields > l.len() / 50, "{fields}");
    assert!(near as f64 > 0.9 * fields as f64, "{near} of {fields}");
}

#[test]
fn a_good_plain_is_better_than_mountains_and_a_desert() {
    let good = worlds::good_plain().land();
    let total = |l: &Land| mean(&plain_run(l).total, &l.land);
    let best = total(&good);
    assert!(best > 0.15, "{best}");
    // a desert whose river carries nothing, and slopes that are too steep
    for w in [
        worlds::mountains(),
        worlds::dry_river(),
        worlds::salt_basin(),
    ] {
        let other = total(&w.land());
        assert!(other < best / 2.0, "{} {other} {best}", w.name);
    }
}

#[test]
fn a_salt_lake_gives_no_drinking_water_and_a_fresh_one_does() {
    let salt = worlds::salt_basin().land();
    let shore = salt.cell_of(DVec2::new(8000.0, 10_150.0)).unwrap();
    let r = plain_run(&salt);
    assert!(
        salt.land[shore] && r.water[shore] < 0.4,
        "{}",
        r.water[shore]
    );
    assert!(r.fish[shore] == 0.0);
    // the same bowl with fresh water
    let mut fresh = salt.clone();
    fresh.salt_lake.fill(false);
    let r = plain_run(&fresh);
    assert!(r.water[shore] > 0.9);
    assert!(r.fish[shore] > 0.5);
    // about 12.6 km2 of lake for 10,000 people each
    let people = f64::from(r.drink[shore]);
    assert!((110_000.0..140_000.0).contains(&people), "{people}");
}

#[test]
fn a_wide_river_has_the_flow_of_its_middle() {
    let w = worlds::good_plain();
    let l = w.land();
    let people = stream_people(&l, &|| Ok(())).unwrap();
    let row = l.region.w as usize;
    let mouth = [row / 2 - 1, row / 2];
    let most = mouth
        .map(|i| l.discharge[i])
        .into_iter()
        .fold(0.0, f32::max);
    for i in mouth {
        assert!(l.stream[i]);
        let flow = f64::from(people[i]) / 86_400.0 / 1000.0 * 50.0;
        assert!((flow - f64::from(most)).abs() < 0.02 * f64::from(most));
    }
    assert!((0..l.len()).all(|i| l.stream[i] || people[i] == 0.0));
    assert!(f64::from(people[mouth[0]]) > STREAM_PEOPLE);
}

#[test]
fn springs_come_at_the_foot_of_steep_ground_and_not_beside_a_river() {
    assert!(plain_run(&worlds::good_plain().land()).springs.is_empty());
    // a plain, and from y = 8 km a slope 1.5 km wide with a gully for each km
    let foot = |river: bool| TestWorld {
        name: "foot",
        height: Arc::new(|x, y| {
            let up = (y - 8000.0).clamp(0.0, 1500.0);
            let gully = fmath::cos64(x / 1000.0 * std::f64::consts::TAU);
            100.0 + 0.01 * y + 0.4 * up - 0.12 * up.min(1500.0 - up) * gully
        }),
        water: Some(Arc::new(move |_, y, px| {
            if river && (y - 7900.0).abs() < px {
                worlds::Kind::Fresh
            } else {
                worlds::Kind::Dry
            }
        })),
        trees: None,
        ..worlds::good_plain()
    };
    let l = foot(false).land_at(512);
    let r = plain_run(&l);
    assert!(r.springs.len() > 3, "{}", r.springs.len());
    let side = 1500.0 * reach_m(0.0, l.side, l.px) / 2000.0;
    for (n, a) in r.springs.iter().enumerate() {
        let i = l.cell_of(*a).unwrap();
        assert!(l.slope_deg[i] < 7.0 && r.water[i] >= 0.8 - 1e-6);
        assert!((7700.0..9700.0).contains(&a.y), "{a}");
        for b in &r.springs[..n] {
            assert!(a.distance(*b) >= side);
        }
    }
    let beside = plain_run(&foot(true).land_at(512)).springs;
    assert!(!beside.iter().any(|a| (a.y - 7900.0).abs() < 200.0));
}

#[test]
fn special_worlds() {
    // flat, no water: no flood, so all of it is good for houses
    let l = worlds::flat_rock().land_at(128);
    let r = plain_run(&l);
    assert!(mean(&r.land_value, &l.land) > 0.99);
    assert!(mean(&r.fields, &l.land) < 0.01, "bare rock");
    // 1000 km: the reach is 3 cells or more
    let l = worlds::large().land_at(128);
    assert!(reach_m(0.0, l.side, l.px) >= 3.0 * l.px);
    assert!(plain_run(&l).total.iter().any(|v| *v > 0.1));
    // not square: the reach comes from the shorter side
    let l = worlds::long().land_at(128);
    assert_eq!(reach_m(0.0, l.side, l.px), 2000.0);
    // a setting that is wider than the world, and settings at their ends
    for (reach, height) in [(100_000.0, 0.0), (1.0, 50.0)] {
        let s = ResourceSettings {
            reach,
            height_above_water: height,
            farm_slope: 1.0,
            building_slope: 1.0,
            people_on_best_fields: 1000.0,
            ..ResourceSettings::default()
        };
        let l = worlds::good_plain().land_at(64);
        let r = run(&l, &s, &rock(&l), &ways(&l, 0.0));
        assert!(r.total.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn sea_salt_counts_at_the_coast_and_not_around_a_salt_place() {
    let l = worlds::coast().land();
    let mut m = rock(&l);
    let coast = l.cell_of(DVec2::new(9900.0, 2000.0)).unwrap();
    m.salt[coast] = 0.5;
    let none = ways(&l, 0.0);
    let s = ResourceSettings::default();
    let with = run(&l, &s, &m, &none);
    assert!(with.metals[coast] > 0.3 && with.metals[coast] < 0.4);
    // the spot of a salt place in the key changes nothing
    m.salt[coast] = 0.0;
    m.places = vec![ore(&l, 5000.0, 5000.0, class::SALT)];
    let plain = run(&l, &s, &m, &none);
    for i in 0..l.len() {
        if l.center(i).distance(DVec2::splat(5000.0)) < 1200.0 {
            m.salt[i] = 0.7;
        }
    }
    let spot = run(&l, &s, &m, &none);
    assert_eq!(plain.metals, spot.metals);
}

#[test]
fn places_go_to_points_and_back() {
    let l = worlds::good_plain().land_at(64);
    let mut a = ore(&l, 100.0, 200.0, class::IRON);
    a.large = false;
    let b = ore(&l, 5000.0, 9000.0, class::SALT);
    let set = ore_points(&[a, b], &l);
    assert_eq!(ore_places(&set), [a, b]);
    assert_eq!(set.z[1], l.h[l.cell_of(b.pos).unwrap()]);
    let other: PointSet = [Point {
        class: class::PASS,
        ..Point::at([1.0, 2.0])
    }]
    .into_iter()
    .collect();
    let all = join(&[&other, &set]);
    assert!(all.is_consistent());
    assert_eq!(
        all.extra.column("tonnes"),
        Some(&[-1.0, 1000.0, 1000.0][..])
    );
    assert_eq!(ore_places(&all).len(), 2, "a pass is no ore");
}

#[test]
fn ore_comes_from_the_wire_then_the_keys() {
    let w = worlds::good_plain();
    let l = w.land_at(64);
    let spot = |x0: u32| {
        Arc::new(Field::from_fn(FieldKind::Mask, l.region, move |x, y, _| {
            f32::from(x == x0 && y == 20)
        }))
    };
    let full = Arc::new(Field::filled(FieldKind::Mask, l.region, 0.75));
    let mut masks = w.masks(l.region);
    masks.insert(key::DEPOSIT_COPPER, spot(10)).unwrap();
    let wire = ore_points(&[ore(&l, 9000.0, 9000.0, class::TIN)], &l);
    let read = |wires: Wires| Sources::read(&l, &wires, 0, &|| Ok(())).unwrap();
    let keys = Wires {
        masks: Some(&masks),
        ..Wires::default()
    };
    let s = read(keys);
    assert_eq!(s.places.class, [class::COPPER]);
    assert!(!s.ore_without_rock);
    let both = Wires {
        mineral_places: Some(&wire),
        ..keys
    };
    let s = read(both);
    assert_eq!(s.places, join(&[&wire]));
    assert!(s.ore_without_rock);
    let mut masks = masks.clone();
    masks.insert(key::ROCK_WELLS, full.clone()).unwrap();
    masks.insert(key::ROCK_SOIL, full).unwrap();
    let s = read(Wires {
        masks: Some(&masks),
        ..both
    });
    assert!(!s.ore_without_rock);
    assert!((s.minerals.soil[0] - 0.9).abs() < 1e-6);
}

/// The notice of the node for a world with or without its wires.
fn notices(w: &TestWorld, ore: bool) -> Vec<String> {
    let mut b = w.backend(ResourceMap.spec(), prepare_region(&w.info, 64));
    if ore {
        b = b.input("mineral_places", PointSet::default());
    }
    b.run_prepare(&ResourceMap).unwrap();
    b.warnings().to_vec()
}

#[test]
fn one_notice_at_a_time() {
    let w = worlds::good_plain();
    assert!(notices(&w, false).is_empty(), "16 km needs no Climate");
    assert_eq!(notices(&w, true), [notice::N19_ROCK_AND_ORE]);
    assert_eq!(notices(&w.clone().bare(), true), [notice::N3_WATER]);
    let mut no_trees = w.clone();
    no_trees.trees = None;
    assert_eq!(notices(&no_trees, false), [notice::N2_TREES]);
    // 200 km without rain
    let mut wide = w.clone();
    wide.info.rect.max = DVec2::splat(200_000.0);
    assert_eq!(notices(&wide, false), [notice::N1_RAIN]);
    wide.rainfall = Some(Arc::new(|_, _| 800.0));
    assert!(notices(&wide, false).is_empty());
}

#[test]
fn the_bits_are_equal_with_any_number_of_threads() {
    for w in [worlds::mountains(), worlds::coast()] {
        let l = w.land_at(192);
        let go = |threads| {
            let pool = EvalPool::new("resources", threads, 0).unwrap();
            let r = pool.install(|| plain_run(&l));
            let maps = shares(&r).into_iter().chain([&r.fish, &r.people, &r.drink]);
            let bits: Vec<u32> = maps.flatten().map(|v| v.to_bits()).collect();
            (bits, r.springs)
        };
        let one = go(1);
        for threads in [2, 4, 7] {
            assert!(go(threads) == one, "{} with {threads} threads", w.name);
        }
    }
}

/// The outputs of the node on `r`, with S = 128.
fn eval(w: &TestWorld, r: Region, params: &[(&str, &str)]) -> MemBackend {
    let spec = ResourceMap.spec();
    let raw = params.iter().fold(Params::new(), |p, (k, v)| {
        p.with(*k, ParamValue::Enum((*v).into()))
    });
    let mut b = w
        .backend(spec, prepare_region(&w.info, 128))
        .with_params(&raw)
        .unwrap();
    let g = b.run_prepare(&ResourceMap).unwrap();
    // the tile phase reads the height with its halo
    let mut b = MemBackend::new(spec, r)
        .with_world(w.info.clone())
        .with_params(&raw)
        .unwrap()
        .input("height", w.fields(r.expand_px(2)).height)
        .input("masks", w.masks(r))
        .global(g)
        .with_level(LevelInfo::FINAL);
    b.run(&ResourceMap).unwrap();
    b
}

#[test]
fn an_output_and_its_key_are_one_map() {
    let w = worlds::coast();
    let r = w.info.grid_region(200);
    for (values, same) in [("reach", true), ("place", false)] {
        let b = eval(&w, r, &[("values", values)]);
        let Some(Data::Masks(m)) = b.output("masks") else {
            panic!("no masks")
        };
        for (port, k, always) in [
            ("water", key::RESOURCE_WATER, true),
            ("metals_and_salt", key::RESOURCE_METALS_AND_SALT, true),
            ("food", key::RESOURCE_FOOD, false),
            ("total", key::RESOURCE_TOTAL, false),
        ] {
            let Some(Data::Field(f)) = b.output(port) else {
                panic!("no {port}")
            };
            let shared = Arc::ptr_eq(f, m.get(k).unwrap());
            assert_eq!(shared, same || always, "{port} {values}");
        }
        assert!(m.get(key::SEA).is_some() && m.get(key::TREES).is_none());
        assert_eq!(m.maps.len(), 8 + 9 + 3 + 4);
    }
}

#[test]
fn a_tile_is_a_part_of_the_whole() {
    let w = worlds::coast();
    // finer and coarser than S = 128
    for (res, at) in [(300, [100, 40, 90, 70]), (100, [25, 25, 50, 50])] {
        let whole = w.info.grid_region(res);
        let tile = Region::on_grid(whole.px, at[0], at[1], at[2] as u32, at[3] as u32);
        for show in ["total", "water", "metals"] {
            let (a, b) = (
                eval(&w, whole, &[("show", show)]),
                eval(&w, tile, &[("show", show)]),
            );
            for port in ["map", "total", "food", "people_possible"] {
                let (Some(Data::Field(a)), Some(Data::Field(b))) = (a.output(port), b.output(port))
                else {
                    panic!("no {port}")
                };
                assert!(a.crop(&tile).unwrap().bits_eq(b), "{res} {show} {port}");
            }
        }
    }
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str)) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot: 0,
    })
    .unwrap();
}

fn engine() -> Engine {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_resources::register(&mut r);
    Engine::new(Arc::new(r), Budget::new(8 << 30))
}

/// All outputs of the node `n` for a request.
fn outputs(e: &Engine, g: &GraphDoc, n: NodeId, world: &WorldInfo, r: Region) -> Vec<Data> {
    ResourceMap
        .spec()
        .outputs
        .iter()
        .map(|o| {
            e.evaluate(
                &GraphSnapshot::new(g.clone(), 0),
                &PortRef::new(n, o.id),
                r,
                &EvalOpts {
                    world: world.clone(),
                    ..EvalOpts::build(1024)
                },
                &CancelToken::new(),
            )
            .unwrap()
        })
        .collect()
}

fn same(a: &Data, b: &Data) -> bool {
    match (a, b) {
        (Data::Field(a), Data::Field(b)) => a.bits_eq(b),
        (Data::Points(a), Data::Points(b)) => a == b,
        (Data::Masks(a), Data::Masks(b)) => {
            a.maps.len() == b.maps.len()
                && a.maps
                    .iter()
                    .zip(&b.maps)
                    .all(|((k, f), (l, g))| k == l && f.bits_eq(g))
        }
        _ => false,
    }
}

/// Alone with only Height, and with Mineral Deposits (Seed 0) and Natural Ways before it: the
/// same bits.
#[test]
fn the_nodes_before_it_change_nothing_at_their_first_settings() {
    let mut g = GraphDoc::new();
    let noise = g.add_node(NodeDoc::new("basic.noise"));
    let alone = g.add_node(NodeDoc::new("resources.resource_map"));
    let minerals = g.add_node(NodeDoc::new("resources.mineral_deposits"));
    let ways = g.add_node(NodeDoc::new("resources.natural_ways"));
    let with = g.add_node(NodeDoc::new("resources.resource_map"));
    for n in [alone, minerals, ways, with] {
        wire(&mut g, (noise, "height"), (n, "height"));
    }
    wire(&mut g, (minerals, "masks"), (ways, "masks"));
    wire(&mut g, (ways, "masks"), (with, "masks"));
    wire(&mut g, (minerals, "places"), (with, "mineral_places"));
    wire(&mut g, (ways, "places"), (with, "harbours_and_passes"));
    wire(&mut g, (ways, "ways"), (with, "natural_ways"));
    let world = WorldInfo::default();
    let e = engine();
    let r = world.grid_region(1024);
    let a = outputs(&e, &g, alone, &world, r);
    let b = outputs(&e, &g, with, &world, r);
    for ((a, b), o) in a.iter().zip(&b).zip(ResourceMap.spec().outputs) {
        assert!(same(a, b), "{}", o.id);
    }
}

/// Only Masks comes from Mineral Deposits, and its Seed is 5: the ore is the ore of the keys and
/// not the ore that Resource Map makes on its own with seed 0.
#[test]
fn ore_from_the_keys_has_the_seed_of_the_node_before() {
    let mut g = GraphDoc::new();
    let noise = g.add_node(NodeDoc::new("basic.noise"));
    let mut deposits = |seed: u64| {
        let mut n = NodeDoc::new("resources.mineral_deposits");
        n.params.set("seed", ParamValue::Seed(seed));
        n.params.set("ore_amount", ParamValue::Float(100.0));
        let n = g.add_node(n);
        wire(&mut g, (noise, "height"), (n, "height"));
        n
    };
    let (five, zero) = (deposits(5), deposits(0));
    let map = g.add_node(NodeDoc::new("resources.resource_map"));
    wire(&mut g, (noise, "height"), (map, "height"));
    wire(&mut g, (five, "masks"), (map, "masks"));
    let world = WorldInfo::default();
    let (e, r) = (engine(), world.grid_region(1024));
    let ore = |n: NodeId| {
        let d = e.evaluate(
            &GraphSnapshot::new(g.clone(), 0),
            &PortRef::new(n, "places"),
            r,
            &EvalOpts {
                world: world.clone(),
                ..EvalOpts::build(1024)
            },
            &CancelToken::new(),
        );
        let Data::Points(p) = d.unwrap() else {
            panic!("no places")
        };
        let all = p
            .pos
            .iter()
            .zip(&p.class)
            .map(|(p, c)| (*c, DVec2::from(*p)));
        all.filter(|(c, _)| (class::COAL..=class::SALT).contains(c))
            .collect::<Vec<_>>()
    };
    let (got, five, zero) = (ore(map), ore(five), ore(zero));
    // a flat spot of the keys gives its south edge, up to 125 m from the middle
    let found_in = |list: &[(u16, DVec2)]| {
        let near = |a: &(u16, DVec2)| list.iter().any(|b| a.0 == b.0 && a.1.distance(b.1) < 200.0);
        got.iter().filter(|p| near(p)).count()
    };
    assert!(got.len() > 5, "{} ore places", got.len());
    assert_eq!(found_in(&five), got.len());
    assert!(found_in(&zero) * 4 < got.len(), "{}", found_in(&zero));
}

/// A place cannot have more people than all land, shore and lakes of the map can feed, also when
/// the reach is larger than the map.
#[test]
fn people_count_only_the_land_of_the_map() {
    for (w, reaches) in [
        (worlds::good_plain(), [0.0, 8000.0, 16_000.0, 100_000.0]),
        (worlds::coast(), [0.0, 8000.0, 16_000.0, 100_000.0]),
        (worlds::small(), [0.0, 1000.0, 2000.0, 5000.0]),
    ] {
        let l = w.land_at(128);
        let sources = Sources::read(&l, &Wires::default(), 0, &|| Ok(())).unwrap();
        let cell_km2 = l.px * l.px * 1e-6;
        // the best fields with wild food, the most fish of a shore, and lakes
        let all_land = count_true(&l.land) as f64 * cell_km2 * (100.0 + 10.0 + 20.0);
        let lakes = count_true(&l.lake) as f64 * cell_km2 * 6.0;
        let mut before = 0.0;
        for reach in reaches {
            let s = ResourceSettings {
                reach,
                ..ResourceSettings::default()
            };
            let r = run(&l, &s, &sources.minerals, &sources.ways);
            let most = r.people.iter().fold(0.0f64, |m, v| m.max(f64::from(*v)));
            assert!(most <= all_land + lakes, "{} {reach}: {most}", w.name);
            // the first reach comes from the size of the world, the others grow
            assert!(most >= 0.99 * before, "{} {reach}: {most} {before}", w.name);
            before = most;
        }
        assert!(before > 0.0, "{}", w.name);
    }
}

/// The numbers of the node on the coast world. After a wanted change:
/// `TERRANE_BLESS=1 cargo test -p terrane-pack-resources --test resource_map golden`.
#[test]
fn the_coast_world_has_its_golden_values() {
    let w = worlds::coast();
    let b = eval(&w, w.info.grid_region(128), &[]);
    let goldens = Golden::for_crate(env!("CARGO_MANIFEST_DIR"));
    for port in [
        "total",
        "water",
        "food",
        "metals_and_salt",
        "people_possible",
    ] {
        let Some(Data::Field(f)) = b.output(port) else {
            panic!("no {port}")
        };
        goldens
            .check_field(&format!("resource_map_{port}"), f, 0.0)
            .unwrap_or_else(|e| panic!("{e}"));
    }
}

/// The places and the values at the middle of a cell of S do not depend on the request.
#[test]
fn a_preview_and_a_build_have_the_same_places() {
    let mut g = GraphDoc::new();
    let noise = g.add_node(NodeDoc::new("basic.noise"));
    let map = g.add_node(NodeDoc::new("resources.resource_map"));
    wire(&mut g, (noise, "height"), (map, "height"));
    let world = WorldInfo::default();
    let mut found: Vec<Data> = Vec::new();
    for res in [512, 1024, 4096] {
        let mut r = world.grid_region(res);
        (r.w, r.h) = (64, 64);
        // an engine of its own: nothing comes from the cache
        let out = outputs(&engine(), &g, map, &world, r);
        found.push(out[10].clone());
    }
    assert!(matches!(&found[0], Data::Points(_)));
    assert!(same(&found[0], &found[1]) && same(&found[1], &found[2]));
}

/// Goal: 1.5 s on one core. `cargo test --release -p terrane-pack-resources --test resource_map
/// -- --ignored --nocapture time`
#[test]
#[ignore = "prints the time for the report"]
fn time_at_1024() {
    for w in [worlds::mountains(), worlds::good_plain(), worlds::coast()] {
        let l = w.land_at(1024);
        for threads in [1, 4] {
            let pool = EvalPool::new("resources", threads, 0).unwrap();
            let start = std::time::Instant::now();
            pool.install(|| plain_run(&l));
            println!("{} with {threads} threads: {:?}", w.name, start.elapsed());
        }
    }
}

/// A ridge along y at `ridge` between two valleys; the water of each valley stands at the height
/// that `height` gives there. A stream is at each x of `streams`.
fn ridge(size: f64, height: fn(f64) -> f64, streams: &'static [f64]) -> Land {
    let river = move |x: f64, px: f64| streams.iter().any(|s| (x - s).abs() < px);
    let world = TestWorld {
        name: "ridge",
        info: WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::splat(size)),
            ..WorldInfo::default()
        },
        height: Arc::new(move |x, y| height(x) + 0.0005 * y),
        water: Some(Arc::new(move |x, _, px| {
            if river(x, px) {
                worlds::Kind::Fresh
            } else {
                worlds::Kind::Dry
            }
        })),
        trees: None,
        ..worlds::good_plain()
    };
    world.land()
}

/// The water of the west side leaves the map without meeting a stream. The height above the map
/// edge is 0 m at the edge, and that made the best wells of the map there.
#[test]
fn a_well_is_not_better_because_the_map_ends_there() {
    let l = ridge(16_000.0, |x| 500.0 - 0.01 * (x - 5000.0).abs(), &[11_000.0]);
    let r = plain_run(&l);
    let w = l.region.w as usize;
    let row = 128 * w;
    assert!(!l.reaches_water[row], "the water leaves the map");
    assert!(l.above_water[row] < 0.5, "{} m", l.above_water[row]);
    let (edge, inside) = (r.water[row], r.water[row + 30]);
    assert!((edge - inside).abs() < 0.03, "edge {edge}, inside {inside}");
    // the best well of this rock gives 0.7 x 0.7 = 0.49
    assert!(edge < 0.4, "{edge}");
}

/// Where two valleys meet, the first water downstream changes from one cell to the next, but
/// the ground water does not jump.
#[test]
fn a_well_has_no_hard_edge_between_two_valleys() {
    // 10 m above the west stream and 20 m above the east one
    let height = |x: f64| {
        if x < 1000.0 {
            300.0 - 0.0125 * (1000.0 - x)
        } else {
            300.0 - 0.025 * (x - 1000.0)
        }
    };
    let l = ridge(2000.0, height, &[200.0, 1800.0]);
    let r = plain_run(&l);
    let w = l.region.w as usize;
    let row = 128 * w;
    let jump = |v: &[f32], from: usize, to: usize| {
        (from..to)
            .map(|x| (v[row + x + 1] - v[row + x]).abs())
            .fold(0.0, f32::max)
    };
    assert!(jump(&l.above_water, 115, 140) > 8.0, "the two valleys meet");
    let most = jump(&r.water, 115, 140);
    assert!(most < 0.03, "{most} from one cell to the next");
}
