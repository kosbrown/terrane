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
        let [cx, cy] = p.cell;
        match cur {
            Some([px, py]) if px == cx && py == cy => {}
            Some([px, py]) if py == cy && cx == px.wrapping_add(1) => {
                let col = kh.col(cx.wrapping_add(2));
                for (r, dy) in win.iter_mut().zip(-2i64..=2) {
                    r.copy_within(1.., 0);
                    let h = kh.at(col, KeyHash::row(cy.wrapping_add(dy)));
                    r[4] = (point_of_hash(h, j), h);
                }
            }
            _ => fill_window(&kh, j, cx, cy, &mut win),
        }
        cur = Some([cx, cy]);
        *o = search(&win, &p);
    }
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
