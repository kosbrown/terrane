//! Ocean currents, sea temperature transport, tides, storm surge and lakes (package N21c), a
//! port of the ocean part of the Tempestarium model.
//!
//! The ocean is an option of a model run ([`Model::new_with_ocean`], [`run_year_with_ocean`]).
//! Without it the model is the N21a model, bit for bit. With it, these parts run:
//!
//! - Tides ([`Tides`]): once per world, a shallow-water solver gives the M2 and K1 tide of every
//!   sea cell (Laplace tidal equations, see `tide.rs`); S2, N2 and O1 follow from real-world
//!   ratios. Outputs: spring tidal range, form factor, fastest tidal current, and the tidal
//!   mixing of the shelf sea (Simpson and Hunter 1974: where `h / u^3` is small the tide mixes
//!   the water from top to bottom, so the summer sea surface stays cooler).
//! - Deep currents: dense water follows the depth contours of the open ocean (shallow water on
//!   its right) and passes only through deep gaps (`pad.rs`).
//! - Each step: the sea level and tidal current from the tide; the tilt of each lake from the
//!   wind (set-up and seiche, `lakes.rs`).
//! - Every third step: the wind drift of the surface water (Ekman: to the right of the wind in
//!   the north, to the left in the south), made free of divergence on a grid with a ring of
//!   open ocean round the map; the longshore current; the storm surge (wind set-up from
//!   `div(h grad eta) = div(tau / (rho g))`, plus 1 cm for each hPa of low pressure); and the
//!   transport of the sea-surface temperature by the current.
//!
//! The arithmetic keeps the order of the source, so the results agree with the JavaScript model
//! (handoff note `docs/dev/handoff/N21c.md`).

mod lakes;
mod pad;
mod tide;
mod year;

use std::f64::consts::PI;

use terrane_core::ops::fmath;

pub use lakes::Lake;
pub use tide::TideRun;
pub use year::{OceanClimate, OceanSeason, run_year_with_ocean};

use crate::constants::{RAD, STEP_S};
use crate::geometry::Geometry;
use crate::grid::{divergence, sor_solve};
use crate::model::Model;
use crate::util::js_round;
use crate::world::World;
use crate::{ClimateError, Settings};
use lakes::Lakes;
use pad::{PAD_CELLS_AT_200, Pad};
use tide::{DIURNAL_SPRING, SEMIDIURNAL_SPRING, TideInput};

/// The ocean runs every this many steps (`step`: `t % 3`).
const OCEAN_EVERY: u32 = 3;
/// Sweeps of the ocean solver: the first time, then each time (warm start).
const OCEAN_SWEEPS_FIRST: usize = 400;
const OCEAN_SWEEPS: usize = 6;
/// Sweeps of the surge solver: the first time, then each time.
const SURGE_SWEEPS_FIRST: usize = 80;
const SURGE_SWEEPS: usize = 5;
/// Surface drift for each m/s of wind, m/s.
const DRIFT_PER_WIND: f64 = 0.022;
/// Part of the prevailing wind of the row that adds to the drift.
const DRIFT_PREVAILING: f64 = 0.7;
/// Largest turn of the drift from the wind direction, degrees, reached 12 degrees from the
/// equator.
const DRIFT_TURN_DEG: f64 = 40.0;
/// Each ocean step the drift keeps this part of its old value and takes this part of the new.
const DRIFT_KEEP: f64 = 0.6;
const DRIFT_NEW: f64 = 0.4;
/// The sea surface temperature moves this many current steps per ocean step (the source speeds
/// up the transport).
const SST_TRANSPORT_STEPS: f64 = 6.0;
/// Part of the tidal current that moves the sea surface temperature.
const SST_TIDAL_PART: f64 = 0.35;
/// Wind stress over the water weight, per metre of cell (surge).
const SURGE_STRESS: f64 = 1.25 * 1.3e-3 / (1000.0 * 9.81);
/// The wind set-up stays inside +-4 m.
const SURGE_LIMIT_M: f64 = 4.0;
/// Sea level rise for each hPa of low pressure, m (inverse barometer).
const BAROMETER_M_PER_HPA: f64 = 0.00993;
/// Mean sea-level pressure, hPa.
const MEAN_PRESSURE_HPA: f64 = 1013.0;

/// Sea depth in metres from the depth index 0-1 of the world (`depthM`): shelf below 300 m,
/// open ocean about 3 km.
pub fn depth_m(index: f32) -> f64 {
    let d = f64::from(index);
    15.0 + 2985.0 * d * d
}

/// `Math.hypot` of JavaScript (V8): scaled by the largest value, Kahan sum of the squares. The
/// source uses it for speeds and amplitudes; this keeps its bits.
pub(crate) fn js_hypot(values: &[f64]) -> f64 {
    let max = values.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if max == 0.0 {
        return 0.0;
    }
    let (mut sum, mut compensation) = (0.0f64, 0.0f64);
    for v in values {
        let x = v.abs() / max;
        let summand = x * x - compensation;
        let next = sum + summand;
        compensation = (next - sum) - summand;
        sum = next;
    }
    sum.sqrt() * max
}

/// The tide of a world: harmonic constants and the fields made from them. All fields have one
/// value per map cell (row 0 north), 0 outside the sea.
#[derive(Clone, Debug, PartialEq)]
pub struct Tides {
    /// Sea level of M2 (cos, sin), K1 (cos, sin), m; then the east current and the south
    /// current in the same order, m/s.
    pub harmonics: [Vec<f32>; 12],
    /// Range from low water to high water at spring tide, m.
    pub range_m: Vec<f32>,
    /// Form factor (K1 + O1) / (M2 + S2): below 0.25 two equal tides a day, above 3 one tide
    /// a day.
    pub form_factor: Vec<f32>,
    /// Fastest tidal current at spring tide, m/s.
    pub max_current_ms: Vec<f32>,
    /// Tidal mixing of the water column, 0-1 (Simpson-Hunter).
    pub mixing: Vec<f32>,
    /// Facts about the solver run.
    pub run: TideRun,
}

impl Tides {
    /// Range, form factor, fastest current and mixing from the harmonics (`finishTide`).
    fn new(harmonics: [Vec<f32>; 12], run: TideRun, ocean: &[bool], sea_depth: &[f32]) -> Self {
        let cells = ocean.len();
        let mut t = Tides {
            range_m: vec![0.0; cells],
            form_factor: vec![0.0; cells],
            max_current_ms: vec![0.0; cells],
            mixing: vec![0.0; cells],
            harmonics,
            run,
        };
        for i in (0..cells).filter(|&i| ocean[i]) {
            let a = |k: usize| f64::from(t.harmonics[k][i]);
            let semi = js_hypot(&[a(0), a(1)]);
            let diurnal = js_hypot(&[a(2), a(3)]);
            t.range_m[i] =
                (2.0 * js_hypot(&[SEMIDIURNAL_SPRING * semi, DIURNAL_SPRING * diurnal])) as f32;
            t.form_factor[i] =
                (DIURNAL_SPRING * diurnal / (SEMIDIURNAL_SPRING * semi).max(1e-4)) as f32;
            let u2 = js_hypot(&[a(4), a(5), a(8), a(9)]);
            let u1 = js_hypot(&[a(6), a(7), a(10), a(11)]);
            t.max_current_ms[i] = (SEMIDIURNAL_SPRING * u2 + DIURNAL_SPRING * u1) as f32;
            let stratification = depth_m(sea_depth[i]) / (u2 * u2 * u2).max(1e-6);
            t.mixing[i] = (2.9 - fmath::log10_64(stratification)).clamp(0.0, 1.0) as f32;
        }
        t
    }
}

/// The ocean state of a model run.
pub struct Ocean {
    pad: Pad,
    tides: Tides,
    /// Deep current, east and south, m/s (`DU`, `DV`); deep water open to the ocean (`OPENM`).
    deep_u: Vec<f32>,
    deep_v: Vec<f32>,
    deep_open: Vec<bool>,
    lakes: Lakes,
    /// Sea cells that touch land, inside the map border (`COASTC`).
    coast: Vec<usize>,
    /// Turn of the drift from the wind direction, per row: cos and sin (`CAO`, `SAO`).
    turn_cos: Vec<f32>,
    turn_sin: Vec<f32>,
    /// Astronomical arguments of the tide now (`TIDE.X`).
    x: [f64; 4],
    /// Sea and lake level from the tide, the lake set-up and seiche, m (`ETA`).
    level: Vec<f32>,
    /// Tidal current plus the longshore current, east and south, m/s (`UT`, `VT`).
    tide_u: Vec<f32>,
    tide_v: Vec<f32>,
    /// Wind drift of the surface water, m/s (`UOS`, `VOS`).
    drift_u: Vec<f32>,
    drift_v: Vec<f32>,
    /// Longshore current, m/s (`LSU`, `LSV`).
    shore_u: Vec<f32>,
    shore_v: Vec<f32>,
    /// Current that moves the sea surface temperature, m/s (`UO`, `VO`), and its step in cells
    /// (`DXO`, `DYO`).
    current_u: Vec<f32>,
    current_v: Vec<f32>,
    step_x: Vec<f32>,
    step_y: Vec<f32>,
    /// Padded work fields: drift before and after the divergence is taken out, the solver
    /// potential and the divergence (`pU0`, `pV0`, `pU`, `pV`, `pP`, `pR`).
    pad_u0: Vec<f32>,
    pad_v0: Vec<f32>,
    pad_u: Vec<f32>,
    pad_v: Vec<f32>,
    pad_potential: Vec<f32>,
    pad_rhs: Vec<f32>,
    ocean_solves: u32,
    /// Wind set-up of the sea, m (`SG`), its right-hand side and the open faces (`SGR`, `SGX`,
    /// `SGY`).
    set_up: Vec<f32>,
    set_up_rhs: Vec<f32>,
    set_up_x: Vec<f32>,
    set_up_y: Vec<f32>,
    surge_solves: u32,
    /// Seasonal factor of the deep current speed (`DK`).
    deep_factor: f64,
}

impl Ocean {
    /// The ocean of `world` on `geo`: open-ocean grid, deep currents, lakes and the tide.
    fn new(
        world: &World,
        geo: &Geometry,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Self, ClimateError> {
        let n = geo.n;
        let cells = n * n;
        let is =
            |s: crate::Surface| -> Vec<bool> { world.surface.iter().map(|&v| v == s).collect() };
        let (ocean, lake, land) = (
            is(crate::Surface::Sea),
            is(crate::Surface::Lake),
            is(crate::Surface::Land),
        );
        let pad = Pad::new(n, geo.radius(PAD_CELLS_AT_200), &ocean, &world.sea_depth);
        let deep = pad.deep_flow(n, &ocean, &world.sea_depth);
        let mut set_up_x = vec![0.0f32; cells];
        let mut set_up_y = vec![0.0f32; cells];
        for i in 0..cells {
            let h = if ocean[i] {
                depth_m(world.sea_depth[i])
            } else {
                0.0
            };
            if i % n < n - 1 && ocean[i] && ocean[i + 1] {
                set_up_x[i] = h.min(depth_m(world.sea_depth[i + 1])) as f32;
            }
            if i + n < cells && ocean[i] && ocean[i + n] {
                set_up_y[i] = h.min(depth_m(world.sea_depth[i + n])) as f32;
            }
        }
        let lakes = Lakes::new(geo, &lake, &land, &world.elevation_m);
        let mut coast = Vec::new();
        for y in 1..n - 1 {
            for x in 1..n - 1 {
                let i = y * n + x;
                if ocean[i] && (!ocean[i - 1] || !ocean[i + 1] || !ocean[i - n] || !ocean[i + n]) {
                    coast.push(i);
                }
            }
        }
        let (mut turn_cos, mut turn_sin) = (vec![0.0f32; n], vec![0.0f32; n]);
        for y in 0..n {
            let a = DRIFT_TURN_DEG * (geo.lat_of(y as f64) / 12.0).clamp(-1.0, 1.0) * RAD;
            turn_cos[y] = fmath::cos64(a) as f32;
            turn_sin[y] = fmath::sin64(a) as f32;
        }
        let depth_padded: Vec<f32> = pad
            .depth
            .iter()
            .map(|&d| if d > 0.0 { depth_m(d) as f32 } else { 0.0 })
            .collect();
        let input = TideInput {
            depth_m: &depth_padded,
            side: pad.side,
            pad: pad.width,
            n,
            cell_m: geo.cell_m,
            lat_north: geo.lat_north,
            lat_south: geo.lat_south,
            coarsen: tide::coarsening(geo.cell_m),
        };
        let (harmonics, run) = tide::solve(&input, cancelled)?;
        let tides = Tides::new(harmonics, run, &ocean, &world.sea_depth);
        let padded = pad.side * pad.side;
        let z = || vec![0.0f32; cells];
        let zp = || vec![0.0f32; padded];
        Ok(Ocean {
            tides,
            deep_u: deep.u,
            deep_v: deep.v,
            deep_open: deep.open,
            lakes,
            coast,
            turn_cos,
            turn_sin,
            x: [0.0; 4],
            level: z(),
            tide_u: z(),
            tide_v: z(),
            drift_u: z(),
            drift_v: z(),
            shore_u: z(),
            shore_v: z(),
            current_u: z(),
            current_v: z(),
            step_x: z(),
            step_y: z(),
            pad_u0: zp(),
            pad_v0: zp(),
            pad_u: zp(),
            pad_v: zp(),
            pad_potential: zp(),
            pad_rhs: zp(),
            ocean_solves: 0,
            set_up: z(),
            set_up_rhs: z(),
            set_up_x,
            set_up_y,
            surge_solves: 0,
            deep_factor: 1.0,
            pad,
        })
    }

    /// The tide of the world.
    pub fn tides(&self) -> &Tides {
        &self.tides
    }

    /// Deep current, towards the east and towards the south (grid rows), m/s, without the
    /// seasonal factor; 0 in shallow water and behind sills.
    pub fn deep_current_ms(&self) -> (&[f32], &[f32]) {
        (&self.deep_u, &self.deep_v)
    }

    /// Seasonal factor of the deep current speed now (1 +- 0.3).
    pub fn deep_factor(&self) -> f64 {
        self.deep_factor
    }

    /// Deep water that the open ocean reaches without a sill.
    pub fn deep_open(&self) -> &[bool] {
        &self.deep_open
    }

    /// Wind drift of the surface water now, towards the east and towards the south, m/s.
    pub fn drift_current_ms(&self) -> (&[f32], &[f32]) {
        (&self.drift_u, &self.drift_v)
    }

    /// Tidal current plus the longshore current now, towards the east and the south, m/s.
    pub fn tidal_current_ms(&self) -> (&[f32], &[f32]) {
        (&self.tide_u, &self.tide_v)
    }

    /// Longshore current now, towards the east and the south, m/s.
    pub fn longshore_current_ms(&self) -> (&[f32], &[f32]) {
        (&self.shore_u, &self.shore_v)
    }

    /// The current that carries the sea surface temperature now (drift plus a part of the
    /// tidal current), towards the east and the south, m/s.
    pub fn surface_current_ms(&self) -> (&[f32], &[f32]) {
        (&self.current_u, &self.current_v)
    }

    /// Water level from the tide (sea) and from wind set-up, seiche and tide (lakes) now, m.
    pub fn tide_level_m(&self) -> &[f32] {
        &self.level
    }

    /// Wind set-up of the sea now, m (without the pressure part; see [`Model::surge_m`]).
    pub fn wind_set_up_m(&self) -> &[f32] {
        &self.set_up
    }

    /// The lakes of the world.
    pub fn lakes(&self) -> &[Lake] {
        &self.lakes.list
    }

    /// Lake depth of each cell, m (an estimate from the shore slope).
    pub fn lake_depth_m(&self) -> &[f32] {
        &self.lakes.depth_m
    }

    /// Sea cells next to land, inside the map border.
    pub fn coast_cells(&self) -> &[usize] {
        &self.coast
    }

    /// Sea level of the tide and the current from the harmonics now, plus the longshore
    /// current (`updateTide`).
    fn update_tide(&mut self, t: u32, ocean: &[bool]) {
        self.x = tide::tide_arguments(t);
        let [x0, x1, x2, x3] = self.x;
        let h = &self.tides.harmonics;
        let at = |k: usize, i: usize| f64::from(h[k][i]);
        for i in (0..ocean.len()).filter(|&i| ocean[i]) {
            self.level[i] = (at(0, i) * x0 + at(1, i) * x1 + at(2, i) * x2 + at(3, i) * x3) as f32;
            self.tide_u[i] = (at(4, i) * x0
                + at(5, i) * x1
                + at(6, i) * x2
                + at(7, i) * x3
                + f64::from(self.shore_u[i])) as f32;
            self.tide_v[i] = (at(8, i) * x0
                + at(9, i) * x1
                + at(10, i) * x2
                + at(11, i) * x3
                + f64::from(self.shore_v[i])) as f32;
        }
    }

    /// Storm surge: the wind set-up from the wind stress (`updateSurge`).
    fn update_surge(&mut self, n: usize, cell_m: f64, wind: (&[f32], &[f32]), ocean: &[bool]) {
        let (u, v) = wind;
        let k = SURGE_STRESS * cell_m;
        let stress = |j: usize| {
            let (uj, vj) = (f64::from(u[j]), f64::from(v[j]));
            (uj * uj + vj * vj).sqrt() * k
        };
        for y in 1..n - 1 {
            for x in 1..n - 1 {
                let i = y * n + x;
                if !ocean[i] {
                    self.set_up_rhs[i] = 0.0;
                    continue;
                }
                let w = stress(i);
                let (tx, ty) = (f64::from(u[i]) * w, f64::from(v[i]) * w);
                let mut r = 0.0;
                if self.set_up_x[i] > 0.0 {
                    r += 0.5 * (tx + f64::from(u[i + 1]) * stress(i + 1));
                }
                if self.set_up_x[i - 1] > 0.0 {
                    r -= 0.5 * (tx + f64::from(u[i - 1]) * stress(i - 1));
                }
                if self.set_up_y[i] > 0.0 {
                    r += 0.5 * (ty + f64::from(v[i + n]) * stress(i + n));
                }
                if self.set_up_y[i - n] > 0.0 {
                    r -= 0.5 * (ty + f64::from(v[i - n]) * stress(i - n));
                }
                self.set_up_rhs[i] = r as f32;
            }
        }
        let sweeps = if self.surge_solves < 1 {
            SURGE_SWEEPS_FIRST
        } else {
            SURGE_SWEEPS
        };
        self.surge_solves += 1;
        sor_solve(
            &mut self.set_up,
            &self.set_up_rhs,
            &self.set_up_x,
            &self.set_up_y,
            n,
            sweeps,
        );
        for i in (0..n * n).filter(|&i| ocean[i]) {
            self.set_up[i] = f64::from(self.set_up[i]).clamp(-SURGE_LIMIT_M, SURGE_LIMIT_M) as f32;
        }
    }
}

impl Model {
    /// A model of `world` placed by `geo`, with the ocean (currents, tides, surge and lakes).
    /// This solves the tide of the world once (some seconds); `cancelled` is asked during it.
    pub fn new_with_ocean(
        world: &World,
        geo: Geometry,
        settings: Settings,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Self, ClimateError> {
        let mut model = Model::new(world, geo, settings)?;
        model.ocean = Some(Box::new(Ocean::new(world, &model.geo, cancelled)?));
        Ok(model)
    }

    /// The ocean of the run, if the model has one.
    pub fn ocean(&self) -> Option<&Ocean> {
        self.ocean.as_deref()
    }

    /// Sea and lake surface temperature now, degC (land cells hold the ground temperature).
    pub fn sea_surface_c(&self) -> &[f32] {
        &self.fields.sst
    }

    /// Storm surge now, m: wind set-up plus 1 cm for each hPa of low pressure (`surgeAt`).
    /// `None` without the ocean; 0 outside the sea.
    pub fn surge_m(&self) -> Option<Vec<f32>> {
        let ocean = self.ocean.as_deref()?;
        let st = &self.statics;
        Some(
            (0..st.ocean.len())
                .map(|i| {
                    if st.ocean[i] {
                        self.surge_at(ocean, i) as f32
                    } else {
                        0.0
                    }
                })
                .collect(),
        )
    }

    /// Storm surge of sea cell `i`, m.
    pub(crate) fn surge_at(&self, ocean: &Ocean, i: usize) -> f64 {
        f64::from(ocean.set_up[i])
            + (MEAN_PRESSURE_HPA - f64::from(self.fields.pressure[i])) * BAROMETER_M_PER_HPA
    }

    /// Tidal mixing of cell `i`, 0-1; 0 without the ocean.
    pub(crate) fn tidal_mixing(&self, i: usize) -> f64 {
        self.ocean
            .as_deref()
            .map_or(0.0, |o| f64::from(o.tides.mixing[i]))
    }

    /// First part of a step: the tide now and the lakes (`updateTide`, `updateLakes`).
    pub(crate) fn ocean_before_step(&mut self) {
        let Some(mut ocean) = self.ocean.take() else {
            return;
        };
        ocean.update_tide(self.t, &self.statics.ocean);
        let f = &self.fields;
        let x = ocean.x;
        ocean.lakes.step(
            self.geo.n,
            self.geo.cell_m,
            (&f.u, &f.v),
            &f.ice,
            &x,
            &mut ocean.level,
        );
        self.ocean = Some(ocean);
    }

    /// After the wind, every third step: currents, surge and the transport of the sea
    /// surface temperature (`updateOcean`, `advSST`).
    pub(crate) fn ocean_after_wind(&mut self, day: f64) {
        if !self.t.is_multiple_of(OCEAN_EVERY) {
            return;
        }
        let Some(mut ocean) = self.ocean.take() else {
            return;
        };
        self.update_currents(&mut ocean, day);
        self.move_sea_surface(&ocean);
        self.ocean = Some(ocean);
    }

    /// The wind drift, free of divergence, the longshore current and the surge.
    fn update_currents(&self, o: &mut Ocean, day: f64) {
        let n = self.geo.n;
        let (f, st, rows) = (&self.fields, &self.statics, &self.rows);
        let side = o.pad.side;
        for p in 0..side * side {
            if o.pad.room[p] <= 0.0 {
                o.pad_u0[p] = 0.0;
                o.pad_v0[p] = 0.0;
                continue;
            }
            let j = o.pad.map_cell[p];
            let y = j / n;
            let (ca, sa) = (f64::from(o.turn_cos[y]), f64::from(o.turn_sin[y]));
            let wu = f64::from(f.u[j]) + DRIFT_PREVAILING * f64::from(rows.prevailing_u[y]);
            let wv = f64::from(f.v[j]) + DRIFT_PREVAILING * f64::from(rows.prevailing_v[y]);
            o.pad_u0[p] = (DRIFT_PER_WIND * (wu * ca - wv * sa)) as f32;
            o.pad_v0[p] = (DRIFT_PER_WIND * (wu * sa + wv * ca)) as f32;
        }
        divergence(
            &o.pad_u0,
            &o.pad_v0,
            &o.pad.face_x,
            &o.pad.face_y,
            &mut o.pad_rhs,
            side,
        );
        let sweeps = if o.ocean_solves < 1 {
            OCEAN_SWEEPS_FIRST
        } else {
            OCEAN_SWEEPS
        };
        o.ocean_solves += 1;
        pad::sor(
            &mut o.pad_potential,
            &o.pad_rhs,
            &o.pad.face_x,
            &o.pad.face_y,
            side,
            sweeps,
        );
        let w = o.pad.width;
        pad::remove_divergence(
            (&o.pad_u0, &o.pad_v0),
            &o.pad_potential,
            (&o.pad.face_x, &o.pad.face_y),
            (&mut o.pad_u, &mut o.pad_v),
            side,
            w..w + n,
        );
        let cell_steps = STEP_S / self.geo.cell_m * SST_TRANSPORT_STEPS;
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                if !st.ocean[i] {
                    o.current_u[i] = 0.0;
                    o.current_v[i] = 0.0;
                    o.step_x[i] = 0.0;
                    o.step_y[i] = 0.0;
                    continue;
                }
                let p = o.pad.index(x, y);
                let follow = |old: f32, new: f32| {
                    (f64::from(old) * DRIFT_KEEP + f64::from(new) * DRIFT_NEW) as f32
                };
                o.drift_u[i] = follow(o.drift_u[i], o.pad_u[p]);
                o.drift_v[i] = follow(o.drift_v[i], o.pad_v[p]);
                // longshore current where the drift runs along the coast
                let (cx, cy) = (f64::from(st.coast_x[i]), f64::from(st.coast_y[i]));
                let cn = js_hypot(&[cx, cy]);
                o.shore_u[i] = 0.0;
                o.shore_v[i] = 0.0;
                if cn > 0.04 {
                    let (ax, ay) = (-cy / cn, cx / cn);
                    let along = (f64::from(o.drift_u[i]) * ax + f64::from(o.drift_v[i]) * ay)
                        * 1.8
                        * (cn * 6.0).min(1.0);
                    o.shore_u[i] = (along * ax) as f32;
                    o.shore_v[i] = (along * ay) as f32;
                }
                o.current_u[i] =
                    (f64::from(o.drift_u[i]) + f64::from(o.tide_u[i]) * SST_TIDAL_PART) as f32;
                o.current_v[i] =
                    (f64::from(o.drift_v[i]) + f64::from(o.tide_v[i]) * SST_TIDAL_PART) as f32;
                o.step_x[i] = (f64::from(o.current_u[i]) * cell_steps) as f32;
                o.step_y[i] = (f64::from(o.current_v[i]) * cell_steps) as f32;
            }
        }
        let shift = if self.geo.southern() { 182.5 } else { 0.0 };
        o.deep_factor = 1.0 + 0.3 * fmath::cos64(2.0 * PI * (day - 40.0 + shift) / 365.0);
        o.update_surge(n, self.geo.cell_m, (&f.u, &f.v), &st.ocean);
    }

    /// The current carries the sea surface temperature: each sea cell mixes half and half with
    /// the sea cell its water came from (`advSST`).
    fn move_sea_surface(&mut self, o: &Ocean) {
        let n = self.geo.n;
        let st = &self.statics;
        let sst = &mut self.fields.sst;
        let old = sst.clone();
        for y in 0..n {
            for x in 0..n {
                let i = y * n + x;
                if !st.ocean[i] {
                    continue;
                }
                let sx = js_round(x as f64 - f64::from(o.step_x[i]));
                let sy = js_round(y as f64 - f64::from(o.step_y[i]));
                let last = (n - 1) as f64;
                if sx < 0.0 || sy < 0.0 || sx > last || sy > last {
                    continue;
                }
                let j = sy as usize * n + sx as usize;
                if st.ocean[j] {
                    sst[i] = (f64::from(old[i]) * 0.5 + f64::from(old[j]) * 0.5) as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hypot_is_the_v8_hypot() {
        assert_eq!(js_hypot(&[3.0, 4.0]), 5.0);
        assert_eq!(js_hypot(&[0.0, 0.0, 0.0]), 0.0);
        assert_eq!(js_hypot(&[-2.0, 0.0]), 2.0);
        let v = js_hypot(&[1.0, 2.0, 2.0, 4.0]);
        assert_eq!(v, 5.0);
    }

    #[test]
    fn depth_index_to_metres() {
        assert_eq!(depth_m(0.0), 15.0);
        assert_eq!(depth_m(1.0), 3000.0);
    }

    #[test]
    fn ring_scales_with_the_grid() {
        let g200 = Geometry::new(200, 1560.0, 42.0).unwrap();
        let g100 = Geometry::new(100, 1560.0, 42.0).unwrap();
        assert_eq!(g200.radius(PAD_CELLS_AT_200), 40);
        assert_eq!(g100.radius(PAD_CELLS_AT_200), 20);
    }
}
