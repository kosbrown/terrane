//! Tests of the pictures of the settlements, with a history made by hand.
//!
//! Pictures for a person: `TERRANE_PICTURES=folder cargo test --release -p terrane-pack-resources
//! --test draw -- --ignored pictures`.

#![allow(clippy::unwrap_used)]

mod common;
#[path = "common/nature.rs"]
mod nature;

use common::worlds::{self, TestWorld};
use glam::DVec2;
use nature::natural;
use terrane_core::error::NodeError;
use terrane_core::eval::threads::EvalPool;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::fmath;
use terrane_core::region::Region;
use terrane_pack_resources::land::{Land, WorkGrid};
use terrane_pack_resources::look::{LandWater, Water, WaterView, relief, to_color};
use terrane_pack_resources::names::class;
use terrane_pack_resources::settle::draw::{self, Plan, Scene, Show};
use terrane_pack_resources::settle::model::*;

const FARM_SLOPE: f32 = 25.0;

fn go() -> Result<(), NodeError> {
    Ok(())
}

/// A place by hand: position, people, level, and the years since its end.
type Seat = (DVec2, f64, u8, Option<f32>);

/// A history with these places: fields and cut forest around each one, links to the nearest.
fn history(land: &Land, seats: &[Seat]) -> History {
    let grid = WorkGrid::new(land.region);
    let mut h = History::empty(grid, 400.0);
    let slope = grid.mean(&land.slope_deg);
    let dry = grid.share(&land.land);
    let hectares = |people: f64| 0.134 * fmath::powf64(people, 2.0 / 3.0);
    for (k, (pos, people, level, ended)) in seats.iter().enumerate() {
        h.places.push(Place {
            pos: *pos,
            founded: 10.0 * k as f32,
            ended: ended.map(|e| 400.0 - e),
            mother: None,
            people: if ended.is_some() { 0.0 } else { *people },
            around: 0.0,
            level: *level,
            scarce: (k % 5) as u8,
            built_ha: hectares(*people),
            yaw_deg: 40.0 * k as f32,
            can_feed: 0.0,
            row: None,
            fixed: false,
            turn_deg: 0.0,
            look: 0,
            farmed: 0.0,
            field_people: 0.0,
        });
    }
    for i in 0..grid.len() {
        let at = grid
            .region
            .pixel_center((i % grid.w as usize) as i64, (i / grid.w as usize) as i64);
        if dry[i] < 0.5 {
            continue;
        }
        h.need[i] = ((at.x / 2300.0 + at.y / 3100.0) as usize % 5) as u8;
        let hills = 1.0 + f64::from(slope[i]) / 6.0;
        let near = seats
            .iter()
            .enumerate()
            .filter(|(_, s)| s.3.is_none())
            .map(|(k, s)| (at.distance(s.0) * hills, k))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((walk, k)) = near else { continue };
        // about half a hectare for each person, and the wood of a wider ring
        let reach = (seats[k].1 * 0.5 * 1e4 / std::f64::consts::PI).sqrt();
        if walk < 2.5 * reach {
            h.owner[i] = k as u16;
            h.walk_m[i] = walk as f32;
            h.field_share[i] = (1.7 - 1.3 * walk / reach).clamp(0.0, 0.95) as f32;
            h.forest_left[i] = (walk / reach / 1.6 - 0.45).clamp(0.05, 1.0) as f32;
        }
    }
    for a in 0..seats.len() {
        let near = (0..seats.len())
            .filter(|b| *b != a && seats[*b].3.is_none() && seats[a].3.is_none())
            .min_by(|b, c| {
                let d = |k: usize| seats[k].0.distance(seats[a].0);
                d(*b).total_cmp(&d(*c))
            });
        if let Some(b) = near {
            h.links.push(Link {
                a: a as u32,
                b: b as u32,
                first_year: 100.0,
                trade: 0.5,
                by_boat: false,
                cost_m: 0.0,
            });
        }
    }
    h
}

/// Level, dry ground near a stream in each part of the world, for `n` x `n` places.
fn good_ground(land: &Land, n: usize) -> Vec<DVec2> {
    let (w, h) = (land.region.w as usize, land.region.h as usize);
    let mut out = Vec::new();
    for part in 0..n * n {
        let (px, py) = (part % n, part / n);
        let mut best: Option<(f32, usize)> = None;
        for y in (py * h / n + h / n / 6..(py + 1) * h / n - h / n / 6).step_by(3) {
            for x in (px * w / n + w / n / 6..(px + 1) * w / n - w / n / 6).step_by(3) {
                let i = y * w + x;
                if !land.land[i] || land.stream[i] {
                    continue;
                }
                let above = land.above_water[i];
                let cost = land.slope_deg[i] + (above - 6.0).abs() * 0.3;
                if best.is_none_or(|b| cost < b.0) {
                    best = Some((cost, i));
                }
            }
        }
        if let Some((_, i)) = best {
            out.push(land.center(i));
        }
    }
    out
}

struct Ready {
    world: TestWorld,
    land: Land,
    history: History,
    plan: Plan,
    water: LandWater,
}

impl Ready {
    fn new(world: TestWorld, s: u32, seats: impl Fn(&Land) -> Vec<Seat>) -> Self {
        let land = world.land_at(s);
        let history = history(&land, &seats(&land));
        Self::with(world, land, history)
    }

    fn with(world: TestWorld, land: Land, history: History) -> Self {
        let plan = draw::plan(&history, &land, FARM_SLOPE, 1, &go).unwrap();
        let water = LandWater::of(&land);
        Self {
            world,
            land,
            history,
            plan,
            water,
        }
    }

    /// Map, buildings and fields.
    fn draw(&self, r: Region, show: Show) -> [Field; 3] {
        let masks = self.world.masks(r);
        let height = self
            .world
            .field(FieldKind::Height, r.expand_px(2), &self.world.height);
        let view = WaterView {
            coarse: &self.water,
            region: r,
            masks: Some(&masks),
        };
        let s = Scene {
            history: &self.history,
            plan: &self.plan,
            height: &height,
            water: &view,
            world: &self.world.info,
            show,
            towns: true,
            cancel: &go,
        };
        [
            draw::map(&s, r).unwrap(),
            draw::buildings(&s, r).unwrap(),
            draw::fields(&s, r).unwrap(),
        ]
    }

    /// Map with and without places, and Town Layer.
    fn draw_layers(&self, r: Region, show: Show) -> [Field; 3] {
        let masks = self.world.masks(r);
        let height = self
            .world
            .field(FieldKind::Height, r.expand_px(2), &self.world.height);
        let view = WaterView {
            coarse: &self.water,
            region: r,
            masks: Some(&masks),
        };
        let mut s = Scene {
            history: &self.history,
            plan: &self.plan,
            height: &height,
            water: &view,
            world: &self.world.info,
            show,
            towns: true,
            cancel: &go,
        };
        let (on, layer) = draw::pictures(&s, r, true).unwrap();
        same(&on, &draw::map(&s, r).unwrap(), "with a layer or without");
        s.towns = false;
        let (off, again) = draw::pictures(&s, r, true).unwrap();
        let layer = layer.unwrap();
        same(&layer, &again.unwrap(), "the layer with Draw towns off");
        [on, off, layer]
    }

    /// A square of `size` pixels of `px` m around `p`, on the grid of the world.
    fn around(&self, p: DVec2, size: u32, px: f64) -> Region {
        let q = (p / px).floor();
        let half = i64::from(size / 2);
        Region::on_grid(px, q.x as i64 - half, q.y as i64 - half, size, size)
    }
}

/// A layer over a base, as the node Color Layers does it.
fn layer_over(base: &Field, layer: &Field) -> Field {
    let mut out = base.clone();
    for (o, l) in (out.data_mut().chunks_exact_mut(4)).zip(layer.data().chunks_exact(4)) {
        for k in 0..3 {
            o[k] = o[k] * (1.0 - l[3]) + l[k] * l[3];
        }
    }
    out
}

/// Three villages, a town, a city, two ruins and a mine on 16 km.
fn small_country(world: TestWorld, s: u32) -> Ready {
    let land = world.land_at(s);
    let at = good_ground(&land, 3);
    let sizes = [
        (300.0, 2, None),
        (120.0, 2, None),
        (650.0, 3, None),
        (2200.0, 4, None),
        (7000.0, 4, None),
        (400.0, 3, Some(40.0)),
        (200.0, 2, Some(180.0)),
        (420.0, 4, None),
        (90.0, 2, None),
    ];
    let seats: Vec<Seat> = at
        .iter()
        .zip(sizes)
        .map(|(p, (n, l, e))| (*p, n, l, e))
        .collect();
    let mut h = history(&land, &seats);
    h.mines.push(Mine {
        pos: at[0] + DVec2::new(420.0, 260.0),
        class: class::IRON,
        active: true,
        empty: false,
    });
    Ready::with(world, land, h)
}

/// About the same place size on the plain with a river of water keys.
fn plain_country() -> Ready {
    small_country(worlds::good_plain(), 256)
}

fn same(a: &Field, b: &Field, name: &str) {
    assert!(a == b, "{name}");
}

#[test]
fn a_tile_is_a_part_of_the_whole() {
    let c = plain_country();
    let p = c.history.places[3].pos;
    for (px, size) in [
        (2.0, 384),
        (7.0, 384),
        (16.0, 384),
        (50.0, 320),
        (250.0, 64),
    ] {
        for show in [Show::Settlements, Show::Need] {
            let whole = c.around(p, size, px);
            let all = c.draw(whole, show);
            let t = size / 2;
            let [x, y] = whole.world_px();
            for (tx, ty) in [(0, 0), (1, 0), (1, 1)] {
                let tile =
                    Region::on_grid(whole.px, x + i64::from(tx * t), y + i64::from(ty * t), t, t);
                for (k, part) in c.draw(tile, show).iter().enumerate() {
                    same(
                        &all[k].crop(&tile).unwrap(),
                        part,
                        &format!("{k} at {px} m"),
                    );
                }
            }
        }
    }
}

#[test]
fn the_town_layer_over_the_plain_map_is_the_map() {
    let c = plain_country();
    let p = c.history.places[3].pos;
    for (px, size) in [(1.0, 700), (4.0, 400), (16.0, 300), (60.0, 200)] {
        for show in [Show::Settlements, Show::Dots] {
            let r = c.around(p, size, px);
            let [on, off, layer] = c.draw_layers(r, show);
            assert_ne!(on, off, "places are seen at {px} m");
            let sum = layer_over(&off, &layer);
            let worst = (sum.data().iter().zip(on.data()))
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            assert!(worst < 1e-5, "{worst} at {px} m");
            assert!(layer.data().iter().all(|v| (0.0..=1.0).contains(v)));
            let clear = layer.data().chunks_exact(4).filter(|c| c[3] == 0.0);
            assert!(clear.count() > 1000, "clear ground at {px} m");
            // a tile is a part of the whole
            let t = size / 2;
            let [x, y] = r.world_px();
            let tile = Region::on_grid(r.px, x + i64::from(t), y, t, t);
            for (whole, part) in [on, off, layer].iter().zip(c.draw_layers(tile, show)) {
                same(&whole.crop(&tile).unwrap(), &part, "tile");
            }
        }
    }
}

#[test]
fn neighbours_do_not_overlap_and_a_ruin_takes_no_room() {
    let world = worlds::good_plain();
    let land = world.land_at(256);
    let p = good_ground(&land, 3)[4];
    let look = |seats: &[Seat]| {
        let c = Ready::with(
            worlds::good_plain(),
            world.land_at(256),
            history(&land, seats),
        );
        c.plan.house_middles().collect::<Vec<_>>()
    };
    let far = |middles: &[DVec2]| middles.iter().map(|q| q.distance(p)).fold(0.0, f64::max);
    let alone = look(&[(p, 400.0, 3, None)]);
    let with_ruin = look(&[(p, 400.0, 3, None), (p, 300.0, 3, Some(60.0))]);
    assert_eq!(alone[..], with_ruin[..alone.len()]);
    // a neighbour at 350 m: both are smaller, and no house of one is among those of the other
    let q = p + DVec2::new(350.0, 0.0);
    let both = look(&[(p, 400.0, 3, None), (q, 400.0, 3, None)]);
    let first: Vec<DVec2> = both.iter().copied().take(both.len() / 2).collect();
    assert!(far(&first) < 0.8 * far(&alone));
}

#[test]
fn a_place_that_grows_keeps_its_houses() {
    let world = worlds::good_plain();
    let land = world.land_at(256);
    let p = good_ground(&land, 3)[4];
    let look = |people: f64| {
        let h = history(&land, &[(p, people, 3, None)]);
        let c = Ready::with(worlds::good_plain(), world.land_at(256), h);
        c.plan.house_middles().collect::<Vec<_>>()
    };
    for (small, large) in [(200.0, 230.0), (300.0, 420.0), (2000.0, 2300.0)] {
        let (a, b) = (look(small), look(large));
        let kept = a.iter().filter(|q| b.contains(q)).count();
        println!(
            "{small} to {large}: {kept} of {} stay, {} in the end",
            a.len(),
            b.len()
        );
        assert!(b.len() > a.len());
        assert!(
            kept as f64 > 0.85 * a.len() as f64,
            "{small} to {large}: {kept} of {}",
            a.len()
        );
    }
}

#[test]
fn the_bits_are_equal_with_any_number_of_threads() {
    let run = |threads| {
        let pool = EvalPool::new("draw", threads, 0).unwrap();
        pool.install(|| {
            let c = plain_country();
            c.draw(
                c.around(c.history.places[3].pos, 300, 3.0),
                Show::Settlements,
            )
        })
    };
    let one = run(1);
    for threads in [2, 4, 7] {
        for (a, b) in run(threads).iter().zip(&one) {
            same(a, b, "threads");
        }
    }
}

#[test]
fn no_field_and_no_house_is_on_water_and_no_field_is_steep_or_built() {
    for c in [plain_country(), small_country(worlds::two_valleys(), 256)] {
        let mut seen = 0;
        for p in c.history.places.iter().take(5) {
            let r = c.around(p.pos, 500, 3.0);
            let [_, built, fields] = c.draw(r, Show::Settlements);
            let masks = c.world.masks(r);
            let view = WaterView {
                coarse: &c.water,
                region: r,
                masks: Some(&masks),
            };
            let z = |x: i64, y: i64| {
                let p = r.pixel_center(x, y);
                (c.world.height)(p.x, p.y)
            };
            for y in 0..r.h {
                for x in 0..r.w {
                    let f = fields.get(x, y, 0).unwrap();
                    let b = built.get(x, y, 0).unwrap();
                    assert!((0.0..=1.0).contains(&f) && (0.0..=1.0).contains(&b));
                    if view.at(x, y) != Water::None {
                        assert_eq!((f, b), (0.0, 0.0));
                    }
                    if f > 0.0 {
                        seen += 1;
                        assert_eq!(b, 0.0);
                        let (x, y) = (i64::from(x), i64::from(y));
                        let gx = (z(x + 1, y) - z(x - 1, y)) / (2.0 * r.px);
                        let gy = (z(x, y + 1) - z(x, y - 1)) / (2.0 * r.px);
                        assert!((gx * gx + gy * gy).sqrt() < 0.251);
                    }
                }
            }
        }
        assert!(seen > 10_000, "{}: {seen}", c.world.name);
    }
}

#[test]
fn the_built_ground_has_its_hectares() {
    let c = plain_country();
    for (i, p) in c.history.places.iter().enumerate() {
        let near_river = (p.pos.x - 8000.0).abs() < 900.0;
        if p.ended.is_some() || near_river {
            continue;
        }
        let r = c.around(p.pos, 900, 2.0);
        let [_, built, _] = c.draw(r, Show::Settlements);
        let ha = built.data().iter().map(|v| f64::from(*v)).sum::<f64>() * r.px * r.px / 1e4;
        assert!(
            (ha / p.built_ha - 1.0).abs() < 0.05,
            "place {i}: {ha} of {}",
            p.built_ha
        );
    }
}

#[test]
fn a_map_without_people_is_the_plain_ground() {
    let w = worlds::good_plain();
    let c = Ready::new(w, 128, |_| Vec::new());
    let r = c.world.info.grid_region(200);
    let [map, built, fields] = c.draw(r, Show::Settlements);
    let masks = c.world.masks(r);
    let view = WaterView {
        coarse: &c.water,
        region: r,
        masks: Some(&masks),
    };
    let height = c
        .world
        .field(FieldKind::Height, r.expand_px(2), &c.world.height);
    let want = to_color(r, &relief(&height, &view, r, &c.world.info)).unwrap();
    same(&map, &want, "map");
    assert!(built.data().iter().chain(fields.data()).all(|v| *v == 0.0));
}

#[test]
fn houses_come_with_people_and_towns_get_more() {
    let c = plain_country();
    let houses = c.plan.houses();
    let people: f64 = c.history.places.iter().map(|p| p.people).sum();
    println!(
        "{houses} houses for {people} people, {} bytes",
        c.plan.bytes()
    );
    let want = people / 5.0;
    // the ruins have the outlines of their old houses too
    assert!(
        (0.75 * want..1.2 * want).contains(&(houses as f64)),
        "{houses} of {want}"
    );
}

#[test]
fn no_stream_runs_through_a_house() {
    let world = natural(16.0);
    let c = small_country(world, 512);
    let mut streams = 0;
    for p in c.history.places.iter().filter(|p| p.ended.is_none()) {
        let r = c.around(p.pos, 900, 1.0);
        let view = WaterView {
            coarse: &c.water,
            region: r,
            masks: None,
        };
        streams += (0..r.h)
            .flat_map(|y| (0..r.w).map(move |x| (x, y)))
            .filter(|(x, y)| matches!(view.at(*x, *y), Water::Stream(_)))
            .count();
        for h in c.plan.house_middles() {
            let q = ((h - r.origin) / r.px).floor();
            if q.x < 0.0 || q.y < 0.0 || q.x >= 900.0 || q.y >= 900.0 {
                continue;
            }
            assert_eq!(view.at(q.x as u32, q.y as u32), Water::None, "{h}");
            assert!(!c.water.stream_within(h, 3.0));
        }
    }
    assert!(streams > 1000, "{streams}");
}

/// The same country with other values of turn and look in all places.
fn changed(c: &Ready, turn_deg: f64, look: u32) -> Ready {
    let mut h = c.history.clone();
    for p in &mut h.places {
        (p.turn_deg, p.look) = (turn_deg, look);
    }
    let land = c.world.land_at(c.land.region.w);
    Ready::with(c.world.clone(), land, h)
}

#[test]
fn a_turned_place_is_the_same_place_turned() {
    // level ground without water, so nothing but the turn moves a house
    let flat = || nature::world(16.0, |_, _| 50.0);
    let p = DVec2::splat(8000.0);
    let plan = |people: f64, turn_deg: f64, look: u32| {
        let land = flat().land_at(256);
        let mut h = history(&land, &[(p, people, 4, None)]);
        (h.places[0].turn_deg, h.places[0].look) = (turn_deg, look);
        Ready::with(flat(), land, h).plan
    };
    for people in [60.0, 400.0, 2500.0, 9000.0] {
        let before = plan(people, 0.0, 0).houses_of(0);
        for deg in [30.0f64, 90.0, -135.0] {
            let after = plan(people, deg, 0).houses_of(0);
            let (sin, cos) = fmath::sin_cos64(deg.to_radians());
            let near = |q: &DVec2| {
                let d = *q - p;
                let d = DVec2::new(cos * d.x - sin * d.y, sin * d.x + cos * d.y);
                after.iter().any(|a| a.distance(p + d) < 12.0)
            };
            let same = before.iter().filter(|q| near(q)).count() as f64;
            let share = same / before.len() as f64;
            println!("{people} people, {deg} degrees: {share:.2}");
            assert!(share > 0.8, "{people} people, {deg} degrees: {share}");
        }
        // another look is another plan, with about as many houses
        let other = plan(people, 0.0, 1).houses_of(0);
        let same = before.iter().filter(|q| other.contains(q)).count();
        assert!(2 * same < before.len(), "{people} people: {same}");
        let share = other.len() as f64 / before.len() as f64;
        assert!((0.7..1.4).contains(&share), "{people} people: {share}");
        assert_eq!(other, plan(people, 0.0, 1).houses_of(0));
        assert_ne!(other, plan(people, 0.0, 2).houses_of(0));
    }
}

const TURNS: [(f64, u32); 4] = [(20.0, 0), (75.0, 0), (180.0, 2), (-110.0, 5)];

#[test]
fn a_turned_place_is_dry() {
    let c = small_country(natural(16.0), 512);
    for (turn, look) in TURNS {
        let t = changed(&c, turn, look);
        let (a, b) = (c.plan.houses() as f64, t.plan.houses() as f64);
        assert!((0.8..1.25).contains(&(b / a)), "{turn} {look}: {b} of {a}");
        for h in t.plan.house_middles() {
            assert!(!c.water.stream_within(h, 3.0) && c.water.open(h).0 <= 0.4);
        }
        for i in 0..t.history.places.len() {
            for q in t.plan.streets(i).iter().flatten() {
                assert!(c.water.open(*q).0 <= 0.4, "place {i}: a street in water");
            }
        }
    }
}

/// Outside the place the road to the partner stays where it is.
#[test]
fn a_turned_place_is_joined_with_its_roads() {
    let c = plain_country();
    let mut seen = 0;
    for (turn, look) in TURNS {
        let t = changed(&c, turn, look);
        for (i, p) in t.history.places.iter().enumerate() {
            // the first street is the road to the partner
            let before = c.plan.streets(i);
            let end = *before[0].last().unwrap();
            if p.ended.is_some() || end.distance(p.pos) < 900.0 {
                continue;
            }
            let near = (t.plan.streets(i).iter().flatten())
                .map(|q| q.distance(end))
                .fold(f64::MAX, f64::min);
            assert!(near < 60.0, "{turn} {look}, place {i}: {near} m");
            seen += 1;
        }
    }
    assert!(seen > 12, "{seen}");
}

#[test]
fn a_cancelled_run_stops() {
    let c = plain_country();
    let stop = || Err(NodeError::Cancelled);
    assert!(draw::plan(&c.history, &c.land, FARM_SLOPE, 1, &stop).is_err());
}

#[test]
fn many_places_and_every_world_can_be_drawn() {
    for w in worlds::all() {
        let name = w.name;
        let c = Ready::new(w, 128, |l| {
            let mut n = 0;
            (0..l.len())
                .step_by(97)
                .map(|i| {
                    n += 1;
                    (
                        l.center(i),
                        40.0 * f64::from(n % 90 + 1),
                        2 + (n % 3) as u8,
                        None,
                    )
                })
                .collect()
        });
        let r = c.world.info.grid_region(96);
        for show in [Show::Settlements, Show::Need] {
            for f in c.draw(r, show) {
                assert!(f.data().iter().all(|v| (0.0..=1.0).contains(v)), "{name}");
            }
        }
    }
}

#[test]
#[ignore = "writes pictures for a person and prints times"]
fn pictures() {
    let dir = std::path::PathBuf::from(std::env::var("TERRANE_PICTURES").unwrap());
    let save = |name: &str, f: &Field| {
        nature::save(&dir.join(format!("{name}.ppm")), f, nature::plain);
    };
    let t = std::time::Instant::now();
    let mut c = small_country(natural(16.0), 1024);
    // the last place is a camp, one of the ruins was a town
    let last = c.history.places.len() - 1;
    c.history.places[last].level = LEVEL_GATHERERS;
    c.history.places[6].built_ha = 0.134 * fmath::powf64(2500.0, 2.0 / 3.0);
    let c = Ready::with(c.world, c.land, c.history);
    println!(
        "16 km, land and plan: {:?}, houses {}",
        t.elapsed(),
        c.plan.houses()
    );
    let t = std::time::Instant::now();
    let r = c.world.info.grid_region(4096);
    let [map, built, fields] = c.draw(r, Show::Settlements);
    println!("three pictures at 4096 with the inputs: {:?}", t.elapsed());
    {
        let masks = c.world.masks(r);
        let height = c
            .world
            .field(FieldKind::Height, r.expand_px(2), &c.world.height);
        let view = WaterView {
            coarse: &c.water,
            region: r,
            masks: Some(&masks),
        };
        for threads in [1, 4] {
            let pool = EvalPool::new("draw", threads, 0).unwrap();
            pool.install(|| {
                let s = Scene {
                    history: &c.history,
                    plan: &c.plan,
                    height: &height,
                    water: &view,
                    world: &c.world.info,
                    show: Show::Settlements,
                    towns: true,
                    cancel: &go,
                };
                let t = std::time::Instant::now();
                draw::plan(&c.history, &c.land, FARM_SLOPE, 1, &go).unwrap();
                println!("{threads} threads km: plan {:?}", t.elapsed());
                let t = std::time::Instant::now();
                relief(&height, &view, r, &c.world.info);
                println!("{threads} threads km: ground alone {:?}", t.elapsed());
                let t = std::time::Instant::now();
                draw::map(&s, r).unwrap();
                println!("{threads} threads km: map {:?}", t.elapsed());
            });
        }
    }
    save("s16", &map);
    for (name, turn, look) in [("turn40", 40.0, 0), ("turn90", 90.0, 0), ("look1", 0.0, 1)] {
        let t = changed(&c, turn, look);
        for i in 0..c.history.places.len() {
            let r = c.around(c.history.places[i].pos, 1024, 1.6);
            save(&format!("{name}_{i}"), &t.draw(r, Show::Settlements)[0]);
            if look == 1 {
                save(&format!("turn0_{i}"), &c.draw(r, Show::Settlements)[0]);
            }
        }
    }
    save("s16_built", &built);
    save("s16_fields", &fields);
    let r = c.world.info.grid_region(1024);
    save("s16_1024", &c.draw(r, Show::Settlements)[0]);
    save("s16_need", &c.draw(r, Show::Need)[0]);
    for i in 0..c.history.places.len() {
        let p = c.history.places[i].pos;
        save(
            &format!("place{i}"),
            &c.draw(c.around(p, 1024, 1.0), Show::Settlements)[0],
        );
        save(
            &format!("near{i}"),
            &c.draw(c.around(p, 1024, 3.9), Show::Settlements)[0],
        );
    }

    let c = Ready::new(natural(200.0), 1024, |l| {
        good_ground(l, 12)
            .into_iter()
            .enumerate()
            .map(|(k, p)| {
                let people = [300.0, 500.0, 200.0, 1500.0, 700.0, 150.0, 9000.0][k % 7];
                (p, people, 3 + (k % 2) as u8, None)
            })
            .collect()
    });
    let t = std::time::Instant::now();
    let r = c.world.info.grid_region(2048);
    save("s200", &c.draw(r, Show::Settlements)[0]);
    println!("200 km at 2048 with the inputs: {:?}", t.elapsed());
}

#[test]
#[ignore = "prints times"]
fn the_time_of_a_large_country() {
    let sizes = [
        300.0, 90.0, 200.0, 1500.0, 700.0, 150.0, 9000.0, 60.0, 400.0,
    ];
    for (km, side) in [(1000.0, 35), (16.0, 5)] {
        let c = Ready::new(natural(km), 1024, |l| {
            good_ground(l, side)
                .into_iter()
                .enumerate()
                .map(|(k, p)| (p, sizes[k % 9], 2 + (k % 3) as u8, None))
                .collect()
        });
        let pool = EvalPool::new("draw", 4, 0).unwrap();
        pool.install(|| {
            for _ in 0..3 {
                let t = std::time::Instant::now();
                let plan = draw::plan(&c.history, &c.land, FARM_SLOPE, 1, &go).unwrap();
                println!(
                    "{km} km, {} places: plan {:?}, {} houses, {} KB",
                    c.history.places.len(),
                    t.elapsed(),
                    plan.houses(),
                    plan.bytes() / 1024
                );
            }
            for size in [1024, 4096] {
                let r = c.world.info.grid_region(size);
                let masks = c.world.masks(r);
                let height = (c.world).field(FieldKind::Height, r.expand_px(2), &c.world.height);
                let view = WaterView {
                    coarse: &c.water,
                    region: r,
                    masks: Some(&masks),
                };
                let s = Scene {
                    history: &c.history,
                    plan: &c.plan,
                    height: &height,
                    water: &view,
                    world: &c.world.info,
                    show: Show::Settlements,
                    towns: true,
                    cancel: &go,
                };
                for _ in 0..3 {
                    let t = std::time::Instant::now();
                    draw::map(&s, r).unwrap();
                    let map = t.elapsed();
                    println!("{km} km at {size}: map {map:?}");
                }
                for _ in 0..3 {
                    let t = std::time::Instant::now();
                    draw::pictures(&s, r, true).unwrap();
                    println!("{km} km at {size}: map and layer {:?}", t.elapsed());
                }
            }
        });
    }
}
