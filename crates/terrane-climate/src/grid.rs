//! Grid operations of the model: box blur, the pressure solver, divergence and bilinear
//! sampling. Each keeps the arithmetic order of the Tempestarium source.

use crate::bands::rows_mut;

/// Separable box blur of radius `r` cells, two passes, with clamped edges (`blur`). The sum of
/// each row runs in the order of the source (a running sum), so the bits equal the source.
/// `scratch` and `scratch2` are work fields of the same size.
pub(crate) fn blur(
    field: &mut [f32],
    n: usize,
    r: usize,
    scratch: &mut [f32],
    scratch2: &mut [f32],
) {
    for _ in 0..2 {
        box_rows(field, scratch, n, r);
        transpose(scratch, scratch2, n);
        box_rows(scratch2, scratch, n, r);
        transpose(scratch, field, n);
    }
}

/// Box mean along every row of `src` into `dst`.
fn box_rows(src: &[f32], dst: &mut [f32], n: usize, r: usize) {
    let width = (2 * r + 1) as f64;
    let last = n as isize - 1;
    let clamp = |x: isize| x.clamp(0, last) as usize;
    let r = r as isize;
    rows_mut(n, &mut [dst], |rows, out| {
        for (k, y) in rows.enumerate() {
            let row = &src[y * n..(y + 1) * n];
            let out_row = &mut out[0][k * n..(k + 1) * n];
            let mut sum = 0.0f64;
            for x in -r..=r {
                sum += f64::from(row[clamp(x)]);
            }
            for x in 0..n as isize {
                out_row[x as usize] = (sum / width) as f32;
                sum += f64::from(row[clamp(x + r + 1)]) - f64::from(row[clamp(x - r)]);
            }
        }
    });
}

/// `dst[x * n + y] = src[y * n + x]`.
fn transpose(src: &[f32], dst: &mut [f32], n: usize) {
    rows_mut(n, &mut [dst], |rows, out| {
        for (k, y) in rows.enumerate() {
            for x in 0..n {
                out[0][k * n + x] = src[x * n + y];
            }
        }
    });
}

/// Over-relaxation factor of the pressure solver (`solve`).
const SOR_OMEGA: f64 = 1.8;
/// A cell whose faces are all closed below this sum gets pressure 0 (`solve`).
const SOR_CLOSED: f64 = 1e-6;

/// `iterations` sweeps of successive over-relaxation for `div(phi grad P) = rhs` with `P = 0`
/// at the border (`solve`). The sweep is Gauss-Seidel in row order, so it runs on one thread:
/// that keeps the bits of the source and of every thread count.
pub(crate) fn sor_solve(
    p: &mut [f32],
    rhs: &[f32],
    ax: &[f32],
    ay: &[f32],
    n: usize,
    iterations: usize,
) {
    for _ in 0..iterations {
        for y in 1..n - 1 {
            for x in 1..n - 1 {
                let i = y * n + x;
                let (a, b) = (f64::from(ax[i]), f64::from(ax[i - 1]));
                let (c, d) = (f64::from(ay[i]), f64::from(ay[i - n]));
                let s = a + b + c + d;
                if s < SOR_CLOSED {
                    p[i] = 0.0;
                    continue;
                }
                let around = a * f64::from(p[i + 1])
                    + b * f64::from(p[i - 1])
                    + c * f64::from(p[i + n])
                    + d * f64::from(p[i - n]);
                let next = (around - f64::from(rhs[i])) / s;
                let old = f64::from(p[i]);
                p[i] = (old + SOR_OMEGA * (next - old)) as f32;
            }
        }
    }
}

/// Divergence of the flow `(u, v)` through faces of open width `ax`, `ay`, inside the border
/// (`divg`). Border cells of `rhs` are not written.
pub(crate) fn divergence(u: &[f32], v: &[f32], ax: &[f32], ay: &[f32], rhs: &mut [f32], n: usize) {
    let f = |a: &[f32], i: usize| f64::from(a[i]);
    rows_mut(n, &mut [rhs], |rows, out| {
        for (k, y) in rows.enumerate() {
            if y == 0 || y == n - 1 {
                continue;
            }
            for x in 1..n - 1 {
                let i = y * n + x;
                let east = f(ax, i) * (f(u, i) + f(u, i + 1)) * 0.5;
                let west = f(ax, i - 1) * (f(u, i - 1) + f(u, i)) * 0.5;
                let south = f(ay, i) * (f(v, i) + f(v, i + n)) * 0.5;
                let north = f(ay, i - n) * (f(v, i - n) + f(v, i)) * 0.5;
                out[0][k * n + x] = (east - west + south - north) as f32;
            }
        }
    });
}

/// Bilinear value of `field` at the fractional cell `(sx, sy)`, which lies inside the grid.
pub(crate) fn bilinear(field: &[f32], n: usize, sx: f64, sy: f64) -> f64 {
    let (x0, y0) = (sx as usize, sy as usize);
    let (x1, y1) = ((x0 + 1).min(n - 1), (y0 + 1).min(n - 1));
    let (fx, fy) = (sx - x0 as f64, sy - y0 as f64);
    let v = |x: usize, y: usize| f64::from(field[y * n + x]);
    (v(x0, y0) * (1.0 - fx) + v(x1, y0) * fx) * (1.0 - fy)
        + (v(x0, y1) * (1.0 - fx) + v(x1, y1) * fx) * fy
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The blur of the source, written as it is there (one thread, column pass in place).
    fn blur_reference(a: &mut [f32], n: usize, r: usize) {
        let mut tmp = vec![0.0f32; n * n];
        let ri = r as isize;
        let c = |v: isize| v.clamp(0, n as isize - 1) as usize;
        for _ in 0..2 {
            for y in 0..n {
                let o = y * n;
                let mut s = 0.0f64;
                for x in -ri..=ri {
                    s += f64::from(a[o + c(x)]);
                }
                for x in 0..n as isize {
                    tmp[o + x as usize] = (s / (2 * r + 1) as f64) as f32;
                    s += f64::from(a[o + c(x + ri + 1)]) - f64::from(a[o + c(x - ri)]);
                }
            }
            for x in 0..n {
                let mut s = 0.0f64;
                for y in -ri..=ri {
                    s += f64::from(tmp[c(y) * n + x]);
                }
                for y in 0..n as isize {
                    a[y as usize * n + x] = (s / (2 * r + 1) as f64) as f32;
                    s += f64::from(tmp[c(y + ri + 1) * n + x]) - f64::from(tmp[c(y - ri) * n + x]);
                }
            }
        }
    }

    fn noise(n: usize) -> Vec<f32> {
        (0..n * n)
            .map(|i| ((i * 7919) % 1013) as f32 / 101.3 - 3.0)
            .collect()
    }

    #[test]
    fn parallel_blur_has_the_bits_of_the_source_blur() {
        for (n, r) in [(100, 1), (130, 5), (200, 3)] {
            let mut a = noise(n);
            let mut b = a.clone();
            let (mut s1, mut s2) = (vec![0.0; n * n], vec![0.0; n * n]);
            blur(&mut a, n, r, &mut s1, &mut s2);
            blur_reference(&mut b, n, r);
            assert!(
                a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
                "n {n} r {r}"
            );
        }
    }

    #[test]
    fn solver_reduces_the_residual() {
        let n = 32;
        let ones = vec![1.0f32; n * n];
        let mut rhs = vec![0.0f32; n * n];
        rhs[16 * n + 16] = 1.0;
        let mut p = vec![0.0f32; n * n];
        sor_solve(&mut p, &rhs, &ones, &ones, n, 200);
        let i = 16 * n + 16;
        let lap = p[i + 1] + p[i - 1] + p[i + n] + p[i - n] - 4.0 * p[i];
        assert!((lap - 1.0).abs() < 1e-3, "{lap}");
    }

    #[test]
    fn bilinear_is_exact_on_cells_and_between_them() {
        let n = 4;
        let f: Vec<f32> = (0..16).map(|i| i as f32).collect();
        assert_eq!(bilinear(&f, n, 1.0, 2.0), 9.0);
        assert_eq!(bilinear(&f, n, 1.5, 2.0), 9.5);
        assert_eq!(bilinear(&f, n, 3.0, 3.0), 15.0);
    }
}
