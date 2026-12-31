//! Which water is a lake and which is a river. The reader and the pictures use this one rule, so
//! that people never live on water that the picture shows as a lake.
//!
//! Hollows alone cannot tell it. The bed of a river has hollows too, and a shallow lake, or one at
//! the edge of the map, has none.

use terrane_core::ops::flow::priority_flood::NONE;

/// Hollows in the bed of a river are part of the river, also where it is this much wider than usual
/// (in halves).
const RIVER_HALVES: u32 = 3;
/// The narrowest river that a lake is compared with, from its middle to dry ground (cells).
const RIVER_CELLS: u32 = 2;
/// A wide part with more cells than this times the square of its half width is long like a river.
const LAKE_LONG: u64 = 24;
/// The width of a river is measured along this many cells up and down the flow.
const COURSE_CELLS: usize = 64;

/// The water of a grid of `w` x `h` cells.
#[derive(Clone, Copy)]
pub struct Waters<'a> {
    pub w: usize,
    pub h: usize,
    /// Fresh water of any depth, no sea.
    pub wet: &'a [bool],
    /// The wet cells that lie in a hollow.
    pub hollow: &'a [bool],
    /// Neither fresh water nor dry ground: the sea and the salt lakes.
    pub other: &'a [bool],
    /// The cell that gets the water of each cell, or [`NONE`].
    pub recv: &'a [u32],
    /// The ground that drains through each cell, in any unit.
    pub area: &'a [f64],
}

/// Steps from each cell to the nearest cell of `goal`, also across corners. `u32::MAX` without one.
pub(crate) fn steps_to(w: usize, h: usize, goal: impl Fn(usize) -> bool) -> Vec<u32> {
    let mut d: Vec<u32> = (0..w * h)
        .map(|i| if goal(i) { 0 } else { u32::MAX })
        .collect();
    let mut relax = |i: usize, back: bool| {
        let (x, y) = (i % w, i / w);
        let mut best = d[i];
        // the four neighbours that this pass has already seen
        let side = if back { x + 1 < w } else { x > 0 };
        if side {
            best = best.min(d[if back { i + 1 } else { i - 1 }].saturating_add(1));
        }
        let row = if back { y + 1 < h } else { y > 0 };
        if row {
            let j = if back { i + w } else { i - w };
            let row = &d[j - usize::from(x > 0)..=j + usize::from(x + 1 < w)];
            best = row.iter().fold(best, |a, v| a.min(v.saturating_add(1)));
        }
        d[i] = best;
    };
    (0..w * h).for_each(|i| relax(i, false));
    (0..w * h).rev().for_each(|i| relax(i, true));
    d
}

/// Steps from each cell of `inside` to the nearest cell of `from` on a way through `inside`.
fn steps_in(
    w: usize,
    h: usize,
    inside: impl Fn(usize) -> bool,
    from: impl Fn(usize) -> bool,
) -> Vec<u32> {
    let mut d = vec![u32::MAX; w * h];
    let mut line: Vec<u32> = Vec::new();
    for i in (0..w * h).filter(|i| inside(*i) && from(*i)) {
        d[i] = 0;
        line.push(i as u32);
    }
    let mut next = 0;
    while let Some(&i) = line.get(next) {
        next += 1;
        let i = i as usize;
        let (x, y) = (i % w, i / w);
        for v in y.saturating_sub(1)..=(y + 1).min(h - 1) {
            for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                let j = v * w + u;
                if d[j] == u32::MAX && inside(j) {
                    d[j] = d[i] + 1;
                    line.push(j as u32);
                }
            }
        }
    }
    d
}

/// The groups of cells of `inside` that touch, also at corners, and the cells of `beside` that
/// touch each group.
fn groups(
    w: usize,
    h: usize,
    inside: impl Fn(usize) -> bool,
    beside: impl Fn(usize) -> bool,
    mut f: impl FnMut(&[usize], &[usize]),
) {
    let mut seen = vec![false; w * h];
    let (mut cells, mut touch) = (Vec::new(), Vec::new());
    for start in 0..w * h {
        if seen[start] || !inside(start) {
            continue;
        }
        cells.clear();
        touch.clear();
        cells.push(start);
        seen[start] = true;
        let mut next = 0;
        while let Some(&i) = cells.get(next) {
            next += 1;
            let (x, y) = (i % w, i / w);
            for v in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = v * w + u;
                    if !inside(j) {
                        if beside(j) {
                            touch.push(j);
                        }
                    } else if !seen[j] {
                        seen[j] = true;
                        cells.push(j);
                    }
                }
            }
        }
        f(&cells, &touch);
    }
}

/// The lakes among the wet cells; all other wet cells are rivers.
pub fn lakes(water: &Waters) -> Vec<bool> {
    let dry = steps_to(water.w, water.h, |i| !water.wet[i] && !water.other[i]);
    let mut lake = wide_parts(water, &dry);
    add_hollows(water, &dry, &mut lake);
    lake
}

/// Adds `steps` rings of cells of `inside` to `cells`. `seen` is false everywhere, before and after.
fn grow(
    w: usize,
    h: usize,
    inside: impl Fn(usize) -> bool,
    steps: u32,
    cells: &mut Vec<usize>,
    seen: &mut [bool],
) {
    cells.iter().for_each(|i| seen[*i] = true);
    let mut from = 0;
    for _ in 0..steps {
        let to = cells.len();
        if from == to {
            break;
        }
        for k in from..to {
            let (x, y) = (cells[k] % w, cells[k] / w);
            for v in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for u in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = v * w + u;
                    if !seen[j] && inside(j) {
                        seen[j] = true;
                        cells.push(j);
                    }
                }
            }
        }
        from = to;
    }
    cells.iter().for_each(|i| seen[*i] = false);
}

/// Water that is much wider than a river, and not long like one. It needs no hollow: it can be
/// shallow or lie at the edge of the map. `dry` has the steps to dry ground.
fn wide_parts(water: &Waters, dry: &[u32]) -> Vec<bool> {
    let Waters { w, h, wet, .. } = *water;
    let mut lake = vec![false; wet.len()];
    let mut seen = vec![false; wet.len()];
    let mut middle = Vec::new();
    let steps = |i: usize| {
        if wet[i] && dry[i] != u32::MAX {
            dry[i]
        } else {
            0
        }
    };
    let widest = (0..wet.len()).map(steps).max().unwrap_or(0);
    // for a river of each width: what is left when it is taken away
    let mut river = RIVER_CELLS;
    while 2 * widest > RIVER_HALVES * river {
        let wide = |i: usize| steps(i) > river;
        groups(
            w,
            h,
            wide,
            |_| false,
            |cells, _| {
                let deep = cells.iter().map(|i| dry[*i]).max().unwrap_or(0);
                let half = u64::from(deep.saturating_sub(river));
                if 2 * deep <= RIVER_HALVES * river || cells.len() as u64 > LAKE_LONG * half * half
                {
                    return;
                }
                // a river that runs into the lake is a river again at some distance
                middle.clear();
                middle.extend(cells.iter().filter(|i| 2 * dry[**i] > deep));
                grow(w, h, wide, deep, &mut middle, &mut seen);
                grow(w, h, |i| wet[i], river, &mut middle, &mut seen);
                middle.iter().for_each(|i| lake[*i] = true);
            },
        );
        river += (river / 2).max(1);
    }
    lake
}

/// Adds the hollows to `lake` that are no part of the bed of a river.
fn add_hollows(water: &Waters, dry: &[u32], lake: &mut [bool]) {
    let Waters { w, h, .. } = *water;
    let n = lake.len();
    let hollow: Vec<bool> = (0..n).map(|i| water.hollow[i] && !lake[i]).collect();
    let streams: Vec<bool> = (0..n)
        .map(|i| water.wet[i] && !hollow[i] && !lake[i])
        .collect();
    let stream = |i: usize| streams[i];
    // the largest water that comes into each cell
    let mut main = vec![NONE; n];
    for i in (0..n).filter(|i| water.wet[*i]) {
        let to = water.recv[i];
        if to == NONE {
            continue;
        }
        let m = &mut main[to as usize];
        if *m == NONE || water.area[i] > water.area[*m as usize] {
            *m = i as u32;
        }
    }
    // from the middle of the river to dry ground, near each group of hollows
    let mut reach = vec![0u32; n];
    let mut course: Vec<u32> = Vec::new();
    groups(
        w,
        h,
        |i| hollow[i],
        stream,
        |cells, _| {
            let area = |i: &usize| water.area[*i];
            let Some(&from) = cells.iter().max_by(|a, b| area(a).total_cmp(&area(b))) else {
                return;
            };
            course.clear();
            for next in [water.recv, &main] {
                let mut i = from;
                for _ in 0..COURSE_CELLS {
                    match next[i] {
                        NONE => break,
                        to => i = to as usize,
                    }
                    if stream(i) {
                        course.push(dry[i]);
                    } else if !water.wet[i] {
                        break;
                    }
                }
            }
            if course.is_empty() {
                return;
            }
            // the width of its wider parts; a shallow shore on the way does not count much
            course.sort_unstable();
            let river = course[9 * course.len() / 10];
            let most = river.saturating_mul(RIVER_HALVES) / 2;
            cells.iter().for_each(|i| reach[*i] = most);
        },
    );
    // the wide part of a lake, and all that lies near to it
    let from_wide = steps_in(w, h, |i| hollow[i], |i| dry[i] > reach[i]);
    let narrow: Vec<bool> = (0..n)
        .map(|i| hollow[i] && from_wide[i] > reach[i].saturating_mul(2))
        .collect();
    for (l, a) in lake.iter_mut().zip(&hollow) {
        *l |= *a;
    }
    groups(
        w,
        h,
        |i| narrow[i],
        stream,
        |cells, touch| {
            if !touch.is_empty() {
                cells.iter().for_each(|i| lake[*i] = false);
            }
        },
    );
}
