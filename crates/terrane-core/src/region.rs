//! Region: a rectangle of pixels on a world pixel grid (plan 2.2).
//!
//! Owner: E0b.
//!
//! Conventions (contract, see `docs/node-contract.md`):
//! - World coordinates are f64 metres. +X east, +Y north.
//! - A region with pixel size `px` lies on the *world pixel grid* of that size: pixel `(i, j)` of the
//!   grid covers `[i*px, (i+1)*px) x [j*px, (j+1)*px)`. `origin` is the corner of the region's pixel
//!   `(0, 0)` with the smallest x and y, so `origin = world_px * px`.
//! - Rows are stored row-major; row 0 is the southern-most row (smallest y). Image export flips.
//! - The centre of pixel `(x, y)` is `origin + ((x + 0.5) * px, (y + 0.5) * px)`.

use glam::DVec2;
use serde::{Deserialize, Serialize};

/// Float noise in pixel sizes and pixel-size ratios that is ignored: 16384 / (16384 / 49) is
/// 49.000000000000007, not 49.
pub const PX_RATIO_EPS: f64 = 1e-9;

/// The whole number `ratio` is (within [`PX_RATIO_EPS`]) when it is at least 1, else `None`. For
/// the ratio of two pixel sizes.
pub fn whole_ratio(ratio: f64) -> Option<f64> {
    let k = ratio.round();
    (k >= 1.0 && (ratio - k).abs() < PX_RATIO_EPS).then_some(k)
}

/// An axis-aligned rectangle in world metres.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DRect {
    pub min: DVec2,
    pub max: DVec2,
}

impl DRect {
    /// A rectangle from two corners in any order.
    pub fn new(a: DVec2, b: DVec2) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Width and height in metres.
    pub fn size(&self) -> DVec2 {
        self.max - self.min
    }

    /// Centre point.
    pub fn center(&self) -> DVec2 {
        (self.min + self.max) * 0.5
    }

    /// True if the point lies inside or on the border.
    pub fn contains(&self, p: DVec2) -> bool {
        p.x >= self.min.x && p.y >= self.min.y && p.x <= self.max.x && p.y <= self.max.y
    }

    /// Overlap of two rectangles, `None` if they do not overlap with a positive area.
    pub fn intersect(&self, o: &DRect) -> Option<DRect> {
        let min = self.min.max(o.min);
        let max = self.max.min(o.max);
        (max.x > min.x && max.y > min.y).then_some(DRect { min, max })
    }

    /// The rectangle grown by `m` metres on every side.
    pub fn grow(&self, m: f64) -> DRect {
        DRect {
            min: self.min - DVec2::splat(m),
            max: self.max + DVec2::splat(m),
        }
    }
}

/// A rectangle of `w x h` pixels of size `px` on the world pixel grid.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Region {
    /// World position of the min-x, min-y corner of pixel (0, 0); a multiple of `px`.
    pub origin: DVec2,
    /// Pixel size in metres.
    pub px: f64,
    pub w: u32,
    pub h: u32,
}

impl Region {
    /// A region given in world pixel indices: pixel `(ix, iy)` of the world grid of size `px` is
    /// the region's pixel `(0, 0)`.
    pub fn on_grid(px: f64, ix: i64, iy: i64, w: u32, h: u32) -> Self {
        Self {
            origin: DVec2::new(ix as f64 * px, iy as f64 * px),
            px,
            w,
            h,
        }
    }

    /// The region's pixel (0, 0) as world pixel indices (rounded to the nearest grid index, so a
    /// region built with [`Region::on_grid`] gives back its indices exactly).
    pub fn world_px(&self) -> [i64; 2] {
        [
            (self.origin.x / self.px).round() as i64,
            (self.origin.y / self.px).round() as i64,
        ]
    }

    /// Number of pixels.
    pub fn pixel_count(&self) -> u64 {
        self.w as u64 * self.h as u64
    }

    /// True if the region has no pixels or a non-positive or non-finite pixel size.
    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0 || !(self.px > 0.0 && self.px.is_finite())
    }

    /// The covered rectangle in world metres.
    pub fn rect(&self) -> DRect {
        DRect {
            min: self.origin,
            max: self.origin + DVec2::new(self.w as f64 * self.px, self.h as f64 * self.px),
        }
    }

    /// World position of the centre of pixel `(x, y)` (x, y may lie outside the region).
    pub fn pixel_center(&self, x: i64, y: i64) -> DVec2 {
        let [ix, iy] = self.world_px();
        DVec2::new(
            ((ix + x) as f64 + 0.5) * self.px,
            ((iy + y) as f64 + 0.5) * self.px,
        )
    }

    /// True if both regions use the same pixel size (so they share one world pixel grid).
    pub fn same_grid(&self, o: &Region) -> bool {
        self.px == o.px
    }

    /// The region grown by `n` pixels on every side.
    pub fn expand_px(&self, n: u32) -> Region {
        let [ix, iy] = self.world_px();
        Region::on_grid(
            self.px,
            ix - n as i64,
            iy - n as i64,
            self.w.saturating_add(n.saturating_mul(2)),
            self.h.saturating_add(n.saturating_mul(2)),
        )
    }

    /// The smallest region that contains `self` and whose world pixel origin and size are
    /// multiples of `a` (plan 2.3, `align_px`). `a = 0` or `1` returns `self`.
    pub fn align_to(&self, a: u32) -> Region {
        if a <= 1 {
            return *self;
        }
        let a64 = a as i64;
        let [ix, iy] = self.world_px();
        let x0 = ix.div_euclid(a64) * a64;
        let y0 = iy.div_euclid(a64) * a64;
        let x1 = ceil_to(ix + self.w as i64, a64);
        let y1 = ceil_to(iy + self.h as i64, a64);
        Region::on_grid(self.px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    /// True if origin and size are multiples of `a` on the world pixel grid.
    pub fn is_aligned(&self, a: u32) -> bool {
        if a <= 1 {
            return true;
        }
        let [ix, iy] = self.world_px();
        let a64 = a as i64;
        ix.rem_euclid(a64) == 0
            && iy.rem_euclid(a64) == 0
            && self.w.is_multiple_of(a)
            && self.h.is_multiple_of(a)
    }

    /// Pixel offset of `inner` inside `self`, if `inner` lies fully inside `self` on the same grid.
    pub fn offset_of(&self, inner: &Region) -> Option<[u32; 2]> {
        if !self.same_grid(inner) {
            return None;
        }
        let [ax, ay] = self.world_px();
        let [bx, by] = inner.world_px();
        let dx = bx - ax;
        let dy = by - ay;
        let fits = dx >= 0
            && dy >= 0
            && dx + inner.w as i64 <= self.w as i64
            && dy + inner.h as i64 <= self.h as i64;
        fits.then_some([dx as u32, dy as u32])
    }

    /// True if `inner` lies fully inside `self` on the same grid.
    pub fn contains_region(&self, inner: &Region) -> bool {
        self.offset_of(inner).is_some()
    }

    /// Overlap of two regions on the same grid, `None` if they do not overlap or the grids differ.
    pub fn intersect(&self, o: &Region) -> Option<Region> {
        if !self.same_grid(o) {
            return None;
        }
        let [ax, ay] = self.world_px();
        let [bx, by] = o.world_px();
        let x0 = ax.max(bx);
        let y0 = ay.max(by);
        let x1 = (ax + self.w as i64).min(bx + o.w as i64);
        let y1 = (ay + self.h as i64).min(by + o.h as i64);
        (x1 > x0 && y1 > y0)
            .then(|| Region::on_grid(self.px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
    }

    /// The smallest region on this grid that holds `self` and `o`; `self` when `o` is on another
    /// grid.
    pub fn union(&self, o: &Region) -> Region {
        if !self.same_grid(o) {
            return *self;
        }
        let [ax, ay] = self.world_px();
        let [bx, by] = o.world_px();
        let x0 = ax.min(bx);
        let y0 = ay.min(by);
        let x1 = (ax + self.w as i64).max(bx + o.w as i64);
        let y1 = (ay + self.h as i64).max(by + o.h as i64);
        Region::on_grid(self.px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    /// The same area at a pixel size `factor` times larger, on the coarse world grid: the smallest
    /// coarse region that covers `self`.
    pub fn coarsen(&self, factor: u32) -> Region {
        let f = factor.max(1) as i64;
        let [ix, iy] = self.world_px();
        let x0 = ix.div_euclid(f);
        let y0 = iy.div_euclid(f);
        let x1 = ceil_to(ix + self.w as i64, f) / f;
        let y1 = ceil_to(iy + self.h as i64, f) / f;
        Region::on_grid(
            self.px * f as f64,
            x0,
            y0,
            (x1 - x0) as u32,
            (y1 - y0) as u32,
        )
    }

    /// The same area at a pixel size `factor` times smaller (exact).
    pub fn refine(&self, factor: u32) -> Region {
        let f = factor.max(1) as i64;
        let [ix, iy] = self.world_px();
        Region::on_grid(
            self.px / f as f64,
            ix * f,
            iy * f,
            self.w.saturating_mul(factor.max(1)),
            self.h.saturating_mul(factor.max(1)),
        )
    }
}

fn ceil_to(v: i64, a: i64) -> i64 {
    -((-v).div_euclid(a)) * a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn union_holds_both_regions_on_their_grid() {
        let a = Region::on_grid(2.0, 0, 0, 4, 4);
        let b = Region::on_grid(2.0, 3, -2, 4, 2);
        assert_eq!(a.union(&b), Region::on_grid(2.0, 0, -2, 7, 6));
        let other_grid = Region::on_grid(3.0, 0, 0, 4, 4);
        assert_eq!(a.union(&other_grid), a);
    }

    #[test]
    fn whole_ratio_ignores_float_noise_only() {
        assert_eq!(whole_ratio(16384.0 / (16384.0 / 49.0)), Some(49.0));
        assert_eq!(whole_ratio(2.5), None);
        assert_eq!(whole_ratio(0.5), None);
        assert_eq!(whole_ratio(f64::NAN), None);
    }

    #[test]
    fn on_grid_round_trips_world_px() {
        let px = 16384.0 / 262_144.0;
        for &(ix, iy) in &[(0i64, 0i64), (262_143, 262_143), (-5, 7), (-1_000_000, 3)] {
            let r = Region::on_grid(px, ix, iy, 10, 20);
            assert_eq!(r.world_px(), [ix, iy]);
        }
    }

    #[test]
    fn rect_and_center() {
        let r = Region::on_grid(2.0, 1, -1, 3, 2);
        assert_eq!(
            r.rect(),
            DRect {
                min: DVec2::new(2.0, -2.0),
                max: DVec2::new(8.0, 2.0)
            }
        );
        assert_eq!(r.pixel_center(0, 0), DVec2::new(3.0, -1.0));
        assert_eq!(r.pixel_count(), 6);
        assert!(!r.is_empty());
        assert!(Region::on_grid(1.0, 0, 0, 0, 5).is_empty());
    }

    #[test]
    fn expand_align_and_aligned() {
        let r = Region::on_grid(1.0, 3, -3, 5, 5);
        let e = r.expand_px(2);
        assert_eq!(e.world_px(), [1, -5]);
        assert_eq!((e.w, e.h), (9, 9));
        let a = r.align_to(4);
        assert_eq!(a.world_px(), [0, -4]);
        assert_eq!((a.w, a.h), (8, 8));
        assert!(a.is_aligned(4));
        assert!(!r.is_aligned(4));
        assert!(a.contains_region(&r));
        assert_eq!(r.align_to(1), r);
    }

    #[test]
    fn offset_intersect() {
        let a = Region::on_grid(0.5, -4, -4, 8, 8);
        let b = Region::on_grid(0.5, -2, 0, 2, 4);
        assert_eq!(a.offset_of(&b), Some([2, 4]));
        assert_eq!(b.offset_of(&a), None);
        let c = Region::on_grid(0.5, 2, 2, 8, 8);
        let i = a.intersect(&c).unwrap();
        assert_eq!(i, Region::on_grid(0.5, 2, 2, 2, 2));
        assert!(a.intersect(&Region::on_grid(1.0, 0, 0, 1, 1)).is_none());
        assert!(a.intersect(&Region::on_grid(0.5, 100, 0, 1, 1)).is_none());
    }

    #[test]
    fn coarsen_and_refine() {
        let r = Region::on_grid(1.0, -3, 5, 6, 3);
        let c = r.coarsen(4);
        assert_eq!(c.px, 4.0);
        assert_eq!(c.world_px(), [-1, 1]);
        assert_eq!((c.w, c.h), (2, 1));
        assert!(c.rect().min.x <= r.rect().min.x && c.rect().max.x >= r.rect().max.x);
        let f = Region::on_grid(4.0, -1, 1, 2, 1).refine(4);
        assert_eq!(f, Region::on_grid(1.0, -4, 4, 8, 4));
    }

    #[test]
    fn drect_ops() {
        let a = DRect::new(DVec2::new(2.0, 2.0), DVec2::new(0.0, 0.0));
        assert_eq!(a.min, DVec2::ZERO);
        assert_eq!(a.size(), DVec2::new(2.0, 2.0));
        assert_eq!(a.center(), DVec2::new(1.0, 1.0));
        assert!(a.contains(DVec2::new(2.0, 0.0)));
        let b = DRect::new(DVec2::new(1.0, 1.0), DVec2::new(3.0, 3.0));
        assert_eq!(a.intersect(&b).unwrap().size(), DVec2::new(1.0, 1.0));
        assert!(
            a.intersect(&DRect::new(DVec2::new(2.0, 0.0), DVec2::new(3.0, 1.0)))
                .is_none()
        );
        assert_eq!(a.grow(1.0).size(), DVec2::new(4.0, 4.0));
    }
}
