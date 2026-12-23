//! Pictures of node results for the node reference (HL24): one 8-bit RGBA image, rows north
//! first, for every kind of data a node gives out.
//!
//! - **Height**: the CLI hillshade ([`crate::cmd::eval::hillshade`], sun from the north-west)
//!   times a hypsometric tint over the measured height range (low green, high white); with a
//!   sea level, the ground below it in blues by depth.
//! - **Mask**: grey, 0 black and 1 white.
//! - **Scalar**: a dark-blue-to-yellow ramp over the measured range.
//! - **Vector2**: direction as red (east) and green (north) around mid grey.
//! - **Color**: the colour (linear RGB encoded to sRGB) over mid grey by its alpha.
//! - **Masks** (a mask set): each pixel takes the colour of its strongest key, scaled by the
//!   key's value; keys get colours in key order.
//! - **Paths** and **Points**: drawn over a backdrop picture (a height, or plain paper).
//!
//! Only `+ - * / sqrt` and rounding in f64, one thread: the same bytes on every run and machine.

use crate::cmd::eval::hillshade;
use std::sync::Arc;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::MaskSet;
use terrane_core::paths::PathSet;
use terrane_core::points::PointSet;
use terrane_core::region::Region;

/// An 8-bit RGBA picture, rows north first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

/// An sRGB colour, 8 bits a channel.
pub type Rgb = [u8; 3];

/// Hypsometric tint from low to high ground (own choice after the usual atlas tints: green
/// lowland, olive and brown upland, white summits).
const HEIGHT_RAMP: [(f64, Rgb); 5] = [
    (0.0, [70, 112, 70]),
    (0.3, [150, 160, 100]),
    (0.6, [160, 128, 92]),
    (0.85, [190, 180, 170]),
    (1.0, [245, 245, 245]),
];

/// Water tint from the shore to the deepest point (own choice: light to dark blue).
const WATER_RAMP: [(f64, Rgb); 2] = [(0.0, [110, 170, 200]), (1.0, [25, 55, 105])];

/// Ramp of scalar maps (own choice: dark blue, teal, yellow; light grows with the value, so the
/// picture also reads in grey).
const SCALAR_RAMP: [(f64, Rgb); 3] = [
    (0.0, [30, 30, 90]),
    (0.5, [40, 150, 140]),
    (1.0, [250, 230, 80]),
];

/// Hillshade value of flat ground (`eval::hillshade`: round(255 / sqrt 2)); a shade above it
/// brightens the tint, below it darkens it.
const FLAT_SHADE: f64 = 180.0;

/// Mid grey: the ground under transparent colour and the zero of vectors.
const MID_GREY: Rgb = [128, 128, 128];

/// Paper under paths and points without a backdrop.
pub const PAPER: Rgb = [236, 234, 228];

/// Colour of drawn curves and of points.
const INK: Rgb = [200, 40, 30];

/// Colour of the knots of drawn curves.
const KNOT_INK: Rgb = [20, 20, 20];

/// Half the width of a drawn curve, in pixels.
const LINE_HALF_WIDTH_PX: f64 = 1.0;

/// Half the side of a knot square, in pixels.
const KNOT_HALF_SIDE_PX: i64 = 2;

/// Curves with more knots show only their line: dense knots would hide it.
const MAX_DRAWN_KNOTS: usize = 64;

/// Radius of a drawn point, in pixels.
const POINT_RADIUS_PX: f64 = 1.5;

/// Colours of the keys of a mask set, in key order (repeats after eight keys).
const KEY_COLOURS: [Rgb; 8] = [
    [240, 240, 250],
    [40, 110, 220],
    [230, 170, 40],
    [60, 170, 70],
    [200, 60, 50],
    [150, 90, 200],
    [60, 190, 200],
    [140, 100, 60],
];

impl Picture {
    /// A picture of one colour.
    pub fn filled(width: u32, height: u32, colour: Rgb) -> Self {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for _ in 0..u64::from(width) * u64::from(height) {
            rgba.extend_from_slice(&[colour[0], colour[1], colour[2], 255]);
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    /// The picture of a field by its kind (see the module docs). Heights below `sea` (metres)
    /// are drawn as water.
    pub fn of_field(f: &Field, sea: Option<f32>) -> Self {
        match f.kind {
            FieldKind::Height => height_picture(f, sea),
            FieldKind::Mask => per_pixel(f, |v| grey(v[0])),
            FieldKind::Scalar => scalar_picture(f),
            FieldKind::Vector2 => per_pixel(f, vector_colour),
            FieldKind::Color => per_pixel(f, colour_over_grey),
        }
    }

    /// The picture of a mask set: the strongest key of each pixel in its colour.
    pub fn of_masks(set: &MaskSet, region: &Region) -> Self {
        let fields: Vec<&Arc<Field>> = set.maps.values().collect();
        let Some(first) = fields.first() else {
            return Self::filled(region.w, region.h, MID_GREY);
        };
        let (w, h) = (first.w(), first.h());
        let mut pic = Self::filled(w, h, [0, 0, 0]);
        for y in 0..h {
            for x in 0..w {
                let strongest = fields
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (i, f.get(x, y, 0).unwrap_or(0.0)))
                    .fold(
                        (0, 0.0_f32),
                        |best, cur| if cur.1 > best.1 { cur } else { best },
                    );
                let colour = scale(KEY_COLOURS[strongest.0 % KEY_COLOURS.len()], strongest.1);
                pic.put(x, h - 1 - y, colour);
            }
        }
        pic
    }

    /// Draws curves (red, 2 px wide) and their knots (dark squares, for curves of at most
    /// [`MAX_DRAWN_KNOTS`] knots) over the picture, which covers `region`.
    pub fn draw_paths(&mut self, set: &PathSet, region: &Region) {
        let tolerance = terrane_core::paths::draw_tolerance(region.px);
        for curve in &set.paths {
            let points: Vec<[f64; 2]> = curve
                .flatten(tolerance)
                .iter()
                .map(|p| self.to_pixel(region, [p.x, p.y]))
                .collect();
            for pair in points.windows(2) {
                self.line(pair[0], pair[1]);
            }
            if curve.knots.len() > MAX_DRAWN_KNOTS {
                continue;
            }
            for k in &curve.knots {
                let [x, y] = self.to_pixel(region, [k.pos.x, k.pos.y]);
                self.square(x, y, KNOT_HALF_SIDE_PX, KNOT_INK);
            }
        }
    }

    /// Draws every point as a small red dot over the picture, which covers `region`.
    pub fn draw_points(&mut self, set: &PointSet, region: &Region) {
        for &pos in &set.pos {
            let [x, y] = self.to_pixel(region, pos);
            self.disc(x, y, POINT_RADIUS_PX, INK);
        }
    }

    /// Pixel position (column, row from the north edge) of a world position; pixel centres sit
    /// at whole numbers plus one half.
    fn to_pixel(&self, region: &Region, pos: [f64; 2]) -> [f64; 2] {
        let col = (pos[0] - region.origin.x) / region.px;
        let row = f64::from(self.height) - (pos[1] - region.origin.y) / region.px;
        [col, row]
    }

    /// A line `LINE_HALF_WIDTH_PX` thick, stamped every half pixel along its length.
    fn line(&mut self, a: [f64; 2], b: [f64; 2]) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let length = (dx * dx + dy * dy).sqrt();
        let steps = (length * 2.0).ceil().max(1.0) as u32;
        for i in 0..=steps {
            let t = f64::from(i) / f64::from(steps);
            self.disc(a[0] + dx * t, a[1] + dy * t, LINE_HALF_WIDTH_PX, INK);
        }
    }

    /// Fills the pixels whose centres lie within `radius` of (x, y).
    fn disc(&mut self, x: f64, y: f64, radius: f64, colour: Rgb) {
        let reach = radius.ceil() as i64 + 1;
        let (cx, cy) = (x.floor() as i64, y.floor() as i64);
        for py in cy - reach..=cy + reach {
            for px in cx - reach..=cx + reach {
                let (ddx, ddy) = (px as f64 + 0.5 - x, py as f64 + 0.5 - y);
                if ddx * ddx + ddy * ddy <= radius * radius {
                    self.put_signed(px, py, colour);
                }
            }
        }
    }

    /// Fills a square of side `2 * half + 1` around the pixel that holds (x, y).
    fn square(&mut self, x: f64, y: f64, half: i64, colour: Rgb) {
        let (cx, cy) = (x.floor() as i64, y.floor() as i64);
        for py in cy - half..=cy + half {
            for px in cx - half..=cx + half {
                self.put_signed(px, py, colour);
            }
        }
    }

    /// Sets a pixel given by signed coordinates; pixels outside the picture are skipped.
    fn put_signed(&mut self, x: i64, y: i64, colour: Rgb) {
        if (0..i64::from(self.width)).contains(&x) && (0..i64::from(self.height)).contains(&y) {
            self.put(x as u32, y as u32, colour);
        }
    }

    /// Sets pixel (x, row) where row 0 is the north edge.
    fn put(&mut self, x: u32, row: u32, colour: Rgb) {
        let i = (row as usize * self.width as usize + x as usize) * 4;
        self.rgba[i..i + 3].copy_from_slice(&colour);
        self.rgba[i + 3] = 255;
    }
}

/// A picture with one colour per pixel from the field's channels; field row 0 is south.
fn per_pixel(f: &Field, colour: impl Fn(&[f32]) -> Rgb) -> Picture {
    let (w, h) = (f.w(), f.h());
    let channels = usize::from(f.channels);
    let mut pic = Picture::filled(w, h, [0, 0, 0]);
    for y in 0..h {
        let row = f.row(y);
        for x in 0..w {
            let at = x as usize * channels;
            pic.put(x, h - 1 - y, colour(&row[at..at + channels]));
        }
    }
    pic
}

/// Hillshade times a tint: the hypsometric tint over the measured range of the land, and the
/// water tint by depth below `sea`.
fn height_picture(f: &Field, sea: Option<f32>) -> Picture {
    let shade = hillshade(f);
    let (lo, hi) = measured_range(f);
    let mut pic = match sea.map(f64::from) {
        Some(sea) if lo < sea => per_pixel(f, |v| {
            let h = f64::from(v[0]);
            if h < sea {
                ramp(&WATER_RAMP, unit(v[0], sea, lo))
            } else {
                ramp(&HEIGHT_RAMP, unit(v[0], sea, hi.max(sea)))
            }
        }),
        _ => per_pixel(f, |v| ramp(&HEIGHT_RAMP, unit(v[0], lo, hi))),
    };
    for (px, &s) in pic.rgba.chunks_exact_mut(4).zip(&shade) {
        let light = f64::from(s) / FLAT_SHADE;
        for c in &mut px[..3] {
            *c = to_byte(f64::from(*c) * light);
        }
    }
    pic
}

fn scalar_picture(f: &Field) -> Picture {
    let (lo, hi) = measured_range(f);
    per_pixel(f, |v| ramp(&SCALAR_RAMP, unit(v[0], lo, hi)))
}

/// The smallest and largest finite value of channel 0 (0, 0 when none is finite).
fn measured_range(f: &Field) -> (f64, f64) {
    let mut range: Option<(f64, f64)> = None;
    for y in 0..f.h() {
        for v in f.row(y).iter().step_by(usize::from(f.channels)) {
            let v = f64::from(*v);
            if v.is_finite() {
                range = Some(range.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))));
            }
        }
    }
    range.unwrap_or((0.0, 0.0))
}

/// `v` placed from `from` (0) to `to` (1), clamped; `to` may lie below `from`. An empty range
/// gives one half, NaN gives 0.
fn unit(v: f32, from: f64, to: f64) -> f64 {
    let v = f64::from(v);
    if !v.is_finite() {
        return 0.0;
    }
    if to == from {
        return 0.5;
    }
    ((v - from) / (to - from)).clamp(0.0, 1.0)
}

/// The colour of `t` (0..1) on a ramp of (position, colour) stops, mixed linearly.
fn ramp(stops: &[(f64, Rgb)], t: f64) -> Rgb {
    let mut below = stops[0];
    for &above in stops {
        if t <= above.0 {
            let span = above.0 - below.0;
            let mix = if span > 0.0 {
                (t - below.0) / span
            } else {
                0.0
            };
            return std::array::from_fn(|c| {
                to_byte(
                    f64::from(below.1[c]) + (f64::from(above.1[c]) - f64::from(below.1[c])) * mix,
                )
            });
        }
        below = above;
    }
    below.1
}

fn grey(v: f32) -> Rgb {
    let g = if v.is_finite() {
        to_byte(f64::from(v) * 255.0)
    } else {
        0
    };
    [g, g, g]
}

/// Direction and length of a vector: red grows to the east, green to the north; a unit vector
/// reaches the edge of the colour range.
fn vector_colour(v: &[f32]) -> Rgb {
    let (x, y) = (finite(v[0]), finite(v.get(1).copied().unwrap_or(0.0)));
    let length = (x * x + y * y).sqrt().max(1.0);
    let channel = |c: f64| to_byte(128.0 + 127.0 * c / length);
    [channel(x), channel(y), 128]
}

/// Linear RGBA over mid grey by alpha, encoded to sRGB.
fn colour_over_grey(v: &[f32]) -> Rgb {
    let alpha = v.get(3).map_or(1.0, |a| finite(*a).clamp(0.0, 1.0));
    std::array::from_fn(|c| {
        let linear = finite(v[c]).clamp(0.0, 1.0) as f32;
        let srgb = f64::from(terrane_color::oklab::srgb_encode(linear)) * 255.0;
        to_byte(srgb * alpha + f64::from(MID_GREY[c]) * (1.0 - alpha))
    })
}

fn scale(colour: Rgb, v: f32) -> Rgb {
    let v = finite(v).clamp(0.0, 1.0);
    colour.map(|c| to_byte(f64::from(c) * v))
}

fn finite(v: f32) -> f64 {
    if v.is_finite() { f64::from(v) } else { 0.0 }
}

/// Rounds and clamps to 0..=255.
fn to_byte(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::field::Field;

    fn region(w: u32, h: u32) -> Region {
        Region::on_grid(10.0, 0, 0, w, h)
    }

    fn field(kind: FieldKind, w: u32, h: u32, value: impl Fn(u32, u32) -> Vec<f32>) -> Field {
        let channels = kind.channels();
        let mut f = Field::new(kind, region(w, h));
        for y in 0..h {
            let row = f.row_mut(y);
            for x in 0..w {
                let at = (x * u32::from(channels)) as usize;
                row[at..at + usize::from(channels)].copy_from_slice(&value(x, y));
            }
        }
        f
    }

    fn pixel(p: &Picture, x: u32, row: u32) -> [u8; 4] {
        let i = (row * p.width + x) as usize * 4;
        [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2], p.rgba[i + 3]]
    }

    #[test]
    fn masks_are_grey_with_north_up() {
        // field row 0 is south: a mask that is 1 only on the south row shows white at the bottom
        let f = field(FieldKind::Mask, 2, 3, |_, y| {
            vec![if y == 0 { 1.0 } else { 0.0 }]
        });
        let p = Picture::of_field(&f, None);
        assert_eq!(pixel(&p, 0, 2), [255, 255, 255, 255]);
        assert_eq!(pixel(&p, 1, 0), [0, 0, 0, 255]);
    }

    #[test]
    fn flat_height_takes_the_middle_tint_and_flat_shade() {
        let f = field(FieldKind::Height, 4, 4, |_, _| vec![500.0]);
        let p = Picture::of_field(&f, None);
        let mid = ramp(&HEIGHT_RAMP, 0.5);
        assert_eq!(&pixel(&p, 1, 1)[..3], &mid);
    }

    #[test]
    fn heights_below_the_sea_are_water_by_depth() {
        let f = field(FieldKind::Height, 3, 1, |x, _| {
            vec![[-100.0, -50.0, 200.0][x as usize]]
        });
        let p = Picture::of_field(&f, Some(0.0));
        // flat rows shade as flat ground only where the neighbours are level; compare tints
        let deepest = pixel(&p, 0, 0);
        let shallow = pixel(&p, 1, 0);
        assert!(
            deepest[2] > deepest[0] && shallow[2] > shallow[0],
            "{deepest:?} {shallow:?}"
        );
        assert!(Picture::of_field(&f, None).rgba != p.rgba);
    }

    #[test]
    fn scalars_span_the_ramp_over_the_measured_range() {
        let f = field(FieldKind::Scalar, 2, 1, |x, _| vec![x as f32 * 7.0 - 3.0]);
        let p = Picture::of_field(&f, None);
        assert_eq!(&pixel(&p, 0, 0)[..3], &SCALAR_RAMP[0].1);
        assert_eq!(&pixel(&p, 1, 0)[..3], &SCALAR_RAMP[2].1);
    }

    #[test]
    fn transparent_colour_shows_mid_grey() {
        let f = field(FieldKind::Color, 1, 1, |_, _| vec![1.0, 0.0, 0.0, 0.0]);
        assert_eq!(&pixel(&Picture::of_field(&f, None), 0, 0)[..3], &MID_GREY);
        let f = field(FieldKind::Color, 1, 1, |_, _| vec![1.0, 0.0, 0.0, 1.0]);
        assert_eq!(
            &pixel(&Picture::of_field(&f, None), 0, 0)[..3],
            &[255, 0, 0]
        );
    }

    #[test]
    fn vectors_point_by_colour() {
        let f = field(FieldKind::Vector2, 1, 1, |_, _| vec![1.0, 0.0]);
        assert_eq!(
            &pixel(&Picture::of_field(&f, None), 0, 0)[..3],
            &[255, 128, 128]
        );
    }

    #[test]
    fn nan_values_do_not_panic() {
        let f = field(FieldKind::Height, 3, 3, |_, _| vec![f32::NAN]);
        assert_eq!(Picture::of_field(&f, None).rgba.len(), 36);
    }

    #[test]
    fn mask_sets_colour_each_pixel_by_its_strongest_key() {
        let r = region(2, 1);
        let mut set = MaskSet::default();
        let a = field(FieldKind::Mask, 2, 1, |x, _| {
            vec![if x == 0 { 1.0 } else { 0.2 }]
        });
        let b = field(FieldKind::Mask, 2, 1, |x, _| {
            vec![if x == 0 { 0.1 } else { 0.5 }]
        });
        set.insert("snow", Arc::new(a)).unwrap();
        set.insert("water", Arc::new(b)).unwrap();
        let p = Picture::of_masks(&set, &r);
        assert_eq!(&pixel(&p, 0, 0)[..3], &KEY_COLOURS[0]);
        assert_eq!(&pixel(&p, 1, 0)[..3], &scale(KEY_COLOURS[1], 0.5));
    }

    #[test]
    fn curves_and_points_are_drawn_inside_the_picture_only() {
        use glam::DVec2;
        use terrane_core::paths::{Knot, PathCurve};
        let r = region(20, 20);
        let mut p = Picture::filled(20, 20, PAPER);
        let curve = PathCurve {
            knots: vec![
                Knot::at(DVec2::new(5.0, 100.0)),
                Knot::at(DVec2::new(500.0, 100.0)),
            ],
            ..PathCurve::default()
        };
        p.draw_paths(&PathSet { paths: vec![curve] }, &r);
        // the line runs along world y = 100 m: row 10 from the north of a 20-row picture
        assert_eq!(&pixel(&p, 10, 10)[..3], &INK);
        assert_eq!(&pixel(&p, 10, 3)[..3], &PAPER);
        let mut points = PointSet::default();
        points.pos.push([55.0, 155.0]);
        let mut q = Picture::filled(20, 20, PAPER);
        q.draw_points(&points, &r);
        assert_eq!(&pixel(&q, 5, 4)[..3], &INK);
    }
}
