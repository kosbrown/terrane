//! One model year with the ocean, and the seasonal means of the ocean (Tempestarium
//! `runSeasons` with the ocean on; the sea parts of `mapStats` and `tideStats`).

use super::{Lake, Ocean, Tides, js_hypot};
use crate::geometry::Geometry;
use crate::model::Model;
use crate::seasons::run_model_year;
use crate::world::World;
use crate::{ClimateError, Season, SeasonalClimate, Settings};

/// The ocean of one season, from the samples of the model year (every 3 model hours).
#[derive(Clone, Debug, PartialEq)]
pub struct OceanSeason {
    pub season: Season,
    /// Mean sea and lake surface temperature, degC (0 on land).
    pub sea_surface_c: Vec<f32>,
    /// Mean wind drift of the surface water, towards the east and towards the north, m/s.
    pub drift_east_ms: Vec<f32>,
    pub drift_north_ms: Vec<f32>,
    /// Mean speed of the drift and of the tidal and longshore current over the sea, m/s.
    pub drift_speed_ms: f64,
    pub tidal_speed_ms: f64,
    /// Mean of the fastest deep current of each sample, m/s (0 without deep water).
    pub deep_speed_max_ms: f64,
    /// Highest sea level at a coast, tide plus storm surge, m, and its cell (`None` without a
    /// coast).
    pub highest_coast_level_m: Option<f64>,
    pub highest_coast_cell: Option<usize>,
}

/// One model year with the ocean.
#[derive(Clone, Debug, PartialEq)]
pub struct OceanClimate {
    /// The four seasons of the weather (as [`crate::run_year`] gives them, with the ocean).
    pub climate: SeasonalClimate,
    /// The four seasons of the ocean, in model order.
    pub seasons: Vec<OceanSeason>,
    /// The tide of the world (it does not change with the season).
    pub tides: Tides,
    /// Deep current, towards the east and towards the north, m/s, without the seasonal factor.
    pub deep_east_ms: Vec<f32>,
    pub deep_north_ms: Vec<f32>,
    /// The lakes, with their depth, length and seiche period.
    pub lakes: Vec<Lake>,
}

/// Runs one model year on `world` with the ocean and returns the seasonal means of the weather
/// and of the ocean. `cancelled` is asked during the tide solver and once per step.
pub fn run_year_with_ocean(
    world: &World,
    geo: Geometry,
    settings: Settings,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<OceanClimate, ClimateError> {
    let mut model = Model::new(world, geo, settings)?;
    let ocean = Ocean::new(world, &model.geo, cancelled)?;
    let tides = ocean.tides.clone();
    let deep_east_ms = ocean.deep_u.clone();
    let deep_north_ms = ocean.deep_v.iter().map(|&v| -v).collect();
    let lakes = ocean.lakes.list.clone();
    model.ocean = Some(Box::new(ocean));
    let cells = geo.cells();
    let mut acc: Vec<SeasonSums> = (0..4).map(|_| SeasonSums::new(cells)).collect();
    let (climate, model) = run_model_year(model, cancelled, &mut |m: &Model, season| {
        if let Some(o) = m.ocean() {
            acc[season].add(m, o);
        }
    })?;
    let seasons = Season::ALL
        .iter()
        .zip(&acc)
        .map(|(&season, a)| a.finish(season, &model))
        .collect();
    Ok(OceanClimate {
        climate,
        seasons,
        tides,
        deep_east_ms,
        deep_north_ms,
        lakes,
    })
}

/// Sums of the samples of one season.
struct SeasonSums {
    samples: u32,
    sst: Vec<f64>,
    drift_u: Vec<f64>,
    drift_v: Vec<f64>,
    drift_speed: f64,
    tidal_speed: f64,
    sea_samples: u64,
    deep_max: f64,
    coast_level: Option<(f64, usize)>,
}

impl SeasonSums {
    fn new(cells: usize) -> Self {
        SeasonSums {
            samples: 0,
            sst: vec![0.0; cells],
            drift_u: vec![0.0; cells],
            drift_v: vec![0.0; cells],
            drift_speed: 0.0,
            tidal_speed: 0.0,
            sea_samples: 0,
            deep_max: 0.0,
            coast_level: None,
        }
    }

    fn add(&mut self, m: &Model, o: &Ocean) {
        self.samples += 1;
        let sst = m.sea_surface_c();
        let (du, dv) = o.drift_current_ms();
        let (tu, tv) = o.tidal_current_ms();
        let (deep_u, deep_v) = o.deep_current_ms();
        let ocean = &m.statics.ocean;
        let mut deep = 0.0f64;
        for i in 0..sst.len() {
            self.sst[i] += f64::from(sst[i]);
            self.drift_u[i] += f64::from(du[i]);
            self.drift_v[i] += f64::from(dv[i]);
            if ocean[i] {
                self.drift_speed += js_hypot(&[f64::from(du[i]), f64::from(dv[i])]);
                self.tidal_speed += js_hypot(&[f64::from(tu[i]), f64::from(tv[i])]);
                self.sea_samples += 1;
                let speed =
                    js_hypot(&[f64::from(deep_u[i]), f64::from(deep_v[i])]) * o.deep_factor();
                deep = deep.max(speed);
            }
        }
        self.deep_max += deep;
        // highest sea level at a coast: tide plus surge (`tideStats`)
        let mut best: Option<(f64, usize)> = None;
        for &i in o.coast_cells() {
            let level = f64::from(o.tide_level_m()[i]) + m.surge_at(o, i);
            if best.is_none_or(|(b, _)| level > b) {
                best = Some((level, i));
            }
        }
        if let Some((level, i)) = best
            && self.coast_level.is_none_or(|(b, _)| level > b)
        {
            self.coast_level = Some((level, i));
        }
    }

    fn finish(&self, season: Season, m: &Model) -> OceanSeason {
        let n = f64::from(self.samples.max(1));
        let st = &m.statics;
        let wet = |i: usize| st.ocean[i] || st.lake[i];
        let mean = |v: &[f64], keep: &dyn Fn(usize) -> bool, sign: f64| -> Vec<f32> {
            v.iter()
                .enumerate()
                .map(|(i, &s)| if keep(i) { (sign * s / n) as f32 } else { 0.0 })
                .collect()
        };
        let sea = |i: usize| st.ocean[i];
        let per_sea = (self.sea_samples.max(1)) as f64;
        OceanSeason {
            season,
            sea_surface_c: mean(&self.sst, &wet, 1.0),
            drift_east_ms: mean(&self.drift_u, &sea, 1.0),
            drift_north_ms: mean(&self.drift_v, &sea, -1.0),
            drift_speed_ms: self.drift_speed / per_sea,
            tidal_speed_ms: self.tidal_speed / per_sea,
            deep_speed_max_ms: self.deep_max / n,
            highest_coast_level_m: self.coast_level.map(|(l, _)| l),
            highest_coast_cell: self.coast_level.map(|(_, i)| i),
        }
    }
}
