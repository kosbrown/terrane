//! The way out of a place to the places that it trades with, so that its main streets and gates
//! lie where a road comes in.
//!
//! Settlements does not know the roads, because Road Network comes after it. But a road takes the
//! cheapest ground. This search uses the same grid and the same costs as Road Network with its
//! first settings, so most roads leave a place near one of its streets.

use super::town::Ground;
use glam::DVec2;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use terrane_core::ops::fmath;

/// Cells across the longer side of the world.
const GRID: f64 = 256.0;
/// The search goes at most so many cells away from the place.
const FAR_CELLS: i64 = 40;
/// Costs of Road Network: grade against the grade limit, steeper ground, water, a bridge (m).
const GRADE: f64 = 0.08;
const GRADE_WEIGHT: f64 = 4.0;
const STEEP_WEIGHT: f64 = 50.0;
const WATER_WEIGHT: f64 = 20.0;
const BRIDGE_M: f64 = 200.0;
const FERRY_CELLS: i64 = 3;
/// The part of a way beyond the search costs so many times its length.
const BEYOND: f64 = 1.4;
/// Passes that make a line of cells round.
const ROUND_PASSES: usize = 24;

const MOVES: [(i64, i64); 16] = [
    (1, 0),
    (2, 1),
    (1, 1),
    (1, 2),
    (0, 1),
    (-1, 2),
    (-1, 1),
    (-2, 1),
    (-1, 0),
    (-2, -1),
    (-1, -1),
    (-1, -2),
    (0, -1),
    (1, -2),
    (1, -1),
    (2, -1),
];

const NONE: u32 = u32::MAX;

/// Lines from `from` to each of `to`, in the same order. A line ends at open water or at the edge
/// of the search. `None` when a place of this `radius` is smaller than a cell.
pub fn ways(g: &Ground, from: DVec2, to: &[DVec2], radius: f64) -> Option<Vec<Vec<DVec2>>> {
    let (corner, side) = g.world();
    let cell = side.max_element() / GRID;
    if radius < cell || to.is_empty() {
        return None;
    }
    let most = (side / cell).ceil();
    let cell_of = |p: DVec2| {
        let c = ((p - corner) / cell).floor();
        let c = c.clamp(DVec2::ZERO, most - 1.0);
        (c.x as i64, c.y as i64)
    };
    let (cx, cy) = cell_of(from);
    let farthest = to
        .iter()
        .map(|p| cell_of(*p))
        .map(|(x, y)| (x - cx).abs().max((y - cy).abs()))
        .max()?;
    let far = (farthest + farthest / 2 + 4).min(FAR_CELLS);
    let (x0, y0) = ((cx - far).max(0), (cy - far).max(0));
    let x1 = (cx + far).min(most.x as i64 - 1);
    let y1 = (cy + far).min(most.y as i64 - 1);
    let w = (x1 - x0 + 1) as usize;
    let n = w * (y1 - y0 + 1) as usize;
    let xy = |i: usize| (x0 + (i % w) as i64, y0 + (i / w) as i64);
    let index = |(x, y): (i64, i64)| {
        let inside = x >= x0 && y >= y0 && x <= x1 && y <= y1;
        inside.then(|| (y - y0) as usize * w + (x - x0) as usize)
    };
    let middle = |i: usize| {
        let (x, y) = xy(i);
        corner + (DVec2::new(x as f64, y as f64) + 0.5) * cell
    };
    // height, open water, stream
    let deep: Vec<bool> = (0..n).map(|i| g.deep(middle(i))).collect();
    // a road crosses water of less than three cells as a river
    let narrow = |i: usize| {
        let (x, y) = xy(i);
        [(1, 0), (0, 1), (1, 1), (1, -1)].iter().any(|(dx, dy)| {
            let wet = |k: i64| index((x + k * dx, y + k * dy)).is_none_or(|c| deep[c]);
            let side = |s: i64| (1..=FERRY_CELLS).take_while(|k| wet(s * k)).count() as i64;
            side(1) + side(-1) < FERRY_CELLS
        })
    };
    let ground: Vec<(f64, bool, bool)> = (0..n)
        .map(|i| {
            let p = middle(i);
            let lake = deep[i] && !narrow(i);
            (g.height(p), lake, deep[i] || g.stream(p, 0.5 * cell))
        })
        .collect();

    let start = index((cx, cy))?;
    // whole centimetres, so that the order is the same on each machine
    let mut cost = vec![u64::MAX; n];
    let mut before = vec![NONE; n];
    let mut open = BinaryHeap::new();
    cost[start] = 0;
    open.push(Reverse((0_u64, start as u32)));
    while let Some(Reverse((c, i))) = open.pop() {
        let i = i as usize;
        if c > cost[i] {
            continue;
        }
        let (x, y) = xy(i);
        let (z, _, wet) = ground[i];
        for (dx, dy) in MOVES {
            let Some(k) = index((x + dx, y + dy)) else {
                continue;
            };
            let l = ((dx * dx + dy * dy) as f64).sqrt() * cell;
            let (zk, lake, stream) = ground[k];
            let grade = (zk - z).abs() / l / GRADE;
            let mut m = l * (1.0 + GRADE_WEIGHT * grade * grade);
            m += STEEP_WEIGHT * l * (grade - 1.0).max(0.0);
            if lake {
                m += WATER_WEIGHT * l;
            } else if stream && !wet {
                m += BRIDGE_M;
            } else if stream {
                m += 3.0 * l;
            }
            let new = c + (m * 100.0) as u64;
            if new < cost[k] {
                cost[k] = new;
                before[k] = i as u32;
                open.push(Reverse((new, k as u32)));
            }
        }
    }

    let edge = |i: usize| {
        let (x, y) = xy(i);
        x == x0 || y == y0 || x == x1 || y == y1
    };
    let line = |goal: DVec2| {
        let end = index(cell_of(goal)).or_else(|| {
            let beyond = |i: usize| (BEYOND * 100.0 * middle(i).distance(goal)) as u64;
            (0..n)
                .filter(|i| edge(*i) && cost[*i] < u64::MAX)
                .min_by_key(|i| (cost[*i] + beyond(*i), *i))
        });
        let mut line = Vec::new();
        let mut at = end;
        while let Some(i) = at {
            line.push(i);
            at = (before[i] != NONE).then(|| before[i] as usize);
        }
        line.reverse();
        let dry = line.iter().take_while(|i| !ground[**i].1).count();
        let mut line: Vec<DVec2> = line[..dry].iter().map(|i| middle(*i)).collect();
        if let Some(first) = line.first_mut() {
            *first = from;
        }
        rounded(line)
    };
    Some(to.iter().map(|p| line(*p)).collect())
}

/// The line without the corners of the cells; its ends stay.
fn rounded(mut line: Vec<DVec2>) -> Vec<DVec2> {
    for _ in 0..ROUND_PASSES {
        let old = line.clone();
        for (k, p) in old.windows(3).enumerate() {
            line[k + 1] = 0.25 * p[0] + 0.5 * p[1] + 0.25 * p[2];
        }
    }
    line
}

/// The street of each road after a turn of the place, as (street, road). `to` are the directions of
/// the streets before the turn, and some of them are roads. `bend` is the angle from a road to a
/// street. The order around the place stays, so no two roads cross; all bends together are small.
pub fn joined(
    to: &[DVec2],
    is_road: &[bool],
    bend: impl Fn(usize, usize) -> f64,
) -> Vec<(usize, usize)> {
    let mut around: Vec<usize> = (0..to.len()).collect();
    let angle = |k: &usize| fmath::atan2_64(to[*k].y, to[*k].x);
    around.sort_by(|a, b| angle(a).total_cmp(&angle(b)).then(a.cmp(b)));
    let roads: Vec<usize> = around.iter().copied().filter(|k| is_road[*k]).collect();
    let n = roads.len();
    let mut best: Option<(f64, Vec<(usize, usize)>)> = None;
    // a place has at most seven streets
    for set in 0..1_u32 << around.len() {
        if n == 0 || set.count_ones() as usize != n {
            continue;
        }
        let streets: Vec<usize> = (around.iter().enumerate())
            .filter(|(i, _)| set & (1 << i) != 0)
            .map(|(_, k)| *k)
            .collect();
        for first in 0..n {
            let pairs: Vec<(usize, usize)> = (0..n)
                .map(|i| (streets[(i + first) % n], roads[i]))
                .collect();
            let square = |v: f64| v * v;
            let sum = pairs.iter().map(|(s, r)| square(bend(*s, *r))).sum();
            if best.as_ref().is_none_or(|b| sum < b.0) {
                best = Some((sum, pairs));
            }
        }
    }
    best.map_or(Vec::new(), |b| b.1)
}

/// Points of the line every `step` m, up to `length` m from its start.
pub fn stepped(line: &[DVec2], step: f64, length: f64) -> Vec<DVec2> {
    let mut out: Vec<DVec2> = line.first().copied().into_iter().collect();
    let (mut walked, mut next) = (0.0, step);
    for ab in line.windows(2) {
        let l = ab[0].distance(ab[1]);
        while next <= walked + l && next <= length {
            out.push(ab[0].lerp(ab[1], (next - walked) / l.max(1e-9)));
            next += step;
        }
        walked += l;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_have_the_same_distance() {
        let line = [DVec2::ZERO, DVec2::new(30.0, 0.0), DVec2::new(30.0, 40.0)];
        let p = stepped(&line, 20.0, 65.0);
        assert_eq!(p.len(), 4);
        assert!((p[2] - DVec2::new(30.0, 10.0)).length() < 1e-9);
    }
}
