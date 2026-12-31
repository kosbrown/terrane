//! Every fixed number of the simulation. "(A)" = a first value that can be tuned; the sources are
//! in docs/dev/v127/P3.md.

use super::model::{LEVEL_BRONZE, LEVEL_IRON};

/// Years in one step.
pub const STEP_YEARS: f64 = 10.0;

// ---- The grid and the reach ------------------------------------------------------------------

/// The reach is at least this many cells of the work grid.
pub const REACH_MIN_CELLS: f64 = 3.0;
/// The usual distance between two places, in reaches (A).
pub const DISTANCE_REACHES: f64 = 1.2;
/// The distance changes with the land: this much of it on the best land, and on the poorest (A).
pub const DISTANCE_BEST: f64 = 0.7;
pub const DISTANCE_POOR: f64 = 1.5;
/// How much the value of a site and its pull count for the distance (A).
pub const DISTANCE_VALUE: f64 = 0.7;
pub const DISTANCE_PULL: f64 = 0.7;
/// Ground for each place in distances squared, when places lie at random (coverage 0.547) (A).
pub const RANDOM_PACKING: f64 = 1.45;
/// The reach (m) that the numbers of a village are made for.
pub const VILLAGE_REACH_M: f64 = 2000.0;
/// The ground of one village: a circle with the radius [`VILLAGE_REACH_M`] (km2).
pub const VILLAGE_KM2: f64 = 12.6;

// ---- Walking ---------------------------------------------------------------------------------

/// A walk on the grade g is `exp(3.5 |g|)` times as long: Tobler 1993, without the direction (A).
pub const GRADE_COST: f64 = 3.5;
/// A walk goes from cell to cell in 16 directions. All cells within a cost make a shape with
/// 0.972 of the area of the circle. Steps that are shorter by this factor, the square root of it,
/// give the area of the circle again.
pub const DIRECTIONS_16: f64 = 0.985_92;
/// A way on water costs this much of a way on level ground (A).
pub const WATER_COST: f64 = 0.2;
/// To go on or off a boat (m of level ground) (A).
pub const BOARD_M: f64 = 2000.0;
/// To cross a stream (m of level ground) (A).
pub const STREAM_CROSSING_M: f64 = 100.0;
/// People walk this far for wood, in reaches.
pub const WOOD_REACHES: f64 = 2.0;
/// People look for a new place this far, in reaches (A).
pub const SEARCH_REACHES: f64 = 4.0;

// ---- Needs -----------------------------------------------------------------------------------

/// Wild food at the value 1 (people for each km2) (A).
pub const WILD_PEOPLE_KM2: f64 = 10.0;
/// People with building material at the value [`BUILDING_ENOUGH`] or more (A).
pub const BUILDING_PEOPLE: f64 = 2000.0;
pub const BUILDING_ENOUGH: f64 = 0.2;
/// Built hectares = `0.134 people^(2/3)`. The power is the one of 125 Roman towns; the factor
/// fits one early village of 300 people on 6 hectares (A).
pub const BUILT_HA: f64 = 0.134;
pub const BUILT_POWER: f64 = 2.0 / 3.0;
/// Houses stand this near to the middle, in reaches (A).
pub const BUILT_REACHES: f64 = 0.5;
/// The harvest of a decade is `1 - bad_years x 0.25 h^3`; with h above 0.97 it is
/// `1 - 0.4 bad_years` (A).
pub const HARVEST_LOSS: f64 = 0.25;
pub const HARVEST_VERY_BAD_ABOVE: f64 = 0.97;
pub const HARVEST_VERY_BAD_LOSS: f64 = 0.4;

/// People that one km2 of the best fields feeds at a level (A).
pub fn field_people_km2(level: u8) -> f64 {
    match level {
        LEVEL_IRON => 90.0,
        LEVEL_BRONZE => 60.0,
        _ => 30.0,
    }
}

/// Sown ground for one person in a year (hectares) (A). The rest of the ground that feeds a person
/// is fallow: 85 % with first farmers, 70 % with bronze, 55 % with iron.
pub const SOWN_HA_PERSON: f64 = 0.5;

/// The share of the fields that is sown in one year at a level.
pub fn sown_share(level: u8) -> f64 {
    (SOWN_HA_PERSON * field_people_km2(level) / 100.0).min(1.0)
}

// ---- The pull of a site ----------------------------------------------------------------------

/// A river pulls from the first number on, and in full from the second one: the ground that
/// drains to it, in circles of the reach (A).
pub const RIVER_CIRCLES: (f64, f64) = (0.5, 6.0);
/// The pull of a large river, of an open shore and of a bay, a river mouth, a harbour or a pass (A).
pub const PULL_RIVER: f64 = 0.6;
pub const PULL_SHORE: f64 = 0.35;
/// What an easy way across a river adds (A).
pub const PULL_CROSSING: f64 = 0.4;
/// Land around a shore, as a share of a circle: 0.5 is a straight one, a bay has more (A).
pub const BAY_LAND: (f64, f64) = (0.52, 0.72);
/// The circle for a bay, and how far each pull goes, in reaches (A).
pub const BAY_REACHES: f64 = 0.7;
pub const PULL_REACHES: f64 = 0.5;

// ---- People ----------------------------------------------------------------------------------

/// The most growth in a year at the setting Growth 1. Early farmers: 1 to 2 %.
pub const GROWTH: f64 = 0.015;
/// People above the limit leave or die at this rate in a year (A).
pub const SHRINK: f64 = 0.03;
/// People who found a village, and the smallest group (A). A place that stands for many villages
/// begins with a group for each of them.
pub const GROUP: f64 = 40.0;
pub const GROUP_MIN: f64 = 5.0;
/// A place ends below this share of a group.
pub const END_GROUPS: f64 = 0.5;

// ---- Wood ------------------------------------------------------------------------------------

/// Wood in a full forest (m3 in each hectare) (A).
pub const WOOD_M3_HA: f64 = 200.0;
/// Fields in use take this share of the forest of their ground, fallow land this one (A).
pub const FIELDS_CLEAR: f64 = 0.8;
pub const FALLOW_CLEARS: f64 = 0.5;
/// Wood that people cut at most in a year, as a share of what is there (A).
pub const CUT_A_YEAR: f64 = 0.04;
/// Growth of a small forest in a year: at best 3 m3 for each hectare (A).
pub const REGROWTH: f64 = 0.06;
/// A forest grows as if at least this share of it was there: seeds come from outside (A).
pub const REGROWTH_FROM: f64 = 0.02;
/// Wood for one person and year at 10 degrees C (m3) (A).
pub const WOOD_PERSON_M3: f64 = 1.0;
/// People that one km2 of peat at the value 1 keeps warm (A), and for how many years.
pub const PEAT_PEOPLE_KM2: f64 = 150.0;
pub const PEAT_YEARS: f64 = 500.0;

// ---- New places ------------------------------------------------------------------------------

/// A site needs building ground and Area of this value.
pub const SITE_MIN: f64 = 0.5;
/// Fresh water beside it and natural ways make a site better, by at most this share (A).
pub const SITE_WATER: f64 = 0.3;
pub const SITE_WAYS: f64 = 0.3;
pub const SITE_METALS: f64 = 0.2;
/// A bay, a river, its mouth, a crossing or a pass makes a site better, by at most this share (A).
pub const SITE_PULL: f64 = 1.0;
/// The water beside a site counts in full up to the first distance and not at all from the
/// second one, in reaches (A).
pub const SITE_WATER_REACHES: (f64, f64) = (0.1, 0.5);
/// The seed changes the value of a site by this share up or down.
pub const SITE_CHANCE: f64 = 0.1;
/// A place sends a group when it has this share of its limit and this many groups (A).
pub const SEND_AT_LIMIT: f64 = 0.7;
pub const SEND_GROUPS: f64 = 2.0;
/// A group looks at this many of the best sites (A).
pub const SITES_COMPARED: usize = 64;
/// Free food at a site, in groups: what it needs, and what counts as plenty (A). Water, wood and
/// building material need the first one too.
pub const FREE_FOOD_MIN: f64 = 1.5;
pub const FREE_FOOD_PLENTY: f64 = 4.0;
/// A new place this near to a ruin (in reaches) stands on the ruin (A).
pub const RUIN_REACHES: f64 = 0.3;
/// First places: one for this many villages of ground (A), and the most of them.
pub const FIRST_PLACE_VILLAGES: f64 = 10.0;
pub const FIRST_PLACES_MAX: f64 = 150.0;

/// Built ground in hectares of `people` in one place.
pub fn built_ha(people: f64) -> f64 {
    BUILT_HA * terrane_core::ops::fmath::powf64(people.max(0.0), BUILT_POWER)
}
