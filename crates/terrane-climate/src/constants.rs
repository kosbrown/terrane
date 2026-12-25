//! The constants of the Tempestarium model, with the names and the reasons of its source.
//!
//! Every value is copied from `tempestarium-weather-simulator.html` (objects `KC` and `SKC` and
//! the constants of the model section). The comments give the reason that the source gives.

/// Seconds in one model step (30 minutes).
pub const STEP_S: f64 = 1800.0;
/// Model steps in one model year (`SPY`). The model year is compressed: 1825 steps of 30
/// minutes are about 38 days of weather, while the calendar runs through 365 days.
pub const STEPS_PER_YEAR: u32 = 1825;
/// Height of the sea level in the grey value of a Tempestarium grid (`SEA`): grey 0.22 is 0 m.
pub const GRID_SEA_LEVEL: f64 = 0.22;
/// Degrees to radians.
pub const RAD: f64 = std::f64::consts::PI / 180.0;
/// Rain totals of the compressed year are multiplied by this to give a real season (`COMP`):
/// 8760 hours of a year / the 912.5 hours of the model year.
pub const RAIN_SCALE: f64 = 8760.0 / (STEPS_PER_YEAR as f64 * STEP_S / 3600.0);
/// Grid size of the Tempestarium file. Lengths in cells are scaled from this size.
pub const REFERENCE_GRID: usize = 200;
/// Air density, kg/m3 (`RHO`).
pub const AIR_DENSITY: f64 = 1.2;
/// Rotation rate of the Earth, rad/s (`OMEGA`).
pub const EARTH_ROTATION: f64 = 7.2921e-5;
/// Surface friction turns the wind 20 degrees towards low pressure (`INFL`, `TANG`).
pub const INFLOW_ANGLE_DEG: f64 = 20.0;
/// km2 of the Earth's surface for each low or high, at a mean radius of 850 km (`SYN_DENS`).
pub const SYSTEM_DENSITY_KM2: f64 = 2.0e6;
/// mm of water that the soil can hold for plants (`SOILMM`).
pub const SOIL_CAPACITY_MM: f64 = 150.0;
/// Rate at which the sea follows its target temperature, per step (step loop and `TAU_SST`).
pub const SEA_RELAXATION: f64 = 0.0035;
/// Days: the sea follows its target with this delay, so the target is taken this much ahead
/// (`TAU_SST`).
pub const SEA_DELAY_DAYS: f64 = 365.0 / STEPS_PER_YEAR as f64 / SEA_RELAXATION;
/// Degrees of latitude that air moving at 1 m/s travels in 0.6 day: where the incoming air took
/// its temperature (`FETCH`).
pub const FETCH_DEG_PER_MS: f64 = 0.6 * 86400.0 / 111320.0;
/// Points of the inflow profiles, every half degree (`PRO_N` of the custom-latitude variant).
pub const PROFILE_POINTS: usize = 441;
/// Metres per degree of latitude used by the map geometry.
pub const METRES_PER_DEGREE: f64 = 111320.0;

/// The tuning constants of the model (`KC`). They were set by comparing model runs with the
/// ERA5 tables (the "Reality check" of Tempestarium).
pub mod tuning {
    /// 1: the air mass over land follows the calendar (`sdr`, see `season_drift`).
    pub const SEASON_DRIFT: f64 = 1.0;
    /// Day-night gain of the ground forcing (`kd`).
    pub const DAY_GAIN: f64 = 0.9;
    /// Hour of the peak of the ground forcing; the air then peaks near 15:00 (`hpk`).
    pub const PEAK_HOUR: f64 = 9.2;
    /// The land base moves this far towards the interior value, because the model's own sea
    /// wind already makes coasts milder (`c0`).
    pub const INLAND_SHIFT: f64 = 0.15;
    /// Depth of lows and highs against the real pressure variability (`syn`).
    pub const SYSTEM_DEPTH: f64 = 1.72;
    /// Surface wind as a part of the gradient wind (`sfc`).
    pub const SURFACE_WIND: f64 = 0.84;
    /// Surface wind part used for the size of the systems (`sfe`).
    pub const SIZE_WIND: f64 = 0.65;
    /// The drag of the sea grows with the wind; speed scale, m/s (`vc`).
    pub const DRAG_SPEED: f64 = 60.0;
    /// The prevailing wind before that drag (`bgk`).
    pub const PREVAILING_GAIN: f64 = 1.15;
    /// mm of water in the air column for each g/kg of water vapour near the surface (`kw`).
    pub const COLUMN_MM_PER_GKG: f64 = 2.4;
    /// Evaporation, bulk formula with C_E = 1.2e-3, in g/kg of the column each step (`ke`).
    pub const EVAPORATION: f64 = 0.00108;
    /// Water vapour brought by air that flows together (`gc`) and taken by air that spreads
    /// out (`gd`), per step.
    pub const CONVERGENCE_GAIN: f64 = 0.022;
    /// See [`CONVERGENCE_GAIN`] (`gd`).
    pub const DIVERGENCE_GAIN: f64 = 0.022;
    /// Priestley-Taylor coefficient (`pet`).
    pub const PRIESTLEY_TAYLOR: f64 = 1.26;
    /// degC that the air mass gets warmer when 1 g/kg condenses in it (`lh`).
    pub const LATENT_WARMING: f64 = 0.1;
    /// The air mass follows a warmer surface in about 1 day (`kfu`) ...
    pub const AIR_MASS_UP: f64 = 0.021;
    /// ... and a colder surface in about 4 days (`kfs`).
    pub const AIR_MASS_DOWN: f64 = 0.0052;
    /// Part of a warm land air mass that the air mass above takes (`al`).
    pub const LAND_AIR_MASS: f64 = 0.45;
    /// How much of the air mass the surface air feels over land (`bl`) ...
    pub const LAND_COUPLING: f64 = 0.45;
    /// ... and over the sea (`bs`).
    pub const SEA_COUPLING: f64 = 0.35;
    /// Showers over warm land: the column loses this part of its vapour at most (`cvl`).
    pub const SHOWER_LIMIT: f64 = 0.35;
    /// Condensation rate of land showers (`ksh`).
    pub const SHOWER_RATE_LAND: f64 = 0.03;
    /// Condensation rate of sea showers (`kss`).
    pub const SHOWER_RATE_SEA: f64 = 0.1;
    /// Condensation rate of deep convection (`kdc`).
    pub const DEEP_RATE: f64 = 0.25;
    /// Lapse factor of the saturation limit with the height of the ground (`lzq`).
    pub const SATURATION_LAPSE: f64 = 0.4;
    /// The wind above the ground friction against the surface wind over the sea (`trw`).
    pub const TRANSPORT_WIND: f64 = 1.15;
    /// Wind over flat bare land as a part of the wind over the sea (`rgh`).
    pub const LAND_ROUGHNESS: f64 = 0.45;
    /// Extra lift where the wind blows up a slope, m/s for a factor e (`oro`).
    pub const OROGRAPHIC_LIFT: f64 = 2.0;
}

/// The cloud constants of the satellite picture (`SKC`).
pub mod sky {
    pub const KM0: f64 = 0.06;
    pub const KM1: f64 = 0.34;
    pub const KBD: f64 = 0.3;
    pub const KMB: f64 = 0.6;
    pub const KH: f64 = 0.93;
    pub const KHC: f64 = 0.2;
    pub const KHG: f64 = 0.7;
    pub const KHB: f64 = 0.75;
    pub const KL0: f64 = 0.64;
    pub const KL1: f64 = 0.18;
    pub const KLS: f64 = 0.2;
    pub const KLD: f64 = 0.75;
    pub const KLL: f64 = 0.5;
    pub const KU0: f64 = 0.3;
    pub const KU1: f64 = 5.0;
    pub const KUR: f64 = 0.38;
    pub const KURW: f64 = 0.3;
    pub const KUS: f64 = 2.5;
    pub const KUD: f64 = 2.0;
    pub const KUO: f64 = 0.5;
    pub const SHS: f64 = 0.08;
    pub const SHD: f64 = 0.92;
    pub const KUB: f64 = 0.3;
    pub const KUW: f64 = 0.16;
    pub const KUN: f64 = 0.5;
    pub const KUC: f64 = 0.25;
    pub const KC0: f64 = 4.0;
    pub const KC1: f64 = 22.0;
    pub const GRL: f64 = 0.5;
    pub const GRS: f64 = 0.72;
    pub const GKL: f64 = 2.0;
    pub const GKS: f64 = 1.0;
    pub const KLI: f64 = 0.21;
    /// Part of the sky that a full field of high cloud covers.
    pub const OH: f64 = 0.8;
    /// ... of heap cloud on land.
    pub const OUL: f64 = 0.6;
    /// ... of heap cloud at sea.
    pub const OUS: f64 = 0.85;
    /// ... of low cloud.
    pub const OL: f64 = 1.0;
    /// ... of storm cloud.
    pub const OB: f64 = 0.6;
}
