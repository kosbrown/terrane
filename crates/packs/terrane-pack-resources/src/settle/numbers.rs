//! Every fixed number of the simulation. "(A)" = a first value that can be tuned; the sources are
//! in docs/dev/v127/P3.md.

use super::model::{LEVEL_BRONZE, LEVEL_IRON};

/// Years in one step.
pub const STEP_YEARS: f64 = 10.0;

// ---- The grid and the reach ------------------------------------------------------------------

/// The reach is at least this many cells of the work grid.
pub const REACH_MIN_CELLS: f64 = 3.0;
/// The smallest distance between two places, in reaches (A).
pub const DISTANCE_REACHES: f64 = 1.2;
/// Ground for each place in distances squared, when places lie at random (coverage 0.547) (A).
pub const RANDOM_PACKING: f64 = 1.45;
/// The reach (m) that the numbers of a village are made for.
pub const VILLAGE_REACH_M: f64 = 2000.0;
/// The ground of one village: a circle with the radius [`VILLAGE_REACH_M`] (km2).
pub const VILLAGE_KM2: f64 = 12.6;

// ---- Walking ---------------------------------------------------------------------------------

/// A walk on the grade g is `exp(3.5 |g|)` times as long: Tobler 1993, without the direction (A).
pub const GRADE_COST: f64 = 3.5;
/// A walk goes from cell to cell in 8 directions. All cells within a cost make an octagon with
/// 0.9 of the area of the circle. Steps that are shorter by this factor, the square root of
/// `2 sqrt(2) / pi`, give the area of the circle again.
pub const OCTAGON: f64 = 0.948_85;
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

// ---- People ----------------------------------------------------------------------------------

/// The most growth in a year at the setting Growth 1. Early farmers: 1 to 2 %.
pub const GROWTH: f64 = 0.015;
/// People above the limit leave or die at this rate in a year (A).
pub const SHRINK: f64 = 0.03;
/// People who found a place with the reach of a village, and the smallest group (A).
pub const GROUP: f64 = 40.0;
pub const GROUP_MIN: f64 = 5.0;
/// A place ends below this share of a group.
pub const END_GROUPS: f64 = 0.5;

// ---- Wood ------------------------------------------------------------------------------------

/// Wood in a full forest (m3 in each hectare) (A).
pub const WOOD_M3_HA: f64 = 200.0;
/// Fields take this share of the forest of their ground (A).
pub const FIELDS_CLEAR: f64 = 0.8;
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
/// The water beside a site counts in full up to the first distance and not at all from the
/// second one, in reaches (A).
pub const SITE_WATER_REACHES: (f64, f64) = (0.1, 0.5);
/// The seed changes the value of a site by this share up or down.
pub const SITE_CHANCE: f64 = 0.1;
/// A place sends a group when it has this share of its limit and this many groups (A).
pub const SEND_AT_LIMIT: f64 = 0.7;
pub const SEND_GROUPS: f64 = 3.0;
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
pub const FIRST_PLACES_MAX: f64 = 12.0;

/// Built ground in hectares of `people` in one place.
pub fn built_ha(people: f64) -> f64 {
    BUILT_HA * terrane_core::ops::fmath::powf64(people.max(0.0), BUILT_POWER)
}
