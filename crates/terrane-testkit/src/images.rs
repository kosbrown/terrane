//! Hillshade and false-colour PNG writers for test output and goldens (plan 9).
//!
//! Owner: E7.
//!
//! Images are north-up: field row 0 is the south edge (plan 2.2), so it becomes the last image
//! row. Colour fields are linear Rec.709 and are written sRGB-encoded.

use std::io::Write;
use std::path::Path;
use terrane_color::{Gradient, Rgba};
use terrane_core::field::{Field, FieldKind};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ImageError {
    #[error("image io: {0}")]
    Io(#[from] std::io::Error),
    #[error("png: {0}")]
    Png(String),
    #[error("image: {0}")]
    Shape(String),
}

/// Light and exaggeration of [`hillshade`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadeOpts {
    /// Sun direction in degrees clockwise from north.
    pub azimuth_deg: f64,
    /// Sun height above the horizon in degrees.
    pub elevation_deg: f64,
    /// Vertical exaggeration.
    pub z_scale: f64,
}

impl Default for ShadeOpts {
    /// Sun from the north-west at 45 degrees, no exaggeration.
    fn default() -> Self {
        ShadeOpts {
            azimuth_deg: 315.0,
            elevation_deg: 45.0,
            z_scale: 1.0,
        }
    }
}

fn north_up_index(w: usize, h: usize, x: usize, y: usize) -> usize {
    (h - 1 - y) * w + x
}

/// Lambert hillshade of channel 0 (heights in metres, pixel size from the region): one byte per
/// pixel, north-up, `255 * max(0, n . l)`. Slopes use central differences (one-sided at the
/// edges). Non-finite heights give 0.
///
/// The CLI has its own hillshade (`terrane-cli` `cmd::eval::hillshade`: fixed sun as exact
/// constants, no libm). The two are kept apart on purpose: merging them would change the bits
/// of the testkit goldens or of the CLI hillshade PNG.
pub fn hillshade(f: &Field, o: ShadeOpts) -> Vec<u8> {
    let (w, h) = (f.region.w as usize, f.region.h as usize);
    let ch = f.channels as usize;
    let px = f.region.px;
    let at = |x: usize, y: usize| f.data()[(y * w + x) * ch] as f64 * o.z_scale;
    let az = o.azimuth_deg.to_radians();
    let el = o.elevation_deg.to_radians();
    let l = [az.sin() * el.cos(), az.cos() * el.cos(), el.sin()];
    let mut out = vec![0u8; w * h];
    if w == 0 || h == 0 {
        return out;
    }
    for y in 0..h {
        for x in 0..w {
            let (x0, x1) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (y0, y1) = (y.saturating_sub(1), (y + 1).min(h - 1));
            let dzdx = if x1 > x0 {
                (at(x1, y) - at(x0, y)) / ((x1 - x0) as f64 * px)
            } else {
                0.0
            };
            let dzdy = if y1 > y0 {
                (at(x, y1) - at(x, y0)) / ((y1 - y0) as f64 * px)
            } else {
                0.0
            };
            let n = [-dzdx, -dzdy, 1.0];
            let len = (n[0] * n[0] + n[1] * n[1] + 1.0).sqrt();
            let s = (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]) / len;
            let v = if s.is_finite() {
                (255.0 * s.max(0.0)).round().min(255.0) as u8
            } else {
                0
            };
            out[north_up_index(w, h, x, y)] = v;
        }
    }
    out
}

/// The default false-colour gradient: deep blue, teal, green, ochre, brown, near white.
pub fn default_gradient() -> Gradient {
    let c = [
        Rgba::rgb(0.02, 0.03, 0.20),
        Rgba::rgb(0.03, 0.30, 0.35),
        Rgba::rgb(0.10, 0.45, 0.08),
        Rgba::rgb(0.60, 0.50, 0.12),
        Rgba::rgb(0.30, 0.15, 0.06),
        Rgba::rgb(0.92, 0.92, 0.90),
    ];
    Gradient::from_colors_even(&c).unwrap_or_else(|_| Gradient::two(Rgba::BLACK, Rgba::WHITE))
}

/// False colour of channel 0: `t = (v - lo) / (hi - lo)` through `g`, RGBA8 sRGB, north-up.
/// `range = None` uses the finite min and max of the field. Non-finite values are magenta.
pub fn false_color(f: &Field, g: &Gradient, range: Option<(f32, f32)>) -> Vec<u8> {
    let (w, h) = (f.region.w as usize, f.region.h as usize);
    let ch = f.channels as usize;
    let (lo, hi) = range.unwrap_or_else(|| {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for v in f.data().chunks(ch.max(1)).map(|c| c[0]) {
            if v.is_finite() {
                lo = lo.min(v);
                hi = hi.max(v);
            }
        }
        if hi >= lo { (lo, hi) } else { (0.0, 1.0) }
    });
    let span = hi - lo;
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let v = f.data()[(y * w + x) * ch];
            let c = if !v.is_finite() {
                [255, 0, 255, 255]
            } else {
                let t = if span > 0.0 { (v - lo) / span } else { 0.5 };
                g.sample(t.clamp(0.0, 1.0)).to_srgb8()
            };
            let i = north_up_index(w, h, x, y) * 4;
            out[i..i + 4].copy_from_slice(&c);
        }
    }
    out
}

/// A Color field (4 channels, linear) as RGBA8 sRGB, north-up.
pub fn color_rgba8(f: &Field) -> Result<Vec<u8>, ImageError> {
    if f.kind != FieldKind::Color || f.channels != 4 {
        return Err(ImageError::Shape(format!(
            "need a 4-channel Color field, got {:?} with {} channels",
            f.kind, f.channels
        )));
    }
    let (w, h) = (f.region.w as usize, f.region.h as usize);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let s = &f.data()[(y * w + x) * 4..(y * w + x) * 4 + 4];
            let c = Rgba::new(s[0], s[1], s[2], s[3]).to_srgb8();
            let i = north_up_index(w, h, x, y) * 4;
            out[i..i + 4].copy_from_slice(&c);
        }
    }
    Ok(out)
}

/// Encode 8-bit pixels as PNG bytes (`channels` 1 = grey, 3 = RGB, 4 = RGBA).
pub fn encode_png(w: u32, h: u32, channels: u8, px: &[u8]) -> Result<Vec<u8>, ImageError> {
    let ct = match channels {
        1 => png::ColorType::Grayscale,
        3 => png::ColorType::Rgb,
        4 => png::ColorType::Rgba,
        n => return Err(ImageError::Shape(format!("{n} channels"))),
    };
    if px.len() != w as usize * h as usize * channels as usize || w == 0 || h == 0 {
        return Err(ImageError::Shape(format!(
            "{} bytes for {w} x {h} x {channels}",
            px.len()
        )));
    }
    let mut buf = Vec::new();
    {
        let mut e = png::Encoder::new(&mut buf, w, h);
        e.set_color(ct);
        e.set_depth(png::BitDepth::Eight);
        let mut wr = e
            .write_header()
            .map_err(|e| ImageError::Png(e.to_string()))?;
        wr.write_image_data(px)
            .map_err(|e| ImageError::Png(e.to_string()))?;
        wr.finish().map_err(|e| ImageError::Png(e.to_string()))?;
    }
    Ok(buf)
}

/// Write PNG bytes to a file (parent folders are created).
pub fn write_png(path: &Path, w: u32, h: u32, channels: u8, px: &[u8]) -> Result<(), ImageError> {
    let bytes = encode_png(w, h, channels, px)?;
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut f = std::fs::File::create(path)?;
    f.write_all(&bytes)?;
    Ok(())
}

/// Hillshade PNG of a height field.
pub fn write_hillshade_png(path: &Path, f: &Field, o: ShadeOpts) -> Result<(), ImageError> {
    write_png(path, f.region.w, f.region.h, 1, &hillshade(f, o))
}

/// False-colour PNG of channel 0 (`gradient = None`: [`default_gradient`]).
pub fn write_false_color_png(
    path: &Path,
    f: &Field,
    gradient: Option<&Gradient>,
    range: Option<(f32, f32)>,
) -> Result<(), ImageError> {
    let g = gradient.cloned().unwrap_or_else(default_gradient);
    write_png(path, f.region.w, f.region.h, 4, &false_color(f, &g, range))
}

/// PNG of a Color field.
pub fn write_color_png(path: &Path, f: &Field) -> Result<(), ImageError> {
    write_png(path, f.region.w, f.region.h, 4, &color_rgba8(f)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::region::Region;

    fn decode(bytes: &[u8]) -> (png::OutputInfo, Vec<u8>) {
        let d = png::Decoder::new(std::io::Cursor::new(bytes));
        let mut r = d.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        buf.truncate(info.buffer_size());
        (info, buf)
    }

    #[test]
    fn flat_ground_shades_at_sin_elevation() {
        let f = Field::filled(FieldKind::Height, Region::on_grid(10.0, 0, 0, 4, 3), 100.0);
        let s = hillshade(&f, ShadeOpts::default());
        let want = (255.0 * 45f64.to_radians().sin()).round() as u8;
        assert!(s.iter().all(|v| *v == want), "{s:?}");
        let low = hillshade(
            &f,
            ShadeOpts {
                elevation_deg: 90.0,
                ..ShadeOpts::default()
            },
        );
        assert!(low.iter().all(|v| *v == 255));
    }

    #[test]
    fn slope_facing_the_sun_is_brighter_and_north_is_up() {
        // heights rise to the north (y): the slope faces south
        let r = Region::on_grid(1.0, 0, 0, 3, 3);
        let f = Field::from_fn(FieldKind::Height, r, |_, y, _| y as f32);
        let from_south = ShadeOpts {
            azimuth_deg: 180.0,
            elevation_deg: 45.0,
            z_scale: 1.0,
        };
        let from_north = ShadeOpts {
            azimuth_deg: 0.0,
            ..from_south
        };
        // 45 degree slope lit along its normal: n . l = 1
        assert!(hillshade(&f, from_south).iter().all(|v| *v == 255));
        assert!(hillshade(&f, from_north).iter().all(|v| *v == 0));
        // a bump in the south-west corner shows in the bottom-left of the image
        let mut g = Field::new(FieldKind::Height, r);
        g.set(0, 0, 0, f32::NAN);
        let s = hillshade(&g, ShadeOpts::default());
        assert_eq!(s[6], 0); // image row 2 (south), column 0
        assert_ne!(s[2], 0);
    }

    #[test]
    fn false_color_ends_and_nan() {
        let r = Region::on_grid(1.0, 0, 0, 3, 1);
        let f = Field::from_vec(FieldKind::Height, r, 1, &[0.0, 10.0, f32::NAN]).unwrap();
        let g = Gradient::two(Rgba::BLACK, Rgba::WHITE);
        let c = false_color(&f, &g, None);
        assert_eq!(&c[0..4], &[0, 0, 0, 255]);
        assert_eq!(&c[4..8], &[255, 255, 255, 255]);
        assert_eq!(&c[8..12], &[255, 0, 255, 255]);
        let fixed = false_color(&f, &g, Some((-10.0, 10.0)));
        assert_eq!(&fixed[0..4], &g.sample(0.5).to_srgb8());
        // constant field: middle of the gradient
        let k = Field::filled(FieldKind::Mask, r, 3.0);
        let m = false_color(&k, &g, None);
        assert_eq!(&m[0..4], &g.sample(0.5).to_srgb8());
        assert_eq!(default_gradient().len(), 6);
    }

    #[test]
    fn color_field_is_srgb_encoded() {
        let r = Region::on_grid(1.0, 0, 0, 1, 2);
        let f = Field::from_vec(
            FieldKind::Color,
            r,
            4,
            &[
                1.0,
                0.0,
                0.0,
                1.0,
                0.214_041_14,
                0.214_041_14,
                0.214_041_14,
                1.0,
            ],
        )
        .unwrap();
        let c = color_rgba8(&f).unwrap();
        // row 1 (north) first
        assert_eq!(&c[0..4], &[128, 128, 128, 255]);
        assert_eq!(&c[4..8], &[255, 0, 0, 255]);
        assert!(color_rgba8(&Field::new(FieldKind::Height, r)).is_err());
    }

    #[test]
    fn png_round_trip_and_files() {
        let px = [0u8, 64, 128, 255, 1, 2];
        let b = encode_png(3, 2, 1, &px).unwrap();
        let (info, data) = decode(&b);
        assert_eq!((info.width, info.height), (3, 2));
        assert_eq!(info.color_type, png::ColorType::Grayscale);
        assert_eq!(data, px);
        assert!(encode_png(3, 2, 1, &px[..5]).is_err());
        assert!(encode_png(3, 2, 2, &px).is_err());
        assert!(encode_png(0, 2, 1, &[]).is_err());

        let dir = tempfile::tempdir().unwrap();
        let r = Region::on_grid(5.0, 0, 0, 6, 4);
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| (x * x + y) as f32);
        let p = dir.path().join("out/shade.png");
        write_hillshade_png(&p, &h, ShadeOpts::default()).unwrap();
        let (i, d) = decode(&std::fs::read(&p).unwrap());
        assert_eq!((i.width, i.height, d.len()), (6, 4, 24));
        let q = dir.path().join("fc.png");
        write_false_color_png(&q, &h, None, None).unwrap();
        let (i, d) = decode(&std::fs::read(&q).unwrap());
        assert_eq!((i.color_type, d.len()), (png::ColorType::Rgba, 96));
        let c = Field::filled(FieldKind::Color, r, 0.5);
        let cp = dir.path().join("c.png");
        write_color_png(&cp, &c).unwrap();
        assert!(write_color_png(&cp, &h).is_err());
    }
}
