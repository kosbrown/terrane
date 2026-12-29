//! The image size of a project: width x height in pixels, one value for every node and the build.
//!
//! A project stores only the width ([`WIDTH_SETTING`]). The height always follows from the shape
//! of the world, so the pixels and the metres can never disagree: a new image size changes the
//! depth of the world, and a new depth of the world changes the height of the image. The width of
//! the world in metres stays as it is. A project without the setting (all projects up to version
//! 1.1.2) builds with the resolution of its build profile, as before.

use crate::build::profile::{MAX_RES, MIN_RES};
use crate::world::{MAX_WORLD_COORD_M, WorldInfo};
use serde_json::{Map, Value};

/// The document setting with the image width in pixels.
pub const WIDTH_SETTING: &str = "image_width";
/// Smallest and largest side of an image in pixels.
pub const SIDE_RANGE: (u32, u32) = (MIN_RES, MAX_RES);

/// The size of the image in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageSize {
    pub width: u32,
    pub height: u32,
}

impl ImageSize {
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// The size of an image of `world` that is `width` pixels wide.
    pub fn of_world(world: &WorldInfo, width: u32) -> Self {
        Self::new(width, world.grid_region(width).h)
    }

    /// Both sides are inside [`SIDE_RANGE`].
    pub fn is_valid(self) -> bool {
        let ok = |v| (SIDE_RANGE.0..=SIDE_RANGE.1).contains(&v);
        ok(self.width) && ok(self.height)
    }

    /// `world` with the shape of this image: its corner and its width stay, its depth becomes
    /// width x H / W. A world that gives this size already stays as it is, bit for bit. `None`
    /// for a size or a world outside the limits.
    pub fn shape(self, world: &WorldInfo) -> Option<WorldInfo> {
        if !self.is_valid() {
            return None;
        }
        if Self::of_world(world, self.width) == self {
            return Some(world.clone());
        }
        let px = world.px_for_res(self.width);
        // The second try is a millionth of a pixel less: far from the origin the rounding of the
        // coordinates can make the exact depth one row too many.
        [0.0, 1e-6].into_iter().find_map(|less| {
            let mut w = world.clone();
            w.rect.max.y = w.rect.min.y + (f64::from(self.height) - less) * px;
            (w.validate().is_ok() && Self::of_world(&w, self.width) == self).then_some(w)
        })
    }

    /// The size with the shape of `world` whose width is as near as possible to `width`, so that
    /// both sides are inside [`SIDE_RANGE`]. `None` for a world that is too long and thin.
    pub fn nearest(world: &WorldInfo, width: u32) -> Option<Self> {
        let size = Self::of_world(world, width);
        if size.is_valid() {
            return Some(size);
        }
        let s = world.rect.size();
        let shape = s.x / s.y;
        let (min, max) = (f64::from(SIDE_RANGE.0), f64::from(SIDE_RANGE.1));
        let nearest = f64::from(width.clamp(SIDE_RANGE.0, SIDE_RANGE.1));
        // a part of a row counts as a row: more than 15 rows are 16
        let least = ((min - 1.0) * shape).floor() + 1.0;
        let most = (max * shape).floor();
        let size = Self::of_world(world, nearest.max(least).min(most).clamp(1.0, max) as u32);
        size.is_valid().then_some(size)
    }

    /// The size for a change of one side by the user (`width_changed`: the width, else the
    /// height), so that `world` can have it. A height that was outside the limits before (an old
    /// project with a very flat world) keeps the shape, or becomes the limit. A size that needs
    /// a world past its limits gets the nearest value for the changed side.
    pub fn corrected(mut self, world: &WorldInfo, width_changed: bool) -> Self {
        let (min, max) = SIDE_RANGE;
        self.width = self.width.clamp(min, max);
        if width_changed && !(min..=max).contains(&self.height) {
            let same_shape = Self::of_world(world, self.width);
            if same_shape.is_valid() {
                return same_shape;
            }
        }
        self.height = self.height.clamp(min, max);
        let depth = MAX_WORLD_COORD_M - world.rect.min.y;
        let most = depth / world.rect.size().x; // height / width
        if f64::from(self.height) > f64::from(self.width) * most {
            if width_changed {
                self.width = ((f64::from(self.height) / most).ceil() as u32).clamp(min, max);
            } else {
                self.height = ((f64::from(self.width) * most).floor() as u32).clamp(min, max);
            }
        }
        self
    }
}

/// The image width that the document settings hold; `None` when there is none, or when it is not a
/// whole number inside [`SIDE_RANGE`].
pub fn stored_width(settings: &Map<String, Value>) -> Option<u32> {
    let w = u32::try_from(settings.get(WIDTH_SETTING)?.as_u64()?).ok()?;
    (SIDE_RANGE.0..=SIDE_RANGE.1).contains(&w).then_some(w)
}

/// How many metres of the world one pixel of an image of `width` pixels covers, as a number for a
/// text: at most two decimals, or three digits when it is below 1, without zeros at the end.
pub fn metres_per_pixel_text(world: &WorldInfo, width: u32) -> String {
    let m = world.px_for_res(width);
    let mut decimals = 2;
    let mut first_digit = m;
    while first_digit > 0.0 && first_digit < 1.0 {
        first_digit *= 10.0;
        decimals += 1;
    }
    let text = format!("{m:.decimals$}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::region::DRect;
    use glam::DVec2;
    use serde_json::json;

    fn world(min: [f64; 2], size: [f64; 2]) -> WorldInfo {
        let min = DVec2::from(min);
        WorldInfo {
            rect: DRect::new(min, min + DVec2::from(size)),
            ..WorldInfo::default()
        }
    }

    #[test]
    fn the_width_in_metres_stays_and_the_depth_follows_the_image() {
        let w = WorldInfo::default();
        let a = ImageSize::new(800, 600).shape(&w).unwrap();
        assert_eq!(a.rect.size(), DVec2::new(16_384.0, 12_288.0));
        let b = ImageSize::new(8000, 16_000).shape(&a).unwrap();
        assert_eq!(b.rect.size(), DVec2::new(16_384.0, 32_768.0));
        assert_eq!(b.rect.min, w.rect.min);
        let r = b.grid_region(8000);
        assert_eq!((r.w, r.h), (8000, 16_000));
    }

    #[test]
    fn every_size_comes_back_from_its_world() {
        let sides = [
            16, 17, 333, 600, 800, 1023, 1024, 4097, 16_000, 262_143, 262_144,
        ];
        for start in [
            world([0.0, 0.0], [16_384.0, 16_384.0]),
            world([-8192.0, 512.0], [12_345.678, 999.0]),
            world([5_000_000.1, 7_000_000.3], [1000.0, 300.0]),
        ] {
            for w in sides {
                for h in sides {
                    let size = ImageSize::new(w, h);
                    let depth = start.rect.size().x * f64::from(h) / f64::from(w);
                    let Some(shaped) = size.shape(&start) else {
                        // only the edge of the largest world is a reason to refuse
                        assert!(start.rect.min.y + depth > MAX_WORLD_COORD_M, "{size:?}");
                        continue;
                    };
                    assert_eq!(ImageSize::of_world(&shaped, w), size);
                    assert_eq!(shaped.rect.min, start.rect.min);
                    assert_eq!(shaped.rect.max.x, start.rect.max.x);
                }
            }
        }
    }

    #[test]
    fn a_width_whose_height_is_outside_the_limits_becomes_the_nearest_one() {
        let of = |w: f64, h: f64, width| ImageSize::nearest(&world([0.0, 0.0], [w, h]), width);
        let size = |w, h| Some(ImageSize::new(w, h));
        assert_eq!(of(8000.0, 16_000.0, 1024), size(1024, 2048));
        assert_eq!(of(8000.0, 16_000.0, 262_144), size(131_072, 262_144));
        assert_eq!(of(16_000.0, 100.0, 1024), size(2401, 16));
        assert_eq!(of(16_000.0, 100.0, 262_144), size(262_144, 1639));
        assert_eq!(of(1.0, 1e6, 1024), None, "no width gives both sides");
        assert_eq!(of(1e6, 1.0, 1024), None);
    }

    #[test]
    fn every_typed_side_gives_a_size_that_the_world_can_have() {
        for start in [
            world([0.0, 0.0], [16_384.0, 16_384.0]),
            world([0.0, 0.0], [16_384.0, 100.0]),
            world([-500.0, 9e7], [1000.0, 300.0]),
            world([0.0, 0.0], [1.0, 1e6]),
        ] {
            for typed in [16, 17, 600, 1024, 100_000, 262_144] {
                for width_changed in [true, false] {
                    let now = ImageSize::of_world(&start, 1024);
                    let new = if width_changed {
                        ImageSize::new(typed, now.height)
                    } else {
                        ImageSize::new(now.width, typed)
                    };
                    let got = new.corrected(&start, width_changed);
                    assert!(got.shape(&start).is_some(), "{start:?} {new:?} {got:?}");
                }
            }
        }
        // the usual case is what the user typed
        let w = WorldInfo::default();
        let size = ImageSize::new(800, 1024);
        assert_eq!(size.corrected(&w, true), size);
        // a flat world of an old project: 1024 x 7 px
        let flat = world([0.0, 0.0], [16_384.0, 100.0]);
        assert_eq!(ImageSize::of_world(&flat, 1024), ImageSize::new(1024, 7));
        let wide = ImageSize::new(8192, 7).corrected(&flat, true);
        assert_eq!(wide, ImageSize::new(8192, 50), "the shape stays");
        let small = ImageSize::new(800, 7).corrected(&flat, true);
        assert_eq!(small, ImageSize::new(800, 16), "the smallest height");
        // 16 x 262,144 px would be 268,435 km deep
        let long = ImageSize::new(16, 262_144).corrected(&w, true);
        assert_eq!(long, ImageSize::new(43, 262_144));
        let long = ImageSize::new(16, 262_144).corrected(&w, false);
        assert_eq!(long, ImageSize::new(16, 97_656));
    }

    #[test]
    fn a_world_that_fits_already_stays_bit_for_bit() {
        // 12,000 m at 256 m for each pixel is 46.9 rows: the image has 47, and the world stays.
        let w = world([0.0, 0.0], [16_384.0, 12_000.0]);
        let size = ImageSize::of_world(&w, 64);
        assert_eq!(size, ImageSize::new(64, 47));
        assert_eq!(size.shape(&w), Some(w));
    }

    #[test]
    fn sizes_and_worlds_outside_the_limits_are_refused() {
        let w = WorldInfo::default();
        for (a, b) in [(15, 600), (800, 15), (262_145, 600), (800, 262_145), (0, 0)] {
            assert_eq!(ImageSize::new(a, b).shape(&w), None, "{a} x {b}");
        }
        // 200,000 km wide: 16 times as deep is more than a world can be.
        let wide = world([-1e8, -1e8], [2e8, 1e6]);
        assert_eq!(ImageSize::new(16, 256).shape(&wide), None);
    }

    #[test]
    fn the_metres_for_each_pixel_have_no_empty_decimals() {
        let text =
            |width_m: f64, px| metres_per_pixel_text(&world([0.0, 0.0], [width_m, 100.0]), px);
        assert_eq!(text(8000.0, 8000), "1");
        assert_eq!(text(16_384.0, 1024), "16");
        assert_eq!(text(16_384.0, 800), "20.48");
        assert_eq!(text(16_384.0, 262_144), "0.0625");
        assert_eq!(text(1000.0, 3), "333.33");
        assert_eq!(text(1.0, 262_144), "0.00000381");
    }

    #[test]
    fn only_a_whole_number_in_the_range_is_a_stored_width() {
        let of = |v: Value| {
            let mut m = Map::new();
            m.insert(WIDTH_SETTING.into(), v);
            stored_width(&m)
        };
        assert_eq!(of(json!(800)), Some(800));
        for bad in [
            json!(15),
            json!(262_145),
            json!(1.5),
            json!("800"),
            json!(-800),
            Value::Null,
        ] {
            assert_eq!(of(bad.clone()), None, "{bad}");
        }
        assert_eq!(stored_width(&Map::new()), None);
    }
}
