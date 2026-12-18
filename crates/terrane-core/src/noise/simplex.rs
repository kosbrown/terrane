//! Simplex noise in 2D and 3D with analytic derivatives.
//!
//! Owner: E3. Coordinates: [`super::value`].
//!
//! # Fixed-point skew (steps for the WGSL port)
//!
//! The skew of the simplex lattice is done on the fixed-point lattice position, so a large cell
//! loses no precision:
//!
//! 1. `X = (cell_x << 32) + frac_x` as an i128 (WGSL: three u32 words), the same for `Y` (`Z`).
//! 2. `S = ((X + Y) * F2_Q) >> 32` (arithmetic shift: floor), with the Q0.32 constant
//!    [`F2_Q`] (3D: `(X + Y + Z) * F3_Q`).
//! 3. Skewed cell `i = (X + S) >> 32`, `j = (Y + S) >> 32` (`k`).
//! 4. Unskew: `T = (i + j) * G2_Q` (Q.32; 3D `(i + j + k) * G3_Q`).
//! 5. Offset to the first corner `X0 = X - (i << 32) + T` (small: `|X0| < 2^33`), as an f32:
//!    `x0 = ((X0 >> 9) as i32) as f32 * 2^-23` (exact).
//! 6. The simplex is chosen by integer comparisons of `X0, Y0 (, Z0)`; the other corner offsets
//!    and the kernel `(0.5 - r^2)^4 * dot(g, d)` are f32.
//!
//! `F2_Q` and `G2_Q` are rounded, so skew and unskew are inverse to about `|i + j| * 2^-33`
//! lattice units. The kernel is zero with three zero derivatives at `r^2 = 0.5`, so the effect on
//! the noise is of the order of that error to the fourth power: invisible for cells below 2^28.
//! Gradients: [`super::gradient::DIR2`] and [`super::gradient::DIR3`] from the hash.

use super::gradient::{dir2, dir3};
use super::value::{LPos2, LPos3, NoiseKey, Sample2, Sample3};

/// `(sqrt(3) - 1) / 2` in Q0.32.
pub const F2_Q: i128 = 1_572_067_139;
/// `(3 - sqrt(3)) / 6` in Q0.32.
pub const G2_Q: i128 = 907_633_386;
/// `1 / 3` in Q0.32.
pub const F3_Q: i128 = 1_431_655_765;
/// `1 / 6` in Q0.32.
pub const G3_Q: i128 = 715_827_883;
/// `G2` as an f32.
pub const G2: f32 = 0.211_324_87;
/// `G3` as an f32.
pub const G3: f32 = 1.0 / 6.0;
/// Scale of 2D simplex noise (empirical bound 1).
pub const SCALE2: f32 = 99.0;
/// Scale of 3D simplex noise (empirical bound 1).
pub const SCALE3: f32 = 76.0;

const INV_2_23: f32 = 1.0 / 8_388_608.0;

#[inline]
fn wide(cell: i64, frac: u32) -> i128 {
    ((cell as i128) << 32) + frac as i128
}

/// Step 5: a small Q.32 offset as an f32.
#[inline]
fn small_to_f32(q: i128) -> f32 {
    let s = (q >> 9).clamp(i32::MIN as i128, i32::MAX as i128) as i32;
    s as f32 * INV_2_23
}

/// Skewed cells and first-corner offsets (steps 1-5) in 2D.
pub fn skew2(p: &LPos2) -> ([i64; 2], [i128; 2]) {
    let x = wide(p.cell[0], p.frac[0]);
    let y = wide(p.cell[1], p.frac[1]);
    let s = ((x + y) * F2_Q) >> 32;
    let i = ((x + s) >> 32) as i64;
    let j = ((y + s) >> 32) as i64;
    let t = (i as i128 + j as i128) * G2_Q;
    let x0 = x - ((i as i128) << 32) + t;
    let y0 = y - ((j as i128) << 32) + t;
    ([i, j], [x0, y0])
}

/// Skewed cells and first-corner offsets (steps 1-5) in 3D.
pub fn skew3(p: &LPos3) -> ([i64; 3], [i128; 3]) {
    let w = [0, 1, 2].map(|a| wide(p.cell[a], p.frac[a]));
    let s = ((w[0] + w[1] + w[2]) * F3_Q) >> 32;
    let c = w.map(|v| ((v + s) >> 32) as i64);
    let t = (c[0] as i128 + c[1] as i128 + c[2] as i128) * G3_Q;
    let o = [0, 1, 2].map(|a| w[a] - ((c[a] as i128) << 32) + t);
    (c, o)
}

/// Kernel of one corner: value and derivative.
#[inline]
fn corner2(g: [f32; 2], x: f32, y: f32) -> (f32, [f32; 2]) {
    let t = 0.5 - x * x - y * y;
    if t <= 0.0 {
        return (0.0, [0.0, 0.0]);
    }
    let t2 = t * t;
    let t4 = t2 * t2;
    let gd = g[0] * x + g[1] * y;
    let k = -8.0 * t2 * t * gd;
    (t4 * gd, [k * x + t4 * g[0], k * y + t4 * g[1]])
}

/// Simplex noise in 2D. Value in about `[-1, 1]`; derivative per lattice unit.
pub fn simplex2(key: NoiseKey, p: &LPos2) -> Sample2 {
    let ([i, j], [qx, qy]) = skew2(p);
    let x0 = small_to_f32(qx);
    let y0 = small_to_f32(qy);
    let (i1, j1) = if qx > qy { (1i64, 0i64) } else { (0, 1) };
    let x1 = x0 - i1 as f32 + G2;
    let y1 = y0 - j1 as f32 + G2;
    let x2 = x0 - 1.0 + 2.0 * G2;
    let y2 = y0 - 1.0 + 2.0 * G2;
    let g0 = dir2(key.hash2(i, j));
    let g1 = dir2(key.hash2(i.wrapping_add(i1), j.wrapping_add(j1)));
    let g2 = dir2(key.hash2(i.wrapping_add(1), j.wrapping_add(1)));
    let (n0, d0) = corner2(g0, x0, y0);
    let (n1, d1) = corner2(g1, x1, y1);
    let (n2, d2) = corner2(g2, x2, y2);
    Sample2 {
        v: SCALE2 * (n0 + n1 + n2),
        d: [
            SCALE2 * (d0[0] + d1[0] + d2[0]),
            SCALE2 * (d0[1] + d1[1] + d2[1]),
        ],
    }
}

#[inline]
fn corner3(g: [f32; 3], d: [f32; 3]) -> (f32, [f32; 3]) {
    let t = 0.5 - d[0] * d[0] - d[1] * d[1] - d[2] * d[2];
    if t <= 0.0 {
        return (0.0, [0.0; 3]);
    }
    let t2 = t * t;
    let t4 = t2 * t2;
    let gd = g[0] * d[0] + g[1] * d[1] + g[2] * d[2];
    let k = -8.0 * t2 * t * gd;
    (
        t4 * gd,
        [
            k * d[0] + t4 * g[0],
            k * d[1] + t4 * g[1],
            k * d[2] + t4 * g[2],
        ],
    )
}

/// Simplex noise in 3D. Value in about `[-1, 1]`; derivative per lattice unit.
pub fn simplex3(key: NoiseKey, p: &LPos3) -> Sample3 {
    let (c, q) = skew3(p);
    let x0 = q.map(small_to_f32);
    // Rank the offsets (integer comparisons) to find the simplex.
    let (o1, o2): ([i64; 3], [i64; 3]) = if q[0] >= q[1] {
        if q[1] >= q[2] {
            ([1, 0, 0], [1, 1, 0])
        } else if q[0] >= q[2] {
            ([1, 0, 0], [1, 0, 1])
        } else {
            ([0, 0, 1], [1, 0, 1])
        }
    } else if q[1] < q[2] {
        ([0, 0, 1], [0, 1, 1])
    } else if q[0] < q[2] {
        ([0, 1, 0], [0, 1, 1])
    } else {
        ([0, 1, 0], [1, 1, 0])
    };
    let corners = [[0i64; 3], o1, o2, [1, 1, 1]];
    let mut v = 0.0f32;
    let mut d = [0.0f32; 3];
    for (n, o) in corners.iter().enumerate() {
        let off = [0, 1, 2].map(|a| x0[a] - o[a] as f32 + n as f32 * G3);
        let g = dir3(key.hash3(
            c[0].wrapping_add(o[0]),
            c[1].wrapping_add(o[1]),
            c[2].wrapping_add(o[2]),
        ));
        let (cv, cd) = corner3(g, off);
        v += cv;
        for a in 0..3 {
            d[a] += cd[a];
        }
    }
    Sample3 {
        v: SCALE3 * v,
        d: d.map(|x| SCALE3 * x),
    }
}

#[cfg(test)]
mod tests {
    use super::super::value::tests::{check_continuity2, check_derivs2, check_derivs3};
    use super::super::value::{INV_2_24, LPos};
    use super::*;

    #[test]
    fn constants_match_their_definitions() {
        let s3 = 1.732_050_807_568_877_2f64;
        assert_eq!(F2_Q, ((s3 - 1.0) / 2.0 * 4_294_967_296.0).round() as i128);
        assert_eq!(G2_Q, ((3.0 - s3) / 6.0 * 4_294_967_296.0).round() as i128);
        assert_eq!(F3_Q, (4_294_967_296.0f64 / 3.0).round() as i128);
        assert_eq!(G3_Q, (4_294_967_296.0f64 / 6.0).round() as i128);
        assert!((G2 as f64 - (3.0 - s3) / 6.0).abs() < 1e-7);
    }

    #[test]
    fn skew_of_origin_and_far_cells() {
        let (c, o) = skew2(&LPos::from_parts([0, 0], [0.0, 0.0]));
        assert_eq!((c, o), ([0, 0], [0, 0]));
        // Far cells: the first-corner offset stays inside the simplex (|x0| < 1).
        for cell in [1i64 << 20, -(1 << 24), (1 << 27) + 12_345] {
            let (_, o) = skew2(&LPos::from_parts([cell, -cell], [0.3, 0.9]));
            for v in o {
                assert!(small_to_f32(v).abs() < 1.01, "{cell}: {}", small_to_f32(v));
            }
            let (_, o) = skew3(&LPos::from_parts([cell, cell, -cell], [0.3, 0.9, 0.5]));
            for v in o {
                assert!(small_to_f32(v).abs() < 1.01);
            }
        }
        assert_eq!(small_to_f32(1 << 31), 0.5);
        assert_eq!(small_to_f32(-(1 << 32)), -1.0);
    }

    #[test]
    fn simplex2_derivs_continuity_range() {
        let k = NoiseKey::new(77, 2);
        check_derivs2(|p| simplex2(k, p), 3e-3);
        check_continuity2(|p| simplex2(k, p));
        let mut mx = 0.0f32;
        for i in 0..40_000i64 {
            let t = [(i % 101) as f32 / 101.0, (i % 103) as f32 / 103.0];
            mx = mx.max(
                simplex2(k, &LPos::from_parts([i / 101, i / 103], t))
                    .v
                    .abs(),
            );
        }
        assert!(mx <= 1.0 && mx > 0.6, "max {mx}");
    }

    #[test]
    fn simplex3_derivs_continuity_range() {
        let k = NoiseKey::new(5, 6);
        check_derivs3(|p| simplex3(k, p), 3e-3);
        let mut mx = 0.0f32;
        for i in 0..40_000i64 {
            let t = [
                (i % 101) as f32 / 101.0,
                (i % 103) as f32 / 103.0,
                (i % 107) as f32 / 107.0,
            ];
            mx = mx.max(
                simplex3(k, &LPos::from_parts([i / 101, i / 103, i / 107], t))
                    .v
                    .abs(),
            );
        }
        assert!(mx <= 1.0 && mx > 0.6, "max {mx}");
        for i in 0..100i64 {
            let a = simplex3(k, &LPos::from_parts([i, 3, 5], [0.3, 0.6, 1.0 - INV_2_24])).v;
            let b = simplex3(k, &LPos::from_parts([i, 3, 6], [0.3, 0.6, 0.0])).v;
            assert!((a - b).abs() < 1e-4);
        }
    }
}
