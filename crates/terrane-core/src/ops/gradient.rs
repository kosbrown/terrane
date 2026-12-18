//! ops::gradient: Sobel/Horn gradient, slope, normals and Zevenbergen-Thorne curvature.
//!
//! Owner: E2.
//!
//! All operators read a 3 x 3 window, so their halo is [`HALO_PX`] = 1 pixel. Source pixels
//! outside the source field repeat the edge pixel; when the source covers `out` grown by one
//! pixel, tiles equal whole bit for bit.
//!
//! Axes: x points east, y points north; row 0 of a field is its southern row (plan 2.2). A 3 x 3
//! window `z[j][i]` has `j` = row (0 south, 2 north) and `i` = column (0 west, 2 east). Gradients
//! are in metres per metre (the field's value unit per metre).
//!
//! **Horn / Sobel** gradient: `dz/dx = ((z02 + 2 z12 + z22) - (z00 + 2 z10 + z20)) / (8 L)`, the
//! same for `dz/dy` with rows and columns swapped (`L` = pixel size).
//!
//! **Zevenbergen-Thorne** (1987) fits the biquadratic through the window:
//! `D = ((z10 + z12)/2 - z11) / L^2`, `E = ((z01 + z21)/2 - z11) / L^2`,
//! `F = (z22 + z00 - z20 - z02) / (4 L^2)`, `G = (z12 - z10) / (2 L)`, `H = (z21 - z01) / (2 L)`
//! (so `zxx = 2D`, `zyy = 2E`, `zxy = F`, `zx = G`, `zy = H`). Curvatures in 1/m, **positive where
//! the surface is concave up** (valleys, hollows; the original paper uses the opposite sign):
//! general `2(D + E)` (the Laplacian), profile `2(D G^2 + E H^2 + F G H) / (G^2 + H^2)` (second
//! derivative along the gradient), plan `2(D H^2 + E G^2 - F G H) / (G^2 + H^2)` (across it). On
//! flat ground (`G = H = 0`) profile and plan are 0. They are exact for quadratic surfaces.

use crate::error::NodeError;
use crate::field::{Field, FieldKind, Unit};
use crate::ops::blur::{check_grid, clamped_indices};
use crate::ops::par;
use crate::region::Region;

/// Halo of every operator in this module, in pixels.
pub const HALO_PX: u32 = 1;

/// A 3 x 3 window: `[row][column]`, row 0 south, column 0 west.
pub type Window = [[f32; 3]; 3];

/// Horn (Sobel) gradient `(dz/dx, dz/dy)` of a window with pixel size `px`.
pub fn horn(z: &Window, px: f64) -> [f32; 2] {
    let k = (1.0 / (8.0 * px)) as f32;
    let gx = (z[0][2] + 2.0 * z[1][2] + z[2][2]) - (z[0][0] + 2.0 * z[1][0] + z[2][0]);
    let gy = (z[2][0] + 2.0 * z[2][1] + z[2][2]) - (z[0][0] + 2.0 * z[0][1] + z[0][2]);
    [gx * k, gy * k]
}

/// Zevenbergen-Thorne coefficients `[D, E, F, G, H]` of a window (module docs), in f64.
pub fn zt_coeffs(z: &Window, px: f64) -> [f64; 5] {
    let g = |j: usize, i: usize| z[j][i] as f64;
    let l2 = px * px;
    let d = ((g(1, 0) + g(1, 2)) / 2.0 - g(1, 1)) / l2;
    let e = ((g(0, 1) + g(2, 1)) / 2.0 - g(1, 1)) / l2;
    let f = (g(2, 2) + g(0, 0) - g(2, 0) - g(0, 2)) / (4.0 * l2);
    let gg = (g(1, 2) - g(1, 0)) / (2.0 * px);
    let h = (g(2, 1) - g(0, 1)) / (2.0 * px);
    [d, e, f, gg, h]
}

/// Which curvature [`curvature`] computes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Curvature {
    /// `2(D + E)`: the Laplacian.
    General,
    /// Second derivative along the gradient direction.
    Profile,
    /// Second derivative across the gradient (along the contour).
    Plan,
}

/// The curvature of `kind` from Zevenbergen-Thorne coefficients (1/m, positive = concave up).
pub fn curvature_of(c: &[f64; 5], kind: Curvature) -> f64 {
    let [d, e, f, g, h] = *c;
    let p = g * g + h * h;
    match kind {
        Curvature::General => 2.0 * (d + e),
        Curvature::Profile if p > 0.0 => 2.0 * (d * g * g + e * h * h + f * g * h) / p,
        Curvature::Plan if p > 0.0 => 2.0 * (d * h * h + e * g * g - f * g * h) / p,
        _ => 0.0,
    }
}

/// Runs `f(window, out_value_slice)` for every pixel of `out`, channel 0 of `src`.
fn map_windows(
    op: &str,
    src: &Field,
    out: Region,
    kind: FieldKind,
    channels: u8,
    f: impl Fn(&Window, &mut [f32]) + Sync,
) -> Result<Field, NodeError> {
    check_grid(op, src, &out)?;
    let [sx, sy] = src.region.world_px();
    let [ox, oy] = out.world_px();
    let sch = src.channels as usize;
    let cols = clamped_indices(ox - sx - 1, out.w as usize + 2, src.region.w);
    let rows = clamped_indices(oy - sy - 1, out.h as usize + 2, src.region.h);
    let mut dst = Field::with_channels(kind, out, channels);
    let w = out.w as usize;
    let och = channels as usize;
    par::for_rows_mut(&mut dst, |band_rows, band| {
        for (k, y) in band_rows.enumerate() {
            let y = y as usize;
            let r = [
                src.row(rows[y] as u32),
                src.row(rows[y + 1] as u32),
                src.row(rows[y + 2] as u32),
            ];
            let orow = &mut band[k * w * och..(k + 1) * w * och];
            for x in 0..w {
                let c = [cols[x] * sch, cols[x + 1] * sch, cols[x + 2] * sch];
                let win: Window = [
                    [r[0][c[0]], r[0][c[1]], r[0][c[2]]],
                    [r[1][c[0]], r[1][c[1]], r[1][c[2]]],
                    [r[2][c[0]], r[2][c[1]], r[2][c[2]]],
                ];
                f(&win, &mut orow[x * och..(x + 1) * och]);
            }
        }
    });
    Ok(dst)
}

/// Horn gradient of channel 0 of `src` on `out`: a Vector2 field, channel 0 = dz/dx (east),
/// channel 1 = dz/dy (north).
pub fn gradient(src: &Field, out: Region) -> Result<Field, NodeError> {
    let px = out.px;
    map_windows("gradient", src, out, FieldKind::Vector2, 2, |w, o| {
        let g = horn(w, px);
        o[0] = g[0];
        o[1] = g[1];
    })
}

/// Slope of channel 0 of `src` as rise over run, `|grad z|` (Horn).
pub fn slope(src: &Field, out: Region) -> Result<Field, NodeError> {
    let px = out.px;
    let f = map_windows("slope", src, out, FieldKind::Scalar, 1, |w, o| {
        let [gx, gy] = horn(w, px);
        o[0] = (gx * gx + gy * gy).sqrt();
    })?;
    Ok(f.with_unit(Unit::Ratio))
}

/// Unit surface normals `(-dz/dx, -dz/dy, 1) / len` (Horn) as a 3-channel Scalar field.
pub fn normals(src: &Field, out: Region) -> Result<Field, NodeError> {
    let px = out.px;
    map_windows("normals", src, out, FieldKind::Scalar, 3, |w, o| {
        let [gx, gy] = horn(w, px);
        let inv = 1.0 / (gx * gx + gy * gy + 1.0).sqrt();
        o[0] = -gx * inv;
        o[1] = -gy * inv;
        o[2] = inv;
    })
}

/// Zevenbergen-Thorne curvature of channel 0 of `src` on `out` (1/m, positive = concave up).
pub fn curvature(src: &Field, out: Region, kind: Curvature) -> Result<Field, NodeError> {
    let px = out.px;
    map_windows("curvature", src, out, FieldKind::Scalar, 1, |w, o| {
        o[0] = curvature_of(&zt_coeffs(w, px), kind) as f32;
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::hash::hash_unit;

    fn plane(r: Region, a: f64, b: f64) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (a * p.x + b * p.y) as f32
        })
    }

    #[test]
    fn horn_of_a_plane() {
        let px = 2.0;
        let z: Window = [[0.0, 1.0, 2.0], [3.0, 4.0, 5.0], [6.0, 7.0, 8.0]];
        // z = x/px + 3 y/px  ->  dz/dx = 0.5, dz/dy = 1.5
        assert_eq!(horn(&z, px), [0.5, 1.5]);
    }

    #[test]
    fn gradient_slope_normals_of_a_plane() {
        let r = Region::on_grid(2.0, -5, 3, 12, 9);
        let src = plane(r, 0.25, -0.5);
        let g = gradient(&src, r).unwrap();
        let s = slope(&src, r).unwrap();
        let n = normals(&src, r).unwrap();
        let want_s = (0.25f32 * 0.25 + 0.25).sqrt();
        for y in 1..8 {
            for x in 1..11 {
                assert!((g.get(x, y, 0).unwrap() - 0.25).abs() < 1e-5);
                assert!((g.get(x, y, 1).unwrap() + 0.5).abs() < 1e-5);
                assert!((s.get(x, y, 0).unwrap() - want_s).abs() < 1e-5);
                let nz = 1.0 / (1.0 + want_s * want_s).sqrt();
                assert!((n.get(x, y, 2).unwrap() - nz).abs() < 1e-5);
                assert!((n.get(x, y, 0).unwrap() + 0.25 * nz).abs() < 1e-5);
                assert!((n.get(x, y, 1).unwrap() - 0.5 * nz).abs() < 1e-5);
            }
        }
        assert_eq!(g.kind, FieldKind::Vector2);
        assert_eq!(s.unit, Unit::Ratio);
        assert_eq!(n.channels, 3);
    }

    #[test]
    fn zt_is_exact_on_quadratics() {
        // z = a x^2 + b y^2 + c x y + d x + e y around (x0, y0).
        let (a, b, c, d, e) = (0.3, -0.2, 0.15, 1.0, -0.5);
        let px = 0.5;
        let (x0, y0) = (0.7, -0.4);
        let zf = |x: f64, y: f64| a * x * x + b * y * y + c * x * y + d * x + e * y;
        let mut w: Window = [[0.0; 3]; 3];
        for (j, row) in w.iter_mut().enumerate() {
            for (i, v) in row.iter_mut().enumerate() {
                *v = zf(x0 + (i as f64 - 1.0) * px, y0 + (j as f64 - 1.0) * px) as f32;
            }
        }
        let co = zt_coeffs(&w, px);
        let zx = 2.0 * a * x0 + c * y0 + d;
        let zy = 2.0 * b * y0 + c * x0 + e;
        let (zxx, zyy, zxy) = (2.0 * a, 2.0 * b, c);
        let tol = 1e-4;
        assert!((2.0 * co[0] - zxx).abs() < tol);
        assert!((2.0 * co[1] - zyy).abs() < tol);
        assert!((co[2] - zxy).abs() < tol);
        assert!((co[3] - zx).abs() < tol);
        assert!((co[4] - zy).abs() < tol);
        let p = zx * zx + zy * zy;
        let prof = (zxx * zx * zx + 2.0 * zxy * zx * zy + zyy * zy * zy) / p;
        let plan = (zxx * zy * zy - 2.0 * zxy * zx * zy + zyy * zx * zx) / p;
        assert!((curvature_of(&co, Curvature::General) - (zxx + zyy)).abs() < tol);
        assert!((curvature_of(&co, Curvature::Profile) - prof).abs() < 1e-3);
        assert!((curvature_of(&co, Curvature::Plan) - plan).abs() < 1e-3);
        // Flat: no direction, profile and plan are 0.
        let flat = [[1.0f32; 3]; 3];
        let cf = zt_coeffs(&flat, 1.0);
        for k in [Curvature::General, Curvature::Profile, Curvature::Plan] {
            assert_eq!(curvature_of(&cf, k), 0.0);
        }
    }

    #[test]
    fn bowl_is_concave_up() {
        let r = Region::on_grid(1.0, -10, -10, 20, 20);
        let src = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (0.05 * (p.x * p.x + p.y * p.y)) as f32
        });
        let g = curvature(&src, r, Curvature::General).unwrap();
        let pr = curvature(&src, r, Curvature::Profile).unwrap();
        let pl = curvature(&src, r, Curvature::Plan).unwrap();
        for y in 2..18 {
            for x in 2..18 {
                assert!((g.get(x, y, 0).unwrap() - 0.2).abs() < 1e-3);
                assert!((pr.get(x, y, 0).unwrap() - 0.1).abs() < 1e-3);
                assert!((pl.get(x, y, 0).unwrap() - 0.1).abs() < 1e-3);
            }
        }
    }

    #[test]
    fn whole_equals_tiled_with_halo() {
        let whole_out = Region::on_grid(1.5, 7, -3, 64, 48);
        let sr = whole_out.expand_px(HALO_PX);
        let src = Field::from_fn(FieldKind::Height, sr, |x, y, _| {
            100.0 * hash_unit(3, 0, x as i64, y as i64, 0)
        });
        type Op = fn(&Field, Region) -> Result<Field, NodeError>;
        let ops: [Op; 4] = [gradient, slope, normals, |s, o| {
            curvature(s, o, Curvature::Profile)
        }];
        for op in ops {
            let whole = op(&src, whole_out).unwrap();
            for (tx, ty, tw, th) in [(7, -3, 21, 17), (28, 14, 30, 20), (58, 30, 13, 15)] {
                let t = Region::on_grid(1.5, tx, ty, tw, th);
                let tile = op(&src.crop(&t.expand_px(HALO_PX)).unwrap(), t).unwrap();
                assert!(tile.bits_eq(&whole.crop(&t).unwrap()));
            }
        }
    }

    #[test]
    fn grid_mismatch_is_an_error() {
        let f = Field::new(FieldKind::Height, Region::on_grid(1.0, 0, 0, 4, 4));
        assert!(gradient(&f, Region::on_grid(2.0, 0, 0, 4, 4)).is_err());
    }
}
