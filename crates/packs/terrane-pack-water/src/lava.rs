//! Lava in Water Bodies: which hollows stay dry, and where the water that runs to lava ends.
//!
//! The `lava` mask says where lava lies on the ground (the height already holds its thickness).
//! A cell or pixel is lava at [`LAVA_INSIDE`] and more. Three rules follow:
//!
//! - **Lava is dry.** No lake and no stream lies on a lava pixel. The sea does: lava that stays
//!   below the sea level is sea bed, and lava that rises above it is land, by its height alone.
//! - **A lava hollow is dry.** [`dry_pools`] looks at each hollow with the water it would hold.
//!   The hollow stays dry when its deepest point is lava, or when lava covers at least half of
//!   its area. Lava that collects in a crater is level and covers the lowest ground, so the
//!   first test finds every lava lake, however low it is and however soft the edge of its mask
//!   is. A flow that ends in a lake lies on the ground: its thickness lifts it above the lowest
//!   ground beside it, and the lake stays. The second test finds a full crater with a narrow
//!   ring around the lava. There the lava stands just above the water, so touching lava from the
//!   water level up to [`ABOVE_M`] above it counts as a part of the hollow. Lava below the water
//!   level that is not in the hollow lies on the other side of a pass, and does not count: a
//!   flow that dams a lake and runs on downhill does not take its water.
//! - **Lava ends a stream.** [`sinks`] gives the cells where running water ends: all lava outside
//!   the lakes, and in a dry hollow also the ground below the lava surface. The water behind
//!   them does not come out on the other side.

use terrane_core::ops::flow::priority_flood::Grid;

/// A lava mask value at or above this is lava.
pub const LAVA_INSIDE: f32 = 0.5;
/// Lava at most this far above the deepest point of a hollow covers that point (m): the surface
/// of a lava lake is only level up to small steps.
pub const LEVEL_M: f32 = 0.1;
/// Lava that touches a hollow and stands at most this far above its level belongs to it (m).
pub const ABOVE_M: f32 = 5.0;

/// Counts of one hollow.
#[derive(Clone, Copy)]
struct Count {
    cells: u64,
    lava: u64,
    /// The lowest height of all cells and of the lava cells.
    bottom: f32,
    lava_bottom: f32,
}

/// Which pools of water a lava hollow holds, indexed by pool id - 1. `pool` is the pool id per
/// cell (0 = none, ids up to `n`), `level` the water level per cell (read in the pools only),
/// `h` the ground with the lava.
pub fn dry_pools(
    h: &[f32],
    lava: &[bool],
    (pool, n): (&[u32], usize),
    level: &[f32],
    grid: Grid,
) -> Vec<bool> {
    let mut counts = vec![
        Count {
            cells: 0,
            lava: 0,
            bottom: f32::INFINITY,
            lava_bottom: f32::INFINITY,
        };
        n
    ];
    for (i, &p) in pool.iter().enumerate() {
        if p != 0 {
            let c = &mut counts[(p - 1) as usize];
            c.cells += 1;
            c.bottom = c.bottom.min(h[i]);
            if lava[i] {
                c.lava += 1;
                c.lava_bottom = c.lava_bottom.min(h[i]);
            }
        }
    }
    // the lava cells beside each pool that belong to it, as `(pool, cell)`
    let mut starts: Vec<(u32, u32)> = Vec::new();
    for (i, &p) in pool.iter().enumerate() {
        if p == 0 {
            continue;
        }
        for k in 0..8 {
            if let Some(j) = grid.neighbour(i as u32, k)
                && lava[j as usize]
                && pool[j as usize] != p
                && (level[i]..=level[i] + ABOVE_M).contains(&h[j as usize])
            {
                starts.push((p, j));
            }
        }
    }
    starts.sort_unstable();
    starts.dedup();
    let half = |c: &Count, more: u64| 2 * (c.lava + more) >= c.cells + more;
    let mut dry: Vec<bool> = counts
        .iter()
        .map(|c| c.lava > 0 && (c.lava_bottom <= c.bottom + LEVEL_M || half(c, 0)))
        .collect();
    // Count the touching lava. The search of a pool stops as soon as there is enough of it.
    let mut seen = vec![0u32; pool.len()];
    let mut stack: Vec<u32> = Vec::new();
    for s in starts.chunk_by(|a, b| a.0 == b.0) {
        let p = s[0].0;
        let id = (p - 1) as usize;
        if dry[id] {
            continue;
        }
        let (low, top) = pool_level(s, pool, level, grid);
        let near = low..=top + ABOVE_M;
        let mut more = 0;
        stack.clear();
        for &(_, i) in s {
            seen[i as usize] = p;
            stack.push(i);
        }
        while let Some(i) = stack.pop() {
            more += 1;
            if half(&counts[id], more) {
                dry[id] = true;
                break;
            }
            for k in 0..8 {
                if let Some(j) = grid.neighbour(i, k) {
                    let ju = j as usize;
                    if seen[ju] != p && lava[ju] && pool[ju] != p && near.contains(&h[ju]) {
                        seen[ju] = p;
                        stack.push(j);
                    }
                }
            }
        }
    }
    dry
}

/// The lowest and the highest water level of a pool beside its `starts` (one level for a lake;
/// the smooth surface over a mask has more).
fn pool_level(starts: &[(u32, u32)], pool: &[u32], level: &[f32], grid: Grid) -> (f32, f32) {
    let (mut low, mut top) = (f32::INFINITY, f32::NEG_INFINITY);
    for &(p, i) in starts {
        for k in 0..8 {
            if let Some(j) = grid.neighbour(i, k)
                && pool[j as usize] == p
            {
                low = low.min(level[j as usize]);
                top = top.max(level[j as usize]);
            }
        }
    }
    (low, top)
}

/// The cells where running water ends: lava that is not in a lake that stays (`keep`), and in
/// each dry hollow the cells up to the middle height of its lava (all of its cells when its
/// lava stands above it), so that no water runs along the shore of the lava. `lake` is the lake
/// id per cell, `keep` and `dry` are indexed by lake id - 1.
pub fn sinks(h: &[f32], lava: &[bool], lake: &[u32], keep: &[bool], dry: &[bool]) -> Vec<bool> {
    let mut heights: Vec<Vec<f32>> = vec![Vec::new(); dry.len()];
    for (i, &l) in lake.iter().enumerate() {
        if l != 0 && lava[i] && dry[(l - 1) as usize] {
            heights[(l - 1) as usize].push(h[i]);
        }
    }
    let shore: Vec<f32> = heights
        .into_iter()
        .map(|mut v| {
            if v.is_empty() {
                return f32::INFINITY;
            }
            let mid = v.len() / 2;
            *v.select_nth_unstable_by(mid, f32::total_cmp).1
        })
        .collect();
    lake.iter()
        .enumerate()
        .map(|(i, &l)| {
            if l == 0 {
                return lava[i];
            }
            let id = (l - 1) as usize;
            (lava[i] && !keep[id]) || (dry[id] && h[i] <= shore[id])
        })
        .collect()
}

/// The 8-connected pools of the cells where `level` is above the ground `h` (NaN = no water):
/// the pool id per cell (0 = none) and the number of pools.
pub fn pools(h: &[f32], level: &[f32], grid: Grid) -> (Vec<u32>, usize) {
    let wet = |i: usize| level[i] > h[i];
    let mut pool = vec![0u32; h.len()];
    let mut n = 0u32;
    let mut stack: Vec<u32> = Vec::new();
    for i in 0..h.len() {
        if pool[i] != 0 || !wet(i) {
            continue;
        }
        n += 1;
        pool[i] = n;
        stack.push(i as u32);
        while let Some(c) = stack.pop() {
            for k in 0..8 {
                if let Some(j) = grid.neighbour(c, k)
                    && pool[j as usize] == 0
                    && wet(j as usize)
                {
                    pool[j as usize] = n;
                    stack.push(j);
                }
            }
        }
    }
    (pool, n as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of cells: ground, lava flags and the one pool below `level`.
    fn dry(h: &[f32], lava: &[u8], level: f32) -> bool {
        let grid = Grid {
            w: h.len() as u32,
            h: 1,
        };
        let lava: Vec<bool> = lava.iter().map(|v| *v == 1).collect();
        let levels = vec![level; h.len()];
        let (pool, n) = pools(h, &levels, grid);
        assert_eq!(n, 1, "one pool");
        dry_pools(h, &lava, (&pool, n), &levels, grid)[0]
    }

    #[test]
    fn a_hollow_with_lava_over_its_area_or_its_bottom_is_dry() {
        // low lava lake: 2 of 8 cells, but the whole bottom
        let bowl = [9.0, 8.0, 4.0, 2.0, 0.0, 0.0, 2.0, 4.0, 8.0, 9.0];
        assert!(dry(&bowl, &[0, 0, 0, 0, 1, 1, 0, 0, 0, 0], 8.5));
        // the same with one cell of lava, and with a lake that is not quite level
        assert!(dry(&bowl, &[0, 0, 0, 0, 1, 0, 0, 0, 0, 0], 8.5));
        let rough = [9.0, 8.0, 4.0, 2.0, 0.05, 0.0, 2.0, 4.0, 8.0, 9.0];
        assert!(dry(&rough, &[0, 0, 0, 0, 1, 0, 0, 0, 0, 0], 8.5));
        // the end of a flow lies on the floor, higher than the ground beside it
        let end = [9.0, 8.0, 4.0, 2.0, 1.0, 0.0, 2.0, 4.0, 8.0, 9.0];
        assert!(!dry(&end, &[0, 0, 1, 1, 1, 0, 0, 0, 0, 0], 8.5));
        // a tongue on the side
        assert!(!dry(&bowl, &[0, 1, 1, 0, 0, 0, 0, 0, 0, 0], 8.5));
        // no lava
        assert!(!dry(&bowl, &[0; 10], 8.5));
    }

    #[test]
    fn lava_just_above_the_water_belongs_to_the_hollow() {
        let ring = [20.0, 5.0, 10.0, 10.0, 10.0, 20.0];
        // the pool is one ring cell; the lava beside it stands 1 m above the level
        assert!(dry(&ring, &[0, 0, 1, 1, 1, 0], 9.0));
        // a flow front far above the water is not a part of the hollow
        let front = [20.0, 5.0, 5.0, 30.0, 31.0, 32.0];
        assert!(!dry(&front, &[0, 0, 0, 1, 1, 1], 9.0));
        // lava that dams the lake and runs down on the other side is not either
        let dam = [20.0, 5.0, 5.0, 9.0, 8.0, 7.0, 6.0, 5.5, 5.2, 5.1];
        let lava = [0, 0, 0, 1, 1, 1, 1, 1, 1, 1].map(|v| v == 1);
        let pool = [0, 1, 1, 0, 0, 0, 0, 0, 0, 0];
        let grid = Grid { w: 10, h: 1 };
        assert_eq!(
            dry_pools(&dam, &lava, (&pool, 1), &[9.0; 10], grid),
            [false]
        );
    }

    #[test]
    fn sinks_are_the_lava_and_the_low_ground_of_a_dry_hollow() {
        let h = [9.0, 3.0, 2.0, 2.0, 1.0, 9.0, 4.0, 4.0];
        let lava = [false, false, true, true, false, true, true, false];
        let lake = [0, 1, 1, 1, 1, 0, 2, 2];
        let s = sinks(&h, &lava, &lake, &[false, true], &[true, false]);
        assert_eq!(s, [false, false, true, true, true, true, false, false]);
    }
}
