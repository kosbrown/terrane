//! Tile file format and codecs (plan 2.5 "Tile store", decision 7). Owner: B1.
//!
//! A tile file (`.ttl`) is a 32-byte header followed by one payload:
//!
//! | Bytes | Field |
//! |---|---|
//! | 0..4 | magic `TRNT` |
//! | 4 | format version ([`FORMAT_VERSION`]) |
//! | 5 | codec id ([`Codec::id`]) |
//! | 6 | channels |
//! | 7 | flags (reserved, 0) |
//! | 8..12 | width in pixels, u32 LE |
//! | 12..16 | height in pixels, u32 LE |
//! | 16..20 | range low, f32 LE (quantized codecs; 0 otherwise) |
//! | 20..24 | range high, f32 LE |
//! | 24..28 | payload length in bytes, u32 LE |
//! | 28..32 | payload checksum: the first 4 bytes of its blake3 hash, u32 LE |
//!
//! Values are the field's interleaved f32 samples (row-major, row 0 south). Before compression
//! they are converted to the codec's sample type and **byte-shuffled** (all byte 0s, then all
//! byte 1s, ...), which makes smooth data compress much better.
//!
//! Codecs: `F32Zstd` and `F32Lz4` are lossless (every bit, NaN payloads included). `F16Lz4`
//! rounds to IEEE half floats. `U16Zstd` and `U8Zstd` quantize linearly onto a range: a fixed
//! range of the layer, or the tile's own finite min/max. Quantized codecs reject non-finite values.
//! [`lossy_roundtrip`] applies exactly what encode + decode do, so a RAM cache can hold the value a
//! disk read would give.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Bytes of the tile header.
pub const HEADER_BYTES: usize = 32;
/// Magic bytes at the start of every tile file.
pub const MAGIC: [u8; 4] = *b"TRNT";
/// Version of the tile file format.
pub const FORMAT_VERSION: u8 = 1;
/// zstd level of the zstd codecs (decision 7: "zstd 3").
pub const ZSTD_LEVEL: i32 = 3;
/// Largest payload a tile may hold (the header stores the length in a u32).
pub const MAX_PAYLOAD_BYTES: u64 = u32::MAX as u64;

/// The compression of one layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Codec {
    /// f32, byte-shuffled, zstd level 3. Lossless. Build layers.
    F32Zstd,
    /// u16 quantized onto a range, byte-shuffled, zstd level 3. Build layers.
    U16Zstd,
    /// u8 quantized onto a range, zstd level 3. Masks.
    U8Zstd,
    /// IEEE half float, byte-shuffled, lz4. Colour scratch.
    F16Lz4,
    /// f32, byte-shuffled, lz4. Lossless. Scratch.
    F32Lz4,
}

impl Codec {
    /// Every codec, in id order.
    pub const ALL: [Codec; 5] = [
        Codec::F32Zstd,
        Codec::U16Zstd,
        Codec::U8Zstd,
        Codec::F16Lz4,
        Codec::F32Lz4,
    ];

    /// Id stored in the tile header.
    pub const fn id(self) -> u8 {
        match self {
            Codec::F32Zstd => 1,
            Codec::U16Zstd => 2,
            Codec::U8Zstd => 3,
            Codec::F16Lz4 => 4,
            Codec::F32Lz4 => 5,
        }
    }

    /// The codec of a header id, `None` for an unknown id.
    pub fn from_id(id: u8) -> Option<Codec> {
        Codec::ALL.into_iter().find(|c| c.id() == id)
    }

    /// Bytes per sample before compression.
    pub const fn sample_bytes(self) -> usize {
        match self {
            Codec::F32Zstd | Codec::F32Lz4 => 4,
            Codec::U16Zstd | Codec::F16Lz4 => 2,
            Codec::U8Zstd => 1,
        }
    }

    /// True if decode gives back every bit that was encoded.
    pub const fn is_lossless(self) -> bool {
        matches!(self, Codec::F32Zstd | Codec::F32Lz4)
    }

    /// True for the codecs that quantize onto a range (U16, U8).
    pub const fn is_quantized(self) -> bool {
        matches!(self, Codec::U16Zstd | Codec::U8Zstd)
    }

    /// Largest quantized level (65535 or 255); 0 for the float codecs.
    pub const fn levels(self) -> u32 {
        match self {
            Codec::U16Zstd => u16::MAX as u32,
            Codec::U8Zstd => u8::MAX as u32,
            _ => 0,
        }
    }

    /// Short name (as in the manifest).
    pub const fn name(self) -> &'static str {
        match self {
            Codec::F32Zstd => "F32Zstd",
            Codec::U16Zstd => "U16Zstd",
            Codec::U8Zstd => "U8Zstd",
            Codec::F16Lz4 => "F16Lz4",
            Codec::F32Lz4 => "F32Lz4",
        }
    }
}

/// Errors of encoding and decoding.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum CodecError {
    /// A quantized codec got a NaN or infinite value.
    #[error("value {index} is not finite; quantized codecs need finite values")]
    NonFinite { index: usize },
    /// A quantization range that is not finite or has `lo > hi`.
    #[error("bad quantization range {lo}..{hi}")]
    BadRange { lo: f32, hi: f32 },
    /// The tile is larger than the format can hold.
    #[error("tile too large: {bytes} bytes")]
    TooLarge { bytes: u64 },
    /// A value count does not match the tile's size.
    #[error("length mismatch: expected {expected}, got {got}")]
    LengthMismatch { expected: u64, got: u64 },
    /// The bytes are not a valid tile (bad magic, version, codec, checksum or payload).
    #[error("corrupt tile: {0}")]
    Corrupt(String),
}

// ---------------------------------------------------------------------------------------------
// Byte shuffle

/// Byte-shuffle `src` made of elements of `k` bytes: output byte `b * n + i` is byte `b` of
/// element `i` (`n = len / k`). A tail shorter than `k` is copied unchanged. `k <= 1` copies.
pub fn shuffle_bytes(src: &[u8], k: usize) -> Vec<u8> {
    if k <= 1 {
        return src.to_vec();
    }
    let n = src.len() / k;
    let mut out = vec![0u8; src.len()];
    for (i, e) in src.chunks_exact(k).enumerate() {
        for (b, &v) in e.iter().enumerate() {
            out[b * n + i] = v;
        }
    }
    out[n * k..].copy_from_slice(&src[n * k..]);
    out
}

/// The inverse of [`shuffle_bytes`].
pub fn unshuffle_bytes(src: &[u8], k: usize) -> Vec<u8> {
    if k <= 1 {
        return src.to_vec();
    }
    let n = src.len() / k;
    let mut out = vec![0u8; src.len()];
    for (i, e) in out.chunks_exact_mut(k).enumerate() {
        for (b, v) in e.iter_mut().enumerate() {
            *v = src[b * n + i];
        }
    }
    out[n * k..].copy_from_slice(&src[n * k..]);
    out
}

/// f32 values as little-endian bytes, shuffled (equal to `shuffle_bytes(le_bytes, 4)`).
fn shuffle_f32(values: &[f32]) -> Vec<u8> {
    let n = values.len();
    let mut out = vec![0u8; n * 4];
    let (s0, rest) = out.split_at_mut(n);
    let (s1, rest) = rest.split_at_mut(n);
    let (s2, s3) = rest.split_at_mut(n);
    for (i, v) in values.iter().enumerate() {
        let b = v.to_le_bytes();
        s0[i] = b[0];
        s1[i] = b[1];
        s2[i] = b[2];
        s3[i] = b[3];
    }
    out
}

/// Inverse of [`shuffle_f32`] into `out` (`bytes.len() == 4 * out.len()`, checked by the caller).
fn unshuffle_f32(bytes: &[u8], out: &mut [f32]) {
    let n = out.len();
    let (s0, rest) = bytes.split_at(n);
    let (s1, rest) = rest.split_at(n);
    let (s2, s3) = rest.split_at(n);
    for (i, o) in out.iter_mut().enumerate() {
        *o = f32::from_le_bytes([s0[i], s1[i], s2[i], s3[i]]);
    }
}

fn shuffle_u16(words: impl ExactSizeIterator<Item = u16>) -> Vec<u8> {
    let n = words.len();
    let mut out = vec![0u8; n * 2];
    let (s0, s1) = out.split_at_mut(n);
    for (i, w) in words.enumerate() {
        let b = w.to_le_bytes();
        s0[i] = b[0];
        s1[i] = b[1];
    }
    out
}

fn unshuffle_u16(bytes: &[u8], n: usize) -> impl Iterator<Item = u16> + '_ {
    let (s0, s1) = bytes.split_at(n);
    s0.iter().zip(s1).map(|(&a, &b)| u16::from_le_bytes([a, b]))
}

// ---------------------------------------------------------------------------------------------
// Quantization

/// The range a tile is stored with. Float codecs: `[0, 0]`. Quantized codecs: `fixed` (validated)
/// or the finite min/max of `values` (`[0, 0]` when empty). Errors on a non-finite value for a
/// quantized codec, or on a bad fixed range.
pub fn tile_range(
    codec: Codec,
    values: &[f32],
    fixed: Option<[f32; 2]>,
) -> Result<[f32; 2], CodecError> {
    if !codec.is_quantized() {
        return Ok([0.0, 0.0]);
    }
    if let Some(index) = values.iter().position(|v| !v.is_finite()) {
        return Err(CodecError::NonFinite { index });
    }
    if let Some([lo, hi]) = fixed {
        check_range(lo, hi)?;
        return Ok([lo, hi]);
    }
    let Some(&first) = values.first() else {
        return Ok([0.0, 0.0]);
    };
    Ok(values
        .iter()
        .fold([first, first], |[lo, hi], &v| [lo.min(v), hi.max(v)]))
}

fn check_range(lo: f32, hi: f32) -> Result<(), CodecError> {
    if lo.is_finite() && hi.is_finite() && lo <= hi {
        Ok(())
    } else {
        Err(CodecError::BadRange { lo, hi })
    }
}

/// Level of `v` on `range` for a quantized codec (`round((v - lo) / (hi - lo) * levels)`, clamped;
/// 0 when `lo == hi`). Float codecs return 0.
pub fn quantize(codec: Codec, v: f32, range: [f32; 2]) -> u32 {
    let levels = codec.levels();
    let [lo, hi] = range;
    let span = hi as f64 - lo as f64;
    if levels == 0 || span <= 0.0 || !v.is_finite() {
        return 0;
    }
    let t = (v as f64 - lo as f64) / span * levels as f64;
    (t + 0.5).floor().clamp(0.0, levels as f64) as u32
}

/// Value of level `q` on `range` (`lo + (hi - lo) * q / levels`, computed in f64).
pub fn dequantize(codec: Codec, q: u32, range: [f32; 2]) -> f32 {
    let levels = codec.levels();
    let [lo, hi] = range;
    if levels == 0 {
        return 0.0;
    }
    let q = q.min(levels);
    if q == levels {
        return hi;
    }
    (lo as f64 + (hi as f64 - lo as f64) * q as f64 / levels as f64) as f32
}

/// Replaces `values` by what encode with `codec` on `range` and decode give back. Lossless codecs
/// leave them unchanged. `range` must come from [`tile_range`].
pub fn lossy_roundtrip(codec: Codec, values: &mut [f32], range: [f32; 2]) {
    match codec {
        Codec::F32Zstd | Codec::F32Lz4 => {}
        Codec::F16Lz4 => {
            for v in values {
                *v = half::f16::from_f32(*v).to_f32();
            }
        }
        Codec::U16Zstd | Codec::U8Zstd => {
            for v in values {
                *v = dequantize(codec, quantize(codec, *v, range), range);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Payload

/// Encode `values` with `codec` (`range` from [`tile_range`]). Returns the compressed payload.
pub fn encode_payload(
    codec: Codec,
    values: &[f32],
    range: [f32; 2],
) -> Result<Vec<u8>, CodecError> {
    let raw = values.len() as u64 * codec.sample_bytes() as u64;
    if raw > MAX_PAYLOAD_BYTES {
        return Err(CodecError::TooLarge { bytes: raw });
    }
    if codec.is_quantized() {
        check_range(range[0], range[1])?;
        if let Some(index) = values.iter().position(|v| !v.is_finite()) {
            return Err(CodecError::NonFinite { index });
        }
    }
    let payload = match codec {
        Codec::F32Zstd => zstd_compress(&shuffle_f32(values))?,
        Codec::F32Lz4 => lz4_flex::block::compress(&shuffle_f32(values)),
        Codec::F16Lz4 => {
            let words = values.iter().map(|&v| half::f16::from_f32(v).to_bits());
            lz4_flex::block::compress(&shuffle_u16(words))
        }
        Codec::U16Zstd => {
            let words = values.iter().map(|&v| quantize(codec, v, range) as u16);
            zstd_compress(&shuffle_u16(words))?
        }
        Codec::U8Zstd => {
            let bytes: Vec<u8> = values
                .iter()
                .map(|&v| quantize(codec, v, range) as u8)
                .collect();
            zstd_compress(&bytes)?
        }
    };
    if payload.len() as u64 > MAX_PAYLOAD_BYTES {
        return Err(CodecError::TooLarge {
            bytes: payload.len() as u64,
        });
    }
    Ok(payload)
}

fn zstd_compress(raw: &[u8]) -> Result<Vec<u8>, CodecError> {
    zstd::bulk::compress(raw, ZSTD_LEVEL).map_err(|e| CodecError::Corrupt(format!("zstd: {e}")))
}

/// Decode a payload made by [`encode_payload`] into `out` (whose length is the value count).
pub fn decode_payload(
    codec: Codec,
    payload: &[u8],
    range: [f32; 2],
    out: &mut [f32],
) -> Result<(), CodecError> {
    let n = out.len();
    let raw_len = n * codec.sample_bytes();
    let raw = match codec {
        Codec::F32Zstd | Codec::U16Zstd | Codec::U8Zstd => zstd::bulk::decompress(payload, raw_len)
            .map_err(|e| CodecError::Corrupt(format!("zstd: {e}")))?,
        Codec::F32Lz4 | Codec::F16Lz4 => lz4_flex::block::decompress(payload, raw_len)
            .map_err(|e| CodecError::Corrupt(format!("lz4: {e}")))?,
    };
    if raw.len() != raw_len {
        return Err(CodecError::Corrupt(format!(
            "payload decodes to {} bytes, expected {raw_len}",
            raw.len()
        )));
    }
    match codec {
        Codec::F32Zstd | Codec::F32Lz4 => unshuffle_f32(&raw, out),
        Codec::F16Lz4 => {
            for (o, w) in out.iter_mut().zip(unshuffle_u16(&raw, n)) {
                *o = half::f16::from_bits(w).to_f32();
            }
        }
        Codec::U16Zstd => {
            check_range(range[0], range[1]).map_err(|e| CodecError::Corrupt(e.to_string()))?;
            for (o, w) in out.iter_mut().zip(unshuffle_u16(&raw, n)) {
                *o = dequantize(codec, w as u32, range);
            }
        }
        Codec::U8Zstd => {
            check_range(range[0], range[1]).map_err(|e| CodecError::Corrupt(e.to_string()))?;
            for (o, &b) in out.iter_mut().zip(&raw) {
                *o = dequantize(codec, b as u32, range);
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Header and whole tiles

/// The 32-byte header of a tile file.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileHeader {
    pub codec: Codec,
    pub channels: u8,
    pub w: u32,
    pub h: u32,
    /// Quantization range (`[0, 0]` for float codecs).
    pub range: [f32; 2],
    pub payload_len: u32,
    pub checksum: u32,
}

impl TileHeader {
    /// Number of f32 values of the tile (`w * h * channels`).
    pub fn value_count(&self) -> u64 {
        self.w as u64 * self.h as u64 * self.channels as u64
    }

    /// The header as bytes.
    pub fn to_bytes(&self) -> [u8; HEADER_BYTES] {
        let mut b = [0u8; HEADER_BYTES];
        b[0..4].copy_from_slice(&MAGIC);
        b[4] = FORMAT_VERSION;
        b[5] = self.codec.id();
        b[6] = self.channels;
        b[7] = 0;
        b[8..12].copy_from_slice(&self.w.to_le_bytes());
        b[12..16].copy_from_slice(&self.h.to_le_bytes());
        b[16..20].copy_from_slice(&self.range[0].to_le_bytes());
        b[20..24].copy_from_slice(&self.range[1].to_le_bytes());
        b[24..28].copy_from_slice(&self.payload_len.to_le_bytes());
        b[28..32].copy_from_slice(&self.checksum.to_le_bytes());
        b
    }

    /// Parse the first [`HEADER_BYTES`] of `bytes`. Checks magic, version, codec and channels.
    pub fn parse(bytes: &[u8]) -> Result<TileHeader, CodecError> {
        let b: &[u8; HEADER_BYTES] = bytes
            .get(..HEADER_BYTES)
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| {
                CodecError::Corrupt(format!("file shorter than {HEADER_BYTES} bytes"))
            })?;
        if b[0..4] != MAGIC {
            return Err(CodecError::Corrupt("bad magic".into()));
        }
        if b[4] != FORMAT_VERSION {
            return Err(CodecError::Corrupt(format!(
                "unknown format version {}",
                b[4]
            )));
        }
        let codec = Codec::from_id(b[5])
            .ok_or_else(|| CodecError::Corrupt(format!("unknown codec id {}", b[5])))?;
        if b[6] == 0 {
            return Err(CodecError::Corrupt("zero channels".into()));
        }
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        let f32_at = |i: usize| f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        Ok(TileHeader {
            codec,
            channels: b[6],
            w: u32_at(8),
            h: u32_at(12),
            range: [f32_at(16), f32_at(20)],
            payload_len: u32_at(24),
            checksum: u32_at(28),
        })
    }
}

/// Checksum of a payload: the first 4 bytes of its blake3 hash, little endian.
pub fn payload_checksum(payload: &[u8]) -> u32 {
    let h = blake3::hash(payload);
    let b = h.as_bytes();
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Encode a whole tile file (header + payload) of `w x h` pixels with `channels` interleaved
/// values. `fixed_range` is the layer's quantization range, if any. Also returns the range used.
pub fn encode_tile(
    codec: Codec,
    channels: u8,
    w: u32,
    h: u32,
    values: &[f32],
    fixed_range: Option<[f32; 2]>,
) -> Result<(Vec<u8>, [f32; 2]), CodecError> {
    let expected = w as u64 * h as u64 * channels as u64;
    if values.len() as u64 != expected {
        return Err(CodecError::LengthMismatch {
            expected,
            got: values.len() as u64,
        });
    }
    if channels == 0 {
        return Err(CodecError::Corrupt("zero channels".into()));
    }
    let range = tile_range(codec, values, fixed_range)?;
    let payload = encode_payload(codec, values, range)?;
    let header = TileHeader {
        codec,
        channels,
        w,
        h,
        range,
        payload_len: payload.len() as u32,
        checksum: payload_checksum(&payload),
    };
    let mut out = Vec::with_capacity(HEADER_BYTES + payload.len());
    out.extend_from_slice(&header.to_bytes());
    out.extend_from_slice(&payload);
    Ok((out, range))
}

/// Decode a whole tile file into `out` (length `w * h * channels`). Checks the header, the payload
/// length and the checksum. Returns the header.
pub fn decode_tile_into(bytes: &[u8], out: &mut [f32]) -> Result<TileHeader, CodecError> {
    let h = TileHeader::parse(bytes)?;
    let payload = &bytes[HEADER_BYTES..];
    if payload.len() as u64 != h.payload_len as u64 {
        return Err(CodecError::Corrupt(format!(
            "payload is {} bytes, header says {}",
            payload.len(),
            h.payload_len
        )));
    }
    if payload_checksum(payload) != h.checksum {
        return Err(CodecError::Corrupt("checksum mismatch".into()));
    }
    if out.len() as u64 != h.value_count() {
        return Err(CodecError::LengthMismatch {
            expected: h.value_count(),
            got: out.len() as u64,
        });
    }
    decode_payload(h.codec, payload, h.range, out)?;
    Ok(h)
}

/// Decode a whole tile file into a new vector. The header's size is trusted only up to
/// `max_values` values (a guard against corrupt sizes).
pub fn decode_tile(bytes: &[u8], max_values: u64) -> Result<(TileHeader, Vec<f32>), CodecError> {
    let h = TileHeader::parse(bytes)?;
    if h.value_count() > max_values {
        return Err(CodecError::Corrupt(format!(
            "tile of {} values exceeds the limit {max_values}",
            h.value_count()
        )));
    }
    let mut out = vec![0.0f32; h.value_count() as usize];
    decode_tile_into(bytes, &mut out)?;
    Ok((h, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn smooth(n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let x = (i % 97) as f32 * 0.37;
                let y = (i / 97) as f32 * 0.11;
                100.0 + x * 3.5 - y * 1.25 + (i % 7) as f32 * 0.001
            })
            .collect()
    }

    #[test]
    fn codec_ids_round_trip_and_properties() {
        for c in Codec::ALL {
            assert_eq!(Codec::from_id(c.id()), Some(c));
            assert!(!c.name().is_empty());
            assert_eq!(c.is_quantized(), c.levels() > 0);
            assert!(!(c.is_lossless() && c.is_quantized()));
        }
        assert_eq!(Codec::from_id(0), None);
        assert_eq!(Codec::from_id(99), None);
        assert_eq!(Codec::F32Lz4.sample_bytes(), 4);
        assert_eq!(Codec::F16Lz4.sample_bytes(), 2);
        assert_eq!(Codec::U8Zstd.sample_bytes(), 1);
        assert_eq!(Codec::U16Zstd.levels(), 65535);
        assert_eq!(Codec::U8Zstd.levels(), 255);
    }

    #[test]
    fn shuffle_layout_and_inverse() {
        let src = [1u8, 2, 3, 4, 5, 6, 7, 8, 9];
        let s = shuffle_bytes(&src, 4);
        // Two elements [1,2,3,4] [5,6,7,8] and a tail [9].
        assert_eq!(s, vec![1, 5, 2, 6, 3, 7, 4, 8, 9]);
        assert_eq!(unshuffle_bytes(&s, 4), src.to_vec());
        assert_eq!(shuffle_bytes(&src, 1), src.to_vec());
        assert_eq!(unshuffle_bytes(&src, 0), src.to_vec());
        let v = [1.5f32, -2.0, f32::NAN];
        let le: Vec<u8> = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        assert_eq!(shuffle_f32(&v), shuffle_bytes(&le, 4));
    }

    #[test]
    fn quantize_and_dequantize_ends_and_middle() {
        let r = [-10.0f32, 30.0];
        for c in [Codec::U16Zstd, Codec::U8Zstd] {
            assert_eq!(quantize(c, -10.0, r), 0);
            assert_eq!(quantize(c, 30.0, r), c.levels());
            assert_eq!(quantize(c, -100.0, r), 0);
            assert_eq!(quantize(c, 100.0, r), c.levels());
            assert_eq!(dequantize(c, 0, r), -10.0);
            assert_eq!(dequantize(c, c.levels(), r), 30.0);
            assert_eq!(dequantize(c, c.levels() + 5, r), 30.0);
            // Error at most half a step.
            let step = 40.0 / c.levels() as f32;
            for i in 0..1000 {
                let v = -10.0 + 40.0 * i as f32 / 999.0;
                let back = dequantize(c, quantize(c, v, r), r);
                assert!((back - v).abs() <= step * 0.5 + 1e-4, "{c:?} {v} {back}");
            }
        }
        // Degenerate range and float codecs.
        assert_eq!(quantize(Codec::U16Zstd, 5.0, [5.0, 5.0]), 0);
        assert_eq!(dequantize(Codec::U16Zstd, 0, [5.0, 5.0]), 5.0);
        assert_eq!(quantize(Codec::F32Lz4, 5.0, r), 0);
        assert_eq!(dequantize(Codec::F32Lz4, 7, r), 0.0);
    }

    #[test]
    fn tile_range_rules() {
        let v = [3.0f32, -1.0, 7.5];
        assert_eq!(tile_range(Codec::F32Zstd, &v, None), Ok([0.0, 0.0]));
        assert_eq!(tile_range(Codec::U16Zstd, &v, None), Ok([-1.0, 7.5]));
        assert_eq!(
            tile_range(Codec::U8Zstd, &v, Some([0.0, 1.0])),
            Ok([0.0, 1.0])
        );
        assert_eq!(tile_range(Codec::U8Zstd, &[], None), Ok([0.0, 0.0]));
        assert!(matches!(
            tile_range(Codec::U8Zstd, &v, Some([2.0, 1.0])),
            Err(CodecError::BadRange { .. })
        ));
        assert_eq!(
            tile_range(Codec::U16Zstd, &[1.0, f32::NAN], None),
            Err(CodecError::NonFinite { index: 1 })
        );
        // Float codecs accept non-finite values.
        assert!(tile_range(Codec::F16Lz4, &[f32::INFINITY], None).is_ok());
    }

    #[test]
    fn lossless_codecs_keep_every_bit() {
        let mut v = smooth(4099);
        v[3] = f32::NAN;
        v[4] = f32::from_bits(0x7fc0_1234); // NaN with payload
        v[5] = f32::NEG_INFINITY;
        v[6] = -0.0;
        v[7] = f32::from_bits(1); // subnormal
        for c in [Codec::F32Zstd, Codec::F32Lz4] {
            let p = encode_payload(c, &v, [0.0, 0.0]).unwrap();
            let mut out = vec![0.0; v.len()];
            decode_payload(c, &p, [0.0, 0.0], &mut out).unwrap();
            assert!(
                v.iter().zip(&out).all(|(a, b)| a.to_bits() == b.to_bits()),
                "{c:?}"
            );
        }
    }

    #[test]
    fn lossy_codecs_equal_lossy_roundtrip() {
        let v = smooth(5000);
        for c in [Codec::F16Lz4, Codec::U16Zstd, Codec::U8Zstd] {
            let range = tile_range(c, &v, None).unwrap();
            let p = encode_payload(c, &v, range).unwrap();
            let mut out = vec![0.0; v.len()];
            decode_payload(c, &p, range, &mut out).unwrap();
            let mut expect = v.clone();
            lossy_roundtrip(c, &mut expect, range);
            assert!(
                expect
                    .iter()
                    .zip(&out)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{c:?}"
            );
        }
        let mut same = v.clone();
        lossy_roundtrip(Codec::F32Lz4, &mut same, [0.0, 0.0]);
        assert_eq!(same, v);
    }

    #[test]
    fn quantized_encode_rejects_non_finite_and_bad_range() {
        assert_eq!(
            encode_payload(Codec::U8Zstd, &[f32::NAN], [0.0, 1.0]),
            Err(CodecError::NonFinite { index: 0 })
        );
        assert!(matches!(
            encode_payload(Codec::U16Zstd, &[0.5], [1.0, 0.0]),
            Err(CodecError::BadRange { .. })
        ));
    }

    #[test]
    fn decode_payload_rejects_garbage_and_wrong_length() {
        let v = smooth(100);
        for c in Codec::ALL {
            let range = tile_range(c, &v, None).unwrap();
            let p = encode_payload(c, &v, range).unwrap();
            let mut short = vec![0.0; 50];
            assert!(decode_payload(c, &p, range, &mut short).is_err(), "{c:?}");
            let mut out = vec![0.0; 100];
            assert!(
                decode_payload(c, &[0xff; 7], range, &mut out).is_err(),
                "{c:?}"
            );
        }
    }

    #[test]
    fn header_round_trip_and_checks() {
        let h = TileHeader {
            codec: Codec::U16Zstd,
            channels: 4,
            w: 2048,
            h: 1000,
            range: [-3.5, 8000.25],
            payload_len: 12345,
            checksum: 0xdead_beef,
        };
        let b = h.to_bytes();
        assert_eq!(b.len(), HEADER_BYTES);
        assert_eq!(&b[0..4], b"TRNT");
        assert_eq!(TileHeader::parse(&b), Ok(h));
        assert_eq!(h.value_count(), 2048 * 1000 * 4);
        let mut bad = b;
        bad[0] = b'X';
        assert!(TileHeader::parse(&bad).is_err());
        let mut bad = b;
        bad[4] = 9;
        assert!(TileHeader::parse(&bad).is_err());
        let mut bad = b;
        bad[5] = 77;
        assert!(TileHeader::parse(&bad).is_err());
        let mut bad = b;
        bad[6] = 0;
        assert!(TileHeader::parse(&bad).is_err());
        assert!(TileHeader::parse(&b[..31]).is_err());
    }

    #[test]
    fn checksum_is_stable_and_sensitive() {
        assert_eq!(payload_checksum(b"abc"), payload_checksum(b"abc"));
        assert_ne!(payload_checksum(b"abc"), payload_checksum(b"abd"));
        let b = blake3::hash(b"");
        let e = b.as_bytes();
        assert_eq!(
            payload_checksum(b""),
            u32::from_le_bytes([e[0], e[1], e[2], e[3]])
        );
    }

    #[test]
    fn whole_tile_round_trip_and_corruption() {
        let v = smooth(16 * 8 * 2);
        for c in Codec::ALL {
            let (bytes, range) = encode_tile(c, 2, 16, 8, &v, None).unwrap();
            let (h, out) = decode_tile(&bytes, 1 << 20).unwrap();
            assert_eq!(
                (h.codec, h.channels, h.w, h.h, h.range),
                (c, 2, 16, 8, range)
            );
            let mut expect = v.clone();
            lossy_roundtrip(c, &mut expect, range);
            assert!(
                expect
                    .iter()
                    .zip(&out)
                    .all(|(a, b)| a.to_bits() == b.to_bits())
            );
            // A flipped payload byte fails the checksum.
            let mut bad = bytes.clone();
            let last = bad.len() - 1;
            bad[last] ^= 0x40;
            assert!(matches!(
                decode_tile(&bad, 1 << 20),
                Err(CodecError::Corrupt(_))
            ));
            // Truncated.
            assert!(decode_tile(&bytes[..bytes.len() - 1], 1 << 20).is_err());
            // Size guard.
            assert!(decode_tile(&bytes, 10).is_err());
            // Wrong output length.
            let mut small = vec![0.0; 3];
            assert!(decode_tile_into(&bytes, &mut small).is_err());
        }
        assert!(matches!(
            encode_tile(Codec::F32Lz4, 1, 4, 4, &[0.0; 15], None),
            Err(CodecError::LengthMismatch {
                expected: 16,
                got: 15
            })
        ));
        assert!(encode_tile(Codec::F32Lz4, 0, 0, 0, &[], None).is_err());
    }

    #[test]
    fn smooth_data_compresses() {
        let v: Vec<f32> = (0..256 * 256)
            .map(|i| ((i % 256) as f32 * 0.5 + (i / 256) as f32 * 0.25).round())
            .collect();
        for c in Codec::ALL {
            let range = tile_range(c, &v, None).unwrap();
            let p = encode_payload(c, &v, range).unwrap();
            let raw = v.len() * c.sample_bytes();
            assert!(p.len() * 2 < raw, "{c:?}: {} of {raw}", p.len());
        }
    }

    proptest! {
        #[test]
        fn prop_float_codecs_lossless(bits in proptest::collection::vec(any::<u32>(), 0..600)) {
            let v: Vec<f32> = bits.iter().map(|&b| f32::from_bits(b)).collect();
            for c in [Codec::F32Zstd, Codec::F32Lz4] {
                let p = encode_payload(c, &v, [0.0, 0.0]).unwrap();
                let mut out = vec![0.0; v.len()];
                decode_payload(c, &p, [0.0, 0.0], &mut out).unwrap();
                prop_assert!(v.iter().zip(&out).all(|(a, b)| a.to_bits() == b.to_bits()));
            }
        }

        #[test]
        fn prop_quantized_error_bound(v in proptest::collection::vec(-1.0e4f32..1.0e4, 1..400)) {
            for c in [Codec::U16Zstd, Codec::U8Zstd, Codec::F16Lz4] {
                let range = tile_range(c, &v, None).unwrap();
                let p = encode_payload(c, &v, range).unwrap();
                let mut out = vec![0.0; v.len()];
                decode_payload(c, &p, range, &mut out).unwrap();
                let bound = if c.is_quantized() {
                    (range[1] - range[0]) / c.levels() as f32 * 0.5
                        + range[1].abs().max(range[0].abs()) * 1.0e-6
                        + 1.0e-6
                } else {
                    0.0
                };
                for (a, b) in v.iter().zip(&out) {
                    let tol = if c.is_quantized() { bound } else { a.abs() * 1.0e-3 + 1.0e-4 };
                    prop_assert!((a - b).abs() <= tol, "{:?}: {} -> {} (tol {})", c, a, b, tol);
                }
            }
        }

        #[test]
        fn prop_shuffle_inverse(bytes in proptest::collection::vec(any::<u8>(), 0..300), k in 0usize..9) {
            prop_assert_eq!(unshuffle_bytes(&shuffle_bytes(&bytes, k), k), bytes);
        }
    }
}
