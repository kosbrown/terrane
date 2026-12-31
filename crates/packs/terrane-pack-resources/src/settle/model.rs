//! The history of the settlements. Filled by package P3 (docs/dev/v127/P3.md); until then nobody
//! lives on the map. The public fields of [`History`] keep their names: `draw` reads them.

use crate::geology::OrePlace;
use crate::land::{Cancel, Land, WorkGrid};
use crate::resource::{Resources, WayView};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::params::Params;
use terrane_core::paths::PathSet;

/// What people know. The numbers are those of the column `level`.
pub const LEVEL_FIRST_FARMERS: u8 = 2;
pub const LEVEL_BRONZE: u8 = 3;
pub const LEVEL_IRON: u8 = 4;

/// Needs in the order of [`Place::scarce`] and [`History::need`].
pub const NEED_WATER: u8 = 0;
pub const NEED_FOOD: u8 = 1;
pub const NEED_WOOD: u8 = 2;
pub const NEED_BUILDING: u8 = 3;
pub const NEED_LAND: u8 = 4;
/// [`History::need`] of a cell without land.
pub const NEED_NONE: u8 = 255;
/// [`History::owner`] of a cell without an owner.
pub const NO_OWNER: u16 = u16::MAX;

/// The settings of the simulation. `Default` = the first values of the node.
#[derive(Clone, Debug, PartialEq)]
pub struct SettleSettings {
    pub years: f64,
    /// 0 = from the size of the land.
    pub first_places: u32,
    pub growth: f64,
    /// m; 0 = from the size of the world.
    pub distance: f64,
    /// 2 to 4.
    pub start_level: u8,
    pub trade: bool,
    pub outside: f64,
    pub drawn_places: PathSet,
    /// The next four are no settings of the node in 1.2.7; tests may change them.
    pub max_places: usize,
    pub bad_years: f64,
    pub wood_use: f64,
    pub highest_level: u8,
}

impl Default for SettleSettings {
    fn default() -> Self {
        Self {
            years: 400.0,
            first_places: 0,
            growth: 1.0,
            distance: 0.0,
            start_level: LEVEL_FIRST_FARMERS,
            trade: true,
            outside: 0.3,
            drawn_places: PathSet::default(),
            max_places: 2000,
            bad_years: 0.5,
            wood_use: 1.0,
            highest_level: LEVEL_IRON,
        }
    }
}

impl SettleSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            years: p.float("years")?,
            first_places: p.int("first_places")?.clamp(0, 50) as u32,
            growth: p.float("growth")?,
            distance: p.float("distance")?,
            start_level: match p.choice("start_level")? {
                "bronze" => LEVEL_BRONZE,
                "iron" => LEVEL_IRON,
                _ => LEVEL_FIRST_FARMERS,
            },
            trade: p.bool("trade")?,
            outside: p.float("outside")?,
            drawn_places: p.paths("drawn_places")?.clone(),
            ..Self::default()
        })
    }
}

/// What the simulation reads. The maps are on S; [`WorkGrid`] averages them.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    pub land: &'a Land,
    /// The values after `LandCode::encode` and `decode`.
    pub resources: &'a Resources,
    pub ways: &'a WayView,
    /// Classes 104 to 108.
    pub ore: &'a [OrePlace],
    /// Input Area: 0 = nobody lives here.
    pub area: Option<&'a [f32]>,
}

/// One place, also a ruin.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub pos: DVec2,
    pub founded: f32,
    pub ended: Option<f32>,
    /// The place that the first people came from.
    pub mother: Option<u32>,
    /// People in the place itself.
    pub people: f64,
    /// People in the country around it that the place stands for.
    pub around: f64,
    /// 2 to 4.
    pub level: u8,
    /// The need that sets the limit: 0 water, 1 food, 2 wood, 3 building material, 4 land.
    pub scarce: u8,
    /// Built ground in hectares.
    pub built_ha: f64,
    /// Direction of the main street.
    pub yaw_deg: f32,
    pub drawn: bool,
}

/// Two places that trade.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub a: u32,
    pub b: u32,
    pub first_year: f32,
    /// 0 to 1.
    pub trade: f32,
    pub by_boat: bool,
    /// The walk between them, in metres of flat ground.
    pub cost_m: f64,
}

/// An ore place that people know.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mine {
    pub pos: DVec2,
    pub class: u16,
    pub active: bool,
    pub empty: bool,
}

/// Numbers for the statistics of the node.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub people_total: f64,
    pub largest: f64,
    pub towns: u32,
    pub ruins: u32,
    pub steps: u32,
}

/// The map in one year. The maps have one value for each block of `grid`.
#[derive(Clone, Debug, PartialEq)]
pub struct History {
    pub grid: WorkGrid,
    pub year: f32,
    /// In the order in which they began.
    pub places: Vec<Place>,
    /// The scarcest need of each cell, [`NEED_NONE`] = water.
    pub need: Vec<u8>,
    pub links: Vec<Link>,
    pub mines: Vec<Mine>,
    /// The place that uses the cell, [`NO_OWNER`] = none.
    pub owner: Vec<u16>,
    /// The walk to the owner in metres of flat ground.
    pub walk_m: Vec<f32>,
    /// Share of the cell in use as fields.
    pub field_share: Vec<f32>,
    /// Share of the forest that is still there; 1 where no wood was cut, also where no forest can
    /// grow.
    pub forest_left: Vec<f32>,
    pub stats: Stats,
}

impl History {
    /// A map without people.
    pub fn empty(grid: WorkGrid, year: f32) -> Self {
        let n = grid.len();
        Self {
            grid,
            year,
            places: Vec::new(),
            need: vec![NEED_NONE; n],
            links: Vec::new(),
            mines: Vec::new(),
            owner: vec![NO_OWNER; n],
            walk_m: vec![0.0; n],
            field_share: vec![0.0; n],
            forest_left: vec![1.0; n],
            stats: Stats::default(),
        }
    }

    pub fn bytes(&self) -> u64 {
        let maps = self.grid.len() * (1 + 2 + 3 * 4);
        let lists = self.places.len() * size_of::<Place>()
            + self.links.len() * size_of::<Link>()
            + self.mines.len() * size_of::<Mine>();
        (maps + lists) as u64
    }
}

/// Runs the history from year 0 to `s.years`. `progress` gets 0 to 1.
pub fn simulate(
    g: &Ground,
    s: &SettleSettings,
    _seed: u64,
    cancel: Cancel,
    progress: &dyn Fn(f32),
) -> Result<History, NodeError> {
    cancel()?;
    progress(1.0);
    Ok(History::empty(WorkGrid::new(g.land.region), s.years as f32))
}
