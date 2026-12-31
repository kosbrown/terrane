//! Tests of Mineral Deposits: the draw, the rocks and the outputs of the node.
//!
//! Pictures for a person: `cargo test --release -p terrane-pack-resources --test minerals --
//! --ignored pictures`, with `TERRANE_PICTURES` = a folder.

#![allow(clippy::unwrap_used)]

mod common;

use common::worlds::{self, Kind, TestWorld};
use glam::DVec2;
use std::collections::BTreeSet;
use std::sync::Arc;
use terrane_core::ctx::{LevelInfo, MemBackend};
use terrane_core::data::Data;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamValue, Params};
use terrane_core::points::PointSet;
use terrane_core::region::{DRect, Region};
use terrane_core::world::WorldInfo;
use terrane_pack_resources::geology::numbers::*;
use terrane_pack_resources::geology::ore::candidates;
use terrane_pack_resources::geology::rocks::Rocks;
use terrane_pack_resources::geology::{MineralSettings, Minerals, OrePlace, minerals};
use terrane_pack_resources::land::{Land, places_from_keys};
use terrane_pack_resources::minerals::MineralDeposits;
use terrane_pack_resources::names::{class, column, notice, rock};

fn go() -> impl Fn() -> Result<(), terrane_core::error::NodeError> {
    || Ok(())
}

fn at_amount(ore_amount: f64) -> MineralSettings {
    MineralSettings {
        ore_amount,
        ..MineralSettings::default()
    }
}

fn run(l: &Land, ore_amount: f64, seed: u64) -> Minerals {
    minerals(l, &at_amount(ore_amount), None, seed, &go()).unwrap()
}

/// A place as numbers that can be compared bit for bit.
fn bits(p: &OrePlace) -> (u16, bool, u64, u64, u64, u64) {
    (
        p.class,
        p.large,
        p.pos.x.to_bits(),
        p.pos.y.to_bits(),
        p.appear.to_bits(),
        p.tonnes.to_bits(),
    )
}

fn set(m: &Minerals) -> BTreeSet<(u16, bool, u64, u64, u64, u64)> {
    m.places.iter().map(bits).collect()
}

/// A world of `size` km with a ground of its own.
fn world(size: f64, f: impl Fn(f64, f64) -> f64 + Send + Sync + 'static) -> TestWorld {
    let mut w = worlds::good_plain().bare();
    w.name = "own";
    w.info.rect = DRect::new(DVec2::ZERO, DVec2::splat(size * 1000.0));
    w.height = Arc::new(f);
    w
}

/// Waves of the height `a` (highest less lowest = 2 a) about every 4 km, and no level ground.
fn waves(size: f64, a: f64) -> TestWorld {
    world(size, move |x, y| {
        500.0 + 0.5 * a * (fmath::sin64(x / 640.0) + fmath::sin64(y / 610.0 + x / 3100.0))
    })
}

fn all_volcanic(mut l: Land) -> Land {
    l.volcanic = Some(vec![1.0; l.len()]);
    l
}

#[test]
fn the_draw_gives_the_numbers_of_the_plan() {
    let c = &CHANNELS[0];
    assert!((c.dmax() - 2016.0).abs() < 1e-9);
    let want = [
        (0.418718, 10613.200, 9655.015),
        (1.162423, 13761.008, 9383.987),
        (1.330323, 13167.545, 13997.792),
    ];
    for (k, (a, x, y)) in candidates(7, c, 0, 0).zip(want) {
        assert!((k.appear - a).abs() < 2e-6, "{k:?}");
        assert!(
            (k.pos.x - x).abs() < 2e-3 && (k.pos.y - y).abs() < 2e-3,
            "{k:?}"
        );
    }
    let dmax: Vec<f64> = CHANNELS.iter().map(Channel::dmax).collect();
    for (a, b) in dmax
        .iter()
        .zip([2016.0, 18.9, 73.6, 16.0, 806.4, 12.6, 2000.0, 100.0])
    {
        assert!((a - b).abs() < 1e-9, "{dmax:?}");
    }
    let salts: BTreeSet<u32> = CHANNELS.iter().map(|c| c.salt).collect();
    assert_eq!(salts.len(), 8);
    for f in [P085, P120] {
        assert!((f.iter().sum::<f64>() / 5.0 - 1.0).abs() < 0.005);
    }
    for row in ROCK_SHARES {
        assert_eq!(row.iter().sum::<f64>(), 100.0);
    }
}

/// Check 1 of the plan: volcanic rock everywhere, a province of the richness 1.
#[test]
fn the_number_of_places_is_random_with_the_right_mean() {
    let c = &CHANNELS[0];
    let counts: Vec<f64> = (0..4000)
        .map(|seed| {
            candidates(seed, c, 0, 0)
                .take_while(|k| k.appear <= 1.0)
                .filter(|k| k.chance * c.dmax() < 800.0)
                .count() as f64
        })
        .collect();
    let n = counts.len() as f64;
    let mean = counts.iter().sum::<f64>() / n;
    let var = counts.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n;
    let empty = counts.iter().filter(|v| **v == 0.0).count() as f64 / n;
    println!("mean {mean}, variance {var}, empty {empty}");
    assert!((mean - 2.048).abs() < 0.07, "{mean}");
    assert!((var / mean - 1.0).abs() < 0.08, "{var}");
    assert!((empty - 0.129).abs() < 0.016, "{empty}");
}

/// Check 2: more only adds.
#[test]
fn a_higher_ore_amount_only_adds_places() {
    let l = waves(100.0, 60.0).land_at(256);
    let mut before = set(&run(&l, 0.0, 3));
    assert!(before.is_empty());
    for amount in [1.0, 3.0, 10.0, 100.0] {
        let now = set(&run(&l, amount, 3));
        assert!(now.is_superset(&before), "{amount}");
        assert!(now.len() > before.len(), "{amount}: {}", now.len());
        before = now;
    }
}

/// Check 2: a larger map keeps the places. Volcanic rock, so that only the draw counts, and the
/// two worlds have the same cells.
#[test]
fn a_larger_map_keeps_the_places() {
    let f = |x: f64, y: f64| 500.0 + 0.004 * x + 0.003 * y;
    let small = run(&all_volcanic(world(50.0, f).land_at(128)), 10.0, 5);
    let large = run(&all_volcanic(world(100.0, f).land_at(256)), 10.0, 5);
    let inside: BTreeSet<_> = large
        .places
        .iter()
        .filter(|p| p.pos.x < 50_000.0 && p.pos.y < 50_000.0)
        .map(bits)
        .collect();
    assert!(inside.len() > 50, "{}", inside.len());
    assert_eq!(inside, set(&small));
}

/// Check 4: the right rock, and the shares of the table.
#[test]
fn ore_lies_only_in_its_rock_and_the_rocks_have_their_shares() {
    let worlds = [
        (
            "plain",
            world(200.0, |x, y| 100.0 + 0.0009 * x + 0.0012 * y),
            0,
        ),
        ("hills", waves(200.0, 60.0), 1),
        ("mountains", waves(200.0, 500.0), 2),
    ];
    for (name, w, row) in worlds {
        let l = w.land_at(256);
        let mut share = [0.0f64; 7];
        let mut places = 0;
        // 60 worlds of 200 km have as much ground as the 500 small ones of the plan, and more
        for seed in 0..60 {
            let s = at_amount(3.0);
            let rocks = Rocks::new(&l, &s, None, seed, &go()).unwrap();
            let m = minerals(&l, &s, None, seed, &go()).unwrap();
            if seed < 3 {
                for i in (0..l.len()).step_by(7).filter(|i| l.land[*i]) {
                    assert_eq!(m.rock[i], rocks.site(l.center(i), i).rock);
                }
            }
            for r in &m.rock {
                share[usize::from(*r)] += 1.0;
            }
            for p in &m.places {
                let i = l.cell_of(p.pos).unwrap();
                assert!(l.land[i]);
                let kind = rocks.site(p.pos, i).rock;
                let good = match p.class {
                    class::TIN => kind == rock::GRANITE,
                    class::COAL | class::SALT => kind == rock::LAYERED,
                    class::IRON => kind == rock::LAYERED || kind == rock::OLD_FOLDED,
                    _ => kind != rock::LOOSE && kind != rock::WATER,
                };
                assert!(good, "{name}: {p:?} in rock {kind}");
                places += 1;
            }
        }
        assert!(places > 100, "{name}: {places}");
        // the shares of the bedrock, without loose ground
        let all: f64 = (1..=5).map(|r| share[r]).sum();
        let table: f64 = ROCK_SHARES[row][1..].iter().sum();
        for (id, want) in ROCK_ORDER.iter().zip(&ROCK_SHARES[row][1..]) {
            let (is, want) = (100.0 * share[usize::from(*id)] / all, 100.0 * want / table);
            println!("{name}: rock {id}: {is:.1} % (table {want:.1} %)");
            assert!(
                (is - want).abs() < 3.0,
                "{name}: rock {id}: {is} and {want}"
            );
        }
    }
}

/// The counts of the plan, section 6: hills and mountains of 200 km.
#[test]
fn the_number_of_places_is_as_rare_as_the_plan_says() {
    let l = waves(200.0, 60.0).land_at(256);
    let mut n = [0.0f64; 5];
    const WORLDS: u64 = 100;
    for seed in 0..WORLDS {
        for p in run(&l, 1.0, seed).places {
            n[usize::from(p.class - class::COAL)] += 1.0;
        }
    }
    // places per 100,000 km2 of hills: coal, copper, tin, iron, salt
    let per = n.map(|v| v / WORLDS as f64 * 2.5);
    println!("coal, copper, tin, iron, salt per 100,000 km2 of hills: {per:.1?}");
    // the plan has 80 % hard rock there; this world has lakes in its hollows
    let hard = {
        let m = run(&l, 0.0, 0);
        m.rock.iter().filter(|r| (1..=5).contains(*r)).count() as f64 / m.rock.len() as f64
    };
    println!("hard rock: {hard:.2}");
    let k = hard / 0.8;
    for ((v, want), room) in per
        .iter()
        .zip([158.0, 138.0, 2.2, 190.0, 15.0])
        .zip([0.35, 0.2, 0.6, 0.2, 0.35])
    {
        assert!((v / (want * k) - 1.0).abs() < room, "{v} and {}", want * k);
    }
}

#[test]
fn volcanic_rock_is_where_the_user_says() {
    let l = all_volcanic(worlds::mountains().land());
    let m = run(&l, 100.0, 1);
    let ok = |(r, land): (&u8, &bool)| *r == if *land { rock::VOLCANIC } else { rock::WATER };
    assert!(m.rock.iter().zip(&l.land).all(ok));
    assert!(m.places.iter().all(|p| p.class == class::COPPER));
    assert!(!m.places.is_empty());
}

#[test]
fn area_keeps_ore_out_and_makes_none() {
    let l = all_volcanic(worlds::mountains().land());
    let area: Vec<f32> = (0..l.len())
        .map(|i| f32::from(l.center(i).x > 8000.0))
        .collect();
    let all = run(&l, 100.0, 1);
    let half = minerals(&l, &at_amount(100.0), Some(&area), 1, &go()).unwrap();
    let want: BTreeSet<_> = all
        .places
        .iter()
        .filter(|p| area[l.cell_of(p.pos).unwrap()] > 0.5)
        .map(bits)
        .collect();
    assert!(!want.is_empty() && want.len() < all.places.len());
    assert_eq!(set(&half), want);
}

#[test]
fn a_salt_lake_is_one_place() {
    let l = worlds::salt_basin().land();
    let m = run(&l, 0.0, 0);
    assert_eq!(m.places.len(), 1);
    let p = m.places[0];
    assert_eq!((p.class, p.large), (class::SALT, true));
    assert!(p.pos.distance(DVec2::splat(8000.0)) < 100.0, "{p:?}");
}

#[test]
fn level_ground_is_loose_and_the_sea_has_nothing() {
    let m = run(&worlds::flat_rock().land(), 1000.0, 0);
    assert!(m.rock.iter().all(|r| *r == rock::LOOSE));
    assert!(m.places.is_empty() && m.missing.next == [None; 5]);
    let m = run(&worlds::all_sea().land(), 1000.0, 0);
    assert!(m.rock.iter().all(|r| *r == rock::WATER));
    assert!(m.places.is_empty());
}

/// The Ore amount of a missing kind is true: there the first place comes.
#[test]
fn the_first_place_of_a_missing_kind_comes_at_its_ore_amount() {
    let l = worlds::mountains().land();
    let mut tested = 0;
    for seed in 0..6 {
        let m = run(&l, 1.0, seed);
        for (k, next) in m.missing.next.iter().enumerate() {
            let c = class::COAL + k as u16;
            let has = |m: &Minerals| m.places.iter().any(|p| p.class == c);
            let Some(v) = *next else { continue };
            assert!(v > 1.0 && !has(&m));
            assert!(has(&run(&l, v, seed)));
            assert!(!has(&run(&l, v * 0.9999, seed)));
            tested += 1;
        }
    }
    assert!(tested > 5, "{tested}");
}

#[test]
fn clay_stone_peat_and_sea_salt_lie_where_they_should() {
    let l = worlds::good_plain().land();
    let m = run(&l, 1.0, 0);
    let near = l.cell_of(DVec2::new(8150.0, 3000.0)).unwrap();
    let far = l.cell_of(DVec2::new(14_000.0, 12_000.0)).unwrap();
    assert!(
        m.clay[near] > 0.6 && m.clay[far] < 0.45,
        "{} {}",
        m.clay[near],
        m.clay[far]
    );
    let l = worlds::mountains().land();
    let m = run(&l, 1.0, 0);
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    assert!(mean(&m.stone) > 0.2 && mean(&m.clay) < 0.1);
    // a cool, wet plain has peat; a hot, dry coast has salt
    let wet = run(&worlds::good_plain().climate(1200.0, 6.0).land(), 1.0, 0);
    assert!(mean(&wet.peat) > 0.05, "{}", mean(&wet.peat));
    let dry = run(&worlds::coast().climate(100.0, 26.0).land(), 1.0, 0);
    let most = dry.sea_salt.iter().fold(0.0f32, |a, b| a.max(*b));
    assert_eq!(most, 0.5);
    assert_eq!(mean(&dry.peat), 0.0);
    let mild = run(&worlds::coast().land(), 1.0, 0);
    assert_eq!(mean(&mild.sea_salt), 0.0);
}

// ---- the node ----

/// The state of `prepare` as the engine makes it: always on the grid S.
fn prepare(w: &TestWorld, params: &Params) -> GlobalState {
    let r = prepare_region(&w.info, 1024);
    let mut b = w
        .backend(MineralDeposits.spec(), r)
        .with_params(params)
        .unwrap();
    b.run_prepare(&MineralDeposits).unwrap()
}

fn eval(w: &TestWorld, params: &Params, st: &GlobalState, r: Region) -> MemBackend {
    let mut b = MemBackend::new(MineralDeposits.spec(), r)
        .with_world(w.info.clone())
        .with_params(params)
        .unwrap()
        .global(st.clone())
        .input("masks", w.masks(r))
        .input(
            "height",
            w.field(FieldKind::Height, r.expand_px(2), &w.height),
        );
    b.run(&MineralDeposits).unwrap();
    b.validate_outputs().unwrap();
    b
}

fn params(v: &[(&str, f64)]) -> Params {
    let mut p = Params::default();
    for (k, v) in v {
        p.set(*k, ParamValue::Float(*v));
    }
    p
}

fn points(b: &MemBackend) -> Arc<PointSet> {
    match b.output("places") {
        Some(Data::Points(p)) => p.clone(),
        other => panic!("{other:?}"),
    }
}

const MASKS: [&str; 8] = [
    "clay", "stone", "peat", "coal", "copper", "tin", "iron", "salt",
];

/// Check 3: whole and tiles, three sizes, and any number of threads.
#[test]
fn tiles_and_the_whole_are_equal() {
    let w = worlds::two_valleys();
    let p = params(&[("ore_amount", 100.0)]);
    let state = |threads| {
        let pool = EvalPool::new("minerals", threads, 0).unwrap();
        pool.install(|| {
            let st = prepare(&w, &p);
            let b = eval(&w, &p, &st, w.info.grid_region(96));
            (st, points(&b))
        })
    };
    let (st, one) = state(1);
    assert!(one.len() > 20, "{}", one.len());
    for threads in [2, 4, 7] {
        assert_eq!(state(threads).1, one, "{threads} threads");
    }
    for res in [96, 384, 1536] {
        let whole = w.info.grid_region(res);
        let b = eval(&w, &p, &st, whole);
        assert_eq!(points(&b), one);
        let t = res / 3;
        for (tx, ty) in [(0, 0), (1, 1), (2, 1)] {
            let [x, y] = whole.world_px();
            let tile =
                Region::on_grid(whole.px, x + i64::from(tx * t), y + i64::from(ty * t), t, t);
            let c = eval(&w, &p, &st, tile);
            assert_eq!(points(&c), one);
            for id in MASKS.iter().chain(&["map", "rock_kind"]) {
                let part = b.output_field(id).unwrap().crop(&tile).unwrap();
                assert!(part == **c.output_field(id).unwrap(), "{id} at {res}");
            }
        }
    }
}

#[test]
fn outputs_keys_and_points_agree() {
    let w = worlds::mountains();
    let p = params(&[("ore_amount", 30.0)]);
    let st = prepare(&w, &p);
    let b = eval(&w, &p, &st, w.info.grid_region(1024));
    let Some(Data::Masks(m)) = b.output("masks") else {
        panic!("no masks")
    };
    for id in MASKS {
        let key = format!("user.deposit.{id}");
        assert!(
            Arc::ptr_eq(m.get(&key).unwrap(), b.output_field(id).unwrap()),
            "{id}"
        );
    }
    let kinds = b.output_field("rock_kind").unwrap();
    assert!(
        kinds
            .data()
            .iter()
            .all(|v| v.fract() == 0.0 && (0.0..=6.0).contains(v))
    );
    let pts = points(&b);
    let tonnes = pts.extra.column(column::TONNES).unwrap();
    assert!(tonnes.iter().all(|t| *t > 0.0));
    assert!(pts.class.is_sorted());

    // the reader of the keys finds each place that touches no other one of its kind
    let l = w.land_at(1024);
    let found = places_from_keys(m, &l);
    let mut alone = 0;
    for i in 0..pts.len() {
        let a = DVec2::from(pts.pos[i]);
        let touches = (0..pts.len()).any(|j| {
            j != i && pts.class[j] == pts.class[i] && a.distance(pts.pos[j].into()) < 1300.0
        });
        if touches {
            continue;
        }
        alone += 1;
        let same: Vec<_> = found
            .iter()
            .filter(|f| f.class == pts.class[i] && f.pos.distance(a) < 510.0)
            .collect();
        assert_eq!(same.len(), 1, "{:?}", pts.get(i));
        assert_eq!(same[0].large, pts.scale[i] == 1.0);
    }
    assert!(alone > 10, "{alone}");
}

fn notices(w: &TestWorld, p: &Params) -> Vec<String> {
    let st = prepare(w, p);
    eval(w, p, &st, w.info.grid_region(64)).warnings().to_vec()
}

/// Check 5 and the notices: at most one.
#[test]
fn every_world_runs_and_gives_at_most_one_notice() {
    for w in worlds::all() {
        for amount in [0.0, 1.0, 1000.0] {
            let p = params(&[("ore_amount", amount)]);
            let n = notices(&w, &p);
            println!("{} at {amount}: {n:?}", w.name);
            assert!(n.len() <= 1, "{}", w.name);
            if w.name == "all_sea" {
                assert_eq!(n, [notice::N5_NO_LAND]);
            } else if amount == 0.0 {
                assert_eq!(n, [notice::N6_ORE_OFF]);
            }
        }
    }
    assert_eq!(
        notices(&worlds::flat_rock(), &params(&[])),
        [notice::N8_NO_ROCK]
    );
}

/// N7 tells an Ore amount at which a place really comes.
#[test]
fn the_notice_of_an_empty_map_tells_the_truth() {
    let w = worlds::small().bare();
    let mut hill = w.clone();
    hill.height =
        Arc::new(|x, y| 300.0 + 200.0 * fmath::sin64(x / 500.0) * fmath::cos64(y / 400.0));
    let mut found = 0;
    for seed in 0..12 {
        hill.info.rect = DRect::new(
            DVec2::new(f64::from(seed) * 50_000.0, 0.0),
            DVec2::new(f64::from(seed) * 50_000.0 + 2000.0, 2000.0),
        );
        let n = notices(&hill, &params(&[]));
        let start = "No ore on this map. This is normal for a small map. Raise Ore amount to ";
        let Some(text) = n.first().and_then(|n| n.strip_prefix(start)) else {
            continue;
        };
        found += 1;
        let amount: f64 = text.trim_end_matches('.').parse().unwrap();
        let p = params(&[("ore_amount", amount)]);
        let st = prepare(&hill, &p);
        let b = eval(&hill, &p, &st, hill.info.grid_region(64));
        assert!(!points(&b).is_empty(), "{amount}");
    }
    assert!(found > 4, "{found}");
}

#[test]
fn the_limit_of_places_holds_on_the_largest_world() {
    let l = worlds::large().land_at(256);
    let m = run(&l, 1000.0, 0);
    assert!(m.missing.limited_to.is_some());
    let n = m.places.len();
    assert!((49_000..=51_000).contains(&n), "{n}");
}

#[test]
fn a_level_between_costs_nothing() {
    let w = worlds::good_plain();
    let st = prepare(&w, &params(&[]));
    let r = w.info.grid_region(64);
    let level = LevelInfo {
        is_final: false,
        ..LevelInfo::FINAL
    };
    let mut b = w
        .backend(MineralDeposits.spec(), r)
        .global(st)
        .with_level(level);
    b.run(&MineralDeposits).unwrap();
    let f = |id: &str| b.output_field(id).unwrap().clone();
    assert!(Arc::ptr_eq(&f("clay"), &f("tin")));
}

/// The wire Volcanic Rock is read on S.
#[test]
fn the_wire_of_a_volcano_reaches_the_rock() {
    let w = worlds::mountains();
    let r = prepare_region(&w.info, 1024);
    let cone = Field::from_fn(FieldKind::Mask, r, |x, y, _| {
        let p = r.pixel_center(i64::from(x), i64::from(y));
        f32::from(p.distance(DVec2::splat(8000.0)) < 3000.0)
    });
    let mut b = w.backend(MineralDeposits.spec(), r).input("volcanic", cone);
    let st = b.run_prepare(&MineralDeposits).unwrap();
    let b = eval(&w, &params(&[]), &st, w.info.grid_region(64));
    assert_eq!(
        b.output_field("rock_kind").unwrap().get(32, 32, 0),
        Some(3.0)
    );
}

/// `cargo test --release ... -- --ignored --nocapture time`
#[test]
#[ignore = "prints the time for the report"]
fn time_at_1024() {
    for (w, amount) in [
        (worlds::mountains(), 1.0),
        (worlds::large(), 1.0),
        (worlds::large(), 1000.0),
    ] {
        let l = w.land_at(1024);
        for threads in [1, 4] {
            let pool = EvalPool::new("minerals", threads, 0).unwrap();
            let t = std::time::Instant::now();
            let n = pool.install(|| run(&l, amount, 0).places.len());
            println!(
                "{} at {amount}, {threads} threads: {n} places, {:?}",
                w.name,
                t.elapsed()
            );
        }
        let p = params(&[("ore_amount", amount)]);
        let st = prepare(&w, &p);
        let r = w.info.grid_region(2048);
        let t = std::time::Instant::now();
        eval(&w, &p, &st, r);
        println!("  eval at 2048 with the inputs: {:?}", t.elapsed());
    }
}

/// Ground that looks like nature, for the pictures: noise with ridges and plains, and a coast.
fn natural(size: f64) -> TestWorld {
    use terrane_core::noise::simplex::simplex2;
    use terrane_core::noise::value::{Freq, NoiseKey, WPos, lattice2};
    let side = size * 1000.0;
    let noise = move |x: f64, y: f64, wave: f64, k: u32| {
        let q = 4_294_967_296.0;
        let p = WPos::new((x * q) as i64, (y * q) as i64);
        let f = Freq::from_period_m(wave as f32).unwrap();
        f64::from(simplex2(NoiseKey::new(11, 5).octave(k), &lattice2(p, f)).v)
    };
    let mut w = world(size, move |x, y| {
        let base = side.min(90_000.0) / 2.0;
        let (mut h, mut a, mut damp) = (0.0, 0.5, 1.0);
        for k in 0..9 {
            let v = 1.0 - noise(x, y, base / f64::from(1 << k), k).abs();
            h += a * v * v * damp;
            damp = (v * v).min(1.0);
            a *= 0.45;
        }
        let tall = (side / 16_000.0).sqrt().min(2.5) * 900.0;
        let high = (0.5 + 0.9 * noise(x, y, side * 0.6, 20)).clamp(0.02, 1.0);
        let bend = 0.12 * noise(x, y, side * 0.4, 21) + 0.03 * noise(x, y, side * 0.09, 22);
        let coast = (x + y) / side - 0.4 + bend;
        tall * (0.15 * coast + h * high * coast.clamp(-0.1, 0.5))
    });
    w.name = "natural";
    w
}

#[test]
#[ignore = "writes pictures for a person"]
fn pictures() {
    let dir = std::path::PathBuf::from(std::env::var("TERRANE_PICTURES").unwrap());
    let save = |name: String, b: &MemBackend, id: &str| {
        let f = b.output_field(id).unwrap();
        let (w, h) = (f.region.w, f.region.h);
        let mut out = format!("P6 {w} {h} 255\n").into_bytes();
        for y in (0..h).rev() {
            for x in 0..w {
                let c = if f.channels >= 3 {
                    [0, 1, 2].map(|c| {
                        let v = f.get(x, y, c).unwrap();
                        let v = if v < 0.003_130_8 {
                            12.92 * v
                        } else {
                            1.055 * fmath::powf(v, 1.0 / 2.4) - 0.055
                        };
                        (v * 255.0 + 0.5) as u8
                    })
                } else {
                    let v = f.get(x, y, 0).unwrap();
                    if id == "rock_kind" {
                        terrane_pack_resources::names::color::of_rock(v as u8)
                    } else {
                        [(v * 255.0) as u8; 3]
                    }
                };
                out.extend(c);
            }
        }
        std::fs::write(dir.join(format!("{name}.ppm")), out).unwrap();
    };
    for (size, amounts) in [
        (2.0, vec![1.0, 1000.0]),
        (16.0, vec![1.0, 10.0]),
        (200.0, vec![1.0, 10.0, 100.0]),
        (1000.0, vec![1.0]),
    ] {
        let w = natural(size);
        for a in amounts {
            let p = params(&[("ore_amount", a)]);
            let st = prepare(&w, &p);
            let b = eval(&w, &p, &st, w.info.grid_region(1024));
            println!("{size} km at {a}: {:?} {:?}", b.stats(), b.warnings());
            save(format!("map_{size}km_{a}"), &b, "map");
            save(format!("rock_{size}km_{a}"), &b, "rock_kind");
            for id in ["clay", "stone", "peat"] {
                save(format!("{id}_{size}km"), &b, id);
            }
        }
    }
}

#[test]
fn the_world_of_the_pictures_is_valid() {
    assert!(WorldInfo::default().sea_level == 0.0);
    assert!(natural(16.0).land().has_land());
    assert_eq!(Kind::default(), Kind::Dry);
}
