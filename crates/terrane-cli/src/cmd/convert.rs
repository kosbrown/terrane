//! `terrane convert` (plan 5 "CLI", "Formats", "Tile sets"). Owner: B4.
//!
//! `terrane convert <input> <output> [--depth u8|u16|f16|f32] [--range LO:HI] [--tile PX
//! [--naming PATTERN] [--shared-edge] [--y-up]]`
//!
//! Reads a height or colour file (PNG, TIFF, OpenEXR, JPEG, WebP, raw r16/r32 with its sidecar)
//! and writes it in the format of the output's extension through the export writers of
//! `terrane_core::io::tiles_out` (the same quantisation as a build). A file with three or more
//! channels is a colour field; anything else is a height field from the first channel. With
//! `--tile` the output names a tile set: the files go next to it, named by the pattern (tokens
//! `{name}` = the output's file stem, `{channel}`, `{x}`, `{y}`, `{row}`, `{col}`, `{lod}`).
//!
//! Normalisation of 8- and 16-bit outputs: `--range`, else 0..1 for an integer input (its values
//! were read as 0..1, so a PNG to TIFF round trip keeps the samples), else the measured range.
//! The result is one JSON object on stdout.

use crate::{CliError, emit};
use clap::Args;
use serde_json::json;
use std::path::{Path, PathBuf};
use terrane_core::eval::threads::{EVAL_PREFIX, EvalPool, IoThreads, available_cores};
use terrane_core::field::{Field, FieldKind};
use terrane_core::io::common::{FileFormat, IoError, Norm};
use terrane_core::io::image_in::{ChannelSel, RasterImage, SampleType, read_image};
use terrane_core::io::image_out::ExrPrecision;
use terrane_core::io::manifest::ExportManifest;
use terrane_core::io::raw::{RawFormat, read_raw};
use terrane_core::io::tiles_out::{
    ExportFormat, ExportThreads, NamingTemplate, Samples, TileSetSpec, export_single_file,
    export_tile_set,
};
use terrane_core::region::Region;

/// The default tile naming pattern (the Output node's default).
pub const DEFAULT_NAMING: &str = "{name}_{x}_{y}";
/// Ground size of one pixel of a converted file: files carry no world placement.
const PX_METRES: f64 = 1.0;

/// `terrane convert`.
#[derive(Args, Debug)]
#[command(
    about = "Convert a height or colour file to another format or to a tile set.",
    long_about = "Convert a height or colour file to another format, or cut it into a tile set. \
    Inputs: PNG, TIFF, OpenEXR, JPEG, WebP, raw r16/r32 (with its JSON sidecar). The output \
    format comes from the extension: png, webp (colour), exr, tif/tiff, r16, r32. Prints one \
    JSON object with the files written."
)]
pub struct ConvertArgs {
    /// The file to read.
    pub input: PathBuf,
    /// The file to write (with --tile: the folder and name of the tile set).
    pub output: PathBuf,
    /// Sample depth of the output: u8, u16 (PNG and TIFF default), f16 or f32 (EXR default).
    #[arg(long, value_name = "u8|u16|f16|f32")]
    pub depth: Option<String>,
    /// Height range mapped to 0..1 for 8- and 16-bit outputs, for example `0:4096`.
    #[arg(long, value_name = "LO:HI", value_parser = parse_range, allow_hyphen_values = true)]
    pub range: Option<(f32, f32)>,
    /// Write a tile set with tiles of this edge in pixels instead of one file.
    #[arg(long, value_name = "PX")]
    pub tile: Option<u32>,
    /// Tile file name pattern.
    #[arg(long, value_name = "PATTERN", default_value = DEFAULT_NAMING, requires = "tile")]
    pub naming: String,
    /// Neighbouring tiles share their edge pixels (tiles of 2^n + 1).
    #[arg(long, requires = "tile")]
    pub shared_edge: bool,
    /// Tile rows count from the south.
    #[arg(long, requires = "tile")]
    pub y_up: bool,
}

/// `--range` value parser: `LO:HI` with LO < HI.
pub fn parse_range(s: &str) -> Result<(f32, f32), String> {
    let (lo, hi) = s
        .split_once(':')
        .ok_or_else(|| format!("bad range `{s}`: use LO:HI"))?;
    let lo: f32 = lo
        .trim()
        .parse()
        .map_err(|_| format!("bad range start `{lo}`"))?;
    let hi: f32 = hi
        .trim()
        .parse()
        .map_err(|_| format!("bad range end `{hi}`"))?;
    if lo.is_finite() && hi.is_finite() && lo < hi {
        Ok((lo, hi))
    } else {
        Err(format!("bad range `{s}`: LO must be below HI"))
    }
}

/// Runs `terrane convert`.
pub fn main(a: &ConvertArgs) -> Result<(), CliError> {
    let image = read_input(&a.input)?;
    let field = to_field(&image)?;
    let norm = a
        .range
        .map(|(lo, hi)| Norm::new(lo, hi))
        .unwrap_or_else(|| default_norm(&image, &field));
    let format = output_format(&a.output, field.kind, a.depth.as_deref(), norm)?;
    let pool = EvalPool::new(EVAL_PREFIX, available_cores(), 0)
        .map_err(|e| CliError::Failed(format!("cannot start the evaluation threads: {e}")))?;
    let io = IoThreads::start()
        .map_err(|e| CliError::Failed(format!("cannot start the IO threads: {e}")))?;
    let threads = ExportThreads {
        pool: &pool,
        io: &io,
    };
    let (dir, name) = split_output(&a.output)?;
    let mut manifest = ExportManifest::default();
    let report = match a.tile {
        Some(tile_px) => {
            let spec = TileSetSpec {
                name: stem(&name),
                channel: channel_name(field.kind).into(),
                naming: NamingTemplate::parse(&a.naming).map_err(usage)?,
                tile_px,
                shared_edge: a.shared_edge,
                y_up: a.y_up,
                format,
            };
            export_tile_set(&field, &spec, &dir, threads, &mut manifest)
        }
        None => export_single_file(&field, format, &dir, &name, threads, &mut manifest),
    }
    .map_err(failed)?;
    let v = json!({
        "input": a.input.display().to_string(),
        "width": image.w,
        "height": image.h,
        "kind": channel_name(field.kind),
        "format": format.manifest_name(),
        "range": [norm.lo, norm.hi],
        "dir": dir.display().to_string(),
        "files": manifest.files.iter().map(|f| f.path.clone()).collect::<Vec<_>>(),
        "bytes": report.bytes,
    });
    emit(&format!("{v}\n"))
}

fn usage(e: IoError) -> CliError {
    CliError::Usage(e.to_string())
}

fn failed(e: IoError) -> CliError {
    CliError::Failed(e.to_string())
}

/// Reads the input; raw files in their sidecar's units (r16 mapped back through min..max).
pub fn read_input(path: &Path) -> Result<RasterImage, CliError> {
    let err = |e: IoError| CliError::Usage(format!("{}: {e}", path.display()));
    if matches!(
        FileFormat::from_path(path),
        Some(FileFormat::R16 | FileFormat::R32)
    ) {
        let r = read_raw(path).map_err(err)?;
        let values = r.values();
        return RasterImage::new(r.image.w, r.image.h, 1, SampleType::F32, false, values)
            .map_err(err);
    }
    read_image(path).map_err(err)
}

/// The image as a field: colour for three or more channels, else height from channel 0.
pub fn to_field(image: &RasterImage) -> Result<Field, CliError> {
    let kind = if image.channels >= 3 {
        FieldKind::Color
    } else {
        FieldKind::Height
    };
    let region = Region::on_grid(PX_METRES, 0, 0, image.w, image.h);
    image
        .to_field(kind, region, ChannelSel::Index(0))
        .map_err(|e| CliError::Usage(e.to_string()))
}

/// 0..1 for integer inputs, else the measured range of the values (a flat field gets a range
/// of one unit).
pub fn default_norm(image: &RasterImage, field: &Field) -> Norm {
    if image.sample.is_integer() {
        return Norm::new(0.0, 1.0);
    }
    let (lo, hi) = field
        .data()
        .iter()
        .filter(|v| v.is_finite())
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
    if lo.is_finite() && hi > lo {
        Norm::new(lo, hi)
    } else if lo.is_finite() {
        Norm::new(lo, lo + 1.0)
    } else {
        Norm::new(0.0, 1.0)
    }
}

/// The export format of an output path for a field kind and an optional depth.
pub fn output_format(
    path: &Path,
    kind: FieldKind,
    depth: Option<&str>,
    norm: Norm,
) -> Result<ExportFormat, CliError> {
    let colour = kind == FieldKind::Color;
    let bad_depth =
        |d: &str| CliError::Usage(format!("--depth {d} does not fit {}", path.display()));
    let ext = FileFormat::from_path(path).ok_or_else(|| {
        CliError::Usage(format!(
            "{}: unknown output format; use png, webp, exr, tif, r16 or r32",
            path.display()
        ))
    })?;
    Ok(match (ext, colour, depth) {
        (FileFormat::Png, true, None | Some("u8")) => ExportFormat::PngRgba8 { dither: true },
        (FileFormat::Png, false, None | Some("u16")) => ExportFormat::Png16 { norm },
        (FileFormat::Png, false, Some("u8")) => ExportFormat::Png8 { norm, dither: true },
        (FileFormat::WebP, true, None | Some("u8")) => ExportFormat::WebP { dither: true },
        (FileFormat::WebP, false, _) => {
            return Err(CliError::Usage(
                "WebP is 8-bit only and is not offered for height; use png, tif, exr or r16".into(),
            ));
        }
        (FileFormat::Exr, _, None | Some("f32")) => ExportFormat::Exr {
            precision: ExrPrecision::F32,
        },
        (FileFormat::Exr, _, Some("f16")) => ExportFormat::Exr {
            precision: ExrPrecision::F16,
        },
        (FileFormat::Tiff, true, None | Some("u8")) => {
            ExportFormat::Tiff(Samples::Rgba8 { dither: true })
        }
        (FileFormat::Tiff, false, None | Some("u16")) => ExportFormat::Tiff(Samples::U16 { norm }),
        (FileFormat::Tiff, false, Some("u8")) => {
            ExportFormat::Tiff(Samples::U8 { norm, dither: true })
        }
        (FileFormat::Tiff, false, Some("f32")) => ExportFormat::Tiff(Samples::F32),
        (FileFormat::R16, false, None | Some("u16")) => ExportFormat::Raw {
            format: RawFormat::R16,
            norm,
        },
        (FileFormat::R32, false, None | Some("f32")) => ExportFormat::Raw {
            format: RawFormat::R32,
            norm,
        },
        (FileFormat::R16 | FileFormat::R32, true, _) => {
            return Err(CliError::Usage(
                "raw files hold one channel; a colour file needs png, webp, exr or tif".into(),
            ));
        }
        (FileFormat::Png | FileFormat::WebP | FileFormat::Exr | FileFormat::Tiff, _, Some(d))
        | (FileFormat::R16 | FileFormat::R32, _, Some(d)) => return Err(bad_depth(d)),
        _ => {
            return Err(CliError::Usage(format!(
                "{}: not an image output; use png, webp, exr, tif, r16 or r32",
                path.display()
            )));
        }
    })
}

/// The folder (created if missing) and the file name of the output.
fn split_output(out: &Path) -> Result<(PathBuf, String), CliError> {
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| CliError::Usage(format!("{}: not a file name", out.display())))?;
    let dir = match out.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    std::fs::create_dir_all(&dir)
        .map_err(|e| CliError::Failed(format!("{}: {e}", dir.display())))?;
    Ok((dir, name))
}

/// The file name without its extension.
fn stem(name: &str) -> String {
    Path::new(name)
        .file_stem()
        .map_or_else(|| name.to_string(), |s| s.to_string_lossy().into_owned())
}

/// The `{channel}` token of a field kind.
fn channel_name(kind: FieldKind) -> &'static str {
    if kind == FieldKind::Color {
        "color"
    } else {
        "height"
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn range_parser() {
        assert_eq!(parse_range("0:4096"), Ok((0.0, 4096.0)));
        assert_eq!(parse_range("-10: 5"), Ok((-10.0, 5.0)));
        assert!(parse_range("5:5").is_err());
        assert!(parse_range("5").is_err());
        assert!(parse_range("a:b").is_err());
    }

    #[test]
    fn formats_by_extension_kind_and_depth() {
        let n = Norm::new(0.0, 1.0);
        let f = |p: &str, k, d| output_format(Path::new(p), k, d, n);
        assert_eq!(
            f("a.png", FieldKind::Height, None).unwrap(),
            ExportFormat::Png16 { norm: n }
        );
        assert_eq!(
            f("a.png", FieldKind::Color, None).unwrap(),
            ExportFormat::PngRgba8 { dither: true }
        );
        assert_eq!(
            f("a.tif", FieldKind::Height, Some("f32")).unwrap(),
            ExportFormat::Tiff(Samples::F32)
        );
        assert_eq!(
            f("a.exr", FieldKind::Height, Some("f16")).unwrap(),
            ExportFormat::Exr {
                precision: ExrPrecision::F16
            }
        );
        assert!(matches!(
            f("a.r16", FieldKind::Height, None).unwrap(),
            ExportFormat::Raw {
                format: RawFormat::R16,
                ..
            }
        ));
        for (p, k, d) in [
            ("a.webp", FieldKind::Height, None),
            ("a.r16", FieldKind::Color, None),
            ("a.png", FieldKind::Height, Some("f32")),
            ("a.obj", FieldKind::Height, None),
            ("a.xyz", FieldKind::Height, None),
        ] {
            assert!(f(p, k, d).is_err(), "{p} {d:?}");
        }
    }

    #[test]
    fn default_norm_by_sample_type() {
        let img = |sample, data: Vec<f32>| RasterImage::new(2, 1, 1, sample, false, data).unwrap();
        let i = img(SampleType::U16, vec![0.25, 0.5]);
        assert_eq!(
            default_norm(&i, &to_field(&i).unwrap()),
            Norm::new(0.0, 1.0)
        );
        let f = img(SampleType::F32, vec![-3.0, 7.0]);
        assert_eq!(
            default_norm(&f, &to_field(&f).unwrap()),
            Norm::new(-3.0, 7.0)
        );
        let flat = img(SampleType::F32, vec![2.0, 2.0]);
        assert_eq!(
            default_norm(&flat, &to_field(&flat).unwrap()),
            Norm::new(2.0, 3.0)
        );
    }

    #[test]
    fn colour_inputs_become_colour_fields() {
        let rgb = RasterImage::new(1, 1, 3, SampleType::F32, false, vec![0.1, 0.2, 0.3]).unwrap();
        assert_eq!(to_field(&rgb).unwrap().kind, FieldKind::Color);
    }
}
