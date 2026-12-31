//! Parts shared by the Climate and Weather State nodes: the parameters of the model, the
//! `prepare` state (cells of the climate grid) and the tile phase that brings the cells onto a
//! region.

use crate::maps::{self, MapLayer};
use crate::place::{Placement, RegionTaps};
use crate::terrain::{TerrainWorld, terrain_world};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_climate::{ClimateError, Geometry, Settings, Wind};
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::SimState;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::spec::Locality;

/// Locality of both nodes: Global with a small, fixed simulation range. The climate grid
/// (100-400 cells) does not depend on the simulation resolution S; S only sets how finely the
/// height input is read into the grid. S is capped at 1024, so the context pass stays cheap in
/// tiled builds, and its default is the cap, so the preview (simulation 1024 by default) and a
/// build read the same heights. The model is chaotic: another S gives slightly other heights in
/// the cells and so another climate in the details.
pub const LOCALITY: Locality = Locality::Global {
    base_res: 256,
    default_res: 1024,
    max_res: 1024,
};

/// Default climate grid of the nodes, cells along each side. The kernel's default is 200 (the
/// Tempestarium grid); the nodes use 100 so that a first result comes in seconds.
pub const DEFAULT_GRID: i64 = 100;

/// World width under which the node says how it reads the terrain (plan 5.1,
/// the Tempestarium minimum). It is also the smallest map width that the model runs at: a
/// smaller world is read as a map of this width (the "200 km reading" of plan 5.1, as the
/// Tempestarium export does). The model is made for maps of 200 to 5000 km. On much smaller
/// cells, steep terrain makes it unstable: the foehn and slope terms gave seasonal means of
/// 30 to 135 degC on rough worlds of 2 to 16 km.
pub const MIN_WIDTH_KM: f64 = 200.0;

/// A plain number parameter.
pub const fn number(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

/// Options of the `wind` parameter.
pub const WIND_OPTIONS: &[(&str, &str)] = &[("auto", "Auto"), ("set", "Set direction")];

/// The parameters of the model run, shared by both nodes (group "Place" and "Wind").
pub const fn model_params() -> [ParamSpec; 6] {
    [
        number(
            "latitude",
            "Latitude",
            (-85.0, 85.0),
            (-70.0, 70.0),
            45.0,
            Unit::Degrees,
        )
        .group("Place")
        .help("Latitude of the centre of the world, in degrees. North is positive."),
        ParamSpec::new(
            "grid",
            "Grid size",
            ParamKind::Int {
                min: 100,
                max: 400,
                default: DEFAULT_GRID,
            },
        )
        .group("Place")
        .help(
            "Cells of the climate grid along each side of the world. More cells give more \
             detail and take longer: 200 takes about 4 times as long as 100.",
        ),
        ParamSpec::new(
            "wind",
            "Wind",
            ParamKind::Enum {
                options: WIND_OPTIONS,
                default: "auto",
            },
        )
        .group("Wind")
        .help("Auto uses the real prevailing winds of the latitude and season. Set direction turns them to one direction."),
        ParamSpec::new("wind_from", "Wind from", ParamKind::Angle { default: 270.0 })
            .group("Wind")
            .help("Direction the prevailing wind comes from, in degrees clockwise from north. 270 is a west wind.")
            .visible_when(Cond::Is {
                param: "wind",
                value: CondValue::Enum("set"),
            }),
        number(
            "wind_strength",
            "Prevailing wind",
            (0.3, 1.8),
            (0.3, 1.8),
            1.0,
            Unit::None,
        )
        .group("Wind")
        .help("Strength of the prevailing wind. 1 is normal."),
        ParamSpec::new("seed", "Seed", ParamKind::Seed)
            .group("Wind")
            .help("Changes the series of lows and highs that cross the map, and with it the amount of rain in the year."),
    ]
}

/// The model settings and grid geometry from the shared parameters.
pub fn model_setup(p: &Params, pl: &Placement) -> Result<(Settings, Geometry), NodeError> {
    let wind = match p.choice("wind")? {
        "set" => Wind::From {
            degrees: p.angle_deg("wind_from")?,
        },
        _ => Wind::Auto,
    };
    let seed = p.seed("seed")?;
    let settings = Settings {
        wind,
        prevailing_strength: p.float("wind_strength")?.clamp(0.3, 1.8),
        seed: (seed ^ (seed >> 32)) as u32,
        ..Settings::default()
    };
    let geo = Geometry::new(
        pl.n,
        pl.width_km().max(MIN_WIDTH_KM),
        p.float("latitude")?.clamp(-85.0, 85.0),
    )
    .map_err(climate_error)?;
    Ok((settings, geo))
}

/// The climate grid of the node: `grid` cells over the world.
pub fn placement(
    p: &Params,
    ctx_world: &terrane_core::world::WorldInfo,
) -> Result<Placement, NodeError> {
    let n = p.int("grid")?.clamp(100, 400) as usize;
    Ok(Placement::new(ctx_world, n))
}

/// A kernel error as a node error.
pub fn climate_error(e: ClimateError) -> NodeError {
    match e {
        ClimateError::Cancelled => NodeError::Cancelled,
        other => NodeError::Failed(other.to_string()),
    }
}

/// Reads the terrain of the `prepare` inputs into a climate world, and warns about a world that
/// is too small or has no land.
pub fn read_terrain(ctx: &mut PrepareCtx, pl: &Placement) -> Result<TerrainWorld, NodeError> {
    let world = ctx.world().clone();
    let height = ctx
        .field("height")
        .ok_or_else(|| NodeError::MissingInput("height".into()))?;
    let t = terrain_world(height, ctx.field("water"), &world, pl).map_err(climate_error)?;
    if pl.width_km() < MIN_WIDTH_KM {
        ctx.warn(format!(
            "The world is {:.1} km wide. A terrain under {MIN_WIDTH_KM:.0} km wide is read as \
             {MIN_WIDTH_KM:.0} km wide. Make the world larger for a climate that changes across \
             the map.",
            pl.width_km()
        ));
    }
    if t.land_share == 0.0 {
        ctx.warn(
            "The world has no land above the sea level. The climate is that of open sea.".into(),
        );
    }
    Ok(t)
}

/// A function that tells the kernel when the request was cancelled.
pub fn cancel_check(flag: Option<Arc<AtomicBool>>) -> impl Fn() -> bool + Sync {
    move || flag.as_ref().is_some_and(|f| f.load(Ordering::Relaxed))
}

/// How an output id of the nodes is brought onto a region.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OutputKind {
    pub kind: FieldKind,
    pub unit: Unit,
    /// Values are at least 0.
    pub non_negative: bool,
}

/// The field kind, unit and limits of a cell output id.
pub fn output_kind(id: &str) -> Option<OutputKind> {
    let scalar = |unit, non_negative| OutputKind {
        kind: FieldKind::Scalar,
        unit,
        non_negative,
    };
    let mask = OutputKind {
        kind: FieldKind::Mask,
        unit: Unit::None,
        non_negative: true,
    };
    Some(match id {
        "rainfall" | "snowfall" | "precipitation" | "snow_water" => scalar(Unit::Millimetres, true),
        "temperature" => scalar(Unit::Celsius, false),
        "wind_speed" => scalar(Unit::MetresPerSecond, true),
        "pressure" => scalar(Unit::None, true),
        "humidity" | "cloud_cover" | "rain_mask" | "snowfall_mask" => mask,
        _ => return None,
    })
}

/// Named cell maps of the climate grid (`n` x `n`, row 0 north), ready for the tile phase. The
/// `prepare` state of Weather State; Climate makes it for the chosen season.
pub struct GridState {
    pub placement: Placement,
    /// `(output id, cells)`; `wind_east` and `wind_north` (m/s) give `wind_direction`.
    pub cells: Vec<(&'static str, Vec<f32>)>,
    /// Statistics the tile phase reports (`ctx.stat`).
    pub stats: Vec<(&'static str, f64)>,
}

impl SimState for GridState {
    fn bytes(&self) -> u64 {
        self.cells.iter().map(|(_, c)| c.len() as u64 * 4).sum()
    }
}

impl GridState {
    fn cells(&self, id: &str) -> Result<&[f32], NodeError> {
        self.cells
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, c)| c.as_slice())
            .ok_or_else(|| NodeError::Contract(format!("climate state has no `{id}` cells")))
    }

    /// The cells the `map` output shows for `layer`: the mask for rain and snow (so the colour
    /// follows the node's Full rain and Full snowfall), else the quantity itself.
    fn map_cells(&self, layer: MapLayer) -> Result<&[f32], NodeError> {
        match layer {
            MapLayer::Rainfall if self.has("rain_mask") => self.cells("rain_mask"),
            MapLayer::Snowfall if self.has("snowfall_mask") => self.cells("snowfall_mask"),
            other => self.cells(other.output()),
        }
    }

    fn has(&self, id: &str) -> bool {
        self.cells.iter().any(|(k, _)| *k == id)
    }
}

/// The land of the climate grid, for the statistics.
pub struct Land {
    /// Share of the grid that is land or lake, 0-1.
    pub share: f64,
    /// One value for each cell: land or lake.
    pub cells: Vec<bool>,
}

impl Land {
    pub fn of(t: &TerrainWorld) -> Self {
        let sea = terrane_climate::Surface::Sea;
        Self {
            share: t.land_share,
            cells: t.world.surface.iter().map(|s| *s != sea).collect(),
        }
    }
}

/// Statistics of a state: the land share, the mean wind direction over the map (a value for
/// the Wind from parameter of Wind Sand), and the land means of temperature and of every mask.
pub fn summary_stats(cells: &[(&'static str, Vec<f32>)], land: &Land) -> Vec<(&'static str, f64)> {
    let any_land = land.cells.iter().any(|l| *l);
    let mean = |v: &[f32], only_land: bool| -> f64 {
        let (mut sum, mut count) = (0.0f64, 0u32);
        for (x, l) in v.iter().zip(&land.cells) {
            if !only_land || *l {
                sum += f64::from(*x);
                count += 1;
            }
        }
        if count > 0 {
            sum / f64::from(count)
        } else {
            0.0
        }
    };
    let find = |id: &str| {
        cells
            .iter()
            .find(|(k, _)| *k == id)
            .map(|(_, c)| c.as_slice())
    };
    let mut out = vec![("land_share", land.share)];
    if let (Some(e), Some(n)) = (find("wind_east"), find("wind_north")) {
        let from = wind_from_deg(mean(e, false) as f32, mean(n, false) as f32);
        out.push(("wind_from_deg", f64::from(from)));
    }
    for (id, key) in [
        ("temperature", "land_temperature_c"),
        ("rain_mask", "land_rain_mask"),
        ("snowfall_mask", "land_snowfall_mask"),
    ] {
        if let Some(v) = find(id) {
            out.push((key, mean(v, any_land)));
        }
    }
    out
}

/// The direction the wind comes from, degrees clockwise from north (0-360), for a wind
/// blowing towards (`east`, `north`); 0 for no wind.
pub fn wind_from_deg(east: f32, north: f32) -> f32 {
    if east == 0.0 && north == 0.0 {
        return 0.0;
    }
    let d = fmath::atan2_64(-f64::from(east), -f64::from(north)) * (180.0 / std::f64::consts::PI);
    let d = d.rem_euclid(360.0) as f32;
    // a direction just west of north rounds to 360 in f32
    if d >= 360.0 { 0.0 } else { d }
}

/// The `prepare` state of this request, as `T`.
pub fn state_of<'a, T: SimState>(ctx: &'a EvalCtx) -> Result<&'a T, NodeError> {
    ctx.global::<T>()
        .ok_or_else(|| NodeError::Contract("climate: no prepare state".into()))
}

/// The tile phase of both nodes: every wanted output on `ctx.region()`, sampled from the cells
/// of `st` at the world position of each pixel; `height` is the input height, passed through,
/// and `layer` is the quantity of the `map` output.
pub fn make_outputs(
    ctx: &EvalCtx,
    outputs: &[&'static str],
    st: &GridState,
    layer: MapLayer,
) -> Result<Vec<(&'static str, Field)>, NodeError> {
    ctx.cancelled()?;
    let r = ctx.region();
    let taps = RegionTaps::new(&st.placement, &r);
    let w = r.w as usize;
    let mut done: Vec<(&'static str, Field)> = Vec::new();
    for &id in outputs {
        if !ctx.wants(id) {
            continue;
        }
        ctx.cancelled()?;
        let field = match id {
            "height" => ctx
                .field("height")
                .ok_or_else(|| NodeError::MissingInput("height".into()))?
                .crop(&r)?,
            "wind_direction" => {
                let (e, n) = (st.cells("wind_east")?, st.cells("wind_north")?);
                let mut f = Field::new(FieldKind::Scalar, r).with_unit(Unit::Degrees);
                par::for_rows_mut(&mut f, |rows, out| {
                    for (j, y) in rows.enumerate() {
                        for x in 0..w {
                            let (ve, vn) =
                                (taps.sample(e, x, y as usize), taps.sample(n, x, y as usize));
                            out[j * w + x] = wind_from_deg(ve, vn);
                        }
                    }
                });
                f
            }
            "map" => {
                let cells = st.map_cells(layer)?;
                let lut = maps::layer_lut(layer)
                    .ok_or_else(|| NodeError::Contract("climate: no map gradient".into()))?;
                let mut f = Field::new(FieldKind::Color, r);
                par::for_rows_mut(&mut f, |rows, out| {
                    for (j, y) in rows.enumerate() {
                        for x in 0..w {
                            let v = taps.sample(cells, x, y as usize);
                            let c = lut.sample(maps::map_position(layer, v));
                            let k = (j * w + x) * 4;
                            out[k..k + 4].copy_from_slice(&[c.r, c.g, c.b, 1.0]);
                        }
                    }
                });
                f
            }
            _ => {
                let kind = output_kind(id).ok_or_else(|| {
                    NodeError::Contract(format!("climate: unknown output `{id}`"))
                })?;
                let cells = st.cells(id)?;
                let mut f = Field::new(kind.kind, r).with_unit(kind.unit);
                let mask = kind.kind == FieldKind::Mask;
                par::for_rows_mut(&mut f, |rows, out| {
                    for (j, y) in rows.enumerate() {
                        for x in 0..w {
                            let mut v = taps.sample(cells, x, y as usize);
                            if mask {
                                v = fmath::saturate(v);
                            } else if kind.non_negative {
                                v = v.max(0.0);
                            }
                            out[j * w + x] = v;
                        }
                    }
                });
                f
            }
        };
        done.push((id, field));
    }
    ctx.cancelled()?;
    Ok(done)
}

/// Gives the outputs and the statistics of the state to the request.
pub fn finish(ctx: &mut EvalCtx, done: Vec<(&'static str, Field)>, stats: &[(&'static str, f64)]) {
    for (id, f) in done {
        ctx.set(id, f);
    }
    for (k, v) in stats {
        ctx.stat(k, *v);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wind_from_points_against_the_flow() {
        // blowing towards the east = a west wind
        assert!((wind_from_deg(5.0, 0.0) - 270.0).abs() < 1e-4);
        // blowing towards the north = a south wind
        assert!((wind_from_deg(0.0, 3.0) - 180.0).abs() < 1e-4);
        assert!(wind_from_deg(0.0, -3.0).abs() < 1e-4);
        assert!((wind_from_deg(-1.0, 0.0) - 90.0).abs() < 1e-4);
        assert_eq!(wind_from_deg(0.0, 0.0), 0.0);
        let d = wind_from_deg(1e-9, -1.0);
        assert!((0.0..360.0).contains(&d));
    }

    #[test]
    fn output_kinds_cover_every_cell_output() {
        for id in [
            "rainfall",
            "snowfall",
            "precipitation",
            "snow_water",
            "temperature",
            "wind_speed",
            "pressure",
            "humidity",
            "cloud_cover",
            "rain_mask",
            "snowfall_mask",
        ] {
            assert!(output_kind(id).is_some(), "{id}");
        }
        assert_eq!(
            output_kind("temperature").map(|k| k.non_negative),
            Some(false)
        );
        assert!(output_kind("map").is_none());
    }

    #[test]
    fn model_setup_reads_the_parameters() {
        let specs = model_params();
        let p = Params::defaults(&specs)
            .with("wind", terrane_core::params::ParamValue::Enum("set".into()))
            .with("wind_from", terrane_core::params::ParamValue::Angle(90.0))
            .with("latitude", terrane_core::params::ParamValue::Float(-30.0));
        let pl = Placement::new(&terrane_core::world::WorldInfo::default(), 100);
        let (s, g) = model_setup(&p, &pl).unwrap();
        assert_eq!(s.wind, Wind::From { degrees: 90.0 });
        assert_eq!(s.prevailing_strength, 1.0);
        assert_eq!(g.n, 100);
        assert!(g.southern());
        // the default world (16.4 km) is read as a map of the smallest model width
        assert_eq!(g.width_km, MIN_WIDTH_KM);
        let wide = terrane_core::world::WorldInfo {
            rect: terrane_core::region::DRect::new(
                glam::DVec2::ZERO,
                glam::DVec2::new(409_600.0, 300_000.0),
            ),
            ..terrane_core::world::WorldInfo::default()
        };
        let (_, g) = model_setup(&p, &Placement::new(&wide, 100)).unwrap();
        assert!((g.width_km - 409.6).abs() < 1e-9);
    }
}
