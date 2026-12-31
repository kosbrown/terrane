//! `climate.climate` (Climate): the seasonal climate of the terrain, from one model year of the
//! climate kernel (package N21a, a port of the Tempestarium weather model).
//!
//! - `prepare` reads the height (and the optional water mask) into the climate grid
//!   ([`crate::terrain`]), runs one model year ([`terrane_climate::run_year`]: 48 spin-up steps
//!   and 1825 steps of 30 minutes) and keeps the four seasons as the state. The grid does not
//!   depend on the simulation resolution S.
//! - The tile phase takes the cells of the chosen season, or of the whole year, so another
//!   Season, Map, Full rain or Full snowfall does not run the year again. It samples the cells at
//!   each pixel with a cubic B-spline ([`crate::place`]), so every tile gets the same bits.
//!
//! The masks connect the climate to other nodes (docs/nodes/climate.md): the rain mask is the
//! precipitation of a year over Full rain, the snowfall mask the snowfall of a year over Full
//! snowfall. For one season the season total counts four times (a year of that season).

use crate::common::{
    self, GridState, LOCALITY, Land, cancel_check, climate_error, finish, make_outputs,
    model_params, model_setup, number, placement, read_terrain, state_of,
};
use crate::maps::MapLayer;
use crate::place::Placement;
use std::sync::{Arc, Mutex, PoisonError};
use terrane_climate::{SeasonFields, SeasonMeans, SeasonalClimate, run_year};
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

/// Options of the `season` parameter; the first four are the kernel's seasons in order.
pub const SEASONS: &[(&str, &str)] = &[
    ("spring", "Spring"),
    ("summer", "Summer"),
    ("autumn", "Autumn"),
    ("winter", "Winter"),
    ("year", "Whole year"),
];

/// Options of the `map` parameter.
pub const MAPS: &[(&str, &str)] = &[
    ("rainfall", "Rainfall"),
    ("snowfall", "Snowfall"),
    ("temperature", "Temperature"),
    ("wind_speed", "Wind speed"),
    ("humidity", "Humidity"),
    ("cloud_cover", "Cloud cover"),
];

/// The outputs, in spec order.
const OUTPUTS: [&str; 11] = [
    "height",
    "rainfall",
    "snowfall",
    "temperature",
    "wind_speed",
    "wind_direction",
    "humidity",
    "cloud_cover",
    "rain_mask",
    "snowfall_mask",
    "map",
];

const fn params() -> [ParamSpec; 10] {
    let m = model_params();
    [
        ParamSpec::new(
            "season",
            "Season",
            ParamKind::Enum {
                options: SEASONS,
                default: "year",
            },
        )
        .group("Season")
        .help(
            "Season the outputs show. Whole year gives yearly totals and means. Seasons are \
             local: south of the equator, summer is December to February.",
        ),
        m[0],
        m[1],
        m[2],
        m[3],
        m[4],
        m[5],
        number(
            "full_rain",
            "Full rain",
            (1.0, 20_000.0),
            (200.0, 4000.0),
            2000.0,
            Unit::Millimetres,
        )
        .group("Masks")
        .help("Precipitation in a year, in mm, that gives a full rain mask. A season counts four times."),
        number(
            "full_snow",
            "Full snowfall",
            (1.0, 20_000.0),
            (50.0, 2000.0),
            500.0,
            Unit::Millimetres,
        )
        .group("Masks")
        .help("Snowfall in a year, in mm of water, that gives a full snowfall mask. A season counts four times."),
        ParamSpec::new(
            "map",
            "Map",
            ParamKind::Enum {
                options: MAPS,
                default: "rainfall",
            },
        )
        .group("Map")
        .help("Quantity the Map output shows in colour on the terrain."),
    ]
}

static PARAMS: [ParamSpec; 10] = params();

pub static SPEC: NodeSpec = NodeSpec {
    // 2: the air goes around high mountains, so they get less rain
    impl_version: 2,
    help: "The climate of the terrain through one year: rain, snow, temperature, wind, humidity \
           and clouds of a season or of the whole year. Air flows over the terrain, rises and \
           rains on the windward side, and leaves a dry rain shadow behind the mountains. A \
           worldbuilding model on a coarse grid, after the Tempestarium weather model; not a \
           forecast and not a full climate model. A terrain under 200 km wide is read as 200 km \
           wide. Season, Map, Full rain and Full snowfall change at once. Other parameters run the year again. Contains modified Copernicus Climate Change Service information (ERA5).",
    params: &PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("water", "Water", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("rainfall", "Rainfall", PortKind::Scalar),
        OutputSpec::new("snowfall", "Snowfall", PortKind::Scalar),
        OutputSpec::new("temperature", "Temperature", PortKind::Scalar),
        OutputSpec::new("wind_speed", "Wind speed", PortKind::Scalar),
        OutputSpec::new("wind_direction", "Wind direction", PortKind::Scalar),
        OutputSpec::new("humidity", "Humidity", PortKind::Mask),
        OutputSpec::new("cloud_cover", "Cloud cover", PortKind::Mask),
        OutputSpec::new("rain_mask", "Rain mask", PortKind::Mask),
        OutputSpec::new("snowfall_mask", "Snowfall mask", PortKind::Mask),
        OutputSpec::new("map", "Map", PortKind::Color),
    ],
    locality: LOCALITY,
    // the height passes through, so the node sits in a chain and bypass keeps the terrain
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 40.0,
        mem_layers: 10,
    },
    ..NodeSpec::new("climate.climate", "Climate", "climate")
};

/// The number of cell maps that [`season_cells`] makes.
const CELL_MAPS: usize = 10;

/// Cell maps of the chosen season (or the whole year) and the mask scales.
pub fn season_cells(
    c: &SeasonalClimate,
    season: &str,
    full_rain_mm: f32,
    full_snow_mm: f32,
) -> Vec<(&'static str, Vec<f32>)> {
    let chosen: Vec<&SeasonFields> = match SEASONS[..4].iter().position(|(id, _)| *id == season) {
        Some(i) => vec![&c.seasons[i].fields],
        None => c.seasons.iter().map(|s| &s.fields).collect(),
    };
    // A season's totals count four times towards a year; the year is the sum of its seasons.
    let to_year = 4.0 / chosen.len() as f32;
    let k = chosen.len() as f32;
    let cells = c.n * c.n;
    let sum = |get: &dyn Fn(&SeasonFields) -> &[f32]| -> Vec<f32> {
        (0..cells)
            .map(|i| chosen.iter().map(|f| get(f)[i]).sum::<f32>())
            .collect()
    };
    let mean = |get: &dyn Fn(&SeasonFields) -> &[f32]| -> Vec<f32> {
        sum(get).into_iter().map(|v| v / k).collect()
    };
    let precipitation = sum(&|f| &f.precipitation_mm);
    let snowfall = sum(&|f| &f.snowfall_mm);
    let rainfall = precipitation
        .iter()
        .zip(&snowfall)
        .map(|(p, s)| (p - s).max(0.0))
        .collect();
    let rain_mask = precipitation
        .iter()
        .map(|p| p * to_year / full_rain_mm)
        .collect();
    let snowfall_mask = snowfall
        .iter()
        .map(|s| s * to_year / full_snow_mm)
        .collect();
    vec![
        ("rainfall", rainfall),
        ("snowfall", snowfall),
        ("temperature", mean(&|f| &f.temperature_c)),
        ("wind_speed", mean(&|f| &f.wind_speed_ms)),
        ("wind_east", mean(&|f| &f.wind_east_ms)),
        ("wind_north", mean(&|f| &f.wind_north_ms)),
        (
            "humidity",
            mean(&|f| &f.humidity_pct)
                .into_iter()
                .map(|v| v / 100.0)
                .collect(),
        ),
        ("cloud_cover", mean(&|f| &f.cloud_cover)),
        ("rain_mask", rain_mask),
        ("snowfall_mask", snowfall_mask),
    ]
}

/// What the cells of [`season_cells`] depend on, besides the year.
#[derive(Clone, PartialEq)]
struct Choice {
    season: String,
    full_rain: f32,
    full_snow: f32,
}

/// Choices whose cells a state keeps: enough for a preview and a request next to it.
const KEPT_CHOICES: usize = 2;

/// The `prepare` state: the year, and the cells of the last choices.
struct YearState {
    placement: Placement,
    year: SeasonalClimate,
    land: Land,
    /// Newest last. The tiles of a request wait here for the first one, which makes the cells.
    kept: Mutex<Vec<(Choice, Arc<GridState>)>>,
}

impl SimState for YearState {
    /// The year, the land and the largest size of the kept cells: the budget asks only once.
    fn bytes(&self) -> u64 {
        let of_season = |s: &SeasonMeans| {
            let f = &s.fields;
            [
                &f.temperature_c,
                &f.precipitation_mm,
                &f.snowfall_mm,
                &f.wind_speed_ms,
                &f.wind_east_ms,
                &f.wind_north_ms,
                &f.humidity_pct,
                &f.cloud_cover,
                &f.snow_cover,
            ]
            .iter()
            .map(|v| v.len() as u64 * 4)
            .sum::<u64>()
        };
        let year: u64 = self.year.seasons.iter().map(of_season).sum();
        let cells = (self.year.n * self.year.n) as u64;
        year + self.land.cells.len() as u64 + (KEPT_CHOICES * CELL_MAPS) as u64 * cells * 4
    }
}

impl YearState {
    fn cells_of(&self, c: Choice) -> Arc<GridState> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(i) = kept.iter().position(|(k, _)| *k == c) {
            let entry = kept.remove(i);
            let cells = entry.1.clone();
            kept.push(entry);
            return cells;
        }
        let cells = season_cells(&self.year, &c.season, c.full_rain, c.full_snow);
        let made = Arc::new(GridState {
            placement: self.placement,
            stats: common::summary_stats(&cells, &self.land),
            cells,
        });
        if kept.len() == KEPT_CHOICES {
            kept.remove(0);
        }
        kept.push((c, made.clone()));
        made
    }
}

/// The Climate node.
pub struct Climate;

/// Mask scale from a parameter (at least 1 mm).
fn full(p: &Params, id: &str) -> Result<f32, NodeError> {
    Ok(p.float32(id)?.max(1.0))
}

impl Node for Climate {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        // One model year takes about 8 s at the smallest grid whatever the test size, and the
        // harness runs `prepare` again for every output of every request (about 450 years for
        // one parameter set). So the quick tier checks the defaults only and the full tier one
        // random set more.
        ConformanceCfg {
            param_sets_quick: 1,
            param_sets_full: 2,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn eval_only_params(&self) -> &'static [&'static str] {
        &["season", "map", "full_rain", "full_snow"]
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        ctx.cancelled()?;
        let p = ctx.p().clone();
        let pl = placement(&p, ctx.world())?;
        let terrain = read_terrain(ctx, &pl)?;
        let (settings, geo) = model_setup(&p, &pl)?;
        ctx.progress(0.0);
        let year = run_year(
            &terrain.world,
            geo,
            settings,
            &cancel_check(ctx.cancel_handle()),
        )
        .map_err(climate_error)?;
        ctx.cancelled()?;
        ctx.progress(1.0);
        Ok(GlobalState::new(YearState {
            placement: pl,
            year,
            land: Land::of(&terrain),
            kept: Mutex::default(),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let p = ctx.p();
        let map = MapLayer::from_id(p.choice("map")?).unwrap_or(MapLayer::Rainfall);
        let choice = Choice {
            season: p.choice("season")?.to_string(),
            full_rain: full(p, "full_rain")?,
            full_snow: full(p, "full_snow")?,
        };
        let cells = state_of::<YearState>(ctx)?.cells_of(choice);
        let done = make_outputs(ctx, &OUTPUTS, &cells, map)?;
        finish(ctx, done, &cells.stats);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_climate::{Season, SeasonSummary};

    fn fields(v: f32) -> SeasonFields {
        let c = |x: f32| vec![x; 4];
        SeasonFields {
            temperature_c: c(v),
            precipitation_mm: c(100.0 * v),
            snowfall_mm: c(10.0 * v),
            wind_speed_ms: c(v),
            wind_east_ms: c(v),
            wind_north_ms: c(-v),
            humidity_pct: c(50.0),
            cloud_cover: c(0.5),
            snow_cover: c(0.0),
        }
    }

    fn year() -> SeasonalClimate {
        SeasonalClimate {
            n: 2,
            seasons: Season::ALL
                .iter()
                .enumerate()
                .map(|(i, &season)| SeasonMeans {
                    season,
                    summary: SeasonSummary::default(),
                    fields: fields(i as f32 + 1.0),
                })
                .collect(),
        }
    }

    fn get<'a>(c: &'a [(&'static str, Vec<f32>)], id: &str) -> &'a [f32] {
        &c.iter().find(|(k, _)| *k == id).unwrap().1
    }

    #[test]
    fn one_season_counts_four_times_towards_the_masks() {
        let c = season_cells(&year(), "summer", 800.0, 80.0);
        assert_eq!(get(&c, "temperature")[0], 2.0);
        assert_eq!(get(&c, "rainfall")[0], 180.0);
        assert_eq!(get(&c, "snowfall")[0], 20.0);
        assert_eq!(get(&c, "rain_mask")[0], 1.0);
        assert_eq!(get(&c, "snowfall_mask")[0], 1.0);
        assert_eq!(get(&c, "humidity")[0], 0.5);
        assert_eq!(get(&c, "wind_north")[0], -2.0);
    }

    #[test]
    fn the_whole_year_sums_totals_and_averages_means() {
        let c = season_cells(&year(), "year", 1000.0, 100.0);
        assert_eq!(get(&c, "temperature")[3], 2.5);
        assert_eq!(get(&c, "rainfall")[3], 900.0);
        assert_eq!(get(&c, "snowfall")[3], 100.0);
        assert_eq!(get(&c, "rain_mask")[3], 1.0);
        assert_eq!(get(&c, "snowfall_mask")[3], 1.0);
        assert_eq!(c.len(), CELL_MAPS);
    }

    #[test]
    fn a_state_gives_the_cells_of_each_choice_and_keeps_the_last_two() {
        let state = YearState {
            placement: Placement::new(&terrane_core::world::WorldInfo::default(), 2),
            year: year(),
            land: Land {
                share: 0.5,
                cells: vec![true, true, false, false],
            },
            kept: Mutex::default(),
        };
        let get_all = |season: &str, full_rain: f32, full_snow: f32| {
            state.cells_of(Choice {
                season: season.into(),
                full_rain,
                full_snow,
            })
        };
        for (season, rain, snow) in [
            ("summer", 800.0, 80.0),
            ("winter", 800.0, 80.0),
            ("summer", 800.0, 80.0),
            ("summer", 400.0, 80.0),
            ("summer", 400.0, 40.0),
            ("year", 400.0, 40.0),
        ] {
            let made = get_all(season, rain, snow);
            assert_eq!(made.cells, season_cells(&year(), season, rain, snow));
            assert_eq!(made.stats[0], ("land_share", 0.5));
            assert!(state.kept.lock().unwrap().len() <= KEPT_CHOICES);
        }
        let a = get_all("year", 400.0, 40.0);
        let b = get_all("summer", 400.0, 40.0);
        assert!(Arc::ptr_eq(&a, &get_all("year", 400.0, 40.0)));
        assert!(Arc::ptr_eq(&b, &get_all("summer", 400.0, 40.0)));
        // 4 seasons of 9 maps, the land, and 2 x 10 maps of 4 cells
        assert_eq!(state.bytes(), (4 * 9 + 2 * 10) * 4 * 4 + 4);
    }

    #[test]
    fn spec_lists_every_output_once() {
        let ids: Vec<&str> = SPEC.outputs.iter().map(|o| o.id).collect();
        assert_eq!(ids, OUTPUTS);
        assert!(SPEC.validate().is_ok(), "{:?}", SPEC.validate());
    }
}
