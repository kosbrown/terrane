//! Tests of the parts that all four nodes share: the reader (`land`), the relief (`look`), places
//! from mask keys, `plain_prepare`, and the memory of a chain of all four nodes.

#![allow(clippy::unwrap_used)]

mod common;

use common::worlds::{self, TestWorld};
use glam::DVec2;
use std::sync::{Arc, Mutex};
use terrane_core::ctx::{EvalCtx, LevelInfo, MemBackend, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::eval::budget::Budget;
use terrane_core::eval::engine::Engine;
use terrane_core::eval::global::prepare_region;
use terrane_core::eval::request::{CancelToken, EvalOpts};
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::graph::{Edge, GraphDoc, GraphSnapshot, NodeDoc, NodeId, PortRef};
use terrane_core::maskset::MaskSet;
use terrane_core::node::{GlobalState, Node, SimState};
use terrane_core::ops::fmath;
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;
use terrane_pack_resources::land::{self, Land, NONE, WorkGrid, places_from_keys, reach_m, water};
use terrane_pack_resources::look::{HALO_PX, LandWater, Water, WaterView, relief};
use terrane_pack_resources::names::{class, key};
use terrane_pack_resources::{minerals, natural_ways, resource_map, settlements};

/// All numbers of a land as bits.
fn bits(l: &Land) -> Vec<u32> {
    let maps = [
        &l.h,
        &l.slope_deg,
        &l.temp,
        &l.rain,
        &l.aridity,
        &l.runoff,
        &l.area_km2,
        &l.discharge,
        &l.above_water,
    ];
    let flags = [
        &l.land,
        &l.sea,
        &l.lake,
        &l.salt_lake,
        &l.stream,
        &l.reaches_water,
    ];
    let mut v: Vec<u32> = maps
        .iter()
        .flat_map(|m| m.iter().map(|x| x.to_bits()))
        .collect();
    v.extend(flags.iter().flat_map(|m| m.iter().map(|x| u32::from(*x))));
    v.extend(&l.recv);
    v.extend(&l.stack);
    v
}

fn count(v: &[bool]) -> usize {
    v.iter().filter(|x| **x).count()
}

fn at(l: &Land, x: f64, y: f64) -> usize {
    l.cell_of(DVec2::new(x, y)).unwrap()
}

#[test]
fn every_world_is_cut_to_the_world_and_has_finite_numbers() {
    for w in worlds::all() {
        let l = w.land_at(128);
        let name = w.name;
        assert_eq!(l.region, w.info.grid_region(128), "{name}");
        let n = l.len();
        assert_eq!(n as u64, l.region.pixel_count(), "{name}");
        for m in [
            &l.slope_deg,
            &l.aridity,
            &l.runoff,
            &l.discharge,
            &l.above_water,
        ] {
            assert_eq!(m.len(), n, "{name}");
            assert!(m.iter().all(|v| v.is_finite() && *v >= 0.0), "{name}");
        }
        for i in 0..n {
            let water = l.sea[i] || l.lake[i];
            assert!(!(l.land[i] && water), "{name}");
            assert!(!l.salt_lake[i] || l.lake[i], "{name}");
            assert!(!l.stream[i] || l.land[i], "{name}");
            assert!(!water || l.above_water[i] == 0.0, "{name}");
            assert!(w.info.rect.contains(l.center(i)) || !l.land[i], "{name}");
        }
        // every cell once, and after its receiver
        let mut place = vec![usize::MAX; n];
        for (k, &c) in l.stack.iter().enumerate() {
            place[c as usize] = k;
        }
        for i in 0..n {
            assert!(place[i] < n, "{name}");
            assert!(
                l.recv[i] == NONE || place[l.recv[i] as usize] < place[i],
                "{name}"
            );
        }
    }
}

#[test]
fn the_bits_are_equal_with_any_number_of_threads() {
    for w in [worlds::mountains(), worlds::large(), worlds::long()] {
        let f = w.fields(prepare_region(&w.info, 192));
        let run = |threads| {
            let pool = EvalPool::new("land", threads, 0).unwrap();
            bits(&pool.install(|| land::read(&w.input(&f), &w.info, &|| Ok(())).unwrap()))
        };
        let one = run(1);
        for threads in [2, 4, 7] {
            assert!(run(threads) == one, "{} with {threads} threads", w.name);
        }
    }
}

/// Goal: 0.4 s on one core. `cargo test --release -p terrane-pack-resources --test frame --
/// --ignored --nocapture time`
#[test]
#[ignore = "prints the time for the report"]
fn time_of_the_reader_at_1024() {
    for w in [
        worlds::mountains(),
        worlds::good_plain(),
        worlds::salt_basin(),
    ] {
        let f = w.fields(prepare_region(&w.info, 1024));
        for threads in [1, 4] {
            let pool = EvalPool::new("land", threads, 0).unwrap();
            let start = std::time::Instant::now();
            pool.install(|| land::read(&w.input(&f), &w.info, &|| Ok(())).unwrap());
            println!("{} with {threads} threads: {:?}", w.name, start.elapsed());
        }
    }
    let w = worlds::good_plain();
    let land = w.land_at(1024);
    let start = std::time::Instant::now();
    let water = LandWater::of(&land);
    let ms = start.elapsed().as_secs_f64() * 1e3;
    println!(
        "water of the pictures at 1024: {ms:.0} ms, {} bytes",
        water.bytes()
    );
}

#[test]
fn a_plain_has_the_slope_the_river_and_the_flow_of_its_formula() {
    for w in [worlds::good_plain(), worlds::negative(), worlds::small()] {
        let l = w.land();
        let (min, size) = (w.info.rect.min, w.info.rect.size());
        let p = |x: f64, y: f64| at(&l, min.x + x * size.x, min.y + y * size.y);
        // the tangent is 0.005, a little more on cells above 60 m
        let steep = if l.px > 60.0 {
            fmath::powf64(l.px / 60.0, 0.3)
        } else {
            1.0
        };
        let want = fmath::atan64(0.005 * steep).to_degrees();
        let got = f64::from(l.slope_deg[p(0.25, 0.5)]);
        assert!((got - want).abs() < 0.01, "{} {got} {want}", w.name);
        assert!(l.stream[p(0.5, 0.5)] && !l.stream[p(0.4, 0.5)]);
        assert_eq!(count(&l.land), l.len());
        // about 0.004 for each metre from the river; the water goes to it a little downhill
        let above = f64::from(l.above_water[p(0.25, 0.7)]) / (0.004 * 0.25 * size.x);
        assert!((0.9..2.0).contains(&above), "{} {above}", w.name);
        assert!(l.reaches_water[p(0.25, 0.7)]);
        // the river is two cells wide at its south end. The water runs down the plain at 45
        // degrees, so three quarters of the ground drain into it: ground x runoff
        let row = l.region.w as usize;
        let mouth = l.discharge[row / 2 - 1] + l.discharge[row / 2];
        let all = size.x * size.y * 1e-6 * f64::from(l.runoff[0]) * 1000.0 / 86_400.0 / 365.0;
        let share = f64::from(mouth) / all;
        assert!((0.72..0.78).contains(&share), "{} {share}", w.name);
    }
}

#[test]
fn climate_numbers() {
    let l = worlds::good_plain().land_at(64);
    // 900 mm at 11 degrees C: PET 648 mm, limit L 641.55 mm
    assert!((l.aridity[0] - 900.0 / 648.23).abs() < 1e-3);
    let evaporates = 900.0 / (0.9f64 + (900.0f64 / 641.55) * (900.0 / 641.55)).sqrt();
    assert!((f64::from(l.runoff[0]) - (900.0 - evaporates)).abs() < 0.1);
    let dry = worlds::dry_river().land_at(64);
    assert!(dry.aridity[0] < 0.2);

    // a small world has one climate, a large one has all of it
    let mut w = worlds::good_plain();
    w.rainfall = Some(Arc::new(|x, _| if x < 8000.0 { 400.0 } else { 1200.0 }));
    let l = w.land_at(64);
    assert!((l.rain[0] - 680.0).abs() < 1.0, "{}", l.rain[0]);
    assert!((l.rain[63] - 920.0).abs() < 1.0, "{}", l.rain[63]);
    assert!(l.given.rain && l.given.water && l.given.trees && !l.given.temperature);
    let l = worlds::large().land_at(64);
    assert!(l.rain[0] < 170.0 && l.rain[63] > 1600.0);
}

#[test]
fn the_sea_is_only_water_that_is_joined_to_the_map_edge() {
    let w = worlds::coast();
    let (with, without) = (w.land(), w.clone().bare().land());
    for l in [&with, &without] {
        assert!(l.sea[at(l, 12_000.0, 3000.0)] && l.sea[at(l, 8000.0, 8000.0)]);
        assert!(l.land[at(l, 8000.0, 3000.0)]);
    }
    let differ = (0..with.len())
        .filter(|&i| with.sea[i] != without.sea[i])
        .count();
    assert!(differ < with.len() / 200, "{differ}");

    // a hollow below the sea level inland is a lake
    let mut w = w.bare();
    let ground = w.height.clone();
    w.height = Arc::new(move |x, y| {
        let d = DVec2::new(x - 3000.0, y - 3000.0).length();
        if d < 1000.0 { -20.0 } else { ground(x, y) }
    });
    let l = w.land();
    let hole = at(&l, 3000.0, 3000.0);
    assert!(!l.sea[hole] && l.lake[hole] && !l.salt_lake[hole]);

    let l = worlds::all_sea().land();
    assert!(!l.has_land() && count(&l.sea) == l.len());
    assert!(l.recv.iter().all(|r| *r == NONE));
}

#[test]
fn nothing_flows_out_of_a_salt_lake() {
    let l = worlds::salt_basin().land();
    let middle = at(&l, 8000.0, 8000.0);
    assert!(l.lake[middle] && l.salt_lake[middle] && !l.land[middle]);
    // the ground of the bowl drains into the lake, and is higher than its shore
    let (mut to_lake, mut ground) = (0, 0.0);
    for i in 0..l.len() {
        if l.salt_lake[i] {
            assert_eq!(l.recv[i], NONE);
            ground += f64::from(l.area_km2[i]);
        } else if l.reaches_water[i] {
            to_lake += 1;
        }
    }
    let side = at(&l, 8000.0, 11_000.0);
    assert!(l.reaches_water[side] && (15.0..22.0).contains(&l.above_water[side]));
    let cells = to_lake + count(&l.salt_lake);
    assert!((ground / (l.px * l.px * 1e-6 * cells as f64) - 1.0).abs() < 1e-3);
    assert!(cells > l.len() / 2, "{cells}");
    // without the key no lake is salt
    assert_eq!(count(&worlds::salt_basin().bare().land().salt_lake), 0);
}

#[test]
fn without_water_keys_the_flow_makes_streams() {
    let l = worlds::good_plain().bare().land_at(1024);
    assert!(!l.given.water && !l.given.trees && l.trees.is_none());
    assert!(l.stream[at(&l, 8000.0, 1000.0)]);
    let share = count(&l.stream) as f64 / l.len() as f64;
    assert!((0.001..0.02).contains(&share), "{share}");
    for i in 0..l.len() {
        let people = land::drinking_people(f64::from(l.discharge[i]));
        assert!(!l.stream[i] || people > 199.0);
    }
}

#[test]
fn a_cancelled_run_stops() {
    let w = worlds::mountains();
    let f = w.fields(prepare_region(&w.info, 64));
    let r = land::read(&w.input(&f), &w.info, &|| Err(NodeError::Cancelled));
    assert!(matches!(r, Err(NodeError::Cancelled)));
}

#[test]
fn work_grid_keeps_means_and_covers_parts() {
    assert_eq!(WorkGrid::new(worlds::small().land_at(200).region).k, 1);
    let info = worlds::long().info;
    let g = WorkGrid::new(info.grid_region(600));
    assert_eq!((g.k, g.w, g.h), (3, 200, 600));
    let g = WorkGrid::new(info.grid_region(1000));
    assert_eq!((g.k, g.w, g.h), (4, 250, 750));
    // 700 / 3 = 233.3: the last block has one column
    let r = info.grid_region(700);
    let g = WorkGrid::new(r);
    assert_eq!((g.k, g.w), (3, 234));
    let x: Vec<f32> = (0..r.pixel_count() as usize)
        .map(|i| (i % 700) as f32)
        .collect();
    assert_eq!(g.mean(&x)[..3], [1.0, 4.0, 7.0]);
    assert_eq!([g.mean(&x)[233], g.max(&x)[1]], [699.0, 5.0]);
    let odd: Vec<bool> = x.iter().map(|v| *v < 1.0).collect();
    assert_eq!(g.share(&odd)[0], 1.0 / 3.0);
    for i in [0, 5, 699, 700 * 4 + 7] {
        let (bx, by) = ((i % 700) / 3, i / 700 / 3);
        assert_eq!(g.block_of(i), by * 234 + bx);
    }
    // smooth values: the middles stay, a constant stays
    let fine = g.to_fine(&g.mean(&x));
    assert_eq!(fine.len(), x.len());
    assert!((3..690).all(|i| (fine[i] - x[i]).abs() < 1e-3));
    assert!(g.to_fine(&vec![0.7; g.len()]).iter().all(|v| *v == 0.7));
}

#[test]
fn reach_follows_the_world() {
    assert_eq!(reach_m(0.0, 16_000.0, 16.0), 2000.0);
    assert_eq!(reach_m(0.0, 2000.0, 2.0), 500.0);
    assert_eq!(reach_m(0.0, 200.0, 0.2), 100.0);
    assert_eq!(reach_m(700.0, 16_000.0, 16.0), 700.0);
    assert_eq!(reach_m(700.0, 1e6, 1000.0), 3000.0);
}

#[test]
fn ore_places_come_back_from_the_keys() {
    let l = worlds::good_plain().land_at(64);
    let spot = |cells: &[(u32, u32, f32)]| {
        let cells = cells.to_vec();
        Arc::new(Field::from_fn(FieldKind::Mask, l.region, move |x, y, _| {
            let hit = cells.iter().find(|c| (c.0, c.1) == (x, y));
            hit.map_or(0.3, |c| c.2)
        }))
    };
    let mut m = MaskSet::default();
    // two cells that touch at a corner are one place at the higher one; equal cells: the first
    let copper = spot(&[(10, 10, 0.6), (11, 11, 0.8), (40, 40, 1.0), (41, 40, 1.0)]);
    m.insert(key::DEPOSIT_COPPER, copper).unwrap();
    m.insert(key::DEPOSIT_SALT, spot(&[(3, 3, 0.5)])).unwrap();
    m.insert(key::DEPOSIT_COAL, spot(&[(5, 60, 0.7)])).unwrap();
    let places = places_from_keys(&m, &l);
    let got: Vec<(u16, DVec2, bool)> = places.iter().map(|p| (p.class, p.pos, p.large)).collect();
    let c = |x, y| l.region.pixel_center(x, y);
    assert_eq!(
        got,
        [
            (class::COAL, c(5, 60), false),
            (class::COPPER, c(11, 11), false),
            (class::COPPER, c(40, 40), true),
        ]
    );
    assert!(places.iter().all(|p| p.tonnes == -1.0));
    assert!(places_from_keys(&MaskSet::default(), &l).is_empty());
}

/// The relief of a world on `r`.
fn picture(w: &TestWorld, r: Region, keys: bool) -> Vec<[f32; 3]> {
    let water = LandWater::of(&w.land_at(128));
    let height = w.fields(r.expand_px(HALO_PX)).height;
    let masks = w.masks(r);
    let view = WaterView {
        coarse: &water,
        region: r,
        masks: keys.then_some(&masks),
    };
    relief(&height, &view, r, &w.info)
}

#[test]
fn the_relief_of_a_tile_is_a_part_of_the_whole() {
    let w = worlds::coast();
    let whole = w.info.grid_region(200);
    for keys in [true, false] {
        let all = picture(&w, whole, keys);
        let [x0, y0] = [70usize, 90];
        let r = Region::on_grid(whole.px, 70, 90, 50, 40);
        let part = picture(&w, r, keys);
        for y in 0..40 {
            for x in 0..50 {
                assert_eq!(part[y * 50 + x], all[(y + y0) * 200 + x + x0]);
            }
        }
    }
    // the sea has its color; no ground is black (the darkest color is a stream)
    let all = picture(&w, whole, true);
    let sea = [196.0, 214.0, 226.0].map(|v: f32| v / 255.0);
    assert_eq!(all[30 * 200 + 190], sea);
    let peaks = picture(&worlds::mountains(), whole, true);
    assert!(peaks.iter().all(|c| c[0] > 0.34 && c[0] <= 1.0));
}

#[test]
fn water_keys_decide_at_the_pixel() {
    let w = worlds::salt_basin();
    let coarse = LandWater::of(&w.land_at(64));
    let r = w.info.grid_region(256);
    let masks = w.masks(r);
    let with = WaterView {
        coarse: &coarse,
        region: r,
        masks: Some(&masks),
    };
    let without = WaterView {
        masks: None,
        ..with
    };
    for v in [&with, &without] {
        assert_eq!(v.at(128, 128), Water::SaltLake(1.0));
        assert_eq!(v.at(10, 10), Water::None);
    }
    let w = worlds::good_plain();
    let coarse = LandWater::of(&w.land_at(64));
    let masks = w.masks(r);
    let v = WaterView {
        coarse: &coarse,
        region: r,
        masks: Some(&masks),
    };
    assert_eq!(v.at(128, 100), Water::Stream(1.0));
}

#[test]
fn a_coarse_water_wire_has_a_soft_shore() {
    let w = worlds::salt_basin();
    let land = w.land_at(64);
    let water = LandWater::of(&land);
    let coarse = w.masks(w.info.grid_region(64));
    let r = w.info.grid_region(1024);
    let view = WaterView {
        coarse: &water,
        region: r,
        masks: Some(&coarse),
    };
    // from the middle of the salt lake to the east the water ends once, in small steps
    let row: Vec<f32> = (512..1024).map(|x| view.at(x, 512).share()).collect();
    assert_eq!((row[0], row[511]), (1.0, 0.0));
    assert!(row.windows(2).all(|v| v[1] <= v[0] && v[0] - v[1] < 0.3));
}

#[test]
fn a_river_has_one_color_and_only_wide_water_is_a_lake() {
    let w = worlds::good_plain();
    let r = w.info.grid_region(64);
    // rivers of 1, 2, 3 and 6 cells from west to east, with hollows in their beds; the last one
    // runs through a lake, and a pond stands alone; a shallow lake has only spots of hollows
    let rivers = [(4, 1), (10, 2), (17, 3), (40, 6)];
    let in_lake = |x: i32, y: i32| (x - 32).pow(2) + (y - 43).pow(2) < 14 * 14;
    let in_edge_lake = |x: i32, y: i32| (6..17).contains(&x) && y > 52;
    let in_pond = |x: i32, y: i32| (58..60).contains(&x) && (24..26).contains(&y);
    let in_shallow_lake = |x: i32, y: i32| (50..62).contains(&x) && y > 51;
    let mut land = w.land_at(64);
    assert!(land.given.water);
    let n = land.len();
    let (mut wet, mut hollow) = (vec![false; n], vec![false; n]);
    let mut area = vec![1.0; n];
    for i in 0..n {
        let (x, y) = (i as i32 % 64, i as i32 / 64);
        let river = rivers.iter().any(|(a, n)| (*a..a + n).contains(&y));
        let bed = river && x % 9 < 5 && !(y == 41 && x % 2 == 0);
        // the lake has a wide shallow shore in the south
        let deep = in_lake(x, y) && y >= 34;
        let spot = in_shallow_lake(x, y) && (x / 2 + y / 3) % 2 == 0;
        hollow[i] = deep || in_pond(x, y) || bed || spot;
        wet[i] = hollow[i] || river || in_lake(x, y) || in_edge_lake(x, y) || in_shallow_lake(x, y);
        // the water flows to the east, most of it in the middle of the rivers
        land.recv[i] = if x == 63 { NONE } else { i as u32 + 1 };
        if [4, 10, 18, 42].contains(&y) {
            area[i] = 2.0;
        }
    }
    let lakes = water::lakes(&water::Waters {
        w: 64,
        h: 64,
        wet: &wet,
        hollow: &hollow,
        other: &vec![false; n],
        recv: &land.recv,
        area: &area,
    });
    for i in 0..n {
        land.sea[i] = false;
        land.salt_lake[i] = false;
        land.lake[i] = lakes[i];
        land.stream[i] = wet[i] && !lakes[i];
        land.land[i] = !lakes[i];
    }
    let coarse = LandWater::of(&land);
    // the pixels are the cells, and all of them have water
    let fresh = Field::from_vec(FieldKind::Mask, r, 1, &vec![1.0; 64 * 64]).unwrap();
    let mut masks = MaskSet::default();
    masks.insert("fresh_water", Arc::new(fresh)).unwrap();
    let view = WaterView {
        coarse: &coarse,
        region: r,
        masks: Some(&masks),
    };
    let is_lake = |x: i32, y: i32| matches!(view.at(x as u32, y as u32), Water::Lake(_));
    for x in 0..64 {
        for y in [4, 10, 11, 17, 18, 19] {
            assert!(!is_lake(x, y), "the river at {x} {y}");
        }
        for y in 40..46 {
            // the mouth may be a part of the lake
            match (x - 32).abs() {
                0..14 => assert!(is_lake(x, y), "the lake at {x} {y}"),
                22.. => assert!(!is_lake(x, y), "the river at {x} {y}"),
                _ => {}
            }
        }
    }
    // the shallow shore and the lake at the edge without a hollow too
    assert!((8..15).all(|x| is_lake(x, 60)));
    assert!((30..56).all(|y| is_lake(32, y)));
    assert!(is_lake(58, 24) && is_lake(59, 25));
    for (i, lake) in lakes.iter().enumerate() {
        let (x, y) = (i as i32 % 64, i as i32 / 64);
        assert!(!in_shallow_lake(x, y) || *lake, "shallow at {x} {y}");
    }
}

#[test]
fn a_pond_of_one_cell_stays_and_a_shore_has_no_steps() {
    let mut land = worlds::good_plain().land_at(64);
    let px = land.region.px;
    for i in 0..land.len() {
        let (x, y) = (i % 64, i / 64);
        land.stream[i] = false;
        // the land south-east of a diagonal is water, and one cell alone
        land.lake[i] = x > y + 10 || (x, y) == (10, 40);
    }
    let water = LandWater::of(&land);
    let at = |x: f64, y: f64| water.open(land.region.origin + DVec2::new(x, y) * px).0;
    assert!(at(10.5, 40.5) > 0.5);
    assert!(at(12.5, 40.5) < 0.1);
    // the shore is a line: its place across the diagonal is the same all along it
    let across: Vec<f64> = (0..20)
        .map(|k| {
            let c = 30.0 + 0.1 * f64::from(k);
            let wet = |t: f64| at(c + 10.5 + t, c - t) > 0.5;
            (-200..200)
                .map(|t| 0.01 * f64::from(t))
                .find(|t| wet(*t))
                .unwrap()
        })
        .collect();
    let (min, max) = across
        .iter()
        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    assert!(max - min < 0.12, "{min} to {max} cells");
}

type Seen = Arc<Mutex<Vec<Field>>>;

/// A Global node that keeps the input of its `prepare`.
struct Probe {
    spec: &'static NodeSpec,
    seen: Seen,
}

static PLAIN: NodeSpec = probe("t.plain", true);
static USUAL: NodeSpec = probe("t.usual", false);

static PROBE_IN: &[InputSpec] = &[InputSpec::new("height", "Height", PortKind::Height)];
static PROBE_OUT: &[OutputSpec] = &[OutputSpec::new("out", "Out", PortKind::Mask)];

struct NoState;

impl SimState for NoState {
    fn bytes(&self) -> u64 {
        0
    }
}

const fn probe(id: &'static str, plain_prepare: bool) -> NodeSpec {
    NodeSpec {
        inputs: PROBE_IN,
        outputs: PROBE_OUT,
        locality: Locality::Global {
            base_res: 1024,
            default_res: 1024,
            max_res: 1024,
        },
        plain_prepare,
        ..NodeSpec::new(id, "Probe", "t")
    }
}

impl Node for Probe {
    fn spec(&self) -> &'static NodeSpec {
        self.spec
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let h = ctx.field("height").unwrap().clone();
        self.seen.lock().unwrap().push(h);
        Ok(GlobalState::new(NoState))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let r = ctx.region();
        ctx.set("out", Field::new(FieldKind::Mask, r));
        Ok(())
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

/// The input of `prepare` for a request of `res` pixels, with an empty cache.
fn prepare_input(spec: &'static NodeSpec, res: u32) -> Field {
    let seen = Seen::default();
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    r.add(Probe {
        spec,
        seen: seen.clone(),
    });
    let mut g = GraphDoc::new();
    let noise = g.add_node(NodeDoc::new("basic.noise"));
    let probe = g.add_node(NodeDoc::new(spec.type_id));
    wire(&mut g, (noise, "height"), (probe, "height"));
    let world = WorldInfo::default();
    // a part of the map is enough: `prepare` always reads the whole world
    let mut region = world.grid_region(res);
    (region.w, region.h) = (64, 64);
    Engine::new(Arc::new(r), Budget::new(4 << 30))
        .evaluate(
            &GraphSnapshot::new(g, 0),
            &PortRef::new(probe, "out"),
            region,
            &EvalOpts {
                world,
                ..EvalOpts::build(1024)
            },
            &CancelToken::new(),
        )
        .unwrap();
    let mut seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    seen.remove(0)
}

#[test]
fn plain_prepare_reads_the_same_ground_for_a_preview_and_a_build() {
    let preview = prepare_input(&PLAIN, 512);
    assert!(preview.region.w > 1024);
    for res in [1024, 4096] {
        assert!(prepare_input(&PLAIN, res).bits_eq(&preview), "{res}");
    }
    // without the flag a finer request reads a mean of four samples
    assert!(prepare_input(&USUAL, 1024).bits_eq(&preview));
    assert!(!prepare_input(&USUAL, 4096).bits_eq(&preview));
}

/// The four nodes on every world: `prepare` and one tile, with an empty but complete result.
#[test]
fn every_node_runs_on_every_world() {
    let nodes: [&dyn Node; 4] = [
        &minerals::MineralDeposits,
        &natural_ways::NaturalWays,
        &resource_map::ResourceMap,
        &settlements::Settlements,
    ];
    for w in worlds::all() {
        for n in nodes {
            let spec = n.spec();
            let (r, id) = (w.info.grid_region(48), spec.type_id);
            let mut b = w.backend(spec, prepare_region(&w.info, 64));
            let g = b
                .run_prepare(n)
                .unwrap_or_else(|e| panic!("{id} {}: {e}", w.name));
            let mut b = w.backend(spec, r).global(g).with_level(LevelInfo::FINAL);
            b.run(n).unwrap_or_else(|e| panic!("{id} {}: {e}", w.name));
            for o in spec.outputs {
                assert!(b.output(o.id).is_some(), "{id} {} {}", w.name, o.id);
            }
        }
    }
}

/// The peak of the counted memory of a request for the last Masks output, in MB, with a budget of
/// `limit_mb`.
fn peak_mb(nodes: &[&str], limit_mb: u64) -> u64 {
    let mut r = Registry::new();
    terrane_pack_basic::register(&mut r);
    terrane_pack_resources::register(&mut r);
    let mut g = GraphDoc::new();
    let noise = g.add_node(NodeDoc::new("basic.noise"));
    let mut last = (noise, "height");
    let mut masks = None;
    for t in nodes {
        let n = g.add_node(NodeDoc::new(&format!("resources.{t}")));
        wire(&mut g, (noise, "height"), (n, "height"));
        if let Some(m) = masks {
            wire(&mut g, (m, "masks"), (n, "masks"));
        }
        masks = Some(n);
        last = (n, "masks");
    }
    let world = WorldInfo::default();
    let budget = Budget::new(limit_mb << 20);
    let engine = Engine::new(Arc::new(r), budget.clone());
    let out = engine
        .evaluate(
            &GraphSnapshot::new(g, 0),
            &PortRef::new(last.0, last.1),
            world.grid_region(4096),
            &EvalOpts {
                world,
                ..EvalOpts::build(1024)
            },
            &CancelToken::new(),
        )
        .unwrap();
    drop(out);
    budget.peak() >> 20
}

/// The largest memory that this process had, in MB (Linux).
fn real_peak_mb() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"))?;
    Some(line.split_whitespace().next()?.parse::<u64>().ok()? >> 10)
}

/// B7: run by hand, alone, in release. A budget of 2,560 MB is enough for all four nodes at 4096
/// pixels. The last step needs the maps of the steps before it at the same time, and the engine
/// also keeps their pictures (256 MB each), which nobody reads. So it counts 3,021 MB, and the
/// real peak of the process is 4,586 to 4,661 MB. This is accepted for 1.2.7;
/// `docs/dev/v127/later-only-what-is-read.md` says how to need less.
/// `cargo test --release -p terrane-pack-resources --test frame -- --ignored --nocapture memory`
#[test]
#[ignore = "needs some GB of memory; prints numbers for the report"]
fn memory_of_the_four_nodes_at_4096() {
    let all = [
        "mineral_deposits",
        "natural_ways",
        "resource_map",
        "settlements",
    ];
    let small = 2560;
    // first, because the real peak of a process never falls
    let counted = peak_mb(&all, small);
    let real = real_peak_mb();
    println!("budget {small} MB: counted {counted} MB, real {real:?} MB");
    let roomy = 16 << 10;
    let without = peak_mb(&[], roomy);
    for (i, n) in all.iter().enumerate() {
        let alone = peak_mb(&[n], roomy) - without;
        let chain = peak_mb(&all[..=i], roomy) - without;
        println!("{n}: alone {alone} MB, with the nodes before it {chain} MB");
    }
    assert!(counted <= small + 512, "{counted} MB counted");
    assert!(real.is_none_or(|r| r <= 4900), "{real:?} MB real");
}

#[test]
fn a_node_without_its_height_says_so() {
    let mut b = MemBackend::new(
        minerals::MineralDeposits.spec(),
        WorldInfo::default().grid_region(32),
    );
    assert!(b.run_prepare(&minerals::MineralDeposits).is_err());
}
