//! File facts for the app's "Import heightmap" command (M4 guide design, A.3): what kind of
//! file a path is, its size in pixels, its bit depth and, for files that store real heights,
//! their range. The app reads the facts once, on an IO thread, to choose the starter
//! document's world size and height range and to show the file line of "Import settings".
//!
//! An image is decoded with the same readers the node uses, so the facts never disagree with
//! what the node will read. A PNG, the usual 16-bit height image, is an exception: its header
//! gives the size and the bit depth, and integer samples need no range, so the probe does not
//! decode the whole image a second time next to the node's own decode (a PNG whose header
//! cannot be read goes through the full reader, for its error message). A mesh is only checked
//! to exist: its size comes from the world.

use std::path::Path;

use terrane_core::io::common::MAX_IMPORT_PX;
use terrane_core::io::image_in::{ChannelSel, SampleType, read_image, svg_size};
use terrane_core::io::raw::{RawFormat, read_raw};

use crate::import::{FileKind, checked_path, file_kind};

/// File extensions of height images the Import node reads (lower case).
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "tif", "tiff", "exr", "jpg", "jpeg", "webp", "r16", "r32", "raw", "svg",
];

/// File extensions of meshes the Import node reads (lower case).
pub const MESH_EXTENSIONS: &[&str] = &["obj", "gltf", "glb", "stl"];

/// The world facts a raw file's JSON sidecar records.
#[derive(Clone, Debug, PartialEq)]
pub struct SidecarWorld {
    /// Metres per pixel, when the sidecar has it.
    pub px_m: Option<f64>,
    /// The heights of the lowest and highest sample value, in metres.
    pub height_range_m: [f64; 2],
}

/// What the app needs to know about a file before it imports it.
#[derive(Clone, Debug, PartialEq)]
pub struct FileFacts {
    pub kind: FileKind,
    /// Width and height in pixels (an SVG: its canvas size; a mesh: `[0, 0]`).
    pub size_px: [u32; 2],
    /// Bits per sample: 8, 16 or 32 (float files: 16 or 32). `None` for SVG and meshes.
    pub bits: Option<u8>,
    /// Lowest and highest value of a float file (EXR, float TIFF, r32): real heights in metres.
    pub float_range_m: Option<[f64; 2]>,
    /// The world a raw file's sidecar describes.
    pub sidecar: Option<SidecarWorld>,
}

impl FileFacts {
    /// True when the file holds 8-bit samples (the inspector repeats the node's notice).
    pub fn is_eight_bit(&self) -> bool {
        self.bits == Some(8)
    }

    /// A short description for the inspector: "2048 x 2048 px, 16-bit PNG".
    pub fn describe(&self, path: &Path) -> String {
        let format = path
            .extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_default();
        match (self.kind, self.bits) {
            (FileKind::Mesh, _) => format!("{format} mesh"),
            (FileKind::Svg, _) => {
                format!("{} x {} px, SVG drawing", self.size_px[0], self.size_px[1])
            }
            (FileKind::Image, Some(bits)) if self.float_range_m.is_some() => format!(
                "{} x {} px, {bits}-bit float {format}",
                self.size_px[0], self.size_px[1]
            ),
            (FileKind::Image, Some(bits)) => format!(
                "{} x {} px, {bits}-bit {format}",
                self.size_px[0], self.size_px[1]
            ),
            (FileKind::Image, None) => {
                format!("{} x {} px, {format}", self.size_px[0], self.size_px[1])
            }
        }
    }
}

/// True when the Import node reads files with this name (by extension).
pub fn is_importable(path: &Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    IMAGE_EXTENSIONS.contains(&ext.as_str()) || MESH_EXTENSIONS.contains(&ext.as_str())
}

/// Read the facts of the file at `path`. The error is a short sentence for a toast.
pub fn probe_file(path: &Path) -> Result<FileFacts, String> {
    let text = path.to_string_lossy();
    let path = checked_path(&text)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no file was chosen".to_string())?;
    match file_kind(path).map_err(|e| e.to_string())? {
        FileKind::Mesh => Ok(FileFacts {
            kind: FileKind::Mesh,
            size_px: [0, 0],
            bits: None,
            float_range_m: None,
            sidecar: None,
        }),
        FileKind::Svg => probe_svg(path),
        FileKind::Image if is_raw(path) => probe_raw(path),
        FileKind::Image => probe_png_header(path).map_or_else(|| probe_image(path), Ok),
    }
}

fn is_raw(path: &Path) -> bool {
    RawFormat::from_path(path).is_some()
}

fn probe_svg(path: &Path) -> Result<FileFacts, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let size = svg_size(&bytes).map_err(|e| e.to_string())?;
    Ok(FileFacts {
        kind: FileKind::Svg,
        size_px: [
            size[0].round().max(1.0) as u32,
            size[1].round().max(1.0) as u32,
        ],
        bits: None,
        float_range_m: None,
        sidecar: None,
    })
}

fn probe_raw(path: &Path) -> Result<FileFacts, String> {
    let raw = read_raw(path).map_err(|e| e.to_string())?;
    let side = &raw.sidecar;
    let (bits, float_range_m) = match side.format {
        RawFormat::R16 => (16, None),
        RawFormat::R32 => (32, value_range(&raw.values())),
    };
    let sidecar = raw.had_sidecar.then(|| SidecarWorld {
        px_m: side.px_m.filter(|p| p.is_finite() && *p > 0.0),
        height_range_m: [f64::from(side.min), f64::from(side.max)],
    });
    Ok(FileFacts {
        kind: FileKind::Image,
        size_px: [side.width, side.height],
        bits: Some(bits),
        float_range_m,
        sidecar,
    })
}

/// The facts of a PNG from its header alone; `None` for another format, a header that cannot be
/// read or an image larger than the readers take.
fn probe_png_header(path: &Path) -> Option<FileFacts> {
    let is_png = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("png"));
    if !is_png {
        return None;
    }
    let file = std::fs::File::open(path).ok()?;
    let reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .ok()?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 || w > MAX_IMPORT_PX || h > MAX_IMPORT_PX {
        return None;
    }
    // palette and low bit depths are expanded to 8 bits by the reader
    let bits = if info.bit_depth == png::BitDepth::Sixteen {
        16
    } else {
        8
    };
    Some(FileFacts {
        kind: FileKind::Image,
        size_px: [w, h],
        bits: Some(bits),
        float_range_m: None,
        sidecar: None,
    })
}

fn probe_image(path: &Path) -> Result<FileFacts, String> {
    let image = read_image(path).map_err(|e| e.to_string())?;
    let bits = match image.sample {
        SampleType::U8 => 8,
        SampleType::U16 | SampleType::F16 => 16,
        SampleType::U32 | SampleType::F32 => 32,
    };
    let float_range_m = if image.sample.is_integer() {
        None
    } else {
        let values = image
            .select(ChannelSel::LumaAlpha)
            .map_err(|e| e.to_string())?;
        value_range(&values)
    };
    Ok(FileFacts {
        kind: FileKind::Image,
        size_px: [image.w, image.h],
        bits: Some(bits),
        float_range_m,
        sidecar: None,
    })
}

/// The lowest and highest finite value; `None` when there is none.
fn value_range(values: &[f32]) -> Option<[f64; 2]> {
    let mut finite = values.iter().copied().filter(|v| v.is_finite());
    let first = finite.next()?;
    let (lo, hi) = finite.fold((first, first), |(lo, hi), v| (lo.min(v), hi.max(v)));
    Some([f64::from(lo), f64::from(hi)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::io::raw::{RawSidecar, RawWriter};

    fn write_png(path: &Path, w: u32, h: u32, sixteen: bool) {
        let file = std::fs::File::create(path).unwrap();
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Grayscale);
        enc.set_depth(if sixteen {
            png::BitDepth::Sixteen
        } else {
            png::BitDepth::Eight
        });
        let mut writer = enc.write_header().unwrap();
        let n = (w * h) as usize * if sixteen { 2 } else { 1 };
        writer.write_image_data(&vec![128u8; n]).unwrap();
    }

    #[test]
    fn png_facts_give_size_and_bits() {
        let d = tempfile::tempdir().unwrap();
        let eight = d.path().join("a.png");
        write_png(&eight, 30, 20, false);
        let f = probe_file(&eight).unwrap();
        assert_eq!(f.kind, FileKind::Image);
        assert_eq!(f.size_px, [30, 20]);
        assert_eq!(f.bits, Some(8));
        assert!(f.is_eight_bit());
        assert_eq!(f.float_range_m, None);
        assert_eq!(f.describe(&eight), "30 x 20 px, 8-bit PNG");
        let sixteen = d.path().join("b.png");
        write_png(&sixteen, 16, 16, true);
        let f = probe_file(&sixteen).unwrap();
        assert_eq!((f.size_px, f.bits), ([16, 16], Some(16)));
        assert!(!f.is_eight_bit());
        // the header probe agrees with the full reader
        for path in [&eight, &sixteen] {
            assert_eq!(probe_png_header(path), probe_image(path).ok());
        }
        // a PNG cut after its header: the header gives the facts, the node reports the rest
        let bytes = std::fs::read(&sixteen).unwrap();
        let cut = d.path().join("cut.png");
        std::fs::write(&cut, &bytes[..60]).unwrap();
        assert_eq!(probe_file(&cut).map(|f| f.size_px), Ok([16, 16]));
    }

    #[test]
    fn raw_files_give_the_sidecar_world_and_the_float_range() {
        let d = tempfile::tempdir().unwrap();
        let r16 = d.path().join("h.r16");
        let mut side = RawSidecar::new(RawFormat::R16, 4, 2, -10.0, 900.0);
        side.px_m = Some(5.0);
        let w = RawWriter::create(&r16, side).unwrap();
        w.write_block(0, 0, 4, 2, &[0.0; 8]).unwrap();
        w.finish().unwrap();
        let f = probe_file(&r16).unwrap();
        assert_eq!((f.size_px, f.bits), ([4, 2], Some(16)));
        assert_eq!(
            f.sidecar,
            Some(SidecarWorld {
                px_m: Some(5.0),
                height_range_m: [-10.0, 900.0]
            })
        );
        let r32 = d.path().join("h.r32");
        let w = RawWriter::create(&r32, RawSidecar::new(RawFormat::R32, 2, 2, 0.0, 1.0)).unwrap();
        w.write_block(0, 0, 2, 2, &[3.0, -2.5, 120.0, 7.0]).unwrap();
        w.finish().unwrap();
        let f = probe_file(&r32).unwrap();
        assert_eq!(f.bits, Some(32));
        assert_eq!(f.float_range_m, Some([-2.5, 120.0]));
    }

    #[test]
    fn a_mesh_has_no_pixels_and_a_broken_file_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let obj = d.path().join("m.obj");
        std::fs::write(&obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let f = probe_file(&obj).unwrap();
        assert_eq!((f.kind, f.size_px, f.bits), (FileKind::Mesh, [0, 0], None));
        let bad = d.path().join("bad.png");
        std::fs::write(&bad, b"not a png").unwrap();
        assert!(probe_file(&bad).is_err());
        assert!(probe_file(&d.path().join("missing.png")).is_err());
        assert!(probe_file(d.path()).is_err(), "a folder is not a file");
    }

    #[test]
    fn the_extension_lists_cover_every_file_filter() {
        for ext in crate::import::FILE_FILTERS {
            assert!(
                IMAGE_EXTENSIONS.contains(ext) || MESH_EXTENSIONS.contains(ext),
                "{ext}"
            );
        }
        assert!(is_importable(Path::new("/a/B.GLB")));
        assert!(is_importable(Path::new("x.svg")));
        assert!(!is_importable(Path::new("x.ply")));
    }
}
