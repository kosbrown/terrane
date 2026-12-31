//! All numbers of the rock kinds and the ore places, in one place.
//!
//! Where they come from: docs/dev/v127/P1.md, sections 3 and 4. Only copper and tin rest on
//! counts of real places; iron, coal and salt are estimates. **Not checked:** the pages of the
//! geological surveys could not be opened, so every number marked "summary" was read in a search
//! summary only. "Estimate" is our own choice. A changed number needs a new `impl_version` of
//! Mineral Deposits, because it moves or removes places.

use crate::names::class;

/// The rock kinds with a share in [`ROCK_SHARES`], in the order in which the shares are added up.
/// Ids of `names::rock`: layered, limestone, volcanic, old folded, granite.
pub const ROCK_ORDER: [u8; 5] = [5, 4, 3, 2, 1];

/// Percent of the ground: loose ground, then [`ROCK_ORDER`]. Rows: plains, hills, mountains.
/// The world means follow a map of the rocks of the world (summary); the split is an estimate.
pub const ROCK_SHARES: [[f64; 6]; 3] = [
    [60.0, 19.0, 12.0, 1.0, 5.0, 3.0],
    [20.0, 44.0, 7.0, 6.0, 15.0, 8.0],
    [11.0, 33.0, 12.0, 13.0, 19.0, 12.0],
];
/// Share of plains, hills and mountains of the land of the world (estimate).
pub const WORLD_RELIEF: [f64; 3] = [0.25, 0.40, 0.35];

/// The working grid: cells of `62.5 * 2^k` m, at most this many along the longer side.
pub const WORK_CELL_M: f64 = 62.5;
pub const WORK_CELLS: f64 = 256.0;
/// Relief = highest less lowest ground within this distance (m).
pub const RELIEF_REACH_M: f64 = 3000.0;
/// Relief (m) where plains end and hills begin, and where hills end and mountains begin.
pub const HILLS_FROM: (f64, f64) = (35.0, 70.0);
pub const MOUNTAINS_FROM: (f64, f64) = (210.0, 420.0);

/// Loose ground: most of the 7 x 7 cells around are flatter than this (degrees) and lower than
/// this above their water (m).
pub const LOOSE_SLOPE_DEG: f64 = 2.5;
pub const LOOSE_ABOVE_M: f64 = 5.0;
/// Also loose: relief below this (m).
pub const LOOSE_RELIEF_M: f64 = 15.0;
/// On cells above this size (m) the slope says nothing; patches of this size decide.
pub const LOOSE_BY_SLOPE_UP_TO_M: f64 = 500.0;
pub const LOOSE_PATCH_M: f64 = 4000.0;

/// Mean size of one rock area on real maps (summary: about 120 km2), and how much larger the
/// areas are that share a rock (estimate).
pub const ROCK_PATCH_M: f64 = 11_000.0;
pub const PARENT_FACTOR: f64 = 5.0;
/// Share of the rock areas that take the rock of the large area.
pub const PARENT_SHARE: f64 = 0.5;

/// Bent borders: wave length (m) and shift (m) of the noises that move every patch.
pub const SHIFT: [(f64, f64); 4] = [
    (14_000.0, 2000.0),
    (4500.0, 700.0),
    (1400.0, 230.0),
    (450.0, 75.0),
];

/// Size of an ore province, a coal field and a salt basin (m), and the share of the fields and
/// basins that hold something (estimates).
pub const PROVINCE_M: f64 = 150_000.0;
pub const COAL_FIELD_M: f64 = 40_000.0;
pub const COAL_FIELD_SHARE: f64 = 0.18;
pub const SALT_BASIN_M: f64 = 100_000.0;
pub const SALT_BASIN_SHARE: f64 = 0.35;
/// How much of the coal of a field lies open in plains, hills and mountains (estimate).
pub const COAL_RELIEF: [f64; 3] = [0.25, 1.0, 1.0];

/// How rich the five classes of provinces are; the mean is 1. The first row fits a table of real
/// copper areas (summary), the second one is an estimate.
pub const P085: [f64; 5] = [0.23, 0.45, 0.70, 1.11, 2.52];
pub const P120: [f64; 5] = [0.10, 0.26, 0.49, 0.94, 3.20];

/// The records of real places are not complete. The densities of [`CHANNELS`] hold these factors.
///
/// | Metal | Records per 100,000 km2 of all land (summary) | Our mean | Factor (estimate) |
/// |---|---|---|---|
/// | Copper | 39 | 146 | 3.7: a well searched country has 429 |
/// | Tin | 2.2 | 2.3 | 1: a lower limit, so tin can be too rare |
/// | Iron | 22 | 154 | 7.2: poor ore that a village can use is seldom recorded |
pub const MISSING_COPPER: f64 = 3.7;
pub const MISSING_TIN: f64 = 1.0;
pub const MISSING_IRON: f64 = 7.2;

/// What changes the density of a channel from place to place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Where {
    /// The richness of the province. Channels with the same salt share it.
    Province(&'static [f64; 5], u32),
    CoalField,
    SaltBasin,
}

/// One kind of place that is drawn at random.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Channel {
    pub class: u16,
    pub large: bool,
    /// Places per 100,000 km2 at Ore amount 1, by rock id (`names::rock`, water first).
    pub per_rock: [f64; 7],
    pub place: Where,
    /// Salt of the hash.
    pub salt: u32,
    /// Metal in the ground.
    pub tonnes: Tonnes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tonnes {
    /// This many times the amount of a small copper place.
    Small(f64),
    Fixed(f64),
}

/// More than people can take in the years of the simulation.
pub const NO_END: f64 = 1e9;
const COAL_TONNES: f64 = 5e6;

const COPPER_PROVINCE: u32 = 0x4F52_0101;
const TIN_PROVINCE: u32 = 0x4F52_0102;
const IRON_PROVINCE: u32 = 0x4F52_0103;

const fn channel(
    class: u16,
    large: bool,
    salt: u32,
    place: Where,
    tonnes: Tonnes,
    // granite, old folded, volcanic, limestone, layered
    [g, f, v, li, la]: [f64; 5],
) -> Channel {
    Channel {
        class,
        large,
        per_rock: [0.0, g, f, v, li, la, 0.0],
        place,
        salt,
        tonnes,
    }
}

/// The density table. Loose ground and water have nothing.
pub const CHANNELS: [Channel; 8] = [
    channel(
        class::COPPER,
        false,
        0x4F52_0001,
        Where::Province(&P085, COPPER_PROVINCE),
        Tonnes::Small(1.0),
        [320.0, 320.0, 800.0, 100.0, 20.0],
    ),
    channel(
        class::COPPER,
        true,
        0x4F52_0002,
        Where::Province(&P085, COPPER_PROVINCE),
        Tonnes::Fixed(NO_END),
        [7.5, 0.0, 7.5, 0.0, 0.0],
    ),
    channel(
        class::TIN,
        false,
        0x4F52_0003,
        Where::Province(&P120, TIN_PROVINCE),
        Tonnes::Small(0.1),
        [23.0, 0.0, 0.0, 0.0, 0.0],
    ),
    channel(
        class::TIN,
        true,
        0x4F52_0004,
        Where::Province(&P120, TIN_PROVINCE),
        Tonnes::Fixed(NO_END),
        [5.0, 0.0, 0.0, 0.0, 0.0],
    ),
    channel(
        class::IRON,
        false,
        0x4F52_0005,
        Where::Province(&P085, IRON_PROVINCE),
        Tonnes::Small(100.0),
        [0.0, 320.0, 0.0, 0.0, 320.0],
    ),
    channel(
        class::IRON,
        true,
        0x4F52_0006,
        Where::Province(&P085, IRON_PROVINCE),
        Tonnes::Fixed(NO_END),
        [0.0, 5.0, 0.0, 0.0, 0.0],
    ),
    channel(
        class::COAL,
        false,
        0x4F52_0007,
        Where::CoalField,
        Tonnes::Fixed(COAL_TONNES),
        [0.0, 0.0, 0.0, 0.0, 2000.0],
    ),
    channel(
        class::SALT,
        false,
        0x4F52_0008,
        Where::SaltBasin,
        Tonnes::Fixed(NO_END),
        [0.0, 0.0, 0.0, 0.0, 100.0],
    ),
];

impl Channel {
    /// The highest density (places per 100,000 km2 at Ore amount 1).
    pub fn dmax(&self) -> f64 {
        let rock = self.per_rock.iter().fold(0.0f64, |m, v| m.max(*v));
        match self.place {
            Where::Province(f, _) => rock * f[4],
            _ => rock,
        }
    }
}

/// Side of a cell of the draw (m). Fixed: it must not follow the size of the map.
pub const DRAW_CELL_M: f64 = 16_000.0;
/// The unit of the densities (km2).
pub const PER_KM2: f64 = 100_000.0;
/// At most about this many places.
pub const MAX_PLACES: f64 = 50_000.0;
/// The highest Ore amount.
pub const MAX_ORE_AMOUNT: f64 = 1000.0;

/// Copper of a small place (t): the middle value, the spread of its logarithm, and the limits
/// (estimates; a well known mine of the Bronze Age gave 232 to 830 t).
pub const SMALL_COPPER_T: f64 = 30.0;
pub const SMALL_COPPER_SPREAD: f64 = 1.4;
pub const SMALL_COPPER_LIMITS: (f64, f64) = (3.0, 1000.0);
/// The normal distribution in 16 steps of equal chance; the other half has the opposite sign.
pub const NORMAL_STEPS: [f64; 8] = [
    0.078_4, 0.237_2, 0.402_3, 0.579_1, 0.776_4, 1.010_0, 1.318_0, 1.862_7,
];

/// A spot at an ore place: value, radius (m). It fades to 0 at 2.5 radii.
pub const SPOT_SMALL: (f64, f64) = (0.6, 120.0);
pub const SPOT_LARGE: (f64, f64) = (1.0, 500.0);
pub const SPOT_FADE: f64 = 2.5;
/// The radius has at least this many cells of the grid S, so that the reader of the keys finds it.
pub const SPOT_MIN_CELLS: f64 = 1.5;

/// How much stone lies open on ground of each rock kind (by id).
pub const STONE_OF_ROCK: [f64; 7] = [0.0, 0.6, 0.5, 0.7, 1.0, 0.8, 0.0];
