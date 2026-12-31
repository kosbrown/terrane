//! Rock kinds and ore places of Mineral Deposits (docs/dev/v127/P1.md).
//!
//! | Module | What |
//! |---|---|
//! | [`numbers`] | every number, with its source and how far to trust it |
//! | [`rocks`] | rock kinds from relief and patches; ore provinces, coal fields, salt basins |
//! | [`ore`] | the draw of the places |
//! | `ground` | clay, stone, peat and the salt of the sea |
//!
//! Resource Map and Settlements call [`minerals`] with the first settings and seed 0 when Mineral
//! Deposits is not connected.

mod ground;
pub mod numbers;
pub mod ore;
pub mod rocks;

use crate::land::{Cancel, Land};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::params::Params;

/// One place with ore, coal or salt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrePlace {
    pub pos: DVec2,
    /// 104 to 108 (`names::class`).
    pub class: u16,
    pub large: bool,
    /// Metal in the ground; -1 = not known.
    pub tonnes: f64,
    /// The Ore amount from which this place exists.
    pub appear: f64,
}

/// The settings of Mineral Deposits. `Default` = the first values of the node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MineralSettings {
    pub ore_amount: f64,
    pub follow_terrain: f64,
    /// m; 0 = the mean size on real maps.
    pub patch_size: f64,
    pub clay: f64,
    pub stone: f64,
    pub peat: f64,
}

impl Default for MineralSettings {
    fn default() -> Self {
        Self {
            ore_amount: 1.0,
            follow_terrain: 1.0,
            patch_size: 0.0,
            clay: 1.0,
            stone: 1.0,
            peat: 1.0,
        }
    }
}

impl MineralSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            ore_amount: p.float("ore_amount")?,
            follow_terrain: p.float("follow_terrain")?,
            patch_size: p.float("patch_size")?,
            clay: p.float("clay_amount")?,
            stone: p.float("stone_amount")?,
            peat: p.float("peat_amount")?,
        })
    }
}

/// What the map has not, for the notices and the statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Missing {
    /// The Ore amount at which the first place of coal, copper, tin, iron and salt comes; `None`
    /// when the map has one, or has none even at Ore amount 1000.
    pub next: [Option<f64>; 5],
    /// The Ore amount that was used when the limit of places was reached.
    pub limited_to: Option<f64>,
}

/// The rocks and the ore of a world. The maps are on the grid S.
#[derive(Clone, Debug, Default)]
pub struct Minerals {
    /// 0 water, 1 to 6 (`names::rock`).
    pub rock: Vec<u8>,
    pub clay: Vec<f32>,
    pub stone: Vec<f32>,
    pub peat: Vec<f32>,
    /// Salt from the sea on a dry, flat coast, at most 0.5.
    pub sea_salt: Vec<f32>,
    pub places: Vec<OrePlace>,
    pub missing: Missing,
}

/// `user.rock.wells` of each rock kind: how well it gives well water.
pub const ROCK_WELLS: [f32; 7] = [0.0, 0.4, 0.4, 0.6, 0.8, 0.8, 1.0];
/// Soil factor of each rock kind. The key `user.rock.soil` holds it divided by [`SOIL_MAX`].
pub const ROCK_SOIL: [f32; 7] = [0.0, 0.7, 0.9, 1.2, 0.9, 1.0, 1.2];
pub const SOIL_MAX: f32 = 1.2;

/// The rocks and the ore of `land`. `area` (0 to 1 on S) says where ore may be.
pub fn minerals(
    land: &Land,
    s: &MineralSettings,
    area: Option<&[f32]>,
    seed: u64,
    cancel: Cancel,
) -> Result<Minerals, NodeError> {
    let rocks = rocks::Rocks::new(land, s, area, seed, cancel)?;
    let mut m = Minerals {
        rock: rocks.grid(cancel)?,
        ..Minerals::default()
    };
    ground::fill(&mut m, land, s, seed, cancel)?;
    (m.places, m.missing) = ore::draw(&rocks, land, area, s.ore_amount, seed, cancel)?;
    Ok(m)
}
