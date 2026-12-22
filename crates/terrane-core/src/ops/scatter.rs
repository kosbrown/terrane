//! Hash-grid priority Poisson scatter (plan 3.x scatter rule; owner E3).
//!
//! Points with a minimum distance `r` that do not depend on the tile split or the thread count.
//!
//! # Algorithm
//!
//! 1. **Candidates.** The world is cut into square cells of side `r` (fixed point, Q32.32 metres).
//!    Cell `(cx, cy)` holds `per_cell` candidates; candidate `s` has the hash
//!    `h = hash(seed, salt, cx, cy, s)`, the position `cell corner + r * (u_x, u_y)` with
//!    `u_x = fmix(h ^ SALT_X) / 2^32`, `u_y = fmix(h ^ SALT_Y) / 2^32` (integer products), and the
//!    priority `(h, cy, cx, s)` (a total order). A candidate exists only if
//!    `to_unit(fmix(h ^ SALT_KEEP)) < keep(position)` (the density, from a mask; 1 keeps all).
//! 2. **Passes.** Every candidate starts undecided. A pass (a) accepts every undecided candidate
//!    whose priority is above the priority of every undecided candidate closer than `r`, then
//!    (b) rejects every undecided candidate closer than `r` to an accepted one. Each pass reads
//!    the states of the previous step only, so the order of work does not matter.
//! 3. After [`PASSES`] = 3 passes every still-undecided candidate is dropped.
//!
//! Distances are compared exactly as integers (`dx^2 + dy^2 < r^2` in i128 of Q32.32 values), so
//! no two accepted points are closer than `r`.
//!
//! # Halo
//!
//! Step (a) of pass p reads states up to `r` away, step (b) another `r`. The final state of a
//! candidate after three passes depends on candidates up to `5 r` away (accept 1: r, reject 1:
//! 2r, accept 2: 3r, reject 2: 4r, accept 3: 5r). [`HALO_FACTOR`] is therefore 5: a tile computes
//! the candidates of its region grown by `5 r` (plus one cell) and keeps the accepted points
//! inside its own region, which gives the same points as the whole region. A node that reads its
//! density from an input field declares a halo of [`ScatterCfg::halo_m`] on that input.

use crate::error::NodeError;
use crate::noise::value::{Grid, WPos, q32_from_double_bits};
use crate::ops::{hash, par};
use crate::points::{Point, PointSet};
use crate::region::Region;

/// Number of passes; undecided candidates after the last pass are dropped.
pub const PASSES: u32 = 3;
/// The halo of a scatter in multiples of `r` (see the module docs: 5, not the plan's 4).
pub const HALO_FACTOR: i64 = 5;
/// The most candidates per cell.
pub const MAX_PER_CELL: u32 = 16;
/// The most cells a scatter may visit (window including the halo).
pub const MAX_CELLS: u64 = 1 << 26;

/// Salt of the x coordinate of a candidate.
pub const SALT_X: u32 = 0x2F0B_3A49;
/// Salt of the y coordinate of a candidate.
pub const SALT_Y: u32 = 0x7A6D_76E9;
/// Salt of the keep test.
pub const SALT_KEEP: u32 = 0x4CF5_AD43;
/// Salt of the yaw of a point.
pub const SALT_YAW: u32 = 0x1656_67B1;

/// Settings of a scatter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScatterCfg {
    pub seed: u64,
    pub salt: u32,
    /// Minimum distance in metres, Q32.32.
    pub radius_q: i64,
    /// Candidates per cell, 1..=[`MAX_PER_CELL`]. More candidates give a denser result.
    pub per_cell: u32,
}

impl ScatterCfg {
    /// Settings from a radius in metres (positive, finite, below 2^20 m).
    pub fn new(seed: u64, salt: u32, radius_m: f64, per_cell: u32) -> Result<Self, NodeError> {
        let radius_q = q32_from_double_bits(radius_m.to_bits())
            .filter(|&q| q < 1 << 52)
            .ok_or_else(|| {
                NodeError::bad_param("radius", "must be positive, finite and below 2^20 m")
            })?;
        if !(1..=MAX_PER_CELL).contains(&per_cell) {
            return Err(NodeError::bad_param("candidates", "must lie in 1..16"));
        }
        Ok(Self {
            seed,
            salt,
            radius_q: radius_q as i64,
            per_cell,
        })
    }

    /// The radius in metres.
    pub fn radius_m(&self) -> f64 {
        self.radius_q as f64 / 4_294_967_296.0
    }

    /// The halo a tile needs, in metres (`HALO_FACTOR * r`).
    pub fn halo_m(&self) -> f64 {
        HALO_FACTOR as f64 * self.radius_m()
    }
}

/// An accepted point.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScatterPoint {
    /// Position, Q32.32 metres.
    pub pos: WPos,
    /// The candidate's hash (a stable id).
    pub id: u32,
    /// The cell and slot of the candidate.
    pub cell: [i64; 2],
    pub slot: u32,
}

impl ScatterPoint {
    /// The position in metres.
    pub fn pos_m(&self) -> [f64; 2] {
        [
            self.pos.x as f64 / 4_294_967_296.0,
            self.pos.y as f64 / 4_294_967_296.0,
        ]
    }

    /// A yaw in radians in `[0, 2 pi)` from the id.
    pub fn yaw(&self) -> f32 {
        hash::to_unit(hash::fmix(self.id ^ SALT_YAW)) * core::f32::consts::TAU
    }
}

#[derive(Clone, Copy, Debug)]
struct Cand {
    x: i64,
    y: i64,
    h: u32,
    cx: i64,
    cy: i64,
    slot: u32,
}

impl Cand {
    /// Priority order: hash, then cell row, cell column, slot.
    fn key(&self) -> (u32, i64, i64, u32) {
        (self.h, self.cy, self.cx, self.slot)
    }
}

/// Candidates per parallel work item of a pass. A pass reads only the states of the previous
/// pass, so any value gives equal results.
const PASS_CHUNK: usize = 4096;

const UNDECIDED: u8 = 0;
const ACCEPTED: u8 = 1;
const REJECTED: u8 = 2;

/// `floor(a / b)` for `b > 0`.
fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

/// The candidates of one cell (step 1).
fn cell_candidates(
    cfg: &ScatterCfg,
    cx: i64,
    cy: i64,
    keep: &(impl Fn(WPos) -> f32 + Sync),
    out: &mut Vec<Cand>,
) {
    let r = cfg.radius_q as i128;
    for s in 0..cfg.per_cell {
        let h = hash::hash(cfg.seed, cfg.salt, cx, cy, s);
        let ux = hash::fmix(h ^ SALT_X) as i128;
        let uy = hash::fmix(h ^ SALT_Y) as i128;
        let x = (cx as i128 * r + ((ux * r) >> 32)) as i64;
        let y = (cy as i128 * r + ((uy * r) >> 32)) as i64;
        let p = keep(WPos::new(x, y));
        let p = if p.is_finite() { p } else { 0.0 };
        if hash::to_unit(hash::fmix(h ^ SALT_KEEP)) < p {
            out.push(Cand {
                x,
                y,
                h,
                cx,
                cy,
                slot: s,
            });
        }
    }
}

/// Scatters points over `region` with the density `keep(position)` in `[0, 1]` (read at
/// candidate positions up to [`ScatterCfg::halo_m`] outside the region). Returns the accepted
/// points inside the region (`[min, max)` per axis), ordered by cell row, cell column and slot.
pub fn scatter(
    cfg: &ScatterCfg,
    region: &Region,
    keep: impl Fn(WPos) -> f32 + Sync,
) -> Result<Vec<ScatterPoint>, NodeError> {
    let g = Grid::from_region(region)?;
    scatter_grid(cfg, &g, keep)
}

/// [`scatter`] on a fixed-point grid.
pub fn scatter_grid(
    cfg: &ScatterCfg,
    g: &Grid,
    keep: impl Fn(WPos) -> f32 + Sync,
) -> Result<Vec<ScatterPoint>, NodeError> {
    scatter_impl(cfg, g, keep, HALO_FACTOR)
}

/// The scatter with a given halo factor (tests show that a smaller halo breaks tile equality).
fn scatter_impl(
    cfg: &ScatterCfg,
    g: &Grid,
    keep: impl Fn(WPos) -> f32 + Sync,
    halo_factor: i64,
) -> Result<Vec<ScatterPoint>, NodeError> {
    if cfg.radius_q <= 0 || !(1..=MAX_PER_CELL).contains(&cfg.per_cell) {
        return Err(NodeError::bad_param(
            "radius",
            "scatter settings out of range",
        ));
    }
    let r = cfg.radius_q;
    let lo = g.min_corner();
    let hi = g.max_corner();
    if g.w == 0 || g.h == 0 {
        return Ok(Vec::new());
    }
    let halo = (halo_factor as i128 * r as i128).min(i64::MAX as i128 / 4) as i64;
    let cx0 = floor_div(lo.x.saturating_sub(halo), r);
    let cy0 = floor_div(lo.y.saturating_sub(halo), r);
    let cx1 = floor_div(hi.x.saturating_add(halo), r);
    let cy1 = floor_div(hi.y.saturating_add(halo), r);
    let nx = (cx1 - cx0 + 1) as u64;
    let ny = (cy1 - cy0 + 1) as u64;
    if nx.saturating_mul(ny) > MAX_CELLS {
        return Err(NodeError::bad_param(
            "radius",
            format!("too small for the region: {nx} x {ny} cells (limit {MAX_CELLS})"),
        ));
    }
    let (nx, ny) = (nx as usize, ny as usize);

    // Step 1: candidates, cell rows in parallel, concatenated in row order.
    let rows: Vec<Vec<Cand>> = par::map_chunks(ny, 1, |rr| {
        let mut v = Vec::new();
        for row in rr {
            let cy = cy0 + row as i64;
            for col in 0..nx {
                cell_candidates(cfg, cx0 + col as i64, cy, &keep, &mut v);
            }
        }
        v
    });
    let mut cands: Vec<Cand> = Vec::new();
    for r in rows {
        cands.extend(r);
    }
    // Cell index -> range of candidates (CSR).
    let mut start = vec![0u32; nx * ny + 1];
    for c in &cands {
        let idx = (c.cy - cy0) as usize * nx + (c.cx - cx0) as usize;
        start[idx + 1] += 1;
    }
    for i in 0..nx * ny {
        start[i + 1] += start[i];
    }
    let n = cands.len();
    let r2 = r as i128 * r as i128;
    let close = |a: &Cand, b: &Cand| {
        let dx = (a.x - b.x) as i128;
        let dy = (a.y - b.y) as i128;
        dx * dx + dy * dy < r2
    };
    // Calls `f` for every other candidate in the 3 x 3 cells around candidate `i`.
    let neighbours = |i: usize, f: &mut dyn FnMut(usize) -> bool| {
        let c = &cands[i];
        let col = c.cx - cx0;
        let row = c.cy - cy0;
        for dy in -1i64..=1 {
            let yy = row + dy;
            if yy < 0 || yy >= ny as i64 {
                continue;
            }
            for dx in -1i64..=1 {
                let xx = col + dx;
                if xx < 0 || xx >= nx as i64 {
                    continue;
                }
                let cell = yy as usize * nx + xx as usize;
                let (s0, s1) = (start[cell] as usize, start[cell + 1] as usize);
                for (j, cj) in cands[s0..s1].iter().enumerate() {
                    let j = s0 + j;
                    if j != i && close(c, cj) && !f(j) {
                        return;
                    }
                }
            }
        }
    };

    let mut state = vec![UNDECIDED; n];
    for _ in 0..PASSES {
        // (a) accept local maxima among undecided candidates.
        let parts = par::map_chunks(n, PASS_CHUNK, |range| {
            range
                .map(|i| {
                    if state[i] != UNDECIDED {
                        return state[i];
                    }
                    let k = cands[i].key();
                    let mut best = true;
                    neighbours(i, &mut |j| {
                        if state[j] == UNDECIDED && cands[j].key() > k {
                            best = false;
                        }
                        best
                    });
                    if best { ACCEPTED } else { UNDECIDED }
                })
                .collect::<Vec<u8>>()
        });
        state = parts.concat();
        // (b) reject undecided candidates next to accepted ones.
        let parts = par::map_chunks(n, PASS_CHUNK, |range| {
            range
                .map(|i| {
                    if state[i] != UNDECIDED {
                        return state[i];
                    }
                    let mut hit = false;
                    neighbours(i, &mut |j| {
                        hit = state[j] == ACCEPTED;
                        !hit
                    });
                    if hit { REJECTED } else { UNDECIDED }
                })
                .collect::<Vec<u8>>()
        });
        state = parts.concat();
    }

    Ok(cands
        .iter()
        .zip(&state)
        .filter(|(c, s)| **s == ACCEPTED && c.x >= lo.x && c.x < hi.x && c.y >= lo.y && c.y < hi.y)
        .map(|(c, _)| ScatterPoint {
            pos: WPos::new(c.x, c.y),
            id: c.h,
            cell: [c.cx, c.cy],
            slot: c.slot,
        })
        .collect())
}

/// The points as a [`PointSet`]: position in metres, z 0, scale 1, yaw from the id, class 0,
/// white.
pub fn to_point_set(points: &[ScatterPoint]) -> PointSet {
    let mut ps = PointSet::default();
    for p in points {
        let mut q = Point::at(p.pos_m());
        q.yaw = p.yaw();
        ps.push(q);
    }
    ps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::threads::EvalPool;

    fn sorted(mut v: Vec<ScatterPoint>) -> Vec<ScatterPoint> {
        v.sort_by_key(|p| (p.cell[1], p.cell[0], p.slot));
        v
    }

    fn min_dist_ok(pts: &[ScatterPoint], r: i64) -> bool {
        let r2 = r as i128 * r as i128;
        for (i, a) in pts.iter().enumerate() {
            for b in &pts[i + 1..] {
                let dx = (a.pos.x - b.pos.x) as i128;
                let dy = (a.pos.y - b.pos.y) as i128;
                if dx * dx + dy * dy < r2 {
                    return false;
                }
            }
        }
        true
    }

    #[test]
    fn settings_are_checked() {
        assert!(ScatterCfg::new(1, 1, 0.0, 4).is_err());
        assert!(ScatterCfg::new(1, 1, f64::NAN, 4).is_err());
        assert!(ScatterCfg::new(1, 1, 2e6, 4).is_err());
        assert!(ScatterCfg::new(1, 1, 1.0, 0).is_err());
        assert!(ScatterCfg::new(1, 1, 1.0, 17).is_err());
        let c = ScatterCfg::new(1, 1, 2.5, 4).expect("cfg");
        assert_eq!(c.radius_q, 5 << 31);
        assert_eq!(c.radius_m(), 2.5);
        assert_eq!(c.halo_m(), 12.5);
        let tiny = ScatterCfg::new(1, 1, 0.001, 4).expect("cfg");
        assert!(scatter(&tiny, &Region::on_grid(1.0, 0, 0, 4096, 4096), |_| 1.0).is_err());
        assert!(
            scatter(&c, &Region::on_grid(1.0, 0, 0, 0, 10), |_| 1.0)
                .expect("empty")
                .is_empty()
        );
    }

    #[test]
    fn dense_scatter_keeps_the_distance_and_is_dense() {
        let c = ScatterCfg::new(77, 3, 3.0, 4).expect("cfg");
        let r = Region::on_grid(1.0, -40, 25, 150, 120);
        let pts = scatter(&c, &r, |_| 1.0).expect("scatter");
        assert!(min_dist_ok(&pts, c.radius_q));
        // Random sequential packing of discs of diameter r reaches about 0.7 points per r^2;
        // three passes should reach most of it.
        let density = pts.len() as f64 * 9.0 / (150.0 * 120.0);
        assert!(density > 0.5, "density {density} per r^2");
        let grid = Grid::from_region(&r).expect("grid");
        for p in &pts {
            assert!(p.pos.x >= grid.min_corner().x && p.pos.x < grid.max_corner().x);
            assert!(p.pos.y >= grid.min_corner().y && p.pos.y < grid.max_corner().y);
        }
    }

    #[test]
    fn identical_for_tile_splits_and_threads() {
        let c = ScatterCfg::new(5, 9, 2.0, 6).expect("cfg");
        let (ix0, iy0, w, h) = (-37i64, 11i64, 96u32, 90u32);
        let keep = |p: WPos| if (p.x >> 34) & 1 == 0 { 1.0 } else { 0.6 };
        let whole = scatter(&c, &Region::on_grid(0.5, ix0, iy0, w, h), keep).expect("whole");
        assert!(!whole.is_empty());
        assert!(min_dist_ok(&whole, c.radius_q));
        for n in [1u32, 2, 3] {
            let mut all = Vec::new();
            for ty in 0..n {
                for tx in 0..n {
                    let x0 = w * tx / n;
                    let x1 = w * (tx + 1) / n;
                    let y0 = h * ty / n;
                    let y1 = h * (ty + 1) / n;
                    let tr =
                        Region::on_grid(0.5, ix0 + x0 as i64, iy0 + y0 as i64, x1 - x0, y1 - y0);
                    all.extend(scatter(&c, &tr, keep).expect("tile"));
                }
            }
            assert_eq!(sorted(all), whole, "{n} x {n} tiles");
        }
        for t in [1u32, 4] {
            let p = EvalPool::new("e3-scatter", t, 0).expect("pool");
            let got = p.install(|| scatter(&c, &Region::on_grid(0.5, ix0, iy0, w, h), keep));
            assert_eq!(got.expect("scatter"), whole, "{t} threads");
        }
    }

    /// Points of a 3 x 3 split with halo factor `hf`, compared with the whole, over many seeds.
    /// Returns the number of seeds where the split differs.
    fn split_mismatches(hf: i64) -> usize {
        let mut bad = 0;
        for seed in 0..40u64 {
            let c = ScatterCfg::new(seed, 1, 1.0, 8).expect("cfg");
            let whole_g = Grid::new(-50, -50, 60, 60, 1 << 31).expect("grid");
            let whole = scatter_impl(&c, &whole_g, |_| 1.0, hf).expect("whole");
            let mut all = Vec::new();
            for ty in 0..3i64 {
                for tx in 0..3i64 {
                    let g = Grid::new(-50 + 20 * tx, -50 + 20 * ty, 20, 20, 1 << 31).expect("g");
                    all.extend(scatter_impl(&c, &g, |_| 1.0, hf).expect("tile"));
                }
            }
            if sorted(all) != whole {
                bad += 1;
            }
        }
        bad
    }

    #[test]
    fn the_halo_is_needed_and_enough() {
        assert_eq!(split_mismatches(HALO_FACTOR), 0);
        assert!(
            split_mismatches(0) > 0,
            "the split test must be able to fail"
        );
    }

    #[test]
    fn density_zero_gives_nothing_and_half_gives_fewer() {
        let c = ScatterCfg::new(1, 2, 4.0, 4).expect("cfg");
        let r = Region::on_grid(1.0, 0, 0, 128, 128);
        assert!(scatter(&c, &r, |_| 0.0).expect("s").is_empty());
        assert!(scatter(&c, &r, |_| f32::NAN).expect("s").is_empty());
        let full = scatter(&c, &r, |_| 1.0).expect("s").len();
        let sparse = ScatterCfg::new(1, 2, 4.0, 1).expect("cfg");
        let few = scatter(&sparse, &r, |_| 0.2).expect("s").len();
        assert!(few * 2 < full, "{few} vs {full}");
    }

    #[test]
    fn point_set_and_helpers() {
        let c = ScatterCfg::new(3, 3, 1.5, 2).expect("cfg");
        let pts = scatter(&c, &Region::on_grid(0.25, 0, 0, 40, 40), |_| 1.0).expect("s");
        let ps = to_point_set(&pts);
        assert_eq!(ps.len(), pts.len());
        assert!(ps.is_consistent());
        let p0 = ps.get(0).expect("point");
        assert_eq!(p0.pos, pts[0].pos_m());
        assert!((0.0..core::f32::consts::TAU).contains(&p0.yaw));
        assert_eq!(floor_div(-1, 4), -1);
        assert_eq!(floor_div(4, 4), 1);
    }

    #[test]
    fn far_corner_of_a_256k_grid() {
        let c = ScatterCfg::new(9, 9, 0.5, 4).expect("cfg");
        let r = Region::on_grid(0.0625, 262_144 - 256, 262_144 - 256, 256, 256);
        let pts = scatter(&c, &r, |_| 1.0).expect("s");
        assert!(pts.len() > 100);
        assert!(min_dist_ok(&pts, c.radius_q));
    }
}
