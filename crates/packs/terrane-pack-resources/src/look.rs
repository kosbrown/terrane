//! The look that the pictures of the pack share: neutral shaded ground with water. A node lays
//! its own colors on it. P1 may refine the numbers.
//!
//! Colors are sRGB values from 0 to 1 until [`to_color`] turns them into a color field, so a mix
//! of two colors looks as in a drawing program.

use crate::land::Land;
use crate::names::key;
use glam::DVec2;
use terrane_color::oklab::srgb_decode;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::MaskSet;
use terrane_core::ops::par;
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

/// Pixels of ground that the relief needs around the request.
pub const HALO_PX: u32 = 2;

/// One color, sRGB 0 to 1.
pub type Rgb = [f32; 3];

pub const GROUND: [u8; 3] = [222, 221, 214];
pub const SEA: [u8; 3] = [196, 214, 226];
pub const LAKE: [u8; 3] = [150, 190, 220];
pub const STREAM: [u8; 3] = [88, 150, 205];

/// Height factor of the shading, and the factor of a world under [`SMALL_WORLD_M`].
const RELIEF: f64 = 2.0;
const RELIEF_SMALL: f64 = 1.6;
const SMALL_WORLD_M: f64 = 4000.0;
/// To the light: from 315 degrees (north-west), 45 degrees high. x is east and y is north.
const LIGHT: [f64; 3] = [-0.5, 0.5, std::f64::consts::FRAC_1_SQRT_2];
/// Brightness of ground in full shadow (no black) and of the brightest slope; flat ground is 1.
const DARKEST: f64 = 0.55;
const BRIGHTEST: f64 = 1.12;
/// How much the light changes the brightness.
const CONTRAST: f64 = 0.55;

/// Kinds of [`LandWater::kind`].
pub mod kind {
    pub const LAND: u8 = 0;
    pub const SEA: u8 = 1;
    pub const LAKE: u8 = 2;
    pub const SALT_LAKE: u8 = 3;
    pub const STREAM: u8 = 4;
}

/// The water of the grid S; a node keeps it in its state.
#[derive(Clone, Debug, PartialEq)]
pub struct LandWater {
    pub region: Region,
    /// One of [`kind`] for each cell.
    pub kind: Vec<u8>,
}

impl LandWater {
    pub fn of(land: &Land) -> Self {
        let kind = (0..land.h.len())
            .map(|i| match i {
                _ if land.sea[i] => kind::SEA,
                _ if land.salt_lake[i] => kind::SALT_LAKE,
                _ if land.lake[i] => kind::LAKE,
                _ if land.stream[i] => kind::STREAM,
                _ => kind::LAND,
            })
            .collect();
        Self {
            region: land.region,
            kind,
        }
    }

    pub fn bytes(&self) -> u64 {
        self.kind.len() as u64
    }

    /// Column and row of the cell that holds `p` (the nearest cell outside the grid).
    fn cell(&self, p: DVec2) -> (i64, i64) {
        let r = &self.region;
        let q = ((p - r.origin) / r.px).floor();
        (
            (q.x as i64).clamp(0, i64::from(r.w) - 1),
            (q.y as i64).clamp(0, i64::from(r.h) - 1),
        )
    }

    fn at(&self, x: i64, y: i64) -> Option<u8> {
        let (w, h) = (i64::from(self.region.w), i64::from(self.region.h));
        ((0..w).contains(&x) && (0..h).contains(&y)).then(|| self.kind[(y * w + x) as usize])
    }

    /// The kind of the cell that holds `p`.
    pub fn nearest(&self, p: DVec2) -> u8 {
        let (x, y) = self.cell(p);
        self.at(x, y).unwrap_or(kind::LAND)
    }

    /// True when the cell of `p` or one of its 8 neighbours has the kind `k`.
    fn beside(&self, p: DVec2, k: u8) -> bool {
        let (x, y) = self.cell(p);
        (-1..=1).any(|dy| (-1..=1).any(|dx| self.at(x + dx, y + dy) == Some(k)))
    }
}

/// Water at one pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Water {
    None,
    Sea,
    Lake,
    SaltLake,
    /// The share of the pixel that a stream covers.
    Stream(f32),
}

/// The water of a request. With water keys in the masks, they decide at the pixel, and the coarse
/// grid only tells a lake from a stream. Without them the coarse grid decides.
#[derive(Clone, Copy)]
pub struct WaterView<'a> {
    pub coarse: &'a LandWater,
    /// The request.
    pub region: Region,
    /// The mask set on the request.
    pub masks: Option<&'a MaskSet>,
}

/// Less fresh water than this in a pixel is no stream.
pub const STREAM_MIN: f32 = 0.02;

impl WaterView<'_> {
    /// The value of the map `k` at pixel `(x, y)` of the request; `None` without the map.
    fn key(&self, k: &str, x: u32, y: u32) -> Option<f32> {
        let f = self.masks?.get(k)?;
        let v = if f.region == self.region {
            f.get(x, y, 0)?
        } else {
            let p = self.region.pixel_center(i64::from(x), i64::from(y));
            terrane_core::ops::resample::sample_nearest(f, p, 0)
        };
        Some(if v.is_finite() { v } else { 0.0 })
    }

    /// The water at pixel `(x, y)` of the request.
    pub fn at(&self, x: u32, y: u32) -> Water {
        let p = self.region.pixel_center(i64::from(x), i64::from(y));
        let sea = self.key(key::SEA, x, y);
        let salt = self.key(key::SALT_WATER, x, y);
        let fresh = self
            .key(key::FRESH_WATER, x, y)
            .or_else(|| self.key(key::WATER, x, y));
        let Some(fresh) = fresh else {
            return match self.coarse.nearest(p) {
                kind::SEA => Water::Sea,
                kind::LAKE => Water::Lake,
                kind::SALT_LAKE => Water::SaltLake,
                kind::STREAM => Water::Stream(1.0),
                _ => Water::None,
            };
        };
        let is_sea = sea.map_or_else(|| self.coarse.nearest(p) == kind::SEA, |v| v > 0.5);
        if is_sea {
            Water::Sea
        } else if salt.is_some_and(|v| v > 0.5) {
            Water::SaltLake
        } else if fresh > 0.5 && self.coarse.beside(p, kind::LAKE) {
            Water::Lake
        } else if fresh > STREAM_MIN {
            Water::Stream(fresh.min(1.0))
        } else {
            Water::None
        }
    }
}

/// Bytes as an [`Rgb`].
pub fn rgb(c: [u8; 3]) -> Rgb {
    c.map(|v| f32::from(v) / 255.0)
}

/// `a` with the share `t` of `b`.
#[inline]
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// The neutral ground of `region`, row by row: grey ground with light from the north-west, sea,
/// lakes and streams. `height` needs [`HALO_PX`] more pixels on each side; where it has less, its
/// edge is repeated.
pub fn relief(height: &Field, water: &WaterView, region: Region, world: &WorldInfo) -> Vec<Rgb> {
    let ground = rgb(GROUND);
    relief_with(height, water, region, world, &|_, _| ground)
}

/// [`relief`] with an own color of the ground for each pixel `(x, y)` of `region`. The light falls
/// on that color, and the water lies on top of it.
pub fn relief_with(
    height: &Field,
    water: &WaterView,
    region: Region,
    world: &WorldInfo,
    ground: &(dyn Fn(u32, u32) -> Rgb + Sync),
) -> Vec<Rgb> {
    let factor = if world.rect.size().min_element() < SMALL_WORLD_M {
        RELIEF_SMALL
    } else {
        RELIEF
    };
    let [hx, hy] = height.region.world_px();
    let [rx, ry] = region.world_px();
    let (ox, oy) = (rx - hx, ry - hy);
    let k = factor / (2.0 * region.px);
    let (sea, lake, stream) = (rgb(SEA), rgb(LAKE), rgb(STREAM));
    let w = region.w as usize;
    let rows = par::map_chunks(region.h as usize, 16, |ys| {
        let mut out = Vec::with_capacity(ys.len() * w);
        for y in ys {
            for x in 0..w {
                let z = |dx: i64, dy: i64| {
                    let v = height.get_clamped(x as i64 + ox + dx, y as i64 + oy + dy, 0);
                    if v.is_finite() { f64::from(v) } else { 0.0 }
                };
                let gx = (z(1, 0) - z(-1, 0)) * k;
                let gy = (z(0, 1) - z(0, -1)) * k;
                let lit =
                    (-gx * LIGHT[0] - gy * LIGHT[1] + LIGHT[2]) / (gx * gx + gy * gy + 1.0).sqrt();
                let light = 1.0 + CONTRAST * (lit / LIGHT[2] - 1.0);
                let light = light.clamp(DARKEST, BRIGHTEST) as f32;
                let shaded = ground(x as u32, y as u32).map(|v| (v * light).min(1.0));
                out.push(match water.at(x as u32, y as u32) {
                    Water::None => shaded,
                    Water::Sea => sea,
                    Water::Lake | Water::SaltLake => lake,
                    Water::Stream(c) => mix(shaded, stream, c),
                });
            }
        }
        out
    });
    rows.concat()
}

/// Steps of the table in [`linear`].
const STEPS: usize = 1024;

/// sRGB 0..1 to linear light, from a table with straight lines between its steps: the power
/// function took more time than the whole picture. The error is below 1e-6.
fn linear(table: &[f32], v: f32) -> f32 {
    let q = v.clamp(0.0, 1.0) * STEPS as f32;
    let i = (q as usize).min(STEPS - 1);
    table[i] + (table[i + 1] - table[i]) * (q - i as f32)
}

/// The picture as a color field (linear, opaque).
pub fn to_color(region: Region, picture: &[Rgb]) -> Result<Field, NodeError> {
    let table: Vec<f32> = (0..=STEPS)
        .map(|i| srgb_decode(i as f32 / STEPS as f32))
        .collect();
    let bands = par::map_chunks(picture.len(), 16_384, |r| {
        let mut out = Vec::with_capacity(r.len() * 4);
        for c in &picture[r] {
            out.extend(c.map(|v| linear(&table, v)));
            out.push(1.0);
        }
        out
    });
    let flat = bands.concat();
    Field::from_vec(FieldKind::Color, region, 4, &flat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_of_linear_light_is_exact_enough() {
        let table: Vec<f32> = (0..=STEPS)
            .map(|i| srgb_decode(i as f32 / STEPS as f32))
            .collect();
        for i in 0..=100_000 {
            let v = i as f32 / 100_000.0;
            assert!((linear(&table, v) - srgb_decode(v)).abs() < 1e-6, "{v}");
        }
    }
}
