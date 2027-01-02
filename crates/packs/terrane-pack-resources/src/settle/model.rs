//! The history of the settlements: villages begin, grow, use up their ground and end, in steps
//! of ten years. The public fields of [`History`] keep their names: `draw` reads them.

use super::numbers::{STEP_YEARS, built_ha};
use super::own::{self, OwnPlace};
use super::step::{Sim, Town};
use super::walk::metres_of;
use crate::geology::OrePlace;
use crate::land::{Cancel, Land, WorkGrid};
use crate::names::class;
use crate::resource::{Resources, WayView};
use glam::DVec2;
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;
use terrane_core::params::Params;

/// What people know. The numbers are those of the column `level`.
pub const LEVEL_GATHERERS: u8 = 1;
pub const LEVEL_FIRST_FARMERS: u8 = 2;
pub const LEVEL_BRONZE: u8 = 3;
pub const LEVEL_IRON: u8 = 4;
pub const LEVEL_MACHINES: u8 = 5;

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
    /// 1 to 5.
    pub start_level: u8,
    pub trade: bool,
    pub outside: f64,
    /// The setting My places.
    pub my_places: Vec<OwnPlace>,
    /// No history: only My places are on the map.
    pub only_my_places: bool,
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
            my_places: Vec::new(),
            only_my_places: false,
            max_places: 2000,
            bad_years: 0.5,
            wood_use: 1.0,
            highest_level: LEVEL_MACHINES,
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
                "gatherers" => LEVEL_GATHERERS,
                "machines" => LEVEL_MACHINES,
                "bronze" => LEVEL_BRONZE,
                "iron" => LEVEL_IRON,
                _ => LEVEL_FIRST_FARMERS,
            },
            trade: p.bool("trade")?,
            outside: p.float("outside")?,
            my_places: own::read(p)?,
            only_my_places: p.choice("come_from")? == "mine",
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
    /// 1 to 5.
    pub level: u8,
    /// People that live from its fields, also those who buy from it.
    pub farmed: f64,
    /// People that one km2 of its best fields feeds.
    pub field_people: f64,
    /// The need that sets the limit: 0 water, 1 food, 2 wood, 3 building material, 4 land.
    pub scarce: u8,
    /// Built ground in hectares.
    pub built_ha: f64,
    /// Direction of the main street.
    pub yaw_deg: f32,
    /// The most people that the land and the trade feed; 0 for a ruin.
    pub can_feed: f64,
    /// The row in My places.
    pub row: Option<u32>,
    /// The user gave the number of people or the kind.
    pub fixed: bool,
    /// How far the user turned the drawing to the left (degrees), and the number of its look.
    pub turn_deg: f64,
    pub look: u32,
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
    /// The year that Keep places writes: with My places only, kept rows stay those of their year.
    pub kept_year: f32,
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
    /// Share of the cell that is sown in this year; fallow land does not count.
    pub field_share: Vec<f32>,
    /// Share of the forest that is still there; 1 where no wood was cut, also where no forest can
    /// grow.
    pub forest_left: Vec<f32>,
    pub stats: Stats,
    /// People for each km2.
    density: Vec<f32>,
    /// Villages that a place stands for, the mean of all places.
    villages: f64,
    drawn_in_water: usize,
    limit_reached: bool,
}

impl History {
    /// A map without people.
    pub fn empty(grid: WorkGrid, year: f32) -> Self {
        let n = grid.len();
        Self {
            grid,
            year,
            kept_year: year,
            places: Vec::new(),
            need: vec![NEED_NONE; n],
            links: Vec::new(),
            mines: Vec::new(),
            owner: vec![NO_OWNER; n],
            walk_m: vec![0.0; n],
            field_share: vec![0.0; n],
            forest_left: vec![1.0; n],
            stats: Stats::default(),
            density: vec![0.0; n],
            villages: 1.0,
            drawn_in_water: 0,
            limit_reached: false,
        }
    }

    /// People for each km2 of each cell.
    pub fn people_per_km2(&self) -> &[f32] {
        &self.density
    }

    /// Villages that one place stands for, the mean of all living places; 1 on a small world.
    pub fn villages_for_each_place(&self) -> f64 {
        self.villages
    }

    /// Drawn places that are in water or outside the world.
    pub fn drawn_in_water(&self) -> usize {
        self.drawn_in_water
    }

    /// A place could not begin, because the map has the most places.
    pub fn limit_reached(&self) -> bool {
        self.limit_reached
    }

    /// The value of a map of this history at `p`, smooth between the middles of the cells.
    pub fn sample(&self, map: &[f32], p: DVec2) -> f32 {
        let (w, h) = (self.grid.w as usize, self.grid.h as usize);
        let q = (p - self.grid.region.origin) / self.grid.region.px - 0.5;
        let q = q.clamp(DVec2::ZERO, DVec2::new((w - 1) as f64, (h - 1) as f64));
        let (x, y) = (q.x as usize, q.y as usize);
        let t = q - q.floor();
        let at = |x: usize, y: usize| f64::from(map[y.min(h - 1) * w + x.min(w - 1)]);
        let row = |y: usize| at(x, y) + (at(x + 1, y) - at(x, y)) * t.x;
        (row(y) + (row(y + 1) - row(y)) * t.y) as f32
    }

    pub fn bytes(&self) -> u64 {
        let maps = self.grid.len() * (1 + 2 + 4 * 4);
        let lists = self.places.len() * size_of::<Place>()
            + self.links.len() * size_of::<Link>()
            + self.mines.len() * size_of::<Mine>();
        (maps + lists) as u64
    }
}

/// The whole map in one year, for curves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct YearView {
    pub year: f64,
    pub people: f64,
    pub places: usize,
    pub ruins: usize,
    /// People in the largest place.
    pub largest: f64,
    /// Places by their scarcest need, in the order of the needs.
    pub scarce: [usize; 5],
}

/// Runs the history from year 0 to `s.years`. `progress` gets 0 to 1.
pub fn simulate(
    g: &Ground,
    s: &SettleSettings,
    seed: u64,
    cancel: Cancel,
    progress: &dyn Fn(f32),
) -> Result<History, NodeError> {
    simulate_and_watch(g, s, seed, cancel, progress, &mut |_| ())
}

/// [`simulate`] that calls `watch` in year 0 and after each step.
pub fn simulate_and_watch(
    g: &Ground,
    s: &SettleSettings,
    seed: u64,
    cancel: Cancel,
    progress: &dyn Fn(f32),
    watch: &mut dyn FnMut(&YearView),
) -> Result<History, NodeError> {
    let mut sim = Sim::new(g, s, seed, cancel)?;
    let steps = match s.only_my_places {
        true => 0,
        false => (s.years / STEP_YEARS).max(0.0).floor() as u32,
    };
    watch(&sim.view());
    for step in 0..steps {
        progress(step as f32 / steps as f32);
        sim.step()?;
        watch(&sim.view());
    }
    sim.refresh()?;
    progress(1.0);
    Ok(history_of(&sim, steps))
}

/// The present state of the simulation as a history.
fn history_of(sim: &Sim, steps: u32) -> History {
    let mut out = History::empty(sim.ground.grid, sim.year as f32);
    if let Some(kept) = sim.kept_until.filter(|_| sim.s.only_my_places) {
        out.kept_year = kept as f32;
    }
    out.places = sim.towns.iter().map(|t| place_of(sim, t)).collect();
    for (cell, place, walk_m) in sim.owned() {
        out.owner[cell] = place as u16;
        out.walk_m[cell] = walk_m as f32;
    }
    out.need = needs_of_the_ground(sim, &out.owner);
    out.field_share.clone_from(&sim.field_share);
    out.forest_left = sim.forest_left();
    out.density = sim.density();
    out.links = links_of(sim);
    out.mines = sim
        .lodes
        .iter()
        .filter(|l| l.known)
        .map(|l| Mine {
            pos: l.pos,
            class: l.class,
            active: l.active,
            empty: l.is_empty(),
        })
        .collect();
    out.drawn_in_water = sim.drawn_in_water;
    out.limit_reached = sim.limit_reached;
    let living = || sim.towns.iter().filter(|t| t.lives());
    let count = living().count();
    if count > 0 {
        out.villages = living().map(|t| t.villages).sum::<f64>() / count as f64;
    }
    let central = || {
        out.places
            .iter()
            .filter(|p| p.ended.is_none())
            .map(|p| p.people)
    };
    out.stats = Stats {
        people_total: living().map(|t| t.people).sum(),
        largest: central().fold(0.0, f64::max),
        towns: central()
            .filter(|p| class::of_people(*p) >= class::TOWN)
            .count() as u32,
        ruins: (out.places.len() - count) as u32,
        steps,
    };
    out
}

/// The links with their trade: the root of the part of the largest one.
fn links_of(sim: &Sim) -> Vec<Link> {
    let links = &sim.net.links;
    let most = links.iter().map(|l| l.flow).fold(0.0, f64::max);
    links
        .iter()
        .map(|l| Link {
            a: l.a,
            b: l.b,
            first_year: l.first_year as f32,
            trade: if most > 0.0 {
                (l.flow / most).sqrt() as f32
            } else {
                0.0
            },
            by_boat: l.by_boat,
            cost_m: metres_of(l.cost),
        })
        .collect()
}

fn place_of(sim: &Sim, t: &Town) -> Place {
    let people = t.central();
    let row = t.row.map(|r| &sim.s.my_places[r as usize]);
    Place {
        pos: t.pos,
        founded: t.founded as f32,
        ended: t.ended.map(|y| y as f32),
        mother: t.mother,
        people,
        around: (t.people - people).max(0.0),
        level: t.level,
        farmed: t.farmed,
        field_people: t.field_people,
        scarce: t.scarce,
        built_ha: built_ha(people),
        yaw_deg: street_direction(sim, t.block),
        can_feed: if t.people > 0.0 {
            t.can_feed * people / t.people
        } else {
            0.0
        },
        row: t.row,
        fixed: row.is_some_and(|r| r.fixed_people().is_some()),
        turn_deg: row.map_or(0.0, |r| r.turn),
        look: row.map_or(0, |r| r.look),
    }
}

/// The main street runs along the slope, so that it is level.
fn street_direction(sim: &Sim, cell: usize) -> f32 {
    let (w, h) = (sim.ground.grid.w as usize, sim.ground.grid.h as usize);
    let (x, y) = (cell % w, cell / w);
    let height = |x: usize, y: usize| f64::from(sim.ground.height[y * w + x]);
    let gx = height((x + 1).min(w - 1), y) - height(x.saturating_sub(1), y);
    let gy = height(x, (y + 1).min(h - 1)) - height(x, y.saturating_sub(1));
    fmath::atan2_64(gx, -gy).to_degrees() as f32
}

/// The scarcest need of each cell: that of its owner, or the smallest value of the ground.
fn needs_of_the_ground(sim: &Sim, owner: &[u16]) -> Vec<u8> {
    let g = &sim.ground;
    let values = [
        &g.water_value,
        &g.food_value,
        &g.wood_value,
        &g.building_value,
        &g.land_value,
    ];
    let nobody = sim.needs_of_nobody();
    let camps = sim.has_only_camps().then_some(&sim.sites.camp_needs);
    let sites = nobody.as_ref().or(camps);
    (0..g.len())
        .map(|c| match owner[c] {
            _ if !g.land[c] => NEED_NONE,
            NO_OWNER if let Some(needs) = sites => needs[c],
            NO_OWNER => {
                let mut least = NEED_WATER;
                for need in NEED_FOOD..=NEED_LAND {
                    if values[usize::from(need)][c] < values[usize::from(least)][c] {
                        least = need;
                    }
                }
                least
            }
            place => sim.towns[usize::from(place)].scarce,
        })
        .collect()
}
