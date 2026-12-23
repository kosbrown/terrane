//! Writing the passes of a camera render as 16-bit PNG and 32-bit float OpenEXR (plan 3.20,
//! plan 5 "Formats").
//!
//! The EXR files keep the values as rendered: linear light (RGB channels `R`, `G`, `B`), masks
//! (`Y`), the depth in metres (`Z`, infinite for the sky) and the unit normal (`R`, `G`, `B` =
//! x east, y north, z up). The PNG files are for viewing:
//!
//! | Pass | PNG 16-bit |
//! |---|---|
//! | beauty | exposure, filmic curve (Narkowicz's ACES fit), sRGB, RGB |
//! | direct, sky, bounce, fog | exposure, clipped at 1, sRGB, RGB |
//! | albedo | sRGB, RGB |
//! | normal | `0.5 + 0.5 n`, RGB (the usual normal-map encoding, not sRGB) |
//! | shadow, ao, water, points | 0 ... 1, grey |
//! | depth | distance / largest distance of a terrain hit, grey; the sky is white |
//!
//! Every image has row 0 at the top (the first row of the file). Files are named
//! `<stem>_<pass>.png` and `<stem>_<pass>.exr`.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::io::image_out::{ExrPrecision, write_exr, write_png_gray16};
use terrane_light::passes::Pass;
use terrane_light::tonemap::{Curve, ToneMap};

/// Largest 16-bit code value.
const MAX_U16: f32 = 65535.0;

/// Options of "Format".
pub const FORMATS: &[(&str, &str)] = &[
    ("png_exr", "PNG and EXR"),
    ("png", "PNG 16-bit"),
    ("exr", "EXR"),
];

/// Which files a render writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Formats {
    pub png: bool,
    pub exr: bool,
}

impl Formats {
    /// The formats of a "Format" option id.
    pub fn from_id(id: &str) -> Result<Formats, NodeError> {
        match id {
            "png_exr" => Ok(Formats {
                png: true,
                exr: true,
            }),
            "png" => Ok(Formats {
                png: true,
                exr: false,
            }),
            "exr" => Ok(Formats {
                png: false,
                exr: true,
            }),
            o => Err(NodeError::bad_param("format", format!("unknown `{o}`"))),
        }
    }
}

/// One image to write: its file name part and how it is stored.
#[derive(Clone, Copy, Debug)]
pub struct Image<'a> {
    pub name: &'a str,
    pub field: &'a Field,
    pub look: Look,
}

/// How an image is encoded in the PNG (the EXR always keeps the values).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// Light through a tone map.
    Light(ToneMap),
    /// Values 0 ... 1 stored as they are (normal map, masks).
    Data,
    /// Unit normal, stored as `0.5 + 0.5 n`.
    Normal,
    /// Distance, divided by the largest finite one.
    Depth,
}

impl Look {
    /// The PNG encoding of a render pass at tone-map exposure `exposure_ev`.
    pub fn of_pass(pass: Pass, exposure_ev: f32) -> Look {
        match pass {
            Pass::Beauty => Look::Light(ToneMap {
                exposure_ev,
                curve: Curve::Filmic,
            }),
            Pass::Direct | Pass::Sky | Pass::Bounce | Pass::Fog => Look::Light(ToneMap {
                exposure_ev,
                curve: Curve::Linear,
            }),
            Pass::Albedo => Look::Light(ToneMap {
                exposure_ev: 0.0,
                curve: Curve::Linear,
            }),
            Pass::Normal => Look::Normal,
            Pass::Depth => Look::Depth,
            Pass::Shadow | Pass::Ao | Pass::Water => Look::Data,
        }
    }
}

/// Writes `images` into `dir` as `<stem>_<name>.png` / `.exr`; returns the paths in order.
pub fn write_images(
    dir: &Path,
    stem: &str,
    images: &[Image],
    formats: Formats,
) -> Result<Vec<PathBuf>, NodeError> {
    std::fs::create_dir_all(dir).map_err(|e| io_err(dir, e))?;
    let mut written = Vec::new();
    for im in images {
        if formats.png {
            let path = dir.join(format!("{stem}_{}.png", im.name));
            write_png(&path, im)?;
            written.push(path);
        }
        if formats.exr {
            let path = dir.join(format!("{stem}_{}.exr", im.name));
            write_exr_file(&path, im)?;
            written.push(path);
        }
    }
    Ok(written)
}

fn io_err(path: &Path, e: impl std::fmt::Display) -> NodeError {
    NodeError::Io(format!("{}: {e}", path.display()))
}

/// 16-bit code of a value 0 ... 1 (NaN becomes 0).
fn code(v: f32) -> u16 {
    let v = if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
    (v * MAX_U16 + 0.5).floor() as u16
}

/// The 16-bit values of an image (interleaved channels, row 0 first).
pub fn png_values(im: &Image) -> Vec<u16> {
    let f = im.field;
    match im.look {
        Look::Light(tone) if f.channels == 3 => tone.encode_rgb16(f),
        Look::Light(tone) => f
            .data()
            .iter()
            .map(|v| code(tone.to_srgb([*v; 3])[0]))
            .collect(),
        Look::Data => f.data().iter().map(|v| code(*v)).collect(),
        Look::Normal => f.data().iter().map(|v| code(0.5 + 0.5 * v)).collect(),
        Look::Depth => {
            let far = f
                .data()
                .iter()
                .copied()
                .filter(|v| v.is_finite())
                .fold(0.0f32, f32::max);
            f.data()
                .iter()
                .map(|v| match (v.is_finite(), far > 0.0) {
                    (false, _) => u16::MAX,
                    (true, true) => code(v / far),
                    (true, false) => 0,
                })
                .collect()
        }
    }
}

fn write_png(path: &Path, im: &Image) -> Result<(), NodeError> {
    let (w, h) = (im.field.w(), im.field.h());
    let values = png_values(im);
    let file = File::create(path).map_err(|e| io_err(path, e))?;
    let mut out = BufWriter::new(file);
    match im.field.channels {
        1 => write_png_gray16(&mut out, w, h, &values).map_err(|e| io_err(path, e))?,
        3 => write_png_rgb16(&mut out, w, h, &values).map_err(|e| io_err(path, e))?,
        c => {
            return Err(NodeError::Contract(format!(
                "render image `{}` has {c} channels",
                im.name
            )));
        }
    }
    out.flush().map_err(|e| io_err(path, e))
}

/// Writes a 16-bit RGB PNG (`width * height * 3` values, row 0 first). terrane-core's writers
/// have grey 16-bit and RGBA 8-bit only.
pub fn write_png_rgb16<W: Write>(
    w: W,
    width: u32,
    height: u32,
    values: &[u16],
) -> Result<(), String> {
    if values.len() != width as usize * height as usize * 3 {
        return Err(format!(
            "PNG rgb16: {} values for {width} x {height}",
            values.len()
        ));
    }
    let mut e = png::Encoder::new(w, width, height);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Sixteen);
    e.set_compression(png::Compression::Fast);
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_be_bytes()).collect();
    let mut pw = e.write_header().map_err(|e| e.to_string())?;
    pw.write_image_data(&bytes).map_err(|e| e.to_string())?;
    pw.finish().map_err(|e| e.to_string())
}

/// The EXR channel names of an image with `channels` channels; `depth` names the single channel
/// `Z`.
fn exr_names(channels: u8, depth: bool) -> &'static [&'static str] {
    match (channels, depth) {
        (1, true) => &["Z"],
        (1, false) => &["Y"],
        _ => &["R", "G", "B"],
    }
}

fn write_exr_file(path: &Path, im: &Image) -> Result<(), NodeError> {
    let f = im.field;
    let c = f.channels as usize;
    let names = exr_names(f.channels, im.look == Look::Depth);
    let planes: Vec<Vec<f32>> = (0..names.len())
        .map(|k| f.data().iter().skip(k).step_by(c).copied().collect())
        .collect();
    let channels: Vec<(&str, &[f32])> = names
        .iter()
        .zip(&planes)
        .map(|(n, p)| (*n, p.as_slice()))
        .collect();
    let file = File::create(path).map_err(|e| io_err(path, e))?;
    let mut out = BufWriter::new(file);
    write_exr(&mut out, f.w(), f.h(), &channels, ExrPrecision::F32).map_err(|e| io_err(path, e))?;
    out.flush().map_err(|e| io_err(path, e))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::region::Region;

    fn image(channels: u8, f: impl Fn(u32, u32, u8) -> f32) -> Field {
        let r = Region::on_grid(1.0, 0, 0, 5, 3);
        let mut o = Field::with_channels(FieldKind::Scalar, r, channels);
        for y in 0..3 {
            for x in 0..5 {
                for c in 0..channels {
                    o.set(x, y, c, f(x, y, c));
                }
            }
        }
        o
    }

    #[test]
    fn formats_parse() {
        assert_eq!(
            Formats::from_id("png_exr").unwrap(),
            Formats {
                png: true,
                exr: true
            }
        );
        assert!(!Formats::from_id("png").unwrap().exr);
        assert!(!Formats::from_id("exr").unwrap().png);
        assert!(Formats::from_id("tga").is_err());
    }

    #[test]
    fn png_codes() {
        let depth = image(1, |x, _, _| if x == 4 { f32::INFINITY } else { x as f32 });
        let v = png_values(&Image {
            name: "depth",
            field: &depth,
            look: Look::Depth,
        });
        assert_eq!(&v[..5], &[0, 21845, 43690, 65535, 65535]);
        let n = image(3, |_, _, c| if c == 2 { 1.0 } else { 0.0 });
        let v = png_values(&Image {
            name: "normal",
            field: &n,
            look: Look::Normal,
        });
        assert_eq!(&v[..3], &[32768, 32768, 65535]);
        let m = image(1, |x, _, _| [f32::NAN, -1.0, 0.5, 1.0, 2.0][x as usize]);
        let v = png_values(&Image {
            name: "ao",
            field: &m,
            look: Look::Data,
        });
        assert_eq!(&v[..5], &[0, 0, 32768, 65535, 65535]);
        let grey = png_values(&Image {
            name: "g",
            field: &m,
            look: Look::of_pass(Pass::Albedo, 0.0),
        });
        assert_eq!(grey[3], 65535);
        assert_eq!(Look::of_pass(Pass::Water, 1.0), Look::Data);
    }

    #[test]
    fn writes_png_and_exr_files() {
        let dir = tempfile::tempdir().unwrap();
        let beauty = image(3, |x, y, c| (x + y + c as u32) as f32 * 0.1);
        let depth = image(1, |x, _, _| x as f32 * 10.0);
        let images = [
            Image {
                name: "beauty",
                field: &beauty,
                look: Look::of_pass(Pass::Beauty, 0.0),
            },
            Image {
                name: "depth",
                field: &depth,
                look: Look::Depth,
            },
        ];
        let paths = write_images(
            dir.path(),
            "render",
            &images,
            Formats::from_id("png_exr").unwrap(),
        )
        .unwrap();
        assert_eq!(paths.len(), 4);
        let png = terrane_core::io::image_in::read_image(&paths[0]).unwrap();
        assert_eq!((png.w, png.h, png.channels), (5, 3, 3));
        let exr = terrane_core::io::image_in::read_image(&paths[3]).unwrap();
        assert_eq!((exr.w, exr.h, exr.channels), (5, 3, 1));
        assert_eq!(exr.data[2], 20.0);
        assert!(paths[3].ends_with("render_depth.exr"));
        assert!(write_png_rgb16(Vec::new(), 2, 2, &[0; 5]).is_err());
    }
}
