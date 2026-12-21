//! Nonlinear hillslope creep: the second slope law of Hydraulic Erosion, between the channels.
//!
//! **Law** (Roering, Kirchner and Dietrich 1999, Water Resources Research 35(3); Roering,
//! Kirchner and Dietrich 2001, Geology 29(2)): the soil flux per unit width is
//!
//! ```text
//! q = K S / (1 - (|S| / Sc)^2)
//! ```
//!
//! with `K` in m^2 per year and `Sc` the critical slope (tan). On gentle ground the flux is
//! linear in the slope (convex hilltops); toward `Sc` it grows without bound, so slopes steepen
//! toward the critical angle but stay straight. `|S| / Sc` is capped at [`RATIO_CAP`] (0.99).
//!
//! **Scheme.** Explicit, in flux form on the faces of the pixel grid (conservative): the face
//! between two 4-neighbours carries `c (h_i - h_j)` metres of height from `i` to `j`, where
//! `c = min(c0 / (1 - r^2), C_MAX)`, `c0 = K dt / px^2`, and `r = min(|grad h| / Sc, 0.99)` with
//! the gradient of the face (its own difference across, the mean of the cross differences of
//! its two cells along; `r^2` is formed directly, no square root). Every face coefficient is at most [`C_MAX`] = 1/8, so the four faces
//! of a cell move at most half its difference to its neighbours: the step keeps the discrete
//! maximum principle and is stable for any data (the cap is the "capped diffusivity" of the
//! plan). All fluxes of a step come from the heights before the step (Jacobi), so the result
//! does not depend on the order or the thread count.
//!
//! **Where.** A face moves material when at least one of its cells is a hillslope cell
//! (`hill`; Hydraulic Erosion: drainage area below the channel area), so hillslopes deliver
//! their soil into the channels, and channels do not creep among themselves. Fixed cells
//! (outlets: the sea and the map edge) keep their height and only take material: what moves
//! into them leaves the map (`exported`). So the volume change of the free cells equals minus
//! the export, up to the rounding of the f64 sums.
//!
//! **Time.** [`CreepCfg::plan`] splits the creep time of one solve iteration into a fixed
//! number of equal steps from `K`, the time and the pixel size only (not from the data):
//! enough steps that `c0` stays at or below [`C0_TARGET`], at most `max_steps`. Above that the
//! face coefficients reach the cap and the creep saturates (documented limit).

use terrane_core::error::NodeError;
use terrane_core::ops::par;

/// Largest `|S| / Sc` used in the law.
pub const RATIO_CAP: f64 = 0.99;
/// Largest face coefficient of one step (stability and maximum principle with four faces).
pub const C_MAX: f64 = 0.125;
/// The linear coefficient `K dt / px^2` that [`CreepCfg::plan`] aims at (or below).
pub const C0_TARGET: f64 = 0.02;
/// Rows per parallel chunk (fixed: independent of the thread count).
const CHUNK_ROWS: usize = 16;

/// Grid of the creep kernel: `w x h` cells of `px` metres, row-major.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CreepGrid {
    pub w: usize,
    pub h: usize,
    pub px: f64,
}

impl CreepGrid {
    /// The grid of a region.
    pub fn of(r: terrane_core::region::Region) -> Self {
        CreepGrid {
            w: r.w as usize,
            h: r.h as usize,
            px: r.px,
        }
    }

    fn len(&self) -> usize {
        self.w * self.h
    }
}

/// Settings of the creep.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CreepCfg {
    /// `K` in m^2 per year; 0 (or less) is off.
    pub k: f64,
    /// Critical slope `Sc` (tan).
    pub critical: f64,
    /// Model time of one solve iteration (years).
    pub years: f64,
    /// Drainage area (m^2) from which a cell is a channel and does not creep.
    pub channel_area: f64,
    /// Most steps per solve iteration.
    pub max_steps: u32,
}

/// The steps of one solve iteration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CreepPlan {
    /// Number of steps.
    pub steps: u32,
    /// `K dt / px^2` of one step (capped at [`C_MAX`]).
    pub c0: f64,
    /// True when `max_steps` was too few for [`C0_TARGET`] (the creep runs slower than `K`
    /// asks where the face coefficients reach the cap).
    pub saturated: bool,
}

impl CreepCfg {
    /// Creep off.
    pub const OFF: CreepCfg = CreepCfg {
        k: 0.0,
        critical: 1.0,
        years: 0.0,
        channel_area: 0.0,
        max_steps: 0,
    };

    /// True when the creep runs.
    pub fn is_on(&self) -> bool {
        self.k > 0.0 && self.years > 0.0 && self.max_steps > 0 && self.k.is_finite()
    }

    /// The steps of one iteration at pixel size `px`: depends only on the settings and `px`.
    pub fn plan(&self, px: f64) -> CreepPlan {
        if !self.is_on() || !px.is_finite() || px <= 0.0 {
            return CreepPlan {
                steps: 0,
                c0: 0.0,
                saturated: false,
            };
        }
        let total = self.k * self.years / (px * px);
        let want = (total / C0_TARGET).ceil().max(1.0);
        let steps = want.min(self.max_steps as f64) as u32;
        let c0 = total / steps as f64;
        CreepPlan {
            steps,
            c0: c0.min(C_MAX),
            saturated: want > self.max_steps as f64,
        }
    }
}

/// The face coefficient for the slope components `(sx, sy)` (dimensionless), `c0 = K dt / px^2`
/// and the critical slope `sc` (tan): `min(c0 / (1 - r^2), C_MAX)` with
/// `r^2 = min((sx^2 + sy^2) / sc^2, 0.99^2)`.
#[inline]
pub fn face_coeff(sx: f64, sy: f64, c0: f64, sc: f64) -> f64 {
    let sc = sc.max(1e-6);
    coeff((sx * sx + sy * sy) / (sc * sc), c0)
}

#[inline]
fn coeff(r2: f64, c0: f64) -> f64 {
    (c0 / (1.0 - r2.min(RATIO_CAP * RATIO_CAP))).min(C_MAX)
}

/// The flux per unit width (m^2 per year) of the law for a slope `s` (tan), with the cap.
pub fn flux(s: f64, k: f64, sc: f64) -> f64 {
    let r = (s.abs() / sc.max(1e-6)).min(RATIO_CAP);
    k * s / (1.0 - r * r)
}

/// Difference per cell along an axis of `n` cells at index `i`: central inside, one-sided at
/// the ends, 0 on a one-cell axis. Returns the two indices and `1 / distance`.
#[inline]
fn span(i: usize, n: usize) -> (usize, usize, f64) {
    if n < 2 {
        return (i, i, 0.0);
    }
    let lo = i.saturating_sub(1);
    let hi = (i + 1).min(n - 1);
    (lo, hi, 1.0 / (hi - lo) as f64)
}

/// One explicit step. `h` heights (m), `hill` hillslope cells, `fixed` outlet cells, `weight`
/// a per-cell factor 0..1 (the node's area mask; the face uses the smaller of its two cells),
/// `c0 = K dt / px^2`, `sc` the critical slope (tan). Returns the new heights and the volume
/// that left through the fixed cells (m^3).
///
/// # Errors
/// `NodeError::Contract` when a slice length does not match the grid.
pub fn step(
    g: CreepGrid,
    h: &[f64],
    hill: &[bool],
    fixed: &[bool],
    weight: Option<&[f32]>,
    c0: f64,
    sc: f64,
) -> Result<(Vec<f64>, f64), NodeError> {
    let n = g.len();
    if h.len() != n || hill.len() != n || fixed.len() != n || weight.is_some_and(|w| w.len() != n) {
        return Err(NodeError::Contract(format!(
            "creep: slices do not match the {}x{} grid",
            g.w, g.h
        )));
    }
    let sc = sc.max(1e-6);
    // slopes are differences per pixel; r^2 = |grad|^2 / (sc px)^2
    let inv_sc2 = 1.0 / (sc * sc * g.px * g.px);
    let wt = |i: usize| weight.map_or(1.0, |v| v[i].clamp(0.0, 1.0) as f64);
    // the transfer across a face from cell i to cell j (m of height), 0 when not allowed;
    // `d2` is the squared gradient of the face (per pixel)
    let face = |i: usize, j: usize, d2: f64| -> f64 {
        if !(hill[i] || hill[j]) || (fixed[i] && fixed[j]) {
            return 0.0;
        }
        let d = h[i] - h[j];
        // outlets only take material
        if (d > 0.0 && fixed[i]) || (d < 0.0 && fixed[j]) {
            return 0.0;
        }
        let c = coeff(d2 * inv_sc2, c0);
        if weight.is_some() {
            c * wt(i).min(wt(j)) * d
        } else {
            c * d
        }
    };
    let cross = cross_differences(g, h);
    let (fx, fy) = face_transfers(g, h, &cross, face);
    Ok(apply_divergence(g, h, &fx, &fy, fixed))
}

/// The cross differences (per pixel) of every cell: along x and along y.
fn cross_differences(g: CreepGrid, h: &[f64]) -> Vec<[f64; 2]> {
    let w = g.w;
    par::map_chunks(g.h, CHUNK_ROWS, |r| {
        let mut out = Vec::with_capacity(r.len() * w);
        for y in r {
            let (ylo, yhi, iy) = span(y, g.h);
            for x in 0..w {
                let (xlo, xhi, ix) = span(x, w);
                let row = y * w;
                out.push([
                    (h[row + xhi] - h[row + xlo]) * ix,
                    (h[yhi * w + x] - h[ylo * w + x]) * iy,
                ]);
            }
        }
        out
    })
    .concat()
}

/// The transfers across the east face (`fx`) and the north face (`fy`) of every cell, by
/// `face(i, j, d2)` with the squared face gradient `d2`; 0 at the grid edge.
fn face_transfers(
    g: CreepGrid,
    h: &[f64],
    cross: &[[f64; 2]],
    face: impl Fn(usize, usize, f64) -> f64 + Sync,
) -> (Vec<f64>, Vec<f64>) {
    let w = g.w;
    let parts = par::map_chunks(g.h, CHUNK_ROWS, |r| {
        let mut fx = Vec::with_capacity(r.len() * w);
        let mut fy = Vec::with_capacity(r.len() * w);
        for y in r {
            for x in 0..w {
                let i = y * w + x;
                if x + 1 < w {
                    let j = i + 1;
                    let a = h[j] - h[i];
                    let b = 0.5 * (cross[i][1] + cross[j][1]);
                    fx.push(face(i, j, a * a + b * b));
                } else {
                    fx.push(0.0);
                }
                if y + 1 < g.h {
                    let j = i + w;
                    let a = h[j] - h[i];
                    let b = 0.5 * (cross[i][0] + cross[j][0]);
                    fy.push(face(i, j, a * a + b * b));
                } else {
                    fy.push(0.0);
                }
            }
        }
        (fx, fy)
    });
    let mut fx = Vec::with_capacity(g.len());
    let mut fy = Vec::with_capacity(g.len());
    for (a, b) in parts {
        fx.extend(a);
        fy.extend(b);
    }
    (fx, fy)
}

/// The new heights from the face transfers: each cell gains what flows in and loses what
/// flows out; the fixed cells keep their height and export what they receive. Returns the
/// heights and the exported volume (m^3).
fn apply_divergence(
    g: CreepGrid,
    h: &[f64],
    fx: &[f64],
    fy: &[f64],
    fixed: &[bool],
) -> (Vec<f64>, f64) {
    let w = g.w;
    let cell = g.px * g.px;
    let parts = par::map_chunks(g.h, CHUNK_ROWS, |r| {
        let mut out = Vec::with_capacity(r.len() * w);
        let mut gone = 0.0f64;
        for y in r {
            for x in 0..w {
                let i = y * w + x;
                let mut d = -fx[i] - fy[i];
                if x > 0 {
                    d += fx[i - 1];
                }
                if y > 0 {
                    d += fy[i - w];
                }
                if fixed[i] {
                    gone += d * cell;
                    out.push(h[i]);
                } else {
                    out.push(h[i] + d);
                }
            }
        }
        (out, gone)
    });
    let mut out = Vec::with_capacity(g.len());
    let mut exported = 0.0f64;
    for (v, e) in parts {
        out.extend(v);
        exported += e;
    }
    (out, exported)
}

/// The creep of one solve iteration on f32 heights (worked in f64): the steps of
/// [`CreepCfg::plan`]. `cancel` is asked before every step. Returns the exported volume (m^3).
///
/// # Errors
/// `NodeError::Contract` on mismatched slices; whatever `cancel` returns.
pub fn run(
    g: CreepGrid,
    h: &mut [f32],
    hill: &[bool],
    fixed: &[bool],
    weight: Option<&[f32]>,
    cfg: &CreepCfg,
    mut cancel: impl FnMut() -> Result<(), NodeError>,
) -> Result<f64, NodeError> {
    let plan = cfg.plan(g.px);
    if plan.steps == 0 || plan.c0 <= 0.0 {
        return Ok(0.0);
    }
    let mut hd: Vec<f64> = h.iter().map(|v| *v as f64).collect();
    let mut exported = 0.0;
    for _ in 0..plan.steps {
        cancel()?;
        let (n, e) = step(g, &hd, hill, fixed, weight, plan.c0, cfg.critical)?;
        hd = n;
        exported += e;
    }
    for (o, v) in h.iter_mut().zip(&hd) {
        *o = *v as f32;
    }
    Ok(exported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ops::fmath;

    fn edge_fixed(g: CreepGrid) -> Vec<bool> {
        (0..g.len())
            .map(|i| {
                let (x, y) = (i % g.w, i / g.w);
                x == 0 || y == 0 || x + 1 == g.w || y + 1 == g.h
            })
            .collect()
    }

    fn bumpy(g: CreepGrid) -> Vec<f64> {
        (0..g.len())
            .map(|i| {
                let (x, y) = ((i % g.w) as f64, (i / g.w) as f64);
                50.0 + 30.0 * fmath::sin64(x * 0.21) * fmath::cos64(y * 0.13)
                    + 12.0 * fmath::sin64(x * 0.9 + y * 0.7)
                    + 0.5 * x
            })
            .collect()
    }

    /// Roering 1999 steady state of a 1D hillslope under uniform base-level lowering `u`
    /// (equivalently uplift) with the divide at 0 and the outlet at `l`: the flux at distance
    /// `x` from the divide is `u x`, so `S(x)` solves `(u x / Sc^2) S^2 + K S - u x = 0`, and
    /// the height above the outlet is the integral of `S` from `x` to `l` (Simpson, fine).
    fn roering_height(x: f64, l: f64, k: f64, sc: f64, u: f64) -> f64 {
        let s = |x: f64| {
            let q = u * x;
            if q <= 0.0 {
                return 0.0;
            }
            let a = q / (sc * sc);
            (-k + (k * k + 4.0 * a * q).sqrt()) / (2.0 * a)
        };
        let n = 2000;
        let hstep = (l - x) / n as f64;
        let mut sum = s(x) + s(l);
        for i in 1..n {
            let w = if i % 2 == 1 { 4.0 } else { 2.0 };
            sum += w * s(x + i as f64 * hstep);
        }
        sum * hstep / 3.0
    }

    #[test]
    fn plan_depends_on_k_time_and_pixel_size_only() {
        let c = CreepCfg {
            k: 0.01,
            critical: 0.7,
            years: 10_000.0,
            channel_area: 1e5,
            max_steps: 32,
        };
        // K T / px^2 = 0.1 -> 5 steps of 0.02
        let p = c.plan(31.622_776_601_683_793);
        assert_eq!(p.steps, 5);
        assert!((p.c0 - 0.02).abs() < 1e-9 && !p.saturated, "{p:?}");
        // K T / px^2 = 10 -> capped at 32 steps, saturated, c0 capped at C_MAX
        let p = c.plan(3.162_277_660_168_379_5);
        assert_eq!(p.steps, 32);
        assert!(p.saturated && p.c0 <= C_MAX);
        assert_eq!(CreepCfg::OFF.plan(1.0).steps, 0);
        assert!(!CreepCfg::OFF.is_on());
    }

    #[test]
    fn law_is_linear_on_gentle_ground_and_capped_near_sc() {
        assert!((flux(0.01, 0.5, 1.0) - 0.005).abs() < 1e-6);
        let near = flux(2.0, 1.0, 1.0);
        assert!((near - 2.0 / (1.0 - 0.99 * 0.99)).abs() < 1e-9);
        assert!(flux(-0.5, 1.0, 1.0) < 0.0);
        assert!(face_coeff(10.0, 0.0, 0.1, 0.5) <= C_MAX);
        assert!((face_coeff(0.0, 0.0, 0.01, 0.5) - 0.01).abs() < 1e-15);
    }

    /// Definition of done: a 1D hillslope under steady base-level lowering reaches the
    /// convex-to-planar steady profile of Roering 1999 within 5 %, and no slope ever exceeds Sc.
    #[test]
    fn hillslope_reaches_the_roering_steady_profile() {
        let l = 40usize;
        let g = CreepGrid {
            w: 2 * l + 1,
            h: 3,
            px: 2.0,
        };
        let (k, sc, u) = (0.01, 0.8, 0.0005);
        // U L / (K Sc) = 0.0005 * 80 / 0.008 = 5: strongly nonlinear near the outlets
        let fixed: Vec<bool> = (0..g.len())
            .map(|i| i % g.w == 0 || i % g.w == g.w - 1)
            .collect();
        let hill = vec![true; g.len()];
        let dt = 4.0;
        let c0 = k * dt / (g.px * g.px);
        let mut h = vec![0.0f64; g.len()];
        let mut max_s = 0.0f64;
        for it in 0..200_000 {
            let (n, _) = step(g, &h, &hill, &fixed, None, c0, sc).unwrap();
            h = n;
            for (i, v) in h.iter_mut().enumerate() {
                if !fixed[i] {
                    *v += u * dt;
                }
            }
            if it % 1000 == 0 {
                for x in 0..g.w - 1 {
                    max_s = max_s.max((h[g.w + x + 1] - h[g.w + x]).abs() / g.px);
                }
            }
        }
        for x in 0..g.w - 1 {
            max_s = max_s.max((h[g.w + x + 1] - h[g.w + x]).abs() / g.px);
        }
        assert!(max_s <= sc, "slope {max_s} above Sc {sc}");
        // compare the middle row with the analytic profile (the outlet half a pixel outside
        // the last free cell is the cell centre of the fixed cell)
        let ll = l as f64 * g.px;
        let top = roering_height(0.0, ll, k, sc, u);
        let mut worst = 0.0f64;
        for x in 0..g.w {
            let d = (x as f64 - l as f64).abs() * g.px;
            let want = roering_height(d, ll, k, sc, u);
            let got = h[g.w + x];
            worst = worst.max((got - want).abs() / top);
        }
        println!(
            "relief {:.3} m (analytic {top:.3}), worst error {:.4} of the relief, max slope {max_s:.3}",
            h[g.w + l],
            worst
        );
        assert!(worst < 0.05, "profile off by {worst} of the relief");
        // convex top, near-planar sides: the curvature at the divide is far larger than near the
        // outlet, and the slope near the outlet is close to Sc
        let curv = |x: usize| (h[g.w + x - 1] - 2.0 * h[g.w + x] + h[g.w + x + 1]).abs();
        assert!(curv(l) > 10.0 * curv(4), "{} vs {}", curv(l), curv(4));
        let s_out = (h[g.w + 2] - h[g.w + 1]) / g.px;
        assert!(s_out > 0.7 * sc, "outlet slope {s_out}");
    }

    /// Definition of done: the volume change equals the flux out of the outlets (f64 sums,
    /// 1e-9 relative).
    #[test]
    fn volume_change_equals_the_export() {
        let g = CreepGrid {
            w: 70,
            h: 53,
            px: 10.0,
        };
        let h0 = bumpy(g);
        let mut fixed = edge_fixed(g);
        // a sea pocket inside
        for y in 20..25 {
            for x in 30..36 {
                fixed[y * g.w + x] = true;
            }
        }
        let hill: Vec<bool> = (0..g.len()).map(|i| i % 7 != 3).collect();
        let weight: Vec<f32> = (0..g.len()).map(|i| ((i % 11) as f32) / 10.0).collect();
        let mut h = h0.clone();
        let mut exported = 0.0;
        for _ in 0..50 {
            let (n, e) = step(g, &h, &hill, &fixed, Some(&weight), 0.05, 0.6).unwrap();
            h = n;
            exported += e;
        }
        let free = |v: &[f64]| -> f64 {
            v.iter()
                .zip(&fixed)
                .filter(|(_, f)| !**f)
                .map(|(x, _)| *x)
                .sum::<f64>()
        };
        let change = (free(&h) - free(&h0)) * g.px * g.px;
        assert!(exported > 0.0, "{exported}");
        let rel = (change + exported).abs() / exported;
        assert!(rel < 1e-9, "change {change} export {exported} rel {rel}");
        // fixed cells keep their height, nothing is moved between channel cells
        for i in 0..g.len() {
            if fixed[i] {
                assert_eq!(h[i], h0[i]);
            }
        }
    }

    #[test]
    fn channels_do_not_creep_and_new_extrema_do_not_appear() {
        let g = CreepGrid {
            w: 40,
            h: 40,
            px: 5.0,
        };
        let h0 = bumpy(g);
        let fixed = vec![false; g.len()];
        let no_hill = vec![false; g.len()];
        let (n, e) = step(g, &h0, &no_hill, &fixed, None, 0.1, 0.5).unwrap();
        assert_eq!(n, h0);
        assert_eq!(e, 0.0);
        let hill = vec![true; g.len()];
        let (lo, hi) = h0
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        let mut h = h0.clone();
        for _ in 0..30 {
            h = step(g, &h, &hill, &fixed, None, 0.12, 0.3).unwrap().0;
            assert!(h.iter().all(|v| *v >= lo - 1e-9 && *v <= hi + 1e-9));
        }
        // closed box: the volume is kept
        let s0: f64 = h0.iter().sum();
        let s1: f64 = h.iter().sum();
        assert!((s0 - s1).abs() < 1e-9 * s0.abs());
        assert!(step(g, &h0[1..], &hill, &fixed, None, 0.1, 0.5).is_err());
    }

    #[test]
    fn same_bits_for_1_and_4_threads_and_cancel() {
        let g = CreepGrid {
            w: 97,
            h: 75,
            px: 8.0,
        };
        let h0: Vec<f32> = bumpy(g).iter().map(|v| *v as f32).collect();
        let fixed = edge_fixed(g);
        let hill = vec![true; g.len()];
        let cfg = CreepCfg {
            k: 0.05,
            critical: 0.7,
            years: 10_000.0,
            channel_area: 0.0,
            max_steps: 32,
        };
        let go = || {
            let mut h = h0.clone();
            let e = run(g, &mut h, &hill, &fixed, None, &cfg, || Ok(())).unwrap();
            (h, e)
        };
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let a = pool(1).install(go);
        let b = pool(4).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&a.0), bits(&b.0));
        assert_eq!(a.1.to_bits(), b.1.to_bits());
        assert_ne!(bits(&a.0), bits(&h0));
        let mut n = 0;
        let mut h = h0.clone();
        let r = run(g, &mut h, &hill, &fixed, None, &cfg, || {
            n += 1;
            if n > 2 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(r, Err(NodeError::Cancelled)));
        // off: untouched
        let mut h = h0.clone();
        assert_eq!(
            run(g, &mut h, &hill, &fixed, None, &CreepCfg::OFF, || Ok(())).unwrap(),
            0.0
        );
        assert_eq!(bits(&h), bits(&h0));
    }
}
