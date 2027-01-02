//! Fields of a build that wait on the disk.
//!
//! A large build makes results that a later tile reads again. When the memory has no room for all
//! of them, the oldest ones go to a file ([`SpillDir`]) and come back when they are read. The file
//! holds the exact bits of the samples. It is made for one build and goes with its last reader.

use crate::error::NodeError;
use crate::field::{Field, FieldKind, Unit};
use crate::region::Region;
use crate::tile::codec::{Codec, decode_payload, encode_payload, payload_checksum};
use rayon::prelude::*;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Rows of one packed part. A reader unpacks only the parts that it needs.
const PART_ROWS: u32 = 128;
/// Lossless and fast.
const CODEC: Codec = Codec::F32Lz4;

/// Where kept results go when the memory has no room for them, and how much stays in memory.
#[derive(Clone, Debug)]
pub struct SpillDir {
    pub dir: PathBuf,
    /// Bytes that stay in memory.
    pub keep: u64,
}

fn failed(what: &str, e: impl std::fmt::Display) -> NodeError {
    NodeError::Failed(format!("{what}: {e}"))
}

/// A file with packed fields. It is removed with its last field.
#[derive(Debug)]
struct SpillFile(PathBuf);

impl Drop for SpillFile {
    fn drop(&mut self) {
        // Nothing reads it any more. A file that stays goes with the scratch folder.
        let _ = std::fs::remove_file(&self.0);
    }
}

/// One packed part: its place in the file and its checksum.
#[derive(Clone, Copy, Debug)]
struct Part {
    at: u64,
    len: u32,
    sum: u32,
}

/// A field in a [`SpillFile`].
#[derive(Clone, Debug)]
pub(crate) struct SpilledField {
    file: Arc<SpillFile>,
    kind: FieldKind,
    unit: Unit,
    region: Region,
    channels: u8,
    parts: Arc<[Part]>,
}

/// Writes fields into one new file of a [`SpillDir`].
pub(crate) struct SpillWriter {
    file: Arc<SpillFile>,
    out: File,
    at: u64,
}

impl SpillWriter {
    pub(crate) fn new(to: &SpillDir) -> Result<Self, NodeError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = to.dir.join(format!("kept-{}-{n}.bin", std::process::id()));
        let made = std::fs::create_dir_all(&to.dir).and_then(|()| File::create(&path));
        let out = made.map_err(|e| failed("write a kept result", e))?;
        Ok(Self {
            file: Arc::new(SpillFile(path)),
            out,
            at: 0,
        })
    }

    pub(crate) fn write(&mut self, f: &Field) -> Result<SpilledField, NodeError> {
        let row = f.region.w as usize * f.channels as usize;
        let packed: Result<Vec<Vec<u8>>, _> = f
            .data()
            .par_chunks((row * PART_ROWS as usize).max(1))
            .map(|rows| encode_payload(CODEC, rows, [0.0, 1.0]))
            .collect();
        let packed = packed.map_err(|e| failed("pack a kept result", e))?;
        let mut parts = Vec::with_capacity(packed.len());
        for bytes in &packed {
            let written = self.out.write_all(bytes);
            written.map_err(|e| failed("write a kept result", e))?;
            parts.push(Part {
                at: self.at,
                len: bytes.len() as u32,
                sum: payload_checksum(bytes),
            });
            self.at += bytes.len() as u64;
        }
        Ok(SpilledField {
            file: self.file.clone(),
            kind: f.kind,
            unit: f.unit,
            region: f.region,
            channels: f.channels,
            parts: parts.into(),
        })
    }
}

impl SpilledField {
    pub(crate) fn region(&self) -> Region {
        self.region
    }

    /// The rows of the field that `need` touches, as a field of its own: at least the overlap,
    /// with whole parts above and below it.
    pub(crate) fn read(&self, need: &Region) -> Result<Field, NodeError> {
        let Some(part) = self.region.intersect(need) else {
            return Err(failed("read a kept result", "no overlap"));
        };
        let y = self.region.offset_of(&part).map_or(0, |o| o[1]);
        let (first, last) = (y / PART_ROWS, (y + part.h - 1) / PART_ROWS);
        let parts = (self.parts.get(first as usize..=last as usize))
            .ok_or_else(|| failed("read a kept result", "a part is missing"))?;
        let rows = ((last + 1) * PART_ROWS).min(self.region.h) - first * PART_ROWS;
        let [x0, y0] = self.region.world_px();
        let y0 = y0 + i64::from(first * PART_ROWS);
        let region = Region::on_grid(self.region.px, x0, y0, self.region.w, rows);
        let packed = self.load(parts)?;
        let mut out = Field::with_channels(self.kind, region, self.channels).with_unit(self.unit);
        let row = self.region.w as usize * self.channels as usize;
        out.data_mut()
            .par_chunks_mut((row * PART_ROWS as usize).max(1))
            .zip(packed.par_iter().zip(parts))
            .try_for_each(|(rows, (bytes, part))| {
                if payload_checksum(bytes) != part.sum {
                    return Err(failed("read a kept result", "the file is damaged"));
                }
                decode_payload(CODEC, bytes, [0.0, 1.0], rows)
                    .map_err(|e| failed("unpack a kept result", e))
            })?;
        Ok(out)
    }

    fn load(&self, parts: &[Part]) -> Result<Vec<Vec<u8>>, NodeError> {
        let read = || -> std::io::Result<Vec<Vec<u8>>> {
            let mut f = File::open(&self.file.0)?;
            f.seek(SeekFrom::Start(parts.first().map_or(0, |p| p.at)))?;
            let bytes = |p: &Part| {
                let mut b = vec![0u8; p.len as usize];
                f.read_exact(&mut b).map(|()| b)
            };
            parts.iter().map(bytes).collect()
        };
        read().map_err(|e| failed("read a kept result", e))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_field_comes_back_bit_by_bit_and_its_file_goes() {
        let tmp = tempfile::tempdir().unwrap();
        let to = SpillDir {
            dir: tmp.path().join("kept"),
            keep: 0,
        };
        let r = Region::on_grid(2.0, -7, 5, 33, 300);
        let odd = [0.0f32, -0.0, f32::NAN, f32::MIN_POSITIVE / 2.0, 1.5e30];
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| {
            odd[((x * 3 + y) % 7).min(4) as usize] + (x * y) as f32
        });
        let g = Field::from_fn(FieldKind::Color, r, |x, y, c| {
            (x + y * 31) as f32 + f32::from(c)
        });
        let mut w = SpillWriter::new(&to).unwrap();
        let (a, b) = (w.write(&f).unwrap(), w.write(&g).unwrap());
        drop(w);
        assert!(a.read(&r).unwrap().bits_eq(&f));
        assert!(b.read(&r).unwrap().bits_eq(&g));
        // only the parts that hold the wanted rows
        let need = Region::on_grid(2.0, 0, 5 + 130, 4, 20);
        let got = b.read(&need).unwrap();
        assert_eq!((got.region.h, got.region.w), (PART_ROWS, 33));
        assert!(got.crop(&need).unwrap().bits_eq(&g.crop(&need).unwrap()));
        assert_eq!(std::fs::read_dir(&to.dir).unwrap().count(), 1);
        drop(a);
        // a damaged file gives an error, never other numbers
        let path = b.file.0.clone();
        let mut bytes = std::fs::read(&path).unwrap();
        let at = bytes.len() - 9;
        bytes[at] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert!(b.read(&r).is_err());
        drop(b);
        assert_eq!(std::fs::read_dir(&to.dir).unwrap().count(), 0);
    }
}
