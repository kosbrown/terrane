//! Grounds for the tests of Settlements: hand-made values for the arithmetic, and two natural
//! worlds of 16 km with the values of Resource Map.

#![allow(dead_code)]

use crate::common::worlds::{Kind, TestWorld, good_plain};
use glam::DVec2;
use std::sync::Arc;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::hash::hash_unit;
use terrane_core::region::DRect;
use terrane_pack_resources::geology::{MineralSettings, OrePlace, minerals};
use terrane_pack_resources::land::keys::LandCode;
use terrane_pack_resources::land::{Land, down, up};
use terrane_pack_resources::names::{class, key};
use terrane_pack_resources::resource::{ResourceSettings, Resources, WayView, resources};
use terrane_pack_resources::settle::model::{
    Ground, History, SettleSettings, YearView, simulate_and_watch,
};
use terrane_pack_resources::ways::{WaySettings, ways};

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

/// The same land, `km` wide: all shapes are wider, the heights stay.
pub fn natural_km(seed: u64, km: f64) -> TestWorld {
    let mut w = natural(seed);
    let (small, scale) = (w.height.clone(), 16.0 / km);
    w.height = Arc::new(move |x, y| small(x * scale, y * scale));
    w.info.rect = DRect::new(DVec2::ZERO, DVec2::splat(km * 1000.0));
    w
}

/// The same land in a dry climate.
pub fn natural_dry(seed: u64) -> TestWorld {
    TestWorld {
        name: "dry",
        ..natural(seed).climate(330.0, 17.0)
    }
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

/// The values of Resource Map with its first settings, and the ore of Mineral Deposits.
pub fn valued(land: Land) -> Site {
    let go = || Ok(());
    let m = minerals(&land, &MineralSettings::default(), None, 0, &go).unwrap();
    let ore = m.places.clone();
    let mut ways: WayView = ways(&land, &WaySettings::default(), &go).unwrap().into();
    let r = resources(&land, &ResourceSettings::default(), &m.into(), &ways, &go).unwrap();
    // as the keys of Resource Map give it
    ways.value.clone_from(&r.ways);
    Site {
        ore,
        ways,
        ..Site::new(land, r)
    }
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
        (key::WAY_HARBOURS, &site.ways.harbour),
        (key::WAY_PASSES, &site.ways.pass),
        (key::WAY_BOAT_RIVERS, &site.ways.boat),
    ]
    .map(|(k, v)| (k, v.clone()));
    coded.into_iter().chain(plain).collect()
}
