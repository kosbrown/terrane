//! Meander migration of a river centreline (Howard and Knutson 1984; Ikeda, Parker and Sawai
//! 1981), with neck cutoffs kept as oxbows.
//!
//! The centreline is kept at a uniform spacing of half a channel width. At every step:
//!
//! 1. the signed curvature `c` of every vertex is measured and smoothed a little;
//! 2. the near-bank migration rate is `R1(s) = W c(s) Omega + Gamma * sum_k G(k) W c(s - k)`
//!    with `Omega = -1`, `Gamma = 2.5` and an upstream weight `G` that decays exponentially
//!    over `ADAPT_WIDTHS` channel widths (normalised to 1; computed as a recursive filter);
//! 3. every vertex moves along its right-hand normal by `rate * W * R1 * erodibility`; the
//!    first and last vertices stay;
//! 4. outward motion slows down near the edge of the meander belt (the outer 40 % of its
//!    half-width), and a vertex beyond the edge is pulled back onto it;
//! 5. the line is resampled; where two vertices far apart along the line come closer than the
//!    cutoff distance, the loop between them is cut off and kept as an oxbow (without its
//!    neck), and the new bend is rounded.
//!
//! Everything is sequential and in a fixed order, so the result is deterministic.

use crate::common::{arc_lengths, length};
use glam::DVec2;
use std::collections::HashMap;
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::{hash, to_unit};
use terrane_core::ops::sdf::{Polyline, SegmentGrid};
use terrane_core::region::DRect;

/// Weight of the local curvature term.
pub const OMEGA: f64 = -1.0;
/// Weight of the upstream curvature term.
pub const GAMMA: f64 = 2.5;
/// Decay length of the upstream weight, in channel widths.
pub const ADAPT_WIDTHS: f64 = 2.0;
/// Vertex spacing in channel widths.
pub const SPACING_WIDTHS: f64 = 0.5;
/// A cutoff needs at least this arc length between the two vertices, in channel widths.
pub const MIN_LOOP_WIDTHS: f64 = 6.0;
/// Most vertices of one centreline (longer lines get a coarser spacing).
pub const MAX_VERTICES: usize = 1500;
/// Migration fades to 0 over this many channel widths at both ends (the ends stay).
pub const END_TAPER_WIDTHS: f64 = 10.0;
/// Amplitude of the small seeded noise added to the migration rate at every step (at the
/// default wander of 0.5; it scales with the wander and is 0 without wander).
pub const NOISE: f64 = 0.05;
/// Salt of the per-step noise.
const SALT_NOISE: u32 = 0x3a1d_0002;
/// Salt of the initial perturbation.
const SALT_WANDER: u32 = 0x3a1d_0001;

/// Settings of [`migrate`].
#[derive(Clone, Copy, Debug)]
pub struct MeanderCfg {
    /// Channel width in metres.
    pub width: f64,
    /// Migration steps.
    pub steps: u32,
    /// Step size as a share of the channel width per unit rate.
    pub rate: f64,
    /// Width of the meander belt around the original line, metres (0 = unbounded).
    pub belt: f64,
    /// Amplitude of the initial seeded perturbation, in channel widths.
    pub wander: f64,
    /// Neck cutoffs on or off.
    pub cutoffs: bool,
    /// Cutoff distance in channel widths.
    pub cutoff_widths: f64,
    /// Seed and salt of the perturbation.
    pub seed: u64,
    pub salt: u32,
    /// The line stays inside this rectangle.
    pub bounds: DRect,
}

/// Result of [`migrate`].
#[derive(Clone, Debug, Default)]
pub struct Meander {
    /// The final centreline, upstream to downstream.
    pub centre: Vec<DVec2>,
    /// Loops cut off, in the order they were cut.
    pub oxbows: Vec<Vec<DVec2>>,
}

impl Meander {
    /// Number of cutoffs.
    pub fn cutoffs(&self) -> usize {
        self.oxbows.len()
    }
}

/// Arc length divided by the distance between the end points (1 for a straight line).
pub fn sinuosity(p: &[DVec2]) -> f64 {
    let (Some(a), Some(b)) = (p.first(), p.last()) else {
        return 1.0;
    };
    let chord = a.distance(*b);
    if chord <= 0.0 {
        return 1.0;
    }
    length(p) / chord
}

/// `p` resampled at spacing `ds` (at least two points; the end points are kept).
pub fn resample(p: &[DVec2], ds: f64) -> Vec<DVec2> {
    if p.len() < 2 || ds <= 0.0 {
        return p.to_vec();
    }
    let s = arc_lengths(p);
    let total = s[s.len() - 1];
    if total <= 0.0 {
        return vec![p[0], p[p.len() - 1]];
    }
    let n = ((total / ds).round() as usize).max(1);
    let step = total / n as f64;
    let mut out = Vec::with_capacity(n + 1);
    let mut j = 0;
    for k in 0..=n {
        let t = if k == n { total } else { k as f64 * step };
        while j + 2 < p.len() && s[j + 1] < t {
            j += 1;
        }
        let seg = s[j + 1] - s[j];
        let u = if seg > 0.0 {
            ((t - s[j]) / seg).clamp(0.0, 1.0)
        } else {
            0.0
        };
        out.push(p[j] + (p[j + 1] - p[j]) * u);
    }
    out
}

/// Signed curvature (1/m, positive for a left turn) of every vertex; 0 at the ends.
pub fn curvature(p: &[DVec2]) -> Vec<f64> {
    let n = p.len();
    let mut c = vec![0.0; n];
    for i in 1..n.saturating_sub(1) {
        let a = p[i] - p[i - 1];
        let b = p[i + 1] - p[i];
        let la = a.length();
        let lb = b.length();
        if la <= 0.0 || lb <= 0.0 {
            continue;
        }
        let turn = fmath::atan2_64(a.perp_dot(b), a.dot(b));
        c[i] = 2.0 * turn / (la + lb);
    }
    c
}

/// Unit tangent of every vertex (central differences).
pub fn tangents(p: &[DVec2]) -> Vec<DVec2> {
    let n = p.len();
    (0..n)
        .map(|i| {
            let a = p[i.saturating_sub(1)];
            let b = p[(i + 1).min(n - 1)];
            (b - a).normalize_or_zero()
        })
        .collect()
}

/// One pass of the `1/4, 1/2, 1/4` kernel over the inner values of `v` (ends kept).
pub(crate) fn smooth3(v: &mut [f64]) {
    if v.len() < 3 {
        return;
    }
    let src = v.to_vec();
    for i in 1..v.len() - 1 {
        v[i] = 0.25 * src[i - 1] + 0.5 * src[i] + 0.25 * src[i + 1];
    }
}

/// The seeded initial perturbation: a sum of three waves of 6 to 16 widths, tapered to 0 at
/// both ends, along the right-hand normal.
pub fn perturb(p: &[DVec2], cfg: &MeanderCfg) -> Vec<DVec2> {
    if p.len() < 3 || cfg.wander <= 0.0 {
        return p.to_vec();
    }
    let s = arc_lengths(p);
    let total = s[s.len() - 1].max(1e-9);
    let t = tangents(p);
    let waves: Vec<(f64, f64, f64)> = (0..3u32)
        .map(|k| {
            let u = |r| to_unit(hash(cfg.seed, SALT_WANDER ^ cfg.salt, k as i64, 0, r)) as f64;
            let wl = cfg.width * (6.0 + 10.0 * u(1));
            let ph = u(2) * std::f64::consts::TAU;
            let amp = 0.5 + 0.5 * u(3);
            (wl, ph, amp)
        })
        .collect();
    let amp_sum: f64 = waves.iter().map(|w| w.2).sum();
    let taper_len = (total * 0.1).max(cfg.width);
    p.iter()
        .enumerate()
        .map(|(i, q)| {
            let mut off = 0.0;
            for (wl, ph, amp) in &waves {
                off += amp * fmath::sin64(std::f64::consts::TAU * s[i] / wl + ph);
            }
            let taper = (s[i] / taper_len)
                .min((total - s[i]) / taper_len)
                .clamp(0.0, 1.0);
            let n = DVec2::new(t[i].y, -t[i].x);
            *q + n * (off / amp_sum * cfg.wander * cfg.width * taper)
        })
        .collect()
}

/// Finds the first neck: `(i, j)` with `j - i` vertices apart (arc at least
/// [`MIN_LOOP_WIDTHS`] widths) and closer than `dist`. Smallest `i`, then smallest `j`.
fn find_neck(p: &[DVec2], dist: f64, min_gap: usize) -> Option<(usize, usize)> {
    if dist <= 0.0 || p.len() < min_gap + 2 {
        return None;
    }
    // A flat grid of cell size `dist` over the bounding box (CSR lists, ascending index).
    let (mut lo, mut hi) = (p[0], p[0]);
    for q in p {
        lo = lo.min(*q);
        hi = hi.max(*q);
    }
    let gw = (((hi.x - lo.x) / dist).floor() as usize + 1).min(1 << 15);
    let gh = (((hi.y - lo.y) / dist).floor() as usize + 1).min(1 << 15);
    if gw.saturating_mul(gh) > 16 * p.len() + 4096 {
        return find_neck_sparse(p, dist, min_gap);
    }
    let cell = |q: DVec2| {
        let x = (((q.x - lo.x) / dist).floor() as usize).min(gw - 1);
        let y = (((q.y - lo.y) / dist).floor() as usize).min(gh - 1);
        (x, y)
    };
    let mut start = vec![0u32; gw * gh + 1];
    for q in p {
        let (x, y) = cell(*q);
        start[y * gw + x + 1] += 1;
    }
    for i in 0..gw * gh {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut list = vec![0u32; p.len()];
    for (i, q) in p.iter().enumerate() {
        let (x, y) = cell(*q);
        let c = y * gw + x;
        list[fill[c] as usize] = i as u32;
        fill[c] += 1;
    }
    let d2 = dist * dist;
    for (i, q) in p.iter().enumerate() {
        let (cx, cy) = cell(*q);
        let mut best: Option<usize> = None;
        for y in cy.saturating_sub(1)..=(cy + 1).min(gh - 1) {
            for x in cx.saturating_sub(1)..=(cx + 1).min(gw - 1) {
                let c = y * gw + x;
                for &j in &list[start[c] as usize..start[c + 1] as usize] {
                    let j = j as usize;
                    if j >= i + min_gap
                        && p[j].distance_squared(*q) < d2
                        && best.is_none_or(|b| j < b)
                    {
                        best = Some(j);
                    }
                }
            }
        }
        if let Some(j) = best {
            return Some((i, j));
        }
    }
    None
}

/// [`find_neck`] with a hash map (for very spread out lines).
fn find_neck_sparse(p: &[DVec2], dist: f64, min_gap: usize) -> Option<(usize, usize)> {
    let key = |q: DVec2| ((q.x / dist).floor() as i64, (q.y / dist).floor() as i64);
    let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, q) in p.iter().enumerate() {
        cells.entry(key(*q)).or_default().push(i);
    }
    let d2 = dist * dist;
    for (i, q) in p.iter().enumerate() {
        let (cx, cy) = key(*q);
        let mut best: Option<usize> = None;
        for dy in -1..=1 {
            for dx in -1..=1 {
                let Some(list) = cells.get(&(cx + dx, cy + dy)) else {
                    continue;
                };
                for &j in list {
                    if j >= i + min_gap
                        && p[j].distance_squared(*q) < d2
                        && best.is_none_or(|b| j < b)
                    {
                        best = Some(j);
                    }
                }
            }
        }
        if let Some(j) = best {
            return Some((i, j));
        }
    }
    None
}

/// Migrates the centreline `start` (upstream to downstream, any spacing). `erodibility(p)`
/// gives 0..1 at a world point (1 = soft). `step(k)` is called once per step for progress and
/// cancel.
pub fn migrate(
    start: &[DVec2],
    cfg: &MeanderCfg,
    erodibility: impl Fn(DVec2) -> f64,
    mut step: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<Meander, NodeError> {
    if start.len() < 2 || cfg.width.is_nan() || cfg.width <= 0.0 {
        return Ok(Meander {
            centre: start.to_vec(),
            oxbows: Vec::new(),
        });
    }
    let total = length(start);
    let ds = (cfg.width * SPACING_WIDTHS).max(total / MAX_VERTICES as f64);
    let original = resample(start, ds);
    let belt = Belt::new(&original, cfg.belt, ds)?;
    let mut p = perturb(&original, cfg);
    let decay = fmath::exp64(-ds / (ADAPT_WIDTHS * cfg.width));
    let min_gap = ((MIN_LOOP_WIDTHS * cfg.width / ds).ceil() as usize).max(4);
    let cut = cfg.cutoff_widths.max(0.1) * cfg.width;
    let mut oxbows = Vec::new();
    let b = cfg.bounds;
    for k in 0..cfg.steps {
        step(k)?;
        let n = p.len();
        if n < 4 {
            break;
        }
        let mut c = curvature(&p);
        smooth3(&mut c);
        smooth3(&mut c);
        let r0: Vec<f64> = c
            .iter()
            .map(|v| (v * cfg.width).clamp(-CURVATURE_CLAMP, CURVATURE_CLAMP))
            .collect();
        let t = tangents(&p);
        let arc = arc_lengths(&p);
        let total_k = arc[n - 1];
        let taper_len = END_TAPER_WIDTHS * cfg.width;
        let mut next = p.clone();
        // Upstream term: an exponential filter of the curvature, normalised by its weights
        // (exact for the untruncated kernel, O(1) per vertex).
        let mut acc = 0.0;
        let mut wacc = 0.0;
        for i in 1..n - 1 {
            acc = decay * (r0[i - 1] + acc);
            wacc = decay * (1.0 + wacc);
            let up = if wacc > 0.0 { acc / wacc } else { 0.0 };
            let noise = NOISE
                * (cfg.wander / NOISE_WANDER_REF).min(NOISE_WANDER_MAX_GAIN)
                * (2.0
                    * to_unit(hash(cfg.seed, SALT_NOISE ^ cfg.salt, i as i64, k as i64, 0)) as f64
                    - 1.0);
            let r1 = OMEGA * r0[i] + GAMMA * up + noise;
            let end = (arc[i].min(total_k - arc[i]) / taper_len).clamp(0.0, 1.0);
            let e = erodibility(p[i]).clamp(0.0, 1.0) * end * end * (3.0 - 2.0 * end);
            let nrm = DVec2::new(t[i].y, -t[i].x);
            let mv = nrm * (cfg.rate * cfg.width * r1 * e);
            let mut q = match &belt {
                Some(belt) => belt.constrain(p[i], mv),
                None => p[i] + mv,
            };
            q.x = q.x.clamp(b.min.x, b.max.x);
            q.y = q.y.clamp(b.min.y, b.max.y);
            if q.is_finite() {
                next[i] = q;
            }
        }
        p = resample(&next, ds);
        if cfg.cutoffs {
            p = cut_necks(p, cfg, ds, cut, min_gap, &mut oxbows);
        }
    }
    Ok(Meander { centre: p, oxbows })
}

/// Bound of the scaled curvature `W c` of one vertex.
const CURVATURE_CLAMP: f64 = 2.0;
/// Wander at which the per-step noise has the amplitude [`NOISE`].
const NOISE_WANDER_REF: f64 = 0.5;
/// Largest gain of the per-step noise over [`NOISE`] at high wander.
const NOISE_WANDER_MAX_GAIN: f64 = 2.0;
/// The belt test samples the original line at this many points per belt width.
const BELT_SAMPLES: f64 = 8.0;
/// Outward motion starts to slow down at this share of the half-belt (the outer 40 %).
const BELT_SLOW_START: f32 = 0.6;
/// Passes of the `1/4, 1/2, 1/4` kernel that round the new bend after a cutoff.
const JUNCTION_SMOOTH_PASSES: usize = 6;
/// Reach of the rounding on each side of a cutoff junction, in channel widths.
const JUNCTION_REACH_WIDTHS: f64 = 2.0;
/// The cutoffs of one step stop once there were more than this many (a guard).
const MAX_CUTOFFS_PER_STEP: u32 = 64;

/// The soft meander belt around the original line.
struct Belt {
    /// The original line at a coarse spacing, so a query looks at few segments.
    line: Vec<DVec2>,
    grid: SegmentGrid,
    /// Half-width of the belt (m).
    half: f64,
}

impl Belt {
    /// The belt of width `belt` around `original` (vertex spacing `ds`); `None` without a belt.
    fn new(original: &[DVec2], belt: f64, ds: f64) -> Result<Option<Self>, NodeError> {
        let line = resample(original, (belt / BELT_SAMPLES).max(ds));
        if belt <= 0.0 || line.len() < 2 {
            return Ok(None);
        }
        let grid = SegmentGrid::new(&[Polyline::new(line.clone(), false)], 0.5 * belt)?;
        Ok(Some(Self {
            line,
            grid,
            half: 0.5 * belt,
        }))
    }

    /// The new position of a vertex at `p` that moves by `mv`: outward motion slows down over
    /// the outer part of the half-belt, and a point that would leave the belt is put back onto
    /// its edge. One nearest query per vertex (at its old position; the foot point is reused
    /// for the new one).
    fn constrain(&self, p: DVec2, mut mv: DVec2) -> DVec2 {
        let half = self.half;
        let mut q = p + mv;
        let foot = match self.grid.nearest(p) {
            Some(near) => {
                let a = self.line[near.segment as usize];
                let bb = self.line[(near.segment as usize + 1).min(self.line.len() - 1)];
                let foot = a + (bb - a) * near.t;
                if (p - foot).dot(mv) > 0.0 {
                    let f = 1.0
                        - fmath::smoothstep(
                            BELT_SLOW_START * half as f32,
                            half as f32,
                            near.dist as f32,
                        ) as f64;
                    mv *= f;
                    q = p + mv;
                }
                foot
            }
            // already outside the grid's reach
            None => nearest_on_polyline(&self.line, q),
        };
        let d = foot.distance(q);
        if d > half && d.is_finite() {
            q = foot + (q - foot) * (half / d);
        }
        q
    }
}

/// The nearest point of the polyline `line` to `q`, by a full scan (the first on ties); `q`
/// for a line without segments.
fn nearest_on_polyline(line: &[DVec2], q: DVec2) -> DVec2 {
    let mut best = (f64::INFINITY, q);
    for w in line.windows(2) {
        let ab = w[1] - w[0];
        let l2 = ab.length_squared();
        let t = if l2 > 0.0 {
            ((q - w[0]).dot(ab) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let foot = w[0] + ab * t;
        let d = foot.distance(q);
        if d < best.0 {
            best = (d, foot);
        }
    }
    best.1
}

/// Cut every neck of `p` (vertex spacing `ds`) closer than `cut`: the loop becomes an oxbow
/// in `oxbows` (without its neck), and the new bend is rounded. Returns the new line.
fn cut_necks(
    mut p: Vec<DVec2>,
    cfg: &MeanderCfg,
    ds: f64,
    cut: f64,
    min_gap: usize,
    oxbows: &mut Vec<Vec<DVec2>>,
) -> Vec<DVec2> {
    let mut guard = 0;
    while let Some((i, j)) = find_neck(&p, cut, min_gap) {
        // The oxbow without its neck (one width at each end).
        let trim = ((cfg.width / ds).ceil() as usize).min((j - i) / 4);
        oxbows.push(p[i + trim..=j - trim].to_vec());
        let mut q = p[..=i].to_vec();
        q.extend_from_slice(&p[j..]);
        // Round the new bend at the junction.
        let reach = ((JUNCTION_REACH_WIDTHS * cfg.width / ds).ceil() as usize).max(2);
        let lo = i.saturating_sub(reach).max(1);
        let hi = (i + reach).min(q.len().saturating_sub(2));
        smooth_range(&mut q, lo, hi, JUNCTION_SMOOTH_PASSES);
        p = resample(&q, ds);
        guard += 1;
        if guard > MAX_CUTOFFS_PER_STEP {
            break;
        }
    }
    p
}

/// `passes` passes of the `1/4, 1/2, 1/4` kernel (as [`smooth3`]) over the points `lo..=hi`
/// of `q`; their neighbours must exist.
fn smooth_range(q: &mut [DVec2], lo: usize, hi: usize, passes: usize) {
    for _ in 0..passes {
        let src = q.to_vec();
        for v in lo..=hi {
            q[v] = src[v - 1] * 0.25 + src[v] * 0.5 + src[v + 1] * 0.25;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(steps: u32) -> MeanderCfg {
        MeanderCfg {
            width: 50.0,
            steps,
            rate: 0.1,
            belt: 2500.0,
            wander: 0.5,
            cutoffs: true,
            cutoff_widths: 1.0,
            seed: 7,
            salt: 0,
            bounds: DRect::new(DVec2::splat(-1e6), DVec2::splat(1e6)),
        }
    }

    #[test]
    fn resample_keeps_ends_and_spacing() {
        let p = vec![DVec2::ZERO, DVec2::new(100.0, 0.0), DVec2::new(100.0, 50.0)];
        let q = resample(&p, 10.0);
        assert_eq!(q[0], p[0]);
        assert!(q.last().unwrap().distance(p[2]) < 1e-9);
        assert_eq!(q.len(), 16);
    }

    #[test]
    fn curvature_of_a_circle() {
        let r = 200.0;
        let p: Vec<DVec2> = (0..100)
            .map(|i| {
                let a = i as f64 * 0.02;
                DVec2::new(r * fmath::cos64(a), r * fmath::sin64(a))
            })
            .collect();
        let c = curvature(&p);
        for v in &c[1..99] {
            assert!((v - 1.0 / r).abs() < 1e-4, "{v}");
        }
        // Clockwise is negative.
        let q: Vec<DVec2> = p.iter().rev().copied().collect();
        assert!(curvature(&q)[50] < 0.0);
    }

    #[test]
    fn straight_line_without_perturbation_stays_straight() {
        let p = vec![DVec2::ZERO, DVec2::new(5000.0, 0.0)];
        let c = MeanderCfg {
            wander: 0.0,
            ..cfg(100)
        };
        let m = migrate(&p, &c, |_| 1.0, |_| Ok(())).unwrap();
        assert!((sinuosity(&m.centre) - 1.0).abs() < 1e-9);
        assert_eq!(m.cutoffs(), 0);
    }

    /// Definition of done: a perturbed straight river reaches a sinuosity above 1.3 with at
    /// least one cutoff.
    #[test]
    fn perturbed_straight_river_meanders_and_cuts_off() {
        let p = vec![DVec2::ZERO, DVec2::new(10_000.0, 0.0)];
        let m = migrate(&p, &cfg(1500), |_| 1.0, |_| Ok(())).unwrap();
        let s = sinuosity(&m.centre);
        println!("sinuosity {s:.3}, cutoffs {}", m.cutoffs());
        assert!(s > 1.3, "sinuosity {s}");
        assert!(m.cutoffs() >= 1);
        // The ends stay.
        assert!(m.centre[0].distance(p[0]) < 1e-6);
        assert!(m.centre.last().unwrap().distance(p[1]) < 1e-6);
        // Every oxbow is a loop: longer than its neck.
        for o in &m.oxbows {
            assert!(length(o) > 3.0 * o[0].distance(*o.last().unwrap()));
        }
    }

    #[test]
    fn migration_is_deterministic_and_seeded() {
        let p = vec![DVec2::ZERO, DVec2::new(4000.0, 0.0)];
        let a = migrate(&p, &cfg(200), |_| 1.0, |_| Ok(())).unwrap();
        let b = migrate(&p, &cfg(200), |_| 1.0, |_| Ok(())).unwrap();
        assert_eq!(a.centre, b.centre);
        let c = migrate(
            &p,
            &MeanderCfg {
                seed: 8,
                ..cfg(200)
            },
            |_| 1.0,
            |_| Ok(()),
        )
        .unwrap();
        assert_ne!(a.centre, c.centre);
    }

    #[test]
    fn hard_rock_and_belt_limit_migration() {
        let p = vec![DVec2::ZERO, DVec2::new(6000.0, 0.0)];
        let hard = migrate(&p, &cfg(400), |_| 0.0, |_| Ok(())).unwrap();
        let soft = migrate(&p, &cfg(400), |_| 1.0, |_| Ok(())).unwrap();
        assert!(sinuosity(&hard.centre) < sinuosity(&soft.centre));
        let belt = MeanderCfg {
            belt: 400.0,
            ..cfg(800)
        };
        let m = migrate(&p, &belt, |_| 1.0, |_| Ok(())).unwrap();
        for q in &m.centre {
            assert!(q.y.abs() <= 200.0 + 1e-6, "{q:?}");
        }
    }

    #[test]
    fn cancel_stops_migration() {
        let p = vec![DVec2::ZERO, DVec2::new(4000.0, 0.0)];
        let r = migrate(
            &p,
            &cfg(100),
            |_| 1.0,
            |k| {
                if k == 3 {
                    Err(NodeError::Cancelled)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(r, Err(NodeError::Cancelled)));
    }
}
