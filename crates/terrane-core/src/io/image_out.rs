//! Image writers (plan 5, Formats): PNG 16-bit grey and 8-bit RGBA (streamed by rows, ordered
//! dither for 8-bit), TIFF u8/u16/f32 (BigTIFF above 4 GiB), OpenEXR f32/f16, lossless WebP
//! RGBA, and SVG paths in world units.
//!
//! Owner: E5.
//!
//! Writers take values in file order (first row = north). The `*_from_field` helpers flip a
//! [`Field`] (row 0 = south) and quantise it; [`encode_field`] is the one entry point an export
//! job calls inside the evaluation pool. No writer starts a thread (EXR is `non_parallel`).

use crate::field::{Field, FieldKind};
use crate::io::common::{
    IoError, IoResult, MAX_PNG_PX, MAX_TIFF_PX, MAX_WEBP_PX, Norm, check_len, check_size,
    dither_u8, quantize_u8, quantize_u16, rows_north_first,
};
use crate::paths::{CurveKind, PathSet};
use crate::region::DRect;
use std::io::{Cursor, Seek, Write};

fn png_err(e: impl ToString) -> IoError {
    IoError::format("png", e)
}

/// The pixel layout of a PNG written by [`PngRowWriter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngLayout {
    Gray8,
    Gray16,
    Rgba8,
}

impl PngLayout {
    fn bytes_per_px(self) -> usize {
        match self {
            Self::Gray8 => 1,
            Self::Gray16 => 2,
            Self::Rgba8 => 4,
        }
    }
}

/// A PNG written row by row (north first), so a large export never holds the whole image in
/// memory as bytes. The sink must own its target (`BufWriter<File>`, see [`PngRowWriter::create`]).
pub struct PngRowWriter<W: Write + 'static> {
    inner: png::StreamWriter<'static, W>,
    layout: PngLayout,
    width: u32,
    rows_left: u32,
    row: Vec<u8>,
}

impl PngRowWriter<std::io::BufWriter<std::fs::File>> {
    /// Creates a PNG file at `path` for row-by-row writing.
    pub fn create(
        path: &std::path::Path,
        width: u32,
        height: u32,
        layout: PngLayout,
    ) -> IoResult<Self> {
        let f = std::fs::File::create(path).map_err(|e| IoError::os(path, &e))?;
        Self::new(
            std::io::BufWriter::with_capacity(1 << 16, f),
            width,
            height,
            layout,
        )
    }
}

fn png_encoder<W: Write>(
    w: W,
    width: u32,
    height: u32,
    layout: PngLayout,
) -> IoResult<png::Encoder<'static, W>> {
    check_size("PNG", width, height, MAX_PNG_PX)?;
    let mut e = png::Encoder::new(w, width, height);
    let (ct, bd) = match layout {
        PngLayout::Gray8 => (png::ColorType::Grayscale, png::BitDepth::Eight),
        PngLayout::Gray16 => (png::ColorType::Grayscale, png::BitDepth::Sixteen),
        PngLayout::Rgba8 => (png::ColorType::Rgba, png::BitDepth::Eight),
    };
    e.set_color(ct);
    e.set_depth(bd);
    e.set_compression(png::Compression::Fast);
    Ok(e)
}

fn write_png_whole<W: Write>(
    w: W,
    width: u32,
    height: u32,
    layout: PngLayout,
    bytes: &[u8],
) -> IoResult<()> {
    let mut pw = png_encoder(w, width, height, layout)?
        .write_header()
        .map_err(png_err)?;
    pw.write_image_data(bytes).map_err(png_err)?;
    pw.finish().map_err(png_err)
}

impl<W: Write + 'static> PngRowWriter<W> {
    /// Writes the header and returns the row writer.
    pub fn new(w: W, width: u32, height: u32, layout: PngLayout) -> IoResult<Self> {
        let inner = png_encoder(w, width, height, layout)?
            .write_header()
            .map_err(png_err)?
            .into_stream_writer()
            .map_err(png_err)?;
        Ok(Self {
            inner,
            layout,
            width,
            rows_left: height,
            row: Vec::with_capacity(width as usize * layout.bytes_per_px()),
        })
    }

    fn check_row(&self, len: usize, per_px: usize) -> IoResult<()> {
        if self.rows_left == 0 {
            return Err(IoError::Invalid("PNG: more rows than the height".into()));
        }
        if len != self.width as usize * per_px {
            return Err(IoError::Invalid(format!(
                "PNG row has {len} values, {} needed",
                self.width as usize * per_px
            )));
        }
        Ok(())
    }

    /// Writes one row of a `Gray16` PNG.
    pub fn write_row_u16(&mut self, row: &[u16]) -> IoResult<()> {
        if self.layout != PngLayout::Gray16 {
            return Err(IoError::Invalid("PNG: u16 row for an 8-bit layout".into()));
        }
        self.check_row(row.len(), 1)?;
        self.row.clear();
        for v in row {
            self.row.extend_from_slice(&v.to_be_bytes());
        }
        self.inner.write_all(&self.row).map_err(png_err)?;
        self.rows_left -= 1;
        Ok(())
    }

    /// Writes one row of a `Gray8` (1 byte per pixel) or `Rgba8` (4 bytes per pixel) PNG.
    pub fn write_row_u8(&mut self, row: &[u8]) -> IoResult<()> {
        let per_px = match self.layout {
            PngLayout::Gray8 => 1,
            PngLayout::Rgba8 => 4,
            PngLayout::Gray16 => {
                return Err(IoError::Invalid("PNG: u8 row for a 16-bit layout".into()));
            }
        };
        self.check_row(row.len(), per_px)?;
        self.inner.write_all(row).map_err(png_err)?;
        self.rows_left -= 1;
        Ok(())
    }

    /// Ends the file; errors if rows are missing.
    pub fn finish(self) -> IoResult<()> {
        if self.rows_left != 0 {
            return Err(IoError::Invalid(format!(
                "PNG: {} rows missing",
                self.rows_left
            )));
        }
        self.inner.finish().map_err(png_err)
    }
}

/// Writes a 16-bit grey PNG from `width * height` values, north first.
pub fn write_png_gray16<W: Write>(w: W, width: u32, height: u32, data: &[u16]) -> IoResult<()> {
    check_len("PNG gray16", data.len(), width, height, 1)?;
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_be_bytes()).collect();
    write_png_whole(w, width, height, PngLayout::Gray16, &bytes)
}

/// Writes an 8-bit grey PNG.
pub fn write_png_gray8<W: Write>(w: W, width: u32, height: u32, data: &[u8]) -> IoResult<()> {
    check_len("PNG gray8", data.len(), width, height, 1)?;
    write_png_whole(w, width, height, PngLayout::Gray8, data)
}

/// Writes an 8-bit RGBA PNG (`width * height * 4` bytes, north first).
pub fn write_png_rgba8<W: Write>(w: W, width: u32, height: u32, data: &[u8]) -> IoResult<()> {
    check_len("PNG rgba8", data.len(), width, height, 4)?;
    write_png_whole(w, width, height, PngLayout::Rgba8, data)
}

fn tiff_err(e: impl ToString) -> IoError {
    IoError::format("tiff", e)
}

/// Bytes above which a TIFF is written as BigTIFF (4 GiB minus room for the directory).
pub const BIGTIFF_ABOVE: u64 = (1u64 << 32) - (1 << 20);

fn write_tiff<W, C>(
    w: &mut W,
    width: u32,
    height: u32,
    data: &[C::Inner],
    bytes_per: u64,
) -> IoResult<()>
where
    W: Write + Seek,
    C: tiff::encoder::colortype::ColorType,
    [C::Inner]: tiff::encoder::TiffValue,
{
    check_size("TIFF", width, height, MAX_TIFF_PX)?;
    check_len("TIFF", data.len(), width, height, 1)?;
    let bytes = width as u64 * height as u64 * bytes_per;
    if bytes > BIGTIFF_ABOVE {
        let mut e = tiff::encoder::TiffEncoder::new_big(w).map_err(tiff_err)?;
        e.write_image::<C>(width, height, data).map_err(tiff_err)
    } else {
        let mut e = tiff::encoder::TiffEncoder::new(w).map_err(tiff_err)?;
        e.write_image::<C>(width, height, data).map_err(tiff_err)
    }
}

/// Writes a grey 8-bit TIFF.
pub fn write_tiff_u8<W: Write + Seek>(
    w: &mut W,
    width: u32,
    height: u32,
    data: &[u8],
) -> IoResult<()> {
    write_tiff::<W, tiff::encoder::colortype::Gray8>(w, width, height, data, 1)
}

/// Writes a grey 16-bit TIFF.
pub fn write_tiff_u16<W: Write + Seek>(
    w: &mut W,
    width: u32,
    height: u32,
    data: &[u16],
) -> IoResult<()> {
    write_tiff::<W, tiff::encoder::colortype::Gray16>(w, width, height, data, 2)
}

/// Writes a grey 32-bit float TIFF (BigTIFF above [`BIGTIFF_ABOVE`] bytes).
pub fn write_tiff_f32<W: Write + Seek>(
    w: &mut W,
    width: u32,
    height: u32,
    data: &[f32],
) -> IoResult<()> {
    write_tiff::<W, tiff::encoder::colortype::Gray32Float>(w, width, height, data, 4)
}

/// Sample precision of an EXR file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExrPrecision {
    F32,
    F16,
}

/// Writes an OpenEXR file with one f32 or f16 channel per entry (`name`, values north first),
/// ZIP-compressed (lossless).
pub fn write_exr<W: Write + Seek>(
    w: &mut W,
    width: u32,
    height: u32,
    channels: &[(&str, &[f32])],
    precision: ExrPrecision,
) -> IoResult<()> {
    use exr::prelude::*;
    check_size("EXR", width, height, MAX_PNG_PX)?;
    if channels.is_empty() {
        return Err(IoError::Invalid("EXR: no channels".into()));
    }
    let mut list: SmallVec<[AnyChannel<FlatSamples>; 4]> = SmallVec::new();
    for (name, data) in channels {
        check_len("EXR channel", data.len(), width, height, 1)?;
        if name.is_empty() || !name.is_ascii() {
            return Err(IoError::Invalid(format!("EXR: bad channel name {name:?}")));
        }
        let samples = match precision {
            ExrPrecision::F32 => FlatSamples::F32(data.to_vec()),
            ExrPrecision::F16 => FlatSamples::F16(data.iter().map(|&v| f16::from_f32(v)).collect()),
        };
        list.push(AnyChannel::new(*name, samples));
    }
    let layer = Layer::new(
        (width as usize, height as usize),
        LayerAttributes::default(),
        Encoding::FAST_LOSSLESS,
        AnyChannels::sort(list),
    );
    let image = Image::from_layer(layer);
    image
        .write()
        .non_parallel()
        .to_buffered(w)
        .map_err(|e| IoError::format("exr", e))
}

/// Writes a lossless WebP from 8-bit RGBA (`width * height * 4` bytes, north first). The round
/// trip is exact.
pub fn write_webp_rgba8<W: Write>(w: W, width: u32, height: u32, data: &[u8]) -> IoResult<()> {
    check_size("WebP", width, height, MAX_WEBP_PX)?;
    check_len("WebP rgba8", data.len(), width, height, 4)?;
    let enc = image_webp::WebPEncoder::new(w);
    enc.encode(data, width, height, image_webp::ColorType::Rgba8)
        .map_err(|e| IoError::format("webp", e))
}

// ---- field conversions ----

/// Channel `c` of a field, north first, as 16-bit values through `norm`.
pub fn u16_from_field(f: &Field, c: u8, norm: Norm) -> IoResult<Vec<u16>> {
    check_channel(f, c)?;
    let ch = f.channels as usize;
    Ok(rows_north_first(f)
        .flat_map(|r| r.iter().skip(c as usize).step_by(ch))
        .map(|&v| quantize_u16(norm.to_unit(v)))
        .collect())
}

/// Channel `c` of a field, north first, as f32 values (no normalisation).
pub fn f32_from_field(f: &Field, c: u8) -> IoResult<Vec<f32>> {
    check_channel(f, c)?;
    let ch = f.channels as usize;
    Ok(rows_north_first(f)
        .flat_map(|r| r.iter().skip(c as usize).step_by(ch).copied())
        .collect())
}

/// Channel `c` of a field, north first, as 8-bit values through `norm`, with ordered dither at
/// world pixel coordinates when `dither` is set (so tiles match the whole).
pub fn u8_from_field(f: &Field, c: u8, norm: Norm, dither: bool) -> IoResult<Vec<u8>> {
    check_channel(f, c)?;
    let [ox, oy] = f.region.world_px();
    let mut out = Vec::with_capacity((f.w() * f.h()) as usize);
    for y in (0..f.h()).rev() {
        let row = f.row(y);
        for x in 0..f.w() {
            let u = norm.to_unit(row[x as usize * f.channels as usize + c as usize]);
            out.push(if dither {
                dither_u8(u, ox + x as i64, oy + y as i64)
            } else {
                quantize_u8(u)
            });
        }
    }
    Ok(out)
}

/// A colour field (linear RGBA) as 8-bit sRGB RGBA, north first; colour is sRGB-encoded before
/// the ordered dither, alpha is linear.
pub fn rgba8_from_field(f: &Field, dither: bool) -> IoResult<Vec<u8>> {
    if f.channels != 4 {
        return Err(IoError::Invalid(format!(
            "RGBA export needs 4 channels, the field has {}",
            f.channels
        )));
    }
    let [ox, oy] = f.region.world_px();
    let mut out = Vec::with_capacity((f.w() * f.h() * 4) as usize);
    for y in (0..f.h()).rev() {
        let row = f.row(y);
        for x in 0..f.w() {
            let px = &row[x as usize * 4..x as usize * 4 + 4];
            let (wx, wy) = (ox + x as i64, oy + y as i64);
            for (c, &v) in px.iter().enumerate() {
                let u = if c < 3 {
                    terrane_color::oklab::srgb_encode(if v.is_nan() {
                        0.0
                    } else {
                        v.clamp(0.0, 1.0)
                    })
                } else {
                    v
                };
                out.push(if dither {
                    dither_u8(u, wx, wy)
                } else {
                    quantize_u8(u)
                });
            }
        }
    }
    Ok(out)
}

fn check_channel(f: &Field, c: u8) -> IoResult<()> {
    if c >= f.channels {
        return Err(IoError::Invalid(format!(
            "channel {c} asked, the field has {}",
            f.channels
        )));
    }
    Ok(())
}

/// How [`encode_field`] writes a field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FieldEncoding {
    /// 16-bit grey PNG of channel 0 through `norm`.
    Png16 { norm: Norm },
    /// 8-bit grey PNG of channel 0 through `norm`, optional ordered dither.
    Png8 { norm: Norm, dither: bool },
    /// 8-bit RGBA PNG of a colour field (sRGB), optional ordered dither.
    PngRgba8 { dither: bool },
    /// 16-bit grey TIFF of channel 0 through `norm`.
    TiffU16 { norm: Norm },
    /// 32-bit float grey TIFF of channel 0, values as stored.
    TiffF32,
    /// EXR with every channel of the field (`Y`; `R`,`G`,`B`,`A` for colour; `X`,`Y` for
    /// vectors).
    Exr { precision: ExrPrecision },
    /// Lossless WebP of a colour field (sRGB 8-bit RGBA). Not offered for height (plan 5).
    WebP { dither: bool },
}

/// Encodes a field into the bytes of a file. Run it inside the evaluation pool; write the bytes
/// on the IO threads ([`crate::io::common::export_job`]).
pub fn encode_field(f: &Field, enc: FieldEncoding) -> IoResult<Vec<u8>> {
    let (w, h) = (f.w(), f.h());
    let mut out = Cursor::new(Vec::new());
    match enc {
        FieldEncoding::Png16 { norm } => {
            write_png_gray16(&mut out, w, h, &u16_from_field(f, 0, norm)?)?
        }
        FieldEncoding::Png8 { norm, dither } => {
            write_png_gray8(&mut out, w, h, &u8_from_field(f, 0, norm, dither)?)?
        }
        FieldEncoding::PngRgba8 { dither } => {
            write_png_rgba8(&mut out, w, h, &rgba8_from_field(f, dither)?)?
        }
        FieldEncoding::TiffU16 { norm } => {
            write_tiff_u16(&mut out, w, h, &u16_from_field(f, 0, norm)?)?
        }
        FieldEncoding::TiffF32 => write_tiff_f32(&mut out, w, h, &f32_from_field(f, 0)?)?,
        FieldEncoding::Exr { precision } => {
            let names: &[&str] = match (f.kind, f.channels) {
                (FieldKind::Color, 4) => &["R", "G", "B", "A"],
                (_, 1) => &["Y"],
                (_, 2) => &["X", "Y"],
                (_, 3) => &["R", "G", "B"],
                (_, 4) => &["R", "G", "B", "A"],
                _ => return Err(IoError::Invalid(format!("EXR: {} channels", f.channels))),
            };
            let cols: Vec<Vec<f32>> = (0..f.channels)
                .map(|c| f32_from_field(f, c))
                .collect::<IoResult<_>>()?;
            let chans: Vec<(&str, &[f32])> = names
                .iter()
                .copied()
                .zip(cols.iter().map(|c| c.as_slice()))
                .collect();
            write_exr(&mut out, w, h, &chans, precision)?
        }
        FieldEncoding::WebP { dither } => {
            if f.kind == FieldKind::Height {
                return Err(IoError::Invalid(
                    "WebP is 8-bit and not offered for height".into(),
                ));
            }
            write_webp_rgba8(&mut out, w, h, &rgba8_from_field(f, dither)?)?
        }
    }
    Ok(out.into_inner())
}

// ---- SVG paths ----

/// Style of [`write_svg_paths`].
#[derive(Clone, Debug, PartialEq)]
pub struct SvgStyle {
    /// Stroke colour (an SVG colour such as `#000000`).
    pub stroke: String,
    /// Stroke width in metres (world units).
    pub stroke_width: f64,
    /// Fill of closed curves; `None` writes `fill="none"`.
    pub fill: Option<String>,
}

impl Default for SvgStyle {
    fn default() -> Self {
        Self {
            stroke: "#000000".into(),
            stroke_width: 1.0,
            fill: None,
        }
    }
}

/// A number in millimetre precision without trailing zeros (deterministic text).
fn num(v: f64) -> String {
    // Non-finite values become 0; huge finite ones keep their value (`v * 1000` would overflow
    // to infinity and print `inf`, which is not an SVG number).
    let v = if !v.is_finite() {
        0.0
    } else if v.abs() < 1e15 {
        (v * 1000.0).round() / 1000.0
    } else {
        v
    };
    let v = if v == 0.0 { 0.0 } else { v };
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// Writes paths as an SVG in world units: the viewBox is `view` (metres), north up. SVG's y axis
/// points down, so a world point `(x, y)` is written as `(x, -y)` and the viewBox starts at
/// `-view.max.y`. Bezier curves are written as cubic segments, polylines as line segments.
pub fn write_svg_paths<W: Write>(
    mut w: W,
    paths: &PathSet,
    view: DRect,
    style: &SvgStyle,
) -> IoResult<()> {
    let size = view.size();
    if !(size.x > 0.0 && size.y > 0.0) {
        return Err(IoError::Invalid("SVG view rectangle is empty".into()));
    }
    let fill = style
        .fill
        .as_deref()
        .map(escape_attr)
        .unwrap_or_else(|| "none".into());
    writeln!(
        w,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}" viewBox="{} {} {} {}">"#,
        num(size.x),
        num(size.y),
        num(view.min.x),
        num(-view.max.y),
        num(size.x),
        num(size.y)
    )?;
    writeln!(
        w,
        r#"<g fill="{fill}" stroke="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round">"#,
        escape_attr(&style.stroke),
        num(style.stroke_width)
    )?;
    let p = |v: glam::DVec2| format!("{} {}", num(v.x), num(-v.y));
    for c in &paths.paths {
        let Some(first) = c.knots.first() else {
            continue;
        };
        let mut d = format!("M {}", p(first.pos));
        let n = c.knots.len();
        let segs = if c.closed { n } else { n - 1 };
        for i in 0..segs {
            let a = &c.knots[i];
            let b = &c.knots[(i + 1) % n];
            match c.kind {
                CurveKind::Bezier => {
                    d.push_str(&format!(
                        " C {} {} {}",
                        p(a.pos + a.handle_out),
                        p(b.pos + b.handle_in),
                        p(b.pos)
                    ));
                }
                CurveKind::Polyline => {
                    if !(c.closed && i + 1 == n) {
                        d.push_str(&format!(" L {}", p(b.pos)));
                    }
                }
            }
        }
        if c.closed {
            d.push_str(" Z");
        }
        writeln!(w, r#"<path d="{d}"/>"#)?;
    }
    writeln!(w, "</g>\n</svg>")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::image_in::{self, SampleType};
    use crate::paths::{Knot, PathCurve};
    use crate::region::Region;
    use glam::DVec2;

    fn test_field(kind: FieldKind, w: u32, h: u32) -> Field {
        let r = Region::on_grid(2.0, 5, -3, w, h);
        Field::from_fn(kind, r, |x, y, c| {
            (x as f32 * 7.0 + y as f32 * 13.0 + c as f32 * 0.25) / 100.0
        })
    }

    #[test]
    fn png_row_writer_checks_rows() {
        let dir = tempfile::tempdir().unwrap();
        let mut pw =
            PngRowWriter::create(&dir.path().join("a.png"), 2, 2, PngLayout::Gray16).unwrap();
        assert!(pw.write_row_u8(&[0, 0]).is_err());
        assert!(pw.write_row_u16(&[1]).is_err());
        pw.write_row_u16(&[1, 2]).unwrap();
        assert!(pw.finish().is_err(), "a row is missing");
        let p = dir.path().join("b.png");
        let mut pw = PngRowWriter::create(&p, 1, 1, PngLayout::Rgba8).unwrap();
        assert!(pw.write_row_u16(&[1]).is_err());
        pw.write_row_u8(&[1, 2, 3, 4]).unwrap();
        assert!(pw.write_row_u8(&[1, 2, 3, 4]).is_err(), "too many rows");
        pw.finish().unwrap();
        let im = image_in::read_image(&p).unwrap();
        assert_eq!(
            im.data,
            vec![1.0 / 255.0, 2.0 / 255.0, 3.0 / 255.0, 4.0 / 255.0]
        );
        assert!(PngRowWriter::new(Vec::new(), MAX_PNG_PX + 1, 1, PngLayout::Gray8).is_err());
        assert!(write_png_gray16(Vec::new(), 2, 2, &[0; 3]).is_err());
        let mut g8 = Vec::new();
        write_png_gray8(&mut g8, 2, 1, &[10, 250]).unwrap();
        let im = image_in::decode_png(&g8).unwrap();
        assert_eq!(im.data, vec![10.0 / 255.0, 250.0 / 255.0]);
    }

    #[test]
    fn field_conversions_flip_and_normalise() {
        let r = Region::on_grid(1.0, 0, 0, 2, 2);
        let f = Field::from_vec(FieldKind::Height, r, 1, &[0.0, 100.0, 200.0, 400.0]).unwrap();
        let n = Norm::new(0.0, 400.0);
        assert_eq!(
            u16_from_field(&f, 0, n).unwrap(),
            vec![32768, 65535, 0, 16384]
        );
        assert_eq!(
            f32_from_field(&f, 0).unwrap(),
            vec![200.0, 400.0, 0.0, 100.0]
        );
        assert_eq!(
            u8_from_field(&f, 0, n, false).unwrap(),
            vec![128, 255, 0, 64]
        );
        assert!(u16_from_field(&f, 1, n).is_err());
        assert!(rgba8_from_field(&f, false).is_err());
        let c = Field::from_vec(
            FieldKind::Color,
            Region::on_grid(1.0, 0, 0, 1, 1),
            4,
            &[1.0, 0.0, 0.214_041_14, 0.5],
        )
        .unwrap();
        assert_eq!(rgba8_from_field(&c, false).unwrap(), vec![255, 0, 128, 128]);
        // Dither at world coordinates: a tile equals the matching part of the whole.
        let whole = test_field(FieldKind::Mask, 8, 8);
        let tile = whole.crop(&Region::on_grid(2.0, 9, -1, 4, 4)).unwrap();
        let a = u8_from_field(&whole, 0, Norm::unit(), true).unwrap();
        let b = u8_from_field(&tile, 0, Norm::unit(), true).unwrap();
        for ty in 0..4 {
            for tx in 0..4 {
                // tile row ty (north first) is whole row (8 - 1 - (2 + 3 - ty)) ...
                let wy_south = 2 + (3 - ty); // tile south row index 3-ty inside whole
                let whole_row = 7 - wy_south;
                assert_eq!(b[ty * 4 + tx], a[whole_row * 8 + 4 + tx]);
            }
        }
    }

    #[test]
    fn encode_field_every_encoding_reads_back() {
        let h = test_field(FieldKind::Height, 9, 5);
        let n = Norm::new(0.0, 1.0);
        let im = image_in::decode_png(&encode_field(&h, FieldEncoding::Png16 { norm: n }).unwrap())
            .unwrap();
        assert_eq!((im.w, im.h, im.sample), (9, 5, SampleType::U16));
        // North-west pixel = field (0, h-1).
        assert!((im.data[0] - h.get(0, 4, 0).unwrap()).abs() < 1.0 / 65535.0);
        let im = image_in::decode_png(
            &encode_field(
                &h,
                FieldEncoding::Png8 {
                    norm: n,
                    dither: true,
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(im.sample, SampleType::U8);
        let im =
            image_in::decode_tiff(&encode_field(&h, FieldEncoding::TiffU16 { norm: n }).unwrap())
                .unwrap();
        assert_eq!(im.sample, SampleType::U16);
        let im = image_in::decode_tiff(&encode_field(&h, FieldEncoding::TiffF32).unwrap()).unwrap();
        assert_eq!(im.data, f32_from_field(&h, 0).unwrap());
        let im = image_in::decode_exr(
            &encode_field(
                &h,
                FieldEncoding::Exr {
                    precision: ExrPrecision::F32,
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(im.data, f32_from_field(&h, 0).unwrap());
        assert!(encode_field(&h, FieldEncoding::WebP { dither: false }).is_err());
        assert!(encode_field(&h, FieldEncoding::PngRgba8 { dither: false }).is_err());

        let c = test_field(FieldKind::Color, 6, 4);
        let png = encode_field(&c, FieldEncoding::PngRgba8 { dither: false }).unwrap();
        let webp = encode_field(&c, FieldEncoding::WebP { dither: false }).unwrap();
        assert_eq!(
            image_in::decode_png(&png).unwrap().data,
            image_in::decode_webp(&webp).unwrap().data
        );
        let exr = image_in::decode_exr(
            &encode_field(
                &c,
                FieldEncoding::Exr {
                    precision: ExrPrecision::F16,
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(exr.channels, 4);
        let v = test_field(FieldKind::Vector2, 3, 3);
        let exr = image_in::decode_exr(
            &encode_field(
                &v,
                FieldEncoding::Exr {
                    precision: ExrPrecision::F32,
                },
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(exr.channels, 2);
    }

    #[test]
    fn writers_reject_bad_sizes() {
        let mut c = Cursor::new(Vec::new());
        assert!(write_tiff_u16(&mut c, 2, 2, &[0; 3]).is_err());
        assert!(write_tiff_f32(&mut c, 0, 2, &[]).is_err());
        assert!(write_exr(&mut c, 1, 1, &[], ExrPrecision::F32).is_err());
        assert!(write_exr(&mut c, 1, 1, &[("", &[0.0])], ExrPrecision::F32).is_err());
        assert!(write_exr(&mut c, 1, 1, &[("Y", &[0.0, 1.0])], ExrPrecision::F32).is_err());
        assert!(write_webp_rgba8(Vec::new(), MAX_WEBP_PX + 1, 1, &[]).is_err());
        assert!(write_webp_rgba8(Vec::new(), 1, 1, &[0; 3]).is_err());
        assert_eq!(BIGTIFF_ABOVE, 4_293_918_720);
    }

    #[test]
    fn svg_numbers_are_short_and_stable() {
        assert!(!num(1e308).contains("inf") && !num(-1e306).contains("inf"));
        assert_eq!(num(1.0), "1");
        assert_eq!(num(-0.0001), "0");
        assert_eq!(num(2.5), "2.5");
        assert_eq!(num(1234.56789), "1234.568");
        assert_eq!(num(f64::NAN), "0");
        assert_eq!(escape_attr("a\"<&"), "a&quot;&lt;&amp;");
    }

    #[test]
    fn svg_paths_round_trip_through_the_reader() {
        let mut road = PathCurve {
            knots: vec![
                Knot::at(DVec2::new(100.0, 200.0)),
                Knot::at(DVec2::new(300.0, 250.0)),
            ],
            closed: false,
            kind: CurveKind::Bezier,
        };
        road.knots[0].handle_out = DVec2::new(50.0, 0.0);
        road.knots[1].handle_in = DVec2::new(-50.0, 0.0);
        let lake = PathCurve {
            knots: vec![
                Knot::at(DVec2::new(10.0, 10.0)),
                Knot::at(DVec2::new(60.0, 10.0)),
                Knot::at(DVec2::new(60.0, 40.0)),
            ],
            closed: true,
            kind: CurveKind::Polyline,
        };
        let set = PathSet {
            paths: vec![road.clone(), lake.clone(), PathCurve::default()],
        };
        let view = DRect::new(DVec2::ZERO, DVec2::new(400.0, 300.0));
        let mut out = Vec::new();
        write_svg_paths(&mut out, &set, view, &SvgStyle::default()).unwrap();
        let text = String::from_utf8(out.clone()).unwrap();
        assert!(text.contains(r#"viewBox="0 -300 400 300""#), "{text}");
        // Read back: SVG canvas units are metres; to_world on the same view gives world coords.
        let g = image_in::svg_geometry(&out).unwrap();
        assert_eq!(g.size, [400.0, 300.0]);
        let back = g.to_world(view);
        assert_eq!(back.paths.len(), 2);
        let near = |a: DVec2, b: DVec2| (a - b).length() < 1e-3;
        assert_eq!(back.paths[0].kind, CurveKind::Bezier);
        assert!(near(back.paths[0].knots[0].pos, road.knots[0].pos));
        assert!(near(back.paths[0].knots[1].pos, road.knots[1].pos));
        assert!(near(
            back.paths[0].knots[0].handle_out,
            road.knots[0].handle_out
        ));
        assert!(near(
            back.paths[0].knots[1].handle_in,
            road.knots[1].handle_in
        ));
        assert!(back.paths[1].closed && back.paths[1].kind == CurveKind::Polyline);
        assert_eq!(back.paths[1].knots.len(), 3);
        for (a, b) in back.paths[1].knots.iter().zip(&lake.knots) {
            assert!(near(a.pos, b.pos));
        }
        assert!(
            write_svg_paths(
                Vec::new(),
                &set,
                DRect::new(DVec2::ZERO, DVec2::ZERO),
                &SvgStyle::default()
            )
            .is_err()
        );
    }

    fn identify(path: &std::path::Path) -> Option<String> {
        let out = std::process::Command::new("identify")
            .args(["-format", "%m %w %h %z %[channels]\n"])
            .arg(path)
            .output()
            .ok()?;
        assert!(
            out.status.success(),
            "identify refused {}: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr)
        );
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    #[test]
    fn imagemagick_identify_accepts_the_files() {
        let dir = tempfile::tempdir().unwrap();
        let h = test_field(FieldKind::Height, 33, 17);
        let c = test_field(FieldKind::Color, 33, 17);
        let n = Norm::new(0.0, 1.0);
        let cases: Vec<(&str, Vec<u8>, &str)> = vec![
            (
                "h16.png",
                encode_field(&h, FieldEncoding::Png16 { norm: n }).unwrap(),
                "PNG 33 17 16",
            ),
            (
                "h8.png",
                encode_field(
                    &h,
                    FieldEncoding::Png8 {
                        norm: n,
                        dither: true,
                    },
                )
                .unwrap(),
                "PNG 33 17 8",
            ),
            (
                "c.png",
                encode_field(&c, FieldEncoding::PngRgba8 { dither: true }).unwrap(),
                "PNG 33 17 8",
            ),
            (
                "h16.tif",
                encode_field(&h, FieldEncoding::TiffU16 { norm: n }).unwrap(),
                "TIFF 33 17 16",
            ),
            (
                "h32.tif",
                encode_field(&h, FieldEncoding::TiffF32).unwrap(),
                "TIFF 33 17 32",
            ),
            (
                "c.webp",
                encode_field(&c, FieldEncoding::WebP { dither: false }).unwrap(),
                "WEBP 33 17 8",
            ),
        ];
        for (name, bytes, want) in cases {
            let p = dir.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            let Some(got) = identify(&p) else {
                println!("ImageMagick identify is not installed; skipped");
                return;
            };
            assert!(
                got.starts_with(want),
                "{name}: identify says {got:?}, expected {want:?}"
            );
        }
    }

    const THREADS_CHILD: &str = "TERRANE_E5_THREADS_CHILD";

    /// Plan 2.9: no codec starts threads. Encodes every format in an evaluation pool and writes
    /// on the IO threads, then lists the process's threads (in a child process, so other tests
    /// do not add threads).
    #[test]
    fn exports_start_no_threads_of_their_own() {
        use crate::eval::threads::{EvalPool, IoThreads, process_thread_names};
        use crate::io::common::{export_job, wait_export};
        if std::env::var_os(THREADS_CHILD).is_none() {
            let exe = std::env::current_exe().unwrap();
            let out = std::process::Command::new(exe)
                .args([
                    "--exact",
                    "io::image_out::tests::exports_start_no_threads_of_their_own",
                    "--test-threads=1",
                ])
                .env(THREADS_CHILD, "1")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string()
                + &String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success() && text.contains("1 passed"), "{text}");
            return;
        }
        let before = process_thread_names();
        let pool = EvalPool::new("terrane-eval", 3, 0).unwrap();
        let io = IoThreads::start().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let h = test_field(FieldKind::Height, 300, 200);
        let c = test_field(FieldKind::Color, 300, 200);
        let n = Norm::new(0.0, 1.0);
        let jobs: Vec<(&str, &Field, FieldEncoding)> = vec![
            ("a.png", &h, FieldEncoding::Png16 { norm: n }),
            ("b.png", &c, FieldEncoding::PngRgba8 { dither: true }),
            ("c.tif", &h, FieldEncoding::TiffU16 { norm: n }),
            ("d.tif", &h, FieldEncoding::TiffF32),
            (
                "e.exr",
                &c,
                FieldEncoding::Exr {
                    precision: ExrPrecision::F16,
                },
            ),
            (
                "f.exr",
                &h,
                FieldEncoding::Exr {
                    precision: ExrPrecision::F32,
                },
            ),
            ("g.webp", &c, FieldEncoding::WebP { dither: true }),
        ];
        let mut tickets = Vec::new();
        for (name, f, enc) in jobs {
            tickets.push(
                export_job(&pool, &io, dir.path().join(name), move || {
                    encode_field(f, enc)
                })
                .unwrap(),
            );
        }
        for t in tickets {
            assert!(wait_export(t).unwrap() > 0);
        }
        // Readers run in the pool as well.
        pool.install(|| {
            for name in ["a.png", "c.tif", "e.exr", "g.webp"] {
                crate::io::image_in::read_image(&dir.path().join(name)).unwrap();
            }
        });
        let after = process_thread_names();
        let extra: Vec<&String> = after
            .iter()
            .filter(|n| !n.starts_with("terrane-") && !before.contains(n))
            .collect();
        assert!(
            extra.is_empty(),
            "threads not started by Terrane: {extra:?} (all: {after:?})"
        );
        let eval = after
            .iter()
            .filter(|n| n.starts_with("terrane-eval"))
            .count();
        let iot = after.iter().filter(|n| n.starts_with("terrane-io")).count();
        assert_eq!((eval, iot), (3, crate::eval::threads::IO_THREADS));
    }
}
