//! The pictures of the card previews (HL19; own design): a node's output at 256 px made into a
//! thumbnail of at most [`THUMB_PX`] pixels a side, in one of five [`PreviewMode`]s.
//!
//! - **Grey** and **Color ramp** map the value range of the output linearly; the ramp uses the
//!   five stops of the viewport's Height ramp (`terrane-view/shaders/overlay.wgsl`, `v2_ramp`),
//!   so a card and the viewport show a height in the same colour.
//! - **Hillshade** lights the surface from the north-west at 45 degrees, the usual cartographic
//!   sun (Imhof 1982, *Cartographic Relief Presentation*), with gradients after Horn (1981,
//!   "Hill shading and the reflectance map", Proc. IEEE 69(1)).
//! - **Histogram** counts the values in [`HISTOGRAM_BINS`] bins (the inspector's histogram type).
//! - **Slope and elevation** is the joint density of slope (up) against elevation (across),
//!   shaded by the logarithm of the count, with the hypsometric curve of Strahler (1952,
//!   "Hypsometric (area-altitude) analysis of erosional topography", GSA Bulletin 63) drawn over
//!   it: for each relative elevation, the fraction of the area that lies higher. The summary
//!   gives the hypsometric integral, computed as the elevation-relief ratio
//!   `(mean - min) / (max - min)`, which Pike and Wilson (1971, GSA Bulletin 82) showed equal to
//!   the integral.
//!
//! The two plots are alpha masks ([`Thumbnail::plot`]): the card tints them with the theme's
//! colours, so the worker thread needs no theme. Everything here is pure and runs on the
//! preview worker, never on the UI thread.

use egui::{Color32, ColorImage, Rgba};
use terrane_core::data::Data;
use terrane_core::field::{Field, FieldKind};
use terrane_ui_kit::widgets::range_histogram::Histogram;

/// Longest side of a thumbnail in pixels (the plan asks for 64 to 128; 128 is 1:1 on a card at
/// 100 % zoom).
pub const THUMB_PX: usize = 128;
/// Bins of the Histogram preview (two pixels a bin at [`THUMB_PX`]).
pub const HISTOGRAM_BINS: usize = 64;
/// Bins on each axis of the Slope and elevation density (two pixels a bin at [`THUMB_PX`]).
pub const DENSITY_BINS: usize = 64;
/// Points of the hypsometric curve.
pub const CURVE_POINTS: usize = 64;
/// Azimuth of the hillshade sun, degrees clockwise from north (north-west; Imhof 1982).
const SUN_AZIMUTH_DEG: f32 = 315.0;
/// Altitude of the hillshade sun above the horizon, degrees (Imhof 1982).
const SUN_ALTITUDE_DEG: f32 = 45.0;
/// Light that reaches a face turned away from the sun, so shadows keep their shape (0..1).
const HILLSHADE_AMBIENT: f32 = 0.18;
/// The smallest slope axis of the density plot, degrees (a flat output still gets an axis).
const MIN_SLOPE_AXIS_DEG: f32 = 1.0;
/// The five stops of the viewport's Height ramp, display-linear RGB (overlay.wgsl `v2_ramp`):
/// deep blue, teal, green, ochre, near white.
const RAMP_STOPS: [[f32; 3]; 5] = [
    [0.02, 0.05, 0.25],
    [0.02, 0.30, 0.35],
    [0.18, 0.45, 0.08],
    [0.62, 0.42, 0.10],
    [0.92, 0.90, 0.86],
];

/// What a card preview shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PreviewMode {
    Grey,
    ColorRamp,
    Hillshade,
    Histogram,
    SlopeElevation,
}

impl PreviewMode {
    /// Every mode in menu order.
    pub const ALL: [PreviewMode; 5] = [
        PreviewMode::Grey,
        PreviewMode::ColorRamp,
        PreviewMode::Hillshade,
        PreviewMode::Histogram,
        PreviewMode::SlopeElevation,
    ];

    /// The label in the card menu (docs/names.md, HL19 row).
    pub const fn label(self) -> &'static str {
        match self {
            PreviewMode::Grey => "Grey",
            PreviewMode::ColorRamp => "Color ramp",
            PreviewMode::Hillshade => "Hillshade",
            PreviewMode::Histogram => "Histogram",
            PreviewMode::SlopeElevation => "Slope and elevation",
        }
    }

    /// The id stored in the document setting.
    pub const fn id(self) -> &'static str {
        match self {
            PreviewMode::Grey => "grey",
            PreviewMode::ColorRamp => "ramp",
            PreviewMode::Hillshade => "hillshade",
            PreviewMode::Histogram => "histogram",
            PreviewMode::SlopeElevation => "slope_elevation",
        }
    }

    /// The mode of a stored id.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    /// The mode of a menu label.
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.label() == label)
    }

    /// Whether the mode draws a plot (tinted alpha mask) rather than a picture of the terrain.
    pub const fn is_plot(self) -> bool {
        matches!(self, PreviewMode::Histogram | PreviewMode::SlopeElevation)
    }
}

/// A finished preview picture.
#[derive(Clone, Debug)]
pub struct Thumbnail {
    pub image: ColorImage,
    /// The image is an alpha mask to tint with the theme (the two plots).
    pub plot: bool,
    /// A curve over the plot (the hypsometric curve), points in 0..1 with y up.
    pub curve: Vec<[f32; 2]>,
    /// One line for the card tooltip and the script probe.
    pub summary: String,
}

/// Whether the output is a colour output: its picture shows its own colours in every mode.
pub fn is_colour(data: &Data) -> bool {
    matches!(data, Data::Field(f) if f.kind == FieldKind::Color)
}

/// The thumbnail of an output in `mode`; an error text for data that has no picture.
pub fn render(data: &Data, mode: PreviewMode) -> Result<Thumbnail, String> {
    match data {
        Data::Field(f) if f.kind == FieldKind::Color => Ok(colour_thumbnail(f)),
        Data::Field(f) => render_raster(&Raster::of(f), mode),
        Data::Masks(set) => match set.maps.values().next() {
            Some(f) => render_raster(&Raster::of(f), mode),
            None => Err("The mask set is empty".into()),
        },
        Data::Paths(_) => Err("Paths have no preview picture".into()),
        Data::Points(_) => Err("Points have no preview picture".into()),
    }
}

/// One channel of a field with its pixel size.
#[derive(Clone, Debug, PartialEq)]
pub struct Raster {
    pub w: usize,
    pub h: usize,
    pub values: Vec<f32>,
    /// Pixel size in metres.
    pub cell_m: f32,
    /// Heights are in metres (the summary says so).
    pub metres: bool,
}

impl Raster {
    /// The first channel of `f`.
    pub fn of(f: &Field) -> Self {
        let stride = usize::from(f.channels.max(1));
        Self {
            w: f.w() as usize,
            h: f.h() as usize,
            values: f.data().iter().step_by(stride).copied().collect(),
            cell_m: f.region.px as f32,
            metres: f.kind == FieldKind::Height,
        }
    }

    fn at(&self, x: usize, y: usize) -> f32 {
        self.values[y * self.w + x]
    }

    /// The value at a clamped position (edges repeat), for the 3 x 3 gradient.
    fn clamped(&self, x: isize, y: isize) -> f32 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.at(x, y)
    }

    /// Smallest and largest finite value.
    pub fn range(&self) -> Option<(f32, f32)> {
        self.values
            .iter()
            .copied()
            .filter(|v| v.is_finite())
            .fold(None, |acc, v| match acc {
                None => Some((v, v)),
                Some((lo, hi)) => Some((lo.min(v), hi.max(v))),
            })
    }

    /// Horn's (1981) gradient (dz/dx east, dz/dy down the rows) at a pixel, in value per metre.
    fn gradient(&self, x: usize, y: usize) -> (f32, f32) {
        let (x, y) = (x as isize, y as isize);
        let z = |dx: isize, dy: isize| {
            let v = self.clamped(x + dx, y + dy);
            if v.is_finite() { v } else { 0.0 }
        };
        let dzdx = (z(1, -1) + 2.0 * z(1, 0) + z(1, 1)) - (z(-1, -1) + 2.0 * z(-1, 0) + z(-1, 1));
        let dzdy = (z(-1, 1) + 2.0 * z(0, 1) + z(1, 1)) - (z(-1, -1) + 2.0 * z(0, -1) + z(1, -1));
        let scale = 8.0 * self.cell_m.max(f32::MIN_POSITIVE);
        (dzdx / scale, dzdy / scale)
    }

    /// The raster averaged down so its longest side is at most `max_side` pixels (area
    /// average; non-finite values are left out of a pixel's mean).
    pub fn downsample(&self, max_side: usize) -> Raster {
        let longest = self.w.max(self.h).max(1);
        if longest <= max_side {
            return self.clone();
        }
        let tw = (self.w * max_side).div_ceil(longest).max(1);
        let th = (self.h * max_side).div_ceil(longest).max(1);
        let mut values = Vec::with_capacity(tw * th);
        for ty in 0..th {
            for tx in 0..tw {
                let xs = source_span(tx, tw, self.w);
                values.push(self.mean_of(xs, source_span(ty, th, self.h)));
            }
        }
        Raster {
            w: tw,
            h: th,
            values,
            cell_m: self.cell_m * self.w as f32 / tw as f32,
            metres: self.metres,
        }
    }

    fn mean_of(&self, xs: std::ops::Range<usize>, ys: std::ops::Range<usize>) -> f32 {
        let (mut sum, mut n) = (0.0_f64, 0_u32);
        for y in ys {
            for x in xs.clone() {
                let v = self.at(x, y);
                if v.is_finite() {
                    sum += f64::from(v);
                    n += 1;
                }
            }
        }
        if n == 0 {
            f32::NAN
        } else {
            (sum / f64::from(n)) as f32
        }
    }

    /// A value as the summary writes it ("1,840 m" for heights, "0.25" for others).
    fn format(&self, v: f32) -> String {
        if self.metres {
            format!("{} m", thousands(v.round() as i64))
        } else {
            format!("{v:.2}")
        }
    }
}

/// The source pixels `i * n / count .. (i + 1) * n / count` that target pixel `i` of `count`
/// covers (at least one).
fn source_span(i: usize, count: usize, n: usize) -> std::ops::Range<usize> {
    let start = i * n / count;
    start..((i + 1) * n / count).max(start + 1)
}

fn render_raster(raster: &Raster, mode: PreviewMode) -> Result<Thumbnail, String> {
    let Some((min, max)) = raster.range() else {
        return Err("The output has no finite values".into());
    };
    let range = format!("{} to {}", raster.format(min), raster.format(max));
    let small = raster.downsample(THUMB_PX);
    let picture = |image: ColorImage, what: &str| Thumbnail {
        image,
        plot: false,
        curve: Vec::new(),
        summary: format!("{what} · {range}"),
    };
    Ok(match mode {
        PreviewMode::Grey => picture(map_values(&small, (min, max), grey), "Grey"),
        PreviewMode::ColorRamp => picture(map_values(&small, (min, max), ramp), "Color ramp"),
        PreviewMode::Hillshade => picture(hillshade(&small), "Hillshade"),
        PreviewMode::Histogram => histogram(raster, &range),
        PreviewMode::SlopeElevation => slope_elevation(raster, (min, max), &range),
    })
}

/// Every pixel through `colour` of its value scaled to 0..1 over `range` (non-finite: clear).
fn map_values(r: &Raster, (min, max): (f32, f32), colour: fn(f32) -> Color32) -> ColorImage {
    let span = (max - min).max(f32::MIN_POSITIVE);
    let pixels = r
        .values
        .iter()
        .map(|v| {
            if v.is_finite() {
                colour(((v - min) / span).clamp(0.0, 1.0))
            } else {
                Color32::TRANSPARENT
            }
        })
        .collect();
    ColorImage::new([r.w, r.h], pixels)
}

/// Linear grey of `t` in 0..1 (as a display value, like the viewport's grey maps).
pub fn grey(t: f32) -> Color32 {
    Color32::from_gray((t.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The viewport's Height ramp at `t` in 0..1 ([`RAMP_STOPS`], display-linear, gamma encoded).
pub fn ramp(t: f32) -> Color32 {
    let x = t.clamp(0.0, 1.0) * (RAMP_STOPS.len() - 1) as f32;
    let i = (x.floor() as usize).min(RAMP_STOPS.len() - 2);
    let f = x - i as f32;
    let (a, b) = (RAMP_STOPS[i], RAMP_STOPS[i + 1]);
    let mix = |k: usize| a[k] + (b[k] - a[k]) * f;
    Color32::from(Rgba::from_rgb(mix(0), mix(1), mix(2)))
}

/// Lambert shading of the surface under the north-west sun, with an ambient floor.
pub fn hillshade(r: &Raster) -> ColorImage {
    let light = sun_direction();
    let mut pixels = Vec::with_capacity(r.w * r.h);
    for y in 0..r.h {
        for x in 0..r.w {
            if !r.at(x, y).is_finite() {
                pixels.push(Color32::TRANSPARENT);
                continue;
            }
            let (dzdx, dzdy) = r.gradient(x, y);
            let normal = [-dzdx, -dzdy, 1.0];
            let len = (normal[0] * normal[0] + normal[1] * normal[1] + 1.0).sqrt();
            let lit = (normal[0] * light[0] + normal[1] * light[1] + normal[2] * light[2]) / len;
            pixels.push(grey(
                HILLSHADE_AMBIENT + (1.0 - HILLSHADE_AMBIENT) * lit.max(0.0),
            ));
        }
    }
    ColorImage::new([r.w, r.h], pixels)
}

/// The unit vector towards the sun in image axes (x east, y down the rows, z up).
fn sun_direction() -> [f32; 3] {
    let (az, alt) = (SUN_AZIMUTH_DEG.to_radians(), SUN_ALTITUDE_DEG.to_radians());
    // north is up the image, so "towards north" is -y
    [alt.cos() * az.sin(), -alt.cos() * az.cos(), alt.sin()]
}

/// Columns of the value histogram, as an alpha mask.
fn histogram(r: &Raster, range: &str) -> Thumbnail {
    let mut image = blank_plot();
    if let Some(h) = Histogram::from_values(&r.values, 1, HISTOGRAM_BINS) {
        let peak = h.peak().max(1) as f32;
        let bin_px = THUMB_PX / h.counts().len();
        for (bin, count) in h.counts().iter().enumerate() {
            let rows = ((*count as f32 / peak) * THUMB_PX as f32).round() as usize;
            fill_column(&mut image, bin * bin_px, bin_px, rows, 255);
        }
    }
    Thumbnail {
        image,
        plot: true,
        curve: Vec::new(),
        summary: format!("Histogram · {range}"),
    }
}

/// The joint density of slope against elevation with the hypsometric curve.
fn slope_elevation(r: &Raster, (min, max): (f32, f32), range: &str) -> Thumbnail {
    let slopes = slopes_deg(r);
    let slope_axis = slopes
        .iter()
        .copied()
        .filter(|s| s.is_finite())
        .fold(MIN_SLOPE_AXIS_DEG, f32::max);
    let counts = density_counts(r, &slopes, (min, max), slope_axis);
    let image = density_image(&counts);
    let curve = hypsometric_curve(r, (min, max));
    let integral = hypsometric_integral(r, (min, max)).unwrap_or(0.0);
    Thumbnail {
        image,
        plot: true,
        curve,
        summary: format!(
            "Slope and elevation · {range} · slopes to {slope_axis:.0}° · hypsometric integral \
             {integral:.2}"
        ),
    }
}

/// Slope of every pixel in degrees (NaN where the value is not finite).
fn slopes_deg(r: &Raster) -> Vec<f32> {
    let mut out = Vec::with_capacity(r.w * r.h);
    for y in 0..r.h {
        for x in 0..r.w {
            if r.at(x, y).is_finite() {
                let (dzdx, dzdy) = r.gradient(x, y);
                out.push((dzdx * dzdx + dzdy * dzdy).sqrt().atan().to_degrees());
            } else {
                out.push(f32::NAN);
            }
        }
    }
    out
}

/// Counts per (slope row from the top, elevation column) bin.
fn density_counts(r: &Raster, slopes: &[f32], (min, max): (f32, f32), axis: f32) -> Vec<u32> {
    let mut counts = vec![0_u32; DENSITY_BINS * DENSITY_BINS];
    let span = (max - min).max(f32::MIN_POSITIVE);
    let last = (DENSITY_BINS - 1) as f32;
    for (v, s) in r.values.iter().zip(slopes) {
        if !(v.is_finite() && s.is_finite()) {
            continue;
        }
        let col = (((v - min) / span) * last).round() as usize;
        let row_up = ((s / axis).clamp(0.0, 1.0) * last).round() as usize;
        counts[(DENSITY_BINS - 1 - row_up) * DENSITY_BINS + col.min(DENSITY_BINS - 1)] += 1;
    }
    counts
}

/// The bins as an alpha mask, shaded by log(1 + count) so sparse bins stay visible.
fn density_image(counts: &[u32]) -> ColorImage {
    let mut image = blank_plot();
    let peak = counts.iter().copied().max().unwrap_or(0);
    if peak == 0 {
        return image;
    }
    let scale = (1.0 + peak as f32).ln();
    let bin_px = THUMB_PX / DENSITY_BINS;
    for (i, count) in counts.iter().enumerate().filter(|(_, c)| **c > 0) {
        let alpha = ((1.0 + *count as f32).ln() / scale * 255.0)
            .round()
            .max(1.0) as u8;
        let (row, col) = (i / DENSITY_BINS, i % DENSITY_BINS);
        for y in row * bin_px..(row + 1) * bin_px {
            for x in col * bin_px..(col + 1) * bin_px {
                image.pixels_mut()[y * THUMB_PX + x] = Color32::from_white_alpha(alpha);
            }
        }
    }
    image
}

/// Strahler's hypsometric curve, drawn over the density: for each relative elevation x, the
/// fraction y of the finite area at or above it.
pub fn hypsometric_curve(r: &Raster, (min, max): (f32, f32)) -> Vec<[f32; 2]> {
    let finite: Vec<f32> = r.values.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.is_empty() {
        return Vec::new();
    }
    let mut counts = vec![0_u32; CURVE_POINTS];
    let span = (max - min).max(f32::MIN_POSITIVE);
    let last = (CURVE_POINTS - 1) as f32;
    for v in &finite {
        counts[(((v - min) / span) * last).floor().clamp(0.0, last) as usize] += 1;
    }
    let total = finite.len() as f32;
    let mut above = total;
    let mut curve = Vec::with_capacity(CURVE_POINTS);
    for (i, c) in counts.iter().enumerate() {
        curve.push([i as f32 / last, above / total]);
        above -= *c as f32;
    }
    curve
}

/// The hypsometric integral as the elevation-relief ratio (Pike and Wilson 1971).
pub fn hypsometric_integral(r: &Raster, (min, max): (f32, f32)) -> Option<f32> {
    let (sum, n) = r
        .values
        .iter()
        .filter(|v| v.is_finite())
        .fold((0.0_f64, 0_u64), |(s, n), v| (s + f64::from(*v), n + 1));
    if n == 0 || max <= min {
        return None;
    }
    let mean = (sum / n as f64) as f32;
    Some(((mean - min) / (max - min)).clamp(0.0, 1.0))
}

/// The colours of a colour output (linear RGBA, gamma encoded for display), averaged down.
fn colour_thumbnail(f: &Field) -> Thumbnail {
    let channel = |c: usize| {
        let stride = usize::from(f.channels.max(1));
        let mut r = Raster::of(f);
        r.values = f.data().iter().skip(c).step_by(stride).copied().collect();
        r.downsample(THUMB_PX)
    };
    let (red, green, blue) = (channel(0), channel(1), channel(2));
    let pixels = (0..red.values.len())
        .map(|i| {
            let c = |r: &Raster| r.values[i].clamp(0.0, 1.0);
            Color32::from(Rgba::from_rgb(c(&red), c(&green), c(&blue)))
        })
        .collect();
    Thumbnail {
        image: ColorImage::new([red.w, red.h], pixels),
        plot: false,
        curve: Vec::new(),
        summary: "Colors of the output".into(),
    }
}

/// An empty (clear) plot of [`THUMB_PX`] square.
fn blank_plot() -> ColorImage {
    ColorImage::new(
        [THUMB_PX, THUMB_PX],
        vec![Color32::TRANSPARENT; THUMB_PX * THUMB_PX],
    )
}

/// Fill `rows` pixels from the bottom of the columns `x0 .. x0 + width` with white at `alpha`.
fn fill_column(image: &mut ColorImage, x0: usize, width: usize, rows: usize, alpha: u8) {
    let [w, h] = image.resolution();
    for y in h.saturating_sub(rows)..h {
        for x in x0..(x0 + width).min(w) {
            image.pixels_mut()[y * w + x] = Color32::from_white_alpha(alpha);
        }
    }
}

/// An integer with thousands separators ("12,400").
fn thousands(v: i64) -> String {
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if v < 0 { format!("-{out}") } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use terrane_core::region::Region;

    /// A height field of `n` x `n` pixels of 10 m from a function of the pixel.
    fn height(n: u32, f: impl Fn(u32, u32) -> f32) -> Field {
        let region = Region::on_grid(10.0, 0, 0, n, n);
        Field::from_fn(FieldKind::Height, region, move |x, y, _| f(x, y))
    }

    fn render_field(f: Field, mode: PreviewMode) -> Thumbnail {
        render(&Data::Field(Arc::new(f)), mode).expect("thumbnail")
    }

    #[test]
    fn modes_round_trip_through_their_ids_and_labels() {
        for m in PreviewMode::ALL {
            assert_eq!(PreviewMode::from_id(m.id()), Some(m));
            assert_eq!(PreviewMode::from_label(m.label()), Some(m));
        }
        assert_eq!(PreviewMode::from_id("sepia"), None);
    }

    #[test]
    fn a_256_px_output_becomes_a_128_px_area_average() {
        let f = height(256, |x, _| if x % 2 == 0 { 0.0 } else { 100.0 });
        let small = Raster::of(&f).downsample(THUMB_PX);
        assert_eq!((small.w, small.h), (128, 128));
        assert!(small.values.iter().all(|v| (*v - 50.0).abs() < 1e-4));
        assert_eq!(small.cell_m, 20.0);
    }

    #[test]
    fn a_wide_output_keeps_its_aspect() {
        let region = Region::on_grid(1.0, 0, 0, 256, 64);
        let f = Field::from_fn(FieldKind::Mask, region, |_, _, _| 0.5);
        let t = render_field(f, PreviewMode::Grey);
        assert_eq!(t.image.resolution(), [128, 32]);
    }

    #[test]
    fn grey_runs_from_black_at_the_lowest_to_white_at_the_highest_value() {
        let t = render_field(height(4, |x, _| x as f32 * 100.0), PreviewMode::Grey);
        assert_eq!(t.image.pixels()[0], Color32::BLACK);
        assert_eq!(t.image.pixels()[3], Color32::WHITE);
        assert_eq!(t.summary, "Grey · 0 m to 300 m");
    }

    #[test]
    fn the_ramp_starts_deep_blue_and_ends_near_white() {
        let low = ramp(0.0);
        let high = ramp(1.0);
        assert!(low.b() > low.r() && low.b() > low.g());
        assert!(high.r() > 230 && high.g() > 230);
    }

    #[test]
    fn a_slope_facing_the_north_west_sun_is_brighter_than_one_facing_away() {
        // height rises to the east: the face looks west, towards the sun
        let west_facing = render_field(height(8, |x, _| x as f32 * 10.0), PreviewMode::Hillshade);
        let east_facing =
            render_field(height(8, |x, _| -(x as f32) * 10.0), PreviewMode::Hillshade);
        let flat = render_field(height(8, |_, _| 5.0), PreviewMode::Hillshade);
        let lum = |t: &Thumbnail| t.image.pixels()[4 * 8 + 4].r();
        assert!(lum(&west_facing) > lum(&flat), "west-facing face is lit");
        assert!(
            lum(&east_facing) < lum(&flat),
            "east-facing face is in shade"
        );
        assert!(lum(&east_facing) > 0, "ambient keeps shadows from black");
    }

    #[test]
    fn the_histogram_is_a_tinted_mask_with_full_columns_at_the_peak() {
        let t = render_field(height(16, |_, _| 7.0), PreviewMode::Histogram);
        assert!(t.plot);
        assert_eq!(t.image.resolution(), [THUMB_PX, THUMB_PX]);
        let filled = t.image.pixels().iter().filter(|p| p.a() == 255).count();
        assert_eq!(filled, 2 * THUMB_PX, "one bin of two columns, full height");
    }

    #[test]
    fn a_linear_ramp_has_a_hypsometric_integral_of_one_half() {
        let r = Raster::of(&height(64, |x, _| x as f32));
        let hi = hypsometric_integral(&r, (0.0, 63.0)).expect("integral");
        assert!((hi - 0.5).abs() < 1e-3, "{hi}");
        let curve = hypsometric_curve(&r, (0.0, 63.0));
        assert_eq!(curve.len(), CURVE_POINTS);
        assert_eq!(
            curve[0],
            [0.0, 1.0],
            "all the area lies at or above the lowest point"
        );
        assert!(
            curve.windows(2).all(|w| w[1][1] <= w[0][1]),
            "the curve falls"
        );
    }

    #[test]
    fn the_density_puts_a_steep_plane_high_and_states_its_slope() {
        // 10 m per 10 m pixel: 45 degrees everywhere
        let t = render_field(
            height(32, |x, _| x as f32 * 10.0),
            PreviewMode::SlopeElevation,
        );
        assert!(t.plot);
        assert!(t.summary.contains("slopes to 45°"), "{}", t.summary);
        assert!(
            t.summary.contains("hypsometric integral 0.50"),
            "{}",
            t.summary
        );
        let top_rows = &t.image.pixels()[..2 * THUMB_PX];
        assert!(
            top_rows.iter().any(|p| p.a() > 0),
            "the plane sits at the top of the axis"
        );
    }

    #[test]
    fn paths_and_points_have_no_picture() {
        let paths = Data::Paths(Arc::default());
        assert!(render(&paths, PreviewMode::Grey).is_err());
    }

    #[test]
    fn non_finite_values_are_clear_and_a_field_without_values_is_an_error() {
        let t = render_field(
            height(4, |x, _| if x == 0 { f32::NAN } else { 1.0 }),
            PreviewMode::Grey,
        );
        assert_eq!(t.image.pixels()[0], Color32::TRANSPARENT);
        let none = height(4, |_, _| f32::NAN);
        assert!(render(&Data::Field(Arc::new(none)), PreviewMode::Grey).is_err());
    }

    #[test]
    fn large_heights_get_thousands_separators() {
        assert_eq!(thousands(1840), "1,840");
        assert_eq!(thousands(-12400), "-12,400");
        assert_eq!(thousands(999), "999");
    }
}
