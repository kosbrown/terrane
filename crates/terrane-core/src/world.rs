//! WorldInfo: the world rectangle, height range, sea level and seed (plan 2.2).
//!
//! Owner: E0b.

use crate::region::{DRect, PX_RATIO_EPS, Region};
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// World size of the default world in metres (16,384 m square).
pub const DEFAULT_WORLD_SIZE_M: f64 = 16_384.0;

/// Largest |coordinate| of a world rectangle in metres (100,000 km). Keeps world pixel indices
/// far inside `i64` at every resolution the program offers.
pub const MAX_WORLD_COORD_M: f64 = 1e8;
/// Smallest world width and height in metres. Below it nodes with sizes in metres (spacing,
/// radii) would need astronomically many cells.
pub const MIN_WORLD_SIZE_M: f64 = 1e-3;

/// How many times deeper than wide a world can be before its previews get fewer pixels across.
pub const PREVIEW_MAX_DEPTH: f64 = 4.0;
/// Fewest pixels on a side of a preview: a surface needs two points in each direction.
pub const PREVIEW_MIN_SIDE: u32 = 2;

/// The world a graph is evaluated in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WorldInfo {
    /// World rectangle in metres.
    pub rect: DRect,
    /// Expected height range in metres (scale for tolerances and displays).
    pub height_range: (f32, f32),
    /// Sea level in metres.
    pub sea_level: f32,
    /// Document seed.
    pub seed: u64,
}

impl Default for WorldInfo {
    /// 16,384 m square at the origin, heights 0 to 4,096 m, sea level 0, seed 0.
    fn default() -> Self {
        Self {
            rect: DRect {
                min: DVec2::ZERO,
                max: DVec2::splat(DEFAULT_WORLD_SIZE_M),
            },
            height_range: (0.0, 4096.0),
            sea_level: 0.0,
            seed: 0,
        }
    }
}

impl WorldInfo {
    /// Checks the values a file may carry: a finite rectangle with positive size between
    /// [`MIN_WORLD_SIZE_M`] and twice [`MAX_WORLD_COORD_M`], inside +-[`MAX_WORLD_COORD_M`];
    /// a finite height range with `lo <= hi`; a finite sea level.
    pub fn validate(&self) -> Result<(), String> {
        let r = &self.rect;
        let finite = [r.min.x, r.min.y, r.max.x, r.max.y]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_WORLD_COORD_M);
        if !finite {
            return Err(format!(
                "world rectangle {r:?} is not finite or reaches beyond +-{MAX_WORLD_COORD_M} m"
            ));
        }
        let s = r.size();
        if !(s.x >= MIN_WORLD_SIZE_M && s.y >= MIN_WORLD_SIZE_M) {
            return Err(format!(
                "world rectangle {r:?} must be at least {MIN_WORLD_SIZE_M} m wide and high (min below max)"
            ));
        }
        let (lo, hi) = self.height_range;
        if !(lo.is_finite() && hi.is_finite() && lo <= hi) {
            return Err(format!(
                "height range {lo}..{hi} must be finite with min <= max"
            ));
        }
        if !self.sea_level.is_finite() {
            return Err(format!("sea level {} is not finite", self.sea_level));
        }
        Ok(())
    }

    /// `height_range.1 - height_range.0` (the scale of height tolerances).
    pub fn height_span(&self) -> f32 {
        self.height_range.1 - self.height_range.0
    }

    /// Pixel size for `res` pixels across the world width.
    pub fn px_for_res(&self, res: u32) -> f64 {
        self.rect.size().x / res.max(1) as f64
    }

    /// The preview resolution for `res` pixels across the world width. A world up to
    /// [`PREVIEW_MAX_DEPTH`] times as deep as it is wide keeps `res`; a longer strip gets fewer
    /// pixels across, because its depth would need the memory of a very large image.
    pub fn preview_res(&self, res: u32) -> u32 {
        let s = self.rect.size();
        let depth = s.y / s.x;
        if depth <= PREVIEW_MAX_DEPTH {
            return res;
        }
        ((f64::from(res) * PREVIEW_MAX_DEPTH / depth) as u32).max(1)
    }

    /// The whole world as a region of `res` pixels across its width. The world origin must be a
    /// multiple of the pixel size for the region to cover it exactly (true for the default world).
    pub fn grid_region(&self, res: u32) -> Region {
        // Float noise is ignored: 16384 / (16384 / 49) is 49.000000000000007, and a plain ceil
        // would give 50 rows.
        const EPS: f64 = PX_RATIO_EPS;
        let px = self.px_for_res(res);
        let ix = (self.rect.min.x / px + EPS).floor() as i64;
        let iy = (self.rect.min.y / px + EPS).floor() as i64;
        let h = (self.rect.size().y / px - EPS).ceil().max(0.0) as u32;
        Region::on_grid(px, ix, iy, res.max(1), h)
    }

    /// The region of a preview: [`WorldInfo::grid_region`] with at least [`PREVIEW_MIN_SIDE`]
    /// pixels on each side. The 3D view cannot draw one row of points; a very narrow strip
    /// gets a second row, which lies outside the world.
    pub fn preview_region(&self, res: u32) -> Region {
        let mut r = self.grid_region(res);
        r.w = r.w.max(PREVIEW_MIN_SIDE);
        r.h = r.h.max(PREVIEW_MIN_SIDE);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_rejects_degenerate_worlds() {
        assert_eq!(WorldInfo::default().validate(), Ok(()));
        let with_rect = |min: [f64; 2], max: [f64; 2]| WorldInfo {
            rect: DRect {
                min: DVec2::from(min),
                max: DVec2::from(max),
            },
            ..WorldInfo::default()
        };
        for (min, max) in [
            ([0.0, 0.0], [0.0, 0.0]),
            ([10.0, 0.0], [0.0, 10.0]),
            ([0.0, 0.0], [1e308, 1e308]),
            ([0.0, 0.0], [1e-300, 1e-300]),
            ([f64::NAN, 0.0], [1.0, 1.0]),
            ([-2e8, 0.0], [0.0, 1.0]),
        ] {
            assert!(with_rect(min, max).validate().is_err(), "{min:?}..{max:?}");
        }
        assert!(with_rect([-1e8, -1e8], [1e8, 1e8]).validate().is_ok());
        assert!(with_rect([5.0, 5.0], [5.001, 5.001]).validate().is_ok());
        let mut w = WorldInfo {
            height_range: (10.0, 5.0),
            ..WorldInfo::default()
        };
        assert!(w.validate().is_err());
        w.height_range = (5.0, 5.0);
        assert!(w.validate().is_ok());
        w.height_range = (0.0, f32::INFINITY);
        assert!(w.validate().is_err());
        let w = WorldInfo {
            sea_level: f32::NAN,
            ..WorldInfo::default()
        };
        assert!(w.validate().is_err());
    }

    #[test]
    fn default_world() {
        let w = WorldInfo::default();
        assert_eq!(w.height_span(), 4096.0);
        assert_eq!(w.px_for_res(262_144), 0.0625);
        let r = w.grid_region(1024);
        assert_eq!(r.px, 16.0);
        assert_eq!((r.w, r.h), (1024, 1024));
        assert_eq!(r.world_px(), [0, 0]);
        assert_eq!(r.rect(), w.rect);
    }

    #[test]
    fn grid_region_of_a_square_world_is_square_for_every_res() {
        let w = WorldInfo::default();
        for res in 1..5000 {
            let r = w.grid_region(res);
            assert_eq!((r.w, r.h), (res, res), "res {res}");
            assert_eq!(r.world_px(), [0, 0]);
        }
        let tall = WorldInfo {
            rect: DRect {
                min: DVec2::new(-8192.0, 0.0),
                max: DVec2::new(8192.0, 12_000.0),
            },
            ..Default::default()
        };
        let r = tall.grid_region(64);
        assert_eq!(r.world_px(), [-32, 0]);
        assert_eq!((r.w, r.h), (64, 47));
        assert!(r.rect().min.x <= -8192.0 + 1e-6 && r.rect().max.y >= 12_000.0 - 1e-6);
    }

    #[test]
    fn only_a_long_strip_gets_a_smaller_preview() {
        let of = |w: f64, h: f64| WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::new(w, h)),
            ..WorldInfo::default()
        };
        for world in [
            of(1000.0, 1000.0),
            of(1e6, 100.0),
            of(1000.0, 2000.0),
            of(1000.0, 4000.0),
        ] {
            assert_eq!(world.preview_res(1024), 1024);
        }
        assert_eq!(of(1000.0, 8000.0).preview_res(1024), 512);
        // the longest image: 16 x 262,144 pixels
        let strip = of(16.0, 262_144.0);
        for res in [256, 1024, 8192] {
            let r = strip.grid_region(strip.preview_res(res));
            assert!(r.w >= 1 && r.h <= 4 * 8192, "{res}: {} x {}", r.w, r.h);
        }
    }

    #[test]
    fn a_preview_has_two_pixels_on_the_short_side() {
        let of = |w: f64, h: f64| WorldInfo {
            rect: DRect::new(DVec2::ZERO, DVec2::new(w, h)),
            ..WorldInfo::default()
        };
        let size = |world: &WorldInfo, res| {
            let r = world.preview_region(world.preview_res(res));
            (r.w, r.h)
        };
        // the widest and the longest image: 262,144 x 16 pixels and 16 x 262,144
        assert_eq!(size(&of(8192.0, 0.5), 1024), (1024, 2));
        assert_eq!(size(&of(16.0, 262_144.0), 1024), (2, 16_384));
        // all other worlds keep their region
        for world in [of(1000.0, 1000.0), of(250.0, 4000.0), of(4000.0, 250.0)] {
            for res in [256, 1024, 4096] {
                let res = world.preview_res(res);
                assert_eq!(world.preview_region(res), world.grid_region(res));
            }
        }
    }

    #[test]
    fn json_round_trip() {
        let w = WorldInfo {
            seed: u64::MAX,
            sea_level: 12.5,
            ..Default::default()
        };
        let s = serde_json::to_string(&w).unwrap();
        assert_eq!(serde_json::from_str::<WorldInfo>(&s).unwrap(), w);
    }
}
