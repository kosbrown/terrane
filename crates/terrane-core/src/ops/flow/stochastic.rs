//! Stochastic flow accumulation (HL6).
//!
//! Idea after McDonald and Cordonnier, "Stochastic Geomorphological Transport for Terrain Erosion
//! Simulation", ACM Transactions on Graphics 45(4), article 78 (SIGGRAPH 2026): flux is carried by
//! particles that follow the gradient, and the steady state is the sum of their walks after an
//! analytic normalisation. The reference code (erosiv/geotransport, MIT) was not read; the
//! licence check is in `docs/research/hl6-licence.md`. The method here is our own design:
//!
//! - The grid is cut into world-aligned source blocks of [`StochasticKey::block`] pixels. From
//!   every block start [`StochasticKey::particles`] particles. A particle starts on a cell of
//!   the block picked at random with probability `w_c / W` (`w_c` the cell's weight, 1 without
//!   a weight map, `W` the block's total) and carries the whole block weight `W`.
//! - A particle deposits what it carries on every cell it passes, its start cell included, and
//!   steps to one lower neighbour, picked at random with the probabilities of the MFD graph
//!   ([`Mfd`]: steeper neighbours are likelier, with the same exponent law). It stops at a cell
//!   without targets (an outlet).
//! - The expected number of visits of cell `c` by a walk from cell `s` is the sum over all paths
//!   from `s` to `c` of the products of the MFD weights. Averaged over the start cell
//!   (`sum_s w_s / W * W * visits(s, c)`), the expected deposit of one particle per block is
//!   exactly the MFD accumulation (a Neumann series); dividing the sums by the particle count is
//!   the analytic normalisation. Single walks pick one neighbour per step, so they look like
//!   rivers, but their mean has no D8 or Rho8 streaks.
//!
//! Cost: the work is the number of walks (`cells / block^2 * particles`) times the mean path
//! length, which on real terrain is hundreds to thousands of cells. Blocks keep the walk count
//! down (a stratified, weight-importance-sampled choice of start cells; the default block grows
//! with the grid, see [`StochasticKey::for_region`]); more particles lower the noise like
//! `1 / sqrt(particles)`.
//!
//! Determinism: the random numbers of particle `k` of world block `(bx, by)` are
//! `hash(seed, mix(salt, k), bx, by, t)` (`t` = 0 picks the start cell, `t` = 1.. the steps), so
//! they depend on neither the thread count nor the order of the walks. Deposits are summed as
//! fixed-point integers ([`FIXED_BITS`] fraction bits) with atomic adds: integer addition is
//! associative, so the sum has the same bits for any order, thread count or split of the blocks
//! into tiles. The walks are global (callers run them in `prepare` at the simulation
//! resolution).
//!
//! Cancel: the walks of one source block are short against a [`CHUNK`], so the cancel flag is
//! read before every block (plan 2.9: at least once per chunk); a set flag ends the run with
//! [`NodeError::Cancelled`] and leaves the sums partial.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::error::NodeError;
use crate::ops::flow::priority_flood::Grid;
use crate::ops::flow::routing::Mfd;
use crate::ops::{hash, par};
use crate::region::Region;

/// Hash salt of the particle walks.
pub const STOCHASTIC_SALT: u32 = 0x5354_4f43; // "STOC"

/// Smallest default side of a source block in pixels.
pub const DEFAULT_BLOCK: u32 = 4;

/// Default particles per source block (one walk per 4 cells with [`DEFAULT_BLOCK`]).
pub const DEFAULT_PARTICLES: u32 = 4;

/// Source blocks across the longer side of a grid by default: larger grids get larger blocks,
/// so the walk count stays near `256^2 * DEFAULT_PARTICLES` (262 144). The work is the walk
/// count times the mean path length, which grows with the grid: on an eroded 4506 px grid the
/// mean path is about 1450 cells, and one walk per 4 cells took 370 s there.
pub const DEFAULT_BLOCKS_ACROSS: u32 = 256;

/// Largest particle count per block (keeps the fixed-point sums far from overflow).
pub const MAX_PARTICLES: u32 = 1024;

/// Largest side of a source block in pixels.
pub const MAX_BLOCK: u32 = 64;

/// Fraction bits of the fixed-point deposit: a cell weight `w` is `round(w * 2^20)`, so a weight
/// of 1 (no weight map) is exact and a rain value is kept to about 1e-6.
pub const FIXED_BITS: u32 = 20;

/// Largest cell weight (rain maps are 0..1; this leaves room for scaled weights).
pub const MAX_WEIGHT: f32 = 1.0e6;

/// Source blocks per chunk handed to one worker.
const CHUNK: usize = 1 << 8;

/// How a flow output sums the flow of all cells upstream (options of names.md row "Flow
/// accumulation methods").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Accumulation {
    /// Exact MFD accumulation in topological order ([`Mfd::accumulate`]).
    Routed,
    /// The mean of random walks along the MFD graph ([`accumulate`]).
    Stochastic(StochasticKey),
}

impl Accumulation {
    /// Accumulates `weight` (1 per cell when `None`) along `mfd` with this method. `cancel`
    /// stops the stochastic walks (see the module documentation, Cancel).
    pub fn run(
        &self,
        mfd: &Mfd,
        weight: Option<&[f32]>,
        cancel: Option<&AtomicBool>,
    ) -> Result<Vec<f32>, NodeError> {
        match self {
            Self::Routed => mfd.accumulate(&mfd.order()?, weight),
            Self::Stochastic(key) => accumulate_cancellable(mfd, weight, key, cancel),
        }
    }
}

/// Seeds and density of the walks: the node seed, the world pixel of grid cell `(0, 0)`, the
/// side of a source block in pixels and the particles per block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StochasticKey {
    pub seed: u64,
    pub origin: [i64; 2],
    pub block: u32,
    pub particles: u32,
}

impl StochasticKey {
    /// The key of a grid that covers `region`, with the default density: [`DEFAULT_PARTICLES`]
    /// per block, blocks of [`DEFAULT_BLOCK`] px or, on grids wider than
    /// `DEFAULT_BLOCK * DEFAULT_BLOCKS_ACROSS`, of `side / DEFAULT_BLOCKS_ACROSS` px (rounded
    /// up, at most [`MAX_BLOCK`]).
    pub fn for_region(seed: u64, region: &Region) -> Self {
        let side = region.w.max(region.h);
        Self {
            seed,
            origin: region.world_px(),
            block: side
                .div_ceil(DEFAULT_BLOCKS_ACROSS)
                .clamp(DEFAULT_BLOCK, MAX_BLOCK),
            particles: DEFAULT_PARTICLES,
        }
    }

    /// The same key with source blocks of `block` pixels and `particles` particles per block.
    pub fn with_density(self, block: u32, particles: u32) -> Self {
        Self {
            block,
            particles,
            ..self
        }
    }

    /// Checks the block size and particle count.
    pub fn check(&self) -> Result<(), NodeError> {
        if !(1..=MAX_PARTICLES).contains(&self.particles) {
            return Err(NodeError::bad_param(
                "particles",
                format!(
                    "stochastic flow: particles per block must be 1..={MAX_PARTICLES}, got {}",
                    self.particles
                ),
            ));
        }
        if !(1..=MAX_BLOCK).contains(&self.block) {
            return Err(NodeError::bad_param(
                "block",
                format!(
                    "stochastic flow: source block must be 1..={MAX_BLOCK} px, got {}",
                    self.block
                ),
            ));
        }
        Ok(())
    }
}

/// The world-aligned source blocks of a grid, in raster order (south row first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blocks {
    grid: Grid,
    origin: [i64; 2],
    side: i64,
    first: [i64; 2],
    count: [u32; 2],
}

impl Blocks {
    /// The source blocks of `grid` with the origin and block side of `key`.
    pub fn of(grid: Grid, key: &StochasticKey) -> Self {
        let side = key.block.max(1) as i64;
        let first_last = |o: i64, len: u32| {
            let a = o.div_euclid(side);
            let b = (o + len.max(1) as i64 - 1).div_euclid(side);
            (a, (b - a + 1) as u32)
        };
        let (bx, nx) = first_last(key.origin[0], grid.w);
        let (by, ny) = first_last(key.origin[1], grid.h);
        Self {
            grid,
            origin: key.origin,
            side,
            first: [bx, by],
            count: [nx, ny],
        }
    }

    /// Number of blocks.
    pub fn len(&self) -> usize {
        if self.grid.is_empty() {
            0
        } else {
            self.count[0] as usize * self.count[1] as usize
        }
    }

    /// True if the grid has no cells.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// World id `(bx, by)` of block `b` and its cells as grid ranges `(xs, ys)`.
    fn block(&self, b: usize) -> ([i64; 2], Range<u32>, Range<u32>) {
        let nx = self.count[0] as usize;
        let id = [
            self.first[0] + (b % nx) as i64,
            self.first[1] + (b / nx) as i64,
        ];
        let span = |axis: usize, len: u32| {
            let lo = (id[axis] * self.side - self.origin[axis]).clamp(0, len as i64);
            let hi = ((id[axis] + 1) * self.side - self.origin[axis]).clamp(0, len as i64);
            lo as u32..hi as u32
        };
        (id, span(0, self.grid.w), span(1, self.grid.h))
    }
}

/// Stochastic flow accumulation of `weight` (1 per cell when `None`; finite, 0..=[`MAX_WEIGHT`])
/// along `mfd`. The expected value is [`Mfd::accumulate`]; see the module documentation.
pub fn accumulate(
    mfd: &Mfd,
    weight: Option<&[f32]>,
    key: &StochasticKey,
) -> Result<Vec<f32>, NodeError> {
    accumulate_cancellable(mfd, weight, key, None)
}

/// [`accumulate`] that stops with [`NodeError::Cancelled`] once `cancel` is set.
pub fn accumulate_cancellable(
    mfd: &Mfd,
    weight: Option<&[f32]>,
    key: &StochasticKey,
    cancel: Option<&AtomicBool>,
) -> Result<Vec<f32>, NodeError> {
    let sums = Deposits::new(mfd.grid.len());
    let blocks = Blocks::of(mfd.grid, key);
    walk_blocks(mfd, weight, key, 0..blocks.len(), &sums, cancel)?;
    Ok(sums.to_flow(key.particles))
}

/// Fixed-point deposit sums, one per cell, safe to add to from many threads.
pub struct Deposits {
    cells: Vec<AtomicU64>,
}

impl Deposits {
    /// `n` cells, all zero.
    pub fn new(n: usize) -> Self {
        Self {
            cells: (0..n).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    /// The sums as flow values: fixed point back to float, divided by the `particles` per block
    /// (the analytic normalisation).
    pub fn to_flow(&self, particles: u32) -> Vec<f32> {
        let unit = 1.0 / ((1u64 << FIXED_BITS) as f64 * particles.max(1) as f64);
        self.cells
            .iter()
            .map(|c| (c.load(Ordering::Relaxed) as f64 * unit) as f32)
            .collect()
    }

    fn add(&self, cell: u32, amount: u64) {
        self.cells[cell as usize].fetch_add(amount, Ordering::Relaxed);
    }
}

/// Walks the particles of the source blocks `blocks` (indices into [`Blocks::of`]) and adds
/// their deposits to `sums`. Any split of the blocks into ranges gives the same final sums
/// (integer addition), which is how tiles of blocks agree with one whole run. `cancel` is read
/// before every block; once it is set the run ends with [`NodeError::Cancelled`].
pub fn walk_blocks(
    mfd: &Mfd,
    weight: Option<&[f32]>,
    key: &StochasticKey,
    blocks: Range<usize>,
    sums: &Deposits,
    cancel: Option<&AtomicBool>,
) -> Result<(), NodeError> {
    key.check()?;
    let all = Blocks::of(mfd.grid, key);
    check_inputs(mfd, weight, sums, &blocks, all.len())?;
    let weights = Weights::new(weight, mfd.grid.len(), key.particles)?;
    let walker = Walker {
        mfd,
        key,
        weights: &weights,
        sums,
        max_steps: mfd.grid.len() as u64,
    };
    let is_cancelled = || cancel.is_some_and(|c| c.load(Ordering::Relaxed));
    let stopped = par::map_chunks(blocks.len(), CHUNK, |chunk| {
        let range = blocks.start + chunk.start..blocks.start + chunk.end;
        range.into_iter().find_map(|b| {
            if is_cancelled() {
                Some(Stop::Cancelled)
            } else {
                (!walker.walk_block(&all, b)).then_some(Stop::Cycle(b))
            }
        })
    });
    match stopped.into_iter().flatten().next() {
        Some(Stop::Cancelled) => Err(NodeError::Cancelled),
        Some(Stop::Cycle(b)) => Err(NodeError::Failed(format!(
            "stochastic flow: a walk from source block {b} did not reach an outlet in \
             {} steps (the MFD graph has a cycle)",
            walker.max_steps
        ))),
        None => Ok(()),
    }
}

/// Why a chunk of source blocks stopped early.
enum Stop {
    /// The cancel flag was set.
    Cancelled,
    /// A walk from this source block found no outlet.
    Cycle(usize),
}

/// Checks the sizes of the graph, the weight map, the sums and the range of blocks.
fn check_inputs(
    mfd: &Mfd,
    weight: Option<&[f32]>,
    sums: &Deposits,
    blocks: &Range<usize>,
    block_count: usize,
) -> Result<(), NodeError> {
    let n = mfd.grid.len();
    if mfd.offs.len() != n + 1 || sums.cells.len() != n {
        return Err(NodeError::Contract(format!(
            "stochastic flow: graph has {} offsets and sums {} cells, grid has {n}",
            mfd.offs.len(),
            sums.cells.len()
        )));
    }
    if let Some(w) = weight
        && w.len() != n
    {
        return Err(NodeError::Contract(format!(
            "stochastic flow: weight has {} values, grid has {n}",
            w.len()
        )));
    }
    if blocks.start > blocks.end || blocks.end > block_count {
        return Err(NodeError::Contract(format!(
            "stochastic flow: source blocks {blocks:?} outside 0..{block_count}"
        )));
    }
    Ok(())
}

/// Fixed-point cell weights: one value for all cells, or one per cell.
enum Weights {
    Uniform(u64),
    PerCell(Vec<u64>),
}

impl Weights {
    /// `round(w * 2^FIXED_BITS)` per cell. Errors on a weight that is not finite or outside
    /// 0..=[`MAX_WEIGHT`], or if a cell's sum could overflow.
    fn new(weight: Option<&[f32]>, n: usize, particles: u32) -> Result<Self, NodeError> {
        let scale = (1u64 << FIXED_BITS) as f64;
        let quantise = |w: f32| (w as f64 * scale).round() as u64;
        let (weights, top) = match weight {
            None => (Self::Uniform(quantise(1.0)), quantise(1.0)),
            Some(w) => {
                if let Some(bad) = w
                    .iter()
                    .find(|v| !(v.is_finite() && (0.0..=MAX_WEIGHT).contains(*v)))
                {
                    return Err(NodeError::Contract(format!(
                        "stochastic flow: weight {bad} outside 0..={MAX_WEIGHT}"
                    )));
                }
                let q: Vec<u64> = w.iter().map(|&v| quantise(v)).collect();
                let top = q.iter().copied().max().unwrap_or(0);
                (Self::PerCell(q), top)
            }
        };
        // A walk visits a cell at most once, and all walks together carry `particles` times the
        // total weight.
        let bound = (top as u128) * (n as u128) * (particles as u128);
        if bound >= u64::MAX as u128 {
            return Err(NodeError::Contract(format!(
                "stochastic flow: {n} cells with weights up to {top} fixed-point units may \
                 overflow"
            )));
        }
        Ok(weights)
    }

    fn of(&self, cell: usize) -> u64 {
        match self {
            Self::Uniform(q) => *q,
            Self::PerCell(q) => q[cell],
        }
    }
}

/// What the workers share to walk particles.
struct Walker<'a> {
    mfd: &'a Mfd,
    key: &'a StochasticKey,
    weights: &'a Weights,
    sums: &'a Deposits,
    max_steps: u64,
}

impl Walker<'_> {
    /// Walks the particles of block `b`. Returns false if a walk took more than `max_steps`
    /// steps (only possible on a cyclic graph).
    fn walk_block(&self, blocks: &Blocks, b: usize) -> bool {
        let (id, xs, ys) = blocks.block(b);
        let grid = self.mfd.grid;
        let cells: Vec<u32> = ys
            .flat_map(|y| xs.clone().map(move |x| grid.index(x, y)))
            .collect();
        let total: u64 = cells.iter().map(|&c| self.weights.of(c as usize)).sum();
        if total == 0 {
            return true;
        }
        (0..self.key.particles).all(|k| {
            let salt = hash::mix(STOCHASTIC_SALT, k);
            let pick = hash::hash(self.key.seed, salt, id[0], id[1], 0);
            let target = ((pick as u128 * total as u128) >> 32) as u64;
            let start = start_cell(&cells, target, |c| self.weights.of(c as usize));
            self.walk(start, total, salt, id)
        })
    }

    /// One walk from `cell` that deposits `amount` on every cell it passes.
    fn walk(&self, mut cell: u32, amount: u64, salt: u32, id: [i64; 2]) -> bool {
        let mut step = 1u32;
        loop {
            self.sums.add(cell, amount);
            let (to, wt) = self.mfd.of(cell);
            if to.is_empty() {
                return true;
            }
            if step as u64 > self.max_steps {
                return false;
            }
            let u = hash::hash_unit(self.key.seed, salt, id[0], id[1], step);
            cell = pick(to, wt, u);
            step = step.wrapping_add(1);
        }
    }
}

/// The cell whose cumulative weight first passes `target` (in `0..total`).
fn start_cell(cells: &[u32], target: u64, weight: impl Fn(u32) -> u64) -> u32 {
    let mut cum = 0u64;
    let mut last = 0;
    for &c in cells {
        let w = weight(c);
        if w > 0 {
            last = c;
            cum += w;
            if target < cum {
                return c;
            }
        }
    }
    last
}

/// The target whose cumulative weight first passes `u` (in `[0, 1)`); the last target when the
/// rounded weights sum to less than `u`.
fn pick(to: &[u32], wt: &[f32], u: f32) -> u32 {
    let mut cum = 0.0f32;
    for (&t, &w) in to.iter().zip(wt) {
        cum += w;
        if u < cum {
            return t;
        }
    }
    to[to.len() - 1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::flow::priority_flood::{NONE, Outlets};
    use crate::ops::flow::routing::{Receivers, mfd};

    /// A 3x1 ramp graph by hand: 0 -> 1 -> 2 (outlet).
    fn chain() -> Mfd {
        Mfd {
            grid: Grid::new(3, 1).unwrap(),
            offs: vec![0, 1, 2, 2],
            to: vec![1, 2],
            weight: vec![1.0, 1.0],
        }
    }

    fn key(block: u32, particles: u32) -> StochasticKey {
        StochasticKey {
            seed: 7,
            origin: [0, 0],
            block,
            particles,
        }
    }

    #[test]
    fn single_path_is_exact_with_one_cell_blocks() {
        let a = accumulate(&chain(), None, &key(1, 3)).unwrap();
        assert_eq!(a, vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn weights_are_carried() {
        let w = [0.5, 0.0, 2.0];
        let a = accumulate(&chain(), Some(&w), &key(1, 4)).unwrap();
        assert_eq!(a, vec![0.5, 0.5, 2.5]);
    }

    #[test]
    fn a_block_carries_its_whole_weight() {
        // One block of 3 cells: every walk ends at cell 2 carrying the block total.
        let w = [0.25, 0.25, 0.5];
        let a = accumulate(&chain(), Some(&w), &key(4, 16)).unwrap();
        assert_eq!(a[2], 1.0);
        // A block without weight starts no walk.
        let z = accumulate(&chain(), Some(&[0.0; 3]), &key(4, 4)).unwrap();
        assert_eq!(z, vec![0.0; 3]);
    }

    #[test]
    fn bad_inputs_are_errors() {
        assert!(accumulate(&chain(), None, &key(1, 0)).is_err());
        assert!(accumulate(&chain(), None, &key(1, MAX_PARTICLES + 1)).is_err());
        assert!(accumulate(&chain(), None, &key(0, 1)).is_err());
        assert!(accumulate(&chain(), None, &key(MAX_BLOCK + 1, 1)).is_err());
        assert!(accumulate(&chain(), Some(&[1.0, 1.0]), &key(1, 1)).is_err());
        assert!(accumulate(&chain(), Some(&[1.0, f32::NAN, 1.0]), &key(1, 1)).is_err());
        assert!(accumulate(&chain(), Some(&[1.0, -1.0, 1.0]), &key(1, 1)).is_err());
        let sums = Deposits::new(3);
        assert!(walk_blocks(&chain(), None, &key(1, 1), 2..4, &sums, None).is_err());
    }

    #[test]
    fn a_cycle_is_an_error_not_a_hang() {
        let m = Mfd {
            grid: Grid::new(2, 1).unwrap(),
            offs: vec![0, 1, 2],
            to: vec![1, 0],
            weight: vec![1.0, 1.0],
        };
        assert!(matches!(
            accumulate(&m, None, &key(1, 1)),
            Err(NodeError::Failed(_))
        ));
    }

    #[test]
    fn split_runs_give_the_same_bits() {
        let g = Grid::new(5, 1).unwrap();
        let z = [4.0f32, 3.0, 2.0, 1.0, 0.0];
        let recv = Receivers::new(g, vec![1, 2, 3, 4, NONE]).unwrap();
        let outlets = Outlets {
            edges: false,
            mask: Some(&[false, false, false, false, true]),
        };
        let m = mfd(&z, &recv, &outlets, 1.1).unwrap();
        let whole = accumulate(&m, None, &key(1, 5)).unwrap();
        let sums = Deposits::new(5);
        for r in [3..5, 0..1, 1..3] {
            walk_blocks(&m, None, &key(1, 5), r, &sums, None).unwrap();
        }
        assert_eq!(whole, sums.to_flow(5));
    }

    #[test]
    fn blocks_are_world_aligned() {
        let k = StochasticKey {
            origin: [-3, 5],
            ..key(4, 1)
        };
        let b = Blocks::of(Grid::new(6, 3).unwrap(), &k);
        // x: world -3..3 meets blocks -1, 0; y: world 5..8 meets block 1.
        assert_eq!(b.len(), 2);
        assert_eq!(b.block(0), ([-1, 1], 0..3, 0..3));
        assert_eq!(b.block(1), ([0, 1], 3..6, 0..3));
    }

    #[test]
    fn default_blocks_grow_with_the_grid() {
        let block = |n: u32| StochasticKey::for_region(1, &Region::on_grid(1.0, 0, 0, n, n)).block;
        assert_eq!(block(64), DEFAULT_BLOCK);
        assert_eq!(block(1075), 5);
        assert_eq!(block(4506), 18);
        assert_eq!(block(1 << 16), MAX_BLOCK);
    }

    #[test]
    fn routed_runs_the_exact_accumulation() {
        let a = Accumulation::Routed.run(&chain(), None, None).unwrap();
        assert_eq!(a, vec![1.0, 2.0, 3.0]);
    }

    #[test]
    fn a_set_cancel_flag_stops_the_walks() {
        let flag = AtomicBool::new(true);
        let k = Accumulation::Stochastic(key(1, 3));
        assert!(matches!(
            k.run(&chain(), None, Some(&flag)),
            Err(NodeError::Cancelled)
        ));
        flag.store(false, Ordering::Relaxed);
        assert_eq!(
            k.run(&chain(), None, Some(&flag)).unwrap(),
            vec![1.0, 2.0, 3.0]
        );
    }

    #[test]
    fn pick_follows_the_cumulative_weights() {
        let to = [10, 20, 30];
        let wt = [0.25, 0.5, 0.25];
        assert_eq!(pick(&to, &wt, 0.0), 10);
        assert_eq!(pick(&to, &wt, 0.3), 20);
        assert_eq!(pick(&to, &wt, 0.8), 30);
        assert_eq!(pick(&to, &[0.1, 0.1, 0.1], 0.99), 30);
    }

    #[test]
    fn start_cell_follows_the_cumulative_weights() {
        let w = |c: u32| [0u64, 2, 0, 1][c as usize];
        assert_eq!(start_cell(&[0, 1, 2, 3], 0, w), 1);
        assert_eq!(start_cell(&[0, 1, 2, 3], 1, w), 1);
        assert_eq!(start_cell(&[0, 1, 2, 3], 2, w), 3);
    }
}
