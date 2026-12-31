//! Field: f32 raster with kind, region, channels and unit (plan 2.2).
//!
//! Owner: E0b.
//!
//! Layout: row-major, channels interleaved, row 0 is the southern-most row (see [`crate::region`]).
//! Storage is 64-byte aligned ([`AlignedVec`]) without unsafe code.

use crate::error::NodeError;
use crate::region::Region;
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize};

/// What a field holds. Channel counts: Height 1, Mask 1, Scalar 1, Vector2 2, Color 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum FieldKind {
    /// Heights in metres.
    Height,
    /// Values 0..1.
    Mask,
    /// Any data map with a `unit` tag.
    Scalar,
    /// Two channels, for example a flow direction.
    Vector2,
    /// Linear Rec.709 RGBA.
    Color,
}

impl FieldKind {
    /// Number of channels of this kind.
    pub const fn channels(self) -> u8 {
        match self {
            FieldKind::Height | FieldKind::Mask | FieldKind::Scalar => 1,
            FieldKind::Vector2 => 2,
            FieldKind::Color => 4,
        }
    }

    /// The default unit of this kind.
    pub const fn default_unit(self) -> Unit {
        match self {
            FieldKind::Height => Unit::Metres,
            FieldKind::Mask => Unit::Ratio,
            _ => Unit::None,
        }
    }
}

/// Unit tag of a field or a float parameter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Unit {
    #[default]
    None,
    Metres,
    Kilometres,
    Millimetres,
    /// 0..1.
    Ratio,
    Percent,
    Degrees,
    Radians,
    MetresPerSecond,
    Celsius,
    Seconds,
    Years,
    Pixels,
    Count,
}

/// 64 bytes of f32, the storage unit of [`AlignedVec`].
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C, align(64))]
struct Block([f32; 16]);

/// A growable-at-creation f32 buffer whose start is 64-byte aligned (cache lines, SIMD).
#[derive(Clone, Debug, Default)]
pub struct AlignedVec {
    blocks: Vec<Block>,
    len: usize,
}

impl AlignedVec {
    /// `len` zeros.
    pub fn zeros(len: usize) -> Self {
        Self {
            // zeroed memory of the system: a page costs time and memory only when it is written
            blocks: bytemuck::zeroed_vec(len.div_ceil(16)),
            len,
        }
    }

    /// `len` copies of `v`.
    pub fn filled(len: usize, v: f32) -> Self {
        let mut a = Self::zeros(len);
        a.as_mut_slice().fill(v);
        a
    }

    /// Copy of a slice.
    pub fn from_slice(s: &[f32]) -> Self {
        let mut a = Self::zeros(s.len());
        a.as_mut_slice().copy_from_slice(s);
        a
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn as_slice(&self) -> &[f32] {
        &bytemuck::cast_slice::<Block, f32>(&self.blocks)[..self.len]
    }

    pub fn as_mut_slice(&mut self) -> &mut [f32] {
        &mut bytemuck::cast_slice_mut::<Block, f32>(&mut self.blocks)[..self.len]
    }
}

impl PartialEq for AlignedVec {
    fn eq(&self, o: &Self) -> bool {
        self.as_slice() == o.as_slice()
    }
}

/// An f32 raster on a [`Region`].
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub kind: FieldKind,
    pub region: Region,
    pub channels: u8,
    pub unit: Unit,
    data: AlignedVec,
}

impl Field {
    /// A zero field of `kind` on `region` with the kind's channel count and default unit.
    pub fn new(kind: FieldKind, region: Region) -> Self {
        Self::with_channels(kind, region, kind.channels())
    }

    /// A zero field with an explicit channel count (scratch layers may use any count).
    pub fn with_channels(kind: FieldKind, region: Region, channels: u8) -> Self {
        let len = region.pixel_count() as usize * channels as usize;
        Self {
            kind,
            region,
            channels,
            unit: kind.default_unit(),
            data: AlignedVec::zeros(len),
        }
    }

    /// A field of `kind` with every value `v`.
    pub fn filled(kind: FieldKind, region: Region, v: f32) -> Self {
        let mut f = Self::new(kind, region);
        f.data.as_mut_slice().fill(v);
        f
    }

    /// A field from interleaved values; errors if the length does not match.
    pub fn from_vec(
        kind: FieldKind,
        region: Region,
        channels: u8,
        data: &[f32],
    ) -> Result<Self, NodeError> {
        let want = region.pixel_count() as usize * channels as usize;
        if data.len() != want {
            return Err(NodeError::Contract(format!(
                "field data has {} values, region {}x{}x{} needs {want}",
                data.len(),
                region.w,
                region.h,
                channels
            )));
        }
        Ok(Self {
            kind,
            region,
            channels,
            unit: kind.default_unit(),
            data: AlignedVec::from_slice(data),
        })
    }

    /// A field whose value at pixel `(x, y)`, channel `c` is `f(x, y, c)`.
    pub fn from_fn(kind: FieldKind, region: Region, f: impl Fn(u32, u32, u8) -> f32) -> Self {
        let mut out = Self::new(kind, region);
        let ch = out.channels;
        for y in 0..region.h {
            for x in 0..region.w {
                for c in 0..ch {
                    let i = out.index(x, y) + c as usize;
                    out.data.as_mut_slice()[i] = f(x, y, c);
                }
            }
        }
        out
    }

    /// Same field with another unit tag.
    pub fn with_unit(mut self, unit: Unit) -> Self {
        self.unit = unit;
        self
    }

    pub fn w(&self) -> u32 {
        self.region.w
    }

    pub fn h(&self) -> u32 {
        self.region.h
    }

    /// All values, interleaved.
    pub fn data(&self) -> &[f32] {
        self.data.as_slice()
    }

    /// All values, interleaved, mutable.
    pub fn data_mut(&mut self) -> &mut [f32] {
        self.data.as_mut_slice()
    }

    /// Index of channel 0 of pixel `(x, y)` in [`Field::data`].
    pub fn index(&self, x: u32, y: u32) -> usize {
        (y as usize * self.region.w as usize + x as usize) * self.channels as usize
    }

    /// Value at `(x, y, c)`, `None` outside.
    pub fn get(&self, x: u32, y: u32, c: u8) -> Option<f32> {
        (x < self.region.w && y < self.region.h && c < self.channels)
            .then(|| self.data()[self.index(x, y) + c as usize])
    }

    /// Value at `(x, y, c)` with coordinates clamped to the field (edge extension). An empty
    /// field (no pixels or no channels) gives 0.
    pub fn get_clamped(&self, x: i64, y: i64, c: u8) -> f32 {
        if self.region.w == 0 || self.region.h == 0 || self.channels == 0 {
            return 0.0;
        }
        let xc = x.clamp(0, self.region.w as i64 - 1) as u32;
        let yc = y.clamp(0, self.region.h as i64 - 1) as u32;
        self.data()[self.index(xc, yc) + c.min(self.channels - 1) as usize]
    }

    /// Set `(x, y, c)`; returns false outside.
    pub fn set(&mut self, x: u32, y: u32, c: u8, v: f32) -> bool {
        if x < self.region.w && y < self.region.h && c < self.channels {
            let i = self.index(x, y) + c as usize;
            self.data_mut()[i] = v;
            true
        } else {
            false
        }
    }

    /// Row `y` (all channels).
    pub fn row(&self, y: u32) -> &[f32] {
        let n = self.region.w as usize * self.channels as usize;
        &self.data()[y as usize * n..(y as usize + 1) * n]
    }

    /// Row `y` (all channels), mutable.
    pub fn row_mut(&mut self, y: u32) -> &mut [f32] {
        let n = self.region.w as usize * self.channels as usize;
        &mut self.data_mut()[y as usize * n..(y as usize + 1) * n]
    }

    /// Bytes used by the values.
    pub fn bytes(&self) -> u64 {
        self.data.len() as u64 * 4
    }

    /// True if every value is finite.
    pub fn all_finite(&self) -> bool {
        self.data().iter().all(|v| v.is_finite())
    }

    /// Smallest and largest finite value of channel `c`, `None` if there is none.
    pub fn min_max(&self, c: u8) -> Option<(f32, f32)> {
        let ch = self.channels as usize;
        let mut it = self
            .data()
            .iter()
            .skip(c as usize)
            .step_by(ch.max(1))
            .filter(|v| v.is_finite());
        let first = *it.next()?;
        Some(it.fold((first, first), |(lo, hi), &v| (lo.min(v), hi.max(v))))
    }

    /// Copy of the part of the field on `sub`, which must lie inside on the same grid.
    pub fn crop(&self, sub: &Region) -> Result<Field, NodeError> {
        let [ox, oy] = self.region.offset_of(sub).ok_or_else(|| {
            NodeError::Contract(format!(
                "crop region {sub:?} is not inside {:?}",
                self.region
            ))
        })?;
        let ch = self.channels as usize;
        let mut out = Field::with_channels(self.kind, *sub, self.channels);
        out.unit = self.unit;
        let n = sub.w as usize * ch;
        for y in 0..sub.h {
            let src = self.index(ox, oy + y);
            out.row_mut(y).copy_from_slice(&self.data()[src..src + n]);
        }
        Ok(out)
    }

    /// Copy the overlap of `src` (same grid, same channel count) into `self`. Returns the number of
    /// pixels copied.
    pub fn paste(&mut self, src: &Field) -> Result<u64, NodeError> {
        if src.channels != self.channels {
            return Err(NodeError::Contract("paste: channel counts differ".into()));
        }
        let Some(ov) = self.region.intersect(&src.region) else {
            return Ok(0);
        };
        let [dx, dy] = self.region.offset_of(&ov).unwrap_or([0, 0]);
        let [sx, sy] = src.region.offset_of(&ov).unwrap_or([0, 0]);
        let n = ov.w as usize * self.channels as usize;
        for y in 0..ov.h {
            let s = src.index(sx, sy + y);
            let d = self.index(dx, dy + y);
            self.data_mut()[d..d + n].copy_from_slice(&src.data()[s..s + n]);
        }
        Ok(ov.pixel_count())
    }

    /// True if both fields have the same kind, region, channels and the same bits.
    pub fn bits_eq(&self, o: &Field) -> bool {
        self.kind == o.kind
            && self.region == o.region
            && self.channels == o.channels
            && self.data().len() == o.data().len()
            && self
                .data()
                .iter()
                .zip(o.data())
                .all(|(a, b)| a.to_bits() == b.to_bits())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(w: u32, h: u32) -> Region {
        Region::on_grid(1.0, 0, 0, w, h)
    }

    #[test]
    fn aligned_vec_is_aligned() {
        for n in [0usize, 1, 15, 16, 17, 1000] {
            let a = AlignedVec::filled(n, 2.0);
            assert_eq!(a.len(), n);
            assert_eq!(a.is_empty(), n == 0);
            assert!(a.as_slice().iter().all(|&v| v == 2.0));
            assert_eq!(a.as_slice().as_ptr() as usize % 64, 0);
        }
        assert_eq!(AlignedVec::from_slice(&[1.0, 2.0]).as_slice(), &[1.0, 2.0]);
    }

    #[test]
    fn kinds_and_channels() {
        assert_eq!(FieldKind::Color.channels(), 4);
        assert_eq!(FieldKind::Vector2.channels(), 2);
        assert_eq!(FieldKind::Height.default_unit(), Unit::Metres);
        let f = Field::new(FieldKind::Color, reg(3, 2));
        assert_eq!(f.data().len(), 24);
        assert_eq!(f.bytes(), 96);
        assert_eq!(f.unit, Unit::None);
        assert_eq!(f.clone().with_unit(Unit::Count).unit, Unit::Count);
    }

    #[test]
    fn get_set_rows() {
        let mut f = Field::from_fn(FieldKind::Vector2, reg(4, 3), |x, y, c| {
            (x + 10 * y + 100 * c as u32) as f32
        });
        assert_eq!(f.get(3, 2, 1), Some(123.0));
        assert_eq!(f.get(4, 0, 0), None);
        assert_eq!(f.get_clamped(-5, 9, 0), 20.0);
        assert_eq!(
            Field::new(FieldKind::Height, reg(0, 3)).get_clamped(0, 0, 0),
            0.0
        );
        assert_eq!(
            Field::with_channels(FieldKind::Scalar, reg(2, 2), 0).get_clamped(1, 1, 0),
            0.0
        );
        assert!(f.set(0, 0, 1, -1.0));
        assert!(!f.set(0, 0, 2, -1.0));
        assert_eq!(f.row(0)[1], -1.0);
        f.row_mut(1)[0] = 7.0;
        assert_eq!(f.get(0, 1, 0), Some(7.0));
        assert_eq!((f.w(), f.h()), (4, 3));
    }

    #[test]
    fn from_vec_checks_length() {
        assert!(Field::from_vec(FieldKind::Height, reg(2, 2), 1, &[0.0; 3]).is_err());
        let f = Field::from_vec(FieldKind::Height, reg(2, 2), 1, &[1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(f.min_max(0), Some((1.0, 4.0)));
        assert!(f.all_finite());
        let g = Field::filled(FieldKind::Mask, reg(2, 2), f32::NAN);
        assert!(!g.all_finite());
        assert_eq!(g.min_max(0), None);
    }

    #[test]
    fn crop_and_paste_round_trip() {
        let big = Field::from_fn(
            FieldKind::Height,
            Region::on_grid(1.0, -2, -2, 6, 6),
            |x, y, _| (x * 6 + y) as f32,
        );
        let sub = Region::on_grid(1.0, -1, 0, 3, 2);
        let c = big.crop(&sub).unwrap();
        assert_eq!(c.get(0, 0, 0), big.get(1, 2, 0));
        assert!(big.crop(&Region::on_grid(1.0, 3, 3, 4, 4)).is_err());
        let mut z = Field::new(FieldKind::Height, big.region);
        assert_eq!(z.paste(&c).unwrap(), 6);
        assert_eq!(z.get(3, 3, 0), big.get(3, 3, 0));
        assert_eq!(z.get(0, 0, 0), Some(0.0));
        assert!(z.bits_eq(&z.clone()));
        assert!(!z.bits_eq(&big));
        let col = Field::new(FieldKind::Color, sub);
        assert!(z.paste(&col).is_err());
    }
}
