//! The real-world climate of each map row (Tempestarium `climRows`, `rows`, `seasonDrift`,
//! `solar`), refreshed as the calendar moves on.

use terrane_core::ops::fmath;

use crate::constants::{EARTH_ROTATION, PROFILE_POINTS, RAD, SEA_DELAY_DAYS, tuning};
use crate::era5::{Era5, MONTH_MIDDLE, Var};
use crate::geometry::Geometry;

/// Solar constant, W/m2 (`solar`).
const SOLAR_CONSTANT: f64 = 1361.0;
/// Tilt of the Earth's axis, degrees (`solar`).
const AXIAL_TILT_DEG: f64 = 23.44;
/// Day of the year of the March equinox (`solar`).
const EQUINOX_DAY: f64 = 80.0;
/// The calendar moved on by a day or two since the last refresh: then the air mass drifts with
/// it (`rows`).
const REFRESH_DAYS: f64 = 1.2;
/// A move of the calendar by up to this many days is a drift, not a jump (`rows`).
const DRIFT_MAX_DAYS: f64 = 4.0;
/// Clamp of the large-scale rising rate (`RCB`, `RCBl`).
const RISING_LIMIT: f64 = 0.25;

/// The sun at one place and time (`solar`).
pub(crate) struct Sun {
    /// Mean sunshine of the day at the top of the air, W/m2 (`Qm`).
    pub daily_mean: f64,
    /// Sine of the height of the sun (`sinEl`).
    pub sin_elevation: f64,
    /// East-west position of the sun: 1 in the morning, -1 in the evening (`sunE`).
    pub east: f64,
}

/// The sun on day `day` at hour `hour` and latitude `lat_deg` (`solar`).
pub(crate) fn sun(day: f64, hour: f64, lat_deg: f64) -> Sun {
    let dec = AXIAL_TILT_DEG
        * fmath::sin64(2.0 * std::f64::consts::PI * (day - EQUINOX_DAY) / 365.0)
        * RAD;
    let lat = lat_deg * RAD;
    let (sin_lat, cos_lat) = (fmath::sin64(lat), fmath::cos64(lat));
    let (sin_dec, cos_dec) = (fmath::sin64(dec), fmath::cos64(dec));
    let h0 = fmath::acos64((-fmath::tan64(lat) * fmath::tan64(dec)).clamp(-1.0, 1.0));
    let daily_mean = SOLAR_CONSTANT / std::f64::consts::PI
        * (h0 * sin_lat * sin_dec + cos_lat * cos_dec * fmath::sin64(h0));
    let ha = (hour - 12.0) * 15.0 * RAD;
    Sun {
        daily_mean,
        sin_elevation: sin_lat * sin_dec + cos_lat * cos_dec * fmath::cos64(ha),
        east: -fmath::sin64(ha),
    }
}

/// Coriolis parameter, with a linear ramp inside 6 degrees of the equator (`fEff`).
pub(crate) fn coriolis_effective(lat: f64) -> f64 {
    let ramp = 2.0 * EARTH_ROTATION * fmath::sin64(6.0 * RAD);
    if lat.abs() > 6.0 {
        2.0 * EARTH_ROTATION * fmath::sin64(lat * RAD)
    } else {
        ramp * lat / 6.0
    }
}

/// Per-row climate, one value per map row (f32 like the Float32Arrays of the source).
pub(crate) struct RowClimate {
    /// Mean sunshine of the day (`RQ`).
    pub sun_mean: Vec<f32>,
    /// Sine of the sun height now (`RS`).
    pub sun_sin: Vec<f32>,
    /// Sea-surface temperature (`RTs`), its yearly mean (`RTsA`) and its value ahead by the sea
    /// delay (`RTsF`).
    pub sst: Vec<f32>,
    pub sst_annual: Vec<f32>,
    pub sst_ahead: Vec<f32>,
    /// Sea minus sea-air temperature (`RDel`).
    pub sea_air_delta: Vec<f32>,
    /// Air over sea ice (`RTia`) and sea-ice cover (`RIc`).
    pub ice_air: Vec<f32>,
    pub sea_ice: Vec<f32>,
    /// Air over coastal (`RTc`) and interior (`RTi`) land; their day ranges (`RDc`, `RDi`).
    pub coast_t: Vec<f32>,
    pub interior_t: Vec<f32>,
    pub coast_range: Vec<f32>,
    pub interior_range: Vec<f32>,
    /// Wind over the sea: speed (`RSo`), east (`RUo`), north (`RVo`); pressure (`RP0`).
    pub wind_speed: Vec<f32>,
    pub wind_east: Vec<f32>,
    pub wind_north: Vec<f32>,
    pub pressure: Vec<f32>,
    /// Snow cover (`RSn`), land cloud (`RKl`), sea cloud (`RKo`).
    pub snow_cover: Vec<f32>,
    pub land_cloud: Vec<f32>,
    pub sea_cloud: Vec<f32>,
    /// Water vapour of sea air (`RQo`) and land air (`RQl`); soil wetness at the start (`RM0`).
    pub sea_vapour: Vec<f32>,
    pub land_vapour: Vec<f32>,
    pub soil_start: Vec<f32>,
    /// Rain minus evaporation per step in g/kg of column, sea (`RABo`) and land (`RABl`).
    pub sea_import: Vec<f32>,
    pub land_import: Vec<f32>,
    /// Large-scale rising rate, sea (`RCB`) and land (`RCBl`).
    pub sea_rising: Vec<f32>,
    pub land_rising: Vec<f32>,
    /// Coriolis parameter (`FCOR`) and the upwelling weight (`UPK`).
    pub coriolis: Vec<f32>,
    pub upwelling: Vec<f32>,
    /// Prevailing wind of the row, grid axes (`UB`, `VB`; y points south).
    pub prevailing_u: Vec<f32>,
    pub prevailing_v: Vec<f32>,
    /// Inflow profiles every half degree from `profile_start`: sea-air temperature (`PROT`)
    /// and water vapour (`PROQ`).
    pub inflow_t: Vec<f32>,
    pub inflow_q: Vec<f32>,
    pub profile_start: f64,
    /// Day of the last refresh (`climDay`; -999 = none).
    pub day: f64,
    old_coast_t: Vec<f32>,
    old_interior_t: Vec<f32>,
    old_sea_air: Vec<f32>,
}

impl RowClimate {
    /// The rows of a map (the per-row part of `setGeometry`).
    pub(crate) fn new(geo: &Geometry) -> Self {
        let n = geo.n;
        let zeros = || vec![0.0f32; n];
        let era5 = Era5::get();
        let mut rows = RowClimate {
            sun_mean: zeros(),
            sun_sin: zeros(),
            sst: zeros(),
            sst_annual: zeros(),
            sst_ahead: zeros(),
            sea_air_delta: zeros(),
            ice_air: zeros(),
            sea_ice: zeros(),
            coast_t: zeros(),
            interior_t: zeros(),
            coast_range: zeros(),
            interior_range: zeros(),
            wind_speed: zeros(),
            wind_east: zeros(),
            wind_north: zeros(),
            pressure: zeros(),
            snow_cover: zeros(),
            land_cloud: zeros(),
            sea_cloud: zeros(),
            sea_vapour: zeros(),
            land_vapour: zeros(),
            soil_start: zeros(),
            sea_import: zeros(),
            land_import: zeros(),
            sea_rising: zeros(),
            land_rising: zeros(),
            coriolis: zeros(),
            upwelling: zeros(),
            prevailing_u: zeros(),
            prevailing_v: zeros(),
            inflow_t: vec![0.0; PROFILE_POINTS],
            inflow_q: vec![0.0; PROFILE_POINTS],
            profile_start: 0.0,
            day: -999.0,
            old_coast_t: zeros(),
            old_interior_t: zeros(),
            old_sea_air: zeros(),
        };
        for y in 0..n {
            let lat = geo.lat_of(y as f64);
            rows.coriolis[y] = (2.0 * EARTH_ROTATION * fmath::sin64(lat * RAD)) as f32;
            rows.upwelling[y] = (lat.abs() / 4.0).min(1.0) as f32;
            let mut sum = 0.0;
            for day in MONTH_MIDDLE {
                sum += era5.at(Var::SeaSurfaceTemperature, lat, day);
            }
            rows.sst_annual[y] = (sum / 12.0) as f32;
        }
        rows
    }

    /// Sun of every row at `day`, `hour`; the table climate when the calendar moved on by more
    /// than 1.2 days, and then the drift of the land air mass (`rows`). Returns true when the
    /// air mass must drift ([`RowClimate::season_drift`]).
    pub(crate) fn refresh(&mut self, geo: &Geometry, day: f64, hour: f64) -> bool {
        for y in 0..geo.n {
            let s = sun(day, hour, geo.lat_of(y as f64));
            self.sun_mean[y] = s.daily_mean as f32;
            self.sun_sin[y] = s.sin_elevation as f32;
        }
        if (day - self.day).abs() <= REFRESH_DAYS {
            return false;
        }
        let moved = ((day - self.day) % 365.0 + 547.5) % 365.0 - 182.5;
        let drift = self.day > -900.0 && moved > 0.0 && moved < DRIFT_MAX_DAYS;
        if drift {
            self.old_coast_t.copy_from_slice(&self.coast_t);
            self.old_interior_t.copy_from_slice(&self.interior_t);
            for y in 0..geo.n {
                self.old_sea_air[y] =
                    (f64::from(self.sst[y]) - f64::from(self.sea_air_delta[y])) as f32;
            }
        }
        self.load(geo, day);
        drift
    }

    /// The table climate of every row at `day` (`climRows`).
    fn load(&mut self, geo: &Geometry, day: f64) {
        self.day = day;
        let era5 = Era5::get();
        for y in 0..geo.n {
            let lat = geo.lat_of(y as f64);
            let g = |v: Var| era5.at(v, lat, day);
            let f = |v: f64| v as f32;
            self.sst[y] = f(g(Var::SeaSurfaceTemperature));
            let sst = f64::from(self.sst[y]);
            let trend = era5.at(Var::SeaSurfaceTemperature, lat, day + 4.0)
                - era5.at(Var::SeaSurfaceTemperature, lat, day - 4.0);
            self.sst_ahead[y] = f(sst + SEA_DELAY_DAYS * trend / 8.0);
            self.sea_ice[y] = f(g(Var::SeaIce));
            self.ice_air[y] = f(g(Var::IceAirTemperature).min(-1.8));
            self.sea_air_delta[y] = f((sst - g(Var::SeaAirTemperature)).clamp(-0.5, 3.5));
            self.coast_t[y] = f(g(Var::CoastTemperature));
            self.interior_t[y] = f(g(Var::InteriorTemperature));
            self.coast_range[y] = f(g(Var::CoastDayRange));
            self.interior_range[y] = f(g(Var::InteriorDayRange));
            self.wind_speed[y] = f(g(Var::SeaWindSpeed));
            self.wind_east[y] = f(g(Var::SeaWindEast));
            self.wind_north[y] = f(g(Var::SeaWindNorth));
            self.pressure[y] = f(g(Var::Pressure));
            self.snow_cover[y] = f(g(Var::SnowCover));
            self.land_cloud[y] = f(g(Var::LandCloud));
            self.sea_cloud[y] = f(g(Var::SeaCloud));
            self.load_water(y, &g);
        }
        self.load_profiles(geo, day);
    }

    /// The water budget of row `y` (`climRows`, second part).
    fn load_water(&mut self, y: usize, g: &dyn Fn(Var) -> f64) {
        let f = |v: f64| v as f32;
        let kw = tuning::COLUMN_MM_PER_GKG;
        let sea_rain = f64::from(f(g(Var::SeaRain)));
        self.sea_vapour[y] = f(g(Var::SeaVapour));
        self.land_vapour[y] = f(g(Var::LandVapour).max(0.6));
        self.soil_start[y] =
            f((g(Var::LandRain) / (g(Var::LandEvaporation) + 1.5)).clamp(0.1, 0.9));
        self.sea_import[y] = f((sea_rain - g(Var::SeaEvaporation)) / kw / 48.0);
        self.land_import[y] = f((g(Var::LandRain) - g(Var::LandEvaporation)) / kw / 48.0);
        let rising = |import: f32, vapour: f32| {
            let r = f64::from(import) / f64::from(vapour).max(1.5) / 0.036;
            f(r.clamp(-RISING_LIMIT, RISING_LIMIT))
        };
        self.sea_rising[y] = rising(self.sea_import[y], self.sea_vapour[y]);
        self.land_rising[y] = rising(self.land_import[y], self.land_vapour[y]);
    }

    /// Sea air of the latitude the inflowing air comes from, every half degree (`PROT`,
    /// `PROQ`).
    fn load_profiles(&mut self, geo: &Geometry, day: f64) {
        let era5 = Era5::get();
        self.profile_start = geo.lat_south.min(geo.lat_north) - 20.0;
        for k in 0..PROFILE_POINTS {
            let lat = self.profile_start + k as f64 * 0.5;
            let ice = era5.at(Var::SeaIce, lat, day).min(1.0);
            let ice_air = era5.at(Var::IceAirTemperature, lat, day).min(-1.8);
            self.inflow_t[k] =
                (era5.at(Var::SeaAirTemperature, lat, day) * (1.0 - ice) + ice_air * ice) as f32;
            self.inflow_q[k] = era5.at(Var::SeaVapour, lat, day) as f32;
        }
    }

    /// Value of an inflow profile at latitude `lat` (`pro`).
    pub(crate) fn profile(&self, profile: &[f32], lat: f64) -> f64 {
        let f = ((lat - self.profile_start) * 2.0).clamp(0.0, PROFILE_POINTS as f64 - 1.001);
        let k = f as usize;
        let (a, b) = (f64::from(profile[k]), f64::from(profile[k + 1]));
        a + (b - a) * (f - k as f64)
    }

    /// Base temperature of land at sea level for continentality `cont` in row `y` (`landBase`).
    pub(crate) fn land_base(&self, y: usize, cont: f32) -> f64 {
        let (c, i) = (f64::from(self.coast_t[y]), f64::from(self.interior_t[y]));
        c + (i - c) * (f64::from(cont) + tuning::INLAND_SHIFT)
    }

    /// Sea-air temperature of row `y` (`RTs - RDel`).
    pub(crate) fn sea_air(&self, y: usize) -> f64 {
        f64::from(self.sst[y]) - f64::from(self.sea_air_delta[y])
    }

    /// The air mass over land follows the calendar: the seasonal change of the land climate goes
    /// into it directly (`seasonDrift`). `air_mass` is `TF`.
    pub(crate) fn season_drift(&self, n: usize, land: &[bool], cont: &[f32], air_mass: &mut [f32]) {
        for i in (0..n * n).filter(|&i| land[i]) {
            let y = i / n;
            let cn = f64::from(cont[i]) + tuning::INLAND_SHIFT;
            let air = |coast: f32, interior: f32, sea_air: f64| {
                let l = f64::from(coast) + (f64::from(interior) - f64::from(coast)) * cn;
                if l > sea_air {
                    sea_air + tuning::LAND_AIR_MASS * (l - sea_air)
                } else {
                    l
                }
            };
            let before = air(
                self.old_coast_t[y],
                self.old_interior_t[y],
                f64::from(self.old_sea_air[y]),
            );
            let now = air(self.coast_t[y], self.interior_t[y], self.sea_air(y));
            air_mass[i] = (f64::from(air_mass[i]) + tuning::SEASON_DRIFT * (now - before)) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summer_noon_sun_is_high_in_the_north() {
        let s = sun(172.0, 12.0, 45.0);
        assert!(
            s.sin_elevation > 0.9 && s.daily_mean > 450.0,
            "{} {}",
            s.sin_elevation,
            s.daily_mean
        );
        let w = sun(355.0, 12.0, 45.0);
        assert!(w.daily_mean < 150.0);
        assert!(sun(172.0, 0.0, 45.0).sin_elevation < 0.0);
    }

    #[test]
    fn rows_follow_the_map_latitudes() {
        let geo = Geometry::new(200, 1560.0, 42.0).unwrap();
        let mut rows = RowClimate::new(&geo);
        rows.refresh(&geo, 200.0, 12.0);
        // The south edge is warmer than the north edge in summer.
        assert!(rows.coast_t[199] > rows.coast_t[0]);
        assert!(rows.coriolis[0] > rows.coriolis[199]);
        assert!(rows.profile(&rows.inflow_t, 30.0) > rows.profile(&rows.inflow_t, 55.0));
    }

    #[test]
    fn a_small_calendar_step_drifts_and_a_jump_does_not() {
        let geo = Geometry::new(100, 1000.0, 50.0).unwrap();
        let mut rows = RowClimate::new(&geo);
        assert!(!rows.refresh(&geo, 100.0, 12.0));
        assert!(!rows.refresh(&geo, 101.0, 12.0));
        assert!(rows.refresh(&geo, 101.5, 12.0));
        assert!(!rows.refresh(&geo, 200.0, 12.0));
    }
}
