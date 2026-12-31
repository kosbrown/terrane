//! Every fixed number of the simulation. "(A)" = a first value that can be tuned; the sources are
//! in docs/dev/v127/P3.md.

use super::model::{LEVEL_BRONZE, LEVEL_GATHERERS, LEVEL_IRON, LEVEL_MACHINES};
use crate::names::class;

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
/// People who do not farm live this near to the middle, in reaches (A).
pub const TOWN_REACHES: f64 = 0.12;
/// The harvest of a decade is `1 - bad_years x 0.25 h^3`; with h above 0.97 it is
/// `1 - 0.4 bad_years` (A).
pub const HARVEST_LOSS: f64 = 0.25;
pub const HARVEST_VERY_BAD_ABOVE: f64 = 0.97;
pub const HARVEST_VERY_BAD_LOSS: f64 = 0.4;

/// People that one km2 of the best fields feeds at a level (A).
pub fn field_people_km2(level: u8) -> f64 {
    match level {
        LEVEL_GATHERERS => 0.0,
        LEVEL_MACHINES => 250.0,
        LEVEL_IRON => 90.0,
        LEVEL_BRONZE => 60.0,
        _ => 30.0,
    }
}

/// Sown ground for one person in a year (hectares) (A). The rest of the ground that feeds a person
/// is fallow: 85 % with first farmers, 70 % with bronze, 55 % with iron.
pub const SOWN_HA_PERSON: f64 = 0.5;

/// The share of the fields that is sown in one year when the best fields feed this many people on
/// a km2.
pub fn sown_share(field_people: f64) -> f64 {
    (SOWN_HA_PERSON * field_people / 100.0).min(1.0)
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

// ---- Gatherers -------------------------------------------------------------------------------

/// People that one km2 of good ground without fields feeds: the middle one of 312 groups of
/// gatherers (Marlowe 2005; their range is 0.01 to 11). Fish counts as for villages, so a coast
/// has about 1 person for each km2.
pub const GATHER_PEOPLE_KM2: f64 = 0.12;
/// A camp uses the ground up to a walk of two hours, about 10 km (Vita-Finzi and Higgs 1970). On a
/// small world the walk is this many reaches of a village (A).
pub const CAMP_REACH_M: f64 = 10_000.0;
pub const CAMP_REACHES: f64 = 5.0;
/// People in a small camp: groups of gatherers have about 25.
pub const CAMP_GROUP: f64 = 25.0;
/// A new camp needs food for this many groups (A).
pub const CAMP_FOOD_MIN: f64 = 1.0;
/// Years until gatherers know how to farm. A game speed (A).
pub const GATHER_YEARS: f64 = 150.0;
/// Gatherers begin to farm when a field of this value is within the reach of a village (A).
pub const FIRST_FIELD: f32 = 0.1;

// ---- Wood ------------------------------------------------------------------------------------

/// Wood in a full forest (m3 in each hectare) (A).
pub const WOOD_M3_HA: f64 = 200.0;
/// This share of the best ground is sown together; the rest is ways, hedges and rest (A).
pub const SOWN_DENSE: f64 = 0.9;
/// A walk of one reach makes ground worse by this field value (A).
pub const FIELD_WALK: f64 = 0.8;
/// How uneven the edge of the fields is, as a field value, and the size of its bends in reaches (A).
pub const TASTE: f64 = 0.2;
pub const TASTE_REACHES: f64 = 0.4;
/// People cut wood near the place: at this many reaches they take a third of it (A).
pub const WOOD_WALK: f64 = 0.5;
/// Fields in use take this share of the forest of their ground, fallow land this one
/// near the place and nothing at the end of the worked ground (A).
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
/// The share of the food in the circle around a site that people can walk to: 0.6 to 0.9 on usual
/// ground. From the second value on the site is good; at the first one and below, as on a ledge in
/// steep mountains, nobody settles (A).
pub const FOOD_ON_FOOT: (f64, f64) = (0.4, 0.6);
/// A new place this near to a ruin (in reaches) stands on the ruin (A).
pub const RUIN_REACHES: f64 = 0.3;
/// First places: one for this many villages of ground (A), and the most of them.
pub const FIRST_PLACE_VILLAGES: f64 = 10.0;
pub const FIRST_PLACES_MAX: f64 = 150.0;

// ---- Links and centers -----------------------------------------------------------------------

/// A link begins when both places have this many people (for the reach of a village), at least the
/// second number: as many as a place that sends people. A place with ore, a harbour, a pass or a boat river needs only the second (A).
pub const LINK_PEOPLE: f64 = 80.0;
pub const LINK_PEOPLE_MIN: f64 = 20.0;
/// The longest link: one day of walking, or this many distances (m, A).
pub const LINK_LONGEST_M: f64 = 25_000.0;
pub const LINK_LONGEST_DISTANCES: f64 = 3.0;
/// No link when the others give a way of this length or less; as Detour of Road Network.
pub const LINK_DETOUR: f64 = 1.3;
/// A harbour, a pass or a boat river counts above this value.
pub const GATE_MIN: f64 = 0.5;
/// A center is at least this much stronger, and pulls less over this way (m) (A).
pub const CENTER_LARGER: f64 = 1.1;
pub const CENTER_REACH_M: f64 = 15_000.0;
/// Nobody looks farther for a center (m) (A).
pub const CENTER_LONGEST_M: f64 = 120_000.0;
/// A river mouth, a bay or a pass makes a center stronger, by at most this share (A).
pub const CENTER_PULL: f64 = 1.0;

// ---- Trade -----------------------------------------------------------------------------------

/// Sellers that a buyer looks at, the nearest ones (A).
pub const SELLERS: usize = 24;
/// The same for a place without a stronger one near it: a town lives from many villages (A).
pub const SELLERS_FAR: usize = 400;
/// Food, wood and building material: the way (m) after which 1/e is left, and the price in
/// people of income (A). Transport on water was much cheaper than on land: see `WATER_COST`.
pub const GOODS_REACH_M: [f64; 3] = [40_000.0, 15_000.0, 15_000.0];
pub const GOODS_PRICE: [f64; 3] = [1.0, 0.3, 0.1];
/// Extra harvest that people make only because they can sell it (A).
pub const EXTRA_HARVEST: f64 = 0.15;
/// A place buys food, wood and building material for at most this many times its people (A).
pub const WANTS: f64 = 2.0;
/// Income of a market from the people that it serves (A).
pub const MARKET_INCOME: f64 = 0.06;
/// Income at a harbour, a pass or a boat river from the own people (A).
pub const WAY_INCOME: f64 = 0.05;
/// Barter of a place with a link, from the own people (A).
pub const BARTER: f64 = 0.1;
/// Outside trade gets less with the way to the edge of the map (m); a gate makes it stronger (A).
pub const DOOR_REACH_M: f64 = 20_000.0;
pub const DOOR_GATE: f64 = 2.0;
/// The full need of one metal or of salt from outside costs this share of the people (A).
pub const OUTSIDE_PRICE: f64 = 0.02;
/// People outside the map who buy ore and salt (A).
pub const OUTSIDE_PEOPLE: f64 = 5000.0;

// ---- Ore, coal and salt ----------------------------------------------------------------------

/// Numbers of one mineral. All (A).
#[derive(Clone, Copy, Debug)]
pub struct Mineral {
    pub class: u16,
    /// People can mine it from this knowledge on (years).
    pub knowledge: f64,
    /// One miner makes this much in a year (kg).
    pub miner_kg: f64,
    /// Wood for one kg (m3).
    pub wood_m3: f64,
    /// People that one miner feeds.
    pub feeds: f64,
    /// A small place holds this, when the point does not say it; a large one has no end.
    pub small_tonnes: f64,
    /// One person needs this in a year (kg). For coal see [`COAL_M3_KG`].
    pub need_kg: f64,
    /// The way (m) after which 1/e is left.
    pub reach_m: f64,
}

pub const COPPER: usize = 0;
pub const TIN: usize = 1;
pub const IRON: usize = 2;
pub const COAL: usize = 3;
pub const SALT: usize = 4;
/// Places without an end.
pub const ENDLESS_TONNES: f64 = 1e9;

pub const MINERALS: [Mineral; 5] = [
    Mineral {
        class: class::COPPER,
        knowledge: 0.0,
        miner_kg: 50.0,
        wood_m3: 0.3,
        feeds: 4.0,
        small_tonnes: 30.0,
        need_kg: 0.09,
        reach_m: 400_000.0,
    },
    Mineral {
        class: class::TIN,
        knowledge: 0.0,
        miner_kg: 20.0,
        wood_m3: 0.3,
        feeds: 6.0,
        small_tonnes: 3.0,
        need_kg: 0.01,
        reach_m: 400_000.0,
    },
    Mineral {
        class: class::IRON,
        knowledge: 300.0,
        miner_kg: 200.0,
        wood_m3: 0.08,
        feeds: 3.0,
        small_tonnes: 3000.0,
        need_kg: 1.0,
        reach_m: 400_000.0,
    },
    Mineral {
        class: class::COAL,
        knowledge: 600.0,
        miner_kg: 20_000.0,
        wood_m3: 0.0,
        feeds: 2.0,
        small_tonnes: 5_000_000.0,
        need_kg: 0.0,
        reach_m: 15_000.0,
    },
    Mineral {
        class: class::SALT,
        knowledge: 0.0,
        miner_kg: 2000.0,
        wood_m3: 0.0,
        feeds: 3.0,
        small_tonnes: ENDLESS_TONNES,
        need_kg: 6.0,
        reach_m: 200_000.0,
    },
];
/// One kg of coal is as good as this much wood (m3) (A).
pub const COAL_M3_KG: f64 = 0.0025;
/// Coal lets a place grow to this many times its people (A).
pub const COAL_ROOM: f64 = 2.0;
/// Coal goes this far (m) to a place with machines: canals and first railways (A).
pub const COAL_REACH_MACHINES_M: f64 = 60_000.0;
/// Coal that one miner makes in a year (kg) with pumps and engines (A).
pub const COAL_MINER_MACHINES_KG: f64 = 200_000.0;
/// Miners: the most of them as a share of the people, and for a small and a large place (A).
pub const MINERS_SHARE: f64 = 0.25;
pub const MINERS_SMALL: f64 = 100.0;
pub const MINERS_LARGE: f64 = 2000.0;
/// People walk this far to an ore place, in reaches (A).
pub const MINE_REACHES: f64 = 2.0;
/// Iron from bogs: from this value of the peat on, for this share of the need (A).
pub const BOG_PEAT: f32 = 0.3;
pub const BOG_IRON: f64 = 0.2;
/// Salt from the sea within this many reaches; with salt the food is enough for more people (A).
pub const SEA_SALT_REACHES: f64 = 2.0;
pub const SALT_FOOD: f64 = 1.05;

// ---- Levels ----------------------------------------------------------------------------------

/// Knowledge (years of learning) for bronze and for iron. A game speed: real history took
/// thousands of years (A).
pub const KNOWLEDGE_BRONZE: f64 = 300.0;
pub const KNOWLEDGE_IRON: f64 = 600.0;
/// And for early machines. The best place learns 1.5 years in a year, so a history that starts at
/// Iron has no machines before year 1,070 (A).
pub const KNOWLEDGE_MACHINES: f64 = 2200.0;
/// Machines need a place with this many people (A).
pub const MACHINES_PEOPLE: f64 = 250.0;
/// They also need a link, or natural ways of this value (A).
pub const MACHINES_WAYS: f32 = 0.5;
/// Years of learning in one year: alone, more in a large place, more with links (A).
pub const LEARN_ALONE: f64 = 0.5;
pub const LEARN_LARGE: f64 = 0.5;
pub const LEARN_LINKS: f64 = 0.5;
pub const LEARN_LARGE_PEOPLE: f64 = 500.0;
pub const LEARN_LINKS_FULL: f64 = 3.0;
/// The share of the lead of the best partner that people learn in one year (A).
pub const LEARN_FROM_OTHERS: f64 = 0.02;
/// A level needs this share of its metal (A).
pub const METAL_ENOUGH: f64 = 0.5;
/// Old metal is melted and used again. Without new metal the tools shrink to a third in this many
/// years (A).
pub const METAL_YEARS: f64 = 150.0;
/// A place keeps its level down to this share of the tools. Below [`METAL_ENOUGH`] its harvest
/// falls slowly to that of First farmers (A).
pub const METAL_LEAST: f64 = 0.1;
/// Below this share of its first content an ore place gives less and less in a year, because only
/// deep and poor ore is left; below the second one it is empty (A).
pub const RICH_ORE: f64 = 0.5;
pub const LAST_ORE: f64 = 0.02;

// ---- The end by leaving ----------------------------------------------------------------------

/// People leave a place that has less than this share of its best number for this many years, when
/// a partner has this many times its people (A).
pub const LEAVE_BELOW: f64 = 0.6;
pub const LEAVE_YEARS: f64 = 30.0;
pub const LEAVE_PARTNER: f64 = 1.5;

/// Built ground in hectares of `people` in one place.
pub fn built_ha(people: f64) -> f64 {
    BUILT_HA * terrane_core::ops::fmath::powf64(people.max(0.0), BUILT_POWER)
}

/// My places: people of a place that grows by itself, when no history runs.
pub const OWN_PLACE_PEOPLE: f64 = 250.0;
/// A deleted place keeps new places away: part of the smallest distance.
pub const DELETED_DISTANCES: f64 = 0.5;
/// The notice about fixed people comes when a place has more than this many times what it can feed.
pub const TOO_MANY_PEOPLE: f64 = 1.5;
