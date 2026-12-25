//! Batched droplets (after Beyer 2015): the droplet detail of Hydraulic Erosion, Debris Settle
//! and Rill Lines.
//!
//! A droplet starts in a world cell chosen by `ops::hash` (about one per `spacing^2` cells,
//! at a hashed point inside the cell), follows the bilinear gradient with some inertia, picks
//! up material where it is faster than its load and drops it where it slows down or climbs,
//! and loses water on the way. All droplets of one **round** read the same frozen surface
//! (Jacobi); their changes are collected per world-aligned block of 64 pixels
//! (`ops::par::for_blocks_collect`, a band of 4 block rows at a time to bound the memory) and
//! added in block order, inside a block in world-cell order. So every pixel gets the same sum
//! in the same order in every tile and for every thread count. A droplet keeps its position as
//! a world-anchored cell plus an `f32` fraction, so its path does not depend on where the
//! request region starts.
//!
//! A droplet picks up and drops material over a brush of `brush` pixels radius (weights
//! falling linearly to the rim; at most 1: the bilinear weights of the four pixels around it),
//! never cutting a pixel below the point it moves to. A droplet that leaves the work region
//! stops (its load is lost; this happens only in the halo).
//!
//! **Two passes per round.** Droplets of one round do not see each other, so many of them can
//! fill the same hollow or cut the same pixel. The first pass sums what every pixel would get;
//! per pixel a factor then limits the round's deposit to the lowest neighbour plus 0.03 pixel
//! sizes and its cut to half the way down to the lowest neighbour (and to the loose depth). The
//! second pass runs the same paths (a path does not depend on the load) with these factors: what
//! a pixel does not take stays in the droplet, so the mass is kept. The result of a pixel
//! depends on droplets up to `rounds * 2 * (2 * steps + 4 + 2 * brush) + 2` pixels away
//! ([`halo_px`]). The droplet speed is capped at twice the start speed.
//!
//! **River memory** ([`run_rivers`], HL23, off unless a node asks for it). The method follows
//! the particle hydrology of Nicholas McDonald's articles (2020, "Simple particle-based
//! hydrology"; 2023, on meandering rivers), as generally published: droplets leave their
//! water and their direction in a persistent **discharge map** and **momentum map**, and later
//! droplets read these maps. Where the discharge is high a droplet keeps more of its direction
//! (less friction), the mean flow pushes it along when it moves the same way, it carries more
//! load, and it cuts with a wider brush. So the droplets gather into rivers, rivers wear wider
//! where more water passes and the momentum carries them round the bends. The implementation
//! is our own design (the articles were not reachable; soillib was not read):
//! - the maps are updated once per round, as an exponential mean of the round's own water and
//!   direction (`memory_rate`); all droplets of a round read the maps of the round before
//!   (Jacobi), and the round's sums are added in the fixed block order, so the maps are
//!   deterministic and the same in every tile;
//! - a tile sees only a short part of a long river, so the maps start from the flow of the
//!   large-scale solve ([`FlowSeed`]: the share of the full discharge and the flow direction);
//!   the droplets' own share adds to it, `q = 1 - (1 - q_seed)(1 - q_own)`;
//! - the brush radius grows with the discharge share to `brush + widen_px` (hydraulic geometry:
//!   channel width grows with the discharge, Leopold and Maddock 1953), so the halo of a round
//!   is that of the widest brush ([`halo_px_rivers`]). The halo grows with the rounds; nodes
//!   cap the rounds so that it stays within the evaluator's halo bound.

use crate::common::Cancel;
use terrane_core::error::NodeError;
use terrane_core::ops::{hash, par};
use terrane_core::region::Region;

const SALT_SPAWN: u32 = 0x4452_4f50; // "DROP"
const SALT_JX: u32 = 0x4452_4a58;
const SALT_JY: u32 = 0x4452_4a59;
const BLOCK: u32 = 64;
/// Rows of blocks whose contribution lists are alive at one time (memory: the lists hold
/// about 0.25 KB per pixel of the band, instead of per pixel of the whole region).
const BAND_BLOCK_ROWS: i64 = 4;

/// Settings of a droplet run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropCfg {
    /// Mean distance between droplet starts in pixels (one droplet per `spacing^2` cells).
    pub spacing: f32,
    /// Steps of one droplet (one pixel each).
    pub steps: u32,
    /// Rounds; each round reads the surface left by the one before.
    pub rounds: u32,
    /// 0..1: how much of its direction a droplet keeps per step.
    pub inertia: f32,
    /// Load a droplet can carry per unit of slope, speed and water (in pixel heights).
    pub capacity: f32,
    /// 0..1: fraction of the free capacity picked up per step.
    pub erode: f32,
    /// 0..1: fraction of the surplus dropped per step (0: deposition off).
    pub deposit: f32,
    /// 0..1: water lost per step.
    pub evaporate: f32,
    /// Smallest slope used for the capacity.
    pub min_slope: f32,
    /// Largest cut per step in pixel heights (`* px` metres).
    pub max_cut: f32,
    /// Radius in pixels over which a droplet picks up material (soft cuts; at most 1 uses the
    /// four bilinear pixels).
    pub brush: f32,
    /// Only the loose layer can be picked up.
    pub loose_only: bool,
    pub seed: u64,
}

/// Pixels a result depends on (the halo of a droplet run).
pub fn halo_px(cfg: &DropCfg) -> u32 {
    // two passes per round: the factors of the second pass depend on droplets one path away
    cfg.rounds * 2 * (2 * cfg.steps + 4 + 2 * brush_r(cfg)) + 2
}

/// Pixels a result of [`run_rivers`] depends on: the halo of [`halo_px`] with the widest river
/// brush. It grows linearly with the rounds.
pub fn halo_px_rivers(cfg: &DropCfg, river: &RiverCfg) -> u32 {
    let reach = river_brush_max(cfg, river).ceil() as u32;
    cfg.rounds * 2 * (2 * cfg.steps + 4 + 2 * reach) + 2
}

/// Settings of the river memory of [`run_rivers`] (HL23).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverCfg {
    /// 0..1: share of a round's own water and direction that enters the maps (the rest is the
    /// memory of the rounds before).
    pub memory_rate: f32,
    /// Own discharge (water units per round) at which the droplets' own share is one half.
    pub discharge_half: f32,
    /// How strongly the mean flow pushes a droplet that moves the same way.
    pub momentum_transfer: f32,
    /// Capacity gain at full discharge (the capacity is `1 + entrainment` times higher).
    pub entrainment: f32,
    /// Inertia at full discharge: rivers lose less of their direction than sheet flow.
    pub river_inertia: f32,
    /// Brush radius added at full discharge (pixels).
    pub widen_px: f32,
}

/// The flow of the large-scale solve on the work region: the start of the maps of
/// [`run_rivers`].
#[derive(Clone, Copy, Debug)]
pub struct FlowSeed<'a> {
    /// 0..1: share of the full discharge per pixel.
    pub discharge: &'a [f32],
    /// Unit flow direction per pixel (zero where there is none).
    pub direction: &'a [[f32; 2]],
}

/// Largest brush radius a river can use (pixels): the limit of [`brush`].
const MAX_BRUSH_PX: f32 = 8.0;

/// Brush radius of a droplet at the discharge share `q` (0..1).
fn river_brush(cfg: &DropCfg, river: &RiverCfg, q: f32) -> f32 {
    (cfg.brush.max(1.0) + river.widen_px.max(0.0) * q).min(MAX_BRUSH_PX)
}

/// The widest river brush (at full discharge).
fn river_brush_max(cfg: &DropCfg, river: &RiverCfg) -> f32 {
    river_brush(cfg, river, 1.0)
}

/// Whole pixels the brush reaches beyond the droplet's cell (0: bilinear corners).
fn brush_r(cfg: &DropCfg) -> u32 {
    if cfg.brush <= 1.0 {
        0
    } else {
        cfg.brush.min(8.0).ceil() as u32
    }
}

/// Brush cells and weights (sum 1) around a point; `None` when a cell is outside the surface.
fn brush(
    s: &Surf,
    cx: i64,
    cy: i64,
    fx: f32,
    fy: f32,
    radius: f32,
    out: &mut Vec<(usize, f32)>,
) -> bool {
    out.clear();
    let r = radius.min(8.0).ceil() as i64;
    let mut sum = 0.0f32;
    for j in -r..=r {
        for i in -r..=r {
            let (x, y) = (cx + i, cy + j);
            let (ddx, ddy) = (i as f32 + 0.5 - fx, j as f32 + 0.5 - fy);
            let w = radius - (ddx * ddx + ddy * ddy).sqrt();
            if w <= 0.0 {
                continue;
            }
            if x < 0 || y < 0 || x >= s.w || y >= s.hgt {
                return false;
            }
            out.push(((y * s.w + x) as usize, w));
            sum += w;
        }
    }
    if sum <= 0.0 {
        return false;
    }
    for e in out.iter_mut() {
        e.1 /= sum;
    }
    true
}

/// Result of [`run`].
#[derive(Clone, Debug, Default)]
pub struct DropOut {
    pub h: Vec<f32>,
    /// The loose layer after the run (`loose_only`), else empty.
    pub loose: Vec<f32>,
    /// Water that passed each pixel (summed over steps and rounds).
    pub density: Vec<f32>,
    /// Water-weighted sum of droplet directions per pixel.
    pub dir: Vec<[f32; 2]>,
    /// Material picked up and dropped (pixel heights).
    pub eroded: f64,
    pub deposited: f64,
}

#[derive(Default)]
struct Contrib {
    dh: Vec<(u32, f32)>,
    dens: Vec<(u32, f32, f32, f32)>,
    eroded: f64,
    deposited: f64,
}

struct Surf<'a> {
    h: &'a [f32],
    loose: Option<&'a [f32]>,
    w: i64,
    hgt: i64,
    /// Per-pixel factors of the deposits and cuts (second pass of a round); `None`: 1.
    dep_s: Option<&'a [f32]>,
    cut_s: Option<&'a [f32]>,
    /// The river maps of the round (HL23); `None`: plain droplets.
    river: Option<RiverView<'a>>,
}

/// The river maps as the droplets of one round read them.
#[derive(Clone, Copy)]
struct RiverView<'a> {
    cfg: &'a RiverCfg,
    /// 0..1 discharge share per pixel.
    share: &'a [f32],
    /// Mean flow per pixel (length at most 1).
    momentum: &'a [[f32; 2]],
}

/// The river maps at a point.
#[derive(Clone, Copy)]
struct Flow {
    share: f32,
    momentum: [f32; 2],
}

impl RiverView<'_> {
    /// The maps at the bilinear corners `idx` with the weights `wts`.
    fn at(&self, idx: &[usize; 4], wts: &[f32; 4]) -> Flow {
        let mut momentum = [0.0f32; 2];
        for (&i, &w) in idx.iter().zip(wts) {
            momentum[0] += self.momentum[i][0] * w;
            momentum[1] += self.momentum[i][1] * w;
        }
        Flow {
            share: bilinear(self.share, idx, wts),
            momentum,
        }
    }
}

impl Surf<'_> {
    #[inline]
    fn dep(&self, i: usize) -> f32 {
        self.dep_s.map_or(1.0, |v| v[i])
    }
    #[inline]
    fn cut(&self, i: usize) -> f32 {
        self.cut_s.map_or(1.0, |v| v[i])
    }
}

/// Bilinear corners of a point given as cell + fraction (pixel centres at +0.5).
#[inline]
fn corners(
    s: &Surf,
    cx: i64,
    cy: i64,
    fx: f32,
    fy: f32,
) -> Option<([usize; 4], [f32; 4], f32, f32)> {
    let (i0, tx) = if fx >= 0.5 {
        (cx, fx - 0.5)
    } else {
        (cx - 1, fx + 0.5)
    };
    let (j0, ty) = if fy >= 0.5 {
        (cy, fy - 0.5)
    } else {
        (cy - 1, fy + 0.5)
    };
    if i0 < 0 || j0 < 0 || i0 + 1 >= s.w || j0 + 1 >= s.hgt {
        return None;
    }
    let a = (j0 * s.w + i0) as usize;
    let idx = [a, a + 1, a + s.w as usize, a + s.w as usize + 1];
    let wts = [
        (1.0 - tx) * (1.0 - ty),
        tx * (1.0 - ty),
        (1.0 - tx) * ty,
        tx * ty,
    ];
    Some((idx, wts, tx, ty))
}

#[inline]
fn corner_list(idx: &[usize; 4], wts: &[f32; 4], out: &mut Vec<(usize, f32)>) {
    out.clear();
    out.extend(idx.iter().copied().zip(wts.iter().copied()));
}

/// Gain of the slope on the squared speed of a droplet per step.
const SPEED_GAIN: f32 = 4.0;

/// A cut in the loose layer takes at most this share of the loose material under the brush.
const LOOSE_TAKE_SHARE: f32 = 0.5;

/// `h` at the bilinear corners `idx` with the weights `wts`.
#[inline]
fn bilinear(h: &[f32], idx: &[usize; 4], wts: &[f32; 4]) -> f32 {
    h[idx[0]] * wts[0] + h[idx[1]] * wts[1] + h[idx[2]] * wts[2] + h[idx[3]] * wts[3]
}

/// A droplet position: cell and fraction (pixel centres at +0.5).
#[derive(Clone, Copy)]
struct Pos {
    cx: i64,
    cy: i64,
    fx: f32,
    fy: f32,
}

/// The cells and weights that a deposit or a cut at `at` touches, into `bw`: the brush of
/// `radius` when `use_brush`, else the bilinear corners `idx`, `wts`. False when the brush
/// leaves the work region (in the halo only).
fn footprint(
    s: &Surf,
    radius: f32,
    use_brush: bool,
    at: Pos,
    (idx, wts): (&[usize; 4], &[f32; 4]),
    bw: &mut Vec<(usize, f32)>,
) -> bool {
    if use_brush {
        brush(s, at.cx, at.cy, at.fx, at.fy, radius, bw)
    } else {
        corner_list(idx, wts, bw);
        true
    }
}

/// Deposit `amt` metres over the footprint `bw`. Returns the deposited amount.
fn deposit_step(s: &Surf, bw: &[(usize, f32)], amt: f32, out: &mut Contrib) -> f32 {
    let mut put = 0.0f32;
    for &(i, w) in bw {
        let a = amt * w * s.dep(i);
        out.dh.push((i as u32, a));
        put += a;
    }
    out.deposited += put as f64;
    put
}

/// Cut up to `amt` metres from the footprint `bw`, never below `floor` (the height the
/// droplet moves to). With Loose only, the cut takes only the loose layer, in shares of its
/// depth under the footprint. Returns the amount taken.
fn erode_step(
    s: &Surf,
    cfg: &DropCfg,
    bw: &mut [(usize, f32)],
    mut amt: f32,
    floor: f32,
    out: &mut Contrib,
) -> f32 {
    if let Some(l) = s.loose.filter(|_| cfg.loose_only) {
        let avail: f32 = bw.iter().map(|&(i, w)| w * l[i].max(0.0)).sum();
        amt = amt.min(LOOSE_TAKE_SHARE * avail);
        if avail > 0.0 {
            for e in bw.iter_mut() {
                e.1 = e.1 * l[e.0].max(0.0) / avail;
            }
        }
    }
    let mut taken = 0.0f32;
    if amt > 0.0 {
        for &(i, w) in bw.iter() {
            let a = (amt * w * s.cut(i)).min((s.h[i] - floor).max(0.0));
            if a > 0.0 {
                out.dh.push((i as u32, -a));
                taken += a;
            }
        }
    }
    out.eroded += taken as f64;
    taken
}

/// The direction of a droplet after one step: the old direction `d` kept with the inertia,
/// pulled down the gradient `g`. With the river maps (`flow`) the inertia rises with the
/// discharge, and the mean flow pushes a droplet that moves the same way. `None`: no
/// direction (flat ground).
fn steer(
    d: [f32; 2],
    g: [f32; 2],
    cfg: &DropCfg,
    flow: Option<(Flow, &RiverCfg)>,
) -> Option<[f32; 2]> {
    let inertia = match flow {
        Some((f, river)) => cfg.inertia + (river.river_inertia - cfg.inertia) * f.share,
        None => cfg.inertia,
    };
    let dx = d[0] * inertia - g[0] * (1.0 - inertia);
    let dy = d[1] * inertia - g[1] * (1.0 - inertia);
    let mut out = unit([dx, dy])?;
    if let Some((f, river)) = flow {
        let along = out[0] * f.momentum[0] + out[1] * f.momentum[1];
        if along > 0.0 {
            out = unit([
                out[0] + river.momentum_transfer * f.momentum[0],
                out[1] + river.momentum_transfer * f.momentum[1],
            ])?;
        }
    }
    Some(out)
}

/// `v` divided by its length; `None` for a zero or NaN length.
#[inline]
fn unit(v: [f32; 2]) -> Option<[f32; 2]> {
    let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
    if len.is_nan() || len <= 1e-9 {
        return None;
    }
    Some([v[0] / len, v[1] / len])
}

/// Record the water and direction of a droplet at its corners: at the first corner (the
/// density of the plain droplets) or, with the river maps, spread over the four bilinear
/// corners (a smooth discharge map).
fn record_water(
    out: &mut Contrib,
    river: bool,
    (idx, wts): (&[usize; 4], &[f32; 4]),
    water: f32,
    d: [f32; 2],
) {
    if river {
        for (&i, &w) in idx.iter().zip(wts) {
            let wv = water * w;
            out.dens.push((i as u32, wv, d[0] * wv, d[1] * wv));
        }
    } else {
        out.dens
            .push((idx[0] as u32, water, d[0] * water, d[1] * water));
    }
}

fn trace(s: &Surf, cfg: &DropCfg, px: f32, start: Pos, out: &mut Contrib) {
    let mut at = start;
    let mut d = [0.0f32; 2];
    let mut speed = 1.0f32;
    let mut water = 1.0f32;
    let mut sed = 0.0f32;
    let max_cut = cfg.max_cut * px;
    let use_brush = brush_r(cfg) > 0 || s.river.is_some();
    let mut radius = cfg.brush;
    // share of the discharge at the droplet (river memory only)
    let mut share = 0.0f32;
    let mut bw: Vec<(usize, f32)> = Vec::new();
    let mut last: Option<([usize; 4], [f32; 4])> = None;
    for _ in 0..cfg.steps {
        let Some((idx, wts, tx, ty)) = corners(s, at.cx, at.cy, at.fx, at.fy) else {
            return; // left the work region: the load is lost
        };
        let hh = [s.h[idx[0]], s.h[idx[1]], s.h[idx[2]], s.h[idx[3]]];
        let h0 = bilinear(s.h, &idx, &wts);
        let gx = ((hh[1] - hh[0]) * (1.0 - ty) + (hh[3] - hh[2]) * ty) / px;
        let gy = ((hh[2] - hh[0]) * (1.0 - tx) + (hh[3] - hh[1]) * tx) / px;
        let flow = s.river.as_ref().map(|rv| (rv.at(&idx, &wts), rv.cfg));
        let Some(nd) = steer(d, [gx, gy], cfg, flow) else {
            break;
        };
        d = nd;
        record_water(out, flow.is_some(), (&idx, &wts), water, d);
        // move one pixel
        let nfx = at.fx + d[0];
        let nfy = at.fy + d[1];
        let (sx, sy) = (nfx.floor(), nfy.floor());
        let next = Pos {
            cx: at.cx + sx as i64,
            cy: at.cy + sy as i64,
            fx: nfx - sx,
            fy: nfy - sy,
        };
        let Some((nidx, nwts, _, _)) = corners(s, next.cx, next.cy, next.fx, next.fy) else {
            return;
        };
        let h1 = bilinear(s.h, &nidx, &nwts);
        let dh = h1 - h0;
        let slope = -dh / px;
        let mut cap = slope.max(cfg.min_slope) * speed * water * cfg.capacity * px;
        if let Some((f, river)) = flow {
            // rivers carry more (McDonald: the equilibrium load rises with the discharge)
            cap *= 1.0 + river.entrainment * f.share;
            radius = river_brush(cfg, river, f.share);
            share = f.share;
        }
        if sed > cap || dh > 0.0 {
            let amt = if dh > 0.0 {
                dh.min(sed)
            } else {
                (sed - cap) * cfg.deposit
            };
            if cfg.deposit > 0.0 && amt > 0.0 {
                if !footprint(s, radius, use_brush, at, (&idx, &wts), &mut bw) {
                    return;
                }
                sed -= deposit_step(s, &bw, amt, out);
            }
        } else {
            let amt = ((cap - sed) * cfg.erode).min(-dh).min(max_cut);
            if amt > 0.0 {
                if !footprint(s, radius, use_brush, at, (&idx, &wts), &mut bw) {
                    return;
                }
                sed += erode_step(s, cfg, &mut bw, amt, h1, out);
            }
        }
        speed = (speed * speed + slope * SPEED_GAIN)
            .max(0.0)
            .sqrt()
            .min(MAX_SPEED);
        water *= 1.0 - cfg.evaporate;
        at = next;
        last = Some((nidx, nwts));
    }
    // the rest of the load spreads over the footprint (no mound at the end of a path); a river
    // carries its share of it on downstream, beyond the short path
    let sed = sed * (1.0 - share);
    if cfg.deposit > 0.0
        && sed > 0.0
        && let Some((idx, wts)) = last
    {
        if !footprint(s, radius, use_brush, at, (&idx, &wts), &mut bw) {
            return;
        }
        for &(i, w) in &bw {
            out.dh.push((i as u32, sed * w));
        }
        out.deposited += sed as f64;
    }
}

/// The bands of `r`: runs of [`BAND_BLOCK_ROWS`] world-aligned block rows, south to north. The
/// blocks of the bands, in band order, are the blocks of `r` in block order.
fn bands(r: Region) -> Vec<Region> {
    let step = i64::from(BLOCK) * BAND_BLOCK_ROWS;
    let [ix, iy] = r.world_px();
    let end = iy + i64::from(r.h);
    let mut out = Vec::new();
    let mut y0 = iy;
    while y0 < end {
        let y1 = ((y0.div_euclid(step) + 1) * step).min(end);
        out.push(Region::on_grid(r.px, ix, y0, r.w, (y1 - y0) as u32));
        y0 = y1;
    }
    out
}

/// One pass of the droplets of `round` that start in `band` (a band of `r`, see [`bands`]),
/// on the surface of `r` (block-ordered contributions).
fn droplet_pass(
    r: Region,
    band: Region,
    cfg: &DropCfg,
    round: u32,
    p_spawn: f32,
    surf: &Surf,
    stop: &Cancel,
) -> Vec<Contrib> {
    let [ox, oy] = r.world_px();
    let px = r.px as f32;
    par::for_blocks_collect(band, BLOCK, |_, part| {
        let mut c = Contrib::default();
        // a cancelled request skips the rest (the caller then returns `Cancelled`)
        if stop.is_set() {
            return c;
        }
        let [px0, py0] = part.world_px();
        for wy in py0..py0 + part.h as i64 {
            for wx in px0..px0 + part.w as i64 {
                let u = hash::hash_unit(cfg.seed, SALT_SPAWN, wx, wy, round);
                if u >= p_spawn {
                    continue;
                }
                let fx = hash::hash_unit(cfg.seed, SALT_JX, wx, wy, round);
                let fy = hash::hash_unit(cfg.seed, SALT_JY, wx, wy, round);
                let start = Pos {
                    cx: wx - ox,
                    cy: wy - oy,
                    fx,
                    fy,
                };
                trace(surf, cfg, px, start, &mut c);
            }
        }
        c
    })
}

/// Per-pixel factors `(deposit, cut)` that keep the summed change of a round within the
/// pixel's neighbourhood.
fn limits(
    r: Region,
    h: &[f32],
    loose: Option<&[f32]>,
    gain: &[f32],
    loss: &[f32],
    px: f32,
) -> (Vec<f32>, Vec<f32>) {
    let (w, hg) = (r.w as i64, r.h as i64);
    let n = h.len();
    let (mut dep_s, mut cut_s) = (vec![1.0f32; n], vec![1.0f32; n]);
    let slack = DEPOSIT_SLACK * px;
    for y in 0..hg {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if gain[i] <= 0.0 && loss[i] <= 0.0 {
                continue;
            }
            let mut lowest = f32::INFINITY;
            for (dx, dy) in NEIGHBOURS {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= 0 && ny >= 0 && nx < w && ny < hg {
                    lowest = lowest.min(h[(ny * w + nx) as usize]);
                }
            }
            if !lowest.is_finite() {
                continue;
            }
            let room = (lowest - h[i]).max(0.0) + slack;
            if gain[i] > room {
                dep_s[i] = room / gain[i];
            }
            let mut cut = 0.5 * (h[i] - lowest).max(0.0);
            if let Some(l) = loose {
                cut = cut.min(l[i].max(0.0));
            }
            if loss[i] > cut {
                cut_s[i] = cut / loss[i];
            }
        }
    }
    (dep_s, cut_s)
}

/// The eight neighbours.
const NEIGHBOURS: [(i64, i64); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (-1, 1),
    (1, -1),
    (-1, -1),
];
/// Largest droplet speed (relative to the start): bounds the load on long steep paths.
const MAX_SPEED: f32 = 2.0;
/// Height (in pixel sizes) a round may pile above a pixel's lowest neighbour.
const DEPOSIT_SLACK: f32 = 0.03;

/// Run the droplets on the work region `r` (heights `h`, optional loose depth). `cancel(round)`
/// is called before every round and between the bands of its passes.
pub fn run(
    r: Region,
    h: &[f32],
    loose: Option<&[f32]>,
    cfg: &DropCfg,
    cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<DropOut, NodeError> {
    run_with(r, h, loose, cfg, &Cancel::default(), cancel)
}

/// [`run`] that also reads the request's cancel flag `stop` in every block of droplets, so a
/// cancel stops within one block (the nodes pass `Cancel::of(ctx)`). A cancelled run returns
/// `NodeError::Cancelled`, never a partial result.
pub fn run_with(
    r: Region,
    h: &[f32],
    loose: Option<&[f32]>,
    cfg: &DropCfg,
    stop: &Cancel,
    cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<DropOut, NodeError> {
    run_rounds(r, h, loose, cfg, None, stop, cancel)
}

/// [`run_with`] with the river memory (HL23, no loose layer): the discharge and momentum maps
/// start from the solve's flow `seed` and remember every round. A result depends on pixels up
/// to [`halo_px_rivers`] away.
pub fn run_rivers(
    r: Region,
    h: &[f32],
    cfg: &DropCfg,
    river: &RiverCfg,
    seed: FlowSeed<'_>,
    stop: &Cancel,
    cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<DropOut, NodeError> {
    let n = r.pixel_count() as usize;
    if seed.discharge.len() != n || seed.direction.len() != n {
        return Err(NodeError::Contract(
            "droplets: the flow seed and the work region differ in size".into(),
        ));
    }
    let maps = RiverMaps::new(river, seed);
    run_rounds(r, h, None, cfg, Some(maps), stop, cancel)
}

/// The persistent maps of the river memory: the droplets' own water and direction (an
/// exponential mean over the rounds), combined with the seed into the maps a round reads.
struct RiverMaps<'a> {
    cfg: &'a RiverCfg,
    seed: FlowSeed<'a>,
    own_water: Vec<f32>,
    own_dir: Vec<[f32; 2]>,
    share: Vec<f32>,
    momentum: Vec<[f32; 2]>,
}

impl<'a> RiverMaps<'a> {
    fn new(cfg: &'a RiverCfg, seed: FlowSeed<'a>) -> Self {
        let n = seed.discharge.len();
        let mut maps = RiverMaps {
            cfg,
            seed,
            own_water: vec![0.0; n],
            own_dir: vec![[0.0; 2]; n],
            share: vec![0.0; n],
            momentum: vec![[0.0; 2]; n],
        };
        maps.combine();
        maps
    }

    fn view(&self) -> RiverView<'_> {
        RiverView {
            cfg: self.cfg,
            share: &self.share,
            momentum: &self.momentum,
        }
    }

    /// Mix the water and the water-weighted direction of one round into the memory.
    fn remember(&mut self, water: &[f32], dir: &[[f32; 2]]) {
        let rate = self.cfg.memory_rate.clamp(0.0, 1.0);
        for (own, w) in self.own_water.iter_mut().zip(water) {
            *own += rate * (w - *own);
        }
        for (own, d) in self.own_dir.iter_mut().zip(dir) {
            for (o, v) in own.iter_mut().zip(d) {
                *o += rate * (v - *o);
            }
        }
        self.combine();
    }

    /// The maps the next round reads: the seed's share and the droplets' own share combine as
    /// independent chances, `q = 1 - (1 - q_seed)(1 - q_own)`; the mean flow is the seed's
    /// direction times its share plus the own direction, at most 1 long.
    fn combine(&mut self) {
        let half = self.cfg.discharge_half.max(1e-6);
        for i in 0..self.share.len() {
            let seed_share = finite_share(self.seed.discharge[i]);
            let own = self.own_water[i].max(0.0);
            let own_share = own / (own + half);
            self.share[i] = 1.0 - (1.0 - seed_share) * (1.0 - own_share);
            let sd = self.seed.direction[i];
            let mut m = [
                sd[0] * seed_share + self.own_dir[i][0] / (own + half),
                sd[1] * seed_share + self.own_dir[i][1] / (own + half),
            ];
            let len = (m[0] * m[0] + m[1] * m[1]).sqrt();
            if !len.is_finite() {
                m = [0.0; 2];
            } else if len > 1.0 {
                m = [m[0] / len, m[1] / len];
            }
            self.momentum[i] = m;
        }
    }
}

/// `v` clamped to 0..1 (NaN: 0).
fn finite_share(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) }
}

/// Sums of a whole run: the water, direction and the material moved.
struct Totals {
    density: Vec<f32>,
    dir: Vec<[f32; 2]>,
    eroded: f64,
    deposited: f64,
}

/// The water and direction of the droplets of one round (river memory only).
struct RoundFlow {
    water: Vec<f32>,
    dir: Vec<[f32; 2]>,
}

fn run_rounds(
    r: Region,
    h: &[f32],
    loose: Option<&[f32]>,
    cfg: &DropCfg,
    mut river: Option<RiverMaps>,
    stop: &Cancel,
    mut cancel: impl FnMut(u32) -> Result<(), NodeError>,
) -> Result<DropOut, NodeError> {
    let n = r.pixel_count() as usize;
    if h.len() != n || loose.is_some_and(|l| l.len() != n) {
        return Err(NodeError::Contract("droplets: input sizes differ".into()));
    }
    let mut cur = h.to_vec();
    let mut cur_loose: Vec<f32> = loose.map(|l| l.to_vec()).unwrap_or_default();
    let mut totals = Totals {
        density: vec![0.0f32; n],
        dir: vec![[0.0f32; 2]; n],
        eroded: 0.0,
        deposited: 0.0,
    };
    let loose_only = cfg.loose_only && loose.is_some();
    for round in 0..cfg.rounds {
        cancel(round)?;
        let lo = loose_only.then_some(cur_loose.as_slice());
        let mut round_flow = river.as_ref().map(|_| RoundFlow {
            water: vec![0.0; n],
            dir: vec![[0.0; 2]; n],
        });
        let surf = Surf {
            h: &cur,
            loose: lo,
            w: r.w as i64,
            hgt: r.h as i64,
            dep_s: None,
            cut_s: None,
            river: river.as_ref().map(RiverMaps::view),
        };
        let acc = one_round(
            r,
            cfg,
            round,
            &surf,
            (stop, &mut cancel),
            &mut totals,
            round_flow.as_mut(),
        )?;
        if loose_only {
            for i in 0..n {
                let l0 = cur_loose[i];
                let l1 = (l0 + acc[i]).max(0.0);
                cur_loose[i] = l1;
                cur[i] += l1 - l0;
            }
        } else {
            for (a, d) in cur.iter_mut().zip(&acc) {
                *a += *d;
            }
        }
        if let (Some(maps), Some(flow)) = (river.as_mut(), round_flow) {
            maps.remember(&flow.water, &flow.dir);
        }
    }
    Ok(DropOut {
        h: cur,
        loose: cur_loose,
        density: totals.density,
        dir: totals.dir,
        eroded: totals.eroded,
        deposited: totals.deposited,
    })
}

/// The two passes of one round on the frozen surface `surf`: the summed height change per
/// pixel. The water, direction and material of the second pass go to `totals` (and to
/// `round_flow` with the river memory), in block order.
fn one_round(
    r: Region,
    cfg: &DropCfg,
    round: u32,
    surf: &Surf,
    (stop, cancel): (&Cancel, &mut dyn FnMut(u32) -> Result<(), NodeError>),
    totals: &mut Totals,
    mut round_flow: Option<&mut RoundFlow>,
) -> Result<Vec<f32>, NodeError> {
    let mut stopped = |round: u32| {
        if stop.is_set() {
            return Err(NodeError::Cancelled);
        }
        cancel(round)
    };
    let n = r.pixel_count() as usize;
    let px = r.px as f32;
    let p_spawn = 1.0 / (cfg.spacing.max(1.0) * cfg.spacing.max(1.0));
    // pass 1: what every pixel would get from all droplets of this round (band by band, in
    // block order, so only one band's lists are alive at a time)
    let (mut gain, mut loss) = (vec![0.0f32; n], vec![0.0f32; n]);
    for band in bands(r) {
        stopped(round)?;
        for c in &droplet_pass(r, band, cfg, round, p_spawn, surf, stop) {
            for &(i, v) in &c.dh {
                if v > 0.0 {
                    gain[i as usize] += v;
                } else {
                    loss[i as usize] -= v;
                }
            }
        }
    }
    stopped(round)?;
    // factors: a pixel fills at most to its lowest neighbour (plus a slack) and is cut at most
    // half way down to it, whatever the number of droplets of the round
    let (dep_s, cut_s) = limits(r, surf.h, surf.loose, &gain, &loss, px);
    let limited = Surf {
        dep_s: Some(&dep_s),
        cut_s: Some(&cut_s),
        ..*surf
    };
    // pass 2: the same paths (they do not depend on the load) with the factors
    let mut acc = vec![0.0f32; n];
    for band in bands(r) {
        stopped(round)?;
        for c in droplet_pass(r, band, cfg, round, p_spawn, &limited, stop) {
            for (i, v) in c.dh {
                acc[i as usize] += v;
            }
            for (i, wv, ddx, ddy) in c.dens {
                let i = i as usize;
                totals.density[i] += wv;
                totals.dir[i][0] += ddx;
                totals.dir[i][1] += ddy;
                if let Some(f) = round_flow.as_deref_mut() {
                    f.water[i] += wv;
                    f.dir[i][0] += ddx;
                    f.dir[i][1] += ddy;
                }
            }
            totals.eroded += c.eroded;
            totals.deposited += c.deposited;
        }
    }
    stopped(round)?;
    Ok(acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bands of a region hold exactly its blocks, with the same parts, in block order: the
    /// banded passes add the contributions in the same order as one pass over the region did
    /// (bit-exact results), with the lists of one band alive at a time.
    #[test]
    fn bands_keep_the_block_order() {
        for (ix, iy, w, h) in [
            (0i64, 0i64, 64u32, 64u32),
            (-37, 11, 300, 700),
            (5, -300, 129, 1),
            (1000, 255, 1, 1025),
            (-4096, -4096, 2368, 2368),
        ] {
            let r = Region::on_grid(8.0, ix, iy, w, h);
            let whole = par::blocks(r, BLOCK);
            let banded: Vec<_> = bands(r)
                .into_iter()
                .flat_map(|b| par::blocks(b, BLOCK))
                .collect();
            assert_eq!(whole, banded, "{r:?}");
            let rows: u32 = bands(r).iter().map(|b| b.h).sum();
            assert_eq!(rows, h);
            assert!(
                bands(r)
                    .iter()
                    .all(|b| b.h as i64 <= i64::from(BLOCK) * BAND_BLOCK_ROWS)
            );
        }
        assert!(bands(Region::on_grid(1.0, 0, 0, 5, 0)).is_empty());
    }

    pub fn cfg() -> DropCfg {
        DropCfg {
            spacing: 2.0,
            steps: 20,
            rounds: 2,
            inertia: 0.3,
            capacity: 4.0,
            erode: 0.3,
            deposit: 0.3,
            evaporate: 0.02,
            min_slope: 0.01,
            max_cut: 0.5,
            brush: 2.5,
            loose_only: false,
            seed: 3,
        }
    }

    fn hill(r: Region) -> Vec<f32> {
        let (w, h) = (r.w as i64, r.h as i64);
        let [ox, oy] = r.world_px();
        (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w + ox) as f32, (i / w + oy) as f32);
                let d = ((x - 40.0) * (x - 40.0) + (y - 40.0) * (y - 40.0)).sqrt();
                (60.0 - d).max(0.0) * 2.0
                    + terrane_core::ops::fmath::sin(x * 0.37) * 2.0
                    + terrane_core::ops::fmath::cos(y * 0.29) * 2.0
            })
            .collect()
    }

    /// `run_with` and an unset flag give the bits of `run`; a set flag stops with `Cancelled`
    /// (no partial result), and `cancel` is asked between the bands of a round, not only once.
    #[test]
    fn run_with_reads_the_cancel_flag() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        let r = Region::on_grid(1.0, 0, 0, 80, 300);
        let h = hill(r);
        let a = run(r, &h, None, &cfg(), |_| Ok(())).unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let b = run_with(r, &h, None, &cfg(), &Cancel(Some(flag.clone())), |_| Ok(())).unwrap();
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&a.h), bits(&b.h));
        assert_eq!(bits(&a.density), bits(&b.density));
        let mut calls = 0;
        run(r, &h, None, &cfg(), |_| {
            calls += 1;
            Ok(())
        })
        .unwrap();
        let per_round = 1 + 2 * bands(r).len() + 2;
        assert_eq!(calls, cfg().rounds as usize * per_round);
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
        let c = run_with(r, &h, None, &cfg(), &Cancel(Some(flag)), |_| Ok(()));
        assert!(matches!(c, Err(NodeError::Cancelled)));
    }

    #[test]
    fn erodes_slopes_deposits_below_and_conserves_without_edges() {
        let r = Region::on_grid(1.0, 0, 0, 80, 80);
        let h = hill(r);
        let o = run(r, &h, None, &cfg(), |_| Ok(())).unwrap();
        assert!(o.eroded > 0.0 && o.deposited > 0.0);
        assert!(o.h.iter().all(|v| v.is_finite()));
        assert!(o.density.iter().any(|d| *d > 0.0));
        // with deposition off, nothing is added anywhere
        let c = DropCfg {
            deposit: 0.0,
            ..cfg()
        };
        let o2 = run(r, &h, None, &c, |_| Ok(())).unwrap();
        assert!(o2.h.iter().zip(&h).all(|(a, b)| *a <= *b));
        assert_eq!(o2.deposited, 0.0);
        assert!(run(r, &h[..10], None, &c, |_| Ok(())).is_err());
    }

    #[test]
    fn tiles_agree_with_the_whole_inside_the_halo() {
        let c = cfg();
        let halo = halo_px(&c);
        let whole = Region::on_grid(1.0, -150, -150, 400, 400);
        let wo = run(whole, &hill(whole), None, &c, |_| Ok(())).unwrap();
        let out = Region::on_grid(1.0, 20, 25, 30, 17);
        let pad = out.expand_px(halo);
        let to = run(pad, &hill(pad), None, &c, |_| Ok(())).unwrap();
        let a = crate::common::crop_vec(&wo.h, whole, out).unwrap();
        let b = crate::common::crop_vec(&to.h, pad, out).unwrap();
        assert_eq!(
            a.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            b.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn loose_only_moves_only_the_loose_layer() {
        let r = Region::on_grid(1.0, 0, 0, 80, 80);
        let h = hill(r);
        let loose: Vec<f32> = (0..80 * 80)
            .map(|i| if i % 80 < 40 { 0.5 } else { 0.0 })
            .collect();
        let c = DropCfg {
            loose_only: true,
            ..cfg()
        };
        let o = run(r, &h, Some(&loose), &c, |_| Ok(())).unwrap();
        for i in 0..80 * 80 {
            let bed0 = h[i] - loose[i];
            let bed1 = o.h[i] - o.loose[i];
            assert!((bed0 - bed1).abs() < 1e-3, "bedrock moved at {i}");
            assert!(o.loose[i] >= 0.0);
        }
        assert!(o.eroded > 0.0);
    }

    #[test]
    fn same_bits_for_1_and_4_threads() {
        let r = Region::on_grid(1.0, 3, -7, 150, 130);
        let h = hill(r);
        let go = || run(r, &h, None, &cfg(), |_| Ok(())).unwrap();
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let a = pool(1).install(go);
        let b = pool(4).install(go);
        assert_eq!(
            a.h.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            b.h.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        assert_eq!(a.density, b.density);
    }

    /// A valley draining south (to y = 0), with a seed flow along its floor whose discharge
    /// share grows downstream from 0.1 to 1.
    struct Valley {
        r: Region,
        h: Vec<f32>,
        discharge: Vec<f32>,
        direction: Vec<[f32; 2]>,
    }

    /// Valley floor x (world pixels) and the half width of its seed flow band.
    const VALLEY_X: f32 = 60.0;
    const SEED_HALF_WIDTH: f32 = 3.0;
    /// Fall of the valley floor and of its sides (height per pixel).
    const VALLEY_FALL: f32 = 0.08;
    const VALLEY_SIDE: f32 = 0.04;

    fn valley(r: Region) -> Valley {
        let (w, hgt) = (r.w as i64, r.h as i64);
        let [ox, oy] = r.world_px();
        let mut v = Valley {
            r,
            h: Vec::new(),
            discharge: Vec::new(),
            direction: Vec::new(),
        };
        for i in 0..w * hgt {
            let (x, y) = ((i % w + ox) as f32, (i / w + oy) as f32);
            let across = (x - VALLEY_X).abs();
            v.h.push(
                VALLEY_FALL * y
                    + VALLEY_SIDE * across
                    + terrane_core::ops::fmath::sin(x * 0.7 + y * 0.31) * 0.05,
            );
            let share = (1.0 - y / 240.0).clamp(0.1, 1.0);
            let inside = across <= SEED_HALF_WIDTH;
            v.discharge.push(if inside { share } else { 0.0 });
            v.direction
                .push(if inside { [0.0, -1.0] } else { [0.0, 0.0] });
        }
        v
    }

    fn river() -> RiverCfg {
        crate::hydraulic::river_cfg()
    }

    fn river_run(v: &Valley, c: &DropCfg) -> DropOut {
        let seed = FlowSeed {
            discharge: &v.discharge,
            direction: &v.direction,
        };
        run_rivers(v.r, &v.h, c, &river(), seed, &Cancel::default(), |_| Ok(())).unwrap()
    }

    fn river_drops() -> DropCfg {
        crate::hydraulic::river_drop_cfg(1.0, 9, crate::hydraulic::DEFAULT_RIVER_ROUNDS)
    }

    /// Cut (pixel heights) that counts as river bed, and the reach of a cross-section from
    /// the valley floor (pixels).
    const BED_CUT: f32 = 0.05;
    const FLOOR_REACH: i64 = 12;

    /// Mean width (pixels) of the river bed over the rows `rows`: pixels near the valley floor
    /// cut at least [`BED_CUT`] below the start.
    fn bed_width(v: &Valley, out: &[f32], rows: std::ops::Range<i64>) -> f64 {
        let w = v.r.w as i64;
        let floor = VALLEY_X as i64 - v.r.world_px()[0];
        let mut sum = 0usize;
        for y in rows.clone() {
            sum += (floor - FLOOR_REACH..=floor + FLOOR_REACH)
                .filter(|x| {
                    let i = (y * w + x) as usize;
                    v.h[i] - out[i] >= BED_CUT
                })
                .count();
        }
        sum as f64 / rows.count() as f64
    }

    /// HL23: with the river memory the bed cut into the valley floor is wider downstream, where
    /// the discharge is higher, and wider than the bed of the plain droplets.
    #[test]
    fn river_memory_widens_the_bed_downstream() {
        let v = valley(Region::on_grid(1.0, 0, 0, 120, 260));
        let rivers = river_run(&v, &river_drops());
        let plain = run(v.r, &v.h, None, &river_drops(), |_| Ok(())).unwrap();
        let (down, up) = (20..80, 160..220);
        let width = |o: &DropOut, rows| bed_width(&v, &o.h, rows);
        let (rd, ru) = (width(&rivers, down.clone()), width(&rivers, up.clone()));
        let (pd, pu) = (width(&plain, down), width(&plain, up));
        println!(
            "bed width rivers: up {ru:.1} px, down {rd:.1} px; plain: up {pu:.1}, down {pd:.1}"
        );
        assert!(rd > 2.0 * ru.max(1.0), "rivers: {ru} -> {rd}");
        assert!(rd > 2.0 * pd.max(1.0), "plain {pd}, rivers {rd}");
    }

    /// HL23: the halo bound holds at the largest number of rounds a node allows: a tile with
    /// exactly `halo_px_rivers` of margin gives the bits of the whole.
    #[test]
    fn river_tiles_agree_with_the_whole_at_the_most_rounds() {
        let c = crate::hydraulic::river_drop_cfg(1.0, 5, crate::hydraulic::MAX_RIVER_ROUNDS);
        let halo = halo_px_rivers(&c, &river());
        let whole = valley(Region::on_grid(1.0, -420, -420, 940, 940));
        let wo = river_run(&whole, &c);
        let out = Region::on_grid(1.0, 41, 63, 37, 29);
        let tile = valley(out.expand_px(halo));
        let to = river_run(&tile, &c);
        let a = crate::common::crop_vec(&wo.h, whole.r, out).unwrap();
        let b = crate::common::crop_vec(&to.h, tile.r, out).unwrap();
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert_eq!(bits(&a), bits(&b), "halo {halo} px");
        let moved = a
            .iter()
            .zip(crate::common::crop_vec(&whole.h, whole.r, out).unwrap())
            .filter(|(x, y)| **x != *y)
            .count();
        assert!(moved > 100, "the tile is not eroded: {moved}");
    }

    /// HL23: the river droplets give the same bits for 1, 2, 4 and 7 threads (plan 2.9).
    #[test]
    fn river_same_bits_for_every_thread_count() {
        let v = valley(Region::on_grid(1.0, 3, -7, 150, 200));
        let go = || river_run(&v, &river_drops());
        let pool = |t| terrane_core::eval::threads::EvalPool::new("test", t, 0).unwrap();
        let a = pool(1).install(go);
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        for t in [2, 4, 7] {
            let b = pool(t).install(go);
            assert_eq!(bits(&a.h), bits(&b.h), "{t} threads");
            assert_eq!(bits(&a.density), bits(&b.density), "{t} threads");
        }
    }

    /// HL23: the maps stay in range (share 0..1, mean flow at most 1 long), also with NaN in the
    /// seed, and a seed of the wrong size is an error.
    #[test]
    fn river_maps_stay_in_range() {
        let rc = river();
        let discharge = [0.0, 0.5, 1.0, 3.0, f32::NAN];
        let direction = [[0.0, 1.0]; 5];
        let mut maps = RiverMaps::new(
            &rc,
            FlowSeed {
                discharge: &discharge,
                direction: &direction,
            },
        );
        maps.remember(&[0.0, 100.0, 4.0, 1.0, 2.0], &[[50.0, 0.0]; 5]);
        maps.remember(&[1e6, 0.0, 4.0, 1.0, 2.0], &[[1e6, 1e6]; 5]);
        for (q, m) in maps.share.iter().zip(&maps.momentum) {
            assert!((0.0..=1.0).contains(q), "{q}");
            assert!((m[0] * m[0] + m[1] * m[1]).sqrt() <= 1.0 + 1e-6, "{m:?}");
        }
        assert_eq!(maps.share[2], 1.0);
        let v = valley(Region::on_grid(1.0, 0, 0, 20, 20));
        let bad = FlowSeed {
            discharge: &v.discharge[..10],
            direction: &v.direction,
        };
        let e = run_rivers(
            v.r,
            &v.h,
            &river_drops(),
            &river(),
            bad,
            &Cancel::default(),
            |_| Ok(()),
        );
        assert!(matches!(e, Err(NodeError::Contract(_))));
    }
}
