//! The physics of each air column (the main loop of Tempestarium `step`).
//!
//! For each cell, after the transport: the air mass follows the surface below it (fast over a
//! warmer surface, slowly over a colder one); the surface air follows the ground and feels the
//! air mass; air that comes down a slope warms (foehn). The saturation limit is that of the air
//! mass at the height of the ground, lower in rising air and on the windward side of a
//! mountain. The water budget adds the ERA5 rain-minus-evaporation import and the flow-together
//! term (its slow mean is taken away, so it only moves water). Showers and deep convection let
//! the column lose water before it is full; evaporation comes from the sea (bulk formula), from
//! lakes, and from land (Priestley-Taylor energy limit). Water above the limit condenses, cloud
//! water above 0.35 falls as rain, or as snow below 0.6 degC. Snow lies and melts; rain and melt
//! fill the soil (150 mm), which drains slowly and runs off when nearly full.

use super::Model;
use super::surface::{LAPSE_C_PER_KM, SNOW_COVER_MM, flag};
use crate::MountainAir;
use crate::bands::rows_mut;
use crate::constants::{SOIL_CAPACITY_MM, STEP_S, tuning};
use crate::vapour::saturation;

/// Slots of the output bands of the column loop, in the order of `column_physics`.
mod out {
    pub const TA: usize = 0;
    pub const AIR_MASS: usize = 1;
    pub const Q: usize = 2;
    pub const CLOUD: usize = 3;
    pub const SNOW: usize = 4;
    pub const SOIL: usize = 5;
    pub const PRECIP: usize = 6;
    pub const SNOWING: usize = 7;
    pub const LARGE_SCALE: usize = 8;
    pub const SHOWERS: usize = 9;
    pub const DEEP: usize = 10;
    pub const SURFACE_EXCESS: usize = 11;
    pub const SEASON_PRECIP: usize = 12;
    pub const SEASON_SNOWFALL: usize = 13;
}

/// Steps in one hour (precipitation per step to mm/h).
const STEPS_PER_HOUR: f64 = 2.0;
/// Part of the way the surface air goes to its target each step.
const SURFACE_AIR_RATE: f64 = 0.12;
/// Warming of air that comes down a slope, degC per unit of downslope wind.
const FOEHN_WARMING: f64 = 0.6;
/// Stability of the air, 1/s (Brunt-Vaisala frequency of the standard atmosphere, which cools
/// by 6.5 degC per km: `sqrt(9.81 / 288 * (0.0098 - 0.0065))`).
const STABILITY: f64 = 0.0106;
/// In calm air the warm slopes still lift the air by this much, m.
const LEAST_CLIMB_M: f64 = 300.0;
/// Rising air holds less water: drop of the saturation limit per unit of rise.
const RISING_DRYING: f64 = 0.22;
/// Sea water evaporates at this part of the saturation value of fresh water (salt).
const SALT_WATER_SATURATION: f64 = 0.98;
/// Sunlight at the top of the air, W/m2.
const SOLAR_CONSTANT: f64 = 1361.0;
/// Water evaporated in one step by 1 W/m2 times the Priestley-Taylor coefficient, mm
/// (1.26 x 1800 s / 2.45e6 J/kg, as rounded in the source).
const MM_PER_STEP_PER_WM2: f64 = 9.257e-4;
/// The Priestley-Taylor coefficient in that value; the tuned `tuning::PRIESTLEY_TAYLOR` takes
/// its place.
const PRIESTLEY_TAYLOR_ALPHA: f64 = 1.26;
/// Psychrometric constant, g/kg per degC at sea level (as used with the Magnus slope).
const PSYCHROMETRIC: f64 = 0.066;
/// Snow falls below this air temperature, degC.
const SNOW_BELOW_C: f64 = 0.6;
/// Melt per step for each degC of ground above 0, mm.
const MELT_MM_PER_C: f64 = 0.17;
/// Cloud water above this falls out, g/kg.
const RAIN_THRESHOLD: f64 = 0.35;
/// Part of the cloud water above the threshold that falls out each step.
const RAIN_RATE: f64 = 0.35;
/// Cloud water left after evaporation of small droplets each step.
const CLOUD_KEEP: f64 = 0.995;
/// Steps of the slow mean of the flow-together term (about 4 days).
const CONVERGENCE_MEAN_STEPS: f64 = 192.0;
/// Soil above this wetness runs off fast.
const SOIL_FULL: f64 = 0.8;

/// The per-cell inputs and settings that do not change in one step.
struct StepInputs {
    /// Plants are growing (0.35-1.4; all year in the tropics) (`vegS`).
    growth: f64,
    /// Slow means of the flow-together term, sea and land (`CVM[0]`, `CVM[1]`).
    mean_sea: f64,
    mean_land: f64,
}

/// Where a column is and what is below it.
#[derive(Clone, Copy)]
struct Site {
    /// Cell index and its offset in the band.
    i: usize,
    o: usize,
    y: usize,
    land: bool,
    ocean: bool,
    lake: bool,
    ice: bool,
    /// Temperature of the surface: ground on land, water elsewhere, degC.
    ts: f64,
    /// Surface wind speed, m/s.
    speed: f64,
    /// Cooling of the air up to the ground height, degC.
    lift_z: f64,
}

/// The values of one column during the step.
struct Column {
    ta: f64,
    tf: f64,
    qv: f64,
    cw: f64,
}

impl Model {
    /// Column physics of every cell; season `season` collects the precipitation.
    pub(super) fn column_physics(&mut self, season: usize, day: f64) {
        let n = self.geo.n;
        let south = if self.geo.southern() { 182.5 } else { 0.0 };
        let tropics = (1.0 - self.geo.centre_lat.abs() / 20.0).max(0.0);
        let phase = terrane_core::ops::fmath::sin64(
            2.0 * std::f64::consts::PI * (day - 80.0 + south) / 365.0,
        );
        let growth = (0.35 + 0.65 * (phase + 0.25).max(0.0)) * (1.0 - tropics) + 0.9 * tropics;
        let inputs = StepInputs {
            growth,
            mean_sea: self.convergence_mean[0],
            mean_land: self.convergence_mean[1],
        };
        let mut fields = std::mem::replace(&mut self.fields, super::Fields::new(0));
        let mut precip_acc = std::mem::take(&mut self.season_precip[season]);
        let mut snow_acc = std::mem::take(&mut self.season_snowfall[season]);
        let this = &*self;
        let f = &mut fields;
        let read = ColumnReads {
            ta_adv: &f.ta_adv,
            tf_adv: &f.air_mass_adv,
            q_adv: &f.q_adv,
            cloud_adv: &f.cloud_adv,
            ts: &f.ts,
            sst: &f.sst,
            u: &f.u,
            v: &f.v,
            u0: &f.u0,
            v0: &f.v0,
            conv: &f.conv,
            ice: &f.ice,
        };
        let mut outs = [
            &mut f.ta[..],
            &mut f.air_mass[..],
            &mut f.q[..],
            &mut f.cloud[..],
            &mut f.snow[..],
            &mut f.soil[..],
            &mut f.precip[..],
            &mut f.snowing[..],
            &mut f.large_scale[..],
            &mut f.showers[..],
            &mut f.deep[..],
            &mut f.surface_excess[..],
            &mut precip_acc[..],
            &mut snow_acc[..],
        ];
        let sums = rows_mut(n, &mut outs, |band, s| {
            let mut sums = [0.0f64; 4];
            for (r, y) in band.enumerate() {
                for x in 0..n {
                    this.column(y * n + x, r * n + x, &read, &inputs, s, &mut sums);
                }
            }
            sums
        });
        self.fields = fields;
        self.season_precip[season] = precip_acc;
        self.season_snowfall[season] = snow_acc;
        self.fold_convergence(&sums);
    }

    /// Adds the flow-together sums of the bands (in band order) to the slow means.
    fn fold_convergence(&mut self, sums: &[[f64; 4]]) {
        let cvm = &mut self.convergence_mean;
        for b in sums {
            for (k, value) in b.iter().enumerate() {
                cvm[2 + k] += value;
            }
        }
        if cvm[3] > 0.0 {
            cvm[0] += (cvm[2] / cvm[3] - cvm[0]) / CONVERGENCE_MEAN_STEPS;
        }
        if cvm[5] > 0.0 {
            cvm[1] += (cvm[4] / cvm[5] - cvm[1]) / CONVERGENCE_MEAN_STEPS;
        }
        cvm[2..].fill(0.0);
    }

    /// One column: cell `i`, band offset `o`. `s` are the output bands (see [`out`]); `sums`
    /// collects the flow-together sums (sea qv*g, sea qv, land qv*g, land qv).
    fn column(
        &self,
        i: usize,
        o: usize,
        read: &ColumnReads,
        inputs: &StepInputs,
        s: &mut [&mut [f32]],
        sums: &mut [f64; 4],
    ) {
        let site = self.site(i, o, read);
        let mut col = Column {
            ta: f64::from(read.ta_adv[i]),
            tf: f64::from(read.tf_adv[i]),
            qv: f64::from(read.q_adv[i]),
            cw: f64::from(read.cloud_adv[i]),
        };
        let (u, v) = (f64::from(read.u[i]), f64::from(read.v[i]));
        let upslope =
            u * f64::from(self.statics.slope_x[i]) + v * f64::from(self.statics.slope_y[i]);
        self.warm_air(&site, &mut col, upslope);
        let cv = f64::from(read.conv[i]);
        let (u0, v0) = (f64::from(read.u0[i]), f64::from(read.v0[i]));
        let approach = tuning::TRANSPORT_WIND * (u0 * u0 + v0 * v0).sqrt();
        let limit = self.saturation_limit(&site, &col, cv, upslope, approach);
        let rising = if site.land {
            self.rows.land_rising[site.y]
        } else {
            self.rows.sea_rising[site.y]
        };
        self.water_budget(
            &mut col,
            site.land,
            site.y,
            cv - f64::from(rising),
            inputs,
            sums,
        );
        let surface = if site.ocean {
            site.ts
        } else {
            site.ts + site.lift_z
        };
        let dz = surface - col.tf;
        let (shower, deep) = convection(&site, &col, cv, dz);
        col.qv += self.evaporation(&site, &col, read, inputs, s);
        let shower = shower.min(tuning::SHOWER_LIMIT);
        let full = if col.qv > limit { 1.0 } else { 0.0 };
        let large_scale = f64::from(s[out::LARGE_SCALE][o]);
        s[out::LARGE_SCALE][o] = (large_scale + 0.35 * (full - large_scale)) as f32;
        condense(&mut col, limit, shower, deep, site.ocean);
        precipitate(&site, &mut col, s);
        s[out::TA][o] = col.ta as f32;
        s[out::AIR_MASS][o] = col.tf as f32;
        s[out::Q][o] = col.qv as f32;
        s[out::CLOUD][o] = col.cw as f32;
        s[out::SHOWERS][o] = shower as f32;
        s[out::DEEP][o] = deep as f32;
        s[out::SURFACE_EXCESS][o] = dz as f32;
    }

    /// Where cell `i` is and what is below it.
    fn site(&self, i: usize, o: usize, read: &ColumnReads) -> Site {
        let st = &self.statics;
        let (u, v) = (f64::from(read.u[i]), f64::from(read.v[i]));
        Site {
            i,
            o,
            y: i / self.geo.n,
            land: st.land[i],
            ocean: st.ocean[i],
            lake: st.lake[i],
            ice: read.ice[i] != 0.0,
            ts: f64::from(if st.land[i] { read.ts[i] } else { read.sst[i] }),
            speed: (u * u + v * v).sqrt(),
            lift_z: LAPSE_C_PER_KM * f64::from(st.elevation[i]) / 1000.0,
        }
    }

    /// The air mass follows the surface below it; the surface air follows the ground and feels
    /// the air mass; air that comes down a slope warms (foehn).
    fn warm_air(&self, site: &Site, col: &mut Column, upslope: f64) {
        let rows = &self.rows;
        let Site {
            i,
            y,
            land,
            ocean,
            ice,
            ts,
            lift_z,
            ..
        } = *site;
        let sea_air = rows.sea_air(y);
        let surface_air = if ocean {
            if ice {
                f64::from(rows.ice_air[y])
            } else {
                ts - f64::from(rows.sea_air_delta[y])
            }
        } else if land {
            let land_base = rows.land_base(y, self.statics.continentality[i]);
            if land_base > sea_air {
                sea_air + tuning::LAND_AIR_MASS * (land_base - sea_air)
            } else {
                land_base
            }
        } else {
            ts + lift_z
        };
        let rate = if surface_air > col.tf {
            tuning::AIR_MASS_UP
        } else if ocean {
            0.5 * (tuning::AIR_MASS_UP + tuning::AIR_MASS_DOWN)
        } else {
            tuning::AIR_MASS_DOWN
        };
        col.tf += rate * (surface_air - col.tf);
        let felt = if land {
            ts + tuning::LAND_COUPLING * (col.tf - surface_air)
        } else if ocean {
            if ice {
                surface_air
            } else {
                surface_air + tuning::SEA_COUPLING * (col.tf - surface_air)
            }
        } else {
            ts
        };
        col.ta += SURFACE_AIR_RATE * (felt - col.ta);
        if upslope < 0.0 {
            col.ta += -upslope * FOEHN_WARMING;
        }
    }

    /// Saturation limit of the column: that of the air mass at the height of the ground, lower
    /// in rising air and on the windward side of a mountain.
    fn saturation_limit(
        &self,
        site: &Site,
        col: &Column,
        cv: f64,
        upslope: f64,
        approach: f64,
    ) -> f64 {
        let (cooling, rise) = match self.settings.mountain_air {
            MountainAir::FlowsAround => {
                let climb = climb(f64::from(self.statics.elevation[site.i]), approach);
                // In one step the air cannot rise by more than the ground that it climbs. Without
                // this, a steep coast lifts the air for the whole step, although the air crosses
                // the cell in a few minutes.
                let rise = (upslope * climb.slope_share).min(climb.height_m / STEP_S);
                (LAPSE_C_PER_KM * climb.height_m / 1000.0, rise)
            }
            MountainAir::AllLifted => (site.lift_z, upslope),
        };
        let mut limit = saturation(col.tf - tuning::SATURATION_LAPSE * cooling)
            * (1.0 - RISING_DRYING * cv.clamp(-1.0, 1.5));
        if rise > 0.0 {
            limit *= terrane_core::ops::fmath::exp64(-rise / tuning::OROGRAPHIC_LIFT);
        }
        limit
    }

    /// The ERA5 import of water and the flow-together term.
    fn water_budget(
        &self,
        col: &mut Column,
        land: bool,
        y: usize,
        excess_rise: f64,
        inputs: &StepInputs,
        sums: &mut [f64; 4],
    ) {
        let rows = &self.rows;
        if land {
            let r = col.qv / f64::from(rows.land_vapour[y]);
            let a = f64::from(rows.land_import[y]);
            // The model's own wind already brings vapour in from the sea, so the import is added
            // only while the air is not wetter than on real land.
            let dq = if a < 0.0 {
                a * r.clamp(0.3, 1.5)
            } else if r < 2.0 {
                a * if r < 1.0 { 1.0 } else { 2.0 - r }
            } else {
                0.0
            };
            col.qv += dq;
        } else {
            let r = col.qv / f64::from(rows.sea_vapour[y]);
            col.qv += f64::from(rows.sea_import[y]) * r.clamp(0.3, 1.5);
        }
        let gain = if excess_rise > 0.0 {
            tuning::CONVERGENCE_GAIN
        } else {
            tuning::DIVERGENCE_GAIN
        };
        let g = gain * excess_rise;
        if land {
            sums[2] += col.qv * g;
            sums[3] += col.qv;
            col.qv *= 1.0 + g - inputs.mean_land;
        } else {
            sums[0] += col.qv * g;
            sums[1] += col.qv;
            col.qv *= 1.0 + g - inputs.mean_sea;
        }
    }

    /// Evaporation into the column, g/kg; land evaporation dries the soil.
    fn evaporation(
        &self,
        site: &Site,
        col: &Column,
        read: &ColumnReads,
        inputs: &StepInputs,
        s: &mut [&mut [f32]],
    ) -> f64 {
        let Site {
            i,
            land,
            ocean,
            lake,
            ice,
            ts,
            speed,
            ..
        } = *site;
        let sst = f64::from(read.sst[i]);
        if ocean {
            if ice {
                return 0.0;
            }
            // More exchange where the sea is warmer than the air.
            let stability = (1.0 + 0.1 * (ts - col.ta)).clamp(0.6, 1.7);
            return tuning::EVAPORATION
                * (0.5 + speed)
                * stability
                * (SALT_WATER_SATURATION * saturation(sst) - col.qv).max(0.0);
        }
        if lake && !ice {
            return tuning::EVAPORATION * (1.0 + speed) * (saturation(sst) - col.qv).max(0.0);
        }
        if !land {
            return 0.0;
        }
        self.land_evaporation(site, col, inputs, s)
    }

    /// Evaporation from land: the energy limit of Priestley and Taylor, less on dry soil, under
    /// snow, in humid air and when plants do not grow.
    fn land_evaporation(
        &self,
        site: &Site,
        col: &Column,
        inputs: &StepInputs,
        s: &mut [&mut [f32]],
    ) -> f64 {
        let Site { i, o, y, ts, .. } = *site;
        // Net radiation at the ground: sunlight taken in less heat sent out, both less below
        // cloud.
        let cloud = if col.cw > 0.4 { 1.0 } else { col.cw * 2.5 };
        let sunlight = SOLAR_CONSTANT * f64::from(self.rows.sun_sin[y]).max(0.0);
        let net = sunlight * (0.52 - 0.20 * cloud) - (70.0 - 45.0 * cloud);
        if net <= 0.0 {
            return 0.0;
        }
        let qs = saturation(ts);
        // Slope of the saturation curve (Magnus formula).
        let slope = 667.6 * qs / ((ts + 237.3) * (ts + 237.3));
        let room = (qs - col.qv) / (0.3 * qs);
        if room <= 0.0 {
            return 0.0;
        }
        let soil = f64::from(s[out::SOIL][o]);
        let bare = 0.45 + 0.4 * ((soil - 0.5) / 0.3).clamp(0.0, 1.0);
        let snow_factor = if f64::from(s[out::SNOW][o]) > SNOW_COVER_MM {
            0.2
        } else {
            1.0
        };
        let ev =
            tuning::PRIESTLEY_TAYLOR * MM_PER_STEP_PER_WM2 / PRIESTLEY_TAYLOR_ALPHA * net * slope
                / (slope + PSYCHROMETRIC)
                * (soil * 1.33).min(1.0)
                * inputs.growth
                * (bare + (1.0 - bare) * f64::from(self.statics.vegetation[i]))
                * room.min(1.0)
                * snow_factor
                / tuning::COLUMN_MM_PER_GKG;
        s[out::SOIL][o] =
            (soil - ev * tuning::COLUMN_MM_PER_GKG / SOIL_CAPACITY_MM).max(0.0) as f32;
        ev
    }
}

/// The mountain that the air climbs.
struct Climb {
    /// Height that the air rises above the sea level, m.
    height_m: f64,
    /// Part of the ground slope that the air follows.
    slope_share: f64,
}

/// How far the air climbs ground of `height_m` metres when it comes with `speed` m/s.
///
/// Stable air pulls a parcel back with a force of `STABILITY^2` for each metre of its rise, so the
/// energy of its motion, `speed^2 / 2`, lifts it by `speed / STABILITY` only. On a higher
/// mountain, the air that cannot reach the top goes around. So the air climbs a lower mountain:
/// nearly the real one up to half of that rise, and never more than that rise. The curve between
/// the two is a choice of this model. The slope share is the derivative of that height.
fn climb(height_m: f64, speed: f64) -> Climb {
    let most = (speed / STABILITY).max(LEAST_CLIMB_M);
    let r2 = (height_m / most) * (height_m / most);
    let k = 1.0 + r2 * r2;
    let root = k.sqrt().sqrt();
    Climb {
        height_m: height_m / root,
        slope_share: 1.0 / (k * root),
    }
}

/// The fields that the column loop reads.
struct ColumnReads<'a> {
    ta_adv: &'a [f32],
    tf_adv: &'a [f32],
    q_adv: &'a [f32],
    cloud_adv: &'a [f32],
    ts: &'a [f32],
    sst: &'a [f32],
    u: &'a [f32],
    v: &'a [f32],
    u0: &'a [f32],
    v0: &'a [f32],
    conv: &'a [f32],
    ice: &'a [f32],
}

/// Scattered showers and deep convection rates: the surface much warmer than the air mass
/// (sun on land, cold air over warmer sea); very warm sea and humid tropics make deep
/// convection, but not below sinking air.
fn convection(site: &Site, col: &Column, cv: f64, dz: f64) -> (f64, f64) {
    let Site {
        land,
        ocean,
        ice,
        ts,
        lift_z,
        ..
    } = *site;
    let (mut shower, mut deep) = (0.0, 0.0);
    if land {
        if dz > 2.0 {
            shower = (dz - 2.0) * 0.04;
        }
        if cv > -0.05 {
            let h = col.ta + lift_z + 2.5 * col.qv - 64.0;
            if h > 0.0 {
                deep = (h * 0.04).min(0.25) * ((cv + 0.05) * 10.0).min(1.0);
            }
        }
    } else if ocean && !ice {
        if ts > 24.5 {
            let g = (cv + 0.1) * 6.0;
            if g > 0.0 {
                deep = ((ts - 24.5) * 0.1).min(0.3) * if g > 1.0 { 1.0 } else { g };
            }
        }
        if dz > 1.5 {
            shower = ((dz - 1.5) * 0.04).min(0.2);
        }
    }
    (shower, deep)
}

/// Layer cloud: water above the limit condenses quickly; showers and deep convection condense
/// the water between their lower limit and the full limit slowly. Cloud below its limit
/// evaporates.
fn condense(col: &mut Column, limit: f64, shower: f64, deep: f64, ocean: bool) {
    let strongest = if deep > shower { deep } else { shower };
    let lower = limit * (1.0 - strongest);
    if col.qv > lower {
        let shower_rate = if ocean {
            tuning::SHOWER_RATE_SEA
        } else {
            tuning::SHOWER_RATE_LAND
        };
        let k = if strongest > 0.0 {
            (deep * tuning::DEEP_RATE + shower * shower_rate) / (deep + shower)
        } else {
            0.0
        };
        let dc = if col.qv > limit {
            (col.qv - limit) * 0.5 + (limit - lower) * k
        } else {
            (col.qv - lower) * k
        };
        col.qv -= dc;
        col.cw += dc;
        col.tf += tuning::LATENT_WARMING * dc;
    } else if col.cw > 0.0 {
        let e = col.cw.min((lower - col.qv) * 0.3);
        col.cw -= e;
        col.qv += e;
        col.tf -= tuning::LATENT_WARMING * e;
    }
}

/// Cloud water above the threshold falls as rain, or as snow in cold air; the season totals
/// and the ground get it.
fn precipitate(site: &Site, col: &mut Column, s: &mut [&mut [f32]]) {
    let o = site.o;
    let mut fall = 0.0;
    if col.cw > RAIN_THRESHOLD {
        fall = (col.cw - RAIN_THRESHOLD) * RAIN_RATE;
        col.cw -= fall;
    }
    col.cw *= CLOUD_KEEP;
    let mm = fall * tuning::COLUMN_MM_PER_GKG;
    let snowing = col.ta < SNOW_BELOW_C && mm > 0.0;
    s[out::PRECIP][o] = (mm * STEPS_PER_HOUR) as f32;
    s[out::SNOWING][o] = flag(snowing);
    s[out::SEASON_PRECIP][o] = (f64::from(s[out::SEASON_PRECIP][o]) + mm) as f32;
    if snowing {
        s[out::SEASON_SNOWFALL][o] = (f64::from(s[out::SEASON_SNOWFALL][o]) + mm) as f32;
    }
    if site.land || site.lake {
        ground_water(s, o, mm, col.ta, site.ts);
    }
}

/// Snow and soil water of land and lake cells.
fn ground_water(s: &mut [&mut [f32]], o: usize, mm: f64, ta: f64, ts: f64) {
    if mm > 0.0 {
        if ta < SNOW_BELOW_C {
            s[out::SNOW][o] = (f64::from(s[out::SNOW][o]) + mm) as f32;
        } else {
            s[out::SOIL][o] = (f64::from(s[out::SOIL][o]) + mm / SOIL_CAPACITY_MM).min(1.0) as f32;
        }
    }
    let snow = f64::from(s[out::SNOW][o]);
    if snow > 0.0 && ts > 0.0 {
        let melt = snow.min(MELT_MM_PER_C * ts);
        s[out::SNOW][o] = (snow - melt) as f32;
        s[out::SOIL][o] = (f64::from(s[out::SOIL][o]) + melt / SOIL_CAPACITY_MM).min(1.0) as f32;
    }
    // Water runs off fast only from soil that is nearly full; below that it goes down slowly.
    let m = f64::from(s[out::SOIL][o]);
    s[out::SOIL][o] = if m > SOIL_FULL {
        m - (m - SOIL_FULL) * 0.05
    } else {
        m * 0.9999
    } as f32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_ground_is_climbed_and_a_high_mountain_is_not() {
        let hill = climb(200.0, 10.0);
        assert!((hill.height_m - 200.0).abs() < 1.0 && hill.slope_share > 0.99);
        let most = 10.0 / STABILITY;
        for height in [2500.0, 5000.0, 9000.0] {
            let c = climb(height, 10.0);
            assert!(c.height_m < most && c.height_m > 0.9 * most, "{height}");
            assert!(c.slope_share < 0.05, "{height}");
        }
        // more wind lifts the air higher; calm air still rises on warm slopes
        assert!(climb(2500.0, 20.0).height_m > climb(2500.0, 10.0).height_m);
        assert!(climb(2500.0, 0.0).height_m > 0.9 * LEAST_CLIMB_M);
        assert_eq!(climb(0.0, 0.0).height_m, 0.0);
    }

    #[test]
    fn the_slope_share_is_the_derivative_of_the_height() {
        for height in [100.0, 700.0, 1500.0] {
            let d = (climb(height + 0.5, 8.0).height_m - climb(height - 0.5, 8.0).height_m) / 1.0;
            assert!(
                (d - climb(height, 8.0).slope_share).abs() < 1e-5,
                "{height}"
            );
        }
    }
}
