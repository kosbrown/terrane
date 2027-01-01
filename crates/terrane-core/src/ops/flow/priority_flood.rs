//! ops::flow::priority_flood: labelled priority-flood with a lake (spill) table, no epsilon.
//!
//! Owner: E4.
//!
//! The flood (Barnes, Lehman and Mulla 2014, "improved" variant with a FIFO pit queue) starts
//! from the **outlets** (grid edges and/or an outlet mask, for example the sea) and visits every
//! cell once in rising order of its spill level. A cell lower than the level of the cell that
//! reaches it is raised to that level: it is a **lake cell**. The filled surface has no pits:
//! every cell that is not an outlet has a path to an outlet along which the filled height never
//! rises. No epsilon is added (plan critic finding 17); flats, including lake surfaces, are
//! drained by the integer pass of [`super::flats`].
//!
//! **Lake table.** Every 8-connected set of raised cells is one lake with one level. A lake is
//! filled completely the moment the flood first enters it, so it gets exactly one label, its
//! **outlet** (the rim cell over which it spills, the cell from which the flood entered it) and
//! the lake it spills **into** (the first lake on the flood-parent path from the outlet, 0 for
//! none). The flood parents form a tree rooted at the outlets; the visit order lists every cell
//! after its parent, so it is a topological order of that tree.
//!
//! **Sequential by nature** (plan 2.9 table): the flood follows one global order and runs on the
//! calling thread. Ties in height are broken by the order of insertion, so the result is fully
//! deterministic and does not depend on the thread count.
//!
//! Shared grid helpers ([`Grid`], [`D8`], [`NONE`], [`Outlets`]) live here and are used by the
//! other flow modules.

use std::collections::VecDeque;

use crate::error::NodeError;
use crate::region::Region;

/// "No cell": the receiver of an outlet, the parent of a flood seed.
pub const NONE: u32 = u32::MAX;

/// The 8 neighbour offsets `(dx, dy)` in the fixed order used by every flow kernel:
/// E, N, W, S, NE, NW, SW, SE (cardinals first, so ties prefer cardinal neighbours).
/// `dy = +1` is north (row 0 is south, as everywhere in terrane-core).
pub const D8: [(i32, i32); 8] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];

/// Distance in pixels to the neighbours of [`D8`].
pub const D8_DIST: [f64; 8] = [
    1.0,
    1.0,
    1.0,
    1.0,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
    std::f64::consts::SQRT_2,
];

/// True if [`D8`] entry `k` is diagonal.
#[inline]
pub const fn is_diagonal(k: usize) -> bool {
    k >= 4
}

/// The size of a row-major grid of cells (index `y * w + x`). At most `u32::MAX - 1` cells, so
/// cell indices fit in a `u32` and [`NONE`] is never a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Grid {
    pub w: u32,
    pub h: u32,
}

impl Grid {
    /// A grid of `w x h` cells; errors for an empty grid or more than `u32::MAX - 1` cells.
    pub fn new(w: u32, h: u32) -> Result<Self, NodeError> {
        let n = w as u64 * h as u64;
        if n == 0 || n >= NONE as u64 {
            return Err(NodeError::Contract(format!(
                "flow grid {w} x {h} must have between 1 and {} cells",
                NONE as u64 - 1
            )));
        }
        Ok(Self { w, h })
    }

    /// The grid of a region (same `w`, `h`).
    pub fn of(region: &Region) -> Result<Self, NodeError> {
        Self::new(region.w, region.h)
    }

    /// Number of cells.
    #[inline]
    pub fn len(&self) -> usize {
        self.w as usize * self.h as usize
    }

    /// Always false for a grid made by [`Grid::new`].
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Index of cell `(x, y)`.
    #[inline]
    pub fn index(&self, x: u32, y: u32) -> u32 {
        y * self.w + x
    }

    /// Column and row of cell `i`.
    #[inline]
    pub fn xy(&self, i: u32) -> (u32, u32) {
        (i % self.w, i / self.w)
    }

    /// Neighbour `k` ([`D8`] order) of cell `i`, `None` outside the grid.
    #[inline]
    pub fn neighbour(&self, i: u32, k: usize) -> Option<u32> {
        let (x, y) = self.xy(i);
        let (dx, dy) = D8[k & 7];
        let nx = x as i64 + dx as i64;
        let ny = y as i64 + dy as i64;
        if nx < 0 || ny < 0 || nx >= self.w as i64 || ny >= self.h as i64 {
            None
        } else {
            Some(ny as u32 * self.w + nx as u32)
        }
    }

    /// The [`D8`] direction from cell `a` to its neighbour `b`, `None` if they are not neighbours.
    pub fn direction(&self, a: u32, b: u32) -> Option<usize> {
        let (ax, ay) = self.xy(a);
        let (bx, by) = self.xy(b);
        let d = (bx as i64 - ax as i64, by as i64 - ay as i64);
        D8.iter().position(|&(dx, dy)| (dx as i64, dy as i64) == d)
    }

    /// True for a cell on the outer ring of the grid.
    #[inline]
    pub fn is_edge(&self, i: u32) -> bool {
        let (x, y) = self.xy(i);
        x == 0 || y == 0 || x + 1 == self.w || y + 1 == self.h
    }

    fn check_len(&self, what: &str, len: usize) -> Result<(), NodeError> {
        if len == self.len() {
            Ok(())
        } else {
            Err(NodeError::Contract(format!(
                "flow: `{what}` has {len} values, grid {} x {} needs {}",
                self.w,
                self.h,
                self.len()
            )))
        }
    }
}

/// Where water leaves the grid. An outlet has no receiver.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outlets<'a> {
    /// Every cell of the outer ring is an outlet (water leaves the terrain there).
    pub edges: bool,
    /// Optional per-cell outlet flags (for example the sea), grid-sized.
    pub mask: Option<&'a [bool]>,
}

impl<'a> Outlets<'a> {
    /// Outlets on the grid edges only (the usual choice).
    pub const EDGES: Outlets<'static> = Outlets {
        edges: true,
        mask: None,
    };

    /// Outlets from a mask only.
    pub fn mask(mask: &'a [bool]) -> Self {
        Self {
            edges: false,
            mask: Some(mask),
        }
    }

    /// Outlets on the edges and from a mask.
    pub fn edges_and_mask(mask: &'a [bool]) -> Self {
        Self {
            edges: true,
            mask: Some(mask),
        }
    }

    /// True if cell `i` of `grid` is an outlet.
    #[inline]
    pub fn is_outlet(&self, grid: Grid, i: u32) -> bool {
        (self.edges && grid.is_edge(i))
            || self
                .mask
                .is_some_and(|m| m.get(i as usize).copied().unwrap_or(false))
    }

    /// Checks the mask length and that at least one outlet exists.
    pub fn check(&self, grid: Grid) -> Result<(), NodeError> {
        if let Some(m) = self.mask {
            grid.check_len("outlet mask", m.len())?;
        }
        let any = self.edges || self.mask.is_some_and(|m| m.iter().any(|&b| b));
        if any {
            Ok(())
        } else {
            Err(NodeError::bad_param(
                "outlets",
                "the flow grid has no outlet cell (no edges and an empty mask)",
            ))
        }
    }
}

/// Checks the height slice: grid-sized and finite.
pub(crate) fn check_heights(grid: Grid, z: &[f32]) -> Result<(), NodeError> {
    grid.check_len("heights", z.len())?;
    if let Some(i) = z.iter().position(|v| !v.is_finite()) {
        let (x, y) = grid.xy(i as u32);
        return Err(NodeError::Failed(format!(
            "flow: height at cell ({x}, {y}) is not finite"
        )));
    }
    Ok(())
}

/// One lake of the lake table (a connected set of cells raised by the flood).
#[derive(Clone, Debug, PartialEq)]
pub struct Lake {
    /// Lake id, `1..=lakes.len()`; `lakes[id - 1]` is this lake.
    pub id: u32,
    /// Water level (the filled height of every lake cell) in metres.
    pub level: f32,
    /// Number of lake cells (cells strictly below `level`).
    pub cells: u32,
    /// Sum over lake cells of `level - height`, in metres x cells. See [`Lake::volume_m3`].
    pub depth_sum: f64,
    /// The rim cell over which the lake spills (not a lake cell; its height is `level`).
    pub outlet: u32,
    /// The first lake cell (a neighbour of `outlet`).
    pub entry: u32,
    /// The deepest lake cell (lowest height; first in visit order on ties).
    pub deepest: u32,
    /// Height of the deepest cell.
    pub bottom: f32,
    /// The lake this one spills into along the flood-parent path from its outlet; 0 if the path
    /// reaches an outlet of the grid without passing another lake.
    pub into: u32,
}

impl Lake {
    /// Water volume in cubic metres for pixels of `px` metres.
    pub fn volume_m3(&self, px: f64) -> f64 {
        self.depth_sum * px * px
    }

    /// Greatest depth in metres.
    pub fn max_depth(&self) -> f32 {
        self.level - self.bottom
    }
}

/// Result of [`priority_flood`].
#[derive(Clone, Debug)]
pub struct Flooded {
    pub grid: Grid,
    /// Filled heights: `max(height, spill level)`. No pits.
    pub filled: Vec<f32>,
    /// Lake id per cell, 0 for cells that are not lake cells.
    pub lake: Vec<u32>,
    /// The lake table, `lakes[id - 1]`, in the order the flood found them (rising level).
    pub lakes: Vec<Lake>,
    /// Flood parent per cell (the cell that reached it); [`NONE`] for outlets. Following parents
    /// never raises the filled height and always ends at an outlet.
    pub parent: Vec<u32>,
    /// Every cell once, in visit order (each cell after its parent).
    pub order: Vec<u32>,
    /// Outlet flag per cell.
    pub outlet: Vec<bool>,
}

impl Flooded {
    /// True if cell `i` is a lake cell.
    pub fn is_lake(&self, i: u32) -> bool {
        self.lake.get(i as usize).is_some_and(|&l| l != 0)
    }

    /// Water depth per cell (`filled - height`), 0 outside lakes.
    pub fn water_depth(&self, z: &[f32]) -> Vec<f32> {
        self.filled
            .iter()
            .zip(z)
            .map(|(&f, &h)| (f - h).max(0.0))
            .collect()
    }
}

/// Total-order key of an f32 (for the queue); larger floats give larger keys.
#[inline]
fn order_key(v: f32) -> u32 {
    let b = v.to_bits();
    if b & 0x8000_0000 != 0 {
        !b
    } else {
        b | 0x8000_0000
    }
}

/// The queue of the flood: cells by height, then by order of insertion. A radix heap (Ahuja,
/// Mehlhorn, Orlin and Tarjan 1990): the flood never adds a height below the last one it took,
/// so a cell only has to be sorted by the highest bit in which its key differs from that one.
/// Equal keys share a bucket and stay in the order of insertion.
///
/// **Both zeros.** `-0.0` has a smaller key than `0.0` but is not lower, so at level `0.0` the flood
/// can add a cell of height `-0.0`. That is the only key below the last one. Such cells
/// wait in `below` and come first.
struct FloodQueue {
    /// Key of the last entry taken from the buckets.
    last: u32,
    /// Bucket `b >= 1`: the highest different bit is `b - 1`. Bucket 0 is not used.
    buckets: [Vec<(u32, u32)>; 33],
    /// Bit `b` is set if bucket `b` has entries.
    used: u64,
    /// Cells with the key `last`.
    now: VecDeque<u32>,
    below: VecDeque<u32>,
}

impl FloodQueue {
    fn new() -> Self {
        FloodQueue {
            last: 0,
            buckets: std::array::from_fn(|_| Vec::new()),
            used: 0,
            now: VecDeque::new(),
            below: VecDeque::new(),
        }
    }

    fn is_empty(&self) -> bool {
        self.used == 0 && self.now.is_empty() && self.below.is_empty()
    }

    #[inline]
    fn push(&mut self, v: f32, i: u32) {
        let key = order_key(v);
        if key > self.last {
            self.sort_in(key, i);
        } else if key == self.last {
            self.now.push_back(i);
        } else {
            debug_assert!(v == 0.0 && self.last == order_key(0.0));
            self.below.push_back(i);
        }
    }

    /// Puts a key above `last` in its bucket.
    #[inline]
    fn sort_in(&mut self, key: u32, i: u32) {
        let b = 32 - (key ^ self.last).leading_zeros();
        self.buckets[b as usize].push((key, i));
        self.used |= 1 << b;
    }

    #[inline]
    fn pop(&mut self) -> Option<u32> {
        if let Some(i) = self.below.pop_front() {
            return Some(i);
        }
        if self.now.is_empty() {
            self.refill();
        }
        self.now.pop_front()
    }

    /// Spreads the first bucket over the smaller ones, which are all empty.
    fn refill(&mut self) {
        if self.used == 0 {
            return;
        }
        let b = self.used.trailing_zeros() as usize;
        self.used &= !(1 << b);
        let mut entries = std::mem::take(&mut self.buckets[b]);
        self.last = entries.iter().map(|e| e.0).min().unwrap_or(self.last);
        for &(key, i) in &entries {
            if key == self.last {
                self.now.push_back(i);
            } else {
                self.sort_in(key, i);
            }
        }
        // keep the memory for later entries
        entries.clear();
        self.buckets[b] = entries;
    }
}

/// Calls `f` for the neighbours of cell `i` in [`D8`] order.
#[inline]
fn each_neighbour(grid: Grid, i: u32, mut f: impl FnMut(u32)) {
    let (x, y) = grid.xy(i);
    if x > 0 && y > 0 && x + 1 < grid.w && y + 1 < grid.h {
        for (dx, dy) in D8 {
            f(i.wrapping_add_signed(dy.wrapping_mul(grid.w as i32).wrapping_add(dx)));
        }
    } else {
        for k in 0..8 {
            if let Some(nb) = grid.neighbour(i, k) {
                f(nb);
            }
        }
    }
}

/// The shared flood core. `allowed(c, n)` says whether `n` may be reached from `c` (water in
/// `n` may drain to `c`); [`priority_flood`] allows every pair, hierarchical routing restricts it.
pub(crate) fn flood_core(
    z: &[f32],
    grid: Grid,
    outlet: Vec<bool>,
    allowed: impl Fn(u32, u32) -> bool,
) -> Result<Flooded, NodeError> {
    let n = grid.len();
    let mut filled = z.to_vec();
    let mut lake = vec![0u32; n];
    let mut parent = vec![NONE; n];
    let mut order = Vec::with_capacity(n);
    let mut closed = vec![false; n];
    let mut lakes: Vec<Lake> = Vec::new();
    let mut queue = FloodQueue::new();
    for (i, &o) in outlet.iter().enumerate() {
        if o {
            closed[i] = true;
            queue.push(z[i], i as u32);
        }
    }
    if queue.is_empty() {
        return Err(NodeError::bad_param(
            "outlets",
            "the flow grid has no outlet cell",
        ));
    }
    let mut pit: VecDeque<u32> = VecDeque::new();
    while let Some(c) = queue.pop() {
        order.push(c);
        let level = filled[c as usize];
        each_neighbour(grid, c, |nb| {
            let ni = nb as usize;
            if closed[ni] || !allowed(c, nb) {
                return;
            }
            closed[ni] = true;
            parent[ni] = c;
            if z[ni] < level {
                // A new lake: fill it completely now, so one connected lake gets one label.
                let id = lakes.len() as u32 + 1;
                lakes.push(Lake {
                    id,
                    level,
                    cells: 0,
                    depth_sum: 0.0,
                    outlet: c,
                    entry: nb,
                    deepest: nb,
                    bottom: z[ni],
                    into: 0,
                });
                let lk = &mut lakes[id as usize - 1];
                pit.push_back(nb);
                while let Some(p) = pit.pop_front() {
                    let pi = p as usize;
                    filled[pi] = level;
                    lake[pi] = id;
                    lk.cells += 1;
                    lk.depth_sum += (level - z[pi]) as f64;
                    if z[pi] < lk.bottom {
                        lk.bottom = z[pi];
                        lk.deepest = p;
                    }
                    order.push(p);
                    each_neighbour(grid, p, |q| {
                        let qi = q as usize;
                        if closed[qi] || !allowed(p, q) {
                            return;
                        }
                        closed[qi] = true;
                        parent[qi] = p;
                        if z[qi] < level {
                            pit.push_back(q);
                        } else {
                            queue.push(z[qi], q);
                        }
                    });
                }
            } else {
                queue.push(z[ni], nb);
            }
        });
    }
    if order.len() != n {
        let missing = closed.iter().position(|&c| !c).unwrap_or(0) as u32;
        let (x, y) = grid.xy(missing);
        return Err(NodeError::Failed(format!(
            "flow: {} cells cannot reach an outlet (first at ({x}, {y}))",
            n - order.len()
        )));
    }
    // Downstream lake of each cell along flood parents (parents come first in `order`).
    let mut down = vec![0u32; n];
    for &c in &order {
        let p = parent[c as usize];
        if p != NONE {
            let pl = lake[p as usize];
            down[c as usize] = if pl != 0 { pl } else { down[p as usize] };
        }
    }
    for lk in &mut lakes {
        lk.into = down[lk.outlet as usize];
    }
    Ok(Flooded {
        grid,
        filled,
        lake,
        lakes,
        parent,
        order,
        outlet,
    })
}

/// The outlet flags of a grid.
pub fn outlet_flags(grid: Grid, outlets: &Outlets) -> Result<Vec<bool>, NodeError> {
    outlets.check(grid)?;
    Ok((0..grid.len() as u32)
        .map(|i| outlets.is_outlet(grid, i))
        .collect())
}

/// Labelled priority-flood of heights `z` (row-major, `grid` sized, finite) toward `outlets`.
pub fn priority_flood(z: &[f32], grid: Grid, outlets: &Outlets) -> Result<Flooded, NodeError> {
    check_heights(grid, z)?;
    let outlet = outlet_flags(grid, outlets)?;
    flood_core(z, grid, outlet, |_, _| true)
}

/// Only the filled heights of [`priority_flood`].
pub fn fill(z: &[f32], grid: Grid, outlets: &Outlets) -> Result<Vec<f32>, NodeError> {
    Ok(priority_flood(z, grid, outlets)?.filled)
}

/// Cells of `z` that are pits: not outlets and without a neighbour at or below their height.
/// Empty for any surface filled by [`priority_flood`]. (A filled surface can still have flats;
/// [`drains_everywhere`] checks the full no-pit property.)
pub fn pits(z: &[f32], grid: Grid, outlets: &Outlets) -> Vec<u32> {
    (0..grid.len().min(z.len()) as u32)
        .filter(|&i| {
            !outlets.is_outlet(grid, i)
                && (0..8).all(|k| {
                    grid.neighbour(i, k)
                        .is_none_or(|nb| z[nb as usize] > z[i as usize])
                })
        })
        .collect()
}

/// True if from every cell a path to an outlet exists along which the height never rises (the
/// "no pits" property of a filled surface, flats included).
pub fn drains_everywhere(z: &[f32], grid: Grid, outlets: &Outlets) -> bool {
    if z.len() != grid.len() || outlets.check(grid).is_err() {
        return false;
    }
    // Reverse search from the outlets, climbing only to cells at or above the current one.
    let n = grid.len();
    let mut seen = vec![false; n];
    let mut stack: Vec<u32> = (0..n as u32)
        .filter(|&i| outlets.is_outlet(grid, i))
        .collect();
    for &i in &stack {
        seen[i as usize] = true;
    }
    while let Some(c) = stack.pop() {
        for k in 0..8 {
            if let Some(nb) = grid.neighbour(c, k) {
                let ni = nb as usize;
                if !seen[ni] && z[ni] >= z[c as usize] {
                    seen[ni] = true;
                    stack.push(nb);
                }
            }
        }
    }
    seen.iter().all(|&s| s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::hash::hash_unit;
    use proptest::prelude::*;
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    /// The flood with a binary heap, as it was before the radix queue: the reference.
    fn flood_with_heap(
        z: &[f32],
        grid: Grid,
        outlet: Vec<bool>,
        allowed: impl Fn(u32, u32) -> bool,
    ) -> Result<Flooded, NodeError> {
        let n = grid.len();
        let mut filled = z.to_vec();
        let mut lake = vec![0u32; n];
        let mut parent = vec![NONE; n];
        let mut order = Vec::with_capacity(n);
        let mut closed = vec![false; n];
        let mut lakes: Vec<Lake> = Vec::new();
        let mut heap: BinaryHeap<Reverse<(u64, u32)>> = BinaryHeap::new();
        let mut seq: u64 = 0;
        let mut push = |heap: &mut BinaryHeap<Reverse<(u64, u32)>>, v: f32, i: u32| {
            heap.push(Reverse(((order_key(v) as u64) << 32 | seq, i)));
            seq += 1;
        };
        for (i, &o) in outlet.iter().enumerate() {
            if o {
                closed[i] = true;
                push(&mut heap, z[i], i as u32);
            }
        }
        if heap.is_empty() {
            return Err(NodeError::bad_param(
                "outlets",
                "the flow grid has no outlet cell",
            ));
        }
        let mut pit: VecDeque<u32> = VecDeque::new();
        while let Some(Reverse((_, c))) = heap.pop() {
            order.push(c);
            let level = filled[c as usize];
            for k in 0..8 {
                let Some(nb) = grid.neighbour(c, k) else {
                    continue;
                };
                let ni = nb as usize;
                if closed[ni] || !allowed(c, nb) {
                    continue;
                }
                closed[ni] = true;
                parent[ni] = c;
                if z[ni] < level {
                    // A new lake: fill it completely now, so one connected lake gets one label.
                    let id = lakes.len() as u32 + 1;
                    lakes.push(Lake {
                        id,
                        level,
                        cells: 0,
                        depth_sum: 0.0,
                        outlet: c,
                        entry: nb,
                        deepest: nb,
                        bottom: z[ni],
                        into: 0,
                    });
                    let lk = &mut lakes[id as usize - 1];
                    pit.push_back(nb);
                    while let Some(p) = pit.pop_front() {
                        let pi = p as usize;
                        filled[pi] = level;
                        lake[pi] = id;
                        lk.cells += 1;
                        lk.depth_sum += (level - z[pi]) as f64;
                        if z[pi] < lk.bottom {
                            lk.bottom = z[pi];
                            lk.deepest = p;
                        }
                        order.push(p);
                        for kk in 0..8 {
                            let Some(q) = grid.neighbour(p, kk) else {
                                continue;
                            };
                            let qi = q as usize;
                            if closed[qi] || !allowed(p, q) {
                                continue;
                            }
                            closed[qi] = true;
                            parent[qi] = p;
                            if z[qi] < level {
                                pit.push_back(q);
                            } else {
                                push(&mut heap, z[qi], q);
                            }
                        }
                    }
                } else {
                    push(&mut heap, z[ni], nb);
                }
            }
        }
        if order.len() != n {
            let missing = closed.iter().position(|&c| !c).unwrap_or(0) as u32;
            let (x, y) = grid.xy(missing);
            return Err(NodeError::Failed(format!(
                "flow: {} cells cannot reach an outlet (first at ({x}, {y}))",
                n - order.len()
            )));
        }
        // Downstream lake of each cell along flood parents (parents come first in `order`).
        let mut down = vec![0u32; n];
        for &c in &order {
            let p = parent[c as usize];
            if p != NONE {
                let pl = lake[p as usize];
                down[c as usize] = if pl != 0 { pl } else { down[p as usize] };
            }
        }
        for lk in &mut lakes {
            lk.into = down[lk.outlet as usize];
        }
        Ok(Flooded {
            grid,
            filled,
            lake,
            lakes,
            parent,
            order,
            outlet,
        })
    }

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|v| v.to_bits()).collect()
    }

    /// Compares every result of the two floods by its bits.
    fn assert_same_flood(a: &Flooded, b: &Flooded, what: &str) {
        assert!(a.order == b.order, "order: {what}");
        assert!(a.parent == b.parent, "parent: {what}");
        assert!(bits(&a.filled) == bits(&b.filled), "filled: {what}");
        assert!(a.lake == b.lake && a.outlet == b.outlet, "lake: {what}");
        assert_eq!(a.lakes.len(), b.lakes.len(), "{what}");
        for (a, b) in a.lakes.iter().zip(&b.lakes) {
            let key = |l: &Lake| {
                (
                    [l.id, l.cells, l.outlet, l.entry, l.deepest, l.into],
                    [l.level.to_bits(), l.bottom.to_bits()],
                    l.depth_sum.to_bits(),
                )
            };
            assert_eq!(key(a), key(b), "{what}");
        }
    }

    /// The radix queue visits the cells in the order of the binary heap: rough ground, many equal
    /// heights, both zeros, a flat sea, the largest numbers, and blocked edges.
    #[test]
    fn radix_queue_equals_the_heap() {
        let mut zeros_out_of_order = 0;
        for case in 0..1500u64 {
            let u = |k: u32, i: u64| hash_unit(case, k, i as i64, 0, 0);
            let (w, h) = (1 + (u(0, 0) * 40.0) as u32, 1 + (u(0, 1) * 40.0) as u32);
            let g = grid(w, h);
            let n = g.len() as u64;
            let z: Vec<f32> = (0..n)
                .map(|i| {
                    let v = u(1, i);
                    let sign = if u(2, i) < 0.5 { 1.0f32 } else { -1.0 };
                    match case % 6 {
                        0 => v * 1000.0 - 300.0,
                        1 => (v * 4.0).floor() - 2.0,
                        2 => 0.0 * sign,
                        3 => {
                            if v < 0.6 {
                                0.0 * sign
                            } else {
                                sign * (v * 5.0).floor()
                            }
                        }
                        4 => (v * 50.0 - 25.0).max(0.0),
                        _ => {
                            [f32::MAX, f32::MIN, 1e-45, -1e-45, 0.0, -0.0, 1.0][(v * 6.99) as usize]
                        }
                    }
                })
                .collect();
            let outlet: Vec<bool> = (0..n)
                .map(|i| match case % 4 {
                    0 => u(3, i) < 0.05 || i == 0,
                    _ => g.is_edge(i as u32),
                })
                .collect();
            let blocked = case % 5 == 0;
            let allowed =
                |c: u32, n: u32| !blocked || hash_unit(case, 4, c as i64, n as i64, 0) < 0.9;
            let a = flood_core(&z, g, outlet.clone(), allowed);
            let b = flood_with_heap(&z, g, outlet, allowed);
            match (a, b) {
                (Ok(a), Ok(b)) => {
                    assert_same_flood(&a, &b, &format!("case {case}, {w} x {h}"));
                    let key = |c: u32| order_key(a.filled[c as usize]);
                    zeros_out_of_order += a.order.windows(2).any(|o| key(o[1]) < key(o[0])) as u32;
                }
                (a, b) => assert_eq!(
                    a.map(|_| ()).unwrap_err().to_string(),
                    b.map(|_| ()).unwrap_err().to_string()
                ),
            }
        }
        assert!(zeros_out_of_order > 100, "{zeros_out_of_order}");
    }

    /// Time of the two queues (run by hand):
    /// `cargo test --release -p terrane-core flood_speed -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn flood_speed() {
        for n in [512u32, 1024] {
            let g = grid(n, n);
            let z: Vec<f32> = (0..g.len() as u32)
                .map(|i| {
                    let (x, y) = g.xy(i);
                    let (x, y) = (x as f32, y as f32);
                    let wave =
                        crate::ops::fmath::sin(x * 0.021) * crate::ops::fmath::cos(y * 0.017);
                    (800.0 * wave + 0.5 * hash_unit(1, 0, i as i64, 0, 0) * (1.0 + x.min(y) * 0.05))
                        .max(-100.0)
                })
                .collect();
            let out = outlet_flags(g, &Outlets::EDGES).unwrap();
            for _ in 0..3 {
                let t = std::time::Instant::now();
                let a = flood_with_heap(&z, g, out.clone(), |_, _| true).unwrap();
                let t1 = t.elapsed();
                let t = std::time::Instant::now();
                let b = flood_core(&z, g, out.clone(), |_, _| true).unwrap();
                let t2 = t.elapsed();
                assert_same_flood(&a, &b, "speed");
                println!("{n} px: {t1:?} -> {t2:?}");
            }
        }
    }

    fn grid(w: u32, h: u32) -> Grid {
        Grid::new(w, h).expect("grid")
    }

    #[test]
    fn grid_helpers() {
        let g = grid(4, 3);
        assert_eq!(g.len(), 12);
        assert!(!g.is_empty());
        assert_eq!(g.index(1, 2), 9);
        assert_eq!(g.xy(9), (1, 2));
        assert_eq!(g.neighbour(0, 2), None);
        assert_eq!(g.neighbour(0, 0), Some(1));
        assert_eq!(g.neighbour(0, 1), Some(4));
        assert_eq!(g.neighbour(5, 6), Some(0));
        assert_eq!(g.direction(5, 0), Some(6));
        assert_eq!(g.direction(0, 11), None);
        assert!(g.is_edge(0) && g.is_edge(7) && !g.is_edge(5));
        assert!(Grid::new(0, 3).is_err());
        assert!(Grid::new(70_000, 70_000).is_err());
        let r = Region::on_grid(2.0, 0, 0, 5, 6);
        assert_eq!(Grid::of(&r).expect("grid"), grid(5, 6));
        assert!(is_diagonal(4) && !is_diagonal(3));
        for k in 0..8 {
            let (dx, dy) = D8[k];
            let d = ((dx * dx + dy * dy) as f64).sqrt();
            assert_eq!(D8_DIST[k], d);
        }
    }

    #[test]
    fn outlets_rules() {
        let g = grid(3, 3);
        assert!(Outlets::EDGES.is_outlet(g, 0));
        assert!(!Outlets::EDGES.is_outlet(g, 4));
        let m = [false, false, false, false, true, false, false, false, false];
        assert!(Outlets::mask(&m).is_outlet(g, 4));
        assert!(!Outlets::mask(&m).is_outlet(g, 0));
        assert!(Outlets::edges_and_mask(&m).is_outlet(g, 0));
        assert!(Outlets::mask(&[false; 9]).check(g).is_err());
        assert!(Outlets::mask(&[true; 4]).check(g).is_err());
        assert!(Outlets::default().check(g).is_err());
        assert_eq!(
            outlet_flags(g, &Outlets::EDGES).expect("flags"),
            vec![true, true, true, true, false, true, true, true, true]
        );
    }

    #[test]
    fn rejects_bad_heights() {
        let g = grid(3, 3);
        assert!(priority_flood(&[0.0; 8], g, &Outlets::EDGES).is_err());
        let mut z = [0.0f32; 9];
        z[4] = f32::NAN;
        assert!(priority_flood(&z, g, &Outlets::EDGES).is_err());
    }

    /// A square basin: rim at `rim`, floor at `floor`, one notch in the rim at `notch`.
    fn basin(w: u32, rim: f32, floor: f32, notch: f32) -> (Grid, Vec<f32>, u32) {
        let g = grid(w, w);
        let mut z = vec![0.0f32; g.len()];
        for y in 0..w {
            for x in 0..w {
                let ring = x == 1 || y == 1 || x == w - 2 || y == w - 2;
                let inner = x > 1 && y > 1 && x < w - 2 && y < w - 2;
                z[g.index(x, y) as usize] = if ring {
                    rim
                } else if inner {
                    floor + (x + y) as f32 * 0.01
                } else {
                    0.0
                };
            }
        }
        let notch_i = g.index(w / 2, 1);
        z[notch_i as usize] = notch;
        (g, z, notch_i)
    }

    #[test]
    fn single_basin_lake_table() {
        let (g, z, notch) = basin(10, 50.0, 10.0, 30.0);
        let f = priority_flood(&z, g, &Outlets::EDGES).expect("flood");
        assert_eq!(f.lakes.len(), 1);
        let lk = &f.lakes[0];
        assert_eq!(lk.id, 1);
        assert_eq!(lk.level, 30.0);
        assert_eq!(lk.cells, 36);
        assert_eq!(lk.outlet, notch);
        assert_eq!(lk.into, 0);
        assert_eq!(lk.deepest, g.index(2, 2));
        assert_eq!(lk.bottom, 10.04);
        let expect: f64 = (2..8)
            .flat_map(|y| (2..8).map(move |x| (30.0f32 - (10.0 + (x + y) as f32 * 0.01)) as f64))
            .sum();
        assert!((lk.depth_sum - expect).abs() < 1e-9);
        assert!((lk.volume_m3(2.0) - 4.0 * expect).abs() < 1e-6);
        assert!((lk.max_depth() - (30.0 - 10.04)).abs() < 1e-6);
        assert!(f.is_lake(g.index(4, 4)) && !f.is_lake(notch));
        assert_eq!(f.filled[g.index(4, 4) as usize], 30.0);
        assert_eq!(f.filled[g.index(1, 1) as usize], 50.0);
        let d = f.water_depth(&z);
        assert_eq!(d[0], 0.0);
        assert!((d[g.index(2, 2) as usize] - 19.96).abs() < 1e-5);
        assert!(drains_everywhere(&f.filled, g, &Outlets::EDGES));
        assert!(!drains_everywhere(&z, g, &Outlets::EDGES));
        assert!(pits(&f.filled, g, &Outlets::EDGES).is_empty());
        assert!(!pits(&z, g, &Outlets::EDGES).is_empty());
    }

    #[test]
    fn nested_lakes_spill_into_each_other() {
        // Two basins side by side on a 1-row-tall strip: west basin (level 20) spills east into
        // the east basin (level 10), which spills over the east rim to the grid edge.
        // Heights along x (the strip is 3 rows: edges, the strip, edges).
        let row = [100.0, 100.0, 5.0, 4.0, 5.0, 20.0, 2.0, 1.0, 2.0, 10.0, 0.0];
        let w = row.len() as u32;
        let g = grid(w, 3);
        let mut z = vec![100.0f32; g.len()];
        for (x, &v) in row.iter().enumerate() {
            z[g.index(x as u32, 1) as usize] = v;
        }
        // Only the east end drains.
        let mut m = vec![false; g.len()];
        m[g.index(w - 1, 1) as usize] = true;
        let f = priority_flood(&z, g, &Outlets::mask(&m)).expect("flood");
        assert_eq!(f.lakes.len(), 2);
        let east = &f.lakes[0];
        let west = &f.lakes[1];
        assert_eq!((east.level, east.cells), (10.0, 3));
        assert_eq!((west.level, west.cells), (20.0, 3));
        assert_eq!(east.outlet, g.index(9, 1));
        assert_eq!(west.outlet, g.index(5, 1));
        assert_eq!(east.into, 0);
        assert_eq!(west.into, east.id);
        assert!(drains_everywhere(&f.filled, g, &Outlets::mask(&m)));
    }

    #[test]
    fn parents_and_order_form_a_tree() {
        let g = grid(17, 13);
        let z: Vec<f32> = (0..g.len() as i64)
            .map(|i| hash_unit(3, 0, i, 0, 0) * 100.0)
            .collect();
        let f = priority_flood(&z, g, &Outlets::EDGES).expect("flood");
        let mut pos = vec![0usize; g.len()];
        for (k, &c) in f.order.iter().enumerate() {
            pos[c as usize] = k;
        }
        for i in 0..g.len() {
            let p = f.parent[i];
            if f.outlet[i] {
                assert_eq!(p, NONE);
            } else {
                assert!(pos[p as usize] < pos[i]);
                assert!(f.filled[p as usize] <= f.filled[i]);
                assert!(g.direction(i as u32, p).is_some());
            }
            assert!(f.filled[i] >= z[i]);
        }
        assert_eq!(fill(&z, g, &Outlets::EDGES).expect("fill"), f.filled);
    }

    #[test]
    fn unreachable_cells_are_an_error() {
        // Outlet mask on the left column only; the flood must still reach everything.
        let g = grid(4, 4);
        let mut m = vec![false; 16];
        m[0] = true;
        let f = flood_core(&[1.0; 16], g, m.clone(), |_, _| true).expect("flood");
        assert_eq!(f.order.len(), 16);
        // A barrier that forbids every move leaves cells unreached.
        assert!(flood_core(&[1.0; 16], g, m, |_, _| false).is_err());
    }

    fn rand_grid(seed: u64, w: u32, h: u32, quant: f32) -> Vec<f32> {
        (0..w as i64 * h as i64)
            .map(|i| (hash_unit(seed, 1, i, 0, 0) * quant).floor())
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn no_pits_after_filling(seed in any::<u64>(), w in 2u32..24, h in 2u32..24, q in 1.0f32..50.0) {
            let g = grid(w, h);
            let z = rand_grid(seed, w, h, q);
            let f = priority_flood(&z, g, &Outlets::EDGES).expect("flood");
            prop_assert!(drains_everywhere(&f.filled, g, &Outlets::EDGES));
            prop_assert!(pits(&f.filled, g, &Outlets::EDGES).is_empty());
            // Lakes: every raised cell is labelled, labels are exactly the raised cells, levels match.
            for (i, &zi) in z.iter().enumerate() {
                let raised = f.filled[i] > zi;
                prop_assert_eq!(raised, f.lake[i] != 0);
                if raised {
                    prop_assert_eq!(f.lakes[f.lake[i] as usize - 1].level, f.filled[i]);
                }
            }
            let cells: u32 = f.lakes.iter().map(|l| l.cells).sum();
            prop_assert_eq!(cells as usize, f.lake.iter().filter(|&&l| l != 0).count());
            // Filling twice changes nothing.
            let again = priority_flood(&f.filled, g, &Outlets::EDGES).expect("flood");
            prop_assert_eq!(&again.filled, &f.filled);
            prop_assert!(again.lakes.is_empty());
        }

        #[test]
        fn one_label_per_connected_lake(seed in any::<u64>(), w in 3u32..20, h in 3u32..20) {
            let g = grid(w, h);
            let z = rand_grid(seed, w, h, 8.0);
            let f = priority_flood(&z, g, &Outlets::EDGES).expect("flood");
            for i in 0..g.len() as u32 {
                if f.lake[i as usize] == 0 { continue; }
                for k in 0..8 {
                    if let Some(nb) = g.neighbour(i, k) {
                        let l = f.lake[nb as usize];
                        prop_assert!(l == 0 || l == f.lake[i as usize]);
                    }
                }
            }
        }
    }
}
