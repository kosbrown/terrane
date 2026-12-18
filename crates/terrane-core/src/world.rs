//! WorldInfo: the world rectangle, height range, sea level and seed (plan 2.2).
//!
//! Owner: E0b.

use crate::region::{DRect, Region};
use glam::DVec2;
use serde::{Deserialize, Serialize};

/// World size of the default world in metres (16,384 m square).
pub const DEFAULT_WORLD_SIZE_M: f64 = 16_384.0;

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
    /// `height_range.1 - height_range.0` (the scale of height tolerances).
    pub fn height_span(&self) -> f32 {
        self.height_range.1 - self.height_range.0
    }

    /// Pixel size for `res` pixels across the world width.
    pub fn px_for_res(&self, res: u32) -> f64 {
        self.rect.size().x / res.max(1) as f64
    }

    /// The whole world as a region of `res` pixels across its width. The world origin must be a
    /// multiple of the pixel size for the region to cover it exactly (true for the default world).
    pub fn grid_region(&self, res: u32) -> Region {
        // Float noise below 1e-9 px is ignored: 16384 / (16384 / 49) is 49.000000000000007, and
        // a plain ceil would give 50 rows.
        const EPS: f64 = 1e-9;
        let px = self.px_for_res(res);
        let ix = (self.rect.min.x / px + EPS).floor() as i64;
        let iy = (self.rect.min.y / px + EPS).floor() as i64;
        let h = (self.rect.size().y / px - EPS).ceil().max(0.0) as u32;
        Region::on_grid(px, ix, iy, res.max(1), h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
