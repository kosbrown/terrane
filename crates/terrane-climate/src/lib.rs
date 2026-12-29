//! terrane-climate: the climate kernel of Terrane (package N21a), a headless Rust port of the
//! Tempestarium weather model.
//!
//! Tempestarium is the user's own weather and climate sandbox (repository kosbrown/Tempestarium,
//! `tempestarium-weather-simulator.html`). Its model runs on a square grid in 30-minute steps:
//! sun, heat, wind, water vapour, clouds, rain and snow, soil and snow cover; the climate of each
//! latitude comes from ERA5 tables. One model year (1825 steps, a compressed year) gives four
//! seasonal means ([`run_year`]). The port keeps the order of the arithmetic of the source; the
//! comparison with the JavaScript model is in `tests/compare_js.rs` and in the handoff note
//! `docs/dev/handoff/N21a.md`.
//!
//! Differences from the source:
//! - The grid size is a parameter, 100 to 400 cells (default 200). Lengths that the source gives
//!   in cells (blur radii, per-cell gradients) are scaled by `n / 200`, so the default grid has
//!   the bits of the arithmetic of the source.
//! - Ocean currents, tides, storm surge and lake seiches (package N21c, [`ocean`]) are an option
//!   of a run ([`Model::new_with_ocean`], [`run_year_with_ocean`]). Without them the sea surface
//!   follows its ERA5 target with the delay of the source.
//! - The air climbs a high mountain only as far as its wind can lift it, and the rest goes around
//!   ([`MountainAir`]). The source lifts all air, which gives far too much rain on high ground;
//!   [`MountainAir::AllLifted`] keeps its rule for the comparison.
//! - The day cycle is always on (the Tempestarium default); the picture and statistics parts of
//!   the source (textures, reality check, month statistics) are not ported.
//!
//! Threads: the cell loops run in bands of rows through `terrane_core::ops::par`; sums are taken
//! per band and added in band order; the pressure solver and the lows and highs run on one
//! thread. So the result has the same bits for every thread count (plan 2.9).
//!
//! Attribution of the ERA5 tables: Contains modified Copernicus Climate Change Service
//! information (ERA5). Neither the European Commission nor ECMWF is responsible for any use of
//! it.

mod bands;
pub mod constants;
pub mod era5;
#[rustfmt::skip]
mod era5_data;
pub mod geometry;
mod grid;
mod model;
pub mod ocean;
mod rng;
mod seasons;
mod util;
mod vapour;
pub mod world;

pub use geometry::{DEFAULT_GRID, Geometry, MAX_GRID, MIN_GRID};
pub use model::Model;
pub use ocean::{Lake, OceanClimate, OceanSeason, Tides, run_year_with_ocean};
pub use seasons::{Season, SeasonFields, SeasonMeans, SeasonSummary, SeasonalClimate, run_year};
pub use world::{Surface, TempestariumGrid, World, grid_from_heights};

/// Errors of the climate kernel. Messages name the input and the fix.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ClimateError {
    #[error("climate grid size {0} is outside 100-400 cells; choose a size from 100 to 400")]
    GridSize(usize),
    #[error("world width {0} km is not a positive number; give the width of the map in km")]
    Width(f64),
    #[error("centre latitude {0} is outside -85 to 85 degrees; move the map off the poles")]
    Latitude(f64),
    #[error(
        "latitude range {north} to {south} is not valid; give north > south, both inside -89 to 89"
    )]
    LatitudeRange { north: f64, south: f64 },
    #[error(
        "world has {got} cells where the grid needs {expected}; resample the world to the grid size"
    )]
    WorldSize { expected: usize, got: usize },
    #[error("world grid has the class value {0}; use 255 (land), 128 (lake) or 0-120 (sea depth)")]
    GridClass(u8),
    #[error("highest peak {0} m is not a positive number; give the height of the highest point")]
    Peak(f64),
    #[error("world has a value that is not a number; clean the input heights")]
    NotFinite,
    #[error("prevailing wind strength {0} is outside 0.3-1.8; use a value from 0.3 to 1.8")]
    PrevailingStrength(f64),
    #[error(
        "wind direction {0} is not a number of degrees; give the direction the wind comes from"
    )]
    WindDirection(f64),
    #[error("the climate run was cancelled")]
    Cancelled,
}

/// The prevailing wind.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wind {
    /// The real prevailing wind of each latitude and season (ERA5).
    Auto,
    /// A set direction: the wind comes from `degrees` (0 north, 90 east).
    From { degrees: f64 },
}

/// How the air passes a mountain. It decides how much of its water falls there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MountainAir {
    /// The air climbs as far as its wind can lift it; the rest goes around the mountain.
    FlowsAround,
    /// All air is lifted from the sea level to the ground, as in Tempestarium. A high mountain
    /// then gets far too much rain (18,000 mm in a year at 2,500 m on the equator). Only for the
    /// comparison with the source.
    AllLifted,
}

/// Settings of a model run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The prevailing wind.
    pub wind: Wind,
    /// Strength of the prevailing wind, 0.3-1.8 (the "Prevailing wind" slider, `westK`).
    pub prevailing_strength: f64,
    /// Seed of the lows and highs (the series of `SIM.seed` in Tempestarium).
    pub seed: u32,
    /// How the air passes high ground.
    pub mountain_air: MountainAir,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            wind: Wind::Auto,
            prevailing_strength: 1.0,
            seed: 1,
            mountain_air: MountainAir::FlowsAround,
        }
    }
}

impl Settings {
    /// Checks the ranges of the source.
    pub fn check(&self) -> Result<(), ClimateError> {
        if !(0.3..=1.8).contains(&self.prevailing_strength) {
            return Err(ClimateError::PrevailingStrength(self.prevailing_strength));
        }
        if let Wind::From { degrees } = self.wind
            && !degrees.is_finite()
        {
            return Err(ClimateError::WindDirection(degrees));
        }
        Ok(())
    }
}
