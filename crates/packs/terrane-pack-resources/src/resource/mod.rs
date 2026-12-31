//! The seven resources, the total and the people of Resource Map. Filled by package P2
//! (docs/dev/v127/P2.md); until then all values are 0.
//!
//! Settlements calls [`resources`] with the first settings when Resource Map is not connected.

use crate::geology::{Minerals, OrePlace, ROCK_SOIL, ROCK_WELLS};
use crate::land::{Cancel, Land};
use crate::ways::{WayPlace, Ways};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::params::Params;

/// The settings of Resource Map. `Default` = the first values of the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResourceSettings {
    /// Values = At the place (off: Within reach).
    pub at_place: bool,
    /// m; 0 = from the size of the world.
    pub reach: f64,
    /// Percent.
    pub farm_slope: f64,
    /// Degrees.
    pub building_slope: f64,
    /// m.
    pub height_above_water: f64,
    /// For each km2.
    pub people_on_best_fields: f64,
}

impl Default for ResourceSettings {
    fn default() -> Self {
        Self {
            at_place: false,
            reach: 0.0,
            farm_slope: 25.0,
            building_slope: 15.0,
            height_above_water: 4.0,
            people_on_best_fields: 90.0,
        }
    }
}

impl ResourceSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            at_place: p.choice("values")? == "place",
            reach: p.float("reach")?,
            farm_slope: p.float("farm_slope")?,
            building_slope: p.float("building_slope")?,
            height_above_water: p.float("height_above_water")?,
            people_on_best_fields: p.float("people_on_best_fields")?,
        })
    }
}

/// Rock and ore for Resource Map, from the mask keys and a wire or from [`Minerals`]. The maps
/// are on S.
#[derive(Clone, Debug, Default)]
pub struct MineralView {
    /// How well the rock gives well water, 0 to 1.
    pub wells: Vec<f32>,
    /// Soil factor of the rock, 0 to 1.2.
    pub soil: Vec<f32>,
    pub clay: Vec<f32>,
    pub stone: Vec<f32>,
    pub peat: Vec<f32>,
    /// Salt from the sea on a dry coast (also from `user.deposit.salt`).
    pub salt: Vec<f32>,
    pub places: Vec<OrePlace>,
}

impl From<Minerals> for MineralView {
    fn from(m: Minerals) -> Self {
        let factor = |table: &[f32; 7]| {
            m.rock
                .iter()
                .map(|&r| table[usize::from(r.min(6))])
                .collect()
        };
        Self {
            wells: factor(&ROCK_WELLS),
            soil: factor(&ROCK_SOIL),
            clay: m.clay,
            stone: m.stone,
            peat: m.peat,
            salt: m.sea_salt,
            places: m.places,
        }
    }
}

/// The ways for Resource Map, from a wire, from the mask keys or from [`Ways`]. The maps are on S.
#[derive(Clone, Debug, Default)]
pub struct WayView {
    pub value: Vec<f32>,
    pub harbour: Vec<f32>,
    pub pass: Vec<f32>,
    pub boat: Vec<f32>,
    pub places: Vec<WayPlace>,
}

impl From<Ways> for WayView {
    fn from(w: Ways) -> Self {
        Self {
            value: w.value,
            harbour: w.harbour,
            pass: w.pass,
            boat: w.boat,
            places: w.places,
        }
    }
}

/// The resources of a world. The maps are on S and hold 0 to 1, if no unit is named. The values
/// for `user.land.*` have the units of `land::keys::LandCode`.
#[derive(Clone, Debug, Default)]
pub struct Resources {
    pub water: Vec<f32>,
    pub food: Vec<f32>,
    /// Firewood and Coal.
    pub firewood: Vec<f32>,
    /// Building Material.
    pub building: Vec<f32>,
    pub land_value: Vec<f32>,
    /// Metals and Salt.
    pub metals: Vec<f32>,
    pub ways: Vec<f32>,
    pub total: Vec<f32>,
    /// A number of people.
    pub people: Vec<f32>,
    pub fields: Vec<f32>,
    pub wild: Vec<f32>,
    /// People for each km2, 0 to 20.
    pub fish: Vec<f32>,
    pub wood: Vec<f32>,
    pub wood_reach: Vec<f32>,
    pub building_ground: Vec<f32>,
    /// A number of people.
    pub drink: Vec<f32>,
    pub peat: Vec<f32>,
    /// The wood need of one person, 0.5 to 2.5.
    pub cold: Vec<f32>,
    pub springs: Vec<DVec2>,
}

pub fn resources(
    land: &Land,
    _s: &ResourceSettings,
    _m: &MineralView,
    _w: &WayView,
    cancel: Cancel,
) -> Result<Resources, NodeError> {
    cancel()?;
    let zero = || vec![0.0; land.len()];
    Ok(Resources {
        water: zero(),
        food: zero(),
        firewood: zero(),
        building: zero(),
        land_value: zero(),
        metals: zero(),
        ways: zero(),
        total: zero(),
        people: zero(),
        fields: zero(),
        wild: zero(),
        fish: zero(),
        wood: zero(),
        wood_reach: zero(),
        building_ground: zero(),
        drink: zero(),
        peat: zero(),
        cold: vec![0.5; land.len()],
        springs: Vec::new(),
    })
}
