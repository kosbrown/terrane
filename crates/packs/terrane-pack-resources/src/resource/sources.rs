//! Where rock, ore and ways come from: a wire, a mask key, or our own calculation.
//!
//! | Value | First | Second | Third |
//! |---|---|---|---|
//! | Rock, clay, stone, peat, salt | keys `user.rock.*`, `user.deposit.*` | [`minerals`], first settings, seed 0 | |
//! | Ore places | wire Mineral Places | the spots of the keys | [`minerals`] |
//! | Value of the ways | wire Natural Ways | key `user.way.value` | [`ways`], first settings |
//! | Harbours, passes, boat rivers | keys `user.way.*` | [`ways`] | |

use super::places::{join, ore_places, ore_points, way_points};
use super::{MineralView, WayView};
use crate::geology::{MineralSettings, SOIL_MAX, minerals};
use crate::land::{Cancel, Land, key_on, mask_on, places_from_keys};
use crate::names::key;
use crate::ways::{WaySettings, ways};
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::maskset::MaskSet;
use terrane_core::points::PointSet;

/// The wires of Resource Map that carry rock, ore and ways.
#[derive(Clone, Copy, Default)]
pub struct Wires<'a> {
    pub masks: Option<&'a MaskSet>,
    pub mineral_places: Option<&'a PointSet>,
    pub harbours_and_passes: Option<&'a PointSet>,
    pub natural_ways: Option<&'a Field>,
}

/// What the wires give.
pub struct Sources {
    pub minerals: MineralView,
    pub ways: WayView,
    /// Ore, harbours and passes as they came in, or the calculated ones.
    pub places: PointSet,
    /// Ore places came in, but not their rock (notice N19).
    pub ore_without_rock: bool,
}

const DEPOSITS: [&str; 8] = [
    key::DEPOSIT_CLAY,
    key::DEPOSIT_STONE,
    key::DEPOSIT_PEAT,
    key::DEPOSIT_COAL,
    key::DEPOSIT_COPPER,
    key::DEPOSIT_TIN,
    key::DEPOSIT_IRON,
    key::DEPOSIT_SALT,
];

impl Sources {
    /// `seed` is the seed of a Mineral Deposits node with the setting Seed 0.
    pub fn read(land: &Land, w: &Wires, seed: u64, cancel: Cancel) -> Result<Self, NodeError> {
        let (minerals, ore, ore_without_rock) = rock_and_ore(land, w, seed, cancel)?;
        let (ways, way_set) = way_view(land, w, cancel)?;
        Ok(Self {
            minerals,
            ways,
            places: join(&[&ore, &way_set]),
            ore_without_rock,
        })
    }
}

fn rock_and_ore(
    land: &Land,
    w: &Wires,
    seed: u64,
    cancel: Cancel,
) -> Result<(MineralView, PointSet, bool), NodeError> {
    let get = |k: &str| key_on(w.masks, k, land.region);
    let has = |k: &str| w.masks.is_some_and(|m| m.get(k).is_some());
    let rock = has(key::ROCK_WELLS) && has(key::ROCK_SOIL);
    let zero = || vec![0.0; land.len()];
    let mut view = if rock {
        let soil = get(key::ROCK_SOIL).unwrap_or_else(zero);
        MineralView {
            wells: get(key::ROCK_WELLS).unwrap_or_else(zero),
            soil: soil.into_iter().map(|v| v * SOIL_MAX).collect(),
            clay: get(key::DEPOSIT_CLAY).unwrap_or_else(zero),
            stone: get(key::DEPOSIT_STONE).unwrap_or_else(zero),
            peat: get(key::DEPOSIT_PEAT).unwrap_or_else(zero),
            salt: get(key::DEPOSIT_SALT).unwrap_or_else(zero),
            places: w
                .masks
                .map(|m| places_from_keys(m, land))
                .unwrap_or_default(),
        }
    } else {
        let mut v: MineralView =
            minerals(land, &MineralSettings::default(), None, seed, cancel)?.into();
        // the same bits as through the key, which holds the factor divided by its maximum
        for s in &mut v.soil {
            *s = (*s / SOIL_MAX) * SOIL_MAX;
        }
        if DEPOSITS.iter().any(|k| has(k)) {
            v.places = w
                .masks
                .map(|m| places_from_keys(m, land))
                .unwrap_or_default();
        }
        v
    };
    cancel()?;
    let points = match w.mineral_places {
        Some(p) => {
            view.places = ore_places(p);
            p.clone()
        }
        None => ore_points(&view.places, land),
    };
    Ok((view, points, w.mineral_places.is_some() && !rock))
}

fn way_view(land: &Land, w: &Wires, cancel: Cancel) -> Result<(WayView, PointSet), NodeError> {
    let get = |k: &str| key_on(w.masks, k, land.region);
    let value = w
        .natural_ways
        .map(|f| mask_on(f, land.region))
        .or_else(|| get(key::WAY_VALUE));
    let maps = (
        get(key::WAY_HARBOURS),
        get(key::WAY_PASSES),
        get(key::WAY_BOAT_RIVERS),
    );
    let view = match (value, maps) {
        (Some(value), (Some(harbour), Some(pass), Some(boat))) => WayView {
            value,
            harbour,
            pass,
            boat,
            places: Vec::new(),
        },
        (value, (harbour, pass, boat)) => {
            let own: WayView = ways(land, &WaySettings::default(), cancel)?.into();
            WayView {
                value: value.unwrap_or(own.value),
                harbour: harbour.unwrap_or(own.harbour),
                pass: pass.unwrap_or(own.pass),
                boat: boat.unwrap_or(own.boat),
                places: own.places,
            }
        }
    };
    let points = match w.harbours_and_passes {
        Some(p) => p.clone(),
        None => way_points(&view.places, land),
    };
    Ok((view, points))
}
