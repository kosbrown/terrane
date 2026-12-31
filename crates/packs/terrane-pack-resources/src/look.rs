//! The look that the pictures of the pack share: neutral shaded ground with water. A node lays
//! its own colors on it. P1 may refine the numbers.
//!
//! Colors are sRGB values from 0 to 1 until [`to_color`] turns them into a color field, so a mix
//! of two colors looks as in a drawing program.

use glam::DVec2;
use terrane_color::oklab::srgb_decode;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::ops::par;
use terrane_core::region::Region;
use terrane_core::world::WorldInfo;

mod water;

pub use water::{LandWater, STREAM_MIN, Water, WaterView, kind};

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
    let light = Light::new(height, water, region, world);
    let rows = par::map_chunks(region.h as usize, 16, |ys| {
        let mut out = Vec::with_capacity(ys.len() * region.w as usize);
        for y in ys.start as u32..ys.end as u32 {
            out.extend((0..region.w).map(|x| light.pixel(x, y, ground(x, y))));
        }
        out
    });
    rows.concat()
}

/// The light on the ground and the water on it, for the pixels of one region.
pub struct Light<'a> {
    height: &'a Field,
    water: &'a WaterView<'a>,
    /// Steps from a pixel of the region to the same pixel of `height`.
    to_height: (i64, i64),
    k: f64,
}

impl<'a> Light<'a> {
    pub fn new(height: &'a Field, water: &'a WaterView, region: Region, world: &WorldInfo) -> Self {
        let factor = if world.rect.size().min_element() < SMALL_WORLD_M {
            RELIEF_SMALL
        } else {
            RELIEF
        };
        let [hx, hy] = height.region.world_px();
        let [rx, ry] = region.world_px();
        Self {
            height,
            water,
            to_height: (rx - hx, ry - hy),
            k: factor / (2.0 * region.px),
        }
    }

    /// The picture of a pixel with this color of the ground.
    pub fn pixel(&self, x: u32, y: u32, ground: Rgb) -> Rgb {
        let (ox, oy) = self.to_height;
        let z = |dx: i64, dy: i64| {
            let (x, y) = (i64::from(x) + ox + dx, i64::from(y) + oy + dy);
            let v = self.height.get_clamped(x, y, 0);
            if v.is_finite() { f64::from(v) } else { 0.0 }
        };
        let gx = (z(1, 0) - z(-1, 0)) * self.k;
        let gy = (z(0, 1) - z(0, -1)) * self.k;
        let lit = (-gx * LIGHT[0] - gy * LIGHT[1] + LIGHT[2]) / (gx * gx + gy * gy + 1.0).sqrt();
        let light = 1.0 + CONTRAST * (lit / LIGHT[2] - 1.0);
        let light = light.clamp(DARKEST, BRIGHTEST) as f32;
        let shaded = ground.map(|v| (v * light).min(1.0));
        match self.water.at(x, y) {
            Water::None => shaded,
            Water::Sea(c) => mix(shaded, rgb(SEA), c),
            Water::Lake(c) | Water::SaltLake(c) => mix(shaded, rgb(LAKE), c),
            Water::Stream(c) => mix(shaded, rgb(STREAM), c),
        }
    }
}

/// A small disc on the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disc {
    pub pos: DVec2,
    pub color: Rgb,
    /// m.
    pub radius: f64,
}

/// Draws the discs with a light edge.
pub fn draw_discs(picture: &mut [Rgb], r: Region, discs: &[Disc]) {
    const EDGE: Rgb = [0.98, 0.98, 0.96];
    let w = i64::from(r.w);
    for d in discs {
        let edge = d.radius * 1.3;
        let lo = ((d.pos - edge - r.origin) / r.px).floor() - 1.0;
        let hi = ((d.pos + edge - r.origin) / r.px).ceil() + 1.0;
        let (x0, x1) = ((lo.x as i64).max(0), (hi.x as i64).min(w - 1));
        let (y0, y1) = ((lo.y as i64).max(0), (hi.y as i64).min(i64::from(r.h) - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                let far = r.pixel_center(x, y).distance(d.pos);
                let inside = |radius: f64| ((radius - far) / r.px + 0.5).clamp(0.0, 1.0) as f32;
                let p = &mut picture[(y * w + x) as usize];
                *p = mix(*p, EDGE, inside(edge));
                *p = mix(*p, d.color, inside(d.radius));
            }
        }
    }
}

/// Steps of the table in [`linear`].
const STEPS: usize = 1024;

/// sRGB 0..1 to linear light, from a table with straight lines between its steps: the power
/// function took more time than the whole picture. The error is below 1e-6.
pub(crate) fn linear(table: &[f32], v: f32) -> f32 {
    let q = v.clamp(0.0, 1.0) * STEPS as f32;
    let i = (q as usize).min(STEPS - 1);
    table[i] + (table[i + 1] - table[i]) * (q - i as f32)
}

/// The table for [`linear`].
pub(crate) fn linear_table() -> Vec<f32> {
    (0..=STEPS)
        .map(|i| srgb_decode(i as f32 / STEPS as f32))
        .collect()
}

/// The picture as a color field (linear, opaque).
pub fn to_color(region: Region, picture: &[Rgb]) -> Result<Field, NodeError> {
    let table = linear_table();
    if picture.len() as u64 != region.pixel_count() {
        return Err(NodeError::Contract(
            "the picture does not cover its region".into(),
        ));
    }
    // written into the field: a copy of the picture has 256 MB at 4096 pixels
    let mut out = Field::new(FieldKind::Color, region);
    let w = region.w as usize;
    par::for_rows_mut(&mut out, |rows, band| {
        let from = &picture[rows.start as usize * w..rows.end as usize * w];
        for (to, c) in band.chunks_exact_mut(4).zip(from) {
            let [r, g, b] = c.map(|v| linear(&table, v));
            to.copy_from_slice(&[r, g, b, 1.0]);
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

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

    #[test]
    fn the_color_field_has_each_pixel_at_its_place() {
        let r = Region::on_grid(2.0, -3, 5, 37, 150);
        let picture: Vec<Rgb> = (0..37 * 150)
            .map(|i| [i as f32 / 5550.0, 0.5, 1.2 - i as f32 / 4000.0])
            .collect();
        let table: Vec<f32> = (0..=STEPS)
            .map(|i| srgb_decode(i as f32 / STEPS as f32))
            .collect();
        let f = to_color(r, &picture).unwrap();
        assert_eq!((f.kind, f.region, f.channels), (FieldKind::Color, r, 4));
        for (to, c) in f.data().chunks_exact(4).zip(&picture) {
            let [r, g, b] = c.map(|v| linear(&table, v));
            assert_eq!(to, [r, g, b, 1.0]);
        }
        assert!(to_color(r, &picture[1..]).is_err(), "one pixel is missing");
    }
}
