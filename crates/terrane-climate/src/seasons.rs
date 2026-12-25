//! One model year and its four seasonal means (Tempestarium `runSeasons` and `mapStats`).
//!
//! The run starts one model day before 1 December (spin-up), then runs exactly one model year
//! (1825 steps of 30 minutes, the compressed year of the model): 1 December to 30 November.
//! Every 6th step the whole map is sampled and the sample goes to its season. Rain and snow
//! totals are scaled to a full real season ([`RAIN_SCALE`]).

use std::collections::HashSet;

use crate::bands::rows_map;
use crate::constants::{RAIN_SCALE, STEPS_PER_YEAR};
use crate::geometry::Geometry;
use crate::model::Model;
use crate::util::js_round;
use crate::vapour::saturation;
use crate::world::World;
use crate::{ClimateError, Settings};

/// Steps of spin-up before the year (one model day).
const SPIN_UP_STEPS: u32 = 48;
/// The year starts on this day of the year (1 December).
const YEAR_START_DAY: f64 = 334.0;
/// Steps between two samples (3 model hours).
const SAMPLE_EVERY: u32 = 6;
/// Snow deeper than this (mm w.e.) counts in the snow cover statistics.
const SNOW_STAT_MM: f64 = 1.0;
/// Precipitation above this rate (mm/h) counts as wet.
const WET_MM_H: f64 = 0.05;
/// Beaufort force 8 (gale) starts at this wind speed, m/s.
const GALE_MS: f64 = 17.2;
/// A low deeper than this (hPa) on the map counts as a storm.
const STORM_HPA: f64 = -8.0;

/// The four seasons, in the order of the model (local seasons: south of the equator the
/// calendar months are the other way round).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

impl Season {
    /// The seasons in model order.
    pub const ALL: [Season; 4] = [
        Season::Spring,
        Season::Summer,
        Season::Autumn,
        Season::Winter,
    ];

    /// English name.
    pub fn name(self) -> &'static str {
        match self {
            Season::Spring => "Spring",
            Season::Summer => "Summer",
            Season::Autumn => "Autumn",
            Season::Winter => "Winter",
        }
    }
}

/// Per-cell means of one season (`n` x `n`, row 0 north).
#[derive(Clone, Debug, PartialEq)]
pub struct SeasonFields {
    /// Air temperature near the ground, degC.
    pub temperature_c: Vec<f32>,
    /// Precipitation (rain and snow), mm in the full season.
    pub precipitation_mm: Vec<f32>,
    /// Snowfall, mm water equivalent in the full season.
    pub snowfall_mm: Vec<f32>,
    /// Mean wind speed, m/s.
    pub wind_speed_ms: Vec<f32>,
    /// Mean wind towards the east and towards the north, m/s.
    pub wind_east_ms: Vec<f32>,
    pub wind_north_ms: Vec<f32>,
    /// Relative humidity, %.
    pub humidity_pct: Vec<f32>,
    /// Cloud cover, 0-1.
    pub cloud_cover: Vec<f32>,
    /// Part of the time with snow on the ground (more than 1 mm w.e.), 0-1.
    pub snow_cover: Vec<f32>,
}

/// Map statistics of one season (the rows of the Tempestarium four-season table).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeasonSummary {
    /// Mean air temperature over land and lakes, and over the sea, degC.
    pub land_temperature_c: f64,
    pub sea_air_temperature_c: f64,
    /// Coldest and warmest land cell at any sample, degC.
    pub coldest_c: f64,
    pub warmest_c: f64,
    /// Land below 0 degC, % of land and time.
    pub frost_pct: f64,
    /// Mean sea-surface temperature, degC.
    pub sea_surface_c: f64,
    /// Mean wind speed, strongest wind (m/s); area at gale force 8 or more, %.
    pub wind_ms: f64,
    pub strongest_wind_ms: f64,
    pub gale_pct: f64,
    /// Cloud cover and relative humidity, %.
    pub cloud_pct: f64,
    pub humidity_pct: f64,
    /// Map and land with precipitation at a time, %; part falling as snow, %.
    pub wet_pct: f64,
    pub wet_land_pct: f64,
    pub snow_share_pct: f64,
    /// Mean precipitation on land in the full season; wettest and driest land cell; the driest
    /// 10 % of land get up to this, mm.
    pub precipitation_mm: f64,
    pub wettest_mm: f64,
    pub driest_mm: f64,
    pub driest_tenth_mm: f64,
    /// Land under snow, %; deepest snow, mm w.e.
    pub snow_cover_pct: f64,
    pub deepest_snow_mm: f64,
    /// Sea fog and ice area, km2.
    pub sea_fog_km2: f64,
    pub ice_km2: f64,
    /// Mean, lowest and highest pressure, hPa.
    pub pressure_hpa: f64,
    pub lowest_hpa: f64,
    pub highest_hpa: f64,
    /// Deep lows that crossed the map.
    pub storms: u32,
}

/// One season of the year.
#[derive(Clone, Debug, PartialEq)]
pub struct SeasonMeans {
    pub season: Season,
    pub summary: SeasonSummary,
    pub fields: SeasonFields,
}

/// The four seasons of one model year, in model order (spring, summer, autumn, winter).
#[derive(Clone, Debug, PartialEq)]
pub struct SeasonalClimate {
    /// Cells along each side.
    pub n: usize,
    pub seasons: Vec<SeasonMeans>,
}

/// Runs one model year on `world` and returns the four seasonal means. `cancelled` is asked
/// once per step; when it returns true the run stops with [`ClimateError::Cancelled`].
pub fn run_year(
    world: &World,
    geo: Geometry,
    settings: Settings,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<SeasonalClimate, ClimateError> {
    let model = Model::new(world, geo, settings)?;
    run_model_year(model, cancelled, &mut |_, _| {}).map(|(climate, _)| climate)
}

/// Runs one model year on `model` (spin-up, then 1825 steps) and returns the seasonal means and
/// the model at the end of the year. `sample` gets the model and the season at each sample.
pub(crate) fn run_model_year(
    mut model: Model,
    cancelled: &(dyn Fn() -> bool + Sync),
    sample: &mut dyn FnMut(&Model, usize),
) -> Result<(SeasonalClimate, Model), ClimateError> {
    let start = js_round(YEAR_START_DAY / 365.0 * f64::from(STEPS_PER_YEAR)) as u32 - SPIN_UP_STEPS;
    model.set_clock(start, 0.0);
    model.equilibrate();
    model.reset_seasons();
    for _ in 0..SPIN_UP_STEPS {
        if cancelled() {
            return Err(ClimateError::Cancelled);
        }
        model.step();
    }
    let cells = model.geo.cells();
    let mut acc: Vec<SeasonAccumulator> = (0..4).map(|_| SeasonAccumulator::new(cells)).collect();
    let mut seen = HashSet::new();
    for done in 1..=STEPS_PER_YEAR {
        if cancelled() {
            return Err(ClimateError::Cancelled);
        }
        model.step();
        let season = model.season_of(model.day());
        count_storms(&model, &mut seen, &mut acc[season]);
        if done % SAMPLE_EVERY == 0 {
            acc[season].add(&model);
            sample(&model, season);
        }
    }
    let seasons = Season::ALL
        .iter()
        .enumerate()
        .map(|(s, &season)| acc[s].finish(&model, s, season))
        .collect();
    let climate = SeasonalClimate {
        n: model.geo.n,
        seasons,
    };
    Ok((climate, model))
}

/// Counts each deep low once, in the season when it first reaches the map.
fn count_storms(model: &Model, seen: &mut HashSet<u64>, acc: &mut SeasonAccumulator) {
    let n = model.geo.n as f64;
    for s in &model.systems.list {
        let on_map = s.x >= 0.0 && s.x < n && s.y >= 0.0 && s.y < n;
        if s.low && s.depth() < STORM_HPA && on_map && seen.insert(s.id) {
            acc.summary.storms += 1;
        }
    }
}

/// Sums of one map sample (`mapStats`).
#[derive(Clone, Default)]
struct Sample {
    land: Extremes,
    sea_air: Extremes,
    sst: Extremes,
    wind: Extremes,
    pressure: Extremes,
    humidity_sum: f64,
    cloud_sum: f64,
    frost: u32,
    gale: u32,
    fog: u32,
    raining: u32,
    snowing: u32,
    wet_land: u32,
    snow_land: u32,
    snow_max: f64,
    ice: u32,
}

/// Count, sum, smallest and largest value.
#[derive(Clone, Copy)]
struct Extremes {
    n: u32,
    sum: f64,
    min: f64,
    max: f64,
}

impl Default for Extremes {
    fn default() -> Self {
        Extremes {
            n: 0,
            sum: 0.0,
            min: 1e9,
            max: -1e9,
        }
    }
}

impl Extremes {
    fn add(&mut self, v: f64) {
        self.n += 1;
        self.sum += v;
        self.min = self.min.min(v);
        self.max = self.max.max(v);
    }

    fn merge(&mut self, o: &Extremes) {
        self.n += o.n;
        self.sum += o.sum;
        self.min = self.min.min(o.min);
        self.max = self.max.max(o.max);
    }

    fn mean(&self) -> f64 {
        if self.n > 0 {
            self.sum / f64::from(self.n)
        } else {
            0.0
        }
    }
}

impl Sample {
    fn take(model: &Model) -> Sample {
        let n = model.geo.n;
        let parts = rows_map(n, |rows| {
            let mut s = Sample::default();
            for i in rows.start * n..rows.end * n {
                s.add_cell(model, i);
            }
            s
        });
        let mut total = Sample::default();
        for p in &parts {
            total.merge(p);
        }
        total
    }

    fn add_cell(&mut self, model: &Model, i: usize) {
        let (st, f) = (&model.statics, &model.fields);
        let land = st.land[i] || st.lake[i];
        let (u, v) = (f64::from(f.u[i]), f64::from(f.v[i]));
        let speed = terrane_core::ops::fmath::hypot64(u, v);
        let t = f64::from(f.ta[i]);
        let p = f64::from(f.precip[i]);
        let rh = (f64::from(f.q[i]) / saturation(t) * 100.0).min(100.0);
        self.wind.add(speed);
        self.pressure.add(f64::from(f.pressure[i]));
        self.humidity_sum += rh;
        self.gale += u32::from(speed >= GALE_MS);
        self.cloud_sum += f64::from(f.cloud_cover[i]);
        self.fog += u32::from(rh > 97.0 && speed < 5.0 && !st.land[i]);
        if p > WET_MM_H {
            self.raining += 1;
            self.snowing += u32::from(f.snowing[i] != 0.0);
        }
        if land {
            self.land.add(t);
            self.frost += u32::from(t < 0.0);
            self.wet_land += u32::from(p > WET_MM_H);
            let snow = f64::from(f.snow[i]);
            if snow > SNOW_STAT_MM {
                self.snow_land += 1;
                self.snow_max = self.snow_max.max(snow);
            }
        } else {
            self.sea_air.add(t);
        }
        self.ice += u32::from(f.ice[i] != 0.0);
        if st.ocean[i] {
            self.sst.add(f64::from(f.sst[i]));
        }
    }

    fn merge(&mut self, o: &Sample) {
        for (a, b) in [
            (&mut self.land, &o.land),
            (&mut self.sea_air, &o.sea_air),
            (&mut self.sst, &o.sst),
            (&mut self.wind, &o.wind),
            (&mut self.pressure, &o.pressure),
        ] {
            a.merge(b);
        }
        self.humidity_sum += o.humidity_sum;
        self.cloud_sum += o.cloud_sum;
        self.frost += o.frost;
        self.gale += o.gale;
        self.fog += o.fog;
        self.raining += o.raining;
        self.snowing += o.snowing;
        self.wet_land += o.wet_land;
        self.snow_land += o.snow_land;
        self.snow_max = self.snow_max.max(o.snow_max);
        self.ice += o.ice;
    }
}

/// Sums of one season over its samples.
struct SeasonAccumulator {
    samples: u32,
    summary: SeasonSummary,
    snow_share_samples: u32,
    temperature: Vec<f32>,
    wind_speed: Vec<f32>,
    wind_east: Vec<f32>,
    wind_north: Vec<f32>,
    humidity: Vec<f32>,
    cloud: Vec<f32>,
    snow_cover: Vec<f32>,
}

impl SeasonAccumulator {
    fn new(cells: usize) -> Self {
        let z = || vec![0.0f32; cells];
        let summary = SeasonSummary {
            coldest_c: 1e9,
            warmest_c: -1e9,
            lowest_hpa: 1e9,
            highest_hpa: -1e9,
            ..SeasonSummary::default()
        };
        SeasonAccumulator {
            samples: 0,
            summary,
            snow_share_samples: 0,
            temperature: z(),
            wind_speed: z(),
            wind_east: z(),
            wind_north: z(),
            humidity: z(),
            cloud: z(),
            snow_cover: z(),
        }
    }

    /// Adds one sample of the whole map.
    fn add(&mut self, model: &Model) {
        let s = Sample::take(model);
        let cells = f64::from(model.geo.cells() as u32);
        let land_n = f64::from(s.land.n.max(1));
        let a = &mut self.summary;
        self.samples += 1;
        a.land_temperature_c += s.land.mean();
        a.sea_air_temperature_c += s.sea_air.mean();
        a.coldest_c = a.coldest_c.min(s.land.min);
        a.warmest_c = a.warmest_c.max(s.land.max);
        a.frost_pct += f64::from(s.frost) / land_n;
        a.sea_surface_c += s.sst.mean();
        a.wind_ms += s.wind.mean();
        a.strongest_wind_ms = a.strongest_wind_ms.max(s.wind.max);
        a.gale_pct += f64::from(s.gale) / cells;
        a.cloud_pct += s.cloud_sum / cells;
        a.humidity_pct += s.humidity_sum / cells;
        a.sea_fog_km2 += f64::from(s.fog);
        a.wet_pct += f64::from(s.raining) / cells;
        a.wet_land_pct += f64::from(s.wet_land) / land_n;
        if s.raining > 0 {
            a.snow_share_pct += f64::from(s.snowing) / f64::from(s.raining);
            self.snow_share_samples += 1;
        }
        a.snow_cover_pct += f64::from(s.snow_land) / land_n;
        a.deepest_snow_mm = a.deepest_snow_mm.max(s.snow_max);
        a.ice_km2 += f64::from(s.ice);
        a.pressure_hpa += s.pressure.mean();
        a.lowest_hpa = a.lowest_hpa.min(s.pressure.min);
        a.highest_hpa = a.highest_hpa.max(s.pressure.max);
        self.add_fields(model);
    }

    fn add_fields(&mut self, model: &Model) {
        let (st, f) = (&model.statics, &model.fields);
        for i in 0..model.geo.cells() {
            let t = f64::from(f.ta[i]);
            let (u, v) = (f64::from(f.u[i]), f64::from(f.v[i]));
            let add = |acc: &mut Vec<f32>, x: f64| acc[i] = (f64::from(acc[i]) + x) as f32;
            add(&mut self.temperature, t);
            add(
                &mut self.wind_speed,
                terrane_core::ops::fmath::hypot64(u, v),
            );
            add(&mut self.wind_east, u);
            add(&mut self.wind_north, -v);
            add(
                &mut self.humidity,
                (f64::from(f.q[i]) / saturation(t) * 100.0).min(100.0),
            );
            add(&mut self.cloud, f64::from(f.cloud_cover[i]));
            let snowy = (st.land[i] || st.lake[i]) && f64::from(f.snow[i]) > SNOW_STAT_MM;
            add(&mut self.snow_cover, if snowy { 1.0 } else { 0.0 });
        }
    }

    /// The means of season `s`.
    fn finish(&self, model: &Model, s: usize, season: Season) -> SeasonMeans {
        let n = f64::from(self.samples.max(1));
        let cell_km2 = (model.geo.cell_m / 1000.0) * (model.geo.cell_m / 1000.0);
        let mut a = self.summary.clone();
        a.land_temperature_c /= n;
        a.sea_air_temperature_c /= n;
        a.frost_pct = a.frost_pct / n * 100.0;
        a.sea_surface_c /= n;
        a.wind_ms /= n;
        a.gale_pct = a.gale_pct / n * 100.0;
        a.cloud_pct = a.cloud_pct / n * 100.0;
        a.humidity_pct /= n;
        a.sea_fog_km2 = a.sea_fog_km2 / n * cell_km2;
        a.wet_pct = a.wet_pct / n * 100.0;
        a.wet_land_pct = a.wet_land_pct / n * 100.0;
        a.snow_share_pct = if self.snow_share_samples > 0 {
            a.snow_share_pct / f64::from(self.snow_share_samples) * 100.0
        } else {
            0.0
        };
        a.snow_cover_pct = a.snow_cover_pct / n * 100.0;
        a.ice_km2 = a.ice_km2 / n * cell_km2;
        a.pressure_hpa /= n;
        let precip = scaled(&model.season_precip[s]);
        land_precipitation(&mut a, &precip, &model.statics.land);
        let mean = |v: &Vec<f32>| {
            v.iter()
                .map(|&x| (f64::from(x) / n) as f32)
                .collect::<Vec<f32>>()
        };
        SeasonMeans {
            season,
            summary: a,
            fields: SeasonFields {
                temperature_c: mean(&self.temperature),
                precipitation_mm: precip,
                snowfall_mm: scaled(&model.season_snowfall[s]),
                wind_speed_ms: mean(&self.wind_speed),
                wind_east_ms: mean(&self.wind_east),
                wind_north_ms: mean(&self.wind_north),
                humidity_pct: mean(&self.humidity),
                cloud_cover: mean(&self.cloud),
                snow_cover: mean(&self.snow_cover),
            },
        }
    }
}

/// Season totals of the compressed year scaled to a full real season.
fn scaled(acc: &[f32]) -> Vec<f32> {
    acc.iter()
        .map(|&v| (f64::from(v) * RAIN_SCALE) as f32)
        .collect()
}

/// Mean, wettest, driest and driest-tenth precipitation over land.
fn land_precipitation(a: &mut SeasonSummary, precip: &[f32], land: &[bool]) {
    let mut values: Vec<f64> = precip
        .iter()
        .zip(land)
        .filter(|(_, l)| **l)
        .map(|(&p, _)| f64::from(p))
        .collect();
    if values.is_empty() {
        return;
    }
    a.precipitation_mm = values.iter().sum::<f64>() / values.len() as f64;
    values.sort_by(f64::total_cmp);
    a.driest_mm = values[0];
    a.wettest_mm = values[values.len() - 1];
    a.driest_tenth_mm = values[(values.len() as f64 * 0.1) as usize];
}
