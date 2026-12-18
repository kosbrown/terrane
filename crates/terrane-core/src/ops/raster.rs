//! ops::raster: top-down triangle rasteriser with a z-buffer and a layer counter (plan 3.10:
//! Import of meshes, Volume Displace).
//!
//! Owner: E2.
//!
//! Triangles are given in world metres (x east, y north, z up) and sampled at the pixel centres of
//! the output region. Coverage uses edge functions with a **top-left rule** (in the y-up frame of a
//! counter-clockwise triangle: an edge going down, or a horizontal edge going west, owns the
//! points exactly on it), so a pixel centre on an edge shared by two triangles of one sheet is
//! counted once. Each edge function is evaluated with the edge's end points in a canonical order
//! and negated when needed, so the two triangles of a shared edge see exactly opposite values.
//! Triangles seen edge-on (zero area from above) cover nothing.
//!
//! Per pixel the rasteriser keeps the highest z (`top`), the lowest z (`bottom`) and the number of
//! triangles that cover the centre (`layers`: the number of times a vertical line crosses the
//! surface; 2 inside a closed mesh with one overhang-free body, 4 under an overhang). z is the
//! plane of the triangle at the pixel centre. Pixels no triangle covers get `empty` in `top` and
//! `bottom`. Everything is a pure function of the pixel's world centre and the triangle list, so
//! tiles equal whole; work runs in fixed bands of rows with triangles in index order.

use crate::error::NodeError;
use crate::field::{Field, FieldKind, Unit};
use crate::ops::par;
use crate::region::Region;
use glam::{DVec2, DVec3};

/// The rasterised surfaces.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    /// Highest z per pixel (Height).
    pub top: Field,
    /// Lowest z per pixel (Height).
    pub bottom: Field,
    /// Number of covering triangles per pixel (Scalar, count).
    pub layers: Field,
}

/// Edge function `(b - a) x (p - a)` with `a`, `b` in canonical order, negated back.
fn edge(a: DVec2, b: DVec2, p: DVec2) -> f64 {
    let (a, b, s) = if (a.x, a.y) <= (b.x, b.y) {
        (a, b, 1.0)
    } else {
        (b, a, -1.0)
    };
    s * ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x))
}

/// True if the edge from `a` to `b` of a counter-clockwise triangle owns points exactly on it.
fn top_left(a: DVec2, b: DVec2) -> bool {
    let d = b - a;
    d.y < 0.0 || (d.y == 0.0 && d.x < 0.0)
}

struct Prepared {
    v: [DVec3; 3],
    /// Pixel rows (inclusive) and columns (inclusive) of the bounding box inside `out`.
    rows: (u32, u32),
    cols: (u32, u32),
}

/// Rasterise triangles `tris` (indices into `positions`) onto `out`. Errors on an index out of
/// range or a non-finite position.
pub fn rasterize(
    positions: &[DVec3],
    tris: &[[u32; 3]],
    out: Region,
    empty: f32,
) -> Result<Raster, NodeError> {
    if let Some(i) = positions.iter().position(|p| !p.is_finite()) {
        return Err(NodeError::Failed(format!("mesh vertex {i} is not finite")));
    }
    let n = positions.len();
    let [ox, oy] = out.world_px();
    let px = out.px;
    let mut prepared = Vec::with_capacity(tris.len());
    for (ti, t) in tris.iter().enumerate() {
        if t.iter().any(|&i| i as usize >= n) {
            return Err(NodeError::Failed(format!(
                "triangle {ti} refers to a vertex past {n}"
            )));
        }
        let v = [
            positions[t[0] as usize],
            positions[t[1] as usize],
            positions[t[2] as usize],
        ];
        let lo = v[0].min(v[1]).min(v[2]);
        let hi = v[0].max(v[1]).max(v[2]);
        // Pixel centre (x + 0.5) * px inside [lo, hi]: x in ceil(lo/px - 0.5) ..= floor(hi/px - 0.5).
        let span = |l: f64, h: f64, o: i64, len: u32| -> Option<(u32, u32)> {
            let a = ((l / px - 0.5).ceil() as i64 - o).max(0);
            let b = ((h / px - 0.5).floor() as i64 - o).min(len as i64 - 1);
            (a <= b).then_some((a as u32, b as u32))
        };
        let (Some(cols), Some(rows)) = (span(lo.x, hi.x, ox, out.w), span(lo.y, hi.y, oy, out.h))
        else {
            continue;
        };
        prepared.push(Prepared { v, rows, cols });
    }
    // Bin triangles into bands of rows, in index order.
    let nb = par::band_count(out.h) as usize;
    let mut bins: Vec<Vec<u32>> = vec![Vec::new(); nb];
    for (i, p) in prepared.iter().enumerate() {
        let b0 = (p.rows.0 / par::BAND_ROWS) as usize;
        let b1 = (p.rows.1 / par::BAND_ROWS) as usize;
        for bin in &mut bins[b0..=b1.min(nb.saturating_sub(1))] {
            bin.push(i as u32);
        }
    }
    let mut top = Field::filled(FieldKind::Height, out, f32::NEG_INFINITY);
    let mut bottom = Field::filled(FieldKind::Height, out, f32::INFINITY);
    let mut layers = Field::new(FieldKind::Scalar, out).with_unit(Unit::Count);
    let w = out.w as usize;
    {
        let mut outs = [&mut top, &mut bottom, &mut layers];
        par::for_rows_mut_n(&mut outs, |rows, bands| {
            let band = (rows.start / par::BAND_ROWS) as usize;
            let y0 = rows.start;
            for &ti in &bins[band] {
                let t = &prepared[ti as usize];
                let p2 = [t.v[0].truncate(), t.v[1].truncate(), t.v[2].truncate()];
                let area = edge(p2[0], p2[1], p2[2]);
                if area == 0.0 {
                    continue;
                }
                // Make the triangle counter-clockwise.
                let (a, b, c, za, zb, zc) = if area > 0.0 {
                    (p2[0], p2[1], p2[2], t.v[0].z, t.v[1].z, t.v[2].z)
                } else {
                    (p2[0], p2[2], p2[1], t.v[0].z, t.v[2].z, t.v[1].z)
                };
                let area = area.abs();
                let tl = [top_left(b, c), top_left(c, a), top_left(a, b)];
                let ylo = t.rows.0.max(rows.start);
                let yhi = t.rows.1.min(rows.end - 1);
                for y in ylo..=yhi {
                    let cy = (oy + y as i64) as f64 * px + 0.5 * px;
                    let row = (y - y0) as usize * w;
                    for x in t.cols.0..=t.cols.1 {
                        let p = DVec2::new((ox + x as i64) as f64 * px + 0.5 * px, cy);
                        let e = [edge(b, c, p), edge(c, a, p), edge(a, b, p)];
                        let inside = e
                            .iter()
                            .zip(tl)
                            .all(|(&ei, own)| ei > 0.0 || (ei == 0.0 && own));
                        if !inside {
                            continue;
                        }
                        let z = ((e[0] * za + e[1] * zb + e[2] * zc) / area) as f32;
                        let i = row + x as usize;
                        bands[0][i] = bands[0][i].max(z);
                        bands[1][i] = bands[1][i].min(z);
                        bands[2][i] += 1.0;
                    }
                }
            }
        });
    }
    for (i, &count) in layers.data().iter().enumerate() {
        if count == 0.0 {
            top.data_mut()[i] = empty;
            bottom.data_mut()[i] = empty;
        }
    }
    Ok(Raster {
        top,
        bottom,
        layers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit pyramid: square base [-1, 1]^2 at z = 0, apex (0, 0, 1); with `base` also the two
    /// base triangles, so the mesh is closed.
    fn pyramid(base: bool) -> (Vec<DVec3>, Vec<[u32; 3]>) {
        let p = vec![
            DVec3::new(-1.0, -1.0, 0.0),
            DVec3::new(1.0, -1.0, 0.0),
            DVec3::new(1.0, 1.0, 0.0),
            DVec3::new(-1.0, 1.0, 0.0),
            DVec3::new(0.0, 0.0, 1.0),
        ];
        let mut t = vec![[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]];
        if base {
            t.push([0, 2, 1]);
            t.push([0, 3, 2]);
        }
        (p, t)
    }

    #[test]
    fn unit_pyramid_within_half_a_pixel() {
        let n = 64u32;
        let px = 2.0 / n as f64;
        let r = Region::on_grid(px, -(n as i64) / 2, -(n as i64) / 2, n, n);
        let (p, t) = pyramid(true);
        let ras = rasterize(&p, &t, r, -9.0).unwrap();
        for y in 0..n {
            for x in 0..n {
                let c = r.pixel_center(x as i64, y as i64);
                let want = 1.0 - c.x.abs().max(c.y.abs());
                let got = ras.top.get(x, y, 0).unwrap() as f64;
                assert!((got - want).abs() <= 0.5 * px, "({x},{y}) {got} vs {want}");
                assert_eq!(ras.bottom.get(x, y, 0), Some(0.0));
                // Every centre (also those on the diagonal edges) is covered exactly once by
                // the sides and once by the base.
                assert_eq!(ras.layers.get(x, y, 0), Some(2.0), "({x},{y})");
            }
        }
        assert_eq!(ras.layers.unit, Unit::Count);
    }

    #[test]
    fn empty_pixels_and_orientation() {
        let r = Region::on_grid(0.5, -6, -6, 12, 12);
        let (p, mut t) = pyramid(false);
        // Flip the winding of one face: coverage must not change.
        t[0] = [4, 1, 0];
        let ras = rasterize(&p, &t, r, -1.0).unwrap();
        for y in 0..12 {
            for x in 0..12 {
                let c = r.pixel_center(x as i64, y as i64);
                let inside = c.x.abs() < 1.0 && c.y.abs() < 1.0;
                let l = ras.layers.get(x, y, 0).unwrap();
                assert_eq!(l, if inside { 1.0 } else { 0.0 });
                if !inside {
                    assert_eq!(ras.top.get(x, y, 0), Some(-1.0));
                    assert_eq!(ras.bottom.get(x, y, 0), Some(-1.0));
                }
            }
        }
    }

    #[test]
    fn overhang_counts_four_layers() {
        // Two stacked closed slabs give four crossings where they overlap.
        let mut p = Vec::new();
        let mut t = Vec::new();
        for (z0, z1) in [(0.0, 1.0), (2.0, 3.0)] {
            let b = p.len() as u32;
            for z in [z0, z1] {
                p.push(DVec3::new(0.0, 0.0, z));
                p.push(DVec3::new(4.0, 0.0, z));
                p.push(DVec3::new(4.0, 4.0, z));
                p.push(DVec3::new(0.0, 4.0, z));
            }
            t.extend([[b, b + 1, b + 2], [b, b + 2, b + 3]]);
            t.extend([[b + 4, b + 6, b + 5], [b + 4, b + 7, b + 6]]);
        }
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let ras = rasterize(&p, &t, r, 0.0).unwrap();
        assert!(ras.layers.data().iter().all(|&v| v == 4.0));
        assert!(ras.top.data().iter().all(|&v| v == 3.0));
        assert!(ras.bottom.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn whole_equals_tiled() {
        let (p, t) = pyramid(true);
        let px = 2.0 / 50.0;
        let r = Region::on_grid(px, -30, -28, 61, 57);
        let whole = rasterize(&p, &t, r, -5.0).unwrap();
        for (tx, ty, tw, th) in [(-30, -28, 21, 19), (-9, -9, 30, 33), (21, 24, 10, 5)] {
            let tr = Region::on_grid(px, tx, ty, tw, th);
            let tile = rasterize(&p, &t, tr, -5.0).unwrap();
            assert!(tile.top.bits_eq(&whole.top.crop(&tr).unwrap()));
            assert!(tile.bottom.bits_eq(&whole.bottom.crop(&tr).unwrap()));
            assert!(tile.layers.bits_eq(&whole.layers.crop(&tr).unwrap()));
        }
    }

    #[test]
    fn bad_input_is_an_error() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let p = vec![DVec3::ZERO, DVec3::X, DVec3::Y];
        assert!(rasterize(&p, &[[0, 1, 3]], r, 0.0).is_err());
        let q = vec![DVec3::ZERO, DVec3::X, DVec3::new(f64::NAN, 0.0, 0.0)];
        assert!(rasterize(&q, &[[0, 1, 2]], r, 0.0).is_err());
        // Edge-on triangle covers nothing.
        let e = vec![
            DVec3::ZERO,
            DVec3::new(4.0, 4.0, 0.0),
            DVec3::new(2.0, 2.0, 5.0),
        ];
        let ras = rasterize(&e, &[[0, 1, 2]], r, 0.0).unwrap();
        assert!(ras.layers.data().iter().all(|&v| v == 0.0));
    }

    #[test]
    fn edge_function_is_antisymmetric() {
        let a = DVec2::new(0.1, 0.7);
        let b = DVec2::new(3.3, -1.9);
        let p = DVec2::new(1.7, 0.2);
        assert_eq!(edge(a, b, p), -edge(b, a, p));
        assert!(top_left(DVec2::new(0.0, 1.0), DVec2::ZERO));
        assert!(top_left(DVec2::new(1.0, 0.0), DVec2::ZERO));
        assert!(!top_left(DVec2::ZERO, DVec2::new(1.0, 0.0)));
    }
}
