//! ERA5 climate tables by latitude and month (Tempestarium `CLIM`).
//!
//! The tables come from the Tempestarium file with their attribution (see `era5_data.rs`):
//! Contains modified Copernicus Climate Change Service information (ERA5). Neither the European
//! Commission nor ECMWF is responsible for any use of it.
//!
//! A value at a latitude and a day of the year is linear between the 3-degree rows and between
//! the middles of the months, exactly as `CLIM.at` does it.

use std::sync::OnceLock;

use crate::era5_data::RAW_TABLES;

/// Latitude rows of a table (84 S to 84 N, every 3 degrees).
const ROWS: usize = 57;
/// Months of a table.
const MONTHS: usize = 12;
/// Day of the year at the middle of each month (`CLIM.MID`).
pub const MONTH_MIDDLE: [f64; MONTHS] = [
    15.5, 45.0, 74.5, 105.0, 135.5, 166.0, 196.5, 227.5, 258.0, 288.5, 319.0, 349.5,
];

/// One quantity of the tables (the Tempestarium key in brackets).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Var {
    /// Sea-surface temperature, degC (`Ts`).
    SeaSurfaceTemperature,
    /// Air temperature over open sea, degC (`To`).
    SeaAirTemperature,
    /// Air temperature over sea ice, degC (`Tia`).
    IceAirTemperature,
    /// Sea-ice cover, 0-1 (`Ic`).
    SeaIce,
    /// Air temperature over coastal land at sea level, degC (`Tc`).
    CoastTemperature,
    /// Air temperature over interior land at sea level, degC (`Ti`).
    InteriorTemperature,
    /// Day-night range on coastal land, degC (`Dc`).
    CoastDayRange,
    /// Day-night range on interior land, degC (`Di`).
    InteriorDayRange,
    /// Mean east wind over the sea, m/s (`Uo`).
    SeaWindEast,
    /// Mean north wind over the sea, m/s (`Vo`).
    SeaWindNorth,
    /// Mean wind speed over the sea, m/s (`So`).
    SeaWindSpeed,
    /// Sea-level pressure, hPa (`P0`).
    Pressure,
    /// Rain over the sea, mm/day (`Ro`).
    SeaRain,
    /// Water vapour in sea air, g/kg (`Qo`).
    SeaVapour,
    /// East wind at 700 hPa (steers the storms), m/s (`U7`).
    SteeringEast,
    /// North wind at 700 hPa, m/s (`V7`).
    SteeringNorth,
    /// How much the pressure varies, hPa (`psd`).
    PressureSpread,
    /// Rain on land, mm/day (`Rl`).
    LandRain,
    /// Rain on coastal land, mm/day (`Rc`).
    CoastRain,
    /// Cloud over the sea, 0-1 (`Co`).
    SeaCloud,
    /// Cloud over land, 0-1 (`Cl`).
    LandCloud,
    /// Wind over land, m/s (`Sl`).
    LandWind,
    /// Snow cover, 0-1 (`Sn`).
    SnowCover,
    /// Gale frequency above 13.9 m/s, % (`w14`).
    Gale14,
    /// Gale frequency above 17.2 m/s, % (`w17`).
    Gale17,
    /// Wet time on coastal land, % (`r01c`).
    CoastWetTime,
    /// Frost time, % (`frc`).
    FrostTime,
    /// Evaporation from the sea, mm/day (`Eo`).
    SeaEvaporation,
    /// How much the wind speed varies, m/s (`wsd`).
    WindSpread,
    /// Pressure change in 24 hours, hPa (`p24`).
    PressureChange24,
    /// Wet time over the sea, % (`r01o`).
    SeaWetTime,
    /// Evaporation on low land, mm/day (`El`).
    LandEvaporation,
    /// Water vapour on low land, g/kg (`Ql`).
    LandVapour,
}

impl Var {
    /// All quantities in the order of the Tempestarium file.
    pub const ALL: [Var; 33] = [
        Var::SeaSurfaceTemperature,
        Var::SeaAirTemperature,
        Var::IceAirTemperature,
        Var::SeaIce,
        Var::CoastTemperature,
        Var::InteriorTemperature,
        Var::CoastDayRange,
        Var::InteriorDayRange,
        Var::SeaWindEast,
        Var::SeaWindNorth,
        Var::SeaWindSpeed,
        Var::Pressure,
        Var::SeaRain,
        Var::SeaVapour,
        Var::SteeringEast,
        Var::SteeringNorth,
        Var::PressureSpread,
        Var::LandRain,
        Var::CoastRain,
        Var::SeaCloud,
        Var::LandCloud,
        Var::LandWind,
        Var::SnowCover,
        Var::Gale14,
        Var::Gale17,
        Var::CoastWetTime,
        Var::FrostTime,
        Var::SeaEvaporation,
        Var::WindSpread,
        Var::PressureChange24,
        Var::SeaWetTime,
        Var::LandEvaporation,
        Var::LandVapour,
    ];

    /// The Tempestarium key of the quantity.
    pub fn key(self) -> &'static str {
        RAW_TABLES[self as usize].key
    }
}

/// The decoded tables.
pub struct Era5 {
    tables: Vec<[f32; ROWS * MONTHS]>,
}

impl Era5 {
    /// The tables, decoded once (`v / scale + offset`, stored as f32 like the Float32Array of
    /// the source).
    pub fn get() -> &'static Era5 {
        static TABLES: OnceLock<Era5> = OnceLock::new();
        TABLES.get_or_init(|| Era5 {
            tables: RAW_TABLES
                .iter()
                .map(|t| {
                    let mut a = [0.0f32; ROWS * MONTHS];
                    for (out, &v) in a.iter_mut().zip(t.values.iter()) {
                        *out = (f64::from(v) / t.scale + t.offset) as f32;
                    }
                    a
                })
                .collect(),
        })
    }

    /// The value of `var` at latitude `lat` (degrees north) and day of the year `day`
    /// (`CLIM.at`).
    pub fn at(&self, var: Var, lat: f64, day: f64) -> f64 {
        let table = &self.tables[var as usize];
        let f = (lat.clamp(-84.0, 84.0) + 84.0) / 3.0;
        let row = (f as usize).min(ROWS - 2);
        let u = f - row as f64;
        let (m0, m1, w) = month_weights(day);
        let a = row * MONTHS;
        let b = a + MONTHS;
        let v = |i: usize| f64::from(table[i]);
        (v(a + m0) * (1.0 - w) + v(a + m1) * w) * (1.0 - u)
            + (v(b + m0) * (1.0 - w) + v(b + m1) * w) * u
    }

    /// Mean of `var` over the three months of season `season` (0 spring ... 3 winter of the
    /// northern hemisphere) at latitude `lat` (`CLIM.season`).
    pub fn season_mean(&self, var: Var, lat: f64, season: usize) -> f64 {
        const SEASON_MONTHS: [[usize; 3]; 4] = [[2, 3, 4], [5, 6, 7], [8, 9, 10], [11, 0, 1]];
        let mut sum = 0.0;
        for m in SEASON_MONTHS[season % 4] {
            sum += self.at(var, lat, MONTH_MIDDLE[m]);
        }
        sum / 3.0
    }
}

/// The two months around `day` and the weight of the second one.
fn month_weights(day: f64) -> (usize, usize, f64) {
    let d = ((day % 365.0) + 365.0) % 365.0;
    let mut m0 = MONTHS - 1;
    let mut d0 = MONTH_MIDDLE[MONTHS - 1] - 365.0;
    for (m, &mid) in MONTH_MIDDLE.iter().enumerate() {
        if mid <= d {
            m0 = m;
            d0 = mid;
        }
    }
    let m1 = (m0 + 1) % MONTHS;
    let d1 = if m1 == 0 {
        if d0 < 0.0 {
            MONTH_MIDDLE[0]
        } else {
            MONTH_MIDDLE[0] + 365.0
        }
    } else {
        MONTH_MIDDLE[m1]
    };
    (m0, m1, (d - d0) / (d1 - d0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_quantity_has_its_tempestarium_key() {
        let keys: Vec<&str> = Var::ALL.iter().map(|v| v.key()).collect();
        assert_eq!(keys[0], "Ts");
        assert_eq!(keys[11], "P0");
        assert_eq!(keys[32], "Ql");
        assert_eq!(Var::ALL.len(), RAW_TABLES.len());
    }

    #[test]
    fn values_at_month_middles_are_the_table_values() {
        let t = Era5::get();
        // 84 S is row 0; the value at the middle of January is the stored January value.
        let stored = f64::from(t.tables[Var::Pressure as usize][0]);
        assert_eq!(t.at(Var::Pressure, -84.0, 15.5), stored);
        assert_eq!(t.at(Var::Pressure, -90.0, 15.5), stored);
    }

    #[test]
    fn sea_is_warmer_at_the_equator_than_near_the_poles() {
        let t = Era5::get();
        let tropic = t.season_mean(Var::SeaSurfaceTemperature, 0.0, 1);
        let polar = t.season_mean(Var::SeaSurfaceTemperature, 66.0, 3);
        assert!(tropic > 25.0 && polar < 5.0, "{tropic} {polar}");
    }

    #[test]
    fn days_wrap_round_the_year() {
        let t = Era5::get();
        let a = t.at(Var::CoastTemperature, 45.0, 10.0);
        let b = t.at(Var::CoastTemperature, 45.0, 375.0);
        assert_eq!(a, b);
    }
}
