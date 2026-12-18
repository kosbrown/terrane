//! Gradient noise (lattice gradients, quintic fade) with analytic derivatives.
//!
//! Owner: E3. Coordinates and their fixed-point steps: [`super::value`].
//!
//! Gradient directions come from the hash through fixed tables of literal constants
//! ([`DIR2`], [`DIR3`]), never from `sin` or `cos` at run time, so the WGSL port uses the same
//! numbers: 2D takes `DIR2[h >> 28]`, 3D takes `DIR3[h >> 28]`.

use super::value::{KeyHash, LPos2, LPos3, NoiseKey, Sample2, Sample3, quintic};

/// 16 unit directions at angles `(k + 0.5) * 22.5` degrees (literals, rounded to f32).
pub const DIR2: [[f32; 2]; 16] = [
    [0.980_785_3, 0.195_090_32],
    [0.831_469_6, 0.555_570_24],
    [0.555_570_24, 0.831_469_6],
    [0.195_090_32, 0.980_785_3],
    [-0.195_090_32, 0.980_785_3],
    [-0.555_570_24, 0.831_469_6],
    [-0.831_469_6, 0.555_570_24],
    [-0.980_785_3, 0.195_090_32],
    [-0.980_785_3, -0.195_090_32],
    [-0.831_469_6, -0.555_570_24],
    [-0.555_570_24, -0.831_469_6],
    [-0.195_090_32, -0.980_785_3],
    [0.195_090_32, -0.980_785_3],
    [0.555_570_24, -0.831_469_6],
    [0.831_469_6, -0.555_570_24],
    [0.980_785_3, -0.195_090_32],
];

/// The 12 cube-edge directions (length sqrt 2), four of them twice, as 16 entries.
pub const DIR3: [[f32; 3]; 16] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0],
    [0.0, -1.0, -1.0],
];

/// Scale of 2D gradient noise: the bound of the unscaled noise is `sqrt(2) / 2`.
pub const SCALE2: f32 = core::f32::consts::SQRT_2;
/// Scale of 3D gradient noise (empirical bound of about 1 after scaling).
pub const SCALE3: f32 = 0.9;

/// The 2D direction of a hash.
#[inline]
pub fn dir2(h: u32) -> [f32; 2] {
    DIR2[(h >> 28) as usize]
}

/// The 3D direction of a hash.
#[inline]
pub fn dir3(h: u32) -> [f32; 3] {
    DIR3[(h >> 28) as usize]
}

/// Gradient noise in 2D. Value in `[-1, 1]`; derivative per lattice unit.
pub fn gradient2(key: NoiseKey, p: &LPos2) -> Sample2 {
    gradient2_h(&KeyHash::new(key), p)
}

/// [`gradient2`] with a precomputed key state.
#[inline]
pub fn gradient2_h(kh: &KeyHash, p: &LPos2) -> Sample2 {
    gradient2_corners(kh.quad(p.cell[0], p.cell[1]), p.t())
}

/// [`gradient2`] from the four corner hashes (order of [`KeyHash::quad`]) and the fractions `t`.
#[inline]
pub fn gradient2_corners(h: [u32; 4], t: [f32; 2]) -> Sample2 {
    gradient2_dirs(h.map(dir2), t)
}

/// [`gradient2`] from the four corner directions `dir2(hash)` (order of [`KeyHash::quad`]) and
/// the fractions `t`.
#[inline]
pub fn gradient2_dirs(g: [[f32; 2]; 4], t: [f32; 2]) -> Sample2 {
    let [tx, ty] = t;
    let [g00, g10, g01, g11] = g;
    let n00 = g00[0] * tx + g00[1] * ty;
    let n10 = g10[0] * (tx - 1.0) + g10[1] * ty;
    let n01 = g01[0] * tx + g01[1] * (ty - 1.0);
    let n11 = g11[0] * (tx - 1.0) + g11[1] * (ty - 1.0);
    let (ux, dux) = quintic(tx);
    let (uy, duy) = quintic(ty);
    let k1 = n10 - n00;
    let k2 = n01 - n00;
    let k3 = n00 - n10 - n01 + n11;
    let v = n00 + k1 * ux + k2 * uy + k3 * ux * uy;
    let mut d = [0.0f32; 2];
    for a in 0..2 {
        let ga = g00[a]
            + ux * (g10[a] - g00[a])
            + uy * (g01[a] - g00[a])
            + ux * uy * (g00[a] - g10[a] - g01[a] + g11[a]);
        d[a] = ga;
    }
    d[0] += dux * (k1 + k3 * uy);
    d[1] += duy * (k2 + k3 * ux);
    Sample2 {
        v: v * SCALE2,
        d: [d[0] * SCALE2, d[1] * SCALE2],
    }
}

/// Gradient noise in 3D. Value about `[-1, 1]`; derivative per lattice unit.
pub fn gradient3(key: NoiseKey, p: &LPos3) -> Sample3 {
    let [cx, cy, cz] = p.cell;
    let t = p.t();
    let mut g = [[0.0f32; 3]; 8];
    let mut n = [0.0f32; 8];
    for (c, (gc, nc)) in g.iter_mut().zip(n.iter_mut()).enumerate() {
        let o = [(c & 1) as i64, ((c >> 1) & 1) as i64, ((c >> 2) & 1) as i64];
        *gc = dir3(key.hash3(
            cx.wrapping_add(o[0]),
            cy.wrapping_add(o[1]),
            cz.wrapping_add(o[2]),
        ));
        *nc = gc[0] * (t[0] - o[0] as f32)
            + gc[1] * (t[1] - o[1] as f32)
            + gc[2] * (t[2] - o[2] as f32);
    }
    let (u, du) = quintic(t[0]);
    let (v, dv) = quintic(t[1]);
    let (w, dw) = quintic(t[2]);
    // Trilinear coefficients of a corner array `x` (index bits: x, y, z).
    let coef = |x: [f32; 8]| -> [f32; 8] {
        [
            x[0],
            x[1] - x[0],
            x[2] - x[0],
            x[4] - x[0],
            x[0] - x[1] - x[2] + x[3],
            x[0] - x[2] - x[4] + x[6],
            x[0] - x[1] - x[4] + x[5],
            -x[0] + x[1] + x[2] - x[3] + x[4] - x[5] - x[6] + x[7],
        ]
    };
    let blend = |k: [f32; 8]| {
        k[0] + k[1] * u
            + k[2] * v
            + k[3] * w
            + k[4] * u * v
            + k[5] * v * w
            + k[6] * w * u
            + k[7] * u * v * w
    };
    let k = coef(n);
    let val = blend(k);
    let mut d = [0.0f32; 3];
    for (a, da) in d.iter_mut().enumerate() {
        *da = blend(coef(g.map(|gc| gc[a])));
    }
    d[0] += du * (k[1] + k[4] * v + k[6] * w + k[7] * v * w);
    d[1] += dv * (k[2] + k[5] * w + k[4] * u + k[7] * w * u);
    d[2] += dw * (k[3] + k[6] * u + k[5] * v + k[7] * u * v);
    Sample3 {
        v: val * SCALE3,
        d: d.map(|x| x * SCALE3),
    }
}

#[cfg(test)]
mod tests {
    use super::super::value::tests::{check_continuity2, check_derivs2, check_derivs3};
    use super::super::value::{INV_2_24, LPos};
    use super::*;

    #[test]
    fn directions_are_unit_and_from_hash() {
        for d in DIR2 {
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
            assert!((l - 1.0).abs() < 1e-6);
        }
        for d in DIR3 {
            assert_eq!(d[0] * d[0] + d[1] * d[1] + d[2] * d[2], 2.0);
        }
        assert_eq!(dir2(0), DIR2[0]);
        assert_eq!(dir2(u32::MAX), DIR2[15]);
        assert_eq!(dir3(0x3000_0000), DIR3[3]);
    }

    #[test]
    fn gradient2_zero_at_lattice_points_and_derivs() {
        let k = NoiseKey::new(3, 4);
        let s = gradient2(k, &LPos::from_parts([5, -6], [0.0, 0.0]));
        assert_eq!(s.v, 0.0);
        let g = dir2(k.hash2(5, -6));
        assert!((s.d[0] - g[0] * SCALE2).abs() < 1e-6 && (s.d[1] - g[1] * SCALE2).abs() < 1e-6);
        check_derivs2(|p| gradient2(k, p), 2e-3);
        check_continuity2(|p| gradient2(k, p));
    }

    #[test]
    fn gradient2_range() {
        let k = NoiseKey::new(11, 0);
        let mut mx = 0.0f32;
        for i in 0..20_000i64 {
            let t = [(i % 97) as f32 / 97.0, (i % 89) as f32 / 89.0];
            let v = gradient2(k, &LPos::from_parts([i / 97, i / 89], t)).v;
            mx = mx.max(v.abs());
        }
        assert!(mx <= 1.0 + 1e-5, "max {mx}");
        assert!(mx > 0.5, "max {mx}");
    }

    #[test]
    fn gradient3_derivs_range_and_seam() {
        let k = NoiseKey::new(8, 1);
        check_derivs3(|p| gradient3(k, p), 2e-3);
        assert_eq!(gradient3(k, &LPos::from_parts([1, 2, 3], [0.0; 3])).v, 0.0);
        let mut mx = 0.0f32;
        for i in 0..20_000i64 {
            let t = [
                (i % 97) as f32 / 97.0,
                (i % 89) as f32 / 89.0,
                (i % 83) as f32 / 83.0,
            ];
            mx = mx.max(
                gradient3(k, &LPos::from_parts([i / 97, i / 89, i / 83], t))
                    .v
                    .abs(),
            );
        }
        assert!(mx <= 1.1 && mx > 0.5, "max {mx}");
        for i in 0..100i64 {
            let a = gradient3(k, &LPos::from_parts([i, 0, 5], [0.3, 0.6, 1.0 - INV_2_24])).v;
            let b = gradient3(k, &LPos::from_parts([i, 0, 6], [0.3, 0.6, 0.0])).v;
            assert!((a - b).abs() < 1e-4);
        }
    }
}
