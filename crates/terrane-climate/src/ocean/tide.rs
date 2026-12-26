//! The tide solver (Tempestarium `tideSolve`, `finishTide`, `tideX`).
//!
//! The tide is a very long wave. The solver integrates the Laplace tidal equations: the linear
//! shallow-water equations on a rotating Earth with quadratic bottom friction,
//!
//! ```text
//! d(eta)/dt = -div(H u)        du/dt = -f k x u - g grad(eta - 0.69 eta_eq) - Cd |u| u / H
//! ```
//!
//! on the sea floor and coasts of the map (Laplace 1775; the linear tidal equations as in
//! Hendershott, "The ocean tides", in The Sea vol. 6, 1977). `eta` is the sea level, `u` the
//! current (mean over the depth), `H` the depth, `f` the Coriolis parameter and `eta_eq` the
//! equilibrium tide. The factor 0.69 is the yielding of the solid Earth (1 + k2 - h2). The
//! open sea round the map moves with a typical deep-ocean tide that follows the moon westward;
//! waves that leave the map pass out freely (Flather 1976 radiation condition). Grid: Arakawa
//! C, forward-backward time step. Two constituents run together: M2 (12.42 h) and K1
//! (23.93 h). A least-squares harmonic analysis of the last four M2 periods gives their
//! amplitude and phase in every sea cell. S2, N2 and O1 follow from real-world ratios to M2 and
//! K1 (`tide_arguments`).

use std::f64::consts::PI;

use terrane_core::ops::fmath;

use crate::ClimateError;
use crate::constants::{RAD, STEP_S};

/// Gravity, m/s2.
const G: f64 = 9.81;
/// Radius of the Earth, m.
pub(super) const EARTH_RADIUS_M: f64 = 6.371e6;
/// Rotation rate of the Earth, rad/s.
const OMEGA: f64 = 7.2921e-5;
/// Quadratic bottom drag coefficient.
const DRAG: f64 = 0.0025;
/// Yielding of the solid Earth (1 + k2 - h2).
const ALPHA: f64 = 0.69;
/// Period of M2 (principal lunar, half a day), hours.
pub(super) const M2_HOURS: f64 = 12.4206012;
/// Period of K1 (lunisolar, one day), hours.
const K1_HOURS: f64 = 23.9344697;
/// Model days of the tide run (at least 1.5 analysis windows).
const RUN_DAYS: f64 = 4.2;
/// The tide is sampled for the analysis about every 600 s.
const SAMPLE_S: f64 = 600.0;
/// Safety factor on the time step limit of the gravity wave.
const COURANT: f64 = 0.72;
/// Ratios of S2, N2 to M2 and of O1 to K1 (real-world equilibrium tide).
const S2_RATIO: f64 = 0.465;
const N2_RATIO: f64 = 0.191;
const O1_RATIO: f64 = 0.71;
/// Spring-tide gain of the semidiurnal (1 + S2 + ...) and diurnal (1 + O1) parts.
pub(super) const SEMIDIURNAL_SPRING: f64 = 1.465;
pub(super) const DIURNAL_SPRING: f64 = 1.71;
/// Periods of the moon, hours: synodic month, tropical month (declination), anomalistic month.
const SYNODIC_HOURS: f64 = 708.734136;
const DECLINATION_HOURS: f64 = 655.717968;
const ANOMALISTIC_HOURS: f64 = 661.30992;
/// Phase lags of S2, N2 and O1 against M2 and K1, degrees.
const S2_LAG_DEG: f64 = 40.0;
const N2_LAG_DEG: f64 = -22.0;
const O1_LAG_DEG: f64 = -30.0;

/// What the solver needs.
pub(super) struct TideInput<'a> {
    /// Sea depth of each padded cell, m (0 on land).
    pub depth_m: &'a [f32],
    /// Cells along each side of the padded grid, ring width and map size.
    pub side: usize,
    pub pad: usize,
    pub n: usize,
    /// Map cell size, m, and the latitudes of the first and last map row.
    pub cell_m: f64,
    pub lat_north: f64,
    pub lat_south: f64,
    /// Map cells for each solver cell (`cf`).
    pub coarsen: usize,
}

/// Map cells for each solver cell: finer maps get a coarser solver, so the run time stays
/// about the same (`startTide`).
pub(super) fn coarsening(cell_m: f64) -> usize {
    if cell_m < 3500.0 {
        4
    } else if cell_m < 16000.0 {
        2
    } else {
        1
    }
}

/// The 12 harmonic fields of the solution on the map cells: sea level (M2 cos, M2 sin, K1 cos,
/// K1 sin, m), then the east current and the south current in the same order, m/s.
pub(super) type Harmonics = [Vec<f32>; 12];

/// Facts about a solver run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TideRun {
    /// Time step, s; number of steps; solver cell size, m; samples in the analysis.
    pub dt_s: f64,
    pub steps: usize,
    pub cell_m: f64,
    pub samples: usize,
}

/// The coarse solver grid.
struct Coarse {
    /// Cells along each side without (`n`) and with (`w`) the outer face row.
    n: usize,
    w: usize,
    /// Wet part of each cell and its mean depth (`a`, `H`).
    wet: Vec<f32>,
    depth: Vec<f32>,
    /// Open part and depth of the east (`wx`, `hx`) and south (`wy`, `hy`) faces.
    open_x: Vec<f32>,
    open_y: Vec<f32>,
    depth_x: Vec<f32>,
    depth_y: Vec<f32>,
}

impl Coarse {
    fn new(inp: &TideInput) -> Self {
        let cf = inp.coarsen;
        let pm = inp.side;
        let n = pm.div_ceil(cf);
        let w = n + 1;
        let ww = w * w;
        let fine = |x: isize, y: isize| -> f64 {
            if x < 0 || y < 0 || x >= pm as isize || y >= pm as isize {
                0.0
            } else {
                f64::from(inp.depth_m[y as usize * pm + x as usize])
            }
        };
        let mut g = Coarse {
            n,
            w,
            wet: vec![0.0; ww],
            depth: vec![0.0; ww],
            open_x: vec![0.0; ww],
            open_y: vec![0.0; ww],
            depth_x: vec![0.0; ww],
            depth_y: vec![0.0; ww],
        };
        let cfi = cf as isize;
        for jj in 1..=n {
            for ii in 1..=n {
                let c = jj * w + ii;
                let (mut cnt, mut sum) = (0u32, 0.0);
                for dy in 0..cfi {
                    for dx in 0..cfi {
                        let v = fine((ii as isize - 1) * cfi + dx, (jj as isize - 1) * cfi + dy);
                        if v > 0.0 {
                            cnt += 1;
                            sum += v;
                        }
                    }
                }
                g.wet[c] = (f64::from(cnt) / (cf * cf) as f64) as f32;
                g.depth[c] = if cnt > 0 {
                    (sum / f64::from(cnt)) as f32
                } else {
                    0.0
                };
            }
        }
        for jj in 1..=n {
            for ii in 0..=n {
                let c = jj * w + ii;
                let (mut cnt, mut sum) = (0.0f64, 0.0f64);
                if ii == 0 || ii == n {
                    let cc = jj * w + if ii == 0 { 1 } else { n };
                    if g.wet[cc] > 0.0 {
                        cnt = cf as f64 * f64::from(g.wet[cc]);
                        sum = cnt * f64::from(g.depth[cc]);
                    }
                } else {
                    for k in 0..cfi {
                        let y = (jj as isize - 1) * cfi + k;
                        let (l, r) = (fine(ii as isize * cfi - 1, y), fine(ii as isize * cfi, y));
                        if l > 0.0 && r > 0.0 {
                            cnt += 1.0;
                            sum += (l + r) / 2.0;
                        }
                    }
                }
                g.open_x[c] = (cnt / cf as f64) as f32;
                g.depth_x[c] = if cnt != 0.0 { (sum / cnt) as f32 } else { 0.0 };
            }
        }
        for jj in 0..=n {
            for ii in 1..=n {
                let c = jj * w + ii;
                let (mut cnt, mut sum) = (0.0f64, 0.0f64);
                if jj == 0 || jj == n {
                    let cc = (if jj == 0 { 1 } else { n }) * w + ii;
                    if g.wet[cc] > 0.0 {
                        cnt = cf as f64 * f64::from(g.wet[cc]);
                        sum = cnt * f64::from(g.depth[cc]);
                    }
                } else {
                    for k in 0..cfi {
                        let x = (ii as isize - 1) * cfi + k;
                        let (u, d) = (fine(x, jj as isize * cfi - 1), fine(x, jj as isize * cfi));
                        if u > 0.0 && d > 0.0 {
                            cnt += 1.0;
                            sum += (u + d) / 2.0;
                        }
                    }
                }
                g.open_y[c] = (cnt / cf as f64) as f32;
                g.depth_y[c] = if cnt != 0.0 { (sum / cnt) as f32 } else { 0.0 };
            }
        }
        g
    }
}

/// Solves the M2 and K1 tide (`tideSolve`). `cancelled` is asked every 200 steps.
pub(super) fn solve(
    inp: &TideInput,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Result<(Harmonics, TideRun), ClimateError> {
    let mut g = Coarse::new(inp);
    let (n, w) = (g.n, g.w);
    let ww = w * w;
    let cf = inp.coarsen as f64;
    let dx = inp.cell_m * cf;
    let w2 = 2.0 * PI / (M2_HOURS * 3600.0);
    let w1 = 2.0 * PI / (K1_HOURS * 3600.0);
    let (lat_n, lat_s) = (inp.lat_north, inp.lat_south);
    let lat_c = (lat_n + lat_s) / 2.0;
    let lat_row = |yf: f64| {
        (lat_n - (lat_n - lat_s) * (yf - inp.pad as f64) / (inp.n - 1) as f64).clamp(-89.0, 89.0)
    };

    // storage area of a cell: at least a quarter of its open faces, so thin slivers of water
    // do not limit the time step
    let mut dt = 1e9f64;
    let mut inv_area = vec![0.0f32; ww];
    for jj in 1..=n {
        for ii in 1..=n {
            let c = jj * w + ii;
            if g.wet[c] <= 0.0 {
                continue;
            }
            let f = |v: &[f32], i: usize| f64::from(v[i]);
            let sw = f(&g.open_x, c) + f(&g.open_x, c - 1) + f(&g.open_y, c) + f(&g.open_y, c - w);
            let sh = f(&g.open_x, c) * f(&g.depth_x, c)
                + f(&g.open_x, c - 1) * f(&g.depth_x, c - 1)
                + f(&g.open_y, c) * f(&g.depth_y, c)
                + f(&g.open_y, c - w) * f(&g.depth_y, c - w);
            if sw <= 0.0 {
                g.wet[c] = 0.0;
                continue;
            }
            let ae = f64::from(g.wet[c]).max(sw / 4.0);
            inv_area[c] = (1.0 / (ae * dx)) as f32;
            if sh > 0.0 {
                dt = dt.min((2.0 * ae * dx * dx / (G * sh)).sqrt());
            }
        }
    }
    dt *= COURANT;
    let t2 = M2_HOURS * 3600.0;
    let window = 4.0 * t2;
    let total = (window * 1.5).max(RUN_DAYS * 86400.0);
    let steps = (total / dt).ceil() as usize;
    let dt = total / steps as f64;
    let ramp = t2;

    // per-row and per-column constants
    let z = || vec![0.0f32; w];
    let (mut f_u, mut f_v, mut bx2, mut bx1) = (z(), z(), z(), z());
    let (mut by2, mut by1, mut a2r, mut a1r) = (z(), z(), z(), z());
    let cos_c = fmath::cos64(lat_c * RAD).max(0.08);
    for jj in 0..=n {
        let j = jj as f64;
        let la_u = lat_row((j - 0.5) * cf - 0.5) * RAD;
        let la_v = lat_row(j * cf - 0.5) * RAD;
        f_u[jj] = (2.0 * OMEGA * fmath::sin64(la_u)) as f32;
        f_v[jj] = (2.0 * OMEGA * fmath::sin64(la_v)) as f32;
        bx2[jj] = (-G * ALPHA * 2.0 * 0.2441 * fmath::cos64(la_u) / EARTH_RADIUS_M) as f32;
        bx1[jj] = (-G * ALPHA * 2.0 * 0.1416 * fmath::sin64(la_u) / EARTH_RADIUS_M) as f32;
        by2[jj] = (G * ALPHA * 0.2441 * fmath::sin64(2.0 * la_v) / EARTH_RADIUS_M) as f32;
        by1[jj] = (-G * ALPHA * 2.0 * 0.1416 * fmath::cos64(2.0 * la_v) / EARTH_RADIUS_M) as f32;
        let cu = fmath::cos64(la_u);
        a2r[jj] = (0.49 * (cu * cu)) as f32;
        let sign = if la_u < 0.0 { -1.0 } else { 1.0 };
        a1r[jj] = (0.17 * fmath::sin64(2.0 * la_u).abs() * sign) as f32;
    }
    let (mut cu2, mut su2, mut cu1, mut su1) = (z(), z(), z(), z());
    let (mut cc2, mut sc2, mut cc1, mut sc1) = (z(), z(), z(), z());
    for ii in 0..=n {
        let i = ii as f64;
        let half = n as f64 / 2.0;
        let lu = (i - half) * dx / (EARTH_RADIUS_M * cos_c);
        let lc = (i - 0.5 - half) * dx / (EARTH_RADIUS_M * cos_c);
        cu2[ii] = fmath::cos64(2.0 * lu) as f32;
        su2[ii] = fmath::sin64(2.0 * lu) as f32;
        cu1[ii] = fmath::cos64(lu) as f32;
        su1[ii] = fmath::sin64(lu) as f32;
        cc2[ii] = fmath::cos64(2.0 * lc) as f32;
        sc2[ii] = fmath::sin64(2.0 * lc) as f32;
        cc1[ii] = fmath::cos64(lc) as f32;
        sc1[ii] = fmath::sin64(lc) as f32;
    }
    let col = |v: &[f32], i: usize| f64::from(v[i]);

    let mut eta = vec![0.0f64; ww];
    let mut u = vec![0.0f64; ww];
    let mut v = vec![0.0f64; ww];
    // flux coefficients of the faces (open width x depth), friction and boundary constants
    let mut qx = vec![0.0f64; ww];
    let mut qy = vec![0.0f64; ww];
    let mut rx = vec![0.0f64; ww];
    let mut ry = vec![0.0f64; ww];
    let mut ie = vec![0.0f64; ww];
    for c in 0..ww {
        let (hx, hy) = (f64::from(g.depth_x[c]), f64::from(g.depth_y[c]));
        qx[c] = f64::from(g.open_x[c]) * hx;
        qy[c] = f64::from(g.open_y[c]) * hy;
        rx[c] = if hx > 0.0 { dt * DRAG / hx } else { 0.0 };
        ry[c] = if hy > 0.0 { dt * DRAG / hy } else { 0.0 };
        ie[c] = dt * f64::from(inv_area[c]);
    }
    let radiation = |depth: f32| (G / f64::from(depth)).sqrt();
    let (mut b_w, mut b_e, mut b_n, mut b_s) = (
        vec![0.0f64; w],
        vec![0.0f64; w],
        vec![0.0f64; w],
        vec![0.0f64; w],
    );
    for jj in 1..=n {
        if g.wet[jj * w + 1] > 0.0 {
            b_w[jj] = radiation(g.depth_x[jj * w]);
        }
        if g.wet[jj * w + n] > 0.0 {
            b_e[jj] = radiation(g.depth_x[jj * w + n]);
        }
    }
    for ii in 1..=n {
        if g.wet[w + ii] > 0.0 {
            b_n[ii] = radiation(g.depth_y[ii]);
        }
        if g.wet[n * w + ii] > 0.0 {
            b_s[ii] = radiation(g.depth_y[n * w + ii]);
        }
    }
    let gdx = G * dt / dx;

    // harmonic analysis sums: mean, M2 cos/sin, K1 cos/sin; for sea level, east and south current
    let mut sums: Vec<Vec<f64>> = (0..15).map(|_| vec![0.0; ww]).collect();
    let mut gram = [0.0f64; 25];
    let mut samples = 0usize;
    let every = (crate::util::js_round(SAMPLE_S / dt) as usize).max(1);
    let t_first = total - window;

    let mut t = 0.0f64;
    for s in 0..steps {
        if s % 200 == 0 && cancelled() {
            return Err(ClimateError::Cancelled);
        }
        t += dt;
        let r = if t < ramp {
            0.5 - 0.5 * fmath::cos64(PI * t / ramp)
        } else {
            1.0
        };
        let c2 = fmath::cos64(w2 * t) * r;
        let s2 = fmath::sin64(w2 * t) * r;
        let c1 = fmath::cos64(w1 * t) * r;
        let s1 = fmath::sin64(w1 * t) * r;
        // open-sea boundary: the sea level outside is the typical ocean tide; Flather radiation
        for jj in 1..=n {
            let row = jj * w;
            let (a2, a1) = (col(&a2r, jj), col(&a1r, jj));
            u[row] = -b_w[jj]
                * (eta[row + 1]
                    - a2 * (c2 * col(&cc2, 1) - s2 * col(&sc2, 1))
                    - a1 * (c1 * col(&cc1, 1) - s1 * col(&sc1, 1)));
            u[row + n] = b_e[jj]
                * (eta[row + n]
                    - a2 * (c2 * col(&cc2, n) - s2 * col(&sc2, n))
                    - a1 * (c1 * col(&cc1, n) - s1 * col(&sc1, n)));
        }
        let (a2n, a1n, a2s, a1s) = (col(&a2r, 1), col(&a1r, 1), col(&a2r, n), col(&a1r, n));
        let rs = n * w;
        for ii in 1..=n {
            let (p2, p1) = (
                c2 * col(&cc2, ii) - s2 * col(&sc2, ii),
                c1 * col(&cc1, ii) - s1 * col(&sc1, ii),
            );
            v[ii] = -b_n[ii] * (eta[w + ii] - a2n * p2 - a1n * p1);
            v[rs + ii] = b_s[ii] * (eta[rs + ii] - a2s * p2 - a1s * p1);
        }
        // continuity
        for jj in 1..=n {
            for ii in 1..=n {
                let c = jj * w + ii;
                let q = ie[c];
                if q > 0.0 {
                    eta[c] -= q
                        * (qx[c] * u[c] - qx[c - 1] * u[c - 1] + qy[c] * v[c]
                            - qy[c - w] * v[c - w]);
                }
            }
        }
        // momentum: the order of u and v alternates, so the Coriolis term stays stable
        let do_u = |u: &mut [f64], v: &[f64], eta: &[f64]| {
            for jj in 1..=n {
                let (f, b2, b1) = (dt * col(&f_u, jj), dt * col(&bx2, jj), dt * col(&bx1, jj));
                for ii in 1..n {
                    let c = jj * w + ii;
                    if qx[c] == 0.0 {
                        continue;
                    }
                    let vb = 0.25 * (v[c] + v[c + 1] + v[c - w] + v[c - w + 1]);
                    let uu = u[c];
                    u[c] = (uu - f * vb
                        + b2 * (s2 * col(&cu2, ii) + c2 * col(&su2, ii))
                        + b1 * (s1 * col(&cu1, ii) + c1 * col(&su1, ii))
                        - gdx * (eta[c + 1] - eta[c]))
                        / (1.0 + rx[c] * (uu * uu + vb * vb).sqrt());
                }
            }
        };
        let do_v = |v: &mut [f64], u: &[f64], eta: &[f64]| {
            for jj in 1..n {
                let (f, b2, b1) = (dt * col(&f_v, jj), dt * col(&by2, jj), dt * col(&by1, jj));
                for ii in 1..=n {
                    let c = jj * w + ii;
                    if qy[c] == 0.0 {
                        continue;
                    }
                    let ub = 0.25 * (u[c] + u[c - 1] + u[c + w] + u[c + w - 1]);
                    let vv = v[c];
                    v[c] = (vv
                        + f * ub
                        + b2 * (c2 * col(&cc2, ii) - s2 * col(&sc2, ii))
                        + b1 * (c1 * col(&cc1, ii) - s1 * col(&sc1, ii))
                        - gdx * (eta[c + w] - eta[c]))
                        / (1.0 + ry[c] * (vv * vv + ub * ub).sqrt());
                }
            }
        };
        if s & 1 == 1 {
            do_v(&mut v, &u, &eta);
            do_u(&mut u, &v, &eta);
        } else {
            do_u(&mut u, &v, &eta);
            do_v(&mut v, &u, &eta);
        }
        if t >= t_first && s % every == 0 {
            let b = [
                1.0,
                fmath::cos64(w2 * t),
                fmath::sin64(w2 * t),
                fmath::cos64(w1 * t),
                fmath::sin64(w1 * t),
            ];
            samples += 1;
            for p in 0..5 {
                for q in 0..5 {
                    gram[p * 5 + q] += b[p] * b[q];
                }
            }
            for jj in 1..=n {
                for ii in 1..=n {
                    let c = jj * w + ii;
                    if g.wet[c] <= 0.0 {
                        continue;
                    }
                    let e = eta[c];
                    let hc = 2.0 * f64::from(g.depth[c]);
                    // current at the cell centre: transport through the open faces over the depth
                    let uc = (qx[c] * u[c] + qx[c - 1] * u[c - 1]) / hc;
                    let vc = (qy[c] * v[c] + qy[c - w] * v[c - w]) / hc;
                    for (k, value) in [e, uc, vc].into_iter().enumerate() {
                        sums[k * 5][c] += value;
                        for p in 1..5 {
                            sums[k * 5 + p][c] += b[p] * value;
                        }
                    }
                }
            }
        }
    }

    let inverse = gauss_jordan_inverse(gram);
    let mut coarse: Vec<Vec<f32>> = (0..12).map(|_| vec![0.0; ww]).collect();
    for c in 0..ww {
        if g.wet[c] <= 0.0 {
            continue;
        }
        for f in 0..3 {
            for p in 1..5 {
                let mut x = 0.0;
                for q in 0..5 {
                    x += inverse[p][q] * sums[f * 5 + q][c];
                }
                coarse[f * 4 + p - 1][c] = x as f32;
            }
        }
    }

    // back to the map grid: smooth interpolation over wet solver cells; currents follow the
    // local depth
    let nm = inp.n;
    let mut out: Harmonics = std::array::from_fn(|_| vec![0.0f32; nm * nm]);
    for y in 0..nm {
        for x in 0..nm {
            let (xx, yy) = (x + inp.pad, y + inp.pad);
            let hh = f64::from(inp.depth_m[yy * inp.side + xx]);
            if hh <= 0.0 {
                continue;
            }
            let gx = (xx as f64 + 0.5) / cf + 0.5;
            let gy = (yy as f64 + 0.5) / cf + 0.5;
            let (i0, j0) = (gx.floor(), gy.floor());
            let (tx, ty) = (gx - i0, gy - j0);
            let (mut sw, mut hw) = (0.0f64, 0.0f64);
            let mut acc = [0.0f64; 12];
            for dj in 0..2 {
                for di in 0..2 {
                    let (ii, jj) = (i0 as isize + di, j0 as isize + dj);
                    if ii < 1 || jj < 1 || ii > n as isize || jj > n as isize {
                        continue;
                    }
                    let c = jj as usize * w + ii as usize;
                    if g.wet[c] <= 0.0 {
                        continue;
                    }
                    let wx = if di == 1 { tx } else { 1.0 - tx };
                    let wy = if dj == 1 { ty } else { 1.0 - ty };
                    let wt = wx * wy + 1e-4;
                    sw += wt;
                    hw += wt * f64::from(g.depth[c]);
                    for (k, a) in acc.iter_mut().enumerate() {
                        *a += wt * f64::from(coarse[k][c]);
                    }
                }
            }
            if sw <= 0.0 {
                continue;
            }
            let hr = (hw / sw / hh).clamp(0.4, 2.5);
            let i = y * nm + x;
            for (k, a) in acc.iter().enumerate() {
                out[k][i] = (a / sw * if k < 4 { 1.0 } else { hr }) as f32;
            }
        }
    }
    Ok((
        out,
        TideRun {
            dt_s: dt,
            steps,
            cell_m: dx,
            samples,
        },
    ))
}

/// The inverse of the 5 x 5 normal matrix of the analysis: Gauss-Jordan with partial pivots
/// (the order of the source).
fn gauss_jordan_inverse(gram: [f64; 25]) -> [[f64; 5]; 5] {
    let mut m = [[0.0f64; 10]; 5];
    for p in 0..5 {
        for q in 0..5 {
            m[p][q] = gram[p * 5 + q];
        }
        m[p][5 + p] = 1.0;
    }
    for p in 0..5 {
        let mut best = p;
        for r in p + 1..5 {
            if m[r][p].abs() > m[best][p].abs() {
                best = r;
            }
        }
        m.swap(p, best);
        let d = m[p][p];
        for v in &mut m[p] {
            *v /= d;
        }
        let pivot = m[p];
        for (r, row) in m.iter_mut().enumerate() {
            if r != p {
                let f = row[p];
                for (v, &pv) in row.iter_mut().zip(&pivot) {
                    *v -= f * pv;
                }
            }
        }
    }
    std::array::from_fn(|p| std::array::from_fn(|q| m[p][5 + q]))
}

/// The astronomical arguments at model step `t` (`tideX`): the semidiurnal part (M2 with S2
/// and N2: spring and neap tides, the near moon) as cos and sin, then the diurnal part (K1 with
/// O1: unequal tides in one day).
pub(super) fn tide_arguments(t: u32) -> [f64; 4] {
    let h = f64::from(t) * STEP_S / 3600.0;
    let tau = PI * h / M2_HOURS;
    let d = 2.0 * PI * h / SYNODIC_HOURS;
    let s = 2.0 * PI * h / DECLINATION_HOURS;
    let mp = 2.0 * PI * h / ANOMALISTIC_HOURS;
    let a = 2.0 * tau;
    let b = a + 2.0 * d - S2_LAG_DEG * RAD;
    let c = a - mp - N2_LAG_DEG * RAD;
    let k = tau + s;
    let o = tau - s - O1_LAG_DEG * RAD;
    [
        fmath::cos64(a) + S2_RATIO * fmath::cos64(b) + N2_RATIO * fmath::cos64(c),
        fmath::sin64(a) + S2_RATIO * fmath::sin64(b) + N2_RATIO * fmath::sin64(c),
        fmath::cos64(k) + O1_RATIO * fmath::cos64(o),
        fmath::sin64(k) + O1_RATIO * fmath::sin64(o),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A straight channel open at both ends, depth 100 m.
    fn channel(side: usize) -> Vec<f32> {
        let mut d = vec![0.0f32; side * side];
        for y in side / 3..2 * side / 3 {
            for x in 0..side {
                d[y * side + x] = 100.0;
            }
        }
        d
    }

    #[test]
    fn coarsening_follows_the_cell_size() {
        assert_eq!(coarsening(1000.0), 4);
        assert_eq!(coarsening(7800.0), 2);
        assert_eq!(coarsening(20000.0), 1);
    }

    #[test]
    fn inverse_of_a_diagonal_matrix() {
        let mut g = [0.0; 25];
        for p in 0..5 {
            g[p * 5 + p] = (p + 1) as f64;
        }
        let inv = gauss_jordan_inverse(g);
        for (p, row) in inv.iter().enumerate() {
            assert!((row[p] - 1.0 / (p + 1) as f64).abs() < 1e-15);
        }
    }

    #[test]
    fn a_channel_gets_a_tide_and_land_does_not() {
        let (side, pad, n) = (40, 10, 20);
        let depth = channel(side);
        let inp = TideInput {
            depth_m: &depth,
            side,
            pad,
            n,
            cell_m: 10000.0,
            lat_north: 46.0,
            lat_south: 44.0,
            coarsen: 2,
        };
        let (h, run) = solve(&inp, &|| false).unwrap();
        assert!(run.samples > 10);
        let amp = |i: usize| fmath::hypot64(f64::from(h[0][i]), f64::from(h[1][i]));
        let sea = (n / 2) * n + n / 2;
        assert!(amp(sea) > 0.01, "M2 amplitude {}", amp(sea));
        assert!(
            h.iter().all(|f| f[0] == 0.0),
            "land cell (0, 0) has no tide"
        );
        assert!(h.iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn the_solver_can_be_cancelled() {
        let depth = channel(40);
        let inp = TideInput {
            depth_m: &depth,
            side: 40,
            pad: 10,
            n: 20,
            cell_m: 10000.0,
            lat_north: 46.0,
            lat_south: 44.0,
            coarsen: 2,
        };
        assert_eq!(solve(&inp, &|| true).err(), Some(ClimateError::Cancelled));
    }

    #[test]
    fn spring_tide_comes_at_new_moon() {
        // at t = 0 the moon is new: M2 and S2 are in phase (lag 40 degrees)
        let x = tide_arguments(0);
        let semi = fmath::hypot64(x[0], x[1]);
        assert!(semi > 1.5, "{semi}");
        let half_month = (SYNODIC_HOURS / 4.0 * 3600.0 / STEP_S) as u32;
        let y = tide_arguments(half_month);
        assert!(fmath::hypot64(y[0], y[1]) < semi);
    }
}
