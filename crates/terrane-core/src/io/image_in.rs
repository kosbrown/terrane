//! Image readers (plan 5 and the Import node of plan 3): PNG 8/16, TIFF 8/16/32f, OpenEXR,
//! JPEG, WebP (lossless and lossy, 8-bit), raw r16/r32 (through [`crate::io::raw`]) and SVG,
//! both as a raster (resvg at a chosen size) and as geometry (paths, lines, polylines, polygons,
//! rects, circles and ellipses with their transforms, as polylines and Beziers).
//!
//! Owner: E5.
//!
//! Every reader returns a [`RasterImage`] in file order (first row = north), values of integer
//! formats scaled to 0..1, float formats as stored. No reader starts a thread; the EXR reader runs
//! with `non_parallel()`.

use crate::field::{Field, FieldKind};
use crate::io::common::{
    FileFormat, IoError, IoResult, MAX_IMPORT_PX, MAX_PNG_PX, check_size, guard, read_file,
};
use crate::paths::{CurveKind, Knot, PathCurve, PathSet};
use crate::region::{DRect, Region};
use glam::DVec2;
use resvg::{tiny_skia, usvg};
use std::io::Cursor;
use std::path::Path;

/// The precision of the samples in the source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleType {
    U8,
    U16,
    U32,
    F16,
    F32,
}

impl SampleType {
    /// True for integer sample types (stored values were scaled to 0..1).
    pub fn is_integer(self) -> bool {
        matches!(self, Self::U8 | Self::U16 | Self::U32)
    }
}

/// A decoded image: `w * h * channels` values, rows north first, channels interleaved.
/// Channel layouts: 1 grey, 2 grey + alpha, 3 RGB, 4 RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct RasterImage {
    pub w: u32,
    pub h: u32,
    pub channels: u8,
    /// Precision of the source samples.
    pub sample: SampleType,
    /// True when colour values are sRGB-encoded (8/16-bit images); false for linear data (EXR,
    /// float TIFF, raw).
    pub srgb: bool,
    pub data: Vec<f32>,
}

/// Which value of a pixel becomes a single-channel field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelSel {
    /// One channel by index.
    Index(u8),
    /// Rec. 709 luma of the colour channels in the file's encoding (grey images: the grey value).
    Luma,
    /// Luma times alpha (an SVG or PNG with transparency reads as low where it is clear).
    LumaAlpha,
    /// The alpha channel (1 when there is none).
    Alpha,
}

impl RasterImage {
    /// An image from parts; errors if the length does not match.
    pub fn new(
        w: u32,
        h: u32,
        channels: u8,
        sample: SampleType,
        srgb: bool,
        data: Vec<f32>,
    ) -> IoResult<Self> {
        crate::io::common::check_len("image", data.len(), w, h, channels as usize)?;
        if !(1..=4).contains(&channels) {
            return Err(IoError::Invalid(format!(
                "{channels} channels; 1 to 4 supported"
            )));
        }
        Ok(Self {
            w,
            h,
            channels,
            sample,
            srgb,
            data,
        })
    }

    /// The value at column `x`, file row `y` (0 = north), channel `c`.
    pub fn get(&self, x: u32, y: u32, c: u8) -> Option<f32> {
        if x >= self.w || y >= self.h || c >= self.channels {
            return None;
        }
        let i = (y as usize * self.w as usize + x as usize) * self.channels as usize + c as usize;
        self.data.get(i).copied()
    }

    fn has_alpha(&self) -> bool {
        self.channels == 2 || self.channels == 4
    }

    fn pixel_value(&self, px: &[f32], sel: ChannelSel) -> f32 {
        let alpha = if self.has_alpha() {
            px[self.channels as usize - 1]
        } else {
            1.0
        };
        let luma = if self.channels >= 3 {
            0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2]
        } else {
            px[0]
        };
        match sel {
            ChannelSel::Index(c) => px.get(c as usize).copied().unwrap_or(0.0),
            ChannelSel::Luma => luma,
            ChannelSel::LumaAlpha => luma * alpha,
            ChannelSel::Alpha => alpha,
        }
    }

    /// One value per pixel, rows north first.
    pub fn select(&self, sel: ChannelSel) -> IoResult<Vec<f32>> {
        if let ChannelSel::Index(c) = sel
            && c >= self.channels
        {
            return Err(IoError::Invalid(format!(
                "channel {c} asked, the image has {}",
                self.channels
            )));
        }
        Ok(self
            .data
            .chunks_exact(self.channels as usize)
            .map(|px| self.pixel_value(px, sel))
            .collect())
    }

    /// The image as a field on `region` (which must be `w x h`), flipped so row 0 is south.
    /// `Color` gives linear RGBA (sRGB data is decoded; grey is spread to RGB; missing alpha is
    /// 1); every other kind takes one value per pixel by `sel`.
    pub fn to_field(&self, kind: FieldKind, region: Region, sel: ChannelSel) -> IoResult<Field> {
        if region.w != self.w || region.h != self.h {
            return Err(IoError::Invalid(format!(
                "region {} x {} does not match image {} x {}",
                region.w, region.h, self.w, self.h
            )));
        }
        let ch = self.channels as usize;
        let w = self.w as usize;
        if kind == FieldKind::Color {
            let mut out = Vec::with_capacity(w * self.h as usize * 4);
            for y in (0..self.h as usize).rev() {
                for px in self.data[y * w * ch..(y + 1) * w * ch].chunks_exact(ch) {
                    let (rgb, a) = match ch {
                        1 => ([px[0]; 3], 1.0),
                        2 => ([px[0]; 3], px[1]),
                        3 => ([px[0], px[1], px[2]], 1.0),
                        _ => ([px[0], px[1], px[2]], px[3]),
                    };
                    for v in rgb {
                        out.push(if self.srgb {
                            terrane_color::oklab::srgb_decode(v)
                        } else {
                            v
                        });
                    }
                    out.push(a);
                }
            }
            return Field::from_vec(kind, region, 4, &out)
                .map_err(|e| IoError::Invalid(e.to_string()));
        }
        let vals = self.select(sel)?;
        let mut out = Vec::with_capacity(vals.len());
        for y in (0..self.h as usize).rev() {
            out.extend_from_slice(&vals[y * w..(y + 1) * w]);
        }
        let channels = kind.channels();
        if channels != 1 {
            return Err(IoError::Invalid(format!(
                "{kind:?} fields cannot be read from one channel"
            )));
        }
        Field::from_vec(kind, region, 1, &out).map_err(|e| IoError::Invalid(e.to_string()))
    }
}

/// Reads an image file. The format comes from the file's signature, else from its extension.
/// SVG files are rasterised at their own size (see [`rasterize_svg`] for a chosen size); raw
/// files need their JSON sidecar or a square size (see [`crate::io::raw::read_raw`]).
pub fn read_image(path: &Path) -> IoResult<RasterImage> {
    let fmt = FileFormat::from_path(path);
    if matches!(fmt, Some(FileFormat::R16 | FileFormat::R32)) {
        return crate::io::raw::read_raw(path).map(|r| r.image);
    }
    let bytes = read_file(path)?;
    let fmt = FileFormat::sniff(&bytes)
        .or(fmt)
        .ok_or_else(|| IoError::UnknownFormat(path.display().to_string()))?;
    decode_image(&bytes, fmt)
}

/// Decodes image bytes of a known format.
pub fn decode_image(bytes: &[u8], fmt: FileFormat) -> IoResult<RasterImage> {
    match fmt {
        FileFormat::Png => decode_png(bytes),
        FileFormat::Tiff => decode_tiff(bytes),
        FileFormat::Exr => decode_exr(bytes),
        FileFormat::Jpeg => decode_jpeg(bytes),
        FileFormat::WebP => decode_webp(bytes),
        FileFormat::Svg => {
            let size = svg_size(bytes)?;
            let w = (size[0].ceil() as u32).clamp(1, MAX_PNG_PX);
            let h = (size[1].ceil() as u32).clamp(1, MAX_PNG_PX);
            rasterize_svg(bytes, w, h)
        }
        other => Err(IoError::unsupported(other.name(), "not an image format")),
    }
}

fn from_u8(v: &[u8]) -> Vec<f32> {
    v.iter().map(|&b| b as f32 / 255.0).collect()
}

fn from_u16(v: &[u16]) -> Vec<f32> {
    v.iter().map(|&b| b as f32 / 65535.0).collect()
}

/// Decodes a PNG (grey, grey-alpha, RGB, RGBA, palette; 1 to 16 bits; palette and low bit
/// depths are expanded to 8 bits, 16-bit stays 16-bit).
pub fn decode_png(bytes: &[u8]) -> IoResult<RasterImage> {
    const F: &str = "png";
    guard(F, || {
        let limits = png::Limits {
            bytes: (MAX_IMPORT_PX as usize) * (MAX_IMPORT_PX as usize) * 8,
        };
        let mut dec = png::Decoder::new_with_limits(Cursor::new(bytes), limits);
        dec.set_transformations(png::Transformations::EXPAND);
        let mut reader = dec.read_info().map_err(|e| IoError::format(F, e))?;
        let (w, h) = (reader.info().width, reader.info().height);
        check_size("PNG image", w, h, MAX_IMPORT_PX)?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| IoError::format(F, "image too large for memory"))?;
        let mut buf = vec![0u8; size];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| IoError::format(F, e))?;
        buf.truncate(info.buffer_size());
        let channels = match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => {
                return Err(IoError::unsupported(F, "palette was not expanded"));
            }
        };
        let (sample, data) = match info.bit_depth {
            png::BitDepth::Sixteen => {
                let v: Vec<u16> = buf
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                (SampleType::U16, from_u16(&v))
            }
            png::BitDepth::Eight => (SampleType::U8, from_u8(&buf)),
            d => {
                return Err(IoError::unsupported(
                    F,
                    format!("bit depth {d:?} after expansion"),
                ));
            }
        };
        RasterImage::new(w, h, channels, sample, true, data)
    })
}

/// Decodes a TIFF: grey, grey-alpha, RGB or RGBA with 8, 16 or 32-bit unsigned samples or
/// 16/32/64-bit floats (the first image of the file).
pub fn decode_tiff(bytes: &[u8]) -> IoResult<RasterImage> {
    const F: &str = "tiff";
    guard(F, || {
        let mut dec =
            tiff::decoder::Decoder::new(Cursor::new(bytes)).map_err(|e| IoError::format(F, e))?;
        let (w, h) = dec.dimensions().map_err(|e| IoError::format(F, e))?;
        check_size("TIFF image", w, h, MAX_IMPORT_PX)?;
        let channels = match dec.colortype().map_err(|e| IoError::format(F, e))? {
            tiff::ColorType::Gray(_) => 1,
            tiff::ColorType::GrayA(_) => 2,
            tiff::ColorType::RGB(_) => 3,
            tiff::ColorType::RGBA(_) => 4,
            other => return Err(IoError::unsupported(F, format!("colour type {other:?}"))),
        };
        let mut dec = dec.with_limits(tiff::decoder::Limits::unlimited());
        use tiff::decoder::DecodingResult as D;
        let (sample, data) = match dec.read_image().map_err(|e| IoError::format(F, e))? {
            D::U8(v) => (SampleType::U8, from_u8(&v)),
            D::U16(v) => (SampleType::U16, from_u16(&v)),
            D::U32(v) => (
                SampleType::U32,
                v.iter()
                    .map(|&x| (x as f64 / u32::MAX as f64) as f32)
                    .collect(),
            ),
            D::F16(v) => (SampleType::F16, v.iter().map(|x| x.to_f32()).collect()),
            D::F32(v) => (SampleType::F32, v),
            D::F64(v) => (SampleType::F32, v.iter().map(|&x| x as f32).collect()),
            _ => return Err(IoError::unsupported(F, "signed or 64-bit integer samples")),
        };
        let data_len = data.len();
        let want = w as usize * h as usize * channels as usize;
        if data_len != want {
            return Err(IoError::format(
                F,
                format!("{data_len} samples for {w} x {h} x {channels}"),
            ));
        }
        let srgb = sample.is_integer();
        RasterImage::new(w, h, channels as u8, sample, srgb, data)
    })
}

/// Decodes an OpenEXR file: the first valid layer at its largest resolution level, all channels
/// as f32. Channel order: R, G, B, A when present, else Y (+ A) when those are the only
/// channels, else the file's (alphabetical) order, up to four channels.
pub fn decode_exr(bytes: &[u8]) -> IoResult<RasterImage> {
    const F: &str = "exr";
    guard(F, || {
        use exr::prelude::*;
        let meta = exr::meta::MetaData::read_from_buffered(Cursor::new(bytes), false)
            .map_err(|e| IoError::format(F, e))?;
        for hd in meta.headers.iter() {
            let s = hd.layer_size;
            check_size(
                "EXR image",
                s.width() as u32,
                s.height() as u32,
                MAX_IMPORT_PX,
            )
            .map_err(|e| {
                if s.width() > u32::MAX as usize || s.height() > u32::MAX as usize {
                    IoError::format(F, "size overflows")
                } else {
                    e
                }
            })?;
        }
        let img = read()
            .no_deep_data()
            .largest_resolution_level()
            .all_channels()
            .first_valid_layer()
            .all_attributes()
            .non_parallel()
            .from_buffered(Cursor::new(bytes))
            .map_err(|e| IoError::format(F, e))?;
        let layer = &img.layer_data;
        let (w, h) = (layer.size.width(), layer.size.height());
        check_size("EXR image", w as u32, h as u32, MAX_IMPORT_PX)?;
        let list = &layer.channel_data.list;
        let find = |n: &str| list.iter().position(|c| c.name.to_string() == n);
        let order: Vec<usize> = match (find("R"), find("G"), find("B"), find("A"), find("Y")) {
            (Some(r), Some(g), Some(b), a, _) => {
                let mut o = vec![r, g, b];
                o.extend(a);
                o
            }
            (_, _, _, a, Some(y)) if list.len() == 1 + a.iter().count() => {
                let mut o = vec![y];
                o.extend(a);
                o
            }
            _ => (0..list.len().min(4)).collect(),
        };
        if order.is_empty() {
            return Err(IoError::format(F, "no channels"));
        }
        let mut any_f32 = false;
        let cols: Vec<Vec<f32>> = order
            .iter()
            .map(|&i| {
                let s = &list[i].sample_data;
                if !matches!(s, FlatSamples::F16(_)) {
                    any_f32 = true;
                }
                s.values_as_f32().collect()
            })
            .collect();
        let n = w * h;
        if cols.iter().any(|c| c.len() != n) {
            return Err(IoError::format(
                F,
                "channel sizes differ (subsampled channels are not supported)",
            ));
        }
        let ch = cols.len();
        let mut data = Vec::with_capacity(n * ch);
        for i in 0..n {
            for c in &cols {
                data.push(c[i]);
            }
        }
        let sample = if any_f32 {
            self::SampleType::F32
        } else {
            self::SampleType::F16
        };
        RasterImage::new(w as u32, h as u32, ch as u8, sample, false, data)
    })
}

/// Decodes a baseline or progressive JPEG (8-bit grey or RGB).
pub fn decode_jpeg(bytes: &[u8]) -> IoResult<RasterImage> {
    const F: &str = "jpeg";
    guard(F, || {
        let mut r = image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(MAX_IMPORT_PX);
        limits.max_image_height = Some(MAX_IMPORT_PX);
        limits.max_alloc = Some(MAX_IMPORT_PX as u64 * MAX_IMPORT_PX as u64 * 4);
        r.limits(limits);
        let img = r.decode().map_err(|e| IoError::format(F, e))?;
        let (w, h) = (img.width(), img.height());
        check_size("JPEG image", w, h, MAX_IMPORT_PX)?;
        if img.color().has_color() {
            let v = img.into_rgb8().into_raw();
            RasterImage::new(w, h, 3, SampleType::U8, true, from_u8(&v))
        } else {
            let v = img.into_luma8().into_raw();
            RasterImage::new(w, h, 1, SampleType::U8, true, from_u8(&v))
        }
    })
}

/// Decodes a WebP, lossless or lossy, still or the first frame of an animation (8-bit RGB or
/// RGBA).
pub fn decode_webp(bytes: &[u8]) -> IoResult<RasterImage> {
    const F: &str = "webp";
    guard(F, || {
        let mut dec =
            image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| IoError::format(F, e))?;
        let (w, h) = dec.dimensions();
        check_size("WebP image", w, h, MAX_IMPORT_PX)?;
        let channels: u8 = if dec.has_alpha() { 4 } else { 3 };
        let size = dec
            .output_buffer_size()
            .ok_or_else(|| IoError::format(F, "image too large for memory"))?;
        if size != w as usize * h as usize * channels as usize {
            return Err(IoError::format(F, "unexpected output size"));
        }
        dec.set_memory_limit(size.saturating_mul(2).max(1 << 20));
        let mut buf = vec![0u8; size];
        dec.read_image(&mut buf)
            .map_err(|e| IoError::format(F, e))?;
        RasterImage::new(w, h, channels, SampleType::U8, true, from_u8(&buf))
    })
}

fn svg_options() -> usvg::Options {
    usvg::Options::default()
}

fn svg_resolvers() -> usvg::Resolvers<'static> {
    // No file access and no embedded images: an SVG never makes Terrane read another file, and
    // the result does not depend on files next to it.
    usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    }
}

fn parse_svg(bytes: &[u8]) -> IoResult<usvg::Tree> {
    const F: &str = "svg";
    guard(F, || {
        usvg::Tree::from_data(bytes, &svg_options(), &svg_resolvers())
            .map_err(|e| IoError::format(F, e))
    })
}

/// The size of an SVG in its own pixel units (`width`/`height`, else the viewBox).
pub fn svg_size(bytes: &[u8]) -> IoResult<[f64; 2]> {
    let t = parse_svg(bytes)?;
    let s = t.size();
    Ok([s.width() as f64, s.height() as f64])
}

/// Rasterises an SVG with resvg, stretched to exactly `w x h` pixels (pass a size with the SVG's
/// aspect, from [`svg_size`], to keep it). Result: 8-bit sRGB RGBA, not premultiplied. Text,
/// filters that need fonts, and embedded or linked images are not drawn (no fonts and no file
/// access, so the raster is equal on every machine).
pub fn rasterize_svg(bytes: &[u8], w: u32, h: u32) -> IoResult<RasterImage> {
    const F: &str = "svg";
    check_size("SVG raster", w, h, MAX_PNG_PX)?;
    let tree = parse_svg(bytes)?;
    guard(F, || {
        let size = tree.size();
        let mut pm = tiny_skia::Pixmap::new(w, h)
            .ok_or_else(|| IoError::Invalid(format!("cannot allocate {w} x {h} raster")))?;
        let t = tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
        resvg::render(&tree, t, &mut pm.as_mut());
        let px = pm.take_demultiplied();
        RasterImage::new(w, h, 4, SampleType::U8, true, from_u8(&px))
    })
}

/// SVG geometry: curves in the SVG's own pixel units (x to the east, **y down** as in SVG), with
/// every transform applied.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SvgGeometry {
    /// Width and height of the SVG canvas.
    pub size: [f64; 2],
    pub paths: PathSet,
}

impl SvgGeometry {
    /// The curves placed on a world rectangle: the SVG canvas is stretched onto `rect`, and y is
    /// flipped so the top of the drawing is north.
    pub fn to_world(&self, rect: DRect) -> PathSet {
        let [sw, sh] = self.size;
        let sx = if sw > 0.0 { rect.size().x / sw } else { 1.0 };
        let sy = if sh > 0.0 { rect.size().y / sh } else { 1.0 };
        let map_p = |p: DVec2| DVec2::new(rect.min.x + p.x * sx, rect.max.y - p.y * sy);
        let map_v = |v: DVec2| DVec2::new(v.x * sx, -v.y * sy);
        PathSet {
            paths: self
                .paths
                .paths
                .iter()
                .map(|c| PathCurve {
                    knots: c
                        .knots
                        .iter()
                        .map(|k| Knot {
                            pos: map_p(k.pos),
                            handle_in: map_v(k.handle_in),
                            handle_out: map_v(k.handle_out),
                            ..*k
                        })
                        .collect(),
                    closed: c.closed,
                    kind: c.kind,
                })
                .collect(),
        }
    }
}

struct CurveBuilder {
    knots: Vec<Knot>,
    curved: bool,
    out: Vec<PathCurve>,
}

impl CurveBuilder {
    fn finish(&mut self, closed: bool) {
        let mut knots = std::mem::take(&mut self.knots);
        let curved = std::mem::replace(&mut self.curved, false);
        if closed && knots.len() > 1 {
            // A closing segment that ends on the first knot: merge the two knots.
            let (first, last) = (knots[0], knots[knots.len() - 1]);
            if (first.pos - last.pos).length() < 1e-9 {
                knots[0].handle_in = last.handle_in;
                knots.pop();
            }
        }
        if knots.len() >= 2 || (closed && !knots.is_empty()) {
            self.out.push(PathCurve {
                knots,
                closed,
                kind: if curved {
                    CurveKind::Bezier
                } else {
                    CurveKind::Polyline
                },
            });
        }
    }
}

fn collect_paths(g: &usvg::Group, b: &mut CurveBuilder) {
    for node in g.children() {
        match node {
            usvg::Node::Group(g) => collect_paths(g, b),
            usvg::Node::Path(p) => {
                if !p.is_visible() {
                    continue;
                }
                let t = p.abs_transform();
                let map = |pt: tiny_skia::Point| {
                    let mut q = pt;
                    t.map_point(&mut q);
                    DVec2::new(q.x as f64, q.y as f64)
                };
                for seg in p.data().segments() {
                    use tiny_skia::PathSegment as S;
                    match seg {
                        S::MoveTo(a) => {
                            b.finish(false);
                            b.knots.push(Knot::at(map(a)));
                        }
                        S::LineTo(a) => b.knots.push(Knot::at(map(a))),
                        S::QuadTo(c, a) => {
                            // Degree elevation: exact as a cubic.
                            let Some(prev) = b.knots.last().map(|k| k.pos) else {
                                continue;
                            };
                            let (c, a) = (map(c), map(a));
                            let c1 = prev + (c - prev) * (2.0 / 3.0);
                            let c2 = a + (c - a) * (2.0 / 3.0);
                            push_cubic(b, c1, c2, a);
                        }
                        S::CubicTo(c1, c2, a) => push_cubic(b, map(c1), map(c2), map(a)),
                        S::Close => b.finish(true),
                    }
                }
                b.finish(false);
            }
            // Text and images are not geometry (plan 3, Import: ignored for paths).
            usvg::Node::Image(_) | usvg::Node::Text(_) => {}
        }
    }
}

fn push_cubic(b: &mut CurveBuilder, c1: DVec2, c2: DVec2, a: DVec2) {
    let Some(last) = b.knots.last_mut() else {
        return;
    };
    last.handle_out = c1 - last.pos;
    let mut k = Knot::at(a);
    k.handle_in = c2 - a;
    b.knots.push(k);
    b.curved = true;
}

/// Reads the geometry of an SVG: path, line, polyline, polygon, rect, circle and ellipse
/// elements (usvg turns shapes into paths), with all transforms applied. Curves keep their
/// Beziers (quadratics become exact cubics, arcs become cubics); a subpath of straight segments
/// is a [`CurveKind::Polyline`]. Text and images are ignored.
pub fn svg_geometry(bytes: &[u8]) -> IoResult<SvgGeometry> {
    let tree = parse_svg(bytes)?;
    guard("svg", || {
        let mut b = CurveBuilder {
            knots: Vec::new(),
            curved: false,
            out: Vec::new(),
        };
        collect_paths(tree.root(), &mut b);
        let s = tree.size();
        Ok(SvgGeometry {
            size: [s.width() as f64, s.height() as f64],
            paths: PathSet { paths: b.out },
        })
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::io::image_out;
    use proptest::prelude::*;

    fn img(w: u32, h: u32, ch: u8, data: Vec<f32>) -> RasterImage {
        RasterImage::new(w, h, ch, SampleType::U8, true, data).unwrap()
    }

    #[test]
    fn raster_image_access_and_select() {
        let im = img(2, 1, 4, vec![1.0, 0.0, 0.0, 0.5, 0.0, 1.0, 0.0, 1.0]);
        assert_eq!(im.get(1, 0, 1), Some(1.0));
        assert_eq!(im.get(2, 0, 0), None);
        assert_eq!(im.select(ChannelSel::Index(3)).unwrap(), vec![0.5, 1.0]);
        let l = im.select(ChannelSel::Luma).unwrap();
        assert!((l[0] - 0.2126).abs() < 1e-6 && (l[1] - 0.7152).abs() < 1e-6);
        let la = im.select(ChannelSel::LumaAlpha).unwrap();
        assert!((la[0] - 0.1063).abs() < 1e-6);
        assert_eq!(im.select(ChannelSel::Alpha).unwrap(), vec![0.5, 1.0]);
        assert!(im.select(ChannelSel::Index(4)).is_err());
        let g = img(1, 1, 1, vec![0.25]);
        assert_eq!(g.select(ChannelSel::Alpha).unwrap(), vec![1.0]);
        assert_eq!(g.select(ChannelSel::Luma).unwrap(), vec![0.25]);
        assert!(RasterImage::new(1, 1, 1, SampleType::U8, true, vec![]).is_err());
        assert!(RasterImage::new(1, 1, 5, SampleType::U8, true, vec![0.0; 5]).is_err());
        assert!(SampleType::U16.is_integer() && !SampleType::F32.is_integer());
    }

    #[test]
    fn to_field_flips_rows_and_linearises_colour() {
        // 1 x 2 image: north row 1.0, south row 0.0.
        let im = img(1, 2, 1, vec![1.0, 0.0]);
        let r = Region::on_grid(1.0, 0, 0, 1, 2);
        let f = im.to_field(FieldKind::Height, r, ChannelSel::Luma).unwrap();
        assert_eq!(f.data(), &[0.0, 1.0]);
        let c = im.to_field(FieldKind::Color, r, ChannelSel::Luma).unwrap();
        assert_eq!(c.data(), &[0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
        let half = img(1, 1, 3, vec![0.5, 0.5, 0.5]);
        let c = half
            .to_field(
                FieldKind::Color,
                Region::on_grid(1.0, 0, 0, 1, 1),
                ChannelSel::Luma,
            )
            .unwrap();
        assert!((c.data()[0] - 0.214_041).abs() < 1e-4, "{}", c.data()[0]);
        assert!(
            im.to_field(
                FieldKind::Height,
                Region::on_grid(1.0, 0, 0, 2, 2),
                ChannelSel::Luma
            )
            .is_err()
        );
        assert!(
            im.to_field(FieldKind::Vector2, r, ChannelSel::Luma)
                .is_err()
        );
    }

    #[test]
    fn decode_image_dispatch_and_unknown() {
        assert!(matches!(
            decode_image(b"x", FileFormat::Obj),
            Err(IoError::Unsupported { .. })
        ));
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.unknown");
        std::fs::write(&p, b"garbage").unwrap();
        assert!(matches!(read_image(&p), Err(IoError::UnknownFormat(_))));
        assert!(matches!(
            read_image(&dir.path().join("none.png")),
            Err(IoError::Os { .. })
        ));
    }

    // ---- PNG ----

    #[test]
    fn png_8bit_grey_rgb_palette() {
        // Grey 8 written with the png crate directly.
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, 3, 1);
            e.set_color(png::ColorType::Grayscale);
            e.set_depth(png::BitDepth::Eight);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[0, 128, 255]).unwrap();
        }
        let im = decode_png(&out).unwrap();
        assert_eq!(
            (im.w, im.h, im.channels, im.sample),
            (3, 1, 1, SampleType::U8)
        );
        assert_eq!(im.data, vec![0.0, 128.0 / 255.0, 1.0]);
        // Palette, 2 bits per pixel.
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, 4, 1);
            e.set_color(png::ColorType::Indexed);
            e.set_depth(png::BitDepth::Two);
            e.set_palette(vec![0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255]);
            let mut w = e.write_header().unwrap();
            w.write_image_data(&[0b00_01_10_11]).unwrap();
        }
        let im = decode_png(&out).unwrap();
        assert_eq!(im.channels, 3);
        assert_eq!(im.get(1, 0, 0), Some(1.0));
        assert_eq!(im.get(2, 0, 1), Some(1.0));
        assert_eq!(im.get(3, 0, 2), Some(1.0));
        // A palette index out of range (index 3, palette of 3): error or a value, never a panic.
        let _ = decode_png(&out);
    }

    #[test]
    fn bad_png_is_an_error() {
        assert!(matches!(
            decode_png(b"\x89PNG\r\n\x1a\nbroken"),
            Err(IoError::Format { .. })
        ));
        assert!(decode_png(b"").is_err());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        #[test]
        fn png16_round_trip(w in 1u32..24, h in 1u32..24, seed in any::<u64>()) {
            let data: Vec<u16> = (0..w * h).map(|i| (crate::ops::hash::hash(seed, 1, i as i64, 0, 0) >> 16) as u16).collect();
            let mut out = Vec::new();
            image_out::write_png_gray16(&mut out, w, h, &data).unwrap();
            let im = decode_png(&out).unwrap();
            prop_assert_eq!((im.w, im.h, im.channels, im.sample), (w, h, 1, SampleType::U16));
            let back: Vec<u16> = im.data.iter().map(|&v| crate::io::common::quantize_u16(v)).collect();
            prop_assert_eq!(back, data);
        }

        #[test]
        fn png_rgba8_round_trip(w in 1u32..24, h in 1u32..24, seed in any::<u64>()) {
            let data: Vec<u8> = (0..w * h * 4).map(|i| crate::ops::hash::hash(seed, 2, i as i64, 0, 0) as u8).collect();
            let mut out = Vec::new();
            image_out::write_png_rgba8(&mut out, w, h, &data).unwrap();
            let im = decode_png(&out).unwrap();
            prop_assert_eq!((im.channels, im.sample), (4, SampleType::U8));
            let back: Vec<u8> = im.data.iter().map(|&v| crate::io::common::quantize_u8(v)).collect();
            prop_assert_eq!(back, data);
        }

        #[test]
        fn tiff_round_trips(w in 1u32..20, h in 1u32..20, seed in any::<u64>()) {
            let n = (w * h) as i64;
            let u16s: Vec<u16> = (0..n).map(|i| crate::ops::hash::hash(seed, 3, i, 0, 0) as u16).collect();
            let mut out = Cursor::new(Vec::new());
            image_out::write_tiff_u16(&mut out, w, h, &u16s).unwrap();
            let im = decode_tiff(out.get_ref()).unwrap();
            prop_assert_eq!(im.sample, SampleType::U16);
            let back: Vec<u16> = im.data.iter().map(|&v| crate::io::common::quantize_u16(v)).collect();
            prop_assert_eq!(back, u16s);

            let f32s: Vec<f32> = (0..n).map(|i| f32::from_bits(crate::ops::hash::hash(seed, 4, i, 0, 0) & 0x7f7f_ffff)).collect();
            let mut out = Cursor::new(Vec::new());
            image_out::write_tiff_f32(&mut out, w, h, &f32s).unwrap();
            let im = decode_tiff(out.get_ref()).unwrap();
            prop_assert_eq!(im.sample, SampleType::F32);
            prop_assert!(im.data.iter().zip(&f32s).all(|(a, b)| a.to_bits() == b.to_bits()));

            let u8s: Vec<u8> = (0..n).map(|i| crate::ops::hash::hash(seed, 5, i, 0, 0) as u8).collect();
            let mut out = Cursor::new(Vec::new());
            image_out::write_tiff_u8(&mut out, w, h, &u8s).unwrap();
            let im = decode_tiff(out.get_ref()).unwrap();
            prop_assert_eq!(im.sample, SampleType::U8);
            let back: Vec<u8> = im.data.iter().map(|&v| crate::io::common::quantize_u8(v)).collect();
            prop_assert_eq!(back, u8s);
        }

        #[test]
        fn exr_round_trips(w in 1u32..20, h in 1u32..20, seed in any::<u64>()) {
            let n = (w * h) as i64;
            let a: Vec<f32> = (0..n).map(|i| crate::ops::hash::to_signed(crate::ops::hash::hash(seed, 6, i, 0, 0)) * 5000.0).collect();
            let b: Vec<f32> = (0..n).map(|i| crate::ops::hash::to_unit(crate::ops::hash::hash(seed, 7, i, 0, 0))).collect();
            let mut out = Cursor::new(Vec::new());
            image_out::write_exr(&mut out, w, h, &[("Y", &a), ("A", &b)], image_out::ExrPrecision::F32).unwrap();
            let im = decode_exr(out.get_ref()).unwrap();
            prop_assert_eq!((im.w, im.h, im.channels, im.sample), (w, h, 2, SampleType::F32));
            for i in 0..n as usize {
                prop_assert_eq!(im.data[2 * i].to_bits(), a[i].to_bits());
                prop_assert_eq!(im.data[2 * i + 1].to_bits(), b[i].to_bits());
            }
            let mut out = Cursor::new(Vec::new());
            image_out::write_exr(&mut out, w, h, &[("Y", &b)], image_out::ExrPrecision::F16).unwrap();
            let im = decode_exr(out.get_ref()).unwrap();
            prop_assert_eq!(im.sample, SampleType::F16);
            for (got, want) in im.data.iter().zip(&b) {
                prop_assert_eq!(*got, half::f16::from_f32(*want).to_f32());
            }
        }

        #[test]
        fn webp_lossless_round_trip_is_exact(w in 1u32..24, h in 1u32..24, seed in any::<u64>()) {
            let data: Vec<u8> = (0..w * h * 4).map(|i| crate::ops::hash::hash(seed, 8, i as i64, 0, 0) as u8).collect();
            let mut out = Vec::new();
            image_out::write_webp_rgba8(&mut out, w, h, &data).unwrap();
            let im = decode_webp(&out).unwrap();
            prop_assert_eq!((im.w, im.h, im.channels), (w, h, 4));
            let back: Vec<u8> = im.data.iter().map(|&v| crate::io::common::quantize_u8(v)).collect();
            prop_assert_eq!(back, data);
        }
    }

    #[test]
    fn exr_rgba_order() {
        let r = vec![0.1f32, 0.2];
        let g = vec![0.3f32, 0.4];
        let b = vec![0.5f32, 0.6];
        let a = vec![1.0f32, 0.0];
        let mut out = Cursor::new(Vec::new());
        image_out::write_exr(
            &mut out,
            2,
            1,
            &[("A", &a), ("B", &b), ("G", &g), ("R", &r)],
            image_out::ExrPrecision::F32,
        )
        .unwrap();
        let im = decode_exr(out.get_ref()).unwrap();
        assert_eq!(im.channels, 4);
        assert_eq!(im.data, vec![0.1, 0.3, 0.5, 1.0, 0.2, 0.4, 0.6, 0.0]);
        assert!(!im.srgb);
        assert!(decode_exr(b"\x76\x2f\x31\x01garbage").is_err());
    }

    #[test]
    fn jpeg_decodes_close_to_source() {
        let (w, h) = (16u32, 8u32);
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let x = (i % w) as u8;
                [x * 16, 128, 255 - x * 16]
            })
            .collect();
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)
            .encode(&rgb, w, h, image::ExtendedColorType::Rgb8)
            .unwrap();
        let im = decode_jpeg(&out).unwrap();
        assert_eq!((im.w, im.h, im.channels), (w, h, 3));
        let max_err = im
            .data
            .iter()
            .zip(&rgb)
            .map(|(&a, &b)| (a * 255.0 - b as f32).abs())
            .fold(0.0f32, f32::max);
        assert!(max_err < 12.0, "max error {max_err}");
        let grey: Vec<u8> = (0..w * h).map(|i| (i % 256) as u8).collect();
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90)
            .encode(&grey, w, h, image::ExtendedColorType::L8)
            .unwrap();
        assert_eq!(decode_jpeg(&out).unwrap().channels, 1);
        assert!(decode_jpeg(&[0xff, 0xd8, 0xff, 0x00, 0x01]).is_err());
    }

    #[test]
    fn webp_lossy_reads_and_bad_webp_errors() {
        let (w, h) = (16u32, 16u32);
        let rgb: Vec<u8> = (0..w * h).flat_map(|_| [200u8, 100, 50]).collect();
        let mut out = Vec::new();
        let mut enc = image_webp::WebPEncoder::new(&mut out);
        let mut params = image_webp::EncoderParams::default();
        params.use_lossy = true;
        params.lossy_quality = 90;
        enc.set_params(params);
        enc.encode(&rgb, w, h, image_webp::ColorType::Rgb8).unwrap();
        let im = decode_webp(&out).unwrap();
        assert_eq!((im.w, im.h, im.channels), (w, h, 3));
        let px = [im.data[0] * 255.0, im.data[1] * 255.0, im.data[2] * 255.0];
        assert!(
            (px[0] - 200.0).abs() < 8.0
                && (px[1] - 100.0).abs() < 8.0
                && (px[2] - 50.0).abs() < 8.0,
            "{px:?}"
        );

        // Bad files: clear errors, no panic.
        for bad in [
            &b""[..],
            &b"RIFF"[..],
            &b"RIFF\x10\0\0\0WEBPVP8L\x04\0\0\0\x2f\0\0\0"[..],
            &b"RIFF\xff\xff\xff\xffWEBPVP8 \x00\x00"[..],
        ] {
            let e = decode_webp(bad).unwrap_err();
            assert!(matches!(e, IoError::Format { format: "webp", .. }), "{e}");
            assert!(e.to_string().starts_with("bad webp data"), "{e}");
        }
        // Truncations of a valid file.
        for cut in [12, 20, 30, out.len() / 2, out.len() - 1] {
            assert!(decode_webp(&out[..cut]).is_err(), "cut {cut}");
        }
    }

    // ---- SVG ----

    pub(crate) const TEST_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="50" viewBox="0 0 200 100">
  <rect x="0" y="0" width="100" height="100" fill="#ffffff"/>
  <g transform="translate(100,0)">
    <line x1="0" y1="10" x2="80" y2="10" stroke="black"/>
    <polyline points="0,20 40,20 40,60" fill="none" stroke="black"/>
    <polygon points="0,70 20,70 10,90" fill="black"/>
    <circle cx="50" cy="80" r="10" fill="black"/>
    <ellipse cx="80" cy="50" rx="10" ry="5" transform="rotate(90 80 50)"/>
    <path d="M 0 0 Q 10 10 20 0" fill="none" stroke="black"/>
  </g>
  <text x="10" y="10">ignored</text>
</svg>"##;

    #[test]
    fn svg_raster_has_expected_pixels() {
        let im = rasterize_svg(TEST_SVG.as_bytes(), 100, 50).unwrap();
        assert_eq!((im.w, im.h, im.channels), (100, 50, 4));
        // Left half: the white rect (opaque white).
        for (x, y) in [(5u32, 5u32), (25, 25), (45, 45)] {
            assert_eq!(im.get(x, y, 0), Some(1.0));
            assert_eq!(im.get(x, y, 3), Some(1.0));
        }
        // Right half, away from shapes: transparent.
        assert_eq!(im.get(85, 25, 3), Some(0.0));
        // Circle centre at canvas (150, 80) -> raster (75, 40): opaque black.
        assert_eq!(im.get(75, 40, 0), Some(0.0));
        assert_eq!(im.get(75, 40, 3), Some(1.0));
        assert_eq!(svg_size(TEST_SVG.as_bytes()).unwrap(), [100.0, 50.0]);
        let own = decode_image(TEST_SVG.as_bytes(), FileFormat::Svg).unwrap();
        assert_eq!((own.w, own.h), (100, 50));
        // Same bytes, same raster (deterministic).
        assert_eq!(rasterize_svg(TEST_SVG.as_bytes(), 100, 50).unwrap(), im);
        assert!(rasterize_svg(TEST_SVG.as_bytes(), 0, 5).is_err());
    }

    #[test]
    fn svg_geometry_is_expected() {
        let g = svg_geometry(TEST_SVG.as_bytes()).unwrap();
        // The viewBox 200 x 100 is shown at 100 x 50: scale 0.5.
        assert_eq!(g.size, [100.0, 50.0]);
        let p = &g.paths.paths;
        // rect, line, polyline, polygon, circle, ellipse, quad path.
        assert_eq!(p.len(), 7, "{p:#?}");
        let close = |a: DVec2, b: [f64; 2]| (a - DVec2::from(b)).length() < 1e-4;
        // rect: closed polyline with 4 knots.
        assert!(p[0].closed && p[0].kind == CurveKind::Polyline && p[0].knots.len() == 4);
        assert!(close(p[0].knots[2].pos, [50.0, 50.0]));
        // line: (100,10)-(180,10) in viewBox units -> (50,5)-(90,5).
        assert!(!p[1].closed && p[1].knots.len() == 2);
        assert!(close(p[1].knots[0].pos, [50.0, 5.0]) && close(p[1].knots[1].pos, [90.0, 5.0]));
        // polyline: 3 knots, open.
        assert!(!p[2].closed && p[2].knots.len() == 3 && close(p[2].knots[2].pos, [70.0, 30.0]));
        // polygon: closed, 3 knots.
        assert!(p[3].closed && p[3].knots.len() == 3 && close(p[3].knots[2].pos, [55.0, 45.0]));
        // circle: closed Bezier, every knot 5 units (r 10 * 0.5) from the centre (75, 40).
        assert!(p[4].closed && p[4].kind == CurveKind::Bezier);
        for k in &p[4].knots {
            assert!(((k.pos - DVec2::new(75.0, 40.0)).length() - 5.0).abs() < 1e-4);
        }
        let flat = p[4].flatten(0.001);
        for q in &flat {
            assert!(((*q - DVec2::new(75.0, 40.0)).length() - 5.0).abs() < 0.01);
        }
        // ellipse rotated by 90 degrees about its centre: extent 2.5 in x, 5 in y.
        let e = p[5].flatten(0.001);
        let (mut xmax, mut ymax) = (0.0f64, 0.0f64);
        for q in &e {
            xmax = xmax.max((q.x - 90.0).abs());
            ymax = ymax.max((q.y - 25.0).abs());
        }
        assert!(
            (xmax - 2.5).abs() < 0.01 && (ymax - 5.0).abs() < 0.01,
            "{xmax} {ymax}"
        );
        // quadratic path: an exact cubic, midpoint at (5, 0) + 0.5 * (0,0)..: apex (55, 2.5).
        let q = &p[6];
        assert_eq!(q.kind, CurveKind::Bezier);
        let mid = q.flatten(1e-4).into_iter().fold(0.0f64, |m, v| m.max(v.y));
        assert!((mid - 2.5).abs() < 1e-3, "{mid}");

        // World placement: the canvas onto a 1000 x 500 m rect, y flipped.
        let world = g.to_world(DRect::new(DVec2::ZERO, DVec2::new(1000.0, 500.0)));
        assert!(close(world.paths[1].knots[0].pos, [500.0, 450.0]));
    }

    #[test]
    fn bad_svg_is_a_clear_error() {
        for bad in [
            &b""[..],
            &b"<svg"[..],
            &b"not xml at all"[..],
            &b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"0\" height=\"0\"></svg>"[..],
            &b"\xff\xfe\x00<svg>"[..],
        ] {
            let e = svg_geometry(bad).unwrap_err();
            assert!(e.to_string().starts_with("bad svg data"), "{e}");
            assert!(rasterize_svg(bad, 8, 8).is_err());
        }
        // A linked image is not read (no file access).
        let s = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="4" height="4"><image href="/etc/passwd" width="4" height="4"/></svg>"##;
        let im = rasterize_svg(s, 4, 4).unwrap();
        assert!(im.data.iter().all(|&v| v == 0.0));
    }
}
