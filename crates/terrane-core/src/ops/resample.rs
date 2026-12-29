//! ops::resample: sampling and resampling of fields between world grids (plan 2.3 `Upsample`).
//!
//! Owner: E0b.
//!
//! All functions work in world coordinates: a destination pixel takes the source values at the
//! same world position, so results do not depend on how a request is cut into tiles. Outside the
//! source the edge value is repeated. Separable two-pass filters with f64 accumulation in a fixed
//! order. Both passes run in bands of [`par::BAND_ROWS`] rows through `ops::par` (M0 close): every
//! value is computed by the same code from the same inputs whatever the band or thread, so the
//! result has the same bits for every thread count (and as the single-threaded code before). A
//! call of at most 32 rows is one band and runs as one job.

use crate::error::NodeError;
use crate::field::Field;
use crate::ops::par;
use crate::region::Region;
use crate::spec::Upsample;
use glam::DVec2;

/// Resampling filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Nearest source pixel (id maps).
    Nearest,
    /// Bilinear.
    Bilinear,
    /// Catmull-Rom bicubic (the `Smooth` rule going up).
    CatmullRom,
    /// Exact area average of the source pixels under each destination pixel (the `Smooth` rule
    /// going down; a box filter for integer ratios).
    Area,
}

/// Catmull-Rom weights for the taps at offsets -1, 0, 1, 2 and fraction `t` in `[0, 1)`.
pub fn catmull_rom_weights(t: f64) -> [f64; 4] {
    let t2 = t * t;
    let t3 = t2 * t;
    [
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    ]
}

/// Taps (source index, weight) per destination index along one axis.
fn axis_taps(
    filter: Filter,
    s0: i64,
    ps: f64,
    n_src: u32,
    d0: i64,
    pd: f64,
    n_dst: u32,
) -> Vec<Vec<(u32, f64)>> {
    let last = n_src as i64 - 1;
    let cl = |i: i64| i.clamp(0, last) as u32;
    let ratio = pd / ps;
    (0..n_dst as i64)
        .map(|i| {
            // Destination pixel centre in source pixel coordinates (0 = centre of source pixel 0).
            let u = ((d0 + i) as f64 + 0.5) * ratio - s0 as f64 - 0.5;
            match filter {
                Filter::Nearest => vec![(cl((u + 0.5).floor() as i64), 1.0)],
                Filter::Bilinear => {
                    let i0 = u.floor();
                    let t = u - i0;
                    vec![(cl(i0 as i64), 1.0 - t), (cl(i0 as i64 + 1), t)]
                }
                Filter::CatmullRom => {
                    let i0 = u.floor();
                    let w = catmull_rom_weights(u - i0);
                    (0..4)
                        .map(|k| (cl(i0 as i64 - 1 + k as i64), w[k]))
                        .collect()
                }
                Filter::Area => {
                    let a = (d0 + i) as f64 * ratio - s0 as f64;
                    let b = a + ratio;
                    let mut taps = Vec::new();
                    let mut j = a.floor() as i64;
                    while (j as f64) < b {
                        let ov = (b.min(j as f64 + 1.0) - a.max(j as f64)).max(0.0);
                        if ov > 0.0 {
                            taps.push((cl(j), ov / ratio));
                        }
                        j += 1;
                    }
                    taps
                }
            }
        })
        .collect()
}

/// Resample `src` onto `dst` with `filter`. Keeps kind, channels and unit.
pub fn resample(src: &Field, dst: Region, filter: Filter) -> Field {
    let mut out = Field::with_channels(src.kind, dst, src.channels);
    out.unit = src.unit;
    if src.region.is_empty() || dst.is_empty() {
        return out;
    }
    let [sx, sy] = src.region.world_px();
    let [dx, dy] = dst.world_px();
    let ps = src.region.px;
    // World pixel indices of dst expressed on its own grid; the ratio handles different sizes.
    let tx = axis_taps(filter, sx, ps, src.region.w, dx, dst.px, dst.w);
    let ty = axis_taps(filter, sy, ps, src.region.h, dy, dst.px, dst.h);
    let ch = src.channels as usize;
    let dw = dst.w as usize;
    let drow = dw * ch;
    // Horizontal pass: every source row onto the destination columns, one f64 buffer per band of
    // source rows (band `b` holds rows `32 b ..`).
    let srow = src.region.w as usize * ch;
    let sd = src.data();
    let tmp: Vec<Vec<f64>> =
        par::map_chunks(src.region.h as usize, par::BAND_ROWS as usize, |rows| {
            let mut band = vec![0.0f64; rows.len() * drow];
            for (k, y) in rows.enumerate() {
                let row = &sd[y * srow..(y + 1) * srow];
                let o = &mut band[k * drow..(k + 1) * drow];
                for (x, taps) in tx.iter().enumerate() {
                    for c in 0..ch {
                        let mut acc = 0.0f64;
                        for &(i, w) in taps {
                            acc += w * row[i as usize * ch + c] as f64;
                        }
                        o[x * ch + c] = acc;
                    }
                }
            }
            band
        });
    let band = par::BAND_ROWS as usize;
    let tmp_row = |j: u32| {
        let j = j as usize;
        let b = &tmp[j / band];
        &b[(j % band) * drow..(j % band + 1) * drow]
    };
    // Vertical pass, in bands of destination rows. Each value sums its taps in tap order starting
    // from 0.0 (the row accumulator only changes the loop nest, not the order of the additions).
    par::for_rows_mut(&mut out, |rows, od| {
        let mut acc = vec![0.0f64; drow];
        for (k, y) in rows.enumerate() {
            acc.fill(0.0);
            for &(j, w) in &ty[y as usize] {
                for (a, &t) in acc.iter_mut().zip(tmp_row(j)) {
                    *a += w * t;
                }
            }
            for (v, &a) in od[k * drow..(k + 1) * drow].iter_mut().zip(&acc) {
                *v = a as f32;
            }
        }
    });
    out
}

/// The `Smooth` rule: Catmull-Rom when `dst` is finer than `src`, area average when it is coarser,
/// nearest (an exact copy) on the same grid.
pub fn resample_smooth(src: &Field, dst: Region) -> Field {
    let f = if dst.px < src.region.px {
        Filter::CatmullRom
    } else if dst.px > src.region.px {
        Filter::Area
    } else {
        Filter::Nearest
    };
    resample(src, dst, f)
}

/// Bring a coarse output onto `dst` by its [`Upsample`] rule. `delta_input` is the named input of
/// `Upsample::DeltaOf` at full resolution, covering `dst`.
pub fn upsample(
    coarse: &Field,
    dst: Region,
    rule: Upsample,
    delta_input: Option<&Field>,
) -> Result<Field, NodeError> {
    match rule {
        Upsample::Smooth => Ok(resample_smooth(coarse, dst)),
        Upsample::SmoothFromZero => {
            let mut out = resample_smooth(coarse, dst);
            for v in out.data_mut() {
                *v = v.max(0.0);
            }
            Ok(out)
        }
        Upsample::Nearest => Ok(resample(coarse, dst, Filter::Nearest)),
        Upsample::DeltaOf(id) => {
            let hi = delta_input.ok_or_else(|| NodeError::MissingInput(id.to_string()))?;
            if hi.region == dst {
                return crate::ops::pyramid::residual_transfer(hi, coarse);
            }
            if !hi.region.contains_region(&dst) {
                return Err(NodeError::Contract(format!(
                    "DeltaOf(`{id}`): input region {:?} does not cover {dst:?}",
                    hi.region
                )));
            }
            // The transfer runs on the whole input and is cut afterwards: `down(in_hi)` of the
            // coarse cells under the Catmull-Rom taps near `dst`'s border then reads real input
            // pixels instead of edge-clamped ones, so the result does not depend on how a request
            // is cut into tiles once the input carries a margin (see `delta_margin_region`).
            crate::ops::pyramid::residual_transfer(
                &hi.crop(&delta_cover(&hi.region, coarse, &dst))?,
                coarse,
            )?
            .crop(&dst)
        }
    }
}

/// Coarse cells of margin around `dst` that a `DeltaOf` transfer reads (Catmull-Rom: 2 taps).
pub const DELTA_MARGIN_COARSE_PX: u32 = 2;

/// The region on `dst`'s grid that a `DeltaOf` transfer from a coarse grid of pixel size
/// `coarse_px` onto `dst` needs from its input to be independent of tiling: every fine pixel of
/// the coarse cells that cover `dst` plus [`DELTA_MARGIN_COARSE_PX`] cells on every side.
/// Planners request the `DeltaOf` input on this region (or a larger one).
pub fn delta_margin_region(dst: &Region, coarse_px: f64) -> Region {
    if coarse_px.is_nan() || coarse_px <= dst.px || dst.is_empty() {
        return *dst;
    }
    let c = grid_cover(dst, coarse_px).expand_px(DELTA_MARGIN_COARSE_PX);
    grid_cover(&c, dst.px)
}

/// The part of `hi` that the transfer onto `dst` uses: `hi` cut to the margin region (keeps the
/// work bounded when the input is much bigger than `dst`, e.g. a whole-world input).
fn delta_cover(hi: &Region, coarse: &Field, dst: &Region) -> Region {
    let m = delta_margin_region(dst, coarse.region.px);
    hi.intersect(&m).unwrap_or(*dst)
}

/// The smallest region on the world grid of pixel size `px` that covers `r`'s rectangle.
fn grid_cover(r: &Region, px: f64) -> Region {
    const EPS: f64 = crate::region::PX_RATIO_EPS;
    let rect = r.rect();
    let x0 = (rect.min.x / px + EPS).floor() as i64;
    let y0 = (rect.min.y / px + EPS).floor() as i64;
    let x1 = (rect.max.x / px - EPS).ceil() as i64;
    let y1 = (rect.max.y / px - EPS).ceil() as i64;
    Region::on_grid(px, x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
}

/// Value of channel `c` of the pixel nearest to world point `p` (edge-clamped).
pub fn sample_nearest(f: &Field, p: DVec2, c: u8) -> f32 {
    let [ix, iy] = f.region.world_px();
    let x = (p.x / f.region.px).floor() as i64 - ix;
    let y = (p.y / f.region.px).floor() as i64 - iy;
    f.get_clamped(x, y, c)
}

/// Bilinear value of channel `c` at world point `p` (edge-clamped).
pub fn sample_bilinear(f: &Field, p: DVec2, c: u8) -> f32 {
    let [ix, iy] = f.region.world_px();
    let u = p.x / f.region.px - ix as f64 - 0.5;
    let v = p.y / f.region.px - iy as f64 - 0.5;
    let (x0, y0) = (u.floor(), v.floor());
    let (tx, ty) = (u - x0, v - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let g = |x, y| f.get_clamped(x, y, c) as f64;
    let a = g(x0, y0) * (1.0 - tx) + g(x0 + 1, y0) * tx;
    let b = g(x0, y0 + 1) * (1.0 - tx) + g(x0 + 1, y0 + 1) * tx;
    (a * (1.0 - ty) + b * ty) as f32
}

/// Catmull-Rom value of channel `c` at world point `p` (edge-clamped).
pub fn sample_bicubic(f: &Field, p: DVec2, c: u8) -> f32 {
    let [ix, iy] = f.region.world_px();
    let u = p.x / f.region.px - ix as f64 - 0.5;
    let v = p.y / f.region.px - iy as f64 - 0.5;
    let (x0, y0) = (u.floor(), v.floor());
    let wx = catmull_rom_weights(u - x0);
    let wy = catmull_rom_weights(v - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let mut acc = 0.0f64;
    for (j, wyj) in wy.iter().enumerate() {
        let mut row = 0.0f64;
        for (i, wxi) in wx.iter().enumerate() {
            row += wxi * f.get_clamped(x0 - 1 + i as i64, y0 - 1 + j as i64, c) as f64;
        }
        acc += wyj * row;
    }
    acc as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;

    fn ramp(r: Region) -> Field {
        // f = world x + 2 * world y at pixel centres (a linear function).
        Field::from_fn(FieldKind::Scalar, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (p.x + 2.0 * p.y) as f32
        })
    }

    #[test]
    fn weights_sum_to_one() {
        for t in [0.0, 0.25, 0.5, 0.9] {
            let w = catmull_rom_weights(t);
            assert!((w.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        }
        assert_eq!(catmull_rom_weights(0.0), [0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn same_grid_is_exact_copy() {
        let src = ramp(Region::on_grid(1.0, -3, 2, 8, 8));
        let dst = Region::on_grid(1.0, -1, 3, 4, 4);
        for f in [
            Filter::Nearest,
            Filter::Bilinear,
            Filter::CatmullRom,
            Filter::Area,
        ] {
            let out = resample(&src, dst, f);
            assert!(out.bits_eq(&src.crop(&dst).unwrap()), "{f:?}");
        }
        assert!(resample_smooth(&src, dst).bits_eq(&src.crop(&dst).unwrap()));
    }

    #[test]
    fn area_down_is_box_mean() {
        let src = ramp(Region::on_grid(1.0, 0, 0, 8, 8));
        let dst = Region::on_grid(2.0, 0, 0, 4, 4);
        let out = resample_smooth(&src, dst);
        for y in 0..4 {
            for x in 0..4 {
                let m = (0..2)
                    .flat_map(|j| (0..2).map(move |i| (i, j)))
                    .map(|(i, j)| src.get(2 * x + i, 2 * y + j, 0).unwrap() as f64)
                    .sum::<f64>()
                    / 4.0;
                assert_eq!(out.get(x, y, 0).unwrap(), m as f32);
            }
        }
        // A non-integer ratio keeps the mean of a constant.
        let c = Field::filled(FieldKind::Mask, Region::on_grid(1.0, 0, 0, 9, 9), 0.75);
        let o = resample(&c, Region::on_grid(3.0 / 2.0, 0, 0, 6, 6), Filter::Area);
        assert!(o.data().iter().all(|&v| (v - 0.75).abs() < 1e-6));
    }

    #[test]
    fn catmull_rom_reproduces_linear_inside() {
        let src = ramp(Region::on_grid(4.0, 0, 0, 16, 16));
        let dst = Region::on_grid(1.0, 8, 8, 40, 40); // well inside the source (no edge clamp)
        let out = resample_smooth(&src, dst);
        let exact = ramp(dst);
        for (a, b) in out.data().iter().zip(exact.data()) {
            assert!((a - b).abs() < 1e-3, "{a} {b}");
        }
        let bl = resample(&src, dst, Filter::Bilinear);
        for (a, b) in bl.data().iter().zip(exact.data()) {
            assert!((a - b).abs() < 1e-3);
        }
    }

    #[test]
    fn tiled_equals_whole() {
        let src = ramp(Region::on_grid(4.0, -5, 3, 20, 20));
        let whole = resample(
            &src,
            Region::on_grid(1.0, -17, 13, 60, 60),
            Filter::CatmullRom,
        );
        let tile = resample(
            &src,
            Region::on_grid(1.0, 3, 21, 13, 17),
            Filter::CatmullRom,
        );
        assert!(tile.bits_eq(&whole.crop(&tile.region).unwrap()));
    }

    #[test]
    fn point_samplers() {
        let src = ramp(Region::on_grid(1.0, 0, 0, 8, 8));
        let p = DVec2::new(3.5, 4.5); // centre of pixel (3, 4)
        assert_eq!(sample_nearest(&src, p, 0), src.get(3, 4, 0).unwrap());
        assert!((sample_bilinear(&src, DVec2::new(4.0, 4.0), 0) - 12.0).abs() < 1e-5);
        assert!((sample_bicubic(&src, DVec2::new(4.0, 4.0), 0) - 12.0).abs() < 1e-4);
        // Edge clamp far outside.
        assert_eq!(
            sample_nearest(&src, DVec2::new(-100.0, -100.0), 0),
            src.get(0, 0, 0).unwrap()
        );
    }

    #[test]
    fn upsample_rules() {
        let coarse = Field::filled(FieldKind::Height, Region::on_grid(4.0, 0, 0, 4, 4), 10.0);
        let dst = Region::on_grid(1.0, 2, 2, 8, 8);
        let s = upsample(&coarse, dst, Upsample::Smooth, None).unwrap();
        assert!(s.data().iter().all(|&v| (v - 10.0).abs() < 1e-5));
        let n = upsample(&coarse, dst, Upsample::Nearest, None).unwrap();
        assert!(n.data().iter().all(|&v| v == 10.0));
        assert!(upsample(&coarse, dst, Upsample::DeltaOf("height"), None).is_err());
        let hi = Field::filled(FieldKind::Height, Region::on_grid(1.0, 0, 0, 16, 16), 3.0);
        let d = upsample(&coarse, dst, Upsample::DeltaOf("height"), Some(&hi)).unwrap();
        assert_eq!(d.region, dst);
        assert!(d.data().iter().all(|&v| (v - 10.0).abs() < 1e-5));
        // An input that does not cover dst is a contract error, not a panic.
        let small = Field::filled(FieldKind::Height, Region::on_grid(1.0, 3, 3, 4, 4), 3.0);
        assert!(upsample(&coarse, dst, Upsample::DeltaOf("height"), Some(&small)).is_err());
    }

    #[test]
    fn delta_margin_region_covers_the_taps() {
        let dst = Region::on_grid(1.0, 5, 6, 7, 3);
        let m = delta_margin_region(&dst, 4.0);
        // Coarse cover of dst: cells 1..3 x 1..3; plus 2 cells: -1..5 x -1..5; refined: -4..20.
        assert_eq!(m, Region::on_grid(1.0, -4, -4, 24, 24));
        assert!(m.contains_region(&dst));
        assert_eq!(delta_margin_region(&dst, 1.0), dst);
        assert_eq!(delta_margin_region(&dst, 0.5), dst);
    }

    /// A tile of a residual transfer equals the same pixels of a bigger request when the input
    /// carries the margin (the planners request it on `delta_margin_region`).
    #[test]
    fn delta_of_is_tile_invariant_with_margin() {
        let coarse = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(4.0, -4, -4, 24, 24),
            |x, y, _| ((x * 7 + y * 13) % 5) as f32,
        );
        let hi_r = Region::on_grid(1.0, -16, -16, 96, 96);
        let hi = Field::from_fn(FieldKind::Height, hi_r, |x, y, _| {
            ((x * 3 + y * 5) % 11) as f32
        });
        let whole_r = Region::on_grid(1.0, 0, 0, 64, 64);
        let whole = upsample(&coarse, whole_r, Upsample::DeltaOf("h"), Some(&hi)).unwrap();
        for tile in [
            Region::on_grid(1.0, 0, 0, 16, 16),
            Region::on_grid(1.0, 13, 21, 9, 17),
            Region::on_grid(1.0, 47, 50, 17, 14),
        ] {
            let need = delta_margin_region(&tile, 4.0);
            let t_in = hi.crop(&need).unwrap();
            let t = upsample(&coarse, tile, Upsample::DeltaOf("h"), Some(&t_in)).unwrap();
            assert!(t.bits_eq(&whole.crop(&tile).unwrap()), "{tile:?}");
        }
    }
}
