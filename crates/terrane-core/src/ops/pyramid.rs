//! ops::pyramid: world-aligned box pyramids and residual transfer (plan 2.3).
//!
//! Owner: E0b.
//!
//! Every level of a pyramid lies on the world lattice of its pixel size, so a coarse cell is the
//! same in every tile (the reason for `align_px`). Residual transfer is the `DeltaOf` upsample
//! rule: `out_hi = in_hi + up(out_lo - down(in_hi))`, with `down` an area (box) filter and `up`
//! Catmull-Rom.
//!
//! The loops run in bands of [`par::BAND_ROWS`] output rows through `ops::par` (M0 close); every
//! value is computed by the same code whatever the band or thread, so the bits do not depend on
//! the thread count. A call of at most 32 output rows is one band and runs as one job.

use crate::error::NodeError;
use crate::field::Field;
use crate::ops::par;
use crate::ops::resample::{Filter, resample};
use crate::region::Region;

/// Box downsample by an integer `factor`. The field's region must be aligned to `factor` on the
/// world grid (origin and size multiples of it), else a Contract error.
pub fn downsample(f: &Field, factor: u32) -> Result<Field, NodeError> {
    if factor == 0 {
        return Err(NodeError::Contract("downsample factor 0".into()));
    }
    if !f.region.is_aligned(factor) {
        return Err(NodeError::Contract(format!(
            "downsample by {factor}: region {:?} is not aligned to the world lattice",
            f.region
        )));
    }
    let k = factor as usize;
    let dst = f.region.coarsen(factor);
    let mut out = Field::with_channels(f.kind, dst, f.channels);
    out.unit = f.unit;
    let ch = f.channels as usize;
    let inv = 1.0 / (k * k) as f64;
    let sw = f.region.w as usize;
    let src = f.data();
    let dw = dst.w as usize;
    par::for_rows_mut(&mut out, |rows, od| {
        for (r, y) in rows.enumerate() {
            let y = y as usize;
            for x in 0..dw {
                for c in 0..ch {
                    let mut acc = 0.0f64;
                    for j in 0..k {
                        let row = (y * k + j) * sw;
                        for i in 0..k {
                            acc += src[(row + x * k + i) * ch + c] as f64;
                        }
                    }
                    od[(r * dw + x) * ch + c] = (acc * inv) as f32;
                }
            }
        }
    });
    Ok(out)
}

/// A world-aligned box pyramid: level 0 is the input, level `n` has pixel size `px * 2^n`.
#[derive(Clone, Debug)]
pub struct Pyramid {
    pub levels: Vec<Field>,
}

impl Pyramid {
    /// Build `extra` coarser levels by 2x box filtering. The region must be aligned to `2^extra`.
    pub fn build(f: &Field, extra: u32) -> Result<Pyramid, NodeError> {
        if extra >= 31 {
            return Err(NodeError::Contract("pyramid: too many levels".into()));
        }
        if !f.region.is_aligned(1 << extra) {
            return Err(NodeError::Contract(format!(
                "pyramid: region not aligned to {}",
                1u32 << extra
            )));
        }
        let mut levels = vec![f.clone()];
        for _ in 0..extra {
            let next = downsample(levels.last().unwrap_or(f), 2)?;
            levels.push(next);
        }
        Ok(Pyramid { levels })
    }

    /// Number of levels including level 0.
    pub fn len(&self) -> usize {
        self.levels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    /// Level `i`, `None` outside.
    pub fn level(&self, i: usize) -> Option<&Field> {
        self.levels.get(i)
    }
}

/// Residual transfer (the `DeltaOf` rule): `out_hi = in_hi + up(out_lo - down(in_hi))`, on the
/// region of `in_hi`. `down` is the area average of `in_hi` onto the grid of `out_lo`; `up` is
/// Catmull-Rom back onto `in_hi`'s grid. The result has `out_lo`'s kind and unit.
pub fn residual_transfer(in_hi: &Field, out_lo: &Field) -> Result<Field, NodeError> {
    if in_hi.channels != out_lo.channels {
        return Err(NodeError::Contract(
            "residual transfer: channel counts differ".into(),
        ));
    }
    let down = resample(in_hi, out_lo.region, Filter::Area);
    let mut delta = out_lo.clone();
    let n = delta.region.w as usize * delta.channels as usize;
    par::for_rows_mut(&mut delta, |rows, band| {
        let s = &down.data()[rows.start as usize * n..rows.end as usize * n];
        for (d, s) in band.iter_mut().zip(s) {
            *d -= *s;
        }
    });
    let up = resample(&delta, in_hi.region, Filter::CatmullRom);
    let mut out = Field::with_channels(out_lo.kind, in_hi.region, in_hi.channels);
    out.unit = out_lo.unit;
    let n = in_hi.region.w as usize * in_hi.channels as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        let span = rows.start as usize * n..rows.end as usize * n;
        let (a, b) = (&in_hi.data()[span.clone()], &up.data()[span]);
        for ((o, a), b) in band.iter_mut().zip(a).zip(b) {
            *o = *a + *b;
        }
    });
    Ok(out)
}

/// The coarse region that a residual transfer of `hi` at `factor` reads (helper for planners).
pub fn coarse_region(hi: &Region, factor: u32) -> Region {
    hi.coarsen(factor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;

    #[test]
    fn downsample_box_and_alignment() {
        let f = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(1.0, -4, 4, 4, 4),
            |x, y, _| (x + 4 * y) as f32,
        );
        let d = downsample(&f, 2).unwrap();
        assert_eq!(d.region, Region::on_grid(2.0, -2, 2, 2, 2));
        assert_eq!(d.get(0, 0, 0), Some((0.0 + 1.0 + 4.0 + 5.0) / 4.0));
        assert_eq!(d.get(1, 1, 0), Some((10.0 + 11.0 + 14.0 + 15.0) / 4.0));
        let odd = Field::new(FieldKind::Height, Region::on_grid(1.0, 1, 0, 4, 4));
        assert!(downsample(&odd, 2).is_err());
        assert!(downsample(&f, 0).is_err());
        assert!(downsample(&f, 1).unwrap().bits_eq(&f));
    }

    #[test]
    fn pyramid_levels_tile_invariant() {
        let r = Region::on_grid(1.0, -16, 8, 32, 16);
        let f = Field::from_fn(FieldKind::Scalar, r, |x, y, _| {
            ((x * 7 + y * 13) % 11) as f32
        });
        let p = Pyramid::build(&f, 3).unwrap();
        assert_eq!(p.len(), 4);
        assert!(!p.is_empty());
        assert_eq!(p.level(3).unwrap().region.px, 8.0);
        assert!(p.level(4).is_none());
        // A sub-tile aligned to 8 gives the same coarse cells.
        let sub = f.crop(&Region::on_grid(1.0, -8, 8, 16, 16)).unwrap();
        let q = Pyramid::build(&sub, 3).unwrap();
        let a = q.level(3).unwrap();
        assert!(a.bits_eq(&p.level(3).unwrap().crop(&a.region).unwrap()));
        assert!(Pyramid::build(&f, 5).is_err());
    }

    #[test]
    fn residual_transfer_properties() {
        let hi_r = Region::on_grid(1.0, 0, 0, 32, 32);
        let in_hi = Field::from_fn(FieldKind::Height, hi_r, |x, y, _| {
            ((x * 3 + y * 5) % 7) as f32
        });
        let lo_r = hi_r.coarsen(4);
        // out_lo = down(in_hi) + 2: the result is in_hi + 2 everywhere.
        let mut out_lo = downsample(&in_hi, 4).unwrap();
        out_lo.data_mut().iter_mut().for_each(|v| *v += 2.0);
        assert_eq!(out_lo.region, lo_r);
        let out = residual_transfer(&in_hi, &out_lo).unwrap();
        assert_eq!(out.region, hi_r);
        for (o, i) in out.data().iter().zip(in_hi.data()) {
            assert!((o - (i + 2.0)).abs() < 1e-4);
        }
        // Down of the result equals out_lo (the coarse solution is kept).
        let back = downsample(&out, 4).unwrap();
        for (a, b) in back.data().iter().zip(out_lo.data()) {
            assert!((a - b).abs() < 1e-4);
        }
        assert_eq!(coarse_region(&hi_r, 4), lo_r);
        let col = Field::new(FieldKind::Color, lo_r);
        assert!(residual_transfer(&in_hi, &col).is_err());
    }
}
