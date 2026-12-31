//! Grounds for the tests of Settlements: hand-made values for the arithmetic, and two natural
//! worlds of 16 km with an estimate of the values of Resource Map.
//!
//! The estimate follows docs/dev/v127/P2.md in short. It is only here so that the simulation could
//! be tested before Resource Map was ready.

#![allow(dead_code)]

use crate::common::worlds::{Kind, TestWorld, good_plain};
use std::sync::Arc;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::hash_unit;
use terrane_pack_resources::geology::{MineralSettings, OrePlace, minerals};
use terrane_pack_resources::land::keys::LandCode;
use terrane_pack_resources::land::{Land, down, drinking_people, reach_m, up};
use terrane_pack_resources::names::{class, key};
use terrane_pack_resources::resource::{Resources, WayView};
use terrane_pack_resources::settle::model::{
    Ground, History, SettleSettings, YearView, simulate_and_watch,
};

/// A land with the values that the simulation reads.
pub struct Site {
    pub land: Land,
    pub resources: Resources,
    pub ways: WayView,
    pub ore: Vec<OrePlace>,
    pub area: Option<Vec<f32>>,
}

impl Site {
    pub fn new(land: Land, resources: Resources) -> Self {
        let zero = vec![0.0; land.len()];
        let ways = WayView {
            value: zero.clone(),
            harbour: zero.clone(),
            pass: zero.clone(),
            boat: zero,
            places: Vec::new(),
        };
        Self {
            land,
            resources,
            ways,
            ore: Vec::new(),
            area: None,
        }
    }

    /// Adds an ore place.
    pub fn with_ore(mut self, x: f64, y: f64, class: u16, large: bool, tonnes: f64) -> Self {
        self.ore.push(OrePlace {
            pos: glam::DVec2::new(x, y),
            class,
            large,
            tonnes,
            appear: 0.0,
        });
        self
    }

    /// Iron without an end beside each site, so that nobody needs trade for tools.
    pub fn with_iron_everywhere(self) -> Self {
        let size = self.land.world.rect.max;
        let at = |n: f64, i: u32| (f64::from(i) + 0.5) * n / 16.0;
        (0..256).fold(self, |s, i| {
            s.with_ore(
                at(size.x, i % 16),
                at(size.y, i / 16),
                class::IRON,
                true,
                1e9,
            )
        })
    }

    pub fn ground(&self) -> Ground<'_> {
        Ground {
            land: &self.land,
            resources: &self.resources,
            ways: &self.ways,
            ore: &self.ore,
            area: self.area.as_deref(),
        }
    }

    pub fn run(&self, s: &SettleSettings, seed: u64) -> History {
        self.watch(s, seed).0
    }

    /// The history, and the numbers of each step.
    pub fn watch(&self, s: &SettleSettings, seed: u64) -> (History, Vec<YearView>) {
        let mut curve = Vec::new();
        let run = simulate_and_watch(&self.ground(), s, seed, &|| Ok(()), &|_| (), &mut |v| {
            curve.push(*v)
        });
        (run.unwrap(), curve)
    }
}

/// The values of one position in a hand-made world. The first values are a good plain.
#[derive(Clone, Copy)]
pub struct Values {
    pub fields: f32,
    pub wild: f32,
    pub fish: f32,
    pub wood: f32,
    pub building_ground: f32,
    pub drink: f32,
    /// The five needs within reach.
    pub needs: [f32; 5],
}

pub const GOOD: Values = Values {
    fields: 0.7,
    wild: 1.0,
    fish: 0.0,
    wood: 0.6,
    building_ground: 1.0,
    drink: 1000.0,
    needs: [0.8, 0.5, 0.9, 0.9, 1.0],
};

/// Values by position; 0 on water.
pub fn hand_made(land: Land, f: impl Fn(f64, f64) -> Values) -> Site {
    let v: Vec<Option<Values>> = (0..land.len())
        .map(|i| {
            let p = land.center(i);
            land.land[i].then(|| f(p.x, p.y))
        })
        .collect();
    let map = |f: &dyn Fn(&Values) -> f32| -> Vec<f32> {
        v.iter().map(|v| v.as_ref().map_or(0.0, f)).collect()
    };
    let zero = vec![0.0; land.len()];
    let resources = Resources {
        water: map(&|v| v.needs[0]),
        food: map(&|v| v.needs[1]),
        firewood: map(&|v| v.needs[2]),
        wood_reach: map(&|v| v.needs[2]),
        building: map(&|v| v.needs[3]),
        land_value: map(&|v| v.needs[4]),
        metals: zero.clone(),
        ways: zero.clone(),
        total: zero.clone(),
        people: zero.clone(),
        fields: map(&|v| v.fields),
        wild: map(&|v| v.wild),
        fish: map(&|v| v.fish),
        wood: map(&|v| v.wood),
        building_ground: map(&|v| v.building_ground),
        drink: map(&|v| v.drink),
        peat: zero,
        cold: vec![1.0; land.len()],
        ..Resources::default()
    };
    Site::new(land, resources)
}

/// Smooth noise of several sizes, about -1 to 1.
fn noise(seed: u64, x: f64, y: f64, size: f64) -> f64 {
    let (mut sum, mut height, mut size) = (0.0, 0.5, size);
    for round in 0..6 {
        let (u, v) = (x / size, y / size);
        let (iu, iv) = (u.floor(), v.floor());
        let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
        let (tu, tv) = (smooth(u - iu), smooth(v - iv));
        let at = |dx: i64, dy: i64| {
            2.0 * f64::from(hash_unit(seed, 77, iu as i64 + dx, iv as i64 + dy, round)) - 1.0
        };
        let row = |dy| at(0, dy) + (at(1, dy) - at(0, dy)) * tu;
        sum += height * (row(0) + (row(1) - row(0)) * tv);
        height *= 0.5;
        size *= 0.5;
    }
    sum
}

/// Sea with bays in the west, a plain with wide valleys, hills, and mountains of about 1500 m in
/// the east. Wet and mild.
pub fn natural(seed: u64) -> TestWorld {
    let mut w = good_plain().bare().climate(900.0, 11.0);
    w.name = "wet";
    w.height = Arc::new(move |x, y| {
        let far = x / 16_000.0 + 0.10 * noise(seed, x, y, 6000.0);
        let mountain = up(far, 0.55, 1.0);
        let rough = 25.0 + 900.0 * mountain;
        // 0 in the middle of a valley, 1 between two valleys
        let bend = y + 3000.0 * noise(seed ^ 5, x, y, 7000.0);
        let side = 2.0 * ((bend / 6000.0).rem_euclid(1.0) - 0.5).abs();
        let bays = 40.0 * (side - 0.5) * down((far - 0.16).abs(), 0.05, 0.35);
        let plain = 260.0 * (far - 0.16) + bays;
        plain + 1100.0 * mountain * mountain + rough * (0.45 + noise(seed ^ 9, x, y, 3500.0)) * 0.5
    });
    w
}

/// The same land in a dry climate.
pub fn natural_dry(seed: u64) -> TestWorld {
    TestWorld {
        name: "dry",
        ..natural(seed).climate(330.0, 17.0)
    }
}

/// The mean of `v` in the circle of `radius` metres around each cell of the map.
fn circle(land: &Land, v: &[f32], radius: f64) -> Vec<f32> {
    let (w, h) = (land.region.w as i64, land.region.h as i64);
    let mut sums = Vec::with_capacity(((w + 1) * h) as usize);
    for y in 0..h {
        let mut sum = 0.0f64;
        sums.push(sum);
        for x in 0..w {
            sum += f64::from(v[(y * w + x) as usize]);
            sums.push(sum);
        }
    }
    let r = (radius / land.px).max(0.5);
    let rows = r.floor() as i64;
    let mut out = Vec::with_capacity(v.len());
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut n) = (0.0, 0i64);
            for row in (y - rows).max(0)..=(y + rows).min(h - 1) {
                let dy = (row - y) as f64;
                let half = (r * r - dy * dy).max(0.0).sqrt().floor() as i64;
                let (a, b) = ((x - half).max(0), (x + half + 1).min(w));
                sum += sums[(row * (w + 1) + b) as usize] - sums[(row * (w + 1) + a) as usize];
                n += b - a;
            }
            out.push((sum / n as f64) as f32);
        }
    }
    out
}

/// Metres to the nearest cell that is set.
pub fn distance(land: &Land, set: &[bool], most: f64) -> Vec<f32> {
    let v: Vec<f32> = set.iter().map(|s| f32::from(*s)).collect();
    let f = Field::from_vec(FieldKind::Mask, land.region, 1, &v).unwrap();
    let d = edt_banded(&f, land.region, 0.5, most).unwrap();
    d.data().to_vec()
}

/// The ore of Mineral Deposits for a seed.
pub fn ore_of(land: &Land, seed: u64) -> Vec<OrePlace> {
    let all = minerals(land, &MineralSettings::default(), None, seed, &|| Ok(()));
    all.unwrap().places
}

/// The values of Resource Map, in short, with the ore of Mineral Deposits.
pub fn estimate(land: Land) -> Site {
    Site {
        ore: ore_of(&land, 0),
        ..values(land)
    }
}

fn values(land: Land) -> Site {
    let n = land.len();
    let reach = reach_m(0.0, land.side, land.px);
    let k = reach / 2000.0;
    let at = |v: &[f32], i: usize| f64::from(v[i]);
    let map = |f: &dyn Fn(usize) -> f64| -> Vec<f32> {
        (0..n)
            .map(|i| if land.land[i] { f(i) as f32 } else { 0.0 })
            .collect()
    };
    // water
    let c = 1500.0 * k;
    let near = |least: f64| -> Vec<bool> {
        (0..n)
            .map(|i| {
                (land.lake[i] && !land.salt_lake[i])
                    || (land.stream[i] && drinking_people(at(&land.discharge, i)) > least)
            })
            .collect()
    };
    let to_river = distance(&land, &near(200.0), 2.0 * c);
    let to_large = distance(&land, &near(5000.0), 2.0 * c);
    let river = map(&|i| down(at(&to_river, i), 0.15 * c, c));
    let well = map(&|i| {
        let a = at(&land.aridity, i);
        let d = if a < 0.65 {
            2.0 - up(a, 0.3, 0.65)
        } else {
            1.0 - 0.3 * up(a, 0.65, 1.0)
        };
        let dry = if a < 0.2 { 0.0 } else { 1.0 };
        dry * down(1.0 + 0.4 * at(&land.above_water, i) * d, 5.0, 20.0) * 0.8
    });
    let river_people = {
        let v: Vec<f32> = (0..n)
            .map(|i| {
                if land.lake[i] && !land.salt_lake[i] {
                    20_000.0
                } else if land.stream[i] {
                    drinking_people(at(&land.discharge, i)).min(9e5) as f32
                } else {
                    0.0
                }
            })
            .collect();
        largest_near(&land, &v, c)
    };
    let water = map(&|i| at(&river, i).max(0.7 * at(&well, i)));
    let drink = map(&|i| (0.2 * at(&river_people, i) * at(&river, i)).max(1000.0 * at(&well, i)));
    // food
    let warm = |i: usize| {
        let t = at(&land.temp, i);
        up(t, 2.0, 8.0) * (1.0 - 0.5 * up(t, 28.0, 34.0))
    };
    let fields = map(&|i| {
        let deg = at(&land.slope_deg, i);
        let percent = 100.0 * fmath::tan64(deg.to_radians());
        let q = k.max(0.3);
        let watered = 0.9
            * down(at(&to_large, i), 400.0 * q, 1000.0 * q)
            * down(at(&land.above_water, i), 6.0, 15.0);
        let rain = up(at(&land.aridity, i), 0.2, 0.65).max(watered);
        down(percent, 5.0, 25.0)
            * down(deg, 5.0, 30.0)
            * warm(i)
            * rain
            * up(at(&land.h, i), 1.5, 4.0)
    });
    let wild = map(&|i| {
        down(at(&land.slope_deg, i), 20.0, 35.0) * up(at(&land.aridity, i), 0.1, 0.4) * warm(i)
    });
    let shore: Vec<f32> = land.sea.iter().map(|s| f32::from(*s)).collect();
    let shore = circle(&land, &shore, 1000.0 * k);
    let fish = map(&|i| if at(&shore, i) > 0.02 { 4.0 } else { 0.0 });
    let (fields_near, wild_near) = (circle(&land, &fields, reach), circle(&land, &wild, reach));
    let food = map(&|i| {
        let people = 90.0 * at(&fields_near, i) + 10.0 * at(&wild_near, i) + at(&fish, i);
        (people / 60.0).min(1.0)
    });
    // wood
    let grows = |i: usize| up(at(&land.aridity, i), 0.3, 0.8) * up(at(&land.temp, i), 0.0, 8.0);
    let wood = map(&|i| 0.6 * grows(i));
    let need = |i: usize| (1.0 + 0.1 * (10.0 - at(&land.temp, i))).clamp(0.5, 2.5);
    let new_wood = map(&|i| {
        300.0 * at(&wood, i) * (1.0 - 0.8 * up(at(&fields, i), 0.3, 0.8)) / need(i)
            + 10.0 * at(&wild, i)
    });
    let new_wood = circle(&land, &new_wood, reach);
    let wood_reach = map(&|i| (at(&new_wood, i) / 100.0).min(1.0));
    // ground for houses, and what they are made of
    let ground = map(&|i| {
        let flood = if land.reaches_water[i] {
            up(at(&land.above_water, i), 1.0, 4.0).max(0.15)
        } else {
            1.0
        };
        down(at(&land.slope_deg, i), 5.0, 15.0) * flood * up(at(&land.h, i), 2.0, 5.0)
    });
    let ground_near = circle(&land, &ground, 250.0 * k.max(0.3));
    let timber = circle(&land, &wood, reach / 2.0);
    Site::new(
        land.clone(),
        Resources {
            food,
            firewood: wood_reach.clone(),
            wood_reach,
            building: map(&|i| 1.0 - (1.0 - 0.75 * up(at(&timber, i), 0.02, 0.3)) * 0.7),
            land_value: map(&|i| {
                (1.25 * at(&ground_near, i)).min(1.0) * (3.0 * at(&ground, i)).min(1.0)
            }),
            metals: vec![0.0; n],
            ways: vec![0.0; n],
            total: vec![0.0; n],
            people: vec![0.0; n],
            peat: vec![0.0; n],
            cold: map(&need),
            building_ground: ground,
            water,
            fields,
            wild,
            fish,
            wood,
            drink,
            ..Resources::default()
        },
    )
}

/// The largest value within about `radius` metres.
fn largest_near(land: &Land, v: &[f32], radius: f64) -> Vec<f32> {
    let (w, h) = (land.region.w as usize, land.region.h as usize);
    let r = (radius / land.px) as usize;
    let mut rows = vec![0.0f32; v.len()];
    for y in 0..h {
        for x in 0..w {
            let line = &v[y * w + x.saturating_sub(r)..y * w + (x + r + 1).min(w)];
            rows[y * w + x] = line.iter().copied().fold(0.0, f32::max);
        }
    }
    (0..v.len())
        .map(|i| {
            let (x, y) = (i % w, i / w);
            (y.saturating_sub(r)..(y + r + 1).min(h))
                .map(|y| rows[y * w + x])
                .fold(0.0, f32::max)
        })
        .collect()
}

/// The water of a world without any.
pub fn dry_land(w: TestWorld) -> TestWorld {
    TestWorld {
        water: Some(Arc::new(|_, _, _| Kind::Dry)),
        ..w
    }
}

/// The mask keys that Resource Map gives for these values.
pub fn keys_of(site: &Site) -> Vec<(&'static str, Vec<f32>)> {
    let r = &site.resources;
    let coded = [
        (LandCode::Fields, &r.fields),
        (LandCode::Wild, &r.wild),
        (LandCode::Fish, &r.fish),
        (LandCode::Wood, &r.wood),
        (LandCode::BuildingGround, &r.building_ground),
        (LandCode::WoodReach, &r.wood_reach),
        (LandCode::DrinkingPeople, &r.drink),
        (LandCode::Peat, &r.peat),
        (LandCode::Cold, &r.cold),
    ]
    .map(|(code, v)| (code.key(), v.iter().map(|v| code.encode(*v)).collect()));
    let plain = [
        (key::RESOURCE_WATER, &r.water),
        (key::RESOURCE_FOOD, &r.food),
        (key::RESOURCE_FIREWOOD_AND_COAL, &r.firewood),
        (key::RESOURCE_BUILDING_MATERIAL, &r.building),
        (key::RESOURCE_LAND, &r.land_value),
        (key::RESOURCE_METALS_AND_SALT, &r.metals),
        (key::RESOURCE_NATURAL_WAYS, &r.ways),
        (key::RESOURCE_TOTAL, &r.total),
    ]
    .map(|(k, v)| (k, v.clone()));
    coded.into_iter().chain(plain).collect()
}
