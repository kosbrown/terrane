//! Shallow ice approximation (SIA) on a regular grid: the glacier kernel of Ice Flow and Ice
//! Carve (plan 3.14; Hutter 1983, Mahaffy 1976).
//!
//! - Ice thickness `H` on the cells of a `w x h` grid of cell size `dx` (metres), bed `b`,
//!   surface `s = b + H`. Time in years.
//! - Glen's flow law with `n = 3` and a sliding term: the ice flux is `q = -D grad s` with
//!   `D = k H^5 |grad s|^2`, `k = 2 A (rho g)^3 (1/5 + f/4)`. `1/5` is the depth average of
//!   the deformation speed; the sliding speed is `f` times the surface deformation speed
//!   `2 A (rho g)^3 H^4 |grad s|^3 / 4` (`f` = [`SiaCfg::sliding`]).
//! - Mahaffy's staggered scheme: `D` on the cell corners from the four cells around them,
//!   edge fluxes from the two corners of an edge, explicit steps. Two step modes:
//!   - [`Steps::Global`] (time-accurate, used for the Halfar test): one step for all cells,
//!     `dt = CFL dx^2 / max D`, at most [`SiaCfg::dt_max`]; when that would need more than
//!     `max_steps` steps, `dt` stays at `years / max_steps` and `D` is capped at
//!     `CFL dx^2 / dt` (the run reports the capped steps). Every edge flux moves the same
//!     amount out of one cell and into the other, so the ice volume changes only by the mass
//!     balance and at the outer ring.
//!   - [`Steps::Local`] (the nodes): every cell takes the longest stable step of its own,
//!     `min(dt_max, CFL dx^2 / D around the cell)`, for both its flux and its mass balance.
//!     Thin ice and the margins move at the real pace; thick, fast ice settles more slowly
//!     than in real time but reaches the same balance (`b = div q`), and no step is ever
//!     too long. The ice volume is not kept exactly while the ice is changing.
//! - A cell never gives more ice than it holds (its outgoing fluxes are scaled down), so
//!   `H >= 0`.
//! - Mass balance `clamp(gradient (s - ela), -max_ablation, max_accumulation)` metres of ice
//!   per year, the positive part scaled by an optional accumulation map.
//!
//! The loops are banded with [`crate::common::bands_mut`]; every value depends only on the
//! previous step, so the result is the same for every thread count.

use crate::common::bands_mut;
use terrane_core::error::NodeError;
use terrane_core::ops::{fmath, par};

/// Density of ice (kg m^-3).
pub const RHO_ICE: f64 = 917.0;
/// Gravity (m s^-2).
pub const G: f64 = 9.81;
/// Seconds per year.
pub const YEAR_S: f64 = 31_556_926.0;
/// Rate factor of temperate ice, 2.4e-24 Pa^-3 s^-1 (Cuffey and Paterson 2010), per year.
pub const A_TEMPERATE: f64 = 2.4e-24 * YEAR_S;
/// Explicit step bound: `dt <= CFL dx^2 / max D` (the 2D limit is 0.25).
pub const CFL: f64 = 0.2;
/// Longest step (years) of the local step mode of the nodes.
pub const DT_LOCAL: f64 = 0.25;

/// Grid of the solver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    /// Cell size in metres.
    pub dx: f64,
}

impl Grid {
    pub fn len(&self) -> usize {
        self.w * self.h
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Settings of a run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SiaCfg {
    /// Rate factor A in Pa^-3 per year.
    pub a: f64,
    /// `rho g` in Pa per metre.
    pub rho_g: f64,
    /// Sliding speed as a share of the surface deformation speed.
    pub sliding: f64,
    /// Simulated years.
    pub years: f64,
    /// How the steps are taken.
    pub steps: Steps,
    /// Longest step in years.
    pub dt_max: f64,
}

/// Step mode of the solver (see the module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steps {
    /// One time-accurate step for all cells, at most this many steps.
    Global { max_steps: u32 },
    /// The longest stable step per cell.
    Local,
}

impl SiaCfg {
    /// Temperate ice with a softness factor, local steps of at most [`DT_LOCAL`] years.
    pub fn temperate(softness: f64, sliding: f64, years: f64) -> Self {
        Self {
            a: A_TEMPERATE * softness,
            rho_g: RHO_ICE * G,
            sliding,
            years,
            steps: Steps::Local,
            dt_max: DT_LOCAL,
        }
    }

    /// `2 A (rho g)^3`.
    fn c0(&self) -> f64 {
        2.0 * self.a * self.rho_g * self.rho_g * self.rho_g
    }

    /// `k` of `D = k H^5 |grad s|^2`.
    pub fn k(&self) -> f64 {
        self.c0() * (0.2 + 0.25 * self.sliding.max(0.0))
    }

    /// Surface deformation speed factor: `u_def = c H^4 |grad s|^3`.
    pub fn c_def(&self) -> f64 {
        0.25 * self.c0()
    }
}

/// Surface mass balance (metres of ice per year).
#[derive(Clone, Copy, Debug)]
pub struct Balance<'a> {
    /// Equilibrium line altitude (m).
    pub ela: f64,
    /// Balance gradient (per year).
    pub gradient: f64,
    pub max_accumulation: f64,
    pub max_ablation: f64,
    /// Scale of the positive balance per cell (0..1), or 1 everywhere.
    pub accumulation: Option<&'a [f32]>,
}

impl Balance<'_> {
    /// The balance at cell `i` with surface `s`.
    #[inline]
    pub fn at(&self, i: usize, s: f64) -> f64 {
        let b = (self.gradient * (s - self.ela)).clamp(-self.max_ablation, self.max_accumulation);
        if b > 0.0 {
            b * self
                .accumulation
                .map_or(1.0, |a| a[i].clamp(0.0, 1.0) as f64)
        } else {
            b
        }
    }
}

/// What a run did.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    pub steps: u32,
    /// Steps where `D` was capped (global mode).
    pub capped_steps: u32,
    /// Years simulated.
    pub years: f64,
    /// `D` cap of the last step (m^2 per year); `f64::INFINITY` when not capped.
    pub d_cap: f64,
    /// Ice (m^3) that left the grid at the outer ring.
    pub lost_m3: f64,
    /// Net mass balance added (m^3).
    pub balance_m3: f64,
}

/// `D` on the corners: `(w - 1) x (h - 1)` values, corner `(i, j)` between cells `(i, j)`,
/// `(i + 1, j)`, `(i, j + 1)`, `(i + 1, j + 1)`. Returns the largest value.
fn corners(g: Grid, bed: &[f64], ice: &[f64], k: f64, d: &mut [f64]) -> f64 {
    let (w, h) = (g.w, g.h);
    if w < 2 || h < 2 {
        return 0.0;
    }
    let cw = w - 1;
    let inv = 1.0 / (2.0 * g.dx);
    let maxes = bands_mut(d, cw, |rows, band| {
        let mut m = 0.0f64;
        for (r, j) in rows.enumerate() {
            for i in 0..cw {
                let a = j * w + i;
                let (b, c, e) = (a + 1, a + w, a + w + 1);
                let (ha, hb, hc, he) = (ice[a], ice[b], ice[c], ice[e]);
                let hm = 0.25 * (ha + hb + hc + he);
                let v = if hm > 0.0 {
                    let (sa, sb, sc, se) = (bed[a] + ha, bed[b] + hb, bed[c] + hc, bed[e] + he);
                    let sx = (sb + se - sa - sc) * inv;
                    let sy = (sc + se - sa - sb) * inv;
                    let h2 = hm * hm;
                    k * h2 * h2 * hm * (sx * sx + sy * sy)
                } else {
                    0.0
                };
                band[r * cw + i] = v;
                if v > m {
                    m = v;
                }
            }
        }
        m
    });
    maxes.into_iter().fold(0.0, f64::max)
}

/// Edge flux rates (metres of ice thickness per year): per cell `[east, north]`, the flux
/// from the cell to its east and north neighbour (0 on the last column and row). `cap`
/// bounds `D`.
fn fluxes(g: Grid, bed: &[f64], ice: &[f64], d: &[f64], cap: f64, out: &mut [f64]) {
    let (w, h) = (g.w, g.h);
    let cw = w - 1;
    let f = 1.0 / (g.dx * g.dx);
    let dc = |x: usize, y: usize| d[y * cw + x].min(cap);
    bands_mut(out, 2 * w, |rows, band| {
        for (r, j) in rows.enumerate() {
            for i in 0..w {
                let c = j * w + i;
                let s0 = bed[c] + ice[c];
                let east = if i + 1 < w {
                    let de = match (j > 0, j + 1 < h) {
                        (true, true) => 0.5 * (dc(i, j - 1) + dc(i, j)),
                        (true, false) => dc(i, j - 1),
                        (false, true) => dc(i, j),
                        (false, false) => 0.0,
                    };
                    -de * (bed[c + 1] + ice[c + 1] - s0) * f
                } else {
                    0.0
                };
                let north = if j + 1 < h {
                    let de = match (i > 0, i + 1 < w) {
                        (true, true) => 0.5 * (dc(i - 1, j) + dc(i, j)),
                        (true, false) => dc(i - 1, j),
                        (false, true) => dc(i, j),
                        (false, false) => 0.0,
                    };
                    -de * (bed[c + w] + ice[c + w] - s0) * f
                } else {
                    0.0
                };
                band[2 * (r * w + i)] = east;
                band[2 * (r * w + i) + 1] = north;
            }
        }
    });
}

/// The four flux rates out of cell `(i, j)` (east, west, north, south; negative = in).
#[inline]
fn cell_fluxes(fl: &[f64], w: usize, i: usize, j: usize) -> [f64; 4] {
    let c = j * w + i;
    [
        fl[2 * c],
        if i > 0 { -fl[2 * (c - 1)] } else { 0.0 },
        fl[2 * c + 1],
        if j > 0 { -fl[2 * (c - w) + 1] } else { 0.0 },
    ]
}

/// Local steps: `min(dt, CFL dx^2 / D)` with the largest `D` of the corners of each cell.
fn local_steps(g: Grid, d: &[f64], dt: f64, out: &mut [f64]) {
    let (w, h) = (g.w, g.h);
    let cw = w - 1;
    let lim = CFL * g.dx * g.dx;
    bands_mut(out, w, |rows, band| {
        for (r, j) in rows.enumerate() {
            for i in 0..w {
                let mut m = 0.0f64;
                for (x, y) in [
                    (i.wrapping_sub(1), j.wrapping_sub(1)),
                    (i, j.wrapping_sub(1)),
                    (i.wrapping_sub(1), j),
                    (i, j),
                ] {
                    if x < cw && y < h - 1 {
                        m = m.max(d[y * cw + x]);
                    }
                }
                band[r * w + i] = if m > 0.0 { dt.min(lim / m) } else { dt };
            }
        }
    });
}

/// Runs the solver for `cfg.years` from thickness `ice` (updated in place, metres).
/// `check(t)` gets the share of the time done and is called once per step (cancel).
pub fn run(
    g: Grid,
    bed: &[f64],
    ice: &mut [f64],
    cfg: &SiaCfg,
    bal: Option<&Balance>,
    mut check: impl FnMut(f64) -> Result<(), NodeError>,
) -> Result<Run, NodeError> {
    let n = g.len();
    if bed.len() != n
        || ice.len() != n
        || bal
            .and_then(|b| b.accumulation)
            .is_some_and(|a| a.len() != n)
    {
        return Err(NodeError::Contract("sia::run: sizes differ".into()));
    }
    let mut out = Run {
        d_cap: f64::INFINITY,
        ..Run::default()
    };
    if g.w < 3 || g.h < 3 || cfg.years.is_nan() || cfg.years <= 0.0 {
        return Ok(out);
    }
    let k = cfg.k();
    let dx2 = g.dx * g.dx;
    let mut sc = Scratch::new(g);
    let mut t = 0.0f64;
    while t < cfg.years * (1.0 - YEARS_EPS) {
        check(t / cfg.years)?;
        let dmax = corners(g, bed, ice, k, &mut sc.d);
        let (dt, cap) = choose_time_step(g, cfg, dmax, cfg.years - t, &mut sc, &mut out);
        fluxes(g, bed, ice, &sc.d, cap, &mut sc.fl);
        outflow_limit(g, ice, &mut sc);
        for (l, a) in update_thickness(g, bed, ice, bal, &mut sc) {
            out.lost_m3 += l * dx2;
            out.balance_m3 += a * dx2;
        }
        ice.copy_from_slice(&sc.next);
        t += dt;
        out.steps += 1;
        out.d_cap = cap;
    }
    out.years = t;
    check(1.0)?;
    Ok(out)
}

/// The run stops when it is this close to `years` (relative), so rounding does not add a
/// step.
const YEARS_EPS: f64 = 1e-12;
/// Shortest longest-step setting, years (guards a zero `dt_max`).
const MIN_DT_MAX: f64 = 1e-9;

/// The work arrays of [`run`], kept from step to step.
struct Scratch {
    /// Diffusivity at the cell corners.
    d: Vec<f64>,
    /// Edge fluxes, `[east, north]` per cell.
    fl: Vec<f64>,
    /// Time step per cell.
    dts: Vec<f64>,
    /// Share of its outgoing flux each cell can give.
    factor: Vec<f64>,
    /// The new thickness.
    next: Vec<f64>,
}

impl Scratch {
    fn new(g: Grid) -> Self {
        let n = g.len();
        Scratch {
            d: vec![0.0; (g.w - 1) * (g.h - 1)],
            fl: vec![0.0; 2 * n],
            dts: vec![0.0; n],
            factor: vec![1.0; n],
            next: vec![0.0; n],
        }
    }
}

/// The step `dt` and the cap on `D` (infinite when there is none), with `left` years to go;
/// fills the per-cell steps. Global mode keeps the CFL bound but never goes below
/// `years / max_steps`: then it caps `D` instead and counts a capped step.
fn choose_time_step(
    g: Grid,
    cfg: &SiaCfg,
    dmax: f64,
    left: f64,
    sc: &mut Scratch,
    out: &mut Run,
) -> (f64, f64) {
    let dx2 = g.dx * g.dx;
    let dt_max = cfg.dt_max.max(MIN_DT_MAX);
    match cfg.steps {
        Steps::Global { max_steps } => {
            let floor = cfg.years / max_steps.max(1) as f64;
            let mut cap = f64::INFINITY;
            let mut dt = if dmax > 0.0 {
                CFL * dx2 / dmax
            } else {
                f64::INFINITY
            };
            dt = dt.min(dt_max).min(left);
            if dt < floor && dt < left {
                dt = floor.min(left);
                cap = CFL * dx2 / dt;
                out.capped_steps += 1;
            }
            sc.dts.fill(dt);
            (dt, cap)
        }
        Steps::Local => {
            let dt = dt_max.min(left);
            local_steps(g, &sc.d, dt, &mut sc.dts);
            (dt, f64::INFINITY)
        }
    }
}

/// The share of its outgoing flux each cell can give in its step: at most its ice.
fn outflow_limit(g: Grid, ice: &[f64], sc: &mut Scratch) {
    let w = g.w;
    let (fl, dts) = (&sc.fl, &sc.dts);
    bands_mut(&mut sc.factor, w, |rows, band| {
        for (r, j) in rows.enumerate() {
            for i in 0..w {
                let q = cell_fluxes(fl, w, i, j);
                let c = j * w + i;
                let outflow =
                    dts[c] * (q[0].max(0.0) + q[1].max(0.0) + q[2].max(0.0) + q[3].max(0.0));
                let hi = ice[c];
                band[r * w + i] = if outflow > hi && outflow > 0.0 {
                    hi / outflow
                } else {
                    1.0
                };
            }
        }
    });
}

/// The new thickness into `sc.next`: the limited fluxes plus the balance; the ice on the
/// border leaves the grid. Returns `(lost, added)` thickness sums per row band, in band order.
fn update_thickness(
    g: Grid,
    bed: &[f64],
    ice: &[f64],
    bal: Option<&Balance>,
    sc: &mut Scratch,
) -> Vec<(f64, f64)> {
    let (w, h) = (g.w, g.h);
    let (fl, fac, dts) = (&sc.fl, &sc.factor, &sc.dts);
    bands_mut(&mut sc.next, w, |rows, band| {
        let (mut lost, mut added) = (0.0f64, 0.0f64);
        for (r, j) in rows.enumerate() {
            for i in 0..w {
                let c = j * w + i;
                let rate = limited_rate(fl, fac, w, i, j);
                let hi = ice[c];
                let dtc = dts[c];
                let net = dtc * rate;
                let b = bal.map_or(0.0, |b| b.at(c, bed[c] + hi));
                let mut v = (hi + net + dtc * b).max(0.0);
                added += v - (hi + net);
                if i == 0 || j == 0 || i + 1 == w || j + 1 == h {
                    lost += v;
                    v = 0.0;
                }
                band[r * w + i] = v;
            }
        }
        (lost, added)
    })
}

/// The net rate of thickness change of cell `(i, j)` from its four fluxes, each scaled by
/// the outflow limit of the cell it leaves.
#[inline]
fn limited_rate(fl: &[f64], fac: &[f64], w: usize, i: usize, j: usize) -> f64 {
    let c = j * w + i;
    let q = cell_fluxes(fl, w, i, j);
    let nb = [c + 1, c.wrapping_sub(1), c + w, c.wrapping_sub(w)];
    let mut rate = 0.0f64;
    for (v, &o) in q.iter().zip(&nb) {
        if *v > 0.0 {
            rate -= v * fac[c];
        } else if *v < 0.0 {
            rate -= v * fac[o];
        }
    }
    rate
}

/// Surface velocity (east, north; m per year) and sliding speed (m per year) at the cell
/// centres from central differences of the surface; `d_cap` scales them like the capped flux.
pub fn velocity(
    g: Grid,
    bed: &[f64],
    ice: &[f64],
    cfg: &SiaCfg,
    d_cap: f64,
) -> (Vec<[f32; 2]>, Vec<f32>) {
    let (w, h) = (g.w, g.h);
    let n = g.len();
    if bed.len() != n || ice.len() != n || n == 0 {
        return (vec![[0.0; 2]; n], vec![0.0; n]);
    }
    let (k, cd, fs) = (cfg.k(), cfg.c_def(), cfg.sliding.max(0.0));
    let parts = par::map_chunks(h, par::BAND_ROWS as usize, |rows| {
        let mut v = Vec::with_capacity(rows.len() * w);
        let mut sl = Vec::with_capacity(rows.len() * w);
        let s = |x: usize, y: usize| bed[y * w + x] + ice[y * w + x];
        for j in rows {
            for i in 0..w {
                let hi = ice[j * w + i];
                if hi <= 0.0 {
                    v.push([0.0f32; 2]);
                    sl.push(0.0f32);
                    continue;
                }
                let (x0, x1) = (i.saturating_sub(1), (i + 1).min(w - 1));
                let (y0, y1) = (j.saturating_sub(1), (j + 1).min(h - 1));
                let sx = (s(x1, j) - s(x0, j)) / ((x1 - x0).max(1) as f64 * g.dx);
                let sy = (s(i, y1) - s(i, y0)) / ((y1 - y0).max(1) as f64 * g.dx);
                let g2 = sx * sx + sy * sy;
                let h4 = hi * hi * hi * hi;
                let dcell = k * h4 * hi * g2;
                let scale = if dcell > d_cap { d_cap / dcell } else { 1.0 };
                // u = -c H^4 |grad s|^2 grad s
                let u = cd * h4 * g2 * scale * (1.0 + fs);
                v.push([(-u * sx) as f32, (-u * sy) as f32]);
                sl.push((fs * cd * h4 * g2 * g2.sqrt() * scale) as f32);
            }
        }
        (v, sl)
    });
    let mut vel = Vec::with_capacity(n);
    let mut sli = Vec::with_capacity(n);
    for (v, s) in parts {
        vel.extend(v);
        sli.extend(s);
    }
    (vel, sli)
}

/// Largest extensional strain rate (per year) and the doubled-angle direction
/// `(cos 2a, sin 2a)` of its axis `a` (counter-clockwise from east), per cell, from central
/// differences of the velocity.
pub fn strain(g: Grid, vel: &[[f32; 2]]) -> (Vec<f32>, Vec<[f32; 2]>) {
    let (w, h) = (g.w, g.h);
    let n = g.len();
    if vel.len() != n || n == 0 {
        return (vec![0.0; n], vec![[1.0, 0.0]; n]);
    }
    let parts = par::map_chunks(h, par::BAND_ROWS as usize, |rows| {
        let mut e = Vec::with_capacity(rows.len() * w);
        let mut dir = Vec::with_capacity(rows.len() * w);
        for j in rows {
            for i in 0..w {
                let (x0, x1) = (i.saturating_sub(1), (i + 1).min(w - 1));
                let (y0, y1) = (j.saturating_sub(1), (j + 1).min(h - 1));
                let lx = (x1 - x0).max(1) as f64 * g.dx;
                let ly = (y1 - y0).max(1) as f64 * g.dx;
                let du = |a: usize, b: usize, c: usize| vel[b * w + a][c] as f64;
                let uxx = (du(x1, j, 0) - du(x0, j, 0)) / lx;
                let uxy = (du(i, y1, 0) - du(i, y0, 0)) / ly;
                let vyx = (du(x1, j, 1) - du(x0, j, 1)) / lx;
                let vyy = (du(i, y1, 1) - du(i, y0, 1)) / ly;
                let exy = 0.5 * (uxy + vyx);
                let m = 0.5 * (uxx + vyy);
                let r = fmath::hypot64(0.5 * (uxx - vyy), exy);
                e.push((m + r) as f32);
                let (c2, s2) = if r > 0.0 {
                    (0.5 * (uxx - vyy) / r, exy / r)
                } else {
                    (1.0, 0.0)
                };
                dir.push([c2 as f32, s2 as f32]);
            }
        }
        (e, dir)
    });
    let mut e1 = Vec::with_capacity(n);
    let mut dirs = Vec::with_capacity(n);
    for (e, d) in parts {
        e1.extend(e);
        dirs.extend(d);
    }
    (e1, dirs)
}

/// Halfar's (1981) similarity solution of the SIA for `n = 3` on a flat bed with no mass
/// balance: thickness at radius `r` and time `t`, for a dome that has height `h0` and radius
/// `r0` at `t0 = (7/4)^3 r0^4 / (18 gamma h0^7)`, `gamma = 2 A (rho g)^3 / 5`.
pub fn halfar(r: f64, t: f64, h0: f64, r0: f64, gamma: f64) -> f64 {
    let t0 = halfar_t0(h0, r0, gamma);
    let q = t0 / t;
    let a = fmath::powf64(q, 1.0 / 9.0);
    let b = fmath::powf64(q, 1.0 / 18.0);
    let x = b * r / r0;
    if x >= 1.0 {
        return 0.0;
    }
    h0 * a * fmath::powf64(1.0 - fmath::powf64(x, 4.0 / 3.0), 3.0 / 7.0)
}

/// `t0` of [`halfar`].
pub fn halfar_t0(h0: f64, r0: f64, gamma: f64) -> f64 {
    let c = 7.0f64 / 4.0;
    c * c * c * fmath::powi64(r0, 4) / (18.0 * gamma * fmath::powi64(h0, 7))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bueler et al. (2005) test B: A = 1e-16 Pa^-3 a^-1, rho = 910, H0 = 3600 m,
    /// R0 = 750 km.
    fn test_b() -> (SiaCfg, f64, f64, f64) {
        let cfg = SiaCfg {
            a: 1e-16,
            rho_g: 910.0 * 9.81,
            sliding: 0.0,
            years: 0.0,
            steps: Steps::Global {
                max_steps: u32::MAX,
            },
            dt_max: 100.0,
        };
        let gamma = 0.4 * cfg.a * fmath::powi64(cfg.rho_g, 3);
        (cfg, 3600.0, 750_000.0, gamma)
    }

    #[test]
    fn halfar_t0_of_test_b() {
        let (_, h0, r0, gamma) = test_b();
        let t0 = halfar_t0(h0, r0, gamma);
        assert!((t0 - 422.45).abs() < 0.5, "{t0}");
        assert!((halfar(0.0, t0, h0, r0, gamma) - h0).abs() < 1e-9);
        assert_eq!(halfar(r0 * 1.01, t0, h0, r0, gamma), 0.0);
    }

    /// The Halfar dome after 10000 years: thickness within 5 % (plan 3.14), volume kept.
    #[test]
    fn halfar_dome_within_five_percent() {
        let (base, h0, r0, gamma) = test_b();
        let n = 61usize;
        let dx = 40_000.0;
        let g = Grid { w: n, h: n, dx };
        let c = (n as f64 - 1.0) * 0.5;
        let rad = |i: usize| {
            let (x, y) = ((i % n) as f64 - c, (i / n) as f64 - c);
            (x * x + y * y).sqrt() * dx
        };
        let t0 = halfar_t0(h0, r0, gamma);
        let bed = vec![0.0; n * n];
        let mut ice: Vec<f64> = (0..n * n)
            .map(|i| halfar(rad(i), t0, h0, r0, gamma))
            .collect();
        let v0: f64 = ice.iter().sum();
        let years = 10_000.0;
        let cfg = SiaCfg { years, ..base };
        let run = run(g, &bed, &mut ice, &cfg, None, |_| Ok(())).unwrap();
        assert_eq!(run.capped_steps, 0);
        let v1: f64 = ice.iter().sum();
        assert!((v1 - v0).abs() / v0 < 1e-9, "volume {v0} -> {v1}");
        let t = t0 + years;
        let centre = (n / 2) * n + n / 2;
        let ex_c = halfar(0.0, t, h0, r0, gamma);
        let err_c = (ice[centre] - ex_c).abs() / ex_c;
        let mut sum = 0.0;
        let mut cnt = 0;
        for (i, v) in ice.iter().enumerate() {
            let e = halfar(rad(i), t, h0, r0, gamma);
            if e > 0.0 && rad(i) < 0.9 * r0 {
                sum += (v - e).abs();
                cnt += 1;
            }
        }
        let mean = sum / cnt as f64 / ex_c;
        println!(
            "Halfar: steps {}, centre {:.1} m vs {ex_c:.1} m ({:.2} %), mean |error| {:.2} % of the centre",
            run.steps,
            ice[centre],
            100.0 * err_c,
            100.0 * mean
        );
        assert!(err_c < 0.05 && mean < 0.05);
    }

    #[test]
    fn mass_balance_builds_ice_and_keeps_it_positive() {
        let n = 40usize;
        let g = Grid {
            w: n,
            h: n,
            dx: 100.0,
        };
        // a cone: high in the middle
        let bed: Vec<f64> = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as f64 - 19.5, (i / n) as f64 - 19.5);
                3000.0 - 40.0 * (x * x + y * y).sqrt()
            })
            .collect();
        let mut ice = vec![0.0; n * n];
        let cfg = SiaCfg {
            steps: Steps::Global { max_steps: 20_000 },
            ..SiaCfg::temperate(1.0, 0.5, 200.0)
        };
        let bal = Balance {
            ela: 2600.0,
            gradient: 0.007,
            max_accumulation: 2.0,
            max_ablation: 10.0,
            accumulation: None,
        };
        let r = run(g, &bed, &mut ice, &cfg, Some(&bal), |_| Ok(())).unwrap();
        assert!(ice.iter().all(|v| *v >= 0.0 && v.is_finite()));
        let top = ice[20 * n + 20];
        assert!(top > 20.0, "{top}");
        // ice flows below the equilibrium line
        let below = (0..n * n)
            .filter(|i| bed[*i] < 2600.0 && ice[*i] > 1.0)
            .count();
        assert!(below > 0);
        // accounting: volume = balance added - lost
        let v: f64 = ice.iter().sum::<f64>() * 1e4;
        assert!(
            (v - (r.balance_m3 - r.lost_m3)).abs() <= 1e-6 * v.max(1.0),
            "{v} {r:?}"
        );
        let (vel, sl) = velocity(g, &bed, &ice, &cfg, r.d_cap);
        assert!(vel.iter().all(|u| u[0].is_finite() && u[1].is_finite()));
        assert!(sl.iter().all(|s| *s >= 0.0));
        let (e1, dir) = strain(g, &vel);
        assert_eq!(e1.len(), n * n);
        assert!(
            dir.iter()
                .all(|d| (d[0] * d[0] + d[1] * d[1] - 1.0).abs() < 1e-3)
        );
    }

    #[test]
    fn step_cap_bounds_the_steps() {
        let n = 30usize;
        let g = Grid {
            w: n,
            h: n,
            dx: 50.0,
        };
        let bed = vec![0.0; n * n];
        let mut ice: Vec<f64> = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as f64 - 14.5, (i / n) as f64 - 14.5);
                (500.0 - 60.0 * (x * x + y * y).sqrt()).max(0.0)
            })
            .collect();
        let v0: f64 = ice.iter().sum();
        let cfg = SiaCfg {
            steps: Steps::Global { max_steps: 50 },
            dt_max: 1.0,
            ..SiaCfg::temperate(1.0, 0.0, 100.0)
        };
        let r = run(g, &bed, &mut ice, &cfg, None, |_| Ok(())).unwrap();
        assert!(r.steps <= 51 && r.capped_steps > 0, "{r:?}");
        assert!(ice.iter().all(|v| *v >= 0.0 && v.is_finite()));
        let v1: f64 = ice.iter().sum();
        assert!((v1 - v0).abs() / v0 < 1e-9);
    }

    #[test]
    fn cancel_and_bad_sizes() {
        let g = Grid {
            w: 4,
            h: 4,
            dx: 1.0,
        };
        let mut ice = vec![0.0; 16];
        let cfg = SiaCfg::temperate(1.0, 0.0, 10.0);
        assert!(run(g, &[0.0; 15], &mut ice, &cfg, None, |_| Ok(())).is_err());
        let r = run(g, &[0.0; 16], &mut ice, &cfg, None, |_| {
            Err(NodeError::Cancelled)
        });
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }
}
