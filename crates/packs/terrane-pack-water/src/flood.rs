//! The constrained local flood of the Water Bodies tile phase (plan 3.12, critic finding 16).
//!
//! Inputs: the coarse body table of `prepare` (a label per coarse cell, a dilated candidate
//! label, the interior cells and the filled surface at S) and the fine height of the tile with
//! its halo. A fine pixel is water of body `b` when
//!
//! 1. its coarse cell is within [`DILATE`] cells of `b` (`b` is one of the [`CANDS`] nearest
//!    bodies of the cell; the nearest body that takes the pixel wins),
//! 2. its height is below the fine level of `b`, and, when the cell is not a cell of `b`, the
//!    filled surface (bilinear at the pixel) is not below the coarse level of `b` (the pixel
//!    does not lie where the ground drains away from `b`), and
//! 3. it is 4-connected, through such pixels, to a **seed**: a pixel below the level inside an
//!    interior coarse cell of `b` (a lake cell whose 8 neighbours are lake cells, or the deepest
//!    cell).
//!
//! **Level clamp.** For a small lake (its window, the coarse box of the lake and its outlet
//! grown by [`DILATE`] cells, is at most [`WINDOW_PX`] fine pixels wide and high) the fine level
//! is `min(coarse level, fine spill height)`. The spill height is the lowest height a path from
//! a seed must climb to reach a pixel whose coarse cell lies outside the lake and drains below
//! its level (minimax search inside the window). So a lake ends at its real fine pass. Larger
//! bodies keep the coarse level (they are wider than any tile halo can see).
//!
//! **Tile invariance.** Connectivity (rule 3) is computed per world-aligned block of [`BLOCK_PX`]
//! pixels inside the block grown by [`WINDOW_PX`]: the answer for a pixel depends only on the
//! world data inside its block's window, never on the tile. The clamp window of a small lake is
//! no wider than [`WINDOW_PX`], so it lies inside the window of every block the lake touches.
//! The node's halo is therefore `band + BLOCK_PX + WINDOW_PX`.

use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use terrane_core::error::NodeError;
use terrane_core::ops::par;
use terrane_core::region::Region;

/// Size of the world-aligned blocks of the connectivity pass, in fine pixels.
pub const BLOCK_PX: u32 = 64;
/// Margin of a block's connectivity window, and the largest clamp window, in fine pixels.
pub const WINDOW_PX: u32 = 128;
/// Dilation of the coarse lake mask, in coarse cells.
pub const DILATE: i64 = 2;
/// A dilated cell whose filled surface is this far below a body's coarse level drains away
/// from the body (it lies beyond the outlet, or in a hollow behind the rim).
const DRAINED_M: f32 = 0.01;
/// Most candidate bodies per coarse cell.
pub const CANDS: usize = 3;
/// Candidate bodies of a coarse cell, id + 1, nearest first (0 = none).
pub type Cands = [u32; CANDS];

/// Kind of a water body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Sea,
    Lake,
    /// Water below a fixed level (Water Bodies' Below level joined to the edge, HR10): fresh
    /// water like a lake, but its level is never clamped to a fine pass.
    Level,
}

/// One water body of the coarse table.
#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub kind: BodyKind,
    /// Coarse level (metres).
    pub level: f32,
    /// Coarse cell box `[x0, y0, x1, y1]` (inclusive, cells of the coarse region) of the body
    /// and its outlet.
    pub bbox: [i64; 4],
    /// The lake was raised by a dam (its outlet is on the dam).
    pub dam: bool,
}

/// The coarse state the flood reads.
#[derive(Clone, Debug)]
pub struct Coarse {
    /// The coarse grid (the `prepare` region at S).
    pub region: Region,
    /// Body id + 1 per cell (0 = no body).
    pub label: Arc<Vec<u32>>,
    /// The nearest [`CANDS`] bodies within [`DILATE`] cells.
    pub cand: Arc<Vec<Cands>>,
    /// Seed cells.
    pub interior: Arc<Vec<bool>>,
    /// Filled surface at S.
    pub filled: Arc<Vec<f32>>,
    pub bodies: Arc<Vec<Body>>,
}

impl Coarse {
    /// Body index of label `l` (`l >= 1`).
    fn body(&self, l: u32) -> Option<&Body> {
        self.bodies.get(l.wrapping_sub(1) as usize)
    }
}

/// Map from the fine pixels of a region to coarse cells.
struct CellMap {
    cx: Vec<i64>,
    cy: Vec<i64>,
    /// Bilinear sample positions (lower cell, weight of the upper cell) per column and row.
    bx: Vec<(i64, f32)>,
    by: Vec<(i64, f32)>,
    cw: i64,
    ch: i64,
}

impl CellMap {
    fn new(c: &Region, f: &Region) -> Self {
        let [ox, oy] = c.world_px();
        let [fx, fy] = f.world_px();
        let k = c.px / f.px;
        let map =
            |i: i64, o: i64, fo: i64| ((((fo + i) as f64 + 0.5) / k) + 1e-9).floor() as i64 - o;
        let lin = |i: i64, o: i64, fo: i64| {
            let u = ((fo + i) as f64 + 0.5) / k - 0.5 - o as f64;
            let u0 = u.floor();
            (u0 as i64, (u - u0) as f32)
        };
        Self {
            cx: (0..f.w as i64).map(|x| map(x, ox, fx)).collect(),
            cy: (0..f.h as i64).map(|y| map(y, oy, fy)).collect(),
            bx: (0..f.w as i64).map(|x| lin(x, ox, fx)).collect(),
            by: (0..f.h as i64).map(|y| lin(y, oy, fy)).collect(),
            cw: c.w as i64,
            ch: c.h as i64,
        }
    }

    /// Bilinear sample of a coarse grid at a fine pixel (edges clamped).
    fn bilinear(&self, g: &[f32], x: usize, y: usize) -> f32 {
        let (x0, tx) = self.bx[x];
        let (y0, ty) = self.by[y];
        let cxk = |v: i64| v.clamp(0, self.cw - 1);
        let cyk = |v: i64| v.clamp(0, self.ch - 1);
        let at = |xx: i64, yy: i64| g[(cyk(yy) * self.cw + cxk(xx)) as usize];
        let a = at(x0, y0) + (at(x0 + 1, y0) - at(x0, y0)) * tx;
        let b = at(x0, y0 + 1) + (at(x0 + 1, y0 + 1) - at(x0, y0 + 1)) * tx;
        a + (b - a) * ty
    }

    #[inline]
    fn cell(&self, x: usize, y: usize) -> Option<usize> {
        let (cx, cy) = (self.cx[x], self.cy[y]);
        if cx < 0 || cy < 0 || cx >= self.cw || cy >= self.ch {
            None
        } else {
            Some((cy * self.cw + cx) as usize)
        }
    }
}

/// Fine pixel range (world pixel indices, inclusive) whose centres lie in coarse cells
/// `c0..=c1` (world cell indices) for a ratio `k = px_coarse / px_fine`.
fn fine_range(c0: i64, c1: i64, k: f64) -> (i64, i64) {
    let lo = (c0 as f64 * k - 0.5 - 1e-9).ceil() as i64;
    let hi = ((c1 + 1) as f64 * k - 0.5 - 1e-9).ceil() as i64 - 1;
    (lo, hi.max(lo))
}

/// Fine world pixel box `[x0, y0, x1, y1]` (inclusive) of body `b`'s clamp window.
fn clamp_window(c: &Coarse, b: &Body, fine_px: f64) -> [i64; 4] {
    let [ox, oy] = c.region.world_px();
    let k = c.region.px / fine_px;
    let (x0, x1) = fine_range(ox + b.bbox[0] - DILATE, ox + b.bbox[2] + DILATE, k);
    let (y0, y1) = fine_range(oy + b.bbox[1] - DILATE, oy + b.bbox[3] + DILATE, k);
    [x0, y0, x1, y1]
}

/// True when body `b` is small enough for the level clamp at pixel size `fine_px`.
pub fn is_small(c: &Coarse, b: &Body, fine_px: f64) -> bool {
    if b.kind != BodyKind::Lake {
        return false;
    }
    let w = clamp_window(c, b, fine_px);
    w[2] - w[0] < WINDOW_PX as i64 && w[3] - w[1] < WINDOW_PX as i64
}

/// The flood result on the compute area.
#[derive(Clone, Debug, PartialEq)]
pub struct FineWater {
    /// Body id + 1 per pixel of the area (0 = dry).
    pub body: Vec<u32>,
    /// Fine level per body (the coarse level unless clamped).
    pub levels: Vec<f32>,
}

/// Order-preserving map of a finite f32 to u32 (the heap key of the spill search).
#[inline]
fn key(v: f32) -> u32 {
    let b = v.to_bits();
    if b & 0x8000_0000 != 0 {
        !b
    } else {
        b | 0x8000_0000
    }
}

/// The inverse of [`key`].
#[inline]
fn unkey(k: u32) -> f32 {
    f32::from_bits(if k & 0x8000_0000 != 0 {
        k & 0x7fff_ffff
    } else {
        !k
    })
}

/// The in-bounds 4-neighbours of `(x, y)` in a `w x h` grid, as indices, in the order east,
/// north, west, south (+x, +y, -x, -y; +y is north).
fn neighbours4(x: usize, y: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    [(1i64, 0i64), (0, 1), (-1, 0), (0, -1)]
        .into_iter()
        .filter_map(move |(dx, dy)| {
            let nx = x as i64 + dx;
            let ny = y as i64 + dy;
            if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                None
            } else {
                Some(ny as usize * w + nx as usize)
            }
        })
}

/// Fine spill height of body `id` (index) inside its clamp window, `None` when no path leaves.
fn spill(
    c: &Coarse,
    map: &CellMap,
    h: &[f32],
    hr: &Region,
    id: usize,
    win: [i64; 4],
) -> Option<f32> {
    let b = &c.bodies[id];
    let l = id as u32 + 1;
    let [fx, fy] = hr.world_px();
    let x0 = (win[0] - fx) as usize;
    let y0 = (win[1] - fy) as usize;
    let ww = (win[2] - win[0] + 1) as usize;
    let wh = (win[3] - win[1] + 1) as usize;
    let w = hr.w as usize;
    let mut done = vec![false; ww * wh];
    let mut heap: BinaryHeap<Reverse<(u32, u32)>> = BinaryHeap::new();
    for y in 0..wh {
        for x in 0..ww {
            let (gx, gy) = (x0 + x, y0 + y);
            let Some(cell) = map.cell(gx, gy) else {
                continue;
            };
            let v = h[gy * w + gx];
            if c.label[cell] == l && c.interior[cell] && v < b.level {
                heap.push(Reverse((key(v), (y * ww + x) as u32)));
            }
        }
    }
    while let Some(Reverse((k, i))) = heap.pop() {
        let i = i as usize;
        if done[i] {
            continue;
        }
        done[i] = true;
        let (x, y) = (i % ww, i / ww);
        let (gx, gy) = (x0 + x, y0 + y);
        if let Some(cell) = map.cell(gx, gy)
            && c.label[cell] != l
            && c.filled[cell] < b.level
        {
            return Some(unkey(k));
        }
        for j in neighbours4(x, y, ww, wh) {
            if done[j] {
                continue;
            }
            let (nx, ny) = (j % ww, j / ww);
            let v = h[(y0 + ny) * w + x0 + nx];
            heap.push(Reverse((k.max(key(v)), j as u32)));
        }
    }
    None
}

/// Runs the constrained flood. `h` is the fine height on `hr` (the input region); `area` is the
/// compute area (inside `hr`, grown by the block margin and window). Returns the body per pixel
/// of `area`.
pub fn fine_water(
    c: &Coarse,
    h: &[f32],
    hr: Region,
    area: Region,
    cancel: Option<&AtomicBool>,
) -> Result<FineWater, NodeError> {
    let map = CellMap::new(&c.region, &hr);
    let cover = BlockCover::of(&area);
    let [hx, hy] = hr.world_px();
    let need = cover.need;
    if need[0] < hx || need[1] < hy || need[2] >= hx + hr.w as i64 || need[3] >= hy + hr.h as i64 {
        return Err(NodeError::Contract(format!(
            "water bodies: input region {hr:?} does not hold the flood windows of {area:?}"
        )));
    }
    let present = bodies_in_cover(c, &map, need, [hx, hy]);
    let (levels, active) = clamp_levels(c, &map, h, &hr, &present, cancel)?;
    let flood = BlockFlood {
        c,
        map: &map,
        h,
        w: hr.w as usize,
        origin: [hx, hy],
        active: &active,
        levels: &levels,
    };
    let blocks = cover.blocks();
    let stop = AtomicBool::new(false);
    let results = par::map_chunks(blocks.len(), 1, |range| {
        let mut out = Vec::new();
        for bi in range {
            if stop.load(Ordering::Relaxed) || cancel.is_some_and(|f| f.load(Ordering::Relaxed)) {
                stop.store(true, Ordering::Relaxed);
                return out;
            }
            out.push(flood.block(blocks[bi], &area));
        }
        out
    });
    if stop.load(Ordering::Relaxed) {
        return Err(NodeError::Cancelled);
    }
    Ok(FineWater {
        body: paste_blocks(results.into_iter().flatten(), &area),
        levels,
    })
}

/// The world-aligned blocks that cover a compute area, and the fine pixel box their windows
/// need.
struct BlockCover {
    /// Block indices `[x0, y0, x1, y1]` (inclusive).
    blocks: [i64; 4],
    /// World pixel box `[x0, y0, x1, y1]` (inclusive) of the blocks grown by [`WINDOW_PX`].
    need: [i64; 4],
}

impl BlockCover {
    fn of(area: &Region) -> Self {
        let [ax, ay] = area.world_px();
        let bp = BLOCK_PX as i64;
        let bx0 = ax.div_euclid(bp);
        let by0 = ay.div_euclid(bp);
        let bx1 = (ax + area.w as i64 - 1).div_euclid(bp);
        let by1 = (ay + area.h as i64 - 1).div_euclid(bp);
        let m = WINDOW_PX as i64;
        let need = [
            bx0 * bp - m,
            by0 * bp - m,
            (bx1 + 1) * bp + m - 1,
            (by1 + 1) * bp + m - 1,
        ];
        Self {
            blocks: [bx0, by0, bx1, by1],
            need,
        }
    }

    /// The block indices `(bx, by)`, row by row.
    fn blocks(&self) -> Vec<(i64, i64)> {
        let [bx0, by0, bx1, by1] = self.blocks;
        (by0..=by1)
            .flat_map(|by| (bx0..=bx1).map(move |bx| (bx, by)))
            .collect()
    }
}

/// The bodies that are a candidate of some coarse cell under the blocks of `need` (the block
/// cover without its window margin). `origin` is the world pixel of the input's first pixel.
fn bodies_in_cover(c: &Coarse, map: &CellMap, need: [i64; 4], origin: [i64; 2]) -> BTreeSet<u32> {
    let [hx, hy] = origin;
    let m = WINDOW_PX as i64;
    let mut present = BTreeSet::new();
    for y in (need[1] + m - hy) as usize..=(need[3] - m - hy) as usize {
        let mut last = usize::MAX;
        for x in (need[0] + m - hx) as usize..=(need[2] - m - hx) as usize {
            if let Some(cell) = map.cell(x, y)
                && cell != last
            {
                last = cell;
                for &l in &c.cand[cell] {
                    if l != 0 {
                        present.insert(l);
                    }
                }
            }
        }
    }
    present
}

/// The fine level of every body and whether it is present: a small lake whose clamp window
/// lies inside the input gets `min(coarse level, fine spill height)`.
fn clamp_levels(
    c: &Coarse,
    map: &CellMap,
    h: &[f32],
    hr: &Region,
    present: &BTreeSet<u32>,
    cancel: Option<&AtomicBool>,
) -> Result<(Vec<f32>, Vec<bool>), NodeError> {
    let [hx, hy] = hr.world_px();
    let mut levels: Vec<f32> = c.bodies.iter().map(|b| b.level).collect();
    let mut active = vec![false; c.bodies.len()];
    for &l in present {
        let id = (l - 1) as usize;
        let Some(b) = c.body(l) else { continue };
        active[id] = true;
        if is_small(c, b, hr.px) {
            let win = clamp_window(c, b, hr.px);
            let inside = win[0] >= hx
                && win[1] >= hy
                && win[2] < hx + hr.w as i64
                && win[3] < hy + hr.h as i64;
            if inside && let Some(s) = spill(c, map, h, hr, id, win) {
                levels[id] = levels[id].min(s);
            }
        }
        if cancel.is_some_and(|f| f.load(Ordering::Relaxed)) {
            return Err(NodeError::Cancelled);
        }
    }
    Ok((levels, active))
}

/// The wet test and the window flood of the blocks.
struct BlockFlood<'a> {
    c: &'a Coarse,
    map: &'a CellMap,
    /// Fine heights on the input region, `w` pixels wide.
    h: &'a [f32],
    w: usize,
    /// World pixel of the input's first pixel.
    origin: [i64; 2],
    active: &'a [bool],
    levels: &'a [f32],
}

/// The candidate bodies of a pixel: (label, is seed) per candidate slot, label 0 = not wet.
type Wet = [(u32, bool); CANDS];

/// The bodies of one block: its box `(x0, y0, x1, y1)` in world pixels (inclusive) and the
/// body per pixel, row by row.
type BlockBodies = (i64, i64, i64, i64, Vec<u32>);

impl BlockFlood<'_> {
    /// The candidate bodies of an input pixel.
    fn wet(&self, x: usize, y: usize) -> Wet {
        let c = self.c;
        let mut out = [(0u32, false); CANDS];
        let Some(cell) = self.map.cell(x, y) else {
            return out;
        };
        let v = self.h[y * self.w + x];
        let mut fill = f32::NAN;
        for (o, &l) in out.iter_mut().zip(c.cand[cell].iter()) {
            let id = l.wrapping_sub(1) as usize;
            // A dilated cell that drains below the coarse level is beyond the outlet.
            let drained = c.label[cell] != l
                && c.bodies.get(id).is_some_and(|b| {
                    if fill.is_nan() {
                        fill = self.map.bilinear(&c.filled, x, y);
                    }
                    fill < b.level - DRAINED_M
                });
            if l != 0 && self.active[id] && !drained && v < self.levels[id] {
                *o = (l, c.interior[cell] && c.label[cell] == l);
            }
        }
        out
    }

    /// The bodies of block `(bx, by)` inside `area`. Pixels whose body is not decided by
    /// [`quick_body`] take the result of the window flood.
    fn block(&self, (bx, by): (i64, i64), area: &Region) -> BlockBodies {
        let [hx, hy] = self.origin;
        let [ax, ay] = area.world_px();
        let bp = BLOCK_PX as i64;
        // The block inside the area, in world pixels.
        let gx0 = (bx * bp).max(ax);
        let gy0 = (by * bp).max(ay);
        let gx1 = ((bx + 1) * bp - 1).min(ax + area.w as i64 - 1);
        let gy1 = ((by + 1) * bp - 1).min(ay + area.h as i64 - 1);
        // Quick cases: nothing wet, or every wet pixel is a seed.
        let mut any_band = false;
        let mut vals = Vec::with_capacity(((gx1 - gx0 + 1) * (gy1 - gy0 + 1)) as usize);
        for gy in gy0..=gy1 {
            for gx in gx0..=gx1 {
                let v = quick_body(&self.wet((gx - hx) as usize, (gy - hy) as usize));
                any_band |= v.is_none();
                vals.push(v.unwrap_or(u32::MAX));
            }
        }
        if any_band {
            let m = WINDOW_PX as i64;
            let (wx0, wy0) = (bx * bp - m, by * bp - m);
            let ww = (bp + 2 * m) as usize;
            let (lab, seen) = self.flood_window(wx0, wy0, ww);
            let mut k = 0;
            for gy in gy0..=gy1 {
                for gx in gx0..=gx1 {
                    if vals[k] == u32::MAX {
                        let i = ((gy - wy0) as usize) * ww + (gx - wx0) as usize;
                        vals[k] = (0..CANDS).find(|&s| seen[i][s]).map_or(0, |s| lab[i][s].0);
                    }
                    k += 1;
                }
            }
        }
        (gx0, gy0, gx1, gy1, vals)
    }

    /// Flood the square window of `ww` pixels at world pixel `(wx0, wy0)` from its seeds,
    /// 4-connected per candidate body. Returns the candidates and the reached slots per pixel.
    fn flood_window(&self, wx0: i64, wy0: i64, ww: usize) -> (Vec<Wet>, Vec<[bool; CANDS]>) {
        let [hx, hy] = self.origin;
        let wh = ww;
        let mut lab = vec![[(0u32, false); CANDS]; ww * wh];
        let mut seen = vec![[false; CANDS]; ww * wh];
        let mut q = VecDeque::new();
        for y in 0..wh {
            for x in 0..ww {
                let gx = (wx0 + x as i64 - hx) as usize;
                let gy = (wy0 + y as i64 - hy) as usize;
                let i = y * ww + x;
                lab[i] = self.wet(gx, gy);
                for k in 0..CANDS {
                    if lab[i][k].1 {
                        seen[i][k] = true;
                        q.push_back((i as u32, k as u8));
                    }
                }
            }
        }
        while let Some((i, k)) = q.pop_front() {
            let i = i as usize;
            let l = lab[i][k as usize].0;
            for j in neighbours4(i % ww, i / ww, ww, wh) {
                if let Some(kj) = lab[j].iter().position(|e| e.0 == l)
                    && !seen[j][kj]
                {
                    seen[j][kj] = true;
                    q.push_back((j as u32, kj as u8));
                }
            }
        }
        (lab, seen)
    }
}

/// The body of a pixel when every candidate is decided without the flood: `Some(0)` when dry,
/// `Some(l)` when the first wet candidate is a seed, `None` when the flood must decide.
fn quick_body(v: &Wet) -> Option<u32> {
    for &(l, seed) in v {
        if l == 0 {
            continue;
        }
        return if seed { Some(l) } else { None };
    }
    Some(0)
}

/// The block results onto the compute area.
fn paste_blocks(blocks: impl Iterator<Item = BlockBodies>, area: &Region) -> Vec<u32> {
    let [ax, ay] = area.world_px();
    let aw = area.w as usize;
    let mut body = vec![0u32; area.pixel_count() as usize];
    for (gx0, gy0, gx1, _gy1, vals) in blocks {
        let bw = (gx1 - gx0 + 1) as usize;
        for (k, v) in vals.into_iter().enumerate() {
            let x = (gx0 - ax) as usize + k % bw;
            let y = (gy0 - ay) as usize + k / bw;
            body[y * aw + x] = v;
        }
    }
    body
}

/// Halo in fine pixels of the flood itself (without the shore band).
pub const fn halo_px() -> u32 {
    BLOCK_PX + WINDOW_PX
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A coarse 8 x 8 grid at 16 m with one lake of 2 x 2 cells in the middle.
    fn coarse_one_lake(level: f32) -> Coarse {
        let r = Region::on_grid(16.0, 0, 0, 8, 8);
        let mut label = vec![0u32; 64];
        for (x, y) in [(3, 3), (4, 3), (3, 4), (4, 4)] {
            label[y * 8 + x] = 1;
        }
        let mut cand = vec![[0u32; CANDS]; 64];
        for y in 1..7 {
            for x in 1..7 {
                cand[y * 8 + x][0] = 1;
            }
        }
        let mut interior = vec![false; 64];
        interior[3 * 8 + 3] = true;
        // The rim holds the level; the ground drains below it only east of x = 6.
        let filled: Vec<f32> = (0..64)
            .map(|i| if i % 8 >= 6 { level - 5.0 } else { level })
            .collect();
        Coarse {
            region: r,
            label: Arc::new(label),
            cand: Arc::new(cand),
            interior: Arc::new(interior),
            filled: Arc::new(filled),
            bodies: Arc::new(vec![Body {
                kind: BodyKind::Lake,
                level,
                bbox: [3, 3, 5, 4],
                dam: false,
            }]),
        }
    }

    fn fine(r: Region, f: impl Fn(i64, i64) -> f32) -> Vec<f32> {
        let [ox, oy] = r.world_px();
        (0..r.pixel_count() as i64)
            .map(|i| f(ox + i % r.w as i64, oy + i / r.w as i64))
            .collect()
    }

    fn run(c: &Coarse, h: &dyn Fn(i64, i64) -> f32, area: Region) -> FineWater {
        let hr = area.expand_px(halo_px() + 2);
        let hv = fine(hr, h);
        fine_water(c, &hv, hr, area, None).unwrap()
    }

    #[test]
    fn hollow_behind_a_thin_ridge_stays_dry_and_shore_is_fine() {
        // Fine 4 m pixels (ratio 4): a bowl around (64, 64) m, a thin ridge at x = 80 px...
        let c = coarse_one_lake(10.0);
        let h = |x: i64, y: i64| {
            let (fx, fy) = (x as f32 * 4.0 + 2.0, y as f32 * 4.0 + 2.0);
            let d = ((fx - 64.0) * (fx - 64.0) + (fy - 64.0) * (fy - 64.0)).sqrt();
            if (fx - 90.0).abs() < 3.0 {
                20.0 // thin ridge, higher than the level
            } else if fx > 90.0 && fx < 100.0 && (fy - 64.0).abs() < 10.0 {
                0.0 // a hollow behind the ridge, inside the dilated mask
            } else {
                d * 0.4
            }
        };
        let area = Region::on_grid(4.0, 0, 0, 32, 32);
        let r = run(&c, &h, area);
        let at = |x: usize, y: usize| r.body[y * 32 + x];
        assert_eq!(at(16, 16), 1); // the lake centre
        // Hollow at fx 95 m -> px 23, fy 64 -> px 15.
        assert_eq!(at(23, 15), 0, "hollow behind the ridge must stay dry");
        // The shore follows the fine height: d * 0.4 < 10 -> d < 25 m.
        assert_eq!(at(16 + 5, 16), 1); // d = 22 m
        assert_eq!(at(16, 16 + 7), 0); // d = 30 m
    }

    #[test]
    fn level_is_clamped_to_the_fine_pass() {
        // Bowl with a notch at 6 m leading to the lower outside on the east side.
        let c = coarse_one_lake(10.0);
        let h = |x: i64, y: i64| {
            let (fx, fy) = (x as f32 * 4.0 + 2.0, y as f32 * 4.0 + 2.0);
            let d = ((fx - 64.0) * (fx - 64.0) + (fy - 64.0) * (fy - 64.0)).sqrt();
            let bowl = d * 0.4;
            if (fy - 64.0).abs() < 3.0 && fx > 64.0 {
                bowl.min(6.0) - if fx > 110.0 { 6.0 } else { 0.0 }
            } else {
                bowl
            }
        };
        let r = run(&c, &h, Region::on_grid(4.0, 0, 0, 32, 32));
        assert!((r.levels[0] - 6.0).abs() < 1e-6, "{:?}", r.levels);
    }

    #[test]
    fn tiles_equal_whole() {
        let c = coarse_one_lake(10.0);
        let h = |x: i64, y: i64| {
            let (fx, fy) = (x as f32 * 4.0 + 2.0, y as f32 * 4.0 + 2.0);
            let d = ((fx - 64.0) * (fx - 64.0) + (fy - 64.0) * (fy - 64.0)).sqrt();
            d * 0.4 + ((x * 7 + y * 13) % 5) as f32 * 0.3
        };
        let whole = run(&c, &h, Region::on_grid(4.0, -3, -5, 40, 41));
        for (tx, ty, tw, th) in [(-3, -5, 17, 9), (14, 4, 23, 30), (0, 20, 37, 16)] {
            let t = Region::on_grid(4.0, tx, ty, tw, th);
            let part = run(&c, &h, t);
            for y in 0..th as i64 {
                for x in 0..tw as i64 {
                    let wv = whole.body[((ty + y + 5) * 40 + tx + x + 3) as usize];
                    assert_eq!(part.body[(y * tw as i64 + x) as usize], wv);
                }
            }
        }
    }

    #[test]
    fn small_and_fine_range() {
        assert_eq!(fine_range(0, 0, 4.0), (0, 3));
        assert_eq!(fine_range(2, 3, 4.0), (8, 15));
        assert_eq!(fine_range(5, 5, 1.0), (5, 5));
        let c = coarse_one_lake(10.0);
        assert!(is_small(&c, &c.bodies[0], 4.0));
        assert!(!is_small(&c, &c.bodies[0], 0.25));
    }

    #[test]
    fn unkey_inverts_key_and_key_keeps_the_order() {
        let vals = [-1e6f32, -2.5, -0.0, 0.0, 1e-3, 7.25, 3e5];
        for v in vals {
            assert_eq!(unkey(key(v)).to_bits(), v.to_bits());
        }
        for w in vals.windows(2) {
            assert!(key(w[0]) <= key(w[1]));
        }
    }

    #[test]
    fn neighbours4_go_east_north_west_south_inside_the_grid() {
        assert_eq!(
            neighbours4(1, 1, 3, 3).collect::<Vec<_>>(),
            vec![5, 7, 3, 1]
        );
        assert_eq!(neighbours4(0, 0, 3, 3).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(neighbours4(2, 2, 3, 3).collect::<Vec<_>>(), vec![7, 5]);
    }
}
