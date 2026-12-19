//! Max pyramid (maximum mipmaps) on the world pixel lattice (plan 2.6).
//!
//! Owner: L1.
//!
//! Level 0 is the input field. Cell `(cx, cy)` of level `l` covers the world pixels
//! `cx * 2^l .. (cx + 1) * 2^l` (and the same in y) of the input's pixel grid and holds the
//! maximum of the covered pixels that lie inside the input. Because the cells sit on the world
//! lattice, not on the field's corner, a cell that lies fully inside two different fields (a tile
//! and the whole image) has the same value in both: this is what keeps the horizon scan tile
//! invariant. [`MaxPyramid::full_cell`] says whether a cell is fully covered; the horizon scan
//! only reads fully covered cells, and the picker treats missing pixels as "no surface".
//!
//! Non-finite heights count as "no surface" (`-inf`) in the maximum.
//!
//! The levels are built with `ops::par::for_rows_mut` (bands of output rows); each value is the
//! maximum of a fixed set of inputs, so the bits do not depend on the thread count.

use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::par;
use terrane_core::region::Region;

/// A world-aligned maximum pyramid over one channel of a field.
#[derive(Clone, Debug)]
pub struct MaxPyramid {
    /// Region of level 0 (the input field's region).
    base: Region,
    /// `levels[l]` has region `base.coarsen(2^l)`; one channel.
    levels: Vec<Field>,
}

impl MaxPyramid {
    /// Builds every level until one has at most 2 x 2 cells (a range that straddles a lattice
    /// line of every level never shrinks to one cell; at most 31 levels above the base).
    /// Channel `c` of `f` is used. Errors: empty field, or `c` out of range.
    pub fn build(f: &Field, c: u8) -> Result<MaxPyramid, NodeError> {
        Self::build_levels(f, c, u32::MAX)
    }

    /// Builds at most `max_extra` levels above level 0 (stops early once a level is one cell).
    pub fn build_levels(f: &Field, c: u8, max_extra: u32) -> Result<MaxPyramid, NodeError> {
        if f.region.is_empty() {
            return Err(NodeError::Contract("max pyramid: empty field".into()));
        }
        if c >= f.channels {
            return Err(NodeError::Contract(format!(
                "max pyramid: channel {c} of a {}-channel field",
                f.channels
            )));
        }
        let ch = f.channels as usize;
        let mut l0 = Field::new(FieldKind::Scalar, f.region);
        l0.unit = f.unit;
        let src = f.data();
        let w = f.region.w as usize;
        par::for_rows_mut(&mut l0, |rows, band| {
            let start = rows.start as usize * w;
            for (i, o) in band.iter_mut().enumerate() {
                let v = src[(start + i) * ch + c as usize];
                *o = if v.is_finite() { v } else { f32::NEG_INFINITY };
            }
        });
        let mut levels = vec![l0];
        let mut extra = 0u32;
        while extra < max_extra.min(31) {
            let prev = &levels[levels.len() - 1];
            if prev.region.w <= 2 && prev.region.h <= 2 && levels.len() > 1 {
                break;
            }
            let next = max_down2(prev);
            let stop = next.region.w <= 1 && next.region.h <= 1;
            levels.push(next);
            extra += 1;
            if stop {
                break;
            }
        }
        Ok(MaxPyramid {
            base: f.region,
            levels,
        })
    }

    /// Region of level 0.
    pub fn base(&self) -> Region {
        self.base
    }

    /// Number of levels, level 0 included.
    pub fn len(&self) -> usize {
        self.levels.len()
    }

    /// Always false: a pyramid has at least level 0.
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    /// Level `l` (one channel), `None` above the top.
    pub fn level(&self, l: usize) -> Option<&Field> {
        self.levels.get(l)
    }

    /// The maximum of the whole input (`-inf` if no value is finite).
    pub fn global_max(&self) -> f32 {
        self.levels
            .last()
            .map(|f| f.data().iter().fold(f32::NEG_INFINITY, |a, &b| a.max(b)))
            .unwrap_or(f32::NEG_INFINITY)
    }

    /// The value of world cell `(cx, cy)` of level `l` (cell indices on the world lattice of
    /// cell size `2^l` base pixels). `None` outside the level or above the top.
    #[inline]
    pub fn cell_max(&self, l: usize, cx: i64, cy: i64) -> Option<f32> {
        let f = self.levels.get(l)?;
        let [ox, oy] = f.region.world_px();
        let x = cx - ox;
        let y = cy - oy;
        if x < 0 || y < 0 || x >= f.region.w as i64 || y >= f.region.h as i64 {
            return None;
        }
        Some(f.data()[y as usize * f.region.w as usize + x as usize])
    }

    /// True if world cell `(cx, cy)` of level `l` lies fully inside the base region, so its value
    /// is the same in every field that contains it.
    #[inline]
    pub fn full_cell(&self, l: usize, cx: i64, cy: i64) -> bool {
        if l >= self.levels.len() || l >= 63 {
            return false;
        }
        let s = 1i64 << l;
        let [bx, by] = self.base.world_px();
        cx * s >= bx
            && cy * s >= by
            && (cx + 1) * s <= bx + self.base.w as i64
            && (cy + 1) * s <= by + self.base.h as i64
    }

    /// The value of the level-`l` cell that contains world pixel `(wx, wy)` of the base grid, only
    /// if that cell is fully covered ([`MaxPyramid::full_cell`]).
    #[inline]
    pub fn sample_full(&self, l: usize, wx: i64, wy: i64) -> Option<f32> {
        let cx = wx >> l.min(62);
        let cy = wy >> l.min(62);
        if !self.full_cell(l, cx, cy) {
            return None;
        }
        self.cell_max(l, cx, cy)
    }
}

/// One 2x max reduction on the world lattice (cells outside `prev` are skipped).
fn max_down2(prev: &Field) -> Field {
    let dst = prev.region.coarsen(2);
    let mut out = Field::new(FieldKind::Scalar, dst);
    out.unit = prev.unit;
    let [px0, py0] = prev.region.world_px();
    let [dx0, dy0] = dst.world_px();
    let pw = prev.region.w as i64;
    let ph = prev.region.h as i64;
    let dw = dst.w as usize;
    let src = prev.data();
    par::for_rows_mut(&mut out, |rows, band| {
        for (r, y) in rows.enumerate() {
            let cy = dy0 + y as i64;
            for x in 0..dw {
                let cx = dx0 + x as i64;
                let mut m = f32::NEG_INFINITY;
                for j in 0..2 {
                    let sy = cy * 2 + j - py0;
                    if sy < 0 || sy >= ph {
                        continue;
                    }
                    for i in 0..2 {
                        let sx = cx * 2 + i - px0;
                        if sx < 0 || sx >= pw {
                            continue;
                        }
                        m = m.max(src[sy as usize * pw as usize + sx as usize]);
                    }
                }
                band[r * dw + x] = m;
            }
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ramp(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| (x * 7 + y * 13 % 11) as f32)
    }

    fn brute(f: &Field, l: usize, cx: i64, cy: i64) -> f32 {
        let s = 1i64 << l;
        let [bx, by] = f.region.world_px();
        let mut m = f32::NEG_INFINITY;
        for wy in cy * s..(cy + 1) * s {
            for wx in cx * s..(cx + 1) * s {
                let (x, y) = (wx - bx, wy - by);
                if x >= 0 && y >= 0 && x < f.region.w as i64 && y < f.region.h as i64 {
                    m = m.max(f.get(x as u32, y as u32, 0).unwrap_or(f32::NEG_INFINITY));
                }
            }
        }
        m
    }

    #[test]
    fn levels_are_brute_force_maxima_at_odd_offsets() {
        let r = Region::on_grid(2.0, -13, 7, 37, 23);
        let f = ramp(r);
        let p = MaxPyramid::build(&f, 0).unwrap();
        assert_eq!(p.base(), r);
        assert!(!p.is_empty());
        let top = p.level(p.len() - 1).unwrap();
        assert!(top.region.w <= 2 && top.region.h <= 2);
        for l in 0..p.len() {
            let lv = p.level(l).unwrap();
            assert_eq!(lv.region, r.coarsen(1 << l));
            let [ox, oy] = lv.region.world_px();
            for y in 0..lv.region.h as i64 {
                for x in 0..lv.region.w as i64 {
                    let (cx, cy) = (ox + x, oy + y);
                    assert_eq!(p.cell_max(l, cx, cy), Some(brute(&f, l, cx, cy)));
                }
            }
        }
        assert_eq!(p.global_max(), f.min_max(0).unwrap().1);
        assert!(p.level(p.len()).is_none());
        assert!(p.cell_max(0, -100, 0).is_none());
    }

    #[test]
    fn full_cells_agree_between_tile_and_whole() {
        let whole = Region::on_grid(1.0, -5, 3, 64, 48);
        let f = ramp(whole);
        let pw = MaxPyramid::build(&f, 0).unwrap();
        let sub = Region::on_grid(1.0, 6, 9, 21, 17);
        let t = f.crop(&sub).unwrap();
        let pt = MaxPyramid::build(&t, 0).unwrap();
        let mut full = 0;
        for l in 0..4 {
            for cy in -2..20i64 {
                for cx in -2..20i64 {
                    if pt.full_cell(l, cx, cy) {
                        full += 1;
                        assert_eq!(pt.cell_max(l, cx, cy), pw.cell_max(l, cx, cy));
                        assert_eq!(
                            pt.sample_full(l, cx << l, cy << l),
                            pw.sample_full(l, cx << l, cy << l)
                        );
                    }
                }
            }
        }
        assert!(full > 50);
        // A partly covered cell is not full.
        assert!(!pt.full_cell(3, 0, 1));
        assert!(pt.sample_full(3, 6, 9).is_none());
        assert!(!pt.full_cell(40, 0, 0));
    }

    #[test]
    fn non_finite_counts_as_no_surface_and_bad_input_errors() {
        let r = Region::on_grid(1.0, 0, 0, 4, 4);
        let mut f = Field::filled(FieldKind::Height, r, 1.0);
        f.set(1, 1, 0, f32::NAN);
        f.set(2, 2, 0, 5.0);
        let p = MaxPyramid::build(&f, 0).unwrap();
        assert_eq!(p.cell_max(0, 1, 1), Some(f32::NEG_INFINITY));
        assert_eq!(p.global_max(), 5.0);
        assert!(MaxPyramid::build(&f, 1).is_err());
        let empty = Field::new(FieldKind::Height, Region::on_grid(1.0, 0, 0, 0, 3));
        assert!(MaxPyramid::build(&empty, 0).is_err());
        let two = MaxPyramid::build_levels(&f, 0, 1).unwrap();
        assert_eq!(two.len(), 2);
    }

    #[test]
    fn bits_equal_for_every_thread_count() {
        let r = Region::on_grid(1.0, 3, -9, 301, 157);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            (x.wrapping_mul(2654435761u32) ^ y.wrapping_mul(40503)) as f32 * 1e-6
        });
        let base = MaxPyramid::build(&f, 0).unwrap();
        for t in [2, 3, 4] {
            let pool = terrane_core::eval::threads::EvalPool::new("terrane-eval", t, 0).unwrap();
            let p = pool.install(|| MaxPyramid::build(&f, 0).unwrap());
            for l in 0..p.len() {
                assert!(p.level(l).unwrap().bits_eq(base.level(l).unwrap()));
            }
        }
    }

    proptest! {
        #[test]
        fn top_is_global_max(ix in -50i64..50, iy in -50i64..50, w in 1u32..40, h in 1u32..40, seed in 0u32..1000) {
            let r = Region::on_grid(1.0, ix, iy, w, h);
            let f = Field::from_fn(FieldKind::Height, r, |x, y, _| ((x * 31 + y * 17 + seed) % 97) as f32);
            let p = MaxPyramid::build(&f, 0).unwrap();
            prop_assert_eq!(p.global_max(), f.min_max(0).unwrap().1);
        }
    }
}
