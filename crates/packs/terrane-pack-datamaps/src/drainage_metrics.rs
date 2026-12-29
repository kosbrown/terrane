//! `datamaps.drainage_metrics`: where water collects and how wide the valleys are. Global
//! locality: the upslope area of a pixel depends on the whole catchment above it, so it is
//! found once on the whole world at the simulation resolution S.
//!
//! - **Wetness index** (topographic wetness index, Beven and Kirkby 1979, "A physically based,
//!   variable contributing area model of basin hydrology", Hydrological Sciences Bulletin
//!   24(1)): `ln(a / tan b)`, with `a` the upslope area per unit contour width (m) and `b` the
//!   local slope. `prepare` fills the depressions of the height at S (`ops::flow` priority
//!   flood, outlets at the edges), routes the flow with multiple flow directions (Freeman 1991;
//!   Flow spread Adaptive: exponent per cell from the steepest downslope gradient, Qin, Zhu,
//!   Pei, Li, Zhou and Yang 2007, IJGIS 21(4), `ops::flow::routing::MfdExponent`; Fixed:
//!   exponent 1.1, the result before HR8) and accumulates it (Flow accumulation Routed: exactly
//!   in topological order; Stochastic: the mean of random walks along the same graph, HL6,
//!   `ops::flow::stochastic`, McDonald and Cordonnier 2026, ACM TOG 45(4)): `a = cells * px` (the area of the cells upstream, the
//!   cell itself included, over the cell width). A filled depression takes the largest area of
//!   its cells everywhere (the flow across a filled flat is an artefact of the fill). `eval` samples `ln a` bilinearly at each pixel
//!   and takes the slope from the full-resolution height (Horn gradient, halo 1 px), so slopes
//!   keep their detail. `tan b` is at least [`MIN_TAN_SLOPE`], so flat ground and lakes stay
//!   finite (and wet).
//! - **Valley width**: twice the distance from a pixel to the nearest ground that is higher
//!   than the pixel by the Depth, searched in [`WIDTH_DIRECTIONS`] directions up to half the
//!   Max Width (`max_width` when none is found). Measured at S in `prepare`, sampled
//!   bilinearly in `eval`. On a valley floor it is the width of the valley at that depth; on a
//!   hillside it is small (the slope above is close); on peaks and wide plains it is the Max
//!   Width.
//!
//! Limits: features narrower than one S pixel are not resolved in the upslope area or the
//! width. CPU only.

use crate::common::{channel0, input, number, on_region};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, GlobalState, Node, SimState};
use terrane_core::ops::flow::priority_flood::{Flooded, Grid, Outlets, priority_flood};
use terrane_core::ops::flow::routing::{MFD_EXPONENT, MfdExponent, Router, mfd_with, route};
use terrane_core::ops::flow::stochastic::{Accumulation, StochasticKey};
use terrane_core::ops::resample::{Filter, resample};
use terrane_core::ops::{fmath, gradient, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, framework::SIM_RES};

/// Smallest `tan b` of the wetness index (a slope of about 0.06 degrees): flat ground and lake
/// surfaces get a large but finite index.
pub const MIN_TAN_SLOPE: f64 = 1.0e-3;

/// Directions of the valley width search (every 22.5 degrees).
pub const WIDTH_DIRECTIONS: usize = 16;

/// Most steps along one direction of the width search; a longer search takes longer steps.
pub const MAX_WIDTH_STEPS: u32 = 256;

/// Largest simulation resolution: the MFD graph holds about 40 bytes per cell.
const MAX_SIM_RES: u32 = 2048;

/// Rule 4 bound (RMS of a request against twice its resolution box-filtered, of the range).
/// The upslope area and the width come from one S at both resolutions, but the width is a
/// step function of the search steps (jumps of a whole step between neighbouring cells), and
/// bilinear sampling then box filtering rounds its jumps differently from sampling once:
/// measured 0.026 for the width (harness, S 64-128) and below 0.02 for the wetness index, so
/// the bound is twice the default 0.02.
const COHERENCE_RMS: f32 = 0.04;

static PARAMS: &[ParamSpec] = &[
    number(
        "depth",
        "Depth",
        (0.1, 5000.0),
        (5.0, 200.0),
        30.0,
        Unit::Metres,
    )
    .help("The valley width is measured this many metres above the valley floor: twice the distance to the nearest ground that is this much higher."),
    number(
        "max_width",
        "Max Width",
        (10.0, 200_000.0),
        (500.0, 10_000.0),
        3000.0,
        Unit::Metres,
    )
    .help("Widest valley that is measured, in metres. Where no higher ground is found within half of it (the highest tops, wide plains), the width is this value."),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: MAX_SIM_RES as i64,
            default: 0,
        },
    )
    .help("Grid size across the world on which the flow and the widths are found. 0 uses the build setting. Valleys narrower than one pixel of this grid are not seen."),
    ParamSpec::new(
        "flow_spread",
        "Flow spread",
        ParamKind::Enum {
            options: FLOW_SPREADS,
            default: "adaptive",
        },
    )
    .help("How water divides among the lower neighbours. Adaptive: the steeper the ground, the more the flow keeps to the steepest way down; on flat ground it spreads widely. Fixed: the same moderate spread everywhere (the result before this option existed)."),
    ParamSpec::new(
        "flow_accumulation",
        "Flow accumulation",
        ParamKind::Enum {
            options: FLOW_ACCUMULATIONS,
            default: "routed",
        },
    )
    .help("How the upslope area adds up the water from upslope. Routed: every cell passes its water on exactly, split among its lower neighbours (smooth; the result before this option existed). Stochastic: water drops start all over the map and each runs down one random way, likelier down steeper ground; the area is their sum. On average it is the same as Routed, with a grainy, braided look that changes with the seed."),
];

/// Options of `flow_spread` (HR8; names in docs/names.md).
static FLOW_SPREADS: &[(&str, &str)] = &[("adaptive", "Adaptive"), ("fixed", "Fixed")];

/// Options of `flow_accumulation` (HL6; names in docs/names.md).
static FLOW_ACCUMULATIONS: &[(&str, &str)] = &[("routed", "Routed"), ("stochastic", "Stochastic")];

pub static SPEC: NodeSpec = NodeSpec {
    // 2: HR8, adaptive MFD exponent by default.
    impl_version: 2,
    help: "Measures where water collects and how wide the valleys are. Wetness index: ln(upslope area / slope), high in valley floors and hollows where much water arrives on gentle ground, low on ridges and steep slopes. Valley width: twice the distance to ground higher by the Depth, in metres. The flow is found on the whole world at the simulation resolution.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("wetness", "Wetness index", PortKind::Scalar),
        OutputSpec::new("valley_width", "Valley width", PortKind::Scalar),
    ],
    locality: Locality::Global {
        base_res: 256,
        default_res: 1024,
        max_res: MAX_SIM_RES,
    },
    // The tile phase (two bilinear samples and a slope per pixel). `prepare` with the terrain
    // takes about 1.2 s at S = 1024 and 4.5 s at S = 2048 (4 threads; docs/nodes/datamaps.md).
    cost: NodeCost {
        ns_per_px: 25.0,
        mem_layers: 4,
    },
    ..NodeSpec::new("datamaps.drainage_metrics", "Drainage Metrics", "datamaps")
};

/// The settings, parsed once from the parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub depth_m: f64,
    pub max_width_m: f64,
    /// MFD exponent law of the upslope area.
    pub spread: MfdExponent,
    /// The upslope area sums random walks (HL6) instead of the exact MFD accumulation.
    pub stochastic: bool,
}

impl Settings {
    /// Reads and checks the parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let depth_m = p.float("depth")?;
        let max_width_m = p.float("max_width")?;
        for (id, v) in [("depth", depth_m), ("max_width", max_width_m)] {
            if !(v.is_finite() && v > 0.0) {
                return Err(NodeError::bad_param(
                    id,
                    format!("Drainage Metrics: `{id}` must be above 0 m, got {v}"),
                ));
            }
        }
        let spread = match p.choice("flow_spread")? {
            "fixed" => MfdExponent::Fixed(MFD_EXPONENT),
            _ => MfdExponent::ADAPTIVE,
        };
        Ok(Settings {
            depth_m,
            max_width_m,
            spread,
            stochastic: p.choice("flow_accumulation")? == "stochastic",
        })
    }
}

/// The `prepare` result at S: `ln a` (a in metres) and the valley width (metres).
pub struct DrainageState {
    pub ln_area: Arc<Field>,
    pub valley_width: Arc<Field>,
}

impl SimState for DrainageState {
    fn bytes(&self) -> u64 {
        self.ln_area.bytes() + self.valley_width.bytes()
    }

    fn field(&self, id: &str) -> Option<&Field> {
        match id {
            "ln_area" => Some(self.ln_area.as_ref()),
            "valley_width" => Some(self.valley_width.as_ref()),
            _ => None,
        }
    }
}

/// The Drainage Metrics node.
pub struct DrainageMetrics;

impl Node for DrainageMetrics {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, _p: &Params, px: f64, _input: &str) -> f64 {
        gradient::HALO_PX as f64 * px
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            coherence_rms: Some(COHERENCE_RMS),
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let settings = Settings::from_params(ctx.p())?;
        let height = ctx
            .field("height")
            .ok_or_else(|| NodeError::MissingInput("height".into()))?;
        let height = finite_heights(&channel0(height));
        let accumulation = if settings.stochastic {
            Accumulation::Stochastic(StochasticKey::for_region(ctx.seed(), &height.region))
        } else {
            Accumulation::Routed
        };
        let cancel = ctx.cancel_handle();
        let ln_area = upslope_ln_area(&height, settings.spread, accumulation, cancel.as_deref())?;
        ctx.cancelled()?;
        let valley_width = valley_width(&settings, &height, || ctx.cancelled())?;
        Ok(GlobalState::new(DrainageState {
            ln_area: Arc::new(ln_area),
            valley_width: Arc::new(valley_width),
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let state = ctx.global::<DrainageState>().ok_or_else(|| {
            NodeError::Contract("datamaps.drainage_metrics: no prepare state".into())
        })?;
        let (ln_area, width) = (state.ln_area.clone(), state.valley_width.clone());
        if ctx.wants("wetness") {
            let height = channel0(input(ctx, "height")?).into_owned();
            let wet = wetness_index(&ln_area, &height, r)?;
            ctx.cancelled()?;
            ctx.set("wetness", wet);
        }
        let width = sample_state(&width, r, Filter::Bilinear)?.with_unit(Unit::Metres);
        ctx.set("valley_width", width);
        Ok(())
    }
}

/// `height` with every non-finite value replaced by the lowest finite one (0 when none), so
/// the flood and the width search see a complete grid.
fn finite_heights(height: &Field) -> Field {
    let lowest = height
        .data()
        .iter()
        .copied()
        .filter(|v| v.is_finite())
        .fold(f32::INFINITY, f32::min);
    let fallback = if lowest.is_finite() { lowest } else { 0.0 };
    crate::common::map1(FieldKind::Height, Unit::Metres, height, |v| {
        if v.is_finite() { v } else { fallback }
    })
}

/// `ln a` on the grid of `height`: depressions filled, MFD flow (exponent law `spread`:
/// [`MfdExponent::ADAPTIVE`] by default, `Fixed(`[`MFD_EXPONENT`]`)` for the result before HR8)
/// accumulated from one cell each with `accumulation` (exact or stochastic, HL6), `a = cells * px`. Every cell of a filled
/// depression (a lake of the flood) gets the largest area of its lake: the routing across the
/// flat lake surface is an artefact of the fill (straight parallel lines), while the water of
/// the whole lake is the water that reaches it. `cancel` stops the stochastic walks.
pub fn upslope_ln_area(
    height: &Field,
    spread: MfdExponent,
    accumulation: Accumulation,
    cancel: Option<&AtomicBool>,
) -> Result<Field, NodeError> {
    let region = height.region;
    let grid = Grid::of(&region)?;
    let flooded = priority_flood(height.data(), grid, &Outlets::EDGES)?;
    let (single, _) = route(&flooded.filled, grid, &Outlets::EDGES, &Router::D8)?;
    let graph = mfd_with(&flooded.filled, &single, &Outlets::EDGES, spread, region.px)?;
    let mut cells = accumulation.run(&graph, None, cancel)?;
    spread_over_lakes(&flooded, &mut cells);
    let px = region.px;
    let ln_area: Vec<f32> = cells
        .iter()
        .map(|&c| fmath::ln64(c.max(1.0) as f64 * px) as f32)
        .collect();
    Ok(Field::from_vec(FieldKind::Scalar, region, 1, &ln_area)?.with_unit(Unit::None))
}

/// Sets every lake cell of `flooded` to the largest value of `cells` in its lake.
fn spread_over_lakes(flooded: &Flooded, cells: &mut [f32]) {
    let mut largest = vec![0.0f32; flooded.lakes.len()];
    for (&lake, &c) in flooded.lake.iter().zip(cells.iter()) {
        if lake != 0 {
            let l = &mut largest[lake as usize - 1];
            *l = l.max(c);
        }
    }
    for (&lake, c) in flooded.lake.iter().zip(cells.iter_mut()) {
        if lake != 0 {
            *c = largest[lake as usize - 1];
        }
    }
}

/// The wetness index on `out`: `ln a` sampled bilinearly from `ln_area` minus
/// `ln(max(tan b, MIN_TAN_SLOPE))` of `height` (which covers `out` grown by one pixel).
pub fn wetness_index(ln_area: &Field, height: &Field, out: Region) -> Result<Field, NodeError> {
    let surface = on_region(height, &out.expand_px(gradient::HALO_PX))?;
    let tan = gradient::slope(&surface, out)?;
    let area = sample_state(ln_area, out, Filter::Bilinear)?;
    let mut wet = Field::new(FieldKind::Scalar, out).with_unit(Unit::None);
    let (a, t) = (area.data(), tan.data());
    let w = out.w as usize;
    par::for_rows_mut(&mut wet, |rows, band| {
        let start = rows.start as usize * w;
        for (i, v) in band.iter_mut().enumerate() {
            let tan_b = (t[start + i] as f64).max(MIN_TAN_SLOPE);
            let ln_tan = fmath::ln64(if tan_b.is_finite() {
                tan_b
            } else {
                MIN_TAN_SLOPE
            });
            *v = (a[start + i] as f64 - ln_tan) as f32;
        }
    });
    Ok(wet)
}

/// The valley width (metres) on the grid of `height`; `cancelled` is called once per band.
pub fn valley_width(
    settings: &Settings,
    height: &Field,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let region = height.region;
    let search = WidthSearch::new(settings, region);
    let (w, h) = (region.w as usize, region.h as usize);
    let z = height.data();
    let mut out = Field::new(FieldKind::Scalar, region).with_unit(Unit::Metres);
    // Bands of rows on this thread in turn, so the cancel flag is read between them; each band
    // runs its rows in parallel.
    let band_rows = par::BAND_ROWS as usize * 4;
    for y0 in (0..h).step_by(band_rows) {
        cancelled()?;
        let y1 = (y0 + band_rows).min(h);
        let rows = par::map_chunks(y1 - y0, 1, |r| {
            let y = y0 + r.start;
            (0..w)
                .map(|x| search.width_at(z, w, h, x, y))
                .collect::<Vec<f32>>()
        });
        for (dy, row) in rows.into_iter().enumerate() {
            let y = (y0 + dy) as u32;
            let start = out.index(0, y);
            out.data_mut()[start..start + w].copy_from_slice(&row);
        }
    }
    Ok(out)
}

/// The width search: step vectors in pixels and the step length in metres.
struct WidthSearch {
    steps: u32,
    step_px: f64,
    step_m: f64,
    directions: [(f64, f64); WIDTH_DIRECTIONS],
    depth: f32,
    max_width: f32,
}

impl WidthSearch {
    fn new(settings: &Settings, region: Region) -> Self {
        let half_px = 0.5 * settings.max_width_m / region.px;
        let steps = (half_px.ceil().max(1.0) as u32).min(MAX_WIDTH_STEPS);
        let step_px = half_px.max(1.0) / steps as f64;
        let directions = std::array::from_fn(|i| {
            let a = std::f64::consts::TAU * i as f64 / WIDTH_DIRECTIONS as f64;
            let (s, c) = fmath::sin_cos64(a);
            (c, s)
        });
        WidthSearch {
            steps,
            step_px,
            step_m: step_px * region.px,
            directions,
            depth: settings.depth_m as f32,
            max_width: settings.max_width_m as f32,
        }
    }

    /// Twice the distance from cell `(x, y)` to the nearest higher ground (nearest cell of each
    /// step; steps outside the grid find nothing). Steps run outward over all directions at
    /// once, so the first hit is the nearest.
    fn width_at(&self, z: &[f32], w: usize, h: usize, x: usize, y: usize) -> f32 {
        let target = z[y * w + x] + self.depth;
        for k in 1..=self.steps {
            let reach = k as f64 * self.step_px;
            for &(dx, dy) in &self.directions {
                let sx = (x as f64 + dx * reach).round();
                let sy = (y as f64 + dy * reach).round();
                if sx < 0.0 || sy < 0.0 || sx >= w as f64 || sy >= h as f64 {
                    continue;
                }
                if z[sy as usize * w + sx as usize] > target {
                    return (2.0 * k as f64 * self.step_m).min(self.max_width as f64) as f32;
                }
            }
        }
        self.max_width
    }
}

/// `state` (a field at S) sampled onto `r` with `filter`. Only the S cells under `r` plus two
/// cells on every side are read (the bilinear taps), so a tile's work stays small; the samples
/// are the same as from the whole state.
pub fn sample_state(state: &Field, r: Region, filter: Filter) -> Result<Field, NodeError> {
    const MARGIN_CELLS: i64 = 2;
    let spx = state.region.px;
    let rect = r.rect();
    let x0 = (rect.min.x / spx).floor() as i64 - MARGIN_CELLS;
    let y0 = (rect.min.y / spx).floor() as i64 - MARGIN_CELLS;
    let x1 = (rect.max.x / spx).ceil() as i64 + MARGIN_CELLS;
    let y1 = (rect.max.y / spx).ceil() as i64 + MARGIN_CELLS;
    let want = Region::on_grid(spx, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32);
    let window = match state.region.intersect(&want) {
        Some(cut) => state.crop(&cut)?,
        // The request lies beyond the state (far outside the world): the nearest edge cells.
        None => state.clone(),
    };
    Ok(resample(&window, r, filter))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn settings(depth_m: f64, max_width_m: f64) -> Settings {
        Settings {
            depth_m,
            max_width_m,
            spread: MfdExponent::ADAPTIVE,
            stochastic: false,
        }
    }

    #[test]
    fn width_of_a_flat_floored_valley_is_twice_the_distance_to_the_depth() {
        // A floor 400 m wide (x = 80..120), then flanks rising 1 m per 10 m cell.
        let r = Region::on_grid(10.0, 0, 0, 201, 41);
        let h = Field::from_fn(FieldKind::Height, r, |x, _, _| {
            ((x as f32 - 100.0).abs() - 20.0).max(0.0)
        });
        let w = valley_width(&settings(30.0, 3000.0), &h, || Ok(())).unwrap();
        // From the centre, the first cell higher than 30 m is 20 + 31 cells away.
        let floor = w.get(100, 20, 0).unwrap();
        assert!((floor - 1020.0).abs() < 1e-3, "{floor}");
        // On the flank the uphill ground is closer: 31 cells.
        let flank = w.get(150, 20, 0).unwrap();
        assert!((flank - 620.0).abs() < 1e-3, "{flank}");
    }

    #[test]
    fn width_is_the_max_without_higher_ground() {
        let r = Region::on_grid(10.0, 0, 0, 30, 30);
        let h = Field::filled(FieldKind::Height, r, 100.0);
        let w = valley_width(&settings(5.0, 400.0), &h, || Ok(())).unwrap();
        assert!(w.data().iter().all(|&v| v == 400.0));
    }

    #[test]
    fn ln_area_grows_downstream_on_a_tilted_plane() {
        // A plane falling to the south: the flow runs to row 0.
        let r = Region::on_grid(10.0, 0, 0, 20, 20);
        let h = Field::from_fn(FieldKind::Height, r, |_, y, _| y as f32);
        for spread in [MfdExponent::ADAPTIVE, MfdExponent::Fixed(MFD_EXPONENT)] {
            let a = upslope_ln_area(&h, spread, Accumulation::Routed, None).unwrap();
            let col = |y| a.get(10, y, 0).unwrap();
            assert!(
                col(2) > col(10) && col(10) > col(17),
                "{} {} {}",
                col(2),
                col(10),
                col(17)
            );
        }
    }

    #[test]
    fn flow_spread_is_read() {
        use terrane_core::params::ParamValue;
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        assert_eq!(
            Settings::from_params(&p).unwrap().spread,
            MfdExponent::ADAPTIVE
        );
        let raw = Params::new().with("flow_spread", ParamValue::Enum("fixed".into()));
        let p = Params::normalize(PARAMS, &raw).unwrap();
        assert_eq!(
            Settings::from_params(&p).unwrap().spread,
            MfdExponent::Fixed(MFD_EXPONENT)
        );
    }

    /// HL6: Stochastic is read; its upslope area grows downstream like the routed one and has
    /// about the same mean.
    #[test]
    fn stochastic_flow_accumulation_matches_routed_on_average() {
        use terrane_core::params::ParamValue;
        let raw = Params::new().with("flow_accumulation", ParamValue::Enum("stochastic".into()));
        let p = Params::normalize(PARAMS, &raw).unwrap();
        assert!(Settings::from_params(&p).unwrap().stochastic);
        let r = Region::on_grid(10.0, 0, 0, 40, 40);
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            y as f32 + 0.3 * (x as f32 - 20.0).abs()
        });
        let key = StochasticKey::for_region(5, &r);
        let routed =
            upslope_ln_area(&h, MfdExponent::ADAPTIVE, Accumulation::Routed, None).unwrap();
        let stoch = upslope_ln_area(
            &h,
            MfdExponent::ADAPTIVE,
            Accumulation::Stochastic(key),
            None,
        )
        .unwrap();
        assert_ne!(routed.data(), stoch.data());
        let col = |y| stoch.get(20, y, 0).unwrap();
        assert!(col(2) > col(20) && col(20) > col(37));
        // The mean of the area (not of its logarithm: single walks make `ln a` grainy).
        let mean = |f: &Field| {
            f.data()
                .iter()
                .map(|&v| fmath::exp64(v as f64))
                .sum::<f64>()
                / 1600.0
        };
        let (a, b) = (mean(&routed), mean(&stoch));
        assert!((a / b - 1.0).abs() < 0.05, "{a} vs {b}");
    }

    #[test]
    fn default_settings_are_read() {
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        assert_eq!(Settings::from_params(&p).unwrap(), settings(30.0, 3000.0));
    }
}
