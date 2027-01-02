//! ops::flow::lava_pools: which hollows stay dry because lava lies in them.
//!
//! Water Bodies and Lava Flow ask the same question, so the rules live here. `h` is the ground
//! with the lava on it; a cell is lava where the lava mask is at least [`LAVA_INSIDE`].
//!
//! [`dry_pools`] looks at each hollow with the water it would hold. The hollow stays dry when its
//! deepest point is lava, or when lava covers at least half of its area. Lava that collects in a
//! crater is level and covers the lowest ground, so the first test finds every lava lake, however
//! low it is and however soft the edge of its mask is. A flow that ends in a lake lies on the
//! ground: its thickness lifts it above the lowest ground beside it, and the lake stays. The second
//! test finds a full crater with a narrow ring around the lava. There the lava stands just above
//! the water, so touching lava from the water level up to [`ABOVE_M`] above it counts as a part of
//! the hollow. Lava below the water level that is not in the hollow lies on the other side of a
//! pass, and does not count: a flow that dams a lake and runs on downhill does not take its water.
//! A hollow on an island in a lava lake is dry, too ([`on_lava_island`]): the small crater in the
//! middle of a caldera. The lava around the island must be level, so a lake between two flows that
//! split and join on a slope stays.

use super::priority_flood::Grid;

/// Water Bodies makes no lake of a hollow that is less deep than this (m), at the start value of
/// its setting. Lava Flow uses the same limit.
pub const LAKE_MIN_DEPTH_M: f32 = 0.5;
/// The same for the area (km2).
pub const LAKE_MIN_AREA_KM2: f64 = 0.02;
/// A lava mask value at or above this is lava.
pub const LAVA_INSIDE: f32 = 0.5;
/// Lava at most this far above the deepest point of a hollow covers that point (m): the surface
/// of a lava lake is only level up to small steps.
pub const LEVEL_M: f32 = 0.1;
/// Lava that touches a hollow and stands at most this far above its level belongs to it (m).
pub const ABOVE_M: f32 = 5.0;
/// The share of the shore of a lava lake that is level, up to [`ABOVE_M`] from its middle height.
/// The end of a flow can stand higher.
const LEVEL_SHARE: f64 = 0.8;

/// When a hollow is dry.
#[derive(Clone, Copy, Debug)]
pub struct DryRule {
    /// Lava on at least this share of the hollow, as `(part, whole)`.
    pub lava: (u64, u64),
    /// Or the lowest lava is at most this far above the lowest ground without lava (m).
    pub bottom: f32,
    /// Or it is on an island in a lava lake: the share of the shore of that lake that is level.
    pub level: f64,
}

impl DryRule {
    /// The rule of Water Bodies.
    pub const WATER: DryRule = DryRule {
        lava: (1, 2),
        bottom: LEVEL_M,
        level: LEVEL_SHARE,
    };
}

/// Counts of one hollow.
#[derive(Clone, Copy)]
struct Count {
    cells: u64,
    lava: u64,
    /// The lowest height of the cells without lava and of the lava cells.
    bare_bottom: f32,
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
    dry_pools_by(DryRule::WATER, h, lava, (pool, n), level, grid)
}

/// [`dry_pools`] with other limits: higher ones find the pools that are dry in any case.
pub fn dry_pools_by(
    rule: DryRule,
    h: &[f32],
    lava: &[bool],
    (pool, n): (&[u32], usize),
    level: &[f32],
    grid: Grid,
) -> Vec<bool> {
    let mut dry = lava_share(rule, h, lava, (pool, n), level, grid);
    let island = on_lava_island(lava, pool, &dry, grid, |shore| {
        is_level(h, shore, rule.level)
    });
    for (d, i) in dry.iter_mut().zip(island) {
        *d |= i;
    }
    dry
}

/// The pools with lava at the deepest point or on enough of the area: the first two limits of
/// `rule`.
pub fn lava_share(
    rule: DryRule,
    h: &[f32],
    lava: &[bool],
    (pool, n): (&[u32], usize),
    level: &[f32],
    grid: Grid,
) -> Vec<bool> {
    let (part, whole) = rule.lava;
    let mut counts = vec![
        Count {
            cells: 0,
            lava: 0,
            bare_bottom: f32::INFINITY,
            lava_bottom: f32::INFINITY,
        };
        n
    ];
    for (i, &p) in pool.iter().enumerate() {
        if p != 0 {
            let c = &mut counts[(p - 1) as usize];
            c.cells += 1;
            if lava[i] {
                c.lava += 1;
                c.lava_bottom = c.lava_bottom.min(h[i]);
            } else {
                c.bare_bottom = c.bare_bottom.min(h[i]);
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
    let enough = |c: &Count, more: u64| whole * (c.lava + more) >= part * (c.cells + more);
    let mut dry: Vec<bool> = counts
        .iter()
        .map(|c| c.lava > 0 && (c.lava_bottom <= c.bare_bottom + rule.bottom || enough(c, 0)))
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
            if enough(&counts[id], more) {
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

/// True when at least `share` of these cells are at most [`ABOVE_M`] from their middle height.
pub fn is_level(h: &[f32], cells: &[u32], share: f64) -> bool {
    let mut z: Vec<f32> = cells.iter().map(|&i| h[i as usize]).collect();
    if z.is_empty() {
        return false;
    }
    let mid = z.len() / 2;
    let level = *z.select_nth_unstable_by(mid, f32::total_cmp).1;
    let flat = z.iter().filter(|v| (*v - level).abs() <= ABOVE_M);
    flat.count() as f64 >= share * z.len() as f64
}

/// The pools on ground that lava closes in on all sides, for the pools that are not `dry` yet.
/// `holds` gets the lava cells around such ground and says if the ground counts.
pub fn on_lava_island(
    lava: &[bool],
    pool: &[u32],
    dry: &[bool],
    grid: Grid,
    mut holds: impl FnMut(&[u32]) -> bool,
) -> Vec<bool> {
    let n = lava.len();
    let mut island = vec![false; dry.len()];
    if !dry.contains(&false) {
        return island;
    }
    // the ground that is joined to the edge of the world is no island
    let mut seen = vec![false; n];
    let mut stack: Vec<u32> = Vec::new();
    let (w, rows) = (grid.w, grid.h);
    for i in 0..n as u32 {
        let (x, y) = grid.xy(i);
        let edge = x == 0 || y == 0 || x + 1 == w || y + 1 == rows;
        if edge && !lava[i as usize] {
            seen[i as usize] = true;
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        for j in (0..8).filter_map(|k| grid.neighbour(i, k)) {
            if !lava[j as usize] && !seen[j as usize] {
                seen[j as usize] = true;
                stack.push(j);
            }
        }
    }
    let mut shore: Vec<u32> = Vec::new();
    let mut found: Vec<usize> = Vec::new();
    for s in 0..n {
        let open = |i: usize| pool[i] != 0 && !dry[(pool[i] - 1) as usize];
        if seen[s] || lava[s] || !open(s) {
            continue;
        }
        shore.clear();
        found.clear();
        seen[s] = true;
        stack.push(s as u32);
        while let Some(i) = stack.pop() {
            if open(i as usize) {
                found.push((pool[i as usize] - 1) as usize);
            }
            for j in (0..8).filter_map(|k| grid.neighbour(i, k)) {
                if lava[j as usize] {
                    shore.push(j);
                } else if !seen[j as usize] {
                    seen[j as usize] = true;
                    stack.push(j);
                }
            }
        }
        if holds(&shore) {
            for &id in &found {
                island[id] = true;
            }
        }
    }
    island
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
    fn another_rule_finds_the_pools_that_are_dry_in_any_case() {
        let h = [9.0, 0.0, 0.0, 0.0, 1.0, 1.0, 9.0];
        let lava = [0, 1, 1, 1, 0, 0, 0].map(|v| v == 1);
        let (pool, grid) = ([0, 1, 1, 1, 1, 1, 0], Grid { w: 7, h: 1 });
        let run = |part: u64, bottom: f32| {
            let rule = DryRule {
                lava: (part, 10),
                bottom,
                level: 0.9,
            };
            dry_pools_by(rule, &h, &lava, (&pool, 1), &[8.0; 7], grid)[0]
        };
        // lava on 6 of 10, and 1 m below the lowest ground without lava
        assert!(run(6, -2.0) && !run(7, -2.0) && run(7, -1.0));
        assert!(dry_pools(&h, &lava, (&pool, 1), &[8.0; 7], grid)[0]);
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

    /// A cone with a small crater stands in a ring of lava; `lava_at` is the height of the lava.
    #[test]
    fn a_crater_on_an_island_in_a_lava_lake_is_dry() {
        let n = 31usize;
        let grid = Grid { w: 31, h: 31 };
        let run = |gap: bool, lava_at: fn(usize) -> f32| {
            let mut h = vec![0.0f32; n * n];
            let mut lava = vec![false; n * n];
            for i in 0..n * n {
                let (x, y) = ((i % n) as f32 - 15.0, (i / n) as f32 - 15.0);
                let d = (x * x + y * y).sqrt();
                // crater floor 50 m, its rim 80 m, the lava from 8 to 12 cells
                h[i] = if d < 4.0 {
                    50.0 + 7.5 * d
                } else {
                    110.0 - 7.5 * d
                };
                if (8.0..12.0).contains(&d) && !(gap && x > 0.0 && y.abs() < 2.0) {
                    lava[i] = true;
                    h[i] = lava_at(i % n);
                }
            }
            let level: Vec<f32> = (0..n * n)
                .map(|i| {
                    let (x, y) = ((i % n) as f32 - 15.0, (i / n) as f32 - 15.0);
                    if x * x + y * y < 16.0 { 78.0 } else { f32::NAN }
                })
                .collect();
            let (pool, count) = pools(&h, &level, grid);
            assert_eq!(count, 1);
            dry_pools(&h, &lava, (&pool, count), &level, grid)[0]
        };
        assert!(run(false, |_| 40.0));
        // the end of a flow lies on a part of the shore
        assert!(run(false, |x| if x > 25 { 60.0 } else { 40.0 }));
        // the ground goes on through the lava, or the lava is a flow on a slope
        assert!(!run(true, |_| 40.0));
        assert!(!run(false, |x| 40.0 + 4.0 * x as f32));
    }
}
