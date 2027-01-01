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
//! weathering). Rows run in bands of `ops::par::BAND_ROWS`; all sums are sums of whole numbers, so
//! the result does not depend on the thread count.
//!
//! **Two forms, equal results.** [`run`] normally uses the fast form (`FastRun`): whole quanta
//! in `f64` (exact below 2^53), every edge computed once, in place. Values outside its limits (`fast_ok`; no
//! node makes such values) use the plain form `step_wide`, which the tests also use as the
//! reference.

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
        let n = h.len().min(deb.len());
        let deb = par::collect(deb.len(), |i| to_q(deb[i].max(0.0) as f64));
        let bed = par::collect(n, |i| to_q(h[i] as f64) - deb[i]);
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

/// One step of the two-layer kernel from `cur` in its plain form, for any values; returns the
/// next layers, the debris that left each cell and the removed quanta.
fn step_wide(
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
    if fast_ok(g, cfg, area, &init, iterations) {
        let mut f = FastRun::new(g, cfg, area, removal, init);
        for i in 0..iterations {
            cancel(i)?;
            f.step();
        }
        return Ok(f.finish());
    }
    run_wide(g, cfg, area, removal, init, iterations, cancel)
}

/// [`run`] in the plain form.
fn run_wide(
    g: Grid,
    cfg: &ThermalCfg,
    area: Option<&[f32]>,
    removal: Option<&[f32]>,
    init: Layers,
    iterations: u32,
    mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Run, NodeError> {
    let mut cur = init;
    let mut flow = vec![0i64; g.len()];
    let mut removed = 0i64;
    for i in 0..iterations {
        cancel(i)?;
        let (n, f, r) = step_wide(g, cfg, area, removal, &cur);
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

// ---- the fast form -------------------------------------------------------------------------

/// Largest magnitude of a layer in the fast form (2^50 quanta); debris is at most twice that.
const FAST_MAX: i64 = 1 << 50;
/// Most steps of the fast form: the summed flow of a cell then stays below 2^62.
const FAST_STEPS: u32 = 2048;
/// Rows per band.
const BAND: usize = par::BAND_ROWS as usize;
/// 2^52: adding it to a whole number below 2^52 puts the number in the low bits.
const TWO52: f64 = 4503599627370496.0;

/// True if the fast form gives the plain result. With weights of at most 1/8 and an area of at
/// most 1, no step makes a height above the highest surface or below the lowest bedrock, so
/// limits on the start hold for every step.
fn fast_ok(
    g: Grid,
    cfg: &ThermalCfg,
    area: Option<&[f32]>,
    init: &Layers,
    iterations: u32,
) -> bool {
    let p = pre(g, cfg);
    let drops = p.t.iter().chain(&p.c);
    !g.is_empty()
        && iterations <= FAST_STEPS
        && drops.into_iter().all(|t| t.is_finite() && *t >= 0.0)
        && p.wr.iter().all(|w| (0.0..=0.125).contains(w))
        && par::map_reduce(
            g.h as u32,
            |rows| {
                let r = rows.start as usize * g.w..rows.end as usize * g.w;
                let layers = init.bed[r.clone()].iter().zip(&init.deb[r.clone()]);
                // an area that is not a number counts as 0
                area.is_none_or(|a| a[r].iter().all(|a| a.is_nan() || *a <= 1.0))
                    && layers.into_iter().all(|(b, d)| {
                        (-FAST_MAX..=FAST_MAX).contains(b)
                            && (0..=2 * FAST_MAX).contains(d)
                            && b + d <= FAST_MAX
                    })
            },
            |a, b| a && b,
        )
}

/// The whole part of `0 <= v < 2^52`. Infinite stays infinite.
#[inline(always)]
fn whole(v: f64) -> f64 {
    let r = (v + TWO52) - TWO52;
    r - if r > v { 1.0 } else { 0.0 }
}

/// `v` where it is above 0, else 0 (also for NaN).
#[inline(always)]
fn pos(v: f64) -> f64 {
    if v > 0.0 { v } else { 0.0 }
}

#[inline(always)]
fn lower(a: f64, b: f64) -> f64 {
    if a < b { a } else { b }
}

/// Layers in the fast form. Every row has one cell of border on each side, and there is one
/// border row below and above: surface +inf, debris 0, so nothing crosses it.
struct FastRun<'a> {
    g: Grid,
    p: Pre,
    /// Weathering factor; `None`: the bedrock stays.
    weather: Option<f64>,
    removal_rate: f64,
    /// The weight depends on the direction.
    directed: bool,
    area: Option<&'a [f32]>,
    removal: Option<&'a [f32]>,
    /// Surface and debris depth in quanta. The bedrock is their difference.
    s: Vec<f64>,
    d: Vec<f64>,
    flow: Vec<i64>,
    removed: i64,
    halos: Vec<Halo>,
}

/// Old rows around a band: surface rows -2, -1, n, n + 1 and debris rows -1, n.
struct Halo {
    s: Vec<f64>,
    d: Vec<f64>,
}

/// One band of a step.
struct Band<'a> {
    s: &'a mut [f64],
    d: &'a mut [f64],
    flow: &'a mut [i64],
    halo: &'a Halo,
    removed: i64,
}

/// Values of one row after weathering: debris, an eighth of it (the most one edge can take) and
/// the area weight.
struct Row {
    d: Vec<f64>,
    eighth: Vec<f64>,
    area: Vec<f64>,
}

/// Signed flux of the edges from each cell of a row to the next row, N, NE and NW; above 0
/// it leaves the cell.
struct Up {
    n: Vec<f64>,
    ne: Vec<f64>,
    nw: Vec<f64>,
}

/// Row buffers of a worker: this row and the next, and the edges of two rows.
struct Work {
    row: [Row; 2],
    up: [Up; 2],
    east: Vec<f64>,
}

impl Work {
    fn new(p: usize) -> Self {
        let z = || vec![0.0f64; p];
        let row = || Row {
            d: z(),
            eighth: z(),
            area: z(),
        };
        let up = || Up {
            n: z(),
            ne: z(),
            nw: z(),
        };
        Work {
            row: [row(), row()],
            up: [up(), up()],
            east: z(),
        }
    }
}

/// Row `i` of a padded band of `n` rows, or its copy in the halo.
#[inline]
fn row_of<'a>(band: &'a [f64], halo: &'a [f64], ring: usize, p: usize, i: isize) -> &'a [f64] {
    let n = band.len() / p;
    if i < 0 {
        let k = (i + ring as isize) as usize;
        &halo[k * p..(k + 1) * p]
    } else if (i as usize) < n {
        &band[i as usize * p..(i as usize + 1) * p]
    } else {
        let k = ring + i as usize - n;
        &halo[k * p..(k + 1) * p]
    }
}

impl<'a> FastRun<'a> {
    fn new(
        g: Grid,
        cfg: &ThermalCfg,
        area: Option<&'a [f32]>,
        removal: Option<&'a [f32]>,
        init: Layers,
    ) -> Self {
        let p = g.w + 2;
        let pre = pre(g, cfg);
        let mut s = vec![f64::INFINITY; p * (g.h + 2)];
        let mut d = vec![0.0f64; p * (g.h + 2)];
        let mut rows: Vec<_> = s[p..]
            .chunks_mut(BAND * p)
            .zip(d[p..].chunks_mut(BAND * p))
            .zip(init.bed.chunks(BAND * g.w).zip(init.deb.chunks(BAND * g.w)))
            .collect();
        par::for_each_mut(
            &mut rows,
            || (),
            |_, _, ((s, d), (bed, deb))| {
                let old = bed.chunks_exact(g.w).zip(deb.chunks_exact(g.w));
                for ((s, d), (bed, deb)) in s.chunks_mut(p).zip(d.chunks_mut(p)).zip(old) {
                    for x in 0..g.w {
                        s[x + 1] = (bed[x] + deb[x]) as f64;
                        d[x + 1] = deb[x] as f64;
                    }
                }
            },
        );
        drop(rows);
        drop(init);
        let bands = g.h.div_ceil(BAND);
        FastRun {
            g,
            weather: cfg.erode_bedrock.then(|| match cfg.mode {
                // a factor that is not a number moves nothing, as in the plain form
                Mode::Talus => pos(cfg.weather.clamp(0.0, 1.0)),
                Mode::Collapse => 1.0,
            }),
            removal_rate: cfg.removal_rate.clamp(0.0, 1.0),
            directed: pre.wr.iter().any(|w| *w != pre.wr[0]),
            p: pre,
            area,
            removal,
            s,
            d,
            flow: vec![0i64; g.len()],
            removed: 0,
            halos: (0..bands)
                .map(|_| Halo {
                    s: vec![f64::INFINITY; 4 * p],
                    d: vec![0.0; 2 * p],
                })
                .collect(),
        }
    }

    fn step(&mut self) {
        let (w, h) = (self.g.w, self.g.h);
        let p = w + 2;
        // the old rows next to each band, because the bands change in place
        let (s, d) = (&self.s, &self.d);
        par::for_each_mut(
            &mut self.halos,
            || (),
            |_, b, halo| {
                let (y0, y1) = (b * BAND, ((b + 1) * BAND).min(h));
                if y0 > 0 {
                    // stored row `y + 1` is grid row `y`
                    halo.s[..2 * p].copy_from_slice(&s[(y0 - 1) * p..(y0 + 1) * p]);
                    halo.d[..p].copy_from_slice(&d[y0 * p..(y0 + 1) * p]);
                }
                if y1 < h {
                    halo.s[2 * p..].copy_from_slice(&s[(y1 + 1) * p..(y1 + 3) * p]);
                    halo.d[p..].copy_from_slice(&d[(y1 + 1) * p..(y1 + 2) * p]);
                }
            },
        );
        let mut bands: Vec<Band> = self.s[p..p * (h + 1)]
            .chunks_mut(BAND * p)
            .zip(self.d[p..p * (h + 1)].chunks_mut(BAND * p))
            .zip(self.flow.chunks_mut(BAND * w))
            .zip(&self.halos)
            .map(|(((s, d), flow), halo)| Band {
                s,
                d,
                flow,
                halo,
                removed: 0,
            })
            .collect();
        let k = BandStep {
            w,
            h,
            p: &self.p,
            weather: self.weather,
            area: self.area,
            removal: self.removal.filter(|_| self.removal_rate > 0.0),
            removal_rate: self.removal_rate,
        };
        let init = || Work::new(p);
        match (self.area.is_some(), self.directed) {
            (false, false) => par::for_each_mut(&mut bands, init, |w, i, b| {
                k.band::<false, false>(w, i * BAND, b)
            }),
            (true, false) => par::for_each_mut(&mut bands, init, |w, i, b| {
                k.band::<true, false>(w, i * BAND, b)
            }),
            (false, true) => par::for_each_mut(&mut bands, init, |w, i, b| {
                k.band::<false, true>(w, i * BAND, b)
            }),
            (true, true) => par::for_each_mut(&mut bands, init, |w, i, b| {
                k.band::<true, true>(w, i * BAND, b)
            }),
        }
        self.removed = bands
            .iter()
            .fold(self.removed, |a, b| a.saturating_add(b.removed));
    }

    fn finish(self) -> Run {
        let (w, p) = (self.g.w, self.g.w + 2);
        let (s, d) = (self.s, self.d);
        let at = |i: usize| (i / w + 1) * p + i % w + 1;
        let deb = par::collect(self.g.len(), |i| d[at(i)] as i64);
        drop(d);
        let bed = par::collect(self.g.len(), |i| s[at(i)] as i64 - deb[i]);
        Run {
            layers: Layers { bed, deb },
            flow: self.flow,
            removed: self.removed,
        }
    }
}

/// The constants of one step.
struct BandStep<'a> {
    w: usize,
    h: usize,
    p: &'a Pre,
    weather: Option<f64>,
    area: Option<&'a [f32]>,
    removal: Option<&'a [f32]>,
    removal_rate: f64,
}

impl BandStep<'_> {
    /// One step of the band that starts at grid row `y0`. Row by row: weather the next row, then
    /// the edges to it, then write this row.
    fn band<const AREA: bool, const DIR: bool>(&self, wk: &mut Work, y0: usize, b: &mut Band) {
        let w = self.w;
        let p = w + 2;
        let n = (b.s.len() / p) as isize;
        self.weather_row::<AREA>(&mut wk.row[1], y0, b, -1);
        for i in -1..n {
            wk.row.swap(0, 1);
            wk.up.swap(0, 1);
            self.weather_row::<AREA>(&mut wk.row[1], y0, b, i + 1);
            let here = row_of(b.s, &b.halo.s, 2, p, i);
            let next = row_of(b.s, &b.halo.s, 2, p, i + 1);
            let [r, rn] = &wk.row;
            let up = &mut wk.up[1];
            self.edges::<AREA, DIR>(1, here, next, r, rn, 0, 0, &mut up.n);
            self.edges::<AREA, DIR>(4, here, next, r, rn, 0, 1, &mut up.ne);
            self.edges::<AREA, DIR>(5, here, next, r, rn, 1, 0, &mut up.nw);
            if i < 0 {
                continue;
            }
            self.edges::<AREA, DIR>(0, here, here, r, r, 0, 1, &mut wk.east);
            let i = i as usize;
            let s = &mut b.s[i * p + 1..][..w];
            let d = &mut b.d[i * p + 1..][..w];
            let flow = &mut b.flow[i * w..][..w];
            let d1 = &r.d[1..][..w];
            let [below, up] = &wk.up;
            let (ea, eb) = (&wk.east[1..][..w], &wk.east[..w]);
            let (na, nb) = (&up.n[1..][..w], &below.n[1..][..w]);
            let (nea, neb) = (&up.ne[1..][..w], &below.ne[..w]);
            // the NW edge of cell x is stored at the place of its upper end, x - 1
            let (nwa, nwb) = (&up.nw[..w], &below.nw[1..][..w]);
            for x in 0..w {
                let net = (ea[x] - eb[x]) + (na[x] - nb[x]) + (nea[x] - neb[x]) + (nwa[x] - nwb[x]);
                let out = pos(ea[x])
                    + pos(-eb[x])
                    + pos(na[x])
                    + pos(-nb[x])
                    + pos(nea[x])
                    + pos(-neb[x])
                    + pos(nwa[x])
                    + pos(-nwb[x]);
                s[x] -= net;
                d[x] = d1[x] - net;
                // a whole f64 below 2^52 as i64
                flow[x] += (out + TWO52).to_bits() as i64 - TWO52.to_bits() as i64;
            }
            if let Some(r) = self.removal {
                let r = &r[(y0 + i) * w..][..w];
                // 2^10 cells of at most 2^51 quanta stay below 2^62
                for ((s, d), r) in s
                    .chunks_mut(1024)
                    .zip(d.chunks_mut(1024))
                    .zip(r.chunks(1024))
                {
                    let mut sum = 0i64;
                    for ((s, d), r) in s.iter_mut().zip(d.iter_mut()).zip(r) {
                        let f = pos(self.removal_rate * r.clamp(0.0, 1.0) as f64);
                        let q = whole(*d * f);
                        *s -= q;
                        *d -= q;
                        sum += (q + TWO52).to_bits() as i64 - TWO52.to_bits() as i64;
                    }
                    b.removed = b.removed.saturating_add(sum);
                }
            }
        }
    }

    /// Weathers row `i` of the band into `o`. Rows outside the grid give no debris.
    fn weather_row<const AREA: bool>(&self, o: &mut Row, y0: usize, b: &Band, i: isize) {
        let w = self.w;
        let p = w + 2;
        let y = y0 as isize + i;
        if y < 0 || y >= self.h as isize {
            o.d.fill(0.0);
            o.eighth.fill(0.0);
            o.area.fill(0.0);
            return;
        }
        let d = &row_of(b.d, &b.halo.d, 1, p, i)[1..][..w];
        let od = &mut o.d[1..][..w];
        let oa = &mut o.area[1..][..w];
        if let (true, Some(a)) = (AREA, self.area) {
            for (o, a) in oa.iter_mut().zip(&a[y as usize * w..][..w]) {
                *o = pos(*a as f64);
            }
        }
        if let Some(wea) = self.weather {
            let row = |i| row_of(b.s, &b.halo.s, 2, p, i);
            let (u, c, l) = (row(i + 1), row(i), row(i - 1));
            let (u0, u1, u2) = (&u[..w], &u[1..][..w], &u[2..][..w]);
            let (c0, c1, c2) = (&c[..w], &c[1..][..w], &c[2..][..w]);
            let (l0, l1, l2) = (&l[..w], &l[1..][..w], &l[2..][..w]);
            // the lowest neighbour gives the largest excess, for each of the two distances
            let (c4, c8) = (self.p.c[0], self.p.c[4]);
            for x in 0..w {
                let bed = c1[x] - d[x];
                let a = lower(lower(u1[x], l1[x]), lower(c0[x], c2[x]));
                let q = lower(lower(u0[x], u2[x]), lower(l0[x], l2[x]));
                let e1 = (bed - a) * (1.0 / Q) - c4;
                let e2 = (bed - q) * (1.0 / Q) - c8;
                let e = pos(if e1 > e2 { e1 } else { e2 });
                let m = if AREA { wea * oa[x] * e } else { wea * e };
                od[x] = d[x] + whole(m * 0.5 * Q);
            }
        } else {
            od.copy_from_slice(d);
        }
        for (e, d) in o.eighth[1..][..w].iter_mut().zip(&*od) {
            *e = whole(*d * 0.125);
        }
    }

    /// Signed flux of the edges from cell `x + xa` of row `a` to cell `x + xb` of row `b` in
    /// direction `k`: above 0 it goes from `a` to `b`.
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    fn edges<const AREA: bool, const DIR: bool>(
        &self,
        k: usize,
        sa: &[f64],
        sb: &[f64],
        a: &Row,
        b: &Row,
        xa: usize,
        xb: usize,
        o: &mut [f64],
    ) {
        let m = self.w + 1;
        let (t, wa, wb) = (self.p.t[k], self.p.wr[k], self.p.wr[opp(k)]);
        let (sa, sb, o) = (&sa[xa..][..m], &sb[xb..][..m], &mut o[..m]);
        let (ga, gb) = (&a.eighth[xa..][..m], &b.eighth[xb..][..m]);
        let (aa, ab) = (&a.area[xa..][..m], &b.area[xb..][..m]);
        for x in 0..m {
            let df = (sa[x] - sb[x]) * (1.0 / Q);
            let from_a = df > 0.0;
            let e = pos(df.abs() - t);
            let mut wt = wa;
            if DIR {
                wt = if from_a { wa } else { wb };
            }
            if AREA {
                wt *= if from_a { aa[x] } else { ab[x] };
            }
            // a border cell is never lower, and it has nothing to give: the limit there is 0
            let most = if from_a { ga[x] } else { gb[x] };
            let f = lower(whole(wt * e * Q), most);
            o[x] = if from_a { f } else { -f };
        }
    }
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
    flow: Option<&mut [f32]>,
    cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    check_len(g, h.len(), "height")?;
    relax_steps(g, h, talus, rate, area, None, iterations, flow, cancel)
}

/// The steps of [`relax`]. With a `floor`, only cells above their floor send, and after every
/// step `h = max(h, floor)`.
///
/// Every edge is computed once. The sums of a cell add its edges in [`D8`] order, so the floats
/// round as in the plain loop over the 8 neighbours.
#[allow(clippy::too_many_arguments)]
pub(crate) fn relax_steps(
    g: Grid,
    h: &[f32],
    talus: f64,
    rate: f64,
    area: Option<&[f32]>,
    floor: Option<&[f32]>,
    iterations: u32,
    mut flow: Option<&mut [f32]>,
    mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Vec<f32>, NodeError> {
    let p = pre(g, &ThermalCfg::talus(talus, rate));
    let w = g.w;
    let mut cur = h.to_vec();
    let mut halo = RowHalo::new(g);
    for it in 0..iterations {
        cancel(it)?;
        if g.is_empty() {
            continue;
        }
        halo.fill(&cur);
        let mut flows = flow
            .as_deref_mut()
            .map(|f| f[..g.len()].chunks_mut(BAND * w));
        let mut bands: Vec<_> = cur
            .chunks_mut(BAND * w)
            .map(|c| (c, flows.as_mut().and_then(|f| f.next())))
            .collect();
        let k = RelaxStep {
            g,
            p: &p,
            area,
            floor,
        };
        par::for_each_mut(
            &mut bands,
            || RelaxWork::new(w + 2),
            |wk, b, (c, f)| k.band(wk, b * BAND, c, f.as_deref_mut(), halo.of(b)),
        );
    }
    Ok(cur)
}

/// Copies of the old rows below and above each band, for loops that write in place.
pub(crate) struct RowHalo {
    w: usize,
    rows: Vec<f32>,
}

impl RowHalo {
    pub(crate) fn new(g: Grid) -> Self {
        RowHalo {
            w: g.w,
            rows: vec![f32::NAN; 2 * g.w * g.h.div_ceil(BAND)],
        }
    }

    /// Takes the rows of `c`.
    pub(crate) fn fill(&mut self, c: &[f32]) {
        let w = self.w;
        for (b, (r, band)) in self
            .rows
            .chunks_exact_mut(2 * w)
            .zip(c.chunks(BAND * w))
            .enumerate()
        {
            let (y0, n) = (b * BAND * w, band.len());
            if b > 0 {
                r[..w].copy_from_slice(&c[y0 - w..y0]);
            }
            if y0 + n < c.len() {
                r[w..].copy_from_slice(&c[y0 + n..][..w]);
            }
        }
    }

    /// The rows below and above band `b`. Rows outside the grid are NaN.
    pub(crate) fn of(&self, b: usize) -> [&[f32]; 2] {
        let (below, above) = self.rows[2 * b * self.w..][..2 * self.w].split_at(self.w);
        [below, above]
    }
}

/// Material that an edge carries: `to` from the cell of the edge to its neighbour, `back` the
/// other way.
struct Edge {
    to: Vec<f64>,
    back: Vec<f64>,
}

/// Weight of a cell that sends nothing. All real weights are 0 or more.
const NO_SEND: f64 = -1.0;

/// Row buffers of [`RelaxStep::band`], with one cell of border on each side (height NaN, so
/// every comparison with it is false).
struct RelaxWork {
    /// Height and weight of this row and the next; [`NO_SEND`] where a cell sends nothing.
    row: [[Vec<f64>; 2]; 2],
    /// Edges N, NE and NW of the row below and of this row.
    up: [[Edge; 3]; 2],
    east: Edge,
}

impl RelaxWork {
    fn new(p: usize) -> Self {
        let edge = || Edge {
            to: vec![0.0; p],
            back: vec![0.0; p],
        };
        let row = || [vec![f64::NAN; p], vec![NO_SEND; p]];
        let up = || [edge(), edge(), edge()];
        RelaxWork {
            row: [row(), row()],
            up: [up(), up()],
            east: edge(),
        }
    }
}

struct RelaxStep<'a> {
    g: Grid,
    p: &'a Pre,
    area: Option<&'a [f32]>,
    floor: Option<&'a [f32]>,
}

impl RelaxStep<'_> {
    /// One step of the band `c` that starts at row `y0`, in place.
    fn band(
        &self,
        wk: &mut RelaxWork,
        y0: usize,
        c: &mut [f32],
        mut flow: Option<&mut [f32]>,
        [below, above]: [&[f32]; 2],
    ) {
        let w = self.g.w;
        let n = c.len() / w;
        self.load(&mut wk.row[1], below, y0.wrapping_sub(1));
        for i in 0..=n {
            // the edges from row `i - 1` to row `i`, then row `i - 1` itself
            wk.row.swap(0, 1);
            let next = if i < n { &c[i * w..][..w] } else { above };
            self.load(&mut wk.row[1], next, y0 + i);
            wk.up.swap(0, 1);
            let [r, rn] = &wk.row;
            let [e_n, e_ne, e_nw] = &mut wk.up[1];
            self.edges(0, r, rn, 0, 0, e_n);
            self.edges(4, r, rn, 0, 1, e_ne);
            self.edges(4, r, rn, 1, 0, e_nw);
            if i == 0 {
                continue;
            }
            self.edges(0, r, r, 0, 1, &mut wk.east);
            let y = i - 1;
            let hi = &r[0][1..][..w];
            let [[sn, sne, snw], [nn, ne, nw]] = &wk.up;
            let e = &wk.east;
            // the edge of each direction, and its end at the cell: E, N, W, S, NE, NW, SW, SE
            let out: [&[f64]; 8] = [
                &e.to[1..][..w],
                &nn.to[1..][..w],
                &e.back[..w],
                &sn.back[1..][..w],
                &ne.to[1..][..w],
                &nw.to[..w],
                &sne.back[..w],
                &snw.back[1..][..w],
            ];
            let inn: [&[f64]; 8] = [
                &e.back[1..][..w],
                &nn.back[1..][..w],
                &e.to[..w],
                &sn.to[1..][..w],
                &ne.back[1..][..w],
                &nw.back[..w],
                &sne.to[..w],
                &snw.to[1..][..w],
            ];
            #[inline(always)]
            fn sum(v: &[&[f64]; 8], x: usize) -> f64 {
                v[0][x] + v[1][x] + v[2][x] + v[3][x] + v[4][x] + v[5][x] + v[6][x] + v[7][x]
            }
            let o = &mut c[y * w..][..w];
            for x in 0..w {
                o[x] = (hi[x] - sum(&out, x) + sum(&inn, x)) as f32;
            }
            if let Some(f) = flow.as_deref_mut() {
                for (x, f) in f[y * w..][..w].iter_mut().enumerate() {
                    *f += sum(&out, x) as f32;
                }
            }
            if let Some(fl) = self.floor {
                for (v, f) in o.iter_mut().zip(&fl[(y0 + y) * w..][..w]) {
                    *v = if *v < *f { *f } else { *v };
                }
            }
        }
    }

    /// Height and weight of grid row `y` with the heights `h`. A row outside the grid is all NaN.
    fn load(&self, [oh, os]: &mut [Vec<f64>; 2], h: &[f32], y: usize) {
        let w = self.g.w;
        let (oh, os) = (&mut oh[1..][..w], &mut os[1..][..w]);
        for (o, h) in oh.iter_mut().zip(h) {
            *o = *h as f64;
        }
        if y >= self.g.h {
            os.fill(NO_SEND);
            return;
        }
        // all directions have the same weight
        let wr = self.p.wr[0];
        match self.area {
            Some(a) => {
                for (o, a) in os.iter_mut().zip(&a[y * w..][..w]) {
                    *o = if *a > 0.0 { wr * *a as f64 } else { NO_SEND };
                }
            }
            None => os.fill(wr),
        }
        if let Some(fl) = self.floor {
            for ((o, h), f) in os.iter_mut().zip(h).zip(&fl[y * w..][..w]) {
                *o = if *h > *f { *o } else { NO_SEND };
            }
        }
    }

    /// The edges from cell `x + xa` of row `a` to cell `x + xb` of row `b`; direction `k` gives the length.
    #[inline(always)]
    fn edges(
        &self,
        k: usize,
        [ha, sa]: &[Vec<f64>; 2],
        [hb, sb]: &[Vec<f64>; 2],
        xa: usize,
        xb: usize,
        o: &mut Edge,
    ) {
        let m = self.g.w + 1;
        let t = self.p.t[k];
        let (ha, sa) = (&ha[xa..][..m], &sa[xa..][..m]);
        let (hb, sb) = (&hb[xb..][..m], &sb[xb..][..m]);
        let (to, back) = (&mut o.to[..m], &mut o.back[..m]);
        for x in 0..m {
            let d = ha[x] - hb[x];
            let (e, f) = (d - t, -d - t);
            // a weight that is not a number counts, as in the plain loop
            to[x] = if (e > 0.0) & (sa[x] != NO_SEND) {
                sa[x] * e
            } else {
                0.0
            };
            back[x] = if (f > 0.0) & (sb[x] != NO_SEND) {
                sb[x] * f
            } else {
                0.0
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::eval::threads::EvalPool;
    use terrane_core::ops::fmath;

    /// Small random numbers for the comparisons of old and new loops.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }
        fn pick<T: Copy>(&mut self, v: &[T]) -> T {
            v[self.below(v.len())]
        }
        /// Values of `f`; about one in `odd` comes from `special`.
        fn map(
            &mut self,
            n: usize,
            odd: usize,
            special: &[f32],
            f: impl Fn(f64) -> f32,
        ) -> Vec<f32> {
            (0..n)
                .map(|_| {
                    if odd > 0 && self.below(odd) == 0 {
                        self.pick(special)
                    } else {
                        f(self.unit())
                    }
                })
                .collect()
        }
        fn grid(&mut self) -> Grid {
            Grid {
                w: self.pick(&[1, 2, 3, 7, 31, 64, 65]),
                h: self.pick(&[1, 2, 31, 32, 33, 34, 64, 65, 97]),
                px: self.pick(&[0.25, 1.0, 7.3, 64.0]),
            }
        }
        /// Heights: rough, smooth, flat with -0.0, or with very large and non-finite values.
        fn heights(&mut self, g: Grid) -> Vec<f32> {
            let n = g.len();
            let k = g.px * self.pick(&[0.5, 3.0, 20.0]);
            match self.below(4) {
                0 => self.map(n, 0, &[], |u| (u * k) as f32),
                1 => {
                    let (a, b) = (self.unit() * 0.3, self.unit() * 0.3);
                    (0..n)
                        .map(|i| {
                            let (x, y) = ((i % g.w) as f64, (i / g.w) as f64);
                            ((fmath::sin64(x * a) + fmath::cos64(y * b)) * 8.0 * k) as f32
                        })
                        .collect()
                }
                2 => self.map(n, 2, &[0.0, -0.0, 1.0, -3.5], |_| -0.0),
                _ => self.map(
                    n,
                    9,
                    &[
                        1e30,
                        -1e30,
                        8.5e9,
                        -8.5e9,
                        f32::NAN,
                        -f32::NAN,
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                        1e-42,
                        -0.0,
                    ],
                    |u| (u * k) as f32,
                ),
            }
        }
    }

    fn pools() -> Vec<EvalPool> {
        [1, 2, 4, 7]
            .map(|t| EvalPool::new("test", t, 0).unwrap())
            .into()
    }

    /// [`relax`] as one loop over the 8 neighbours of each cell: the reference.
    #[allow(clippy::too_many_arguments)]
    fn relax_plain(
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

    /// `relax_floored` with the weights made again in every step: the reference.
    #[allow(clippy::too_many_arguments)]
    fn relax_floored_plain(
        g: Grid,
        h: &[f32],
        talus: f64,
        rate: f64,
        area: Option<&[f32]>,
        iterations: u32,
        floor: &[f32],
        mut flow: Option<&mut [f32]>,
        mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
    ) -> Result<Vec<f32>, NodeError> {
        let mut cur = h.to_vec();
        for it in 0..iterations {
            let wgt: Vec<f32> = (0..cur.len())
                .map(|i| {
                    if cur[i] > floor[i] {
                        area.map_or(1.0, |a| a[i])
                    } else {
                        0.0
                    }
                })
                .collect();
            cur = relax_plain(
                g,
                &cur,
                talus,
                rate,
                Some(&wgt),
                1,
                flow.as_deref_mut(),
                |_| cancel(it),
            )?;
            crate::common::clamp_to_floor(&mut cur, floor);
        }
        Ok(cur)
    }

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|v| v.to_bits()).collect()
    }

    /// The relaxation with each edge once gives the bits of the plain loop, with and without
    /// an area, a floor and a flow map, for 1, 2, 4 and 7 threads.
    #[test]
    fn relax_equals_the_plain_loop() {
        let pools = pools();
        let mut r = Rng(2);
        let odd = [0.0, -0.0, -1.0, f32::NAN, -f32::NAN, f32::INFINITY, 1e-42];
        for case in 0..400usize {
            let g = r.grid();
            let n = g.len();
            let h = r.heights(g);
            let a = r.map(n, 6, &odd, |u| u as f32);
            let u = r.pick(&[0.0, 0.5, 4.0]) * g.px as f32;
            let floor: Vec<f32> = (0..n)
                .map(|i| match r.below(12) {
                    0 => f32::NAN,
                    1 => f32::NEG_INFINITY,
                    2 => h[i] + u,
                    3 => -0.0,
                    _ => h[i] - u * r.unit() as f32,
                })
                .collect();
            let f0 = r.map(n, 5, &[-0.0, 1e-42, -3.0], |u| u as f32);
            let area = (case & 1 != 0).then_some(&a[..]);
            let floor = (case & 2 != 0).then_some(&floor[..]);
            let talus = r.pick(&[0.0, 0.1, 0.65, 2.0, f64::NAN, f64::INFINITY]);
            let rate = r.pick(&[0.0, 0.01, 0.2, 0.9, f64::NAN]);
            let it = r.below(7) as u32;
            let mut f1 = f0.clone();
            let f = (case & 4 != 0).then_some(&mut f1[..]);
            let old = match floor {
                Some(fl) => relax_floored_plain(g, &h, talus, rate, area, it, fl, f, never),
                None => relax_plain(g, &h, talus, rate, area, it, f, never),
            }
            .unwrap();
            for p in &pools {
                let mut f2 = f0.clone();
                let f = (case & 4 != 0).then_some(&mut f2[..]);
                let new = p
                    .install(|| {
                        crate::common::relax_with_floor(
                            g, &h, talus, rate, area, it, floor, f, never,
                        )
                    })
                    .unwrap();
                let what = format!(
                    "case {case}, {g:?}, talus {talus}, rate {rate}, {it} steps, {} threads",
                    p.threads()
                );
                // Rust does not say which NaN the sum of two NaN is, and a rate that is not a
                // number makes such sums. Any NaN is right there; the nodes never use one.
                let bits = |v: &[f32]| -> Vec<u32> {
                    let one = |v: &f32| if v.is_nan() { f32::NAN } else { *v }.to_bits();
                    if rate.is_nan() {
                        v.iter().map(one).collect()
                    } else {
                        bits(v)
                    }
                };
                assert!(bits(&new) == bits(&old), "height: {what}");
                assert!(bits(&f2) == bits(&f1), "flow: {what}");
            }
        }
    }

    /// Time of the plain and the new relaxation (run by hand, one thread), as `talus_speed`.
    #[test]
    #[ignore]
    fn relax_speed() {
        let n = 1024;
        let g = Grid {
            w: n,
            h: n,
            px: 16.0,
        };
        let mut r = Rng(5);
        let h = r.map(n * n, 0, &[], |u| (u * 30.0) as f32);
        let a = r.map(n * n, 0, &[], |u| u as f32);
        let fl: Vec<f32> = h.iter().map(|h| h - 2.0).collect();
        let pool = EvalPool::new("test", 1, 0).unwrap();
        let ns = |t: std::time::Instant| t.elapsed().as_nanos() as f64 / (n * n) as f64 / 8.0;
        pool.install(|| {
            for _ in 0..2 {
                let t = std::time::Instant::now();
                let x = relax_plain(g, &h, 0.5, 0.2, Some(&a), 8, None, never).unwrap();
                let t1 = ns(t);
                let t = std::time::Instant::now();
                let y = relax(g, &h, 0.5, 0.2, Some(&a), 8, None, never).unwrap();
                let t2 = ns(t);
                assert!(bits(&x) == bits(&y));
                let t = std::time::Instant::now();
                let x =
                    relax_floored_plain(g, &h, 0.5, 0.2, Some(&a), 8, &fl, None, never).unwrap();
                let t3 = ns(t);
                let t = std::time::Instant::now();
                let y = relax_steps(g, &h, 0.5, 0.2, Some(&a), Some(&fl), 8, None, never).unwrap();
                let t4 = ns(t);
                assert!(bits(&x) == bits(&y));
                println!(
                    "relax {t1:.1} -> {t2:.1}, with a floor {t3:.1} -> {t4:.1} ns per cell and step"
                );
            }
        });
    }

    /// The fast form gives the plain form's whole numbers for all mixes of mode, area,
    /// removal and anisotropy, sizes around the band height and 1, 2, 4 and 7 threads.
    #[test]
    fn fast_form_equals_the_plain_form() {
        let pools = pools();
        let mut r = Rng(1);
        let mut moved = 0;
        for case in 0..480usize {
            let g = r.grid();
            let n = g.len();
            let h = r.heights(g);
            let deb = match r.below(3) {
                0 => vec![0.0; n],
                1 => r.map(n, 5, &[0.0, -1.0, f32::NAN, 1e30], |u| (u * 4.0) as f32),
                _ => vec![0.3; n],
            };
            let a = r.map(n, 4, &[0.0, 1.0, -1.0, -0.0, f32::NAN], |u| u as f32);
            let m = r.map(n, 4, &[0.0, 1.0, -1.0, 2.0, f32::NAN], |u| u as f32);
            let angle = r.unit() * 6.3;
            let talus = r.pick(&[0.0, 0.1, 0.65, 2.0]);
            let cfg = ThermalCfg {
                talus,
                cliff: talus * r.pick(&[1.0, 1.0, 1.7]),
                rate: r.pick(&[0.0, 0.01, 0.15, 0.2, 0.9]),
                weather: r.pick(&[0.0, 0.3, 0.5, 1.0, 2.0, f64::NAN]),
                mode: if case & 1 == 0 {
                    Mode::Talus
                } else {
                    Mode::Collapse
                },
                erode_bedrock: r.below(4) > 0,
                anisotropy: if case & 2 == 0 {
                    0.0
                } else {
                    r.pick(&[0.2, 1.0])
                },
                direction: [fmath::cos64(angle), fmath::sin64(angle)],
                removal_rate: r.pick(&[0.0, 0.37, 1.0]),
            };
            let area = (case & 4 != 0).then_some(&a[..]);
            let removal = (case & 8 != 0).then_some(&m[..]);
            let init = Layers::from_surface(&h, &deb);
            let steps = 1 + r.below(12) as u32;
            assert!(fast_ok(g, &cfg, area, &init, steps), "case {case}");
            let old = run_wide(g, &cfg, area, removal, init.clone(), steps, never).unwrap();
            moved += old.flow.iter().any(|f| *f > 0) as usize;
            for p in &pools {
                let new =
                    p.install(|| run(g, &cfg, area, removal, init.clone(), steps, never).unwrap());
                let what = format!("case {case}, {g:?}, {cfg:?}, {} threads", p.threads());
                assert_eq!(new.layers, old.layers, "{what}");
                assert_eq!(new.flow, old.flow, "{what}");
                assert_eq!(new.removed, old.removed, "{what}");
            }
        }
        assert!(moved > 200, "only {moved} cases moved debris");
    }

    /// Values past the limits of the fast form take the plain form.
    #[test]
    fn values_past_the_limits_take_the_plain_form() {
        let g = Grid {
            w: 3,
            h: 2,
            px: 1.0,
        };
        let cfg = ThermalCfg::talus(0.5, 0.2);
        let ok = Layers {
            bed: vec![FAST_MAX, -FAST_MAX, 0, 5, 6, 7],
            deb: vec![0, 2 * FAST_MAX, 0, 1, 2, 3],
        };
        let limits = |cfg: &ThermalCfg, a: Option<&[f32]>, l: &Layers, n| fast_ok(g, cfg, a, l, n);
        assert!(limits(
            &cfg,
            Some(&[1.0, f32::NAN, 0., 0., 0., 0.]),
            &ok,
            2048
        ));
        let (old, new) = (
            run_wide(g, &cfg, None, None, ok.clone(), 40, never).unwrap(),
            run(g, &cfg, None, None, ok.clone(), 40, never).unwrap(),
        );
        assert_eq!(
            (new.layers, new.flow, new.removed),
            (old.layers, old.flow, old.removed)
        );
        assert!(!limits(&cfg, None, &ok, 2049));
        assert!(!limits(&cfg, Some(&[1.5, 0., 0., 0., 0., 0.]), &ok, 1));
        for (i, b, d) in [(0, 1i64, FAST_MAX), (1, -FAST_MAX - 1, 0), (2, 0, -1)] {
            let mut l = ok.clone();
            (l.bed[i], l.deb[i]) = (b, d);
            assert!(!limits(&cfg, None, &l, 1));
        }
        for bad in [
            ThermalCfg {
                talus: f64::INFINITY,
                ..cfg
            },
            ThermalCfg {
                anisotropy: 1.0,
                direction: [9.0, 0.0],
                ..cfg
            },
            ThermalCfg {
                rate: f64::NAN,
                ..cfg
            },
        ] {
            assert!(!limits(&bad, None, &ok, 1));
        }
        // a debris depth below 0 and an area above 1 still run
        let l = Layers {
            bed: vec![900_000, 0, 70, 5, -600_000, 7],
            deb: vec![80_000, 20, -9, 1, 2, 3],
        };
        let a = [3.0f32; 6];
        let r = run(g, &cfg, Some(&a), None, l.clone(), 9, never).unwrap();
        let o = run_wide(g, &cfg, Some(&a), None, l, 9, never).unwrap();
        assert_eq!((r.layers, r.flow), (o.layers, o.flow));
    }

    /// Time of the plain and the fast form (run by hand, one thread):
    /// `cargo test --release -p terrane-pack-erosion talus_speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn talus_speed() {
        let n = 1024;
        let g = Grid {
            w: n,
            h: n,
            px: 16.0,
        };
        let h: Vec<f32> = (0..n * n)
            .map(|i| {
                let (x, y) = ((i % n) as f32, (i / n) as f32);
                800.0
                    + 300.0 * fmath::sin(x * 0.021) * fmath::cos(y * 0.017)
                    + 40.0 * fmath::sin(x * 0.13 + y * 0.07)
            })
            .collect();
        let half = vec![0.5f32; n * n];
        let steps = 20;
        let pool = EvalPool::new("test", 1, 0).unwrap();
        for (what, cfg, area, removal) in [
            ("plain", ThermalCfg::talus(0.65, 0.15), None, None),
            (
                "area, removal, anisotropy",
                ThermalCfg {
                    anisotropy: 0.5,
                    removal_rate: 0.1,
                    ..ThermalCfg::talus(0.65, 0.15)
                },
                Some(&half[..]),
                Some(&half[..]),
            ),
        ] {
            for _ in 0..2 {
                let init = Layers::from_surface(&h, &vec![0.0; n * n]);
                pool.install(|| {
                    let t = std::time::Instant::now();
                    let a = run_wide(g, &cfg, area, removal, init.clone(), steps, never).unwrap();
                    let t1 = t.elapsed();
                    let t = std::time::Instant::now();
                    let b = run(g, &cfg, area, removal, init, steps, never).unwrap();
                    let t2 = t.elapsed();
                    assert_eq!(a.layers, b.layers);
                    let ns = |t: std::time::Duration| {
                        t.as_nanos() as f64 / (n * n) as f64 / steps as f64
                    };
                    println!(
                        "{what}: {:.1} -> {:.1} ns per cell and step",
                        ns(t1),
                        ns(t2)
                    );
                });
            }
        }
    }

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
