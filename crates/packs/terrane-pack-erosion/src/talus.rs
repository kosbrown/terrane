//! Thermal kernels: the two-layer integer kernel of Thermal Erosion and Talus Apron, and a
//! one-layer float relaxation used inside the hydraulic nodes.
//!
//! **Two layers, exact mass.** Heights are kept as whole numbers of quanta ([`Q`] quanta per
//! metre, `i64`), split into `bed` (the bedrock surface) and `deb` (the loose debris depth on
//! top). One step is two Jacobi passes over the old state:
//!
//! 1. *Weathering* (when `erode_bedrock`): where the bedrock of a cell stands above a
//!    neighbour's surface by more than `cliff * distance`, part of the excess bedrock becomes
//!    debris (`weather * excess / 2` in Talus mode, the whole `excess / 2` in Collapse mode).
//!    The surface does not move; only the split between the layers changes. The excess is
//!    measured on the bedrock, so rock buried under its own debris stops weathering (impl
//!    version 2; version 1 measured it on the surface, and the debris layer then grew without
//!    limit, so a removal mask could sink the terrain by millions of metres).
//! 2. *Debris flux* over the 8 neighbours: from cell `i` to neighbour `j` the flux is
//!    `min(rate * w_k * area_i * (h_i - h_j - talus * d) / 2, deb_i / 8)` quanta, where `w_k`
//!    is the anisotropy weight of the direction. Every edge flux is a pure function of the
//!    two cells, so the sender and the receiver compute the same whole number: the sum of all
//!    heights does not change by a single quantum. Neighbours outside the grid exchange
//!    nothing. A `removal` mask then takes `removal_rate * mask` of the debris away; the
//!    removed quanta are counted.
//!
//! So the mass is exact outside removal areas (plan 3.11). The flux of one cell is at most
//! its debris, so debris never becomes negative, and `rate * w <= 0.2` keeps a step from
//! overshooting. A slope at or below the talus angle does not move.
//!
//! Each step reads a 2-pixel ring (the flux of a neighbour needs that neighbour's debris after
//! weathering). Rows run in bands of `ops::par::BAND_ROWS`; every value is computed by the same
//! code in every band, so the bits do not depend on the thread count.

use crate::common::{D8, D8_LEN};
use terrane_core::error::NodeError;
use terrane_core::ops::par;

/// Quanta per metre of the integer kernel (about 15 micrometres).
pub const Q: f64 = 65536.0;

/// Largest magnitude of a quantised height (about 2^49 quanta, 8.6e9 m).
const MAX_Q: f64 = 5.6e14;

/// Metres to quanta (rounded, clamped; non-finite values give 0).
#[inline]
pub fn to_q(m: f64) -> i64 {
    if !m.is_finite() {
        return 0;
    }
    (m * Q).round().clamp(-MAX_Q, MAX_Q) as i64
}

/// Quanta to metres.
#[inline]
pub fn from_q(q: i64) -> f64 {
    q as f64 / Q
}

/// How bedrock turns into debris.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Slow weathering of the steep part.
    Talus,
    /// The whole excess collapses at once.
    Collapse,
}

/// Settings of the two-layer kernel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThermalCfg {
    /// Rest slope of debris (tan of the talus angle).
    pub talus: f64,
    /// Bedrock steeper than this (tan) weathers.
    pub cliff: f64,
    /// Fraction of the excess slope moved per step (0..0.2).
    pub rate: f64,
    /// Fraction of the bedrock excess that weathers per step (Talus mode).
    pub weather: f64,
    pub mode: Mode,
    /// Bedrock turns into debris; off: only the given debris moves.
    pub erode_bedrock: bool,
    /// 0..1: preference for `direction`.
    pub anisotropy: f64,
    /// Unit vector (east, north) of the preferred direction of motion.
    pub direction: [f64; 2],
    /// Fraction of the debris taken away per step where the removal mask is 1.
    pub removal_rate: f64,
}

impl ThermalCfg {
    /// Talus mode, bedrock weathering at the talus angle, no anisotropy, no removal.
    pub fn talus(talus_tan: f64, rate: f64) -> Self {
        ThermalCfg {
            talus: talus_tan,
            cliff: talus_tan,
            rate,
            weather: 0.5,
            mode: Mode::Talus,
            erode_bedrock: true,
            anisotropy: 0.0,
            direction: [1.0, 0.0],
            removal_rate: 0.0,
        }
    }
}

/// A grid of `w x h` cells of `px` metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    pub px: f64,
}

impl Grid {
    /// The grid of a region.
    pub fn of(r: terrane_core::region::Region) -> Self {
        Grid {
            w: r.w as usize,
            h: r.h as usize,
            px: r.px,
        }
    }
    pub fn len(&self) -> usize {
        self.w * self.h
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The two layers in quanta: bedrock surface and debris depth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layers {
    pub bed: Vec<i64>,
    pub deb: Vec<i64>,
}

impl Layers {
    /// Layers from a surface height and a debris depth (metres): `bed = h - deb`.
    pub fn from_surface(h: &[f32], deb: &[f32]) -> Self {
        let deb: Vec<i64> = deb.iter().map(|d| to_q(d.max(0.0) as f64)).collect();
        let bed = h
            .iter()
            .zip(&deb)
            .map(|(h, d)| to_q(*h as f64) - d)
            .collect();
        Layers { bed, deb }
    }

    /// Total of all heights in quanta (i128, no overflow).
    pub fn total(&self) -> i128 {
        self.bed
            .iter()
            .zip(&self.deb)
            .map(|(b, d)| *b as i128 + *d as i128)
            .sum()
    }

    /// Surface height of cell `i` in quanta.
    #[inline]
    pub fn surface(&self, i: usize) -> i64 {
        self.bed[i] + self.deb[i]
    }
}

/// Result of [`run`].
#[derive(Clone, Debug)]
pub struct Run {
    pub layers: Layers,
    /// Debris that left each cell, summed over the steps (quanta).
    pub flow: Vec<i64>,
    /// Quanta taken away by the removal mask.
    pub removed: i64,
}

/// Opposite D8 direction.
#[inline]
const fn opp(k: usize) -> usize {
    if k < 4 { (k + 2) % 4 } else { 4 + (k - 2) % 4 }
}

struct Pre {
    t: [f64; 8],
    c: [f64; 8],
    wr: [f64; 8],
}

fn pre(g: Grid, cfg: &ThermalCfg) -> Pre {
    let a = cfg.anisotropy.clamp(0.0, 1.0);
    let rate = cfg.rate.clamp(0.0, 0.2) / (1.0 + a);
    let mut p = Pre {
        t: [0.0; 8],
        c: [0.0; 8],
        wr: [0.0; 8],
    };
    for k in 0..8 {
        let d = g.px * D8_LEN[k];
        p.t[k] = cfg.talus.max(0.0) * d;
        p.c[k] = cfg.cliff.max(0.0) * d;
        let (dx, dy) = (D8[k].0 as f64 / D8_LEN[k], D8[k].1 as f64 / D8_LEN[k]);
        let dot = dx * cfg.direction[0] + dy * cfg.direction[1];
        p.wr[k] = rate * (1.0 + a * dot).max(0.0) * 0.5;
    }
    p
}

/// Talus drop `t[k]` (m) and weight `wr[k]` of the 8 neighbours of the one-layer relaxation
/// ([`relax`]) at slope `talus_tan` and `rate` on grid `g`, in `D8` order.
pub fn relax_weights(g: Grid, talus_tan: f64, rate: f64) -> ([f64; 8], [f64; 8]) {
    let p = pre(g, &ThermalCfg::talus(talus_tan, rate));
    (p.t, p.wr)
}

#[inline]
fn nb(g: Grid, x: usize, y: usize, k: usize) -> Option<usize> {
    let nx = x as i64 + D8[k].0 as i64;
    let ny = y as i64 + D8[k].1 as i64;
    if nx < 0 || ny < 0 || nx >= g.w as i64 || ny >= g.h as i64 {
        None
    } else {
        Some(ny as usize * g.w + nx as usize)
    }
}

/// Edge flux from a cell with surface `hi`, debris `di` and area weight `ai` to a neighbour
/// with surface `hj` in direction `k` (quanta).
#[inline]
fn flux(p: &Pre, k: usize, hi: i64, hj: i64, di: i64, ai: f32) -> i64 {
    if di <= 0 || ai <= 0.0 {
        return 0;
    }
    let e = from_q(hi - hj) - p.t[k];
    if e <= 0.0 {
        return 0;
    }
    let f = (p.wr[k] * ai as f64 * e * Q) as i64;
    f.min(di / 8)
}

/// One step of the two-layer kernel from `cur`; returns the next layers, the debris that left
/// each cell and the removed quanta.
pub fn step(
    g: Grid,
    cfg: &ThermalCfg,
    area: Option<&[f32]>,
    removal: Option<&[f32]>,
    cur: &Layers,
) -> (Layers, Vec<i64>, i64) {
    let p = pre(g, cfg);
    let w = g.w;
    let band = par::BAND_ROWS as usize;
    let a_of = |i: usize| area.map_or(1.0, |a| a[i]);
    // pass 1: weathering
    let deb1: Vec<i64> = if cfg.erode_bedrock {
        par::map_chunks(g.h, band, |rows| {
            let mut o = Vec::with_capacity(rows.len() * w);
            for y in rows {
                for x in 0..w {
                    let i = y * w + x;
                    let ai = a_of(i);
                    // the exposed bedrock above the neighbour's surface
                    let hc = cur.bed[i];
                    let mut ex = 0.0f64;
                    if ai > 0.0 {
                        for k in 0..8 {
                            if let Some(j) = nb(g, x, y, k) {
                                let e = from_q(hc - cur.surface(j)) - p.c[k];
                                if e > ex {
                                    ex = e;
                                }
                            }
                        }
                    }
                    let conv = if ex > 0.0 {
                        let m = match cfg.mode {
                            Mode::Talus => cfg.weather.clamp(0.0, 1.0) * ai as f64 * ex * 0.5,
                            Mode::Collapse => ai as f64 * ex * 0.5,
                        };
                        (m * Q) as i64
                    } else {
                        0
                    };
                    o.push(cur.deb[i] + conv);
                }
            }
            o
        })
        .concat()
    } else {
        cur.deb.clone()
    };
    // pass 2: debris flux and removal
    let rm = cfg.removal_rate.clamp(0.0, 1.0);
    let parts = par::map_chunks(g.h, band, |rows| {
        let n = rows.len() * w;
        let mut bed = Vec::with_capacity(n);
        let mut deb = Vec::with_capacity(n);
        let mut out_flow = Vec::with_capacity(n);
        let mut removed = 0i64;
        for y in rows {
            for x in 0..w {
                let i = y * w + x;
                let hi = cur.surface(i);
                let di = deb1[i];
                let ai = a_of(i);
                let mut out = 0i64;
                let mut inn = 0i64;
                for k in 0..8 {
                    if let Some(j) = nb(g, x, y, k) {
                        let hj = cur.surface(j);
                        out += flux(&p, k, hi, hj, di, ai);
                        inn += flux(&p, opp(k), hj, hi, deb1[j], a_of(j));
                    }
                }
                let mut d = di - out + inn;
                if rm > 0.0
                    && let Some(r) = removal
                {
                    let f = rm * r[i].clamp(0.0, 1.0) as f64;
                    if f > 0.0 && d > 0 {
                        let q = ((d as f64 * f) as i64).min(d);
                        d -= q;
                        removed = removed.saturating_add(q);
                    }
                }
                // the surface was bed + deb; weathering moved `deb1 - deb` from bed to deb
                bed.push(cur.bed[i] - (di - cur.deb[i]));
                deb.push(d);
                out_flow.push(out);
            }
        }
        (bed, deb, out_flow, removed)
    });
    let mut next = Layers {
        bed: Vec::with_capacity(g.len()),
        deb: Vec::with_capacity(g.len()),
    };
    let mut flow = Vec::with_capacity(g.len());
    let mut removed = 0i64;
    for (b, d, f, r) in parts {
        next.bed.extend_from_slice(&b);
        next.deb.extend_from_slice(&d);
        flow.extend_from_slice(&f);
        removed = removed.saturating_add(r);
    }
    (next, flow, removed)
}

/// `iterations` steps of the two-layer kernel. `cancel(i)` is called before every step.
pub fn run(
    g: Grid,
    cfg: &ThermalCfg,
    area: Option<&[f32]>,
    removal: Option<&[f32]>,
    init: Layers,
    iterations: u32,
    mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Run, NodeError> {
    check_len(g, init.bed.len(), "bed")?;
    check_len(g, init.deb.len(), "debris")?;
    if let Some(a) = area {
        check_len(g, a.len(), "area")?;
    }
    if let Some(r) = removal {
        check_len(g, r.len(), "removal")?;
    }
    let mut cur = init;
    let mut flow = vec![0i64; g.len()];
    let mut removed = 0i64;
    for i in 0..iterations {
        cancel(i)?;
        let (n, f, r) = step(g, cfg, area, removal, &cur);
        for (a, b) in flow.iter_mut().zip(&f) {
            *a = a.saturating_add(*b);
        }
        removed = removed.saturating_add(r);
        cur = n;
    }
    Ok(Run {
        layers: cur,
        flow,
        removed,
    })
}

fn check_len(g: Grid, n: usize, what: &str) -> Result<(), NodeError> {
    if n != g.len() {
        return Err(NodeError::Contract(format!(
            "thermal: {what} has {n} cells, grid {} x {}",
            g.w, g.h
        )));
    }
    Ok(())
}

/// One-layer float relaxation (all material moves): `iterations` Jacobi steps where cell `i`
/// sends `rate * area_i * (h_i - h_j - talus * d) / 2` to every lower neighbour `j` beyond the
/// talus slope. Reads a 1-pixel ring per step. Adds the material that left each cell to
/// `flow` (metres) when given.
#[allow(clippy::too_many_arguments)]
pub fn relax(
    g: Grid,
    h: &[f32],
    talus: f64,
    rate: f64,
    area: Option<&[f32]>,
    iterations: u32,
    mut flow: Option<&mut [f32]>,
    mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    check_len(g, h.len(), "height")?;
    let cfg = ThermalCfg::talus(talus, rate);
    let p = pre(g, &cfg);
    let w = g.w;
    let band = par::BAND_ROWS as usize;
    let mut cur = h.to_vec();
    for it in 0..iterations {
        cancel(it)?;
        let a_of = |i: usize| area.map_or(1.0, |a| a[i]);
        let c = &cur;
        let parts = par::map_chunks(g.h, band, |rows| {
            let mut o = Vec::with_capacity(rows.len() * w);
            let mut fo = Vec::with_capacity(rows.len() * w);
            for y in rows {
                for x in 0..w {
                    let i = y * w + x;
                    let hi = c[i] as f64;
                    let ai = a_of(i) as f64;
                    let mut out = 0.0f64;
                    let mut inn = 0.0f64;
                    for k in 0..8 {
                        if let Some(j) = nb(g, x, y, k) {
                            let hj = c[j] as f64;
                            let e = hi - hj - p.t[k];
                            if e > 0.0 && ai > 0.0 {
                                out += p.wr[k] * ai * e;
                            }
                            let e2 = hj - hi - p.t[opp(k)];
                            if e2 > 0.0 {
                                let aj = a_of(j) as f64;
                                if aj > 0.0 {
                                    inn += p.wr[opp(k)] * aj * e2;
                                }
                            }
                        }
                    }
                    o.push((hi - out + inn) as f32);
                    fo.push(out as f32);
                }
            }
            (o, fo)
        });
        let mut next = Vec::with_capacity(g.len());
        let mut k0 = 0usize;
        for (o, fo) in parts {
            if let Some(f) = flow.as_deref_mut() {
                for (a, b) in f[k0..k0 + fo.len()].iter_mut().zip(&fo) {
                    *a += *b;
                }
            }
            k0 += fo.len();
            next.extend_from_slice(&o);
        }
        cur = next;
    }
    Ok(cur)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ops::fmath;

    fn never(_: u32) -> Result<(), NodeError> {
        Ok(())
    }

    fn cone(n: usize, px: f64, slope: f64) -> Vec<f32> {
        let c = (n as f64 - 1.0) / 2.0;
        (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as f64, (i / n) as f64);
                let r = ((x - c) * (x - c) + (y - c) * (y - c)).sqrt() * px;
                ((c * px - r).max(0.0) * slope) as f32
            })
            .collect()
    }

    fn max_slope(g: Grid, h: &[i64]) -> f64 {
        let mut m = 0.0f64;
        for y in 0..g.h {
            for x in 0..g.w {
                for (k, len) in D8_LEN.iter().enumerate() {
                    if let Some(j) = nb(g, x, y, k) {
                        let s = from_q(h[y * g.w + x] - h[j]) / (g.px * len);
                        m = m.max(s);
                    }
                }
            }
        }
        m
    }

    #[test]
    fn quanta_round_trip() {
        assert_eq!(to_q(1.0), 65536);
        assert_eq!(from_q(to_q(-2.5)), -2.5);
        assert_eq!(to_q(f64::NAN), 0);
        assert!(to_q(1e30) > 0);
        for k in 0..8 {
            assert_eq!(opp(opp(k)), k);
            assert_eq!(D8[opp(k)], (-D8[k].0, -D8[k].1));
        }
    }

    #[test]
    fn cone_relaxes_to_the_talus_angle_with_exact_mass() {
        let n = 41;
        let g = Grid {
            w: n,
            h: n,
            px: 10.0,
        };
        let h = cone(n, 10.0, 1.7); // about 60 degrees
        let init = Layers::from_surface(&h, &vec![0.0; n * n]);
        let m0 = init.total();
        let talus = fmath::tan64(fmath::to_radians64(30.0));
        let cfg = ThermalCfg::talus(talus, 0.2);
        let r = run(g, &cfg, None, None, init, 1500, never).unwrap();
        assert_eq!(r.layers.total(), m0, "mass must be exact");
        assert_eq!(r.removed, 0);
        let surf: Vec<i64> = (0..n * n).map(|i| r.layers.surface(i)).collect();
        let s = max_slope(g, &surf);
        assert!(s <= talus * 1.05, "max slope {s} above the talus {talus}");
        assert!(
            s >= talus * 0.8,
            "max slope {s} far below the talus {talus}"
        );
        assert!(r.layers.deb.iter().all(|d| *d >= 0));
        assert!(r.flow.iter().any(|f| *f > 0));
    }

    #[test]
    fn no_bedrock_erosion_moves_only_debris() {
        let n = 21;
        let g = Grid {
            w: n,
            h: n,
            px: 1.0,
        };
        let h = cone(n, 1.0, 2.0);
        let mut cfg = ThermalCfg::talus(0.5, 0.2);
        cfg.erode_bedrock = false;
        // no debris: nothing moves
        let init = Layers::from_surface(&h, &vec![0.0; n * n]);
        let r = run(g, &cfg, None, None, init.clone(), 50, never).unwrap();
        assert_eq!(r.layers, init);
        // with a debris layer only the debris moves; the bedrock stays
        let d = vec![1.0f32; n * n];
        let init = Layers::from_surface(&h, &d);
        let m0 = init.total();
        let r = run(g, &cfg, None, None, init.clone(), 50, never).unwrap();
        assert_eq!(r.layers.bed, init.bed);
        assert_ne!(r.layers.deb, init.deb);
        assert_eq!(r.layers.total(), m0);
    }

    #[test]
    fn removal_and_area_masks() {
        let n = 21;
        let g = Grid {
            w: n,
            h: n,
            px: 1.0,
        };
        let h = cone(n, 1.0, 2.0);
        let cfg = ThermalCfg {
            removal_rate: 0.5,
            ..ThermalCfg::talus(0.5, 0.2)
        };
        let init = Layers::from_surface(&h, &vec![0.0; n * n]);
        let m0 = init.total();
        let rem: Vec<f32> = (0..n * n)
            .map(|i| if i % n < 5 { 1.0 } else { 0.0 })
            .collect();
        let r = run(g, &cfg, None, Some(&rem), init.clone(), 80, never).unwrap();
        assert!(r.removed > 0);
        assert_eq!(
            r.layers.total() + r.removed as i128,
            m0,
            "removed mass is counted"
        );
        // an area mask of zero stops everything
        let zero = vec![0.0f32; n * n];
        let r = run(g, &cfg, Some(&zero), None, init.clone(), 20, never).unwrap();
        assert_eq!(r.layers, init);
        // wrong sizes are contract errors
        assert!(run(g, &cfg, Some(&zero[..3]), None, init, 1, never).is_err());
    }

    #[test]
    fn collapse_and_anisotropy() {
        let n = 31;
        let g = Grid {
            w: n,
            h: n,
            px: 1.0,
        };
        let h = cone(n, 1.0, 3.0);
        let init = Layers::from_surface(&h, &vec![0.0; n * n]);
        let m0 = init.total();
        let cfg = ThermalCfg {
            mode: Mode::Collapse,
            anisotropy: 1.0,
            direction: [1.0, 0.0],
            ..ThermalCfg::talus(0.6, 0.2)
        };
        let r = run(g, &cfg, None, None, init, 60, never).unwrap();
        assert_eq!(r.layers.total(), m0);
        // the material moves east: the centre of mass shifts east
        let cx = |f: &dyn Fn(usize) -> i64| -> f64 {
            let (mut a, mut b) = (0.0f64, 0.0f64);
            for i in 0..n * n {
                a += (i % n) as f64 * f(i) as f64;
                b += f(i) as f64;
            }
            a / b
        };
        let s0 = Layers::from_surface(&h, &vec![0.0; n * n]);
        let before = cx(&|i| s0.surface(i));
        let after = cx(&|i| r.layers.surface(i));
        assert!(after > before + 0.1, "centre {before} -> {after}");
    }

    #[test]
    fn weathering_stops_under_debris() {
        // GP4b: Collapse with a removal mask once sank the terrain without limit (the excess was
        // measured on the surface, so buried rock kept weathering every step).
        let n = 31;
        let g = Grid {
            w: n,
            h: n,
            px: 1.0,
        };
        let h = cone(n, 1.0, 3.0);
        let init = Layers::from_surface(&h, &vec![0.0; n * n]);
        let lo = init.bed.iter().min().copied().unwrap();
        let hi = init.bed.iter().max().copied().unwrap();
        let rem = vec![0.5f32; n * n];
        for mode in [Mode::Collapse, Mode::Talus] {
            let cfg = ThermalCfg {
                mode,
                removal_rate: 0.2,
                anisotropy: 0.7,
                weather: 1.0,
                ..ThermalCfg::talus(0.7, 0.2)
            };
            let r = run(g, &cfg, None, Some(&rem), init.clone(), 1500, never).unwrap();
            for i in 0..n * n {
                let s = r.layers.surface(i);
                assert!(
                    s >= lo && s <= hi,
                    "{mode:?}: surface {s} outside {lo}..{hi}"
                );
                assert!(r.layers.deb[i] >= 0 && r.layers.deb[i] <= hi - lo);
            }
            // without removal the debris never gets thicker than the relief
            let r = run(
                g,
                &ThermalCfg {
                    removal_rate: 0.0,
                    ..cfg
                },
                None,
                None,
                init.clone(),
                1500,
                never,
            )
            .unwrap();
            assert!(
                r.layers.deb.iter().all(|d| *d >= 0 && *d <= hi - lo),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn same_bits_for_1_and_4_threads() {
        let n = 70;
        let g = Grid {
            w: n,
            h: n,
            px: 2.0,
        };
        let h = cone(n, 2.0, 2.0);
        let go = || {
            let init = Layers::from_surface(&h, &vec![0.5; n * n]);
            let cfg = ThermalCfg {
                anisotropy: 0.4,
                direction: [0.6, 0.8],
                ..ThermalCfg::talus(0.6, 0.15)
            };
            let r = run(g, &cfg, None, None, init, 30, never).unwrap();
            let f = relax(g, &h, 0.6, 0.15, None, 10, None, never).unwrap();
            (r.layers, r.flow, f)
        };
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let a = pool(1).install(go);
        let b = pool(4).install(go);
        assert_eq!(a.0, b.0);
        assert_eq!(a.1, b.1);
        assert_eq!(
            a.2.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            b.2.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn relax_lowers_slopes_and_keeps_volume() {
        let n = 31;
        let g = Grid {
            w: n,
            h: n,
            px: 1.0,
        };
        let h = cone(n, 1.0, 3.0);
        let mut flow = vec![0.0f32; n * n];
        let mut calls = 0;
        let o = relax(g, &h, 0.5, 0.2, None, 2000, Some(&mut flow), |_| {
            calls += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(calls, 2000);
        let s0: f64 = h.iter().map(|v| *v as f64).sum();
        let s1: f64 = o.iter().map(|v| *v as f64).sum();
        assert!((s0 - s1).abs() < 1e-3 * s0, "{s0} {s1}");
        let q: Vec<i64> = o.iter().map(|v| to_q(*v as f64)).collect();
        let ms = max_slope(g, &q);
        assert!(ms < 0.55, "max slope {ms}");
        assert!(flow.iter().any(|f| *f > 0.0));
        let res = relax(g, &h, 0.5, 0.2, None, 5, None, |i| {
            if i == 2 {
                Err(NodeError::Cancelled)
            } else {
                Ok(())
            }
        });
        assert!(matches!(res, Err(NodeError::Cancelled)));
    }
}
