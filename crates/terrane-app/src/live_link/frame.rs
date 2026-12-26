//! One picture of the live link: the viewed height and its colour, ready for the watched folder
//! and the socket.
//!
//! The UI thread only takes the preview's fields ([`Snapshot`], two `Arc` clones); the live-link
//! thread turns them into a [`Frame`] (heights as f32, colour as 8-bit sRGB RGBA, both north
//! first) and a [`FrameHeader`]. The header is the same JSON in the folder's manifest and in the
//! socket stream, so the Blender add-on reads both with one parser
//! (`tools/blender-addon/terrane_live_link/protocol.py`).

use std::sync::Arc;

use serde::Serialize;
use terrane_core::data::Data;
use terrane_core::field::{Field, FieldKind};
use terrane_core::io::image_out::{f32_from_field, rgba8_from_field};

/// Version of the header and of the stream (`protocol` in the JSON). The add-on refuses other
/// versions.
pub const PROTOCOL_VERSION: u32 = 1;

/// Magic bytes in front of every frame of the socket stream ("Terrane Live Frame").
pub const STREAM_MAGIC: &[u8; 4] = b"TLF1";

/// Bytes per height value (f32, little endian).
const HEIGHT_BYTES_PER_PX: usize = 4;

/// Bytes per colour pixel (RGBA8).
const COLOR_BYTES_PER_PX: usize = 4;

/// What the UI thread hands to the live-link thread after a preview update.
#[derive(Clone, Debug)]
pub struct Snapshot {
    /// The preview's generation; the link sends each generation once.
    pub generation: u64,
    /// The viewed height (kind Height, one channel).
    pub height: Arc<Field>,
    /// The colour draped on it (kind Color, four channels), when the Color layer has one.
    pub color: Option<Arc<Field>>,
    /// Name of the node that made the height, for the add-on's status line.
    pub source: String,
}

impl Snapshot {
    /// A snapshot of a preview result: `None` when the viewed data is not a height field.
    /// A colour field of another size than the height is left out.
    pub fn new(
        generation: u64,
        height: &Data,
        color: Option<&Data>,
        source: String,
    ) -> Option<Self> {
        let Data::Field(height) = height else {
            return None;
        };
        if height.kind != FieldKind::Height || height.channels != 1 {
            return None;
        }
        let color = color.and_then(|c| match c {
            Data::Field(f)
                if f.kind == FieldKind::Color
                    && f.channels == 4
                    && f.w() == height.w()
                    && f.h() == height.h() =>
            {
                Some(f.clone())
            }
            _ => None,
        });
        Some(Self {
            generation,
            height: height.clone(),
            color,
            source,
        })
    }
}

/// The JSON header of a frame: sizes, the world place and the byte counts that follow.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FrameHeader {
    pub protocol: u32,
    pub generation: u64,
    /// Pixels west to east.
    pub width: u32,
    /// Pixels south to north.
    pub height: u32,
    /// Size of one pixel in metres.
    pub pixel_m: f64,
    /// World position of the south-west corner of the first pixel, in metres.
    pub origin_m: [f64; 2],
    /// Lowest and highest height in metres (0, 0 for an empty field).
    pub height_range_m: [f32; 2],
    /// Row order of the payloads: always `north_first` (the order of image files).
    pub rows: &'static str,
    /// Node that made the height.
    pub source: String,
    /// Bytes of the f32 heights (`width * height * 4`).
    pub height_bytes: u64,
    /// Bytes of the RGBA8 colour (`width * height * 4`), 0 without colour.
    pub color_bytes: u64,
}

/// A frame ready to write: header, heights and colour.
#[derive(Clone, Debug)]
pub struct Frame {
    pub header: FrameHeader,
    /// Heights in metres, north first, `width * height` values.
    pub heights: Vec<f32>,
    /// 8-bit sRGB RGBA, north first, `width * height * 4` bytes.
    pub color: Option<Vec<u8>>,
}

impl Frame {
    /// Convert a snapshot (runs on the live-link thread).
    pub fn from_snapshot(s: &Snapshot) -> Result<Self, String> {
        let heights = f32_from_field(&s.height, 0).map_err(|e| e.to_string())?;
        let color = match &s.color {
            Some(c) => Some(rgba8_from_field(c, false).map_err(|e| e.to_string())?),
            None => None,
        };
        let (w, h) = (s.height.w(), s.height.h());
        let pixels = w as usize * h as usize;
        let range = s.height.min_max(0).map_or([0.0, 0.0], |(lo, hi)| [lo, hi]);
        let region = &s.height.region;
        let header = FrameHeader {
            protocol: PROTOCOL_VERSION,
            generation: s.generation,
            width: w,
            height: h,
            pixel_m: region.px,
            origin_m: [region.origin.x, region.origin.y],
            height_range_m: range,
            rows: "north_first",
            source: s.source.clone(),
            height_bytes: (pixels * HEIGHT_BYTES_PER_PX) as u64,
            color_bytes: color
                .as_ref()
                .map_or(0, |_| (pixels * COLOR_BYTES_PER_PX) as u64),
        };
        Ok(Self {
            header,
            heights,
            color,
        })
    }

    /// The heights as little-endian bytes.
    pub fn height_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.heights.len() * HEIGHT_BYTES_PER_PX);
        for v in &self.heights {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    /// The frame as one message of the socket stream: magic, header length (u32 LE), header
    /// JSON, heights, colour.
    pub fn stream_bytes(&self) -> Vec<u8> {
        let header = serde_json::to_vec(&self.header).unwrap_or_default();
        let color = self.color.as_deref().unwrap_or_default();
        let mut out = Vec::with_capacity(8 + header.len() + self.heights.len() * 4 + color.len());
        out.extend_from_slice(STREAM_MAGIC);
        out.extend_from_slice(&(header.len() as u32).to_le_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(&self.height_bytes());
        out.extend_from_slice(color);
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use terrane_core::region::Region;

    /// A 3 x 2 height field with values 0 .. 5 (row 0 is south) and an optional colour.
    pub(crate) fn snapshot(with_color: bool) -> Snapshot {
        let region = Region::on_grid(10.0, 0, 0, 3, 2);
        let height = Field::from_fn(FieldKind::Height, region, |x, y, _| (y * 3 + x) as f32);
        let color = Field::from_fn(
            FieldKind::Color,
            region,
            |_, _, c| if c == 3 { 1.0 } else { 0.5 },
        );
        Snapshot::new(
            7,
            &Data::Field(Arc::new(height)),
            with_color.then(|| Data::Field(Arc::new(color))).as_ref(),
            "Noise".into(),
        )
        .expect("a height")
    }

    #[test]
    fn rows_are_north_first_and_the_header_counts_the_bytes() {
        let f = Frame::from_snapshot(&snapshot(true)).expect("frame");
        assert_eq!(f.heights, [3.0, 4.0, 5.0, 0.0, 1.0, 2.0]);
        assert_eq!(f.header.height_range_m, [0.0, 5.0]);
        assert_eq!(f.header.height_bytes, 24);
        assert_eq!(f.header.color_bytes, 24);
        assert_eq!(f.header.pixel_m, 10.0);
        let c = f.color.expect("colour");
        // linear 0.5 is sRGB 188; alpha stays linear
        assert_eq!(&c[..4], &[188, 188, 188, 255]);
    }

    #[test]
    fn a_stream_message_is_magic_length_header_and_payloads() {
        let f = Frame::from_snapshot(&snapshot(false)).expect("frame");
        let bytes = f.stream_bytes();
        assert_eq!(&bytes[..4], STREAM_MAGIC);
        let len = u32::from_le_bytes(bytes[4..8].try_into().expect("4 bytes")) as usize;
        let header: serde_json::Value = serde_json::from_slice(&bytes[8..8 + len]).expect("json");
        assert_eq!(header["protocol"], PROTOCOL_VERSION);
        assert_eq!(header["color_bytes"], 0);
        assert_eq!(bytes.len(), 8 + len + 24);
        assert_eq!(&bytes[8 + len..8 + len + 4], &3.0f32.to_le_bytes());
    }

    #[test]
    fn only_a_height_field_makes_a_snapshot() {
        let region = Region::on_grid(1.0, 0, 0, 2, 2);
        let mask = Data::Field(Arc::new(Field::new(FieldKind::Mask, region)));
        assert!(Snapshot::new(1, &mask, None, String::new()).is_none());
        let height = Data::Field(Arc::new(Field::new(FieldKind::Height, region)));
        let small = Region::on_grid(1.0, 0, 0, 1, 1);
        let color = Data::Field(Arc::new(Field::new(FieldKind::Color, small)));
        let s = Snapshot::new(1, &height, Some(&color), String::new()).expect("a height");
        assert!(s.color.is_none(), "a colour of another size is left out");
    }
}
