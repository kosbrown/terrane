//! Raw r16 / r32 height files with a JSON sidecar (plan 5: "RAW r16 / r32 + JSON sidecar; any
//! size; written at offsets in any tile order").
//!
//! Owner: E5.
//!
//! Layout: little-endian, rows north first, no header. r16 holds `round(65535 * (v - min) /
//! (max - min))`; r32 holds the f32 values. The sidecar `<file>.json` (for example
//! `height.r16.json`) records format, size, byte and row order, the value range and the world
//! placement. [`RawWriter`] preallocates the file and writes blocks with positional writes
//! (`pwrite`), so tiles may arrive in any order and from any thread.

use crate::field::Field;
use crate::io::common::{
    FileFormat, IoError, IoResult, Norm, check_len, quantize_u16, write_file_atomic,
};
use crate::io::image_in::{RasterImage, SampleType};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

/// The sample format of a raw file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RawFormat {
    R16,
    R32,
}

impl RawFormat {
    /// Bytes per sample.
    pub fn bytes(self) -> u64 {
        match self {
            Self::R16 => 2,
            Self::R32 => 4,
        }
    }

    /// The file name extension.
    pub fn extension(self) -> &'static str {
        match self {
            Self::R16 => "r16",
            Self::R32 => "r32",
        }
    }

    /// The format of a path by its extension (`.r16`/`.raw` or `.r32`).
    pub fn from_path(p: &Path) -> Option<Self> {
        match FileFormat::from_path(p)? {
            FileFormat::R16 => Some(Self::R16),
            FileFormat::R32 => Some(Self::R32),
            _ => None,
        }
    }
}

/// The JSON sidecar of a raw file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RawSidecar {
    pub format: RawFormat,
    pub width: u32,
    pub height: u32,
    /// Always `"little"`.
    pub byte_order: String,
    /// Always `"north_first"`.
    pub row_order: String,
    /// Value of sample 0 (r16) ; informative for r32.
    pub min: f32,
    /// Value of sample 65535 (r16); informative for r32.
    pub max: f32,
    /// Metres per pixel, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub px_m: Option<f64>,
    /// World pixel index of the south-west pixel, when known (see [`crate::region::Region::world_px`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_px: Option<[i64; 2]>,
}

impl RawSidecar {
    /// A sidecar with the fixed byte and row order and no placement.
    pub fn new(format: RawFormat, width: u32, height: u32, min: f32, max: f32) -> Self {
        Self {
            format,
            width,
            height,
            byte_order: "little".into(),
            row_order: "north_first".into(),
            min,
            max,
            px_m: None,
            origin_px: None,
        }
    }

    /// The value range as a [`Norm`].
    pub fn norm(&self) -> Norm {
        Norm::new(self.min, self.max)
    }

    /// The file size this sidecar describes.
    pub fn file_bytes(&self) -> u64 {
        (self.width as u64 * self.height as u64).saturating_mul(self.format.bytes())
    }

    fn check(&self) -> IoResult<()> {
        if self.width == 0 || self.height == 0 {
            return Err(IoError::format("raw sidecar", "empty size"));
        }
        if self.byte_order != "little" {
            return Err(IoError::unsupported(
                "raw",
                format!("byte order {}", self.byte_order),
            ));
        }
        if self.row_order != "north_first" {
            return Err(IoError::unsupported(
                "raw",
                format!("row order {}", self.row_order),
            ));
        }
        Ok(())
    }
}

/// The sidecar path of a raw file: the file name with `.json` appended.
pub fn sidecar_path(raw: &Path) -> PathBuf {
    let mut name = raw
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".json");
    raw.with_file_name(name)
}

/// Writes a raw file block by block at file offsets. `&self` methods: blocks may be written from
/// several threads and in any order.
#[derive(Debug)]
pub struct RawWriter {
    file: File,
    path: PathBuf,
    side: RawSidecar,
}

impl RawWriter {
    /// Creates (or truncates) the file at its full size and writes the sidecar.
    pub fn create(path: &Path, side: RawSidecar) -> IoResult<Self> {
        side.check()?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .map_err(|e| IoError::os(path, &e))?;
        file.set_len(side.file_bytes())
            .map_err(|e| IoError::os(path, &e))?;
        let json = serde_json::to_vec_pretty(&side).map_err(|e| IoError::Invalid(e.to_string()))?;
        write_file_atomic(&sidecar_path(path), &json)?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
            side,
        })
    }

    /// The sidecar.
    pub fn sidecar(&self) -> &RawSidecar {
        &self.side
    }

    /// Writes a block of `bw x bh` values (north first) whose north-west pixel is column `x0`,
    /// file row `y0` (0 = north). r16 values go through the sidecar's range.
    pub fn write_block(&self, x0: u32, y0: u32, bw: u32, bh: u32, data: &[f32]) -> IoResult<()> {
        check_len("raw block", data.len(), bw, bh, 1)?;
        if x0 as u64 + bw as u64 > self.side.width as u64
            || y0 as u64 + bh as u64 > self.side.height as u64
        {
            return Err(IoError::Invalid(format!(
                "raw block {bw} x {bh} at ({x0}, {y0}) is outside {} x {}",
                self.side.width, self.side.height
            )));
        }
        let b = self.side.format.bytes() as usize;
        let norm = self.side.norm();
        let mut buf = Vec::with_capacity(bw as usize * b);
        for (r, row) in data.chunks_exact(bw.max(1) as usize).enumerate() {
            buf.clear();
            match self.side.format {
                RawFormat::R16 => {
                    for &v in row {
                        buf.extend_from_slice(&quantize_u16(norm.to_unit(v)).to_le_bytes());
                    }
                }
                RawFormat::R32 => {
                    for &v in row {
                        buf.extend_from_slice(&v.to_le_bytes());
                    }
                }
            }
            let off = ((y0 as u64 + r as u64) * self.side.width as u64 + x0 as u64) * b as u64;
            self.file
                .write_all_at(&buf, off)
                .map_err(|e| IoError::os(&self.path, &e))?;
        }
        Ok(())
    }

    /// Writes channel 0 of a field tile at its world place: the sidecar's `origin_px` is the
    /// world pixel of the file's south-west pixel.
    pub fn write_field(&self, f: &Field) -> IoResult<()> {
        let origin = self
            .side
            .origin_px
            .ok_or_else(|| IoError::Invalid("raw sidecar has no origin_px".into()))?;
        let [fx, fy] = f.region.world_px();
        let col = fx - origin[0];
        let south = fy - origin[1];
        let top = self.side.height as i64 - (south + f.h() as i64);
        if col < 0 || south < 0 || top < 0 {
            return Err(IoError::Invalid(
                "field tile lies outside the raw file".into(),
            ));
        }
        let vals = crate::io::image_out::f32_from_field(f, 0)?;
        self.write_block(col as u32, top as u32, f.w(), f.h(), &vals)
    }

    /// Flushes the data to the disk.
    pub fn finish(self) -> IoResult<()> {
        self.file
            .sync_all()
            .map_err(|e| IoError::os(&self.path, &e))
    }
}

/// Writes a whole field (channel 0) as a raw file with its sidecar. `norm` is the r16 range
/// (ignored by r32 except as information).
pub fn write_raw_field(
    path: &Path,
    f: &Field,
    format: RawFormat,
    norm: Norm,
) -> IoResult<RawSidecar> {
    let mut side = RawSidecar::new(format, f.w(), f.h(), norm.lo, norm.hi);
    side.px_m = Some(f.region.px);
    side.origin_px = Some(f.region.world_px());
    let w = RawWriter::create(path, side)?;
    w.write_field(f)?;
    let side = w.sidecar().clone();
    w.finish()?;
    Ok(side)
}

/// A raw file read back.
#[derive(Clone, Debug, PartialEq)]
pub struct RawRead {
    /// The samples (r16 scaled to 0..1, r32 as stored), rows north first.
    pub image: RasterImage,
    /// The sidecar, or one inferred from the size when the file had none.
    pub sidecar: RawSidecar,
    /// False when the sidecar was inferred.
    pub had_sidecar: bool,
}

impl RawRead {
    /// The values in the sidecar's units: r16 mapped back through `min..max`, r32 as stored.
    pub fn values(&self) -> Vec<f32> {
        match self.sidecar.format {
            RawFormat::R16 => {
                let n = self.sidecar.norm();
                self.image.data.iter().map(|&u| n.from_unit(u)).collect()
            }
            RawFormat::R32 => self.image.data.clone(),
        }
    }
}

/// Decodes raw bytes of a known format and size.
pub fn decode_raw(
    bytes: &[u8],
    format: RawFormat,
    width: u32,
    height: u32,
) -> IoResult<RasterImage> {
    // u32 x u32 fits in u64; the sample size can overflow it (saturates: never a valid length).
    let want = (width as u64 * height as u64).saturating_mul(format.bytes());
    if bytes.len() as u64 != want {
        return Err(IoError::format(
            "raw",
            format!(
                "{} bytes, {width} x {height} {} needs {want}",
                bytes.len(),
                format.extension()
            ),
        ));
    }
    let (sample, data) = match format {
        RawFormat::R16 => (
            SampleType::U16,
            bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]) as f32 / 65535.0)
                .collect(),
        ),
        RawFormat::R32 => (
            SampleType::F32,
            bytes
                .chunks_exact(4)
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
        ),
    };
    RasterImage::new(width, height, 1, sample, false, data)
}

/// Reads a raw file with its sidecar. Without a sidecar the file must be square; the format comes
/// from the extension, the range is 0..1.
pub fn read_raw(path: &Path) -> IoResult<RawRead> {
    let sp = sidecar_path(path);
    let (sidecar, had) = if sp.exists() {
        let text = crate::io::common::read_file(&sp)?;
        let s: RawSidecar =
            serde_json::from_slice(&text).map_err(|e| IoError::format("raw sidecar", e))?;
        s.check()?;
        (s, true)
    } else {
        let format = RawFormat::from_path(path)
            .ok_or_else(|| IoError::UnknownFormat(path.display().to_string()))?;
        let len = std::fs::metadata(path)
            .map_err(|e| IoError::os(path, &e))?
            .len();
        let n = len / format.bytes();
        let side = (n as f64).sqrt().round() as u64;
        if side == 0 || side * side * format.bytes() != len || side > u32::MAX as u64 {
            return Err(IoError::format(
                "raw",
                format!(
                    "{len} bytes is not a square {} image and there is no sidecar",
                    format.extension()
                ),
            ));
        }
        (
            RawSidecar::new(format, side as u32, side as u32, 0.0, 1.0),
            false,
        )
    };
    crate::io::common::check_size(
        "raw image",
        sidecar.width,
        sidecar.height,
        crate::io::common::MAX_IMPORT_PX,
    )?;
    let bytes = crate::io::common::read_file(path)?;
    let image = decode_raw(&bytes, sidecar.format, sidecar.width, sidecar.height)?;
    Ok(RawRead {
        image,
        sidecar,
        had_sidecar: had,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::FieldKind;
    use crate::region::Region;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(16))]

        #[test]
        fn raw_round_trip_tiles_in_any_order(w in 1u32..40, h in 1u32..40, tile in 1u32..16, seed in any::<u64>(), r16 in any::<bool>()) {
            let dir = tempfile::tempdir().unwrap();
            let fmt = if r16 { RawFormat::R16 } else { RawFormat::R32 };
            let path = dir.path().join(format!("h.{}", fmt.extension()));
            let region = Region::on_grid(4.0, -7, 11, w, h);
            let whole = Field::from_fn(FieldKind::Height, region, |x, y, _| {
                crate::ops::hash::to_unit(crate::ops::hash::hash(seed, 9, x as i64, y as i64, 0)) * 3000.0 - 200.0
            });
            let norm = Norm::new(-200.0, 2800.0);
            let mut side = RawSidecar::new(fmt, w, h, norm.lo, norm.hi);
            side.origin_px = Some(region.world_px());
            side.px_m = Some(4.0);
            let wr = RawWriter::create(&path, side.clone()).unwrap();
            // Tiles in a shuffled (hash) order.
            let mut tiles = Vec::new();
            for ty in (0..h).step_by(tile as usize) {
                for tx in (0..w).step_by(tile as usize) {
                    let sub = Region::on_grid(4.0, -7 + tx as i64, 11 + ty as i64, tile.min(w - tx), tile.min(h - ty));
                    tiles.push((crate::ops::hash::hash(seed, 10, tx as i64, ty as i64, 0), sub));
                }
            }
            tiles.sort_by_key(|t| t.0);
            for (_, sub) in tiles {
                wr.write_field(&whole.crop(&sub).unwrap()).unwrap();
            }
            wr.finish().unwrap();
            let back = read_raw(&path).unwrap();
            prop_assert!(back.had_sidecar);
            prop_assert_eq!(&back.sidecar, &side);
            let want = crate::io::image_out::f32_from_field(&whole, 0).unwrap();
            let got = back.values();
            match fmt {
                RawFormat::R32 => prop_assert!(got.iter().zip(&want).all(|(a, b)| a.to_bits() == b.to_bits())),
                RawFormat::R16 => {
                    let step = 3000.0 / 65535.0;
                    prop_assert!(got.iter().zip(&want).all(|(a, b)| (a - b).abs() <= step * 0.5 + 1e-3));
                    // Exact at the sample level.
                    let q: Vec<u16> = want.iter().map(|&v| quantize_u16(norm.to_unit(v))).collect();
                    let gq: Vec<u16> = back.image.data.iter().map(|&u| quantize_u16(u)).collect();
                    prop_assert_eq!(gq, q);
                }
            }
        }
    }

    #[test]
    fn raw_without_sidecar_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.r16");
        let vals: Vec<u8> = [0u16, 65535, 32768, 1]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        std::fs::write(&p, &vals).unwrap();
        let r = read_raw(&p).unwrap();
        assert!(!r.had_sidecar);
        assert_eq!((r.image.w, r.image.h), (2, 2));
        assert_eq!(r.values()[1], 1.0);
        std::fs::write(&p, [0u8; 6]).unwrap();
        assert!(read_raw(&p).is_err(), "3 samples is not square");
        let q = dir.path().join("a.bin");
        std::fs::write(&q, [0u8; 8]).unwrap();
        assert!(matches!(read_raw(&q), Err(IoError::UnknownFormat(_))));
        // Bad sidecar.
        let s = dir.path().join("b.r32");
        std::fs::write(&s, [0u8; 4]).unwrap();
        std::fs::write(sidecar_path(&s), b"{not json").unwrap();
        assert!(read_raw(&s).is_err());
        let mut bad = RawSidecar::new(RawFormat::R32, 1, 1, 0.0, 1.0);
        bad.byte_order = "big".into();
        std::fs::write(sidecar_path(&s), serde_json::to_vec(&bad).unwrap()).unwrap();
        assert!(matches!(read_raw(&s), Err(IoError::Unsupported { .. })));
        assert!(decode_raw(&[0; 3], RawFormat::R16, 1, 1).is_err());
        assert_eq!(
            sidecar_path(Path::new("/x/h.r16")),
            PathBuf::from("/x/h.r16.json")
        );
        assert_eq!(
            RawFormat::from_path(Path::new("a.raw")),
            Some(RawFormat::R16)
        );
        assert_eq!(RawFormat::from_path(Path::new("a.png")), None);
    }

    #[test]
    fn writer_rejects_blocks_outside() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("c.r32");
        let w = RawWriter::create(&p, RawSidecar::new(RawFormat::R32, 4, 4, 0.0, 1.0)).unwrap();
        assert!(w.write_block(3, 0, 2, 1, &[0.0, 0.0]).is_err());
        assert!(w.write_block(0, 0, 2, 1, &[0.0]).is_err());
        w.write_block(2, 3, 2, 1, &[5.0, 6.0]).unwrap();
        let f = Field::filled(FieldKind::Height, Region::on_grid(1.0, 0, 0, 1, 1), 1.0);
        assert!(w.write_field(&f).is_err(), "no origin");
        w.finish().unwrap();
        let r = read_raw(&p).unwrap();
        assert_eq!(&r.values()[14..], &[5.0, 6.0]);
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 64);
        assert!(RawWriter::create(&p, RawSidecar::new(RawFormat::R32, 0, 4, 0.0, 1.0)).is_err());
        // Whole-field helper and image reader dispatch.
        let f = Field::from_vec(
            FieldKind::Height,
            Region::on_grid(1.0, 3, 3, 2, 1),
            1,
            &[1.0, 2.0],
        )
        .unwrap();
        let q = dir.path().join("d.r32");
        let side = write_raw_field(&q, &f, RawFormat::R32, Norm::unit()).unwrap();
        assert_eq!(side.origin_px, Some([3, 3]));
        assert_eq!(
            crate::io::image_in::read_image(&q).unwrap().data,
            vec![1.0, 2.0]
        );
    }
}
