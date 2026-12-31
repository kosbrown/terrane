//! Easy walking and passes: many walks between start points in all parts of the world. Where many
//! of them go, the land lets people pass. The highest saddle of a walk is a pass.
//!
//! The walks are Dijkstra's least cost ways on the work grid, in whole decimetres of level
//! ground. A walker can go to 16 directions (8 neighbours and 8 "knight" moves), so that a way
//! over a plain has no sharp corners of 45 degrees.
//!
//! People also come from outside. The land there is not known, so it is the mirror picture of the
//! land inside: level ground at the map edge gets the same value as level ground in the middle.

use super::pick::{Candidate, spaced};
use super::river::StreamFlow;
use super::{MOST_PLACES, WayPlace, near_edge, size_factor};
use crate::land::{Cancel, Land, WorkGrid, down, field, up};
use crate::names::class;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::ops::Range;
use terrane_core::error::NodeError;
use terrane_core::field::FieldKind;
use terrane_core::ops::distance::edt_banded;
use terrane_core::ops::{fmath, par};

/// Blocks with one start point, along the shorter side of the world.
const BLOCKS: u32 = 8;
/// A walk goes to start points up to this many blocks away, and may leave that square by one.
const FAR_BLOCKS: u32 = 3;
const DETOUR_BLOCKS: u32 = 1;
/// Nobody makes a walk that costs this many times the straight level way.
const WORST_WAY: f64 = 10.0;
/// The first and the last part of a walk do not count, as a part of a block: else each start
/// point would be a star of ways.
const ENDS: f64 = 0.5;
/// A block has no start point when its best cell is this much higher than the one of a block
/// beside it (m on a world of 16 km and more). People live down there, not on the ridge.
const HIGH_START_M: f64 = 250.0;

/// The cost of a grade `g`: `exp(CLIMB g) (1 + (g / STEEP)^2)`.
const CLIMB: f64 = 3.5;
const STEEP: f64 = 0.12;
/// Nobody walks over ground that is steeper than this (degrees, 58 %), also not in bends.
const TOO_STEEP_DEG: f32 = 30.0;
/// Ways along the map edge are not natural: the land outside is not known.
const EDGE_COST: f64 = 3.0;
/// A stream costs a detour (m) from this much ground behind it (km2) on.
const FORD_M: f64 = 150.0;
const FORD_FROM_KM2: f32 = 2.0;
const FORD_FULL_KM2: f64 = 20.0;
const FORD_MOST: f64 = 3.0;
/// Most extra cost of dry land far from fresh water.
const THIRST: f64 = 1.5;
/// Reach (m) at which the distances of thirst are 500 and 3000 m.
const FULL_REACH_M: f64 = 2000.0;

/// Walks for the best value of Easy Walking, less one.
const MANY_WALKS: f64 = 40.0;
/// Easy Walking falls from full to 0 between these parts of the reach.
const EASY_FADE: (f64, f64) = (0.1, 0.6);

/// A saddle rises on two opposite sides within this part of the reach.
const SADDLE_REACH: f64 = 0.6;
/// by this many metres (on a world of 16 km and more).
const SADDLE_RISE_M: f64 = 60.0;
/// Least distance between two passes (m on a world of 16 km and more, and cells of S).
const PASS_SPACING_M: f64 = 3000.0;
const PASS_SPACING_CELLS: f64 = 6.0;
/// Walks over tops this close together (cells of the work grid) use the same pass.
const SAME_PASS_CELLS: u32 = 2;

/// Walks of these many start points run between two checks for a cancel.
const SOURCES_AT_ONCE: usize = 8;

/// Steps to a neighbour, and the two cells between the ends of a knight move. A diagonal step
/// has the two cells beside it.
type Step = ((i64, i64), [(i64, i64); 2]);
const STEPS: [Step; 16] = [
    ((1, 0), [(0, 0); 2]),
    ((-1, 0), [(0, 0); 2]),
    ((0, 1), [(0, 0); 2]),
    ((0, -1), [(0, 0); 2]),
    ((1, 1), [(1, 0), (0, 1)]),
    ((-1, -1), [(-1, 0), (0, -1)]),
    ((1, -1), [(1, 0), (0, -1)]),
    ((-1, 1), [(-1, 0), (0, 1)]),
    ((2, 1), [(1, 0), (1, 1)]),
    ((-2, -1), [(-1, 0), (-1, -1)]),
    ((2, -1), [(1, 0), (1, -1)]),
    ((-2, 1), [(-1, 0), (-1, 1)]),
    ((1, 2), [(0, 1), (1, 1)]),
    ((-1, -2), [(0, -1), (-1, -1)]),
    ((-1, 2), [(0, 1), (-1, 1)]),
    ((1, -2), [(0, -1), (1, -1)]),
];
/// Steps from here on are knight moves.
const FIRST_KNIGHT: usize = 8;
/// No way.
const CLOSED: u32 = u32::MAX;

/// Easy walking on the work grid, and the passes.
pub struct Walks {
    pub easy: Vec<f32>,
    /// Twice the number of walks through each cell.
    pub half_uses: Vec<u32>,
    pub passes: Vec<WayPlace>,
}

pub fn walks(
    land: &Land,
    g: &WorkGrid,
    flow: &StreamFlow,
    passes: f64,
    reach: f64,
    cancel: Cancel,
) -> Result<Walks, NodeError> {
    let slope = g.mean(&land.slope_deg);
    let blocks = Blocks::new(g);
    let ground = Ground::new(land, g, &blocks, &slope, flow, reach, cancel)?;
    let starts = ground.starts(&slope, &blocks);
    let starts = ground.without_high_ones(starts, &blocks, HIGH_START_M * size_factor(land));
    let saddles = ground.saddles(reach, SADDLE_RISE_M * size_factor(land));
    cancel()?;

    let mut half_uses = vec![0u32; g.len()];
    let mut tops = vec![0u32; g.len()];
    for some in starts.chunks(SOURCES_AT_ONCE) {
        cancel()?;
        let parts = par::map_chunks(some.len(), 1, |k| {
            let (block, from) = some[k.start];
            ground.walks_from((block, from), &blocks, &starts, &saddles)
        });
        for (cells, passes) in parts {
            cells.into_iter().for_each(|c| half_uses[c as usize] += 1);
            passes.into_iter().for_each(|c| tops[c as usize] += 1);
        }
    }
    cancel()?;
    Ok(Walks {
        easy: easy(g, &half_uses, reach),
        half_uses,
        passes: pick_passes(land, g, &tops, passes),
    })
}

/// The squares that have one start point each.
struct Blocks {
    size: f64,
    nx: u32,
    ny: u32,
    w: u32,
    h: u32,
}

impl Blocks {
    fn new(g: &WorkGrid) -> Self {
        let size = (f64::from(g.w.min(g.h)) / f64::from(BLOCKS)).max(1.0);
        let count = |cells: u32| ((f64::from(cells) / size).round() as u32).max(1);
        Self {
            size,
            nx: count(g.w),
            ny: count(g.h),
            w: g.w,
            h: g.h,
        }
    }

    /// The first cell of block `k` along one side that has `n` blocks and `cells` cells. Blocks
    /// outside the map are mirror pictures.
    fn first(&self, k: i64, n: u32, cells: u32) -> i64 {
        let (n, cells) = (i64::from(n), i64::from(cells));
        let inside = |k: i64| match k {
            k if k >= n => cells,
            k => ((k as f64 * self.size).round() as i64).min(cells),
        };
        match k {
            k if k < 0 => -inside(-k),
            k if k > n => 2 * cells - inside(2 * n - k),
            k => inside(k),
        }
    }

    /// Columns and rows of the square of `r` blocks around block `(x, y)`.
    fn around(&self, (x, y): (i64, i64), r: u32) -> (Range<i64>, Range<i64>) {
        let r = i64::from(r);
        let side = |k: i64, n: u32, cells: u32| {
            self.first(k - r, n, cells)..self.first(k + r + 1, n, cells)
        };
        (side(x, self.nx, self.w), side(y, self.ny, self.h))
    }

    /// Column and row of block `b`.
    fn xy(&self, b: u32) -> (i64, i64) {
        (i64::from(b % self.nx), i64::from(b / self.nx))
    }
}

/// Blocks between `a` and `b`: the longer one of the two directions.
fn blocks_between(a: (i64, i64), b: (i64, i64)) -> u32 {
    a.0.abs_diff(b.0).max(a.1.abs_diff(b.1)) as u32
}

/// The cell `(dx, dy)` from cell `i` in a grid of `w` x `h` cells.
fn beside(i: usize, (dx, dy): (i64, i64), w: i64, h: i64) -> Option<usize> {
    let (x, y) = (i as i64 % w + dx, i as i64 / w + dy);
    (x >= 0 && y >= 0 && x < w && y < h).then(|| (y * w + x) as usize)
}

/// The cell inside `0..n` that shows its mirror picture at `k`.
fn mirrored(k: i64, n: i64) -> i64 {
    match k {
        k if k < 0 => -1 - k,
        k if k >= n => 2 * n - 1 - k,
        k => k,
    }
}

/// The land on the work grid, as a walker sees it.
struct Ground {
    g: WorkGrid,
    h: Vec<f32>,
    open: Vec<bool>,
    /// Cells of the mirror picture outside each side of the map.
    pad: i64,
    /// Columns and rows with the mirror pictures.
    wide: (i64, i64),
    /// The cost of each step (decimetres), or [`CLOSED`]; for the wide grid.
    steps: Vec<[u32; 16]>,
}

impl Ground {
    fn new(
        land: &Land,
        g: &WorkGrid,
        blocks: &Blocks,
        slope: &[f32],
        flow: &StreamFlow,
        reach: f64,
        cancel: Cancel,
    ) -> Result<Self, NodeError> {
        let h = g.mean(&land.h);
        let open: Vec<bool> = g
            .share(&land.land)
            .iter()
            .zip(slope)
            .map(|(land, slope)| *land > 0.5 && *slope < TOO_STEEP_DEG)
            .collect();
        let ford: Vec<f64> = g
            .max(&flow.area_km2)
            .into_iter()
            .map(|a| match a > FORD_FROM_KM2 {
                true => FORD_M * (f64::from(a) / FORD_FULL_KM2).min(FORD_MOST),
                false => 0.0,
            })
            .collect();
        let mut hard = thirst(land, g, reach, cancel)?;
        for y in 0..g.h {
            for x in (0..g.w).filter(|x| near_edge(g, *x, y)) {
                hard[(y * g.w + x) as usize] *= EDGE_COST;
            }
        }
        cancel()?;
        let (w, rows) = (i64::from(g.w), i64::from(g.h));
        let pad = (f64::from(FAR_BLOCKS + DETOUR_BLOCKS) * blocks.size).round() as i64;
        let pad = pad.min(w).min(rows);
        let wide = (w + 2 * pad, rows + 2 * pad);
        let mut out = Self {
            g: *g,
            h,
            open,
            pad,
            wide,
            steps: Vec::new(),
        };
        let steps = par::map_chunks((wide.0 * wide.1) as usize, 1024, |r| {
            r.map(|i| std::array::from_fn(|k| out.step_cost(i, k, &hard, &ford)))
                .collect::<Vec<[u32; 16]>>()
        });
        out.steps = steps.into_iter().flatten().collect();
        Ok(out)
    }

    /// The cell of the map that cell `i` of the wide grid shows.
    fn shown(&self, i: usize) -> usize {
        let (x, y) = (i as i64 % self.wide.0, i as i64 / self.wide.0);
        let (w, h) = (i64::from(self.g.w), i64::from(self.g.h));
        (mirrored(y - self.pad, h) * w + mirrored(x - self.pad, w)) as usize
    }

    /// The cell of the map at cell `i` of the wide grid, when it is inside.
    fn inside(&self, i: u32) -> Option<u32> {
        let (x, y) = (i64::from(i) % self.wide.0, i64::from(i) / self.wide.0);
        let (x, y) = (x - self.pad, y - self.pad);
        let (w, h) = (i64::from(self.g.w), i64::from(self.g.h));
        (x >= 0 && y >= 0 && x < w && y < h).then(|| (y * w + x) as u32)
    }

    /// The cell of the wide grid at column and row `(x, y)` of the map.
    fn wide_cell(&self, x: i64, y: i64) -> u32 {
        ((y + self.pad) * self.wide.0 + x + self.pad) as u32
    }

    fn step_cost(&self, i: usize, k: usize, hard: &[f64], ford: &[f64]) -> u32 {
        let (to, between) = STEPS[k];
        let at = |d| beside(i, d, self.wide.0, self.wide.1).map(|j| self.shown(j));
        let (here, there) = (self.shown(i), at(to));
        let Some(j) = there.filter(|&j| self.open[here] && self.open[j]) else {
            return CLOSED;
        };
        let length = self.g.region.px * ((to.0 * to.0 + to.1 * to.1) as f64).sqrt();
        let climb = |a: f64, b: f64, length: f64| {
            let g = (a - b).abs() / length;
            length * fmath::exp64(CLIMB * g) * (1.0 + (g / STEEP) * (g / STEEP))
        };
        let (a, b) = (f64::from(self.h[here]), f64::from(self.h[j]));
        let mut fords = 0.5 * (ford[here] + ford[j]);
        let mut cost = climb(a, b, length);
        if k >= 4 {
            let [Some(m), Some(n)] = between.map(at) else {
                return CLOSED;
            };
            if !(self.open[m] && self.open[n]) {
                return CLOSED;
            }
            // a stream that passes between the two ends
            fords = fords.max(ford[m].min(ford[n]));
            if k >= FIRST_KNIGHT {
                let middle = 0.5 * (f64::from(self.h[m]) + f64::from(self.h[n]));
                cost = climb(a, middle, 0.5 * length) + climb(middle, b, 0.5 * length);
            }
        }
        let cost = 10.0 * (cost * 0.5 * (hard[here] + hard[j]) + fords);
        cost.round().clamp(1.0, 1e9) as u32
    }

    /// The best cell of each block that has land: block and cell. Level and low ground is best;
    /// of equal cells the one nearest to the middle of the block.
    fn starts(&self, slope: &[f32], blocks: &Blocks) -> Vec<(u32, u32)> {
        let value = |i: usize| f64::from(8.0 * slope[i] + 0.1 * self.h[i]);
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for i in (0..self.g.len()).filter(|&i| self.open[i]) {
            (low, high) = (low.min(value(i)), high.max(value(i)));
        }
        let step = ((high - low) / 256.0).max(1e-6);
        let best = |b: u32| {
            let (xs, ys) = blocks.around(blocks.xy(b), 0);
            let cells = |r: Range<i64>| r.start as u32..r.end as u32;
            let (xs, ys) = (cells(xs), cells(ys));
            let middle = |r: &Range<u32>| i64::from(r.start + r.end) / 2;
            let (mx, my) = (middle(&xs), middle(&ys));
            ys.flat_map(|y| xs.clone().map(move |x| (x, y)))
                .filter(|(x, y)| !near_edge(&self.g, *x, *y))
                .map(|(x, y)| (x, y, y * self.g.w + x))
                .filter(|(_, _, i)| self.open[*i as usize])
                .min_by_key(|(x, y, i)| {
                    let rank = ((value(*i as usize) - low) / step).round() as u32;
                    let (dx, dy) = (i64::from(*x) - mx, i64::from(*y) - my);
                    (rank, dx * dx + dy * dy, *i)
                })
                .map(|(_, _, i)| (b, i))
        };
        (0..blocks.nx * blocks.ny).filter_map(best).collect()
    }

    /// The start points without those that lie high above a start point beside them.
    fn without_high_ones(
        &self,
        starts: Vec<(u32, u32)>,
        blocks: &Blocks,
        high: f64,
    ) -> Vec<(u32, u32)> {
        let h = |c: u32| f64::from(self.h[c as usize]);
        let is_high = |&(b, c): &(u32, u32)| {
            starts.iter().any(|&(o, d)| {
                blocks_between(blocks.xy(b), blocks.xy(o)) == 1 && h(c) - h(d) > high
            })
        };
        starts.iter().filter(|s| !is_high(s)).copied().collect()
    }

    /// The cells where the ground rises `rise` m or more on two opposite sides within the reach.
    fn saddles(&self, reach: f64, rise: f64) -> Vec<bool> {
        let r = ((SADDLE_REACH * reach / self.g.region.px).round() as i64).max(2);
        let highest = |i: usize, (dx, dy): (i64, i64)| {
            (1..=r)
                .map_while(|k| beside(i, (k * dx, k * dy), self.g.w.into(), self.g.h.into()))
                .fold(f32::NEG_INFINITY, |m, j| m.max(self.h[j]))
        };
        let is_saddle = |i: usize| {
            let need = self.h[i] + rise as f32;
            self.open[i]
                && STEPS[..FIRST_KNIGHT]
                    .chunks(2)
                    .any(|two| two.iter().all(|s| highest(i, s.0) >= need))
        };
        par::map_chunks(self.g.len(), 1024, |c| c.map(is_saddle).collect::<Vec<_>>())
            .into_iter()
            .flatten()
            .collect()
    }

    /// The mirror pictures of the start point `(block, cell)`, and the point itself, as block and
    /// cell of the wide grid.
    fn pictures(&self, blocks: &Blocks, (b, c): (u32, u32)) -> [((i64, i64), u32); 9] {
        let (bx, by) = blocks.xy(b);
        let (x, y) = (i64::from(c % self.g.w), i64::from(c / self.g.w));
        let side = |k: usize, at: i64, n: u32| match k {
            0 => at,
            1 => -1 - at,
            _ => 2 * i64::from(n) - 1 - at,
        };
        std::array::from_fn(|k| {
            let (i, j) = (k % 3, k / 3);
            let block = (side(i, bx, blocks.nx), side(j, by, blocks.ny));
            let (x, y) = (side(i, x, self.g.w), side(j, y, self.g.h));
            // far pictures lie outside the wide grid; their block is too far away as well
            let far = |v: i64, n: u32| v < -self.pad || v >= i64::from(n) + self.pad;
            match far(x, self.g.w) || far(y, self.g.h) {
                true => (block, u32::MAX),
                false => (block, self.wide_cell(x, y)),
            }
        })
    }

    /// The walks from a start point (block and cell) to all later ones near it, and to all near
    /// it outside the map. Gives the cells inside of all walks (each cell of a walk twice, the
    /// cells beside a knight move once) and the pass of each walk that has one.
    fn walks_from(
        &self,
        (block, from): (u32, u32),
        blocks: &Blocks,
        starts: &[(u32, u32)],
        saddles: &[bool],
    ) -> (Vec<u32>, Vec<u32>) {
        let home = blocks.xy(block);
        let mut targets: Vec<u32> = Vec::new();
        for start in starts {
            for (k, (b, cell)) in self.pictures(blocks, *start).into_iter().enumerate() {
                let later = k > 0 || start.0 > block;
                if later && cell != u32::MAX && blocks_between(b, home) <= FAR_BLOCKS {
                    targets.push(cell);
                }
            }
        }
        let from = self.wide_cell((from % self.g.w).into(), (from / self.g.w).into());
        let width = self.wide.0 as u32;
        let (xs, ys) = blocks.around(home, FAR_BLOCKS + DETOUR_BLOCKS);
        let within = |r: Range<i64>, all: i64| {
            (r.start + self.pad).max(0) as u32..(r.end + self.pad).min(all) as u32
        };
        let (xs, ys) = (within(xs, self.wide.0), within(ys, self.wide.1));
        let w = xs.len();
        let local = |c: u32| {
            let (x, y) = (c % width, c / width);
            (y - ys.start) as usize * w + (x - xs.start) as usize
        };
        let mut cost = vec![u64::MAX; w * ys.len()];
        let mut came_by = vec![u8::MAX; cost.len()];
        let mut wanted = vec![false; cost.len()];
        targets.iter().for_each(|t| wanted[local(*t)] = true);
        let mut left = targets.len();
        let mut heap = BinaryHeap::from([Reverse((0u64, from))]);
        cost[local(from)] = 0;
        while let Some(Reverse((c, i))) = heap.pop() {
            let at = local(i);
            if c > cost[at] {
                continue;
            }
            if wanted[at] {
                left -= 1;
            }
            if left == 0 {
                break;
            }
            let (x, y) = (i64::from(i % width), i64::from(i / width));
            for (k, step) in self.steps[i as usize].iter().enumerate() {
                if *step == CLOSED {
                    continue;
                }
                let (nx, ny) = ((x + STEPS[k].0.0) as u32, (y + STEPS[k].0.1) as u32);
                if !xs.contains(&nx) || !ys.contains(&ny) {
                    continue;
                }
                let j = ny * width + nx;
                let (to, c) = (local(j), c + u64::from(*step));
                if c < cost[to] {
                    (cost[to], came_by[to]) = (c, k as u8);
                    heap.push(Reverse((c, j)));
                }
            }
        }

        let (mut cells, mut tops) = (Vec::new(), Vec::new());
        let mut walk = Vec::new();
        let ends = ENDS * blocks.size;
        for t in targets {
            let c = cost[local(t)];
            let position = |c: u32| glam::DVec2::new((c % width).into(), (c / width).into());
            let straight = position(t).distance(position(from)) * self.g.region.px;
            if c == u64::MAX || c as f64 > 10.0 * WORST_WAY * straight {
                continue;
            }
            // the middle part of the walk counts
            let counts = |c: u32| {
                let p = position(c);
                p.distance(position(t)).min(p.distance(position(from))) >= ends
            };
            walk.clear();
            walk.push(t);
            let mut i = t;
            while i != from {
                let k = came_by[local(i)] as usize;
                let (to, between) = STEPS[k];
                let back =
                    |(dx, dy): (i64, i64), i: u32| (i64::from(i) - dy * self.wide.0 - dx) as u32;
                i = back(to, i);
                if k >= FIRST_KNIGHT {
                    let beside = between.map(|(dx, dy)| back((-dx, -dy), i));
                    let beside = beside.into_iter().filter(|c| counts(*c));
                    cells.extend(beside.filter_map(|c| self.inside(c)));
                }
                walk.push(i);
            }
            let middle = walk.iter().filter(|c| counts(**c));
            cells.extend(middle.filter_map(|c| self.inside(*c)).flat_map(|i| [i; 2]));
            tops.extend(self.pass_of(&walk, saddles).and_then(|c| self.inside(c)));
        }
        (cells, tops)
    }

    /// The highest saddle of a walk, when the walk really climbs to it from both sides.
    fn pass_of(&self, walk: &[u32], saddles: &[bool]) -> Option<u32> {
        let h = |i: u32| self.h[self.shown(i as usize)];
        let (k, top) = walk
            .iter()
            .enumerate()
            .filter(|(_, i)| saddles[self.shown(**i as usize)])
            .max_by(|(_, a), (_, b)| h(**a).total_cmp(&h(**b)).then(b.cmp(a)))?;
        let lowest = |part: &[u32]| part.iter().fold(f32::INFINITY, |m, i| m.min(h(*i)));
        let both = lowest(&walk[..k]).max(lowest(&walk[k..]));
        let rise = SADDLE_RISE_M * (self.side() / 16_000.0).min(1.0);
        (f64::from(h(*top) - both) >= rise).then_some(*top)
    }

    fn side(&self) -> f64 {
        f64::from(self.g.w.min(self.g.h)) * self.g.region.px
    }
}

/// How much harder each cell is because water is far away, 1 and more.
fn thirst(land: &Land, g: &WorkGrid, reach: f64, cancel: Cancel) -> Result<Vec<f64>, NodeError> {
    let dry = |i: usize| down(f64::from(land.aridity[i]), 0.2, 0.5);
    if !(0..land.len()).any(|i| land.land[i] && dry(i) > 0.0) {
        return Ok(vec![1.0; g.len()]);
    }
    cancel()?;
    let k = reach / FULL_REACH_M;
    let fresh = |i: usize| land.stream[i] || (land.lake[i] && !land.salt_lake[i]);
    let seeds: Vec<f32> = (0..land.len()).map(|i| f32::from(fresh(i))).collect();
    let seeds = field(FieldKind::Mask, land.region, &seeds)?;
    let distance = edt_banded(&seeds, land.region, 0.5, 3000.0 * k)?;
    cancel()?;
    let extra: Vec<f32> = (0..land.len())
        .map(|i| (dry(i) * up(f64::from(distance.data()[i]), 500.0 * k, 3000.0 * k)) as f32)
        .collect();
    let mean = g.mean(&extra);
    Ok(mean
        .into_iter()
        .map(|v| 1.0 + THIRST * f64::from(v))
        .collect())
}

/// Easy Walking: each used cell gives its value to the ground around it, and the best one counts.
fn easy(g: &WorkGrid, half_uses: &[u32], reach: f64) -> Vec<f32> {
    let q = g.region.px;
    let (full, end) = (EASY_FADE.0 * reach, EASY_FADE.1 * reach);
    let r = (end / q).ceil() as i64;
    let (w, h) = (i64::from(g.w), i64::from(g.h));
    let line = |uses: u32| {
        let many = 1.5 * fmath::ln64(1.0 + 0.5 * f64::from(uses)) / fmath::ln64(1.0 + MANY_WALKS);
        0.2 + 0.65 * many.min(1.0)
    };
    // how much of the value is left in each cell of the square around a used cell
    let left: Vec<f64> = (-r..=r)
        .flat_map(|y| (-r..=r).map(move |x| (x, y)))
        .map(|(x, y)| down(((x * x + y * y) as f64).sqrt() * q, full, end))
        .collect();
    let lines: Vec<f64> = half_uses
        .iter()
        .map(|u| if *u == 0 { 0.0 } else { line(*u) })
        .collect();
    let rows = par::map_chunks(g.h as usize, 8, |ys| {
        let first = ys.start as i64;
        let mut out = vec![0.0f64; ys.len() * g.w as usize];
        for y in (first - r).max(0)..(ys.end as i64 + r).min(h) {
            for x in 0..w {
                let v = lines[(y * w + x) as usize];
                if v == 0.0 {
                    continue;
                }
                for ty in (y - r).max(first)..=(y + r).min(ys.end as i64 - 1) {
                    let row = (ty - y + r) * (2 * r + 1);
                    for tx in (x - r).max(0)..=(x + r).min(w - 1) {
                        let o = &mut out[((ty - first) * w + tx) as usize];
                        *o = o.max(v * left[(row + tx - x + r) as usize]);
                    }
                }
            }
        }
        out
    });
    let v: Vec<f64> = rows.into_iter().flatten().collect();
    soften(&soften(&v, g), g)
        .iter()
        .map(|v| *v as f32)
        .collect()
}

/// A small blur (1 2 1 in both directions).
fn soften(v: &[f64], g: &WorkGrid) -> Vec<f64> {
    let (w, h) = (g.w as usize, g.h as usize);
    let blur = |v: &[f64], i: usize, k: usize, n: usize, step: usize| {
        let before = if k > 0 { v[i - step] } else { v[i] };
        let after = if k + 1 < n { v[i + step] } else { v[i] };
        0.25 * (before + after) + 0.5 * v[i]
    };
    let rows: Vec<f64> = (0..v.len()).map(|i| blur(v, i, i % w, w, 1)).collect();
    (0..v.len()).map(|i| blur(&rows, i, i / w, h, w)).collect()
}

/// The passes with enough walks. Walks over tops close to each other count together.
fn pick_passes(land: &Land, g: &WorkGrid, tops: &[u32], amount: f64) -> Vec<WayPlace> {
    if amount <= 0.0 {
        return Vec::new();
    }
    let r = SAME_PASS_CELLS;
    let all = |x: u32, y: u32| -> u32 {
        (y.saturating_sub(r)..=(y + r).min(g.h - 1))
            .flat_map(|y| (x.saturating_sub(r)..=(x + r).min(g.w - 1)).map(move |x| (x, y)))
            .map(|(x, y)| tops[(y * g.w + x) as usize])
            .sum()
    };
    let mut candidates = Vec::new();
    for (b, own) in tops.iter().enumerate().filter(|(_, n)| **n > 0) {
        let (x, y) = (b as u32 % g.w, b as u32 / g.w);
        let walks = all(x, y);
        let middle = g.region.pixel_center(i64::from(x), i64::from(y));
        if f64::from(walks) > 1.0 / amount
            && !near_edge(g, x, y)
            && let Some(cell) = land.cell_of(middle)
        {
            candidates.push(Candidate {
                cell: cell as u32,
                rank: walks,
                // of equal places the one that most walks really use
                tie: u32::MAX - own,
            });
        }
    }
    let spacing = (PASS_SPACING_M * size_factor(land)).max(PASS_SPACING_CELLS * land.px);
    spaced(land, candidates, &[], spacing, MOST_PLACES)
        .into_iter()
        .map(|c| {
            let many = fmath::ln64(1.0 + f64::from(c.rank)) / fmath::ln64(1.0 + MANY_WALKS);
            WayPlace {
                pos: land.center(c.cell as usize),
                class: class::PASS,
                score: (0.3 + 0.7 * many).min(1.0) as f32,
            }
        })
        .collect()
}
