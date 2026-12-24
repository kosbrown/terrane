//! The model state and its time step (Tempestarium `equilibrate` and `step`).
//!
//! One step is 30 minutes of weather, in this order: the sun and the row climate, the lows and
//! highs, the wind (every second step), the surface temperatures of land, sea and lakes, the
//! transport of air mass, water vapour and cloud by the wind, the column physics (air mass,
//! water budget, showers, evaporation, condensation, rain and snow, snow and soil water) and
//! the cloud kinds of the sky.
//!
//! The ocean (package N21c, [`crate::ocean`]) is an option: with it, each step starts with the
//! tide and the lakes, and every third step the currents move the sea surface temperature after
//! the wind. Without it the sea surface follows its ERA5 target with the delay of the source,
//! and the upwelling term (from the wind) stays.

mod column;
pub(crate) mod rows;
mod sky;
pub(crate) mod statics;
mod surface;
pub(crate) mod systems;
mod wind;

use crate::constants::{STEP_S, STEPS_PER_YEAR};
use crate::geometry::Geometry;
use crate::world::World;
use crate::{ClimateError, Settings};
use rows::RowClimate;
use statics::Statics;
use systems::{SystemContext, Systems};
use wind::Background;

/// The fields of the model state, one value per cell (f32 like the Float32Arrays of the
/// source). Names in brackets are the source names.
pub(crate) struct Fields {
    /// Ground temperature of land, degC (`Ts`).
    pub ts: Vec<f32>,
    /// Sea and lake surface temperature, degC (`SST`).
    pub sst: Vec<f32>,
    /// Air temperature near the surface, degC (`Ta`) and its transported copy (`Tb`).
    pub ta: Vec<f32>,
    pub ta_adv: Vec<f32>,
    /// Air-mass temperature above the surface layer, as a sea-level value (`TF`, `TFb`).
    pub air_mass: Vec<f32>,
    pub air_mass_adv: Vec<f32>,
    /// Water vapour, g/kg (`q`, `qb`).
    pub q: Vec<f32>,
    pub q_adv: Vec<f32>,
    /// Cloud water, g/kg of column (`c`, `cb`).
    pub cloud: Vec<f32>,
    pub cloud_adv: Vec<f32>,
    /// Snow on the ground, mm water equivalent (`S`).
    pub snow: Vec<f32>,
    /// Soil water, 0-1 (`M`).
    pub soil: Vec<f32>,
    /// Precipitation rate, mm/h (`PR`), and 1 where it falls as snow (`SNF`).
    pub precip: Vec<f32>,
    pub snowing: Vec<f32>,
    /// Sea or lake ice: 1 or 0 (`ICE`).
    pub ice: Vec<f32>,
    /// Surface wind, m/s, grid axes (y south) (`U`, `V`), and the flow before the solve
    /// (`U0`, `V0`).
    pub u: Vec<f32>,
    pub v: Vec<f32>,
    pub u0: Vec<f32>,
    pub v0: Vec<f32>,
    /// Potential of the divergent flow (`PA`) and the divergence (`RHS`).
    pub flow_potential: Vec<f32>,
    pub rhs: Vec<f32>,
    /// Thermal pressure (`PTH`) and the pressure, hPa (`PD`).
    pub thermal: Vec<f32>,
    pub pressure: Vec<f32>,
    /// Rising air (`CONV`).
    pub conv: Vec<f32>,
    /// Smoothed air mass for the fronts (`TSL`).
    pub front_t: Vec<f32>,
    /// Movement in cells per step of the surface wind (`DXA`, `DYA`) and the transport wind
    /// (`DXT`, `DYT`).
    pub step_x: Vec<f32>,
    pub step_y: Vec<f32>,
    pub carry_x: Vec<f32>,
    pub carry_y: Vec<f32>,
    /// The air is full on the large scale (`LSC`).
    pub large_scale: Vec<f32>,
    /// Scattered showers (`SHW`), deep convection (`DCV`), surface warmer than the air mass
    /// (`DZS`).
    pub showers: Vec<f32>,
    pub deep: Vec<f32>,
    pub surface_excess: Vec<f32>,
    /// High cloud and its transported copy (`KH`, `KHb`), cloud cover (`KT`), shower-cloud
    /// memory (`SHM`).
    pub high_cloud: Vec<f32>,
    pub high_cloud_adv: Vec<f32>,
    pub cloud_cover: Vec<f32>,
    pub shower_memory: Vec<f32>,
    /// Work fields of the blur.
    pub scratch1: Vec<f32>,
    pub scratch2: Vec<f32>,
}

impl Fields {
    fn new(cells: usize) -> Self {
        let z = || vec![0.0f32; cells];
        Fields {
            ts: z(),
            sst: z(),
            ta: z(),
            ta_adv: z(),
            air_mass: z(),
            air_mass_adv: z(),
            q: z(),
            q_adv: z(),
            cloud: z(),
            cloud_adv: z(),
            snow: z(),
            soil: z(),
            precip: z(),
            snowing: z(),
            ice: z(),
            u: z(),
            v: z(),
            u0: z(),
            v0: z(),
            flow_potential: z(),
            rhs: z(),
            thermal: z(),
            pressure: z(),
            conv: z(),
            front_t: z(),
            step_x: z(),
            step_y: z(),
            carry_x: z(),
            carry_y: z(),
            large_scale: z(),
            showers: z(),
            deep: z(),
            surface_excess: z(),
            high_cloud: z(),
            high_cloud_adv: z(),
            cloud_cover: z(),
            shower_memory: z(),
            scratch1: z(),
            scratch2: z(),
        }
    }
}

/// The weather model on one world.
pub struct Model {
    pub(crate) geo: Geometry,
    pub(crate) settings: Settings,
    pub(crate) statics: Statics,
    pub(crate) rows: RowClimate,
    pub(crate) systems: Systems,
    pub(crate) fields: Fields,
    pub(crate) background: Background,
    /// Model time in steps (`t`).
    pub(crate) t: u32,
    /// Hours added to the clock (`hOff`).
    hour_offset: f64,
    /// Slow mean of the flow-together term, sea and land, and the sums of this step (`CVM`).
    pub(crate) convergence_mean: [f64; 6],
    /// Season of the last step (`lastS`).
    last_season: Option<usize>,
    /// Precipitation and snowfall of each season so far, mm per cell (`ACC`).
    pub(crate) season_precip: [Vec<f32>; 4],
    pub(crate) season_snowfall: [Vec<f32>; 4],
    /// Ocean currents, tides, surge and lakes, if the run has them (N21c).
    pub(crate) ocean: Option<Box<crate::ocean::Ocean>>,
}

impl Model {
    /// A model of `world` placed by `geo`. The state is empty until [`Model::equilibrate`].
    pub fn new(world: &World, geo: Geometry, settings: Settings) -> Result<Self, ClimateError> {
        if world.n != geo.n {
            return Err(ClimateError::WorldSize {
                expected: geo.cells(),
                got: world.n * world.n,
            });
        }
        settings.check()?;
        let mut settings = settings;
        if let crate::Wind::From { degrees } = settings.wind {
            settings.wind = crate::Wind::From {
                degrees: ((degrees % 360.0) + 360.0) % 360.0,
            };
        }
        let cells = geo.cells();
        let acc = || std::array::from_fn(|_| vec![0.0f32; cells]);
        Ok(Model {
            statics: Statics::new(world, &geo),
            rows: RowClimate::new(&geo),
            systems: Systems::new(&geo, settings.seed),
            fields: Fields::new(cells),
            background: Background::default(),
            t: 0,
            hour_offset: 0.0,
            convergence_mean: [0.0; 6],
            last_season: None,
            season_precip: acc(),
            season_snowfall: acc(),
            ocean: None,
            geo,
            settings,
        })
    }

    /// The map geometry.
    pub fn geometry(&self) -> &Geometry {
        &self.geo
    }

    /// Air temperature near the ground now, degC (row 0 north).
    pub fn air_temperature_c(&self) -> &[f32] {
        &self.fields.ta
    }

    /// Precipitation rate now, mm/h.
    pub fn precipitation_mm_h(&self) -> &[f32] {
        &self.fields.precip
    }

    /// Surface wind now towards the east and towards the south (grid rows), m/s.
    pub fn wind_ms(&self) -> (&[f32], &[f32]) {
        (&self.fields.u, &self.fields.v)
    }

    /// Cloud cover now, 0-1.
    pub fn cloud_cover(&self) -> &[f32] {
        &self.fields.cloud_cover
    }

    /// Snow on the ground now, mm water equivalent.
    pub fn snow_mm(&self) -> &[f32] {
        &self.fields.snow
    }

    /// Sea-level pressure now, hPa.
    pub fn pressure_hpa(&self) -> &[f32] {
        &self.fields.pressure
    }

    /// Model time in steps.
    pub fn time_step(&self) -> u32 {
        self.t
    }

    /// Day of the year now, 0-365 (`doy`).
    pub fn day(&self) -> f64 {
        (f64::from(self.t) / f64::from(STEPS_PER_YEAR) * 365.0) % 365.0
    }

    /// Hour of the day now (`hourOf`).
    pub fn hour(&self) -> f64 {
        (f64::from(self.t) * STEP_S / 3600.0 + self.hour_offset) % 24.0
    }

    /// Local season of `day`: 0 spring, 1 summer, 2 autumn, 3 winter; south of the equator
    /// the other way round (`seasonOf`).
    pub fn season_of(&self, day: f64) -> usize {
        let s = if !(59.0..334.0).contains(&day) {
            3
        } else if day < 151.0 {
            0
        } else if day < 243.0 {
            1
        } else {
            2
        };
        if self.geo.southern() { (s + 2) % 4 } else { s }
    }

    /// Relative humidity near the ground now, % (at most 100), as the season means count it.
    pub fn relative_humidity_pct(&self) -> Vec<f32> {
        let f = &self.fields;
        f.q.iter()
            .zip(&f.ta)
            .map(|(&q, &t)| {
                (f64::from(q) / crate::vapour::saturation(f64::from(t)) * 100.0).min(100.0) as f32
            })
            .collect()
    }

    /// Sets the clock to step `t` with `hour_offset` hours added. Call [`Model::equilibrate`]
    /// after it, so the state fits the new date.
    pub fn set_clock(&mut self, t: u32, hour_offset: f64) {
        self.t = t;
        self.hour_offset = hour_offset;
    }

    /// Forgets the season accumulators, so the next step starts a season.
    pub(crate) fn reset_seasons(&mut self) {
        self.last_season = None;
    }

    /// Runs `f` on the lows and highs with the state they need at `day`.
    fn with_systems(&mut self, day: f64, f: impl FnOnce(&mut Systems, &SystemContext)) {
        let ctx = SystemContext {
            geo: &self.geo,
            day,
            wind: self.settings.wind,
            prevailing: self.settings.prevailing_strength,
            background_speed: self.background.speed,
        };
        f(&mut self.systems, &ctx);
    }

    /// Sun and row climate at `day`, `hour`; the land air mass drifts with the calendar.
    fn refresh_rows(&mut self, day: f64, hour: f64) {
        if self.rows.refresh(&self.geo, day, hour) {
            let n = self.geo.n;
            self.rows.season_drift(
                n,
                &self.statics.land,
                &self.statics.continentality,
                &mut self.fields.air_mass,
            );
        }
    }

    /// Puts the state in balance with the climate of the date now: surface, air, water and a
    /// new set of lows and highs (`equilibrate`).
    pub fn equilibrate(&mut self) {
        let day = self.day();
        self.rows.day = -999.0;
        self.refresh_rows(day, 12.0);
        self.convergence_mean = [0.0; 6];
        let f = &mut self.fields;
        f.high_cloud.fill(0.0);
        f.large_scale.fill(0.0);
        f.shower_memory.fill(0.0);
        self.equilibrate_cells();
        self.with_systems(day, |systems, ctx| systems.seed(ctx));
        self.update_wind(day);
    }

    /// One step of 30 minutes (`step`).
    pub fn step(&mut self) {
        self.ocean_before_step();
        let day = self.day();
        let hour = self.hour();
        let season = self.season_of(day);
        self.refresh_rows(day, hour);
        if self.last_season != Some(season) {
            self.season_precip[season].fill(0.0);
            self.season_snowfall[season].fill(0.0);
            self.last_season = Some(season);
        }
        let t = self.t;
        self.with_systems(day, |systems, ctx| systems.step(ctx, t));
        if self.t.is_multiple_of(2) {
            self.update_wind(day);
        }
        self.ocean_after_wind(day);
        self.update_surfaces(day, hour);
        self.advect();
        self.column_physics(season, day);
        self.update_sky();
        self.t += 1;
    }
}
