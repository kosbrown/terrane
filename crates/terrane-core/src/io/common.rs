//! Shared IO helpers (plan 5): the IO error type, format detection, limits, value
//! quantisation with ordered dither, row order between fields and files, and the export job that
//! encodes in the evaluation pool and writes on the IO threads.
//!
//! Owner: E5.
//!
//! Conventions used by every reader and writer of `io`:
//! - Images and raw files are stored **north first** (the first row in the file is the northern
//!   edge), as image viewers show them. A [`Field`] has row 0 in the south, so writers flip rows
//!   ([`rows_north_first`]) and readers return rows in file order ([`RasterImage`] in
//!   `image_in`), to be flipped by `to_field`.
//! - Codecs never start threads. Encoding and decoding run in the caller's thread, which is a job
//!   of the evaluation pool (`EvalPool::install`); file writes of exports go through the IO
//!   threads ([`export_job`]).
//! - No input is trusted: every reader returns [`IoError`] and never panics on bad bytes
//!   ([`guard`] turns a panic inside a third-party decoder into an error).

use crate::error::NodeError;
use crate::eval::threads::{EvalPool, IoThreads, IoTicket};
use crate::field::Field;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Largest image side the importers accept (plan 3, Import node: "Limit 32768 px").
pub const MAX_IMPORT_PX: u32 = 32_768;
/// Largest side of a single PNG, EXR or SVG raster written or rasterised (plan 5 table).
pub const MAX_PNG_PX: u32 = 16_384;
/// Largest side of a lossless WebP (format limit, plan 5 table).
pub const MAX_WEBP_PX: u32 = 16_383;
/// Largest side of a single TIFF (plan 5 table).
pub const MAX_TIFF_PX: u32 = 65_536;
/// Largest grid of a mesh export in vertices per side (plan 5 table).
pub const MAX_MESH_VERTS: u32 = 4096;

/// Errors of the IO layer. Converts into [`NodeError::Io`] at the node boundary.
#[derive(Debug, Error)]
pub enum IoError {
    /// The operating system refused a read or write.
    #[error("{path}: {msg}")]
    Os { path: String, msg: String },
    /// The bytes are not a valid file of the format (or the decoder gave up).
    #[error("bad {format} data: {msg}")]
    Format { format: &'static str, msg: String },
    /// A valid file that uses a feature this reader does not support.
    #[error("unsupported {format} file: {msg}")]
    Unsupported { format: &'static str, msg: String },
    /// The image or mesh is larger than the limit of the format or of Terrane.
    #[error("{what} is {got}, the limit is {limit}")]
    TooLarge { what: String, got: u64, limit: u64 },
    /// A wrong argument from the caller (sizes that do not match, empty data).
    #[error("{0}")]
    Invalid(String),
    /// The file type is not known.
    #[error("unknown file type: {0}")]
    UnknownFormat(String),
    /// An IO job was lost (the IO thread panicked).
    #[error("IO job failed: {0}")]
    Job(String),
}

impl IoError {
    /// An [`IoError::Os`] for `path`.
    pub fn os(path: &Path, e: &std::io::Error) -> Self {
        IoError::Os {
            path: path.display().to_string(),
            msg: e.to_string(),
        }
    }

    /// An [`IoError::Format`].
    pub fn format(format: &'static str, msg: impl ToString) -> Self {
        IoError::Format {
            format,
            msg: msg.to_string(),
        }
    }

    /// An [`IoError::Unsupported`].
    pub fn unsupported(format: &'static str, msg: impl ToString) -> Self {
        IoError::Unsupported {
            format,
            msg: msg.to_string(),
        }
    }
}

impl From<std::io::Error> for IoError {
    fn from(e: std::io::Error) -> Self {
        IoError::Os {
            path: String::new(),
            msg: e.to_string(),
        }
    }
}

impl From<IoError> for NodeError {
    fn from(e: IoError) -> Self {
        NodeError::Io(e.to_string())
    }
}

/// Result type of the IO layer.
pub type IoResult<T> = Result<T, IoError>;

/// Runs a third-party decoder or encoder and turns a panic inside it into an [`IoError::Format`].
/// Bad files must give an error, never a panic (plan 2.3: no panic across the node boundary).
pub fn guard<T>(format: &'static str, f: impl FnOnce() -> IoResult<T>) -> IoResult<T> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => {
            let msg = p
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| p.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "decoder panicked".to_string());
            Err(IoError::format(format, format!("decoder failed: {msg}")))
        }
    }
}

/// File formats the IO layer reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileFormat {
    Png,
    Tiff,
    Exr,
    Jpeg,
    WebP,
    Svg,
    R16,
    R32,
    Obj,
    Gltf,
    Glb,
    Stl,
    Ply,
    Csv,
    Json,
}

impl FileFormat {
    /// The format of a file name extension (case-insensitive).
    pub fn from_extension(ext: &str) -> Option<Self> {
        Some(match ext.to_ascii_lowercase().as_str() {
            "png" => Self::Png,
            "tif" | "tiff" => Self::Tiff,
            "exr" => Self::Exr,
            "jpg" | "jpeg" => Self::Jpeg,
            "webp" => Self::WebP,
            "svg" => Self::Svg,
            "r16" | "raw" => Self::R16,
            "r32" => Self::R32,
            "obj" => Self::Obj,
            "gltf" => Self::Gltf,
            "glb" => Self::Glb,
            "stl" => Self::Stl,
            "ply" => Self::Ply,
            "csv" => Self::Csv,
            "json" => Self::Json,
            _ => return None,
        })
    }

    /// The format of a path, by its extension.
    pub fn from_path(path: &Path) -> Option<Self> {
        path.extension()
            .and_then(|e| e.to_str())
            .and_then(Self::from_extension)
    }

    /// The format of a file from its first bytes, where the format has a signature.
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        let starts = |s: &[u8]| bytes.starts_with(s);
        if starts(b"\x89PNG\r\n\x1a\n") {
            Some(Self::Png)
        } else if starts(b"II*\0") || starts(b"MM\0*") || starts(b"II+\0") || starts(b"MM\0+") {
            Some(Self::Tiff)
        } else if starts(&[0x76, 0x2f, 0x31, 0x01]) {
            Some(Self::Exr)
        } else if starts(&[0xff, 0xd8, 0xff]) {
            Some(Self::Jpeg)
        } else if bytes.len() >= 12 && starts(b"RIFF") && &bytes[8..12] == b"WEBP" {
            Some(Self::WebP)
        } else if starts(b"glTF") {
            Some(Self::Glb)
        } else if starts(b"ply\n") || starts(b"ply\r\n") {
            Some(Self::Ply)
        } else {
            let head = &bytes[..bytes.len().min(512)];
            let text = String::from_utf8_lossy(head);
            if text.contains("<svg")
                || (text.trim_start().starts_with("<?xml") && text.contains("svg"))
            {
                Some(Self::Svg)
            } else {
                None
            }
        }
    }

    /// A short lower-case name for messages and manifests.
    pub fn name(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Tiff => "tiff",
            Self::Exr => "exr",
            Self::Jpeg => "jpeg",
            Self::WebP => "webp",
            Self::Svg => "svg",
            Self::R16 => "r16",
            Self::R32 => "r32",
            Self::Obj => "obj",
            Self::Gltf => "gltf",
            Self::Glb => "glb",
            Self::Stl => "stl",
            Self::Ply => "ply",
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }
}

/// Checks an image size against a limit per side and against zero.
pub fn check_size(what: &str, w: u32, h: u32, limit: u32) -> IoResult<()> {
    if w == 0 || h == 0 {
        return Err(IoError::Invalid(format!(
            "{what} has an empty size {w} x {h}"
        )));
    }
    let side = w.max(h);
    if side > limit {
        return Err(IoError::TooLarge {
            what: format!("{what} side"),
            got: side as u64,
            limit: limit as u64,
        });
    }
    Ok(())
}

/// Checks that `len` values hold `w * h * channels`.
pub fn check_len(what: &str, len: usize, w: u32, h: u32, channels: usize) -> IoResult<()> {
    let want = (w as u64) * (h as u64) * channels as u64;
    if len as u64 != want {
        return Err(IoError::Invalid(format!(
            "{what}: {len} values given, {w} x {h} x {channels} = {want} needed"
        )));
    }
    Ok(())
}

/// A linear map from a value range to 0..1 (height normalisation, plan 5: fixed world range by
/// default, or the measured range).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Norm {
    pub lo: f32,
    pub hi: f32,
}

impl Norm {
    /// The map from `lo..hi` to 0..1.
    pub fn new(lo: f32, hi: f32) -> Self {
        Self { lo, hi }
    }

    /// The identity on 0..1.
    pub fn unit() -> Self {
        Self { lo: 0.0, hi: 1.0 }
    }

    /// The measured range of channel `c` of a field (0..1 for an empty or non-finite field; a
    /// flat field gets `lo..lo + 1` so it maps to 0).
    pub fn measured(f: &Field, c: u8) -> Self {
        match f.min_max(c) {
            Some((lo, hi)) if lo.is_finite() && hi.is_finite() => {
                if hi > lo {
                    Self { lo, hi }
                } else {
                    Self { lo, hi: lo + 1.0 }
                }
            }
            _ => Self::unit(),
        }
    }

    /// `v` mapped to 0..1 and clamped; NaN maps to 0.
    pub fn to_unit(&self, v: f32) -> f32 {
        let span = self.hi - self.lo;
        if !(span.is_finite() && span > 0.0) {
            return 0.0;
        }
        let u = (v - self.lo) / span;
        if u.is_nan() { 0.0 } else { u.clamp(0.0, 1.0) }
    }

    /// The inverse map of `u` in 0..1 back to the value range.
    pub fn from_unit(&self, u: f32) -> f32 {
        self.lo + u * (self.hi - self.lo)
    }
}

/// `u` in 0..1 to 0..65535, rounded to nearest (NaN gives 0).
pub fn quantize_u16(u: f32) -> u16 {
    if u.is_nan() {
        return 0;
    }
    (u.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

/// `u` in 0..1 to 0..255, rounded to nearest (NaN gives 0).
pub fn quantize_u8(u: f32) -> u8 {
    if u.is_nan() {
        return 0;
    }
    (u.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

const BAYER8: [[u8; 8]; 8] = [
    [0, 32, 8, 40, 2, 34, 10, 42],
    [48, 16, 56, 24, 50, 18, 58, 26],
    [12, 44, 4, 36, 14, 46, 6, 38],
    [60, 28, 52, 20, 62, 30, 54, 22],
    [3, 35, 11, 43, 1, 33, 9, 41],
    [51, 19, 59, 27, 49, 17, 57, 25],
    [15, 47, 7, 39, 13, 45, 5, 37],
    [63, 31, 55, 23, 61, 29, 53, 21],
];

/// The ordered-dither threshold of the 8 x 8 Bayer matrix at pixel `(x, y)`, in `(0, 1)`.
/// Pass world pixel coordinates so tiles of one export get the same pattern as the whole.
pub fn bayer_threshold(x: i64, y: i64) -> f32 {
    let t = BAYER8[y.rem_euclid(8) as usize][x.rem_euclid(8) as usize];
    (t as f32 + 0.5) / 64.0
}

/// `u` in 0..1 to 0..255 with ordered dither at pixel `(x, y)`. The mean over an 8 x 8 block
/// equals `u * 255` within 1/64 of a level.
pub fn dither_u8(u: f32, x: i64, y: i64) -> u8 {
    if u.is_nan() {
        return 0;
    }
    let v = u.clamp(0.0, 1.0) * 255.0 + bayer_threshold(x, y);
    (v.floor()).min(255.0) as u8
}

/// The rows of a field from north to south (file order), each with all channels interleaved.
pub fn rows_north_first(f: &Field) -> impl Iterator<Item = &[f32]> {
    (0..f.h()).rev().map(move |y| f.row(y))
}

/// Encodes in the evaluation pool and writes the bytes on an IO thread (plan 2.9: pool jobs do
/// not block on IO; no codec starts its own threads). `encode` runs inside `pool.install` on the
/// calling thread's turn; the returned ticket gives the number of bytes written.
pub fn export_job(
    pool: &EvalPool,
    io: &IoThreads,
    path: PathBuf,
    encode: impl FnOnce() -> IoResult<Vec<u8>> + Send,
) -> IoResult<IoTicket<IoResult<u64>>> {
    let bytes = pool.install(encode)?;
    Ok(io.submit(move || write_file_atomic(&path, &bytes).map(|()| bytes.len() as u64)))
}

/// Waits for an export ticket and flattens the two error layers.
pub fn wait_export(t: IoTicket<IoResult<u64>>) -> IoResult<u64> {
    t.wait().map_err(|e| IoError::Job(e.to_string()))?
}

/// Writes `bytes` to `path` through a temporary file in the same directory and a rename, so a
/// reader never sees a half-written file.
pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> IoResult<()> {
    let tmp = tmp_path(path);
    let res = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(IoError::os(path, &e));
    }
    Ok(())
}

/// Creates `path` and runs `write` on a buffered writer to it, then flushes. On error the partial
/// file is removed.
pub fn write_file_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> IoResult<()>,
) -> IoResult<()> {
    let f = File::create(path).map_err(|e| IoError::os(path, &e))?;
    let mut w = BufWriter::with_capacity(1 << 16, f);
    let res = write(&mut w).and_then(|()| w.flush().map_err(|e| IoError::os(path, &e)));
    if res.is_err() {
        drop(w);
        let _ = std::fs::remove_file(path);
    }
    res
}

/// Reads a whole file, with the path in the error.
pub fn read_file(path: &Path) -> IoResult<Vec<u8>> {
    std::fs::read(path).map_err(|e| IoError::os(path, &e))
}

fn tmp_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    // Unique per process and call: two writers of the same path (two export jobs, two
    // processes) must not share a temporary file, or one could rename the other's half-written
    // bytes into place.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    name.push(format!(".part-{}-{seq}", std::process::id()));
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::region::Region;
    use proptest::prelude::*;

    #[test]
    fn formats_by_extension_and_signature() {
        assert_eq!(FileFormat::from_extension("PNG"), Some(FileFormat::Png));
        assert_eq!(FileFormat::from_extension("tif"), Some(FileFormat::Tiff));
        assert_eq!(FileFormat::from_extension("xyz"), None);
        assert_eq!(
            FileFormat::from_path(Path::new("/a/b.glb")),
            Some(FileFormat::Glb)
        );
        assert_eq!(FileFormat::from_path(Path::new("noext")), None);
        assert_eq!(
            FileFormat::sniff(b"\x89PNG\r\n\x1a\n...."),
            Some(FileFormat::Png)
        );
        assert_eq!(FileFormat::sniff(b"II*\0abcd"), Some(FileFormat::Tiff));
        assert_eq!(
            FileFormat::sniff(&[0x76, 0x2f, 0x31, 0x01, 2]),
            Some(FileFormat::Exr)
        );
        assert_eq!(
            FileFormat::sniff(&[0xff, 0xd8, 0xff, 0xe0]),
            Some(FileFormat::Jpeg)
        );
        assert_eq!(
            FileFormat::sniff(b"RIFF\0\0\0\0WEBPVP8L"),
            Some(FileFormat::WebP)
        );
        assert_eq!(
            FileFormat::sniff(b"<?xml version=\"1.0\"?><svg>"),
            Some(FileFormat::Svg)
        );
        assert_eq!(FileFormat::sniff(b"glTF\x02"), Some(FileFormat::Glb));
        assert_eq!(FileFormat::sniff(b"ply\nformat"), Some(FileFormat::Ply));
        assert_eq!(FileFormat::sniff(b"hello"), None);
        assert_eq!(FileFormat::sniff(b""), None);
        for f in [FileFormat::Png, FileFormat::R32, FileFormat::Json] {
            assert_eq!(FileFormat::from_extension(f.name()), Some(f));
        }
    }

    #[test]
    fn size_and_len_checks() {
        assert!(check_size("img", 10, 10, 16).is_ok());
        assert!(matches!(
            check_size("img", 0, 10, 16),
            Err(IoError::Invalid(_))
        ));
        assert!(matches!(
            check_size("img", 17, 1, 16),
            Err(IoError::TooLarge { .. })
        ));
        assert!(check_len("x", 12, 2, 2, 3).is_ok());
        assert!(check_len("x", 11, 2, 2, 3).is_err());
    }

    #[test]
    fn norm_maps_and_clamps() {
        let n = Norm::new(100.0, 300.0);
        assert_eq!(n.to_unit(100.0), 0.0);
        assert_eq!(n.to_unit(200.0), 0.5);
        assert_eq!(n.to_unit(500.0), 1.0);
        assert_eq!(n.to_unit(-5.0), 0.0);
        assert_eq!(n.to_unit(f32::NAN), 0.0);
        assert_eq!(n.from_unit(0.25), 150.0);
        assert_eq!(Norm::new(1.0, 1.0).to_unit(5.0), 0.0);
        assert_eq!(Norm::unit().to_unit(0.3), 0.3);
        let r = Region::on_grid(1.0, 0, 0, 2, 1);
        let f = Field::from_vec(FieldKind::Height, r, 1, &[3.0, 7.0]).unwrap();
        assert_eq!(Norm::measured(&f, 0), Norm::new(3.0, 7.0));
        let flat = Field::filled(FieldKind::Height, r, 2.0);
        assert_eq!(Norm::measured(&flat, 0), Norm::new(2.0, 3.0));
    }

    #[test]
    fn quantize_edges() {
        assert_eq!(quantize_u16(0.0), 0);
        assert_eq!(quantize_u16(1.0), 65535);
        assert_eq!(quantize_u16(2.0), 65535);
        assert_eq!(quantize_u16(f32::NAN), 0);
        assert_eq!(quantize_u16(0.5), 32768);
        assert_eq!(quantize_u8(1.0), 255);
        assert_eq!(quantize_u8(-1.0), 0);
        assert_eq!(quantize_u8(f32::NAN), 0);
        assert_eq!(dither_u8(f32::NAN, 0, 0), 0);
        assert_eq!(dither_u8(1.0, 7, 7), 255);
        assert_eq!(dither_u8(0.0, 3, 5), 0);
    }

    #[test]
    fn bayer_is_a_permutation_with_stable_tiling() {
        let mut seen = [false; 64];
        for y in 0..8 {
            for x in 0..8 {
                let t = bayer_threshold(x, y);
                assert!(t > 0.0 && t < 1.0);
                let k = (t * 64.0 - 0.5).round() as usize;
                assert!(!seen[k]);
                seen[k] = true;
                assert_eq!(t, bayer_threshold(x - 8, y + 16));
            }
        }
    }

    proptest! {
        #[test]
        fn dither_mean_matches_value(u in 0.0f32..1.0) {
            let mut sum = 0u32;
            for y in 0..8 {
                for x in 0..8 {
                    sum += dither_u8(u, x, y) as u32;
                }
            }
            let mean = sum as f32 / 64.0;
            prop_assert!((mean - u * 255.0).abs() <= 1.0 / 64.0 + 1e-3, "mean {mean} for {u}");
        }

        #[test]
        fn quantize_u16_round_trip(v in any::<u16>()) {
            prop_assert_eq!(quantize_u16(v as f32 / 65535.0), v);
        }
    }

    #[test]
    fn rows_are_flipped() {
        let r = Region::on_grid(1.0, 0, 0, 2, 3);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| (y * 10 + x) as f32);
        let rows: Vec<Vec<f32>> = rows_north_first(&f).map(|r| r.to_vec()).collect();
        assert_eq!(
            rows,
            vec![vec![20.0, 21.0], vec![10.0, 11.0], vec![0.0, 1.0]]
        );
    }

    #[test]
    fn guard_turns_panics_into_errors() {
        let r: IoResult<u8> = guard("png", || panic!("boom"));
        let e = r.unwrap_err();
        assert!(e.to_string().contains("boom"), "{e}");
        assert_eq!(guard("png", || Ok(3)).unwrap(), 3);
        let ne: NodeError = IoError::Invalid("x".into()).into();
        assert_eq!(ne, NodeError::Io("x".into()));
    }

    #[test]
    #[allow(clippy::disallowed_methods)] // the test needs plain threads that race on one file
    fn atomic_and_buffered_writes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.bin");
        write_file_atomic(&p, b"hello").unwrap();
        assert_eq!(read_file(&p).unwrap(), b"hello");
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(
            names,
            vec![std::ffi::OsString::from("a.bin")],
            "no temporary file left"
        );
        // Many writers of one path at once: the file is always one writer's whole content.
        let big: Vec<Vec<u8>> = (0..8u8).map(|i| vec![i; 1 << 18]).collect();
        std::thread::scope(|s| {
            for b in &big {
                let p = p.clone();
                s.spawn(move || {
                    for _ in 0..4 {
                        write_file_atomic(&p, b).unwrap();
                    }
                });
            }
        });
        let got = read_file(&p).unwrap();
        assert!(big.contains(&got), "a torn file from concurrent writers");
        let q = dir.path().join("b.bin");
        write_file_with(&q, |w| Ok(w.write_all(b"xy")?)).unwrap();
        assert_eq!(read_file(&q).unwrap(), b"xy");
        let bad = write_file_with(&q, |_| Err(IoError::Invalid("no".into())));
        assert!(bad.is_err());
        assert!(!q.exists(), "partial file removed");
        assert!(matches!(
            read_file(&dir.path().join("missing")),
            Err(IoError::Os { .. })
        ));
        assert!(write_file_atomic(&dir.path().join("no/dir/x"), b"a").is_err());
    }

    #[test]
    fn export_job_encodes_in_pool_and_writes_on_io_thread() {
        let pool = EvalPool::new("terrane-eval", 2, 0).unwrap();
        let io = IoThreads::start().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("e.bin");
        let t = export_job(&pool, &io, p.clone(), || {
            let name = std::thread::current().name().unwrap_or("").to_string();
            Ok(name.into_bytes())
        })
        .unwrap();
        assert_eq!(
            wait_export(t).unwrap() as usize,
            read_file(&p).unwrap().len()
        );
        let written = String::from_utf8(read_file(&p).unwrap()).unwrap();
        assert!(written.starts_with("terrane-eval"), "{written}");
        let err = export_job(&pool, &io, p, || Err(IoError::Invalid("x".into())));
        assert!(err.is_err());
    }
}
