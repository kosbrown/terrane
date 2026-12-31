//! Walks over the work grid: what each place owns, who is a neighbour, and how far a group goes.
//!
//! A person is on foot or in a boat, so each block has two states. A block of land can be walked
//! on, a block of water can be sailed on, and a boat river can have both. Costs are metres of
//! level ground, stored as whole decimetres: sums are exact, and the order of work never changes
//! a result. Equal costs go to the place with the lower number.

use super::ground::WorkGround;
use super::model::NO_OWNER;
use super::numbers::{BOARD_M, DIRECTIONS_16, GRADE_COST, STREAM_CROSSING_M, WATER_COST};
use crate::land::Cancel;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use terrane_core::error::NodeError;
use terrane_core::ops::fmath;

/// No way.
pub const NO_WAY: u32 = u32::MAX;
/// Decimetres in a metre.
const DM: f64 = 10.0;
/// The most that one step costs, so that long walks stay in 32 bits.
const STEP_MAX_DM: f64 = 5.0e7;
/// Ask for a cancel each time after this many blocks.
const CANCEL_EVERY: usize = 4096;

/// The first eight directions; the other eight are their opposites. The last four pass between
/// two blocks, see [`BETWEEN`].
const FORWARD: [(i64, i64); 8] = [
    (1, 0),
    (0, 1),
    (1, 1),
    (-1, 1),
    (2, 1),
    (1, 2),
    (-1, 2),
    (-2, 1),
];
/// The directions from this one on are the long ones.
const LONG: usize = 4;
/// The two blocks that each long direction passes between.
const BETWEEN: [[(i64, i64); 2]; 4] = [
    [(1, 0), (1, 1)],
    [(0, 1), (1, 1)],
    [(0, 1), (-1, 1)],
    [(-1, 0), (-1, 1)],
];

/// `metres` as a cost.
pub fn cost_of(metres: f64) -> u32 {
    (metres * DM).round().clamp(0.0, f64::from(NO_WAY - 1)) as u32
}

/// A cost in metres.
pub fn metres_of(cost: u32) -> f64 {
    f64::from(cost) / DM
}

/// The costs of all steps between neighbours.
#[derive(Clone)]
pub struct Walks {
    w: i64,
    h: i64,
    blocks: usize,
    /// On foot from each block in each direction of [`FORWARD`].
    foot: [Vec<u32>; 8],
    /// By boat: straight, diagonal and long.
    sail: [u32; 3],
    board: u32,
    on_foot: Vec<bool>,
    by_boat: Vec<bool>,
}

/// For each state (first all blocks on foot, then all by boat) the nearest place.
#[derive(Clone, Debug, PartialEq)]
pub struct Owners {
    label: Vec<Label>,
}

/// Ordered by cost, then place, then "a part of the way was by boat".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Label {
    cost: u32,
    place: u16,
    over_water: bool,
}

const NOBODY: Label = Label {
    cost: NO_WAY,
    place: NO_OWNER,
    over_water: true,
};

/// The land that a place reaches on foot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Owner {
    pub place: u16,
    pub cost: u32,
}

/// Two places whose grounds touch, with the cheapest way between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Neighbours {
    pub a: u16,
    pub b: u16,
    pub cost: u32,
    pub by_boat: bool,
}

impl Owners {
    /// The owner of a block of land and the walk to it, if no part of the way is by boat.
    pub fn on_foot(&self, block: usize) -> Option<Owner> {
        let l = self.label[block];
        (l.place != NO_OWNER && !l.over_water).then_some(Owner {
            place: l.place,
            cost: l.cost,
        })
    }
}

impl Walks {
    pub fn new(g: &WorkGround) -> Self {
        let (w, h) = (i64::from(g.grid.w), i64::from(g.grid.h));
        let step_m = g.grid.region.px * DIRECTIONS_16;
        let length = |(dx, dy): (i64, i64)| ((dx * dx + dy * dy) as f64).sqrt();
        let foot = std::array::from_fn(|k| {
            let d = FORWARD[k];
            // a long step has two parts: to the line between two blocks, and on
            let parts = if k < LONG { 1.0 } else { 2.0 };
            let straight_m = g.grid.region.px * length(d) / parts;
            let part_m = |from: (f64, bool), to: (f64, bool)| {
                let grade = ((to.0 - from.0) / straight_m).abs();
                let m = step_m * length(d) / parts * fmath::exp64((GRADE_COST * grade).min(50.0));
                if from.1 == to.1 {
                    m
                } else {
                    m + STREAM_CROSSING_M / 2.0
                }
            };
            let at = |i: usize| (f64::from(g.height[i]), g.stream[i]);
            (0..g.len())
                .map(|i| {
                    let Some(j) = neighbour(w, h, i, d).filter(|j| g.land[i] && g.land[*j]) else {
                        return NO_WAY;
                    };
                    let m = if k < LONG {
                        part_m(at(i), at(j))
                    } else {
                        let beside = BETWEEN[k - LONG].map(|d| neighbour(w, h, i, d));
                        let [Some(a), Some(b)] = beside else {
                            return NO_WAY;
                        };
                        if !(g.land[a] && g.land[b]) {
                            return NO_WAY;
                        }
                        let (a, b) = (at(a), at(b));
                        let middle = ((a.0 + b.0) / 2.0, a.1 || b.1);
                        part_m(at(i), middle) + part_m(middle, at(j))
                    };
                    (m * DM).round().min(STEP_MAX_DM) as u32
                })
                .collect()
        });
        Self {
            w,
            h,
            blocks: g.len(),
            foot,
            sail: [FORWARD[0], FORWARD[2], FORWARD[LONG]]
                .map(|d| cost_of(step_m * length(d) * WATER_COST)),
            board: cost_of(BOARD_M),
            on_foot: g.land.clone(),
            by_boat: g
                .water
                .iter()
                .zip(&g.boat)
                .map(|(water, river)| *water || *river)
                .collect(),
        }
    }

    /// Calls `f(state, cost of the step, the step uses a boat)` for each step from `state`.
    fn steps(&self, state: usize, mut f: impl FnMut(usize, u32, bool)) {
        let n = self.blocks;
        let (block, sailing) = (state % n, state >= n);
        if self.on_foot[block] && self.by_boat[block] {
            let other = if sailing { block } else { block + n };
            f(other, self.board, true);
        }
        for (k, d) in FORWARD.into_iter().enumerate() {
            for (from, d) in [(None, d), (Some(()), (-d.0, -d.1))] {
                let Some(j) = neighbour(self.w, self.h, block, d) else {
                    continue;
                };
                let sail = self.sail[[0, 1, 2, 2][k / 2]];
                if !sailing {
                    let cost = self.foot[k][if from.is_none() { block } else { j }];
                    if cost != NO_WAY {
                        f(j, cost, false);
                    } else if k < LONG && self.by_boat[j] {
                        f(j + n, self.board + sail, true);
                    }
                } else if self.by_boat[j] {
                    if k < LONG || self.is_water_beside(block, k, from.is_some()) {
                        f(j + n, sail, true);
                    }
                } else if k < LONG && self.on_foot[j] {
                    f(j, self.board + sail, true);
                }
            }
        }
    }

    /// A boat fits between the two blocks that a long step passes, `back` = in the other direction.
    fn is_water_beside(&self, block: usize, k: usize, back: bool) -> bool {
        BETWEEN[k - LONG].into_iter().all(|(dx, dy)| {
            let d = if back { (-dx, -dy) } else { (dx, dy) };
            neighbour(self.w, self.h, block, d).is_some_and(|j| self.by_boat[j])
        })
    }

    /// Lets the labels in `heap` spread as long as they are better, up to the cost `limit`.
    fn spread(
        &self,
        label: &mut [Label],
        mut heap: BinaryHeap<Reverse<(Label, u32)>>,
        limit: u32,
        cancel: Cancel,
    ) -> Result<(), NodeError> {
        let mut done = 0usize;
        while let Some(Reverse((l, state))) = heap.pop() {
            if l != label[state as usize] {
                continue;
            }
            done += 1;
            if done.is_multiple_of(CANCEL_EVERY) {
                cancel()?;
            }
            self.steps(state as usize, |to, cost, by_boat| {
                let next = Label {
                    cost: l.cost.saturating_add(cost),
                    over_water: l.over_water || by_boat,
                    ..l
                };
                if next.cost <= limit && next < label[to] {
                    label[to] = next;
                    heap.push(Reverse((next, to as u32)));
                }
            });
        }
        Ok(())
    }

    /// The same ground when nobody has a boat.
    pub fn without_boats(&self) -> Self {
        Self {
            by_boat: vec![false; self.blocks],
            ..self.clone()
        }
    }

    /// The nearest place for each block. `places` are pairs of a number and a block.
    pub fn owners(
        &self,
        places: impl IntoIterator<Item = (u16, usize)>,
        cancel: Cancel,
    ) -> Result<Owners, NodeError> {
        let mut o = Owners {
            label: vec![NOBODY; 2 * self.blocks],
        };
        self.add(&mut o, places, cancel)?;
        Ok(o)
    }

    /// New places take their ground from the others. The result is the same as with
    /// [`Walks::owners`] of all places.
    pub fn add(
        &self,
        o: &mut Owners,
        places: impl IntoIterator<Item = (u16, usize)>,
        cancel: Cancel,
    ) -> Result<(), NodeError> {
        let mut heap = BinaryHeap::new();
        for (place, block) in places {
            let l = Label {
                cost: 0,
                place,
                over_water: false,
            };
            if l < o.label[block] {
                o.label[block] = l;
                heap.push(Reverse((l, block as u32)));
            }
        }
        self.spread(&mut o.label, heap, NO_WAY - 1, cancel)
    }

    /// The cost of the walk from each block of land to the edge of the map, also by boat.
    pub fn to_the_edge(&self, cancel: Cancel) -> Result<Vec<u32>, NodeError> {
        let mut o = Owners {
            label: vec![NOBODY; 2 * self.blocks],
        };
        let start = Label {
            cost: 0,
            place: 0,
            over_water: false,
        };
        let mut heap = BinaryHeap::new();
        for b in 0..self.blocks {
            let (x, y) = (b as i64 % self.w, b as i64 / self.w);
            if x > 0 && y > 0 && x + 1 < self.w && y + 1 < self.h {
                continue;
            }
            for (state, open) in [(b, self.on_foot[b]), (b + self.blocks, self.by_boat[b])] {
                if open {
                    o.label[state] = start;
                    heap.push(Reverse((start, state as u32)));
                }
            }
        }
        self.spread(&mut o.label, heap, NO_WAY - 1, cancel)?;
        o.label.truncate(self.blocks);
        Ok(o.label.into_iter().map(|l| l.cost).collect())
    }

    /// The blocks of land up to the cost `limit` from `block`, also over water, in the order of
    /// their numbers.
    pub fn within(&self, block: usize, limit: u32, cancel: Cancel) -> Result<Vec<u32>, NodeError> {
        let mut label = vec![NOBODY; 2 * self.blocks];
        let start = Label {
            cost: 0,
            place: 0,
            over_water: false,
        };
        label[block] = start;
        let heap = BinaryHeap::from([Reverse((start, block as u32))]);
        self.spread(&mut label, heap, limit, cancel)?;
        Ok((0..self.blocks as u32)
            .filter(|&b| self.on_foot[b as usize] && label[b as usize].cost != NO_WAY)
            .collect())
    }

    /// All pairs of places whose grounds touch, in the order of their numbers.
    pub fn neighbours(&self, o: &Owners) -> Vec<Neighbours> {
        let mut best: BTreeMap<(u16, u16), (u32, bool)> = BTreeMap::new();
        for state in 0..2 * self.blocks {
            let l = o.label[state];
            if l.place == NO_OWNER {
                continue;
            }
            self.steps(state, |to, cost, by_boat| {
                let m = o.label[to];
                if m.place <= l.place || m.place == NO_OWNER {
                    return;
                }
                let way = (
                    l.cost.saturating_add(cost).saturating_add(m.cost),
                    l.over_water || m.over_water || by_boat,
                );
                let known = best.entry((l.place, m.place)).or_insert(way);
                *known = way.min(*known);
            });
        }
        best.into_iter()
            .map(|((a, b), (cost, by_boat))| Neighbours {
                a,
                b,
                cost,
                by_boat,
            })
            .collect()
    }
}

/// The block beside `i`.
fn neighbour(w: i64, h: i64, i: usize, (dx, dy): (i64, i64)) -> Option<usize> {
    let (x, y) = (i as i64 % w + dx, i as i64 / w + dy);
    ((0..w).contains(&x) && (0..h).contains(&y)).then_some((y * w + x) as usize)
}
