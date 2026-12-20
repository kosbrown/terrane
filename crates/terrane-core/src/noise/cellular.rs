//! Cellular (Worley) noise in 2D: distances to the nearest and second-nearest feature point
//! (F1, F2), with derivatives and the id of the nearest cell.
//!
//! Owner: E3. Coordinates: [`super::value`].
//!
//! Every lattice cell holds one feature point at `0.5 + jitter * (u - 0.5)` per axis, with `u` from
//! the cell's hash (x from the top 24 bits of `h`, y from the top 24 bits of `fmix(h ^ SALT_Y)`).
//! The search covers the 5 x 5 cells around the query cell, which is exact for F1 and F2 at any
//! jitter in `[0, 1]`: F2 is at most about 1.6 lattice units, and every cell three or more steps
//! away is at least 2 units away. Distances are Euclidean, in lattice units. Ties keep the first
//! cell in the scan order (south to north, west to east), so results are deterministic.
//!
//! **Exact edge** ([`edge_distance2`], HR12): the true distance from the query to the nearest
//! edge of the Voronoi diagram of the feature points (F2 - F1 only approximates it). The query
//! lies in the cell of its nearest point `m`; that cell is the intersection of the half-planes
//! closer to `m` than to each other point `r`, so the distance to its border is the least
//! distance to the bisectors, `(|r|^2 - |m|^2) / (2 |r - m|)` with `m`, `r` relative to the query
//! (a second pass over the neighbours after the nearest point is known; the idea of Inigo
//! Quilez's article on Voronoi edge distances, no code taken). A point `r` at distance `R` from
//! the query has a bisector at least `(R - F1) / 2` away, and points of cells three or more steps
//! from the query cell are at least 2 units away, so the 5 x 5 window is enough while
//! `2 e + F1 < 2`; otherwise further rings of cells are searched until that bound holds. The
//! result is the distance to the union of all edges: 0 on an edge and 1-Lipschitz.

use super::value::{Freq, KeyHash, LPos2, NoiseKey, WPos, lattice2};
use crate::ops::hash;

/// Salt of the y coordinate of a feature point.
pub const SALT_Y: u32 = 0x68E3_1DA4;

/// A cellular sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CellSample {
    /// Distance to the nearest feature point (lattice units).
    pub f1: f32,
    /// Distance to the second-nearest feature point.
    pub f2: f32,
    /// Derivative of `f1` per lattice unit (unit vector away from the point; 0 on the point).
    pub d1: [f32; 2],
    /// Derivative of `f2` per lattice unit.
    pub d2: [f32; 2],
    /// Hash of the nearest cell (stable id of the region it belongs to).
    pub id: u32,
    /// Lattice cell of the nearest feature point.
    pub cell: [i64; 2],
}

impl CellSample {
    /// The id as a value in `[0, 1)`.
    pub fn id_unit(&self) -> f32 {
        hash::to_unit(self.id)
    }
}

/// The feature point of cell `(cx, cy)` inside the cell, and the cell's hash.
pub fn feature_point(key: NoiseKey, cx: i64, cy: i64, jitter: f32) -> ([f32; 2], u32) {
    let h = key.hash2(cx, cy);
    (point_of_hash(h, clamp_jitter(jitter)), h)
}

/// The jitter as used: clamped to `[0, 1]`, 1 when not finite.
#[inline]
fn clamp_jitter(jitter: f32) -> f32 {
    if jitter.is_finite() {
        jitter.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// The feature point of a cell with hash `h` at the clamped jitter `j`.
#[inline]
fn point_of_hash(h: u32, j: f32) -> [f32; 2] {
    let ux = hash::to_unit(h);
    let uy = hash::to_unit(hash::fmix(h ^ SALT_Y));
    [0.5 + j * (ux - 0.5), 0.5 + j * (uy - 0.5)]
}

/// The feature points and hashes of the 5 x 5 cells around a query cell, `[row][column]`, rows
/// from `cy - 2` (south) to `cy + 2`, columns from `cx - 2` (west) to `cx + 2`.
type Window = [[([f32; 2], u32); 5]; 5];

/// The 5 x 5 window of cell `(cx, cy)` for one key and clamped jitter.
#[inline]
fn fill_window(kh: &KeyHash, j: f32, cx: i64, cy: i64, win: &mut Window) {
    let cols = [-2i64, -1, 0, 1, 2].map(|i| kh.col(cx.wrapping_add(i)));
    for (r, dy) in win.iter_mut().zip(-2i64..=2) {
        let row = KeyHash::row(cy.wrapping_add(dy));
        for (e, &c) in r.iter_mut().zip(&cols) {
            let h = kh.at(c, row);
            *e = (point_of_hash(h, j), h);
        }
    }
}

/// The search of [`cellular2`] over a filled window.
#[inline]
fn search(win: &Window, p: &LPos2) -> CellSample {
    let [cx, cy] = p.cell;
    let [tx, ty] = p.t();
    let mut best = (f32::INFINITY, [0.0f32; 2], 0u32, [cx, cy]);
    let mut second = (f32::INFINITY, [0.0f32; 2]);
    for (row, j) in win.iter().zip(-2i64..=2) {
        for (&(fp, h), i) in row.iter().zip(-2i64..=2) {
            let dv = [i as f32 + fp[0] - tx, j as f32 + fp[1] - ty];
            let d2 = dv[0] * dv[0] + dv[1] * dv[1];
            if d2 < best.0 {
                second = (best.0, best.1);
                best = (d2, dv, h, [cx.wrapping_add(i), cy.wrapping_add(j)]);
            } else if d2 < second.0 {
                second = (d2, dv);
            }
        }
    }
    let grad = |d2: f32, dv: [f32; 2]| {
        let d = d2.sqrt();
        if d > 0.0 {
            (d, [-dv[0] / d, -dv[1] / d])
        } else {
            (0.0, [0.0, 0.0])
        }
    };
    let (f1, d1) = grad(best.0, best.1);
    let (f2, d2) = grad(second.0, second.1);
    CellSample {
        f1,
        f2,
        d1,
        d2,
        id: best.2,
        cell: best.3,
    }
}

/// Cellular noise at `p` with feature points jittered by `jitter` in `[0, 1]` (1 = fully random).
pub fn cellular2(key: NoiseKey, p: &LPos2, jitter: f32) -> CellSample {
    let mut win: Window = [[([0.0; 2], 0); 5]; 5];
    fill_window(
        &KeyHash::new(key),
        clamp_jitter(jitter),
        p.cell[0],
        p.cell[1],
        &mut win,
    );
    search(&win, p)
}

/// [`cellular2`] for many positions at once: `out[i] = cellular2(key, &lattice2(ps[i], freq),
/// jitter)`, the same bits, but the 25 feature points are reused while the positions stay in one
/// lattice cell, and a step of one cell to the east computes only the new column. Positions in
/// row order (pixels of a row) are the fast case. `out` is filled up to the shorter length.
pub fn cellular2_many(key: NoiseKey, freq: Freq, jitter: f32, ps: &[WPos], out: &mut [CellSample]) {
    let kh = KeyHash::new(key);
    let j = clamp_jitter(jitter);
    let mut win: Window = [[([0.0; 2], 0); 5]; 5];
    let mut cur: Option<[i64; 2]> = None;
    for (w, o) in ps.iter().zip(out.iter_mut()) {
        let p = lattice2(*w, freq);
        advance_window(&kh, j, &mut cur, p.cell, &mut win);
        *o = search(&win, &p);
    }
}

/// Moves the window from the cell `cur` to `cell`: nothing when it is the same cell, one new
/// column for a step of one cell to the east, a full refill otherwise.
#[inline]
fn advance_window(
    kh: &KeyHash,
    j: f32,
    cur: &mut Option<[i64; 2]>,
    cell: [i64; 2],
    win: &mut Window,
) {
    let [cx, cy] = cell;
    match *cur {
        Some([px, py]) if px == cx && py == cy => {}
        Some([px, py]) if py == cy && cx == px.wrapping_add(1) => {
            let col = kh.col(cx.wrapping_add(2));
            for (r, dy) in win.iter_mut().zip(-2i64..=2) {
                r.copy_within(1.., 0);
                let h = kh.at(col, KeyHash::row(cy.wrapping_add(dy)));
                r[4] = (point_of_hash(h, j), h);
            }
        }
        _ => fill_window(kh, j, cx, cy, win),
    }
    *cur = Some(cell);
}

/// The distance (lattice units) from `p` to the nearest edge of the Voronoi diagram of the
/// feature points with `jitter` in `[0, 1]` (exact; module docs). 0 on an edge, 1-Lipschitz.
pub fn edge_distance2(key: NoiseKey, p: &LPos2, jitter: f32) -> f32 {
    let kh = KeyHash::new(key);
    let j = clamp_jitter(jitter);
    let mut win: Window = [[([0.0; 2], 0); 5]; 5];
    fill_window(&kh, j, p.cell[0], p.cell[1], &mut win);
    exact_edge(&kh, j, &win, p)
}

/// [`edge_distance2`] for many positions: `out[i] = edge_distance2(key, &lattice2(ps[i], freq),
/// jitter)`, the same bits, with the window reused as in [`cellular2_many`]. `out` is filled up
/// to the shorter length.
pub fn edge_distance2_many(key: NoiseKey, freq: Freq, jitter: f32, ps: &[WPos], out: &mut [f32]) {
    let kh = KeyHash::new(key);
    let j = clamp_jitter(jitter);
    let mut win: Window = [[([0.0; 2], 0); 5]; 5];
    let mut cur: Option<[i64; 2]> = None;
    for (w, o) in ps.iter().zip(out.iter_mut()) {
        let p = lattice2(*w, freq);
        advance_window(&kh, j, &mut cur, p.cell, &mut win);
        *o = exact_edge(&kh, j, &win, &p);
    }
}

/// Lower bound of the distance from a query to the points of cells `k` steps (Chebyshev) from
/// its cell: `k - 1` lattice units (points and query each lie inside their unit cells).
#[inline]
fn ring_lower_bound(k: i64) -> f32 {
    (k - 1) as f32
}

/// Most rings of cells searched by [`exact_edge`] (a guard; the bound holds by ring 3 in practice:
/// the edge distance stays below about 1 and F1 below sqrt 2).
const MAX_EDGE_RING: i64 = 8;

/// Distance to the bisector of the nearest point `m` and another point `r` (both relative to the
/// query); infinite when the points coincide.
#[inline]
fn bisector_distance(m: [f32; 2], m2: f32, r: [f32; 2]) -> f32 {
    let r2 = r[0] * r[0] + r[1] * r[1];
    let gap = [r[0] - m[0], r[1] - m[1]];
    let len = (gap[0] * gap[0] + gap[1] * gap[1]).sqrt();
    if len > 0.0 {
        (r2 - m2) / (2.0 * len)
    } else {
        f32::INFINITY
    }
}

/// The exact edge distance at `p` from its filled 5 x 5 window (module docs).
fn exact_edge(kh: &KeyHash, j: f32, win: &Window, p: &LPos2) -> f32 {
    let [tx, ty] = p.t();
    let rel = |i: i64, jj: i64, fp: [f32; 2]| [i as f32 + fp[0] - tx, jj as f32 + fp[1] - ty];
    // Pass 1: the nearest point, with the scan order and tie rule of `search`.
    let mut nearest = (f32::INFINITY, [0.0f32; 2], (0i64, 0i64));
    for (row, jj) in win.iter().zip(-2i64..=2) {
        for (&(fp, _), i) in row.iter().zip(-2i64..=2) {
            let dv = rel(i, jj, fp);
            let d2 = dv[0] * dv[0] + dv[1] * dv[1];
            if d2 < nearest.0 {
                nearest = (d2, dv, (i, jj));
            }
        }
    }
    let (m2, m, m_at) = nearest;
    // Pass 2: the least bisector distance over the other points of the window.
    let mut edge = f32::INFINITY;
    for (row, jj) in win.iter().zip(-2i64..=2) {
        for (&(fp, _), i) in row.iter().zip(-2i64..=2) {
            if (i, jj) != m_at {
                edge = edge.min(bisector_distance(m, m2, rel(i, jj, fp)));
            }
        }
    }
    // Further rings while a point there could still have a nearer bisector.
    let f1 = m2.sqrt();
    let [cx, cy] = p.cell;
    let mut k = 3;
    while k <= MAX_EDGE_RING && ring_lower_bound(k) < 2.0 * edge + f1 {
        for jj in -k..=k {
            let step = if jj.abs() == k { 1 } else { 2 * k as usize };
            for i in (-k..=k).step_by(step) {
                let h = kh.hash2(cx.wrapping_add(i), cy.wrapping_add(jj));
                edge = edge.min(bisector_distance(m, m2, rel(i, jj, point_of_hash(h, j))));
            }
        }
        k += 1;
    }
    edge
}

#[cfg(test)]
mod tests {
    use super::super::value::LPos;
    use super::*;

    /// Brute force over a 9 x 9 window.
    fn brute(key: NoiseKey, p: &LPos2, jitter: f32) -> (f32, f32) {
        let t = p.t();
        let mut ds: Vec<f32> = Vec::new();
        for j in -4i64..=4 {
            for i in -4i64..=4 {
                let (fp, _) = feature_point(key, p.cell[0] + i, p.cell[1] + j, jitter);
                let dx = i as f32 + fp[0] - t[0];
                let dy = j as f32 + fp[1] - t[1];
                ds.push((dx * dx + dy * dy).sqrt());
            }
        }
        ds.sort_by(f32::total_cmp);
        (ds[0], ds[1])
    }

    #[test]
    fn five_by_five_is_exact() {
        let k = NoiseKey::new(12, 3);
        for i in 0..3000i64 {
            let t = [(i % 31) as f32 / 31.0, (i % 37) as f32 / 37.0];
            let p = LPos::from_parts([i / 7 - 200, 50 - i / 11], t);
            for jitter in [0.0, 0.5, 1.0] {
                let s = cellular2(k, &p, jitter);
                let (b1, b2) = brute(k, &p, jitter);
                assert_eq!(s.f1, b1);
                assert_eq!(s.f2, b2);
                assert!(s.f1 <= s.f2);
            }
        }
    }

    #[test]
    fn jitter_zero_is_the_cell_centre_grid() {
        let k = NoiseKey::new(1, 1);
        let s = cellular2(k, &LPos::from_parts([10, 10], [0.5, 0.5]), 0.0);
        assert_eq!(s.f1, 0.0);
        assert_eq!(s.f2, 1.0);
        assert_eq!(s.cell, [10, 10]);
        assert_eq!(s.id, k.hash2(10, 10));
        assert_eq!(s.d1, [0.0, 0.0]);
        let s = cellular2(k, &LPos::from_parts([10, 10], [0.75, 0.5]), 0.0);
        assert_eq!(s.f1, 0.25);
        assert_eq!(s.d1, [1.0, 0.0]);
        assert!((0.0..1.0).contains(&s.id_unit()));
        // Non-finite jitter counts as 1.
        let (fp, _) = feature_point(k, 0, 0, f32::NAN);
        assert_eq!(fp, feature_point(k, 0, 0, 1.0).0);
    }

    #[test]
    fn derivatives_match_finite_differences() {
        let k = NoiseKey::new(4, 4);
        let h = 1.0 / 2048.0;
        let mut checked = 0;
        for i in 0..500i64 {
            let t = [0.05 + (i % 29) as f32 / 32.0, 0.05 + (i % 23) as f32 / 26.0];
            let p = LPos::from_parts([i, -i], t);
            let s = cellular2(k, &p, 0.9);
            for a in 0..2 {
                let mut tp = t;
                let mut tm = t;
                tp[a] += h;
                tm[a] -= h;
                let pp = LPos::from_parts([i, -i], tp);
                let pm = LPos::from_parts([i, -i], tm);
                let sp = cellular2(k, &pp, 0.9);
                let sm = cellular2(k, &pm, 0.9);
                // Skip points where the nearest cell changes inside the step (a crease).
                if sp.cell != s.cell || sm.cell != s.cell {
                    continue;
                }
                let fd = (sp.f1 - sm.f1) / (pp.t()[a] - pm.t()[a]);
                assert!((fd - s.d1[a]).abs() < 2e-3, "fd {fd} analytic {}", s.d1[a]);
                checked += 1;
            }
        }
        assert!(checked > 900);
    }

    /// Brute-force edge distance over a 15 x 15 window: nearest point, then the least
    /// bisector distance over all other points.
    fn brute_edge(key: NoiseKey, p: &LPos2, jitter: f32) -> f32 {
        let t = p.t();
        let mut pts = Vec::new();
        for j in -7i64..=7 {
            for i in -7i64..=7 {
                let (fp, _) = feature_point(key, p.cell[0] + i, p.cell[1] + j, jitter);
                pts.push([i as f32 + fp[0] - t[0], j as f32 + fp[1] - t[1]]);
            }
        }
        let d2 = |v: &[f32; 2]| v[0] * v[0] + v[1] * v[1];
        let mi = (0..pts.len())
            .min_by(|&a, &b| d2(&pts[a]).total_cmp(&d2(&pts[b])))
            .unwrap();
        let m = pts[mi];
        let mut e = f32::INFINITY;
        for (k, r) in pts.iter().enumerate() {
            if k != mi {
                e = e.min(bisector_distance(m, d2(&m), *r));
            }
        }
        e
    }

    #[test]
    fn exact_edge_equals_brute_force() {
        let k = NoiseKey::new(21, 9);
        for i in 0..3000i64 {
            let t = [(i % 41) as f32 / 41.0, (i % 43) as f32 / 43.0];
            let p = LPos::from_parts([i / 5 - 300, 70 - i / 13], t);
            for jitter in [0.0, 0.3, 0.7, 1.0] {
                let e = edge_distance2(k, &p, jitter);
                let b = brute_edge(k, &p, jitter);
                assert!((e - b).abs() <= 1e-6, "{i} {jitter}: {e} vs {b}");
                let s = cellular2(k, &p, jitter);
                // never more than half the F2 - F1 gap allows beyond the second point's bisector
                assert!(e >= 0.0 && e <= 0.5 * (s.f2 + s.f1) + 1e-6);
            }
        }
    }

    /// Positions along a line in lattice units from `start` with step `h`, as lattice
    /// positions with their cell-plus-fraction coordinates.
    fn line(start: [f32; 2], dir: [f32; 2], h: f32, n: usize) -> Vec<(LPos2, [f32; 2])> {
        (0..n)
            .map(|s| {
                let x = start[0] + dir[0] * h * s as f32;
                let y = start[1] + dir[1] * h * s as f32;
                let (cx, cy) = (x.floor(), y.floor());
                let p = LPos::from_parts([cx as i64, cy as i64], [x - cx, y - cy]);
                let t = p.t();
                (p, [cx + t[0], cy + t[1]])
            })
            .collect()
    }

    #[test]
    fn exact_edge_is_zero_on_edges_and_1_lipschitz() {
        let k = NoiseKey::new(5, 2);
        let h = 1.0 / 512.0;
        let mut crossings = 0;
        for (a, dir) in [[1.0, 0.0], [0.6, 0.8], [-0.28, 0.96]]
            .into_iter()
            .enumerate()
        {
            let pts = line([-3.3 + a as f32, 2.1], dir, h, 4096);
            let mut last: Option<(f32, [f32; 2], [i64; 2])> = None;
            for (p, at) in &pts {
                let e = edge_distance2(k, p, 1.0);
                let cell = cellular2(k, p, 1.0).cell;
                if let Some((le, lat, lcell)) = last {
                    let (dx, dy) = (at[0] - lat[0], at[1] - lat[1]);
                    let dist = (dx * dx + dy * dy).sqrt();
                    // 1-Lipschitz, up to f32 rounding of the distances
                    assert!((e - le).abs() <= dist + 1e-5, "{e} {le} {dist}");
                    if lcell != cell {
                        // the nearest cell changed: an edge lies between the two samples
                        assert!(e + le <= dist + 1e-5, "{e} {le}");
                        crossings += 1;
                    }
                }
                last = Some((e, *at, cell));
            }
        }
        assert!(crossings > 10, "{crossings}");
    }

    #[test]
    fn exact_edge_many_equals_one_by_one() {
        use super::super::value::Grid;
        use crate::region::Region;
        let k = NoiseKey::new(2, 8);
        let freq = Freq::from_period_m(37.0).unwrap();
        let r = Region::on_grid(2.0, -61, 15, 120, 3);
        let g = Grid::from_region(&r).unwrap();
        for jitter in [0.0, 0.8, 1.0] {
            for y in 0..r.h {
                let ps: Vec<WPos> = (0..r.w).map(|x| g.center(x, y)).collect();
                let mut out = vec![0.0; ps.len()];
                edge_distance2_many(k, freq, jitter, &ps, &mut out);
                for (w, v) in ps.iter().zip(&out) {
                    let e = edge_distance2(k, &lattice2(*w, freq), jitter);
                    assert_eq!(v.to_bits(), e.to_bits());
                }
            }
        }
    }

    #[test]
    fn exact_edge_on_the_regular_grid() {
        // jitter 0: points at the cell centres, edges on the integer lines
        let k = NoiseKey::new(1, 1);
        let e = edge_distance2(k, &LPos::from_parts([4, 4], [0.5, 0.5]), 0.0);
        assert_eq!(e, 0.5);
        let e = edge_distance2(k, &LPos::from_parts([4, 4], [0.75, 0.5]), 0.0);
        assert_eq!(e, 0.25);
        let e = edge_distance2(k, &LPos::from_parts([4, 4], [0.0, 0.5]), 0.0);
        assert_eq!(e, 0.0);
    }

    #[test]
    fn ids_are_regions() {
        // Points close to a feature point share its id.
        let k = NoiseKey::new(8, 0);
        let (fp, h) = feature_point(k, 3, 4, 0.8);
        let s = cellular2(k, &LPos::from_parts([3, 4], fp), 0.8);
        assert_eq!(s.id, h);
        assert!(s.f1 < 1e-6);
    }
}
