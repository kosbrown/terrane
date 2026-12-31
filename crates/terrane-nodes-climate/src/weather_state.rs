//! `climate.weather_state` (Weather State): the weather of one moment (season, day and time of
//! day) on the terrain, from the climate kernel (package N21a).
//!
//! `prepare` reads the terrain into the climate grid like the Climate node, sets the model
//! clock two model days (96 steps of 30 minutes) before the chosen moment, puts the state in
//! balance with the climate of that date ([`terrane_climate::Model::equilibrate`]) and runs the
//! steps up to the moment. The lows and highs come from the seed, so another seed gives other
//! weather on the same day. The tile phase is the one of the Climate node.
//!
//! The model year of Tempestarium is compressed: one step is 30 minutes of the day cycle but a
//! fifth of a calendar day. So the date moves by about 19 days during the 96 steps, while the
//! clock runs 48 hours.

use crate::common::{
    self, GridState, LOCALITY, Land, cancel_check, climate_error, finish, make_outputs,
    model_params, model_setup, number, placement, read_terrain, state_of,
};
use crate::maps::MapLayer;
use terrane_climate::Model;
use terrane_climate::constants::{STEP_S, STEPS_PER_YEAR};
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::{ConformanceCfg, GlobalState, Node};
use terrane_core::ops::fmath;
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

/// Steps the model runs before the moment (two days of the day cycle).
pub const SPIN_UP_STEPS: u32 = 96;

/// Options of the `season` parameter (local seasons).
pub const SEASONS: &[(&str, &str)] = &[
    ("spring", "Spring"),
    ("summer", "Summer"),
    ("autumn", "Autumn"),
    ("winter", "Winter"),
];

/// First day of the year (0 = 1 January) and length in days of each northern season, in the
/// order of [`SEASONS`] (meteorological seasons, as the kernel counts them).
const SEASON_DAYS: [(u32, u32); 4] = [(59, 92), (151, 92), (243, 91), (334, 90)];

/// Options of the `map` parameter.
pub const MAPS: &[(&str, &str)] = &[
    ("precipitation", "Precipitation"),
    ("temperature", "Temperature"),
    ("wind_speed", "Wind speed"),
    ("humidity", "Humidity"),
    ("cloud_cover", "Cloud cover"),
    ("pressure", "Pressure"),
];

/// The outputs, in spec order.
const OUTPUTS: [&str; 10] = [
    "height",
    "temperature",
    "precipitation",
    "wind_speed",
    "wind_direction",
    "humidity",
    "cloud_cover",
    "pressure",
    "snow_water",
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
                default: "summer",
            },
        )
        .group("Moment")
        .help("Season of the moment. Seasons are local: south of the equator, summer is December to February."),
        ParamSpec::new(
            "day",
            "Day",
            ParamKind::Int {
                min: 1,
                max: 92,
                default: 15,
            },
        )
        .group("Moment")
        .help("Day of the season, from 1. A day after the end of the season is its last day."),
        number("time", "Time of day", (0.0, 24.0), (0.0, 24.0), 14.0, Unit::None)
            .group("Moment")
            .help("Local time in hours, 0 to 24. 14 is two in the afternoon."),
        m[0],
        m[1],
        m[2],
        m[3],
        m[4],
        m[5],
        ParamSpec::new(
            "map",
            "Map",
            ParamKind::Enum {
                options: MAPS,
                default: "cloud_cover",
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
    help: "The weather of one moment on the terrain: temperature, rain or snow, wind, humidity, \
           clouds and pressure at a day and time of a season. The seed changes the lows and highs \
           that cross the map. A worldbuilding model on a coarse grid, after the Tempestarium \
           weather model; not a forecast. A terrain under 200 km wide is read as \
           200 km wide. Contains modified Copernicus Climate Change Service \
           information (ERA5).",
    params: &PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("water", "Water", PortKind::Mask).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("temperature", "Temperature", PortKind::Scalar),
        OutputSpec::new("precipitation", "Precipitation", PortKind::Scalar),
        OutputSpec::new("wind_speed", "Wind speed", PortKind::Scalar),
        OutputSpec::new("wind_direction", "Wind direction", PortKind::Scalar),
        OutputSpec::new("humidity", "Humidity", PortKind::Mask),
        OutputSpec::new("cloud_cover", "Cloud cover", PortKind::Mask),
        OutputSpec::new("pressure", "Pressure", PortKind::Scalar),
        OutputSpec::new("snow_water", "Snow on the ground", PortKind::Scalar),
        OutputSpec::new("map", "Map", PortKind::Color),
    ],
    locality: LOCALITY,
    // the height passes through, so the node sits in a chain and bypass keeps the terrain
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 40.0,
        mem_layers: 9,
    },
    ..NodeSpec::new("climate.weather_state", "Weather State", "climate")
};

/// Day of the year (0-364) of `day` (from 1) of local season `season`.
pub fn day_of_year(season: &str, day: i64, southern: bool) -> u32 {
    let local = SEASONS
        .iter()
        .position(|(id, _)| *id == season)
        .unwrap_or(1);
    let calendar = if southern { (local + 2) % 4 } else { local };
    let (start, len) = SEASON_DAYS[calendar];
    let d = (day.clamp(1, i64::from(len)) - 1) as u32;
    (start + d) % 365
}

/// The model clock for a moment: the step of `day_of_year` (a year later, so the spin-up
/// never starts before step 0) and the hour offset that puts that step at `hour`.
pub fn clock_for(day_of_year: u32, hour: f64) -> (u32, f64) {
    let year = f64::from(STEPS_PER_YEAR);
    let t = (f64::from(day_of_year) / 365.0 * year).round() as u32 + STEPS_PER_YEAR;
    let hours_per_step = STEP_S / 3600.0;
    let at = (f64::from(t) * hours_per_step) % 24.0;
    (t, (hour.clamp(0.0, 24.0) - at).rem_euclid(24.0))
}

/// The cell maps of the model state now (row 0 north).
fn moment_cells(m: &Model) -> Vec<(&'static str, Vec<f32>)> {
    let (u, v) = m.wind_ms();
    // The kernel's v points towards the south (grid rows); north is the other way.
    let north: Vec<f32> = v.iter().map(|x| -x).collect();
    let speed = u.iter().zip(v).map(|(a, b)| fmath::hypot(*a, *b)).collect();
    vec![
        ("temperature", m.air_temperature_c().to_vec()),
        ("precipitation", m.precipitation_mm_h().to_vec()),
        ("wind_speed", speed),
        ("wind_east", u.to_vec()),
        ("wind_north", north),
        (
            "humidity",
            m.relative_humidity_pct()
                .iter()
                .map(|h| h / 100.0)
                .collect(),
        ),
        ("cloud_cover", m.cloud_cover().to_vec()),
        ("pressure", m.pressure_hpa().to_vec()),
        ("snow_water", m.snow_mm().to_vec()),
    ]
}

/// The Weather State node.
pub struct WeatherState;

impl Node for WeatherState {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg::for_locality(SPEC.locality)
    }

    fn eval_only_params(&self) -> &'static [&'static str] {
        &["map"]
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        ctx.cancelled()?;
        let p = ctx.p().clone();
        let pl = placement(&p, ctx.world())?;
        let terrain = read_terrain(ctx, &pl)?;
        let (settings, geo) = model_setup(&p, &pl)?;
        let doy = day_of_year(p.choice("season")?, p.int("day")?, geo.southern());
        let (t, hour_offset) = clock_for(doy, p.float("time")?);
        let mut model = Model::new(&terrain.world, geo, settings).map_err(climate_error)?;
        model.set_clock(t - SPIN_UP_STEPS, hour_offset);
        model.equilibrate();
        let cancelled = cancel_check(ctx.cancel_handle());
        for i in 0..SPIN_UP_STEPS {
            if cancelled() {
                return Err(NodeError::Cancelled);
            }
            ctx.progress(i as f32 / SPIN_UP_STEPS as f32);
            model.step();
        }
        ctx.cancelled()?;
        let cells = moment_cells(&model);
        Ok(GlobalState::new(GridState {
            placement: pl,
            stats: common::summary_stats(&cells, &Land::of(&terrain)),
            cells,
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let map = MapLayer::from_id(ctx.p().choice("map")?).unwrap_or(MapLayer::CloudCover);
        let st: &GridState = state_of(ctx)?;
        let done = make_outputs(ctx, &OUTPUTS, st, map)?;
        let stats = st.stats.clone();
        finish(ctx, done, &stats);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_seasons_map_to_calendar_days() {
        assert_eq!(day_of_year("spring", 1, false), 59);
        assert_eq!(day_of_year("summer", 1, false), 151);
        assert_eq!(day_of_year("winter", 90, false), (334 + 89) % 365);
        // a day past the end of the season is its last day
        assert_eq!(day_of_year("autumn", 92, false), 243 + 90);
        // southern summer is the northern winter
        assert_eq!(day_of_year("summer", 1, true), 334);
        assert_eq!(day_of_year("winter", 1, true), 151);
    }

    #[test]
    fn the_clock_lands_on_the_day_and_hour() {
        for (doy, hour) in [(0u32, 0.0), (151, 14.0), (364, 23.5), (200, 7.25)] {
            let (t, off) = clock_for(doy, hour);
            assert!(t >= STEPS_PER_YEAR && STEPS_PER_YEAR > SPIN_UP_STEPS);
            let day = (f64::from(t) / f64::from(STEPS_PER_YEAR) * 365.0) % 365.0;
            assert!((day - f64::from(doy)).abs() < 0.11, "{doy}: {day}");
            let h = (f64::from(t) * STEP_S / 3600.0 + off) % 24.0;
            assert!((h - hour % 24.0).abs() < 1e-9, "{hour}: {h}");
        }
    }

    #[test]
    fn spec_lists_every_output_once() {
        let ids: Vec<&str> = SPEC.outputs.iter().map(|o| o.id).collect();
        assert_eq!(ids, OUTPUTS);
        assert!(SPEC.validate().is_ok(), "{:?}", SPEC.validate());
    }
}
