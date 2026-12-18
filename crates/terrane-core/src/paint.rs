//! Paint model: an analytic stroke list with an optional sparse raster bake (plan 3.5,
//! decision 11).
//!
//! Owner: E6.
//!
//! A [`PaintLayer`] is a single-channel layer that starts at its `background` value (0 for a
//! mask). Its [`Stroke`]s are applied in order. A stroke is a polyline in world metres with a
//! radius; its coverage at a point at distance `d` from the polyline is analytic:
//!
//! ```text
//! c = 1 - smoothstep(hardness, 1, d / radius)        (c = 1 inside, 0 at d >= radius)
//! a = c * opacity
//! v' = (1 - a) * v + a * target(v)                    (computed in f64, stored as f32)
//! ```
//!
//! with `target` per [`PaintOp`]: Paint and FlattenTo `value`, Erase `background`, Add
//! `v + value`, Subtract `v - value`, MaxWith `max(v, value)`, MinWith `min(v, value)`. Within one
//! stroke the distance is the minimum over all its segments, so overlapping segments of one
//! stroke never add up. A Mask render clamps to 0..1 once, at the end.
//!
//! Every pixel value depends only on its world pixel index and the layer, so tiles equal the
//! whole bit for bit, for every thread count (rows run in `ops::par` bands).
//!
//! "Flatten strokes" ([`PaintLayer::flatten`]) renders the layer into a [`SparseBake`]: blocks of
//! [`BAKE_BLOCK_PX`]² f32 pixels on the world grid of the bake's pixel size; blocks that hold only
//! the background are not stored. Later strokes composite on top of the bake. At the bake's
//! own pixel size the bake is read exactly; at other sizes it is sampled bilinearly.
//!
//! ## `.tpaint` file (version 1, little endian)
//!
//! ```text
//! 0   8 bytes  magic "TRNPAINT"
//! 8   u32      version (1)
//! 12  u32      header length H
//! 16  H bytes  header, JSON: {"background", "strokes": [...], "bake": null |
//!              {"px", "block_px", "blocks": [[bx, by], ...]}}
//! ..  u64      length C of the block data (0 without bake)
//! ..  C bytes  zstd of the block values: per listed block, block_px * block_px f32, row 0 south
//! ```
//!
//! Floats in the header are written by serde_json with `float_roundtrip`, so a layer reads back
//! bit for bit.

use crate::data::Resource;
use crate::error::NodeError;
use crate::field::{Field, FieldKind};
use crate::ops::par;
use crate::region::{DRect, Region};
use glam::DVec2;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use thiserror::Error;

/// Magic bytes of a `.tpaint` file.
pub const TPAINT_MAGIC: &[u8; 8] = b"TRNPAINT";
/// Version of the `.tpaint` layout written by this code.
pub const TPAINT_VERSION: u32 = 1;
/// File extension of a paint layer.
pub const TPAINT_EXT: &str = "tpaint";
/// Default block size of a bake in pixels.
pub const BAKE_BLOCK_PX: u32 = 64;
/// Most blocks one bake may hold (65,536 blocks of 64² f32 = 1 GiB).
pub const MAX_BAKE_BLOCKS: usize = 65_536;
/// Most bytes of block values a `.tpaint` file may declare.
pub const MAX_BAKE_BYTES: u64 = 1 << 30;
/// Most points of one stroke.
pub const MAX_STROKE_POINTS: usize = 1 << 20;
/// Largest `.tpaint` file read.
pub const MAX_TPAINT_FILE_BYTES: u64 = 2 << 30;

/// Errors of the paint model.
#[derive(Clone, Debug, PartialEq, Error)]
pub enum PaintError {
    /// A stroke breaks a rule (empty, not finite, radius not positive, hardness or opacity out of
    /// 0..1, too many points).
    #[error("stroke {index}: {msg}")]
    BadStroke { index: usize, msg: String },
    /// A render or bake request that cannot be served.
    #[error("paint: {0}")]
    Bad(String),
    /// The bake would hold more than [`MAX_BAKE_BLOCKS`] blocks.
    #[error("paint bake too large: {blocks} blocks (limit {MAX_BAKE_BLOCKS})")]
    TooLarge { blocks: u64 },
    /// A `.tpaint` file or resource that cannot be read.
    #[error("tpaint: {0}")]
    Format(String),
    /// A `.tpaint` file of a newer version.
    #[error("tpaint version {found} is newer than this program reads ({TPAINT_VERSION})")]
    TooNew { found: u32 },
    /// File system error.
    #[error("io: {0}")]
    Io(String),
}

impl From<PaintError> for NodeError {
    fn from(e: PaintError) -> Self {
        match e {
            PaintError::Io(m) => NodeError::Io(m),
            other => NodeError::Failed(other.to_string()),
        }
    }
}

/// How a stroke changes the value under it (plan 3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PaintOp {
    /// Towards `value`.
    Paint,
    /// Towards the layer's background.
    Erase,
    /// Adds `value`.
    Add,
    /// Subtracts `value`.
    Subtract,
    /// Towards `max(v, value)`.
    MaxWith,
    /// Towards `min(v, value)`.
    MinWith,
    /// Towards `value` (the same formula as Paint; the height tools use this name).
    FlattenTo,
}

impl PaintOp {
    /// Every op, in declaration order.
    pub const ALL: [PaintOp; 7] = [
        PaintOp::Paint,
        PaintOp::Erase,
        PaintOp::Add,
        PaintOp::Subtract,
        PaintOp::MaxWith,
        PaintOp::MinWith,
        PaintOp::FlattenTo,
    ];

    /// The value the op moves `v` towards, in f64.
    pub fn target(self, v: f32, value: f32, background: f32) -> f64 {
        let (v, value) = (v as f64, value as f64);
        match self {
            PaintOp::Paint | PaintOp::FlattenTo => value,
            PaintOp::Erase => background as f64,
            PaintOp::Add => v + value,
            PaintOp::Subtract => v - value,
            PaintOp::MaxWith => v.max(value),
            PaintOp::MinWith => v.min(value),
        }
    }

    /// `(1 - a) * v + a * target(v)` in f64, rounded to f32. Exactly `v` at `a = 0` and exactly
    /// `target` at `a = 1`.
    pub fn apply(self, v: f32, value: f32, background: f32, a: f32) -> f32 {
        if a <= 0.0 {
            return v;
        }
        let t = self.target(v, value, background);
        let a = a.min(1.0) as f64;
        ((1.0 - a) * v as f64 + a * t) as f32
    }
}

/// Analytic coverage `1 - smoothstep(hardness, 1, t)` for `t = distance / radius`, in f64.
/// 1 for `t <= hardness`, 0 for `t >= 1`; `hardness >= 1` gives a hard disc.
pub fn coverage(t: f64, hardness: f32) -> f32 {
    if t.is_nan() || t >= 1.0 {
        return 0.0;
    }
    let h = (hardness as f64).clamp(0.0, 1.0);
    if t <= h {
        return 1.0;
    }
    let s = ((t - h) / (1.0 - h)).clamp(0.0, 1.0);
    (1.0 - s * s * (3.0 - 2.0 * s)) as f32
}

/// Distance from `p` to the segment `a`-`b` (a point when `a == b`), in f64.
pub fn segment_distance(p: DVec2, a: DVec2, b: DVec2) -> f64 {
    let ab = b - a;
    let len2 = ab.dot(ab);
    let t = if len2 > 0.0 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

fn rects_touch(a: &DRect, b: &DRect) -> bool {
    a.min.x <= b.max.x && b.min.x <= a.max.x && a.min.y <= b.max.y && b.min.y <= a.max.y
}

fn union_rect(a: DRect, b: DRect) -> DRect {
    DRect {
        min: a.min.min(b.min),
        max: a.max.max(b.max),
    }
}

/// One stroke: a polyline in world metres (a single point is a dab).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub op: PaintOp,
    /// Polyline points in world metres.
    pub points: Vec<[f64; 2]>,
    /// Radius in metres (> 0).
    pub radius: f64,
    /// Inner part of the radius with full coverage, 0..1.
    pub hardness: f32,
    /// The op's value (0..1 for masks, metres for heights).
    pub value: f32,
    /// 0..1.
    pub opacity: f32,
}

impl Stroke {
    /// A stroke with hardness 0.5, value 1 and opacity 1.
    pub fn new(op: PaintOp, points: Vec<[f64; 2]>, radius: f64) -> Self {
        Self {
            op,
            points,
            radius,
            hardness: 0.5,
            value: 1.0,
            opacity: 1.0,
        }
    }

    /// A one-point stroke.
    pub fn dab(op: PaintOp, center: [f64; 2], radius: f64) -> Self {
        Self::new(op, vec![center], radius)
    }

    /// Sets the hardness (builder).
    pub fn hardness(mut self, h: f32) -> Self {
        self.hardness = h;
        self
    }

    /// Sets the value (builder).
    pub fn value(mut self, v: f32) -> Self {
        self.value = v;
        self
    }

    /// Sets the opacity (builder).
    pub fn opacity(mut self, o: f32) -> Self {
        self.opacity = o;
        self
    }

    /// Checks the stroke; `index` is used in the message.
    pub fn validate(&self, index: usize) -> Result<(), PaintError> {
        let bad = |msg: &str| {
            Err(PaintError::BadStroke {
                index,
                msg: msg.to_string(),
            })
        };
        if self.points.is_empty() {
            return bad("has no points");
        }
        if self.points.len() > MAX_STROKE_POINTS {
            return bad("has too many points");
        }
        if !self
            .points
            .iter()
            .all(|p| p[0].is_finite() && p[1].is_finite())
        {
            return bad("has a point that is not finite");
        }
        if !(self.radius > 0.0 && self.radius.is_finite()) {
            return bad("radius must be positive and finite");
        }
        if !(0.0..=1.0).contains(&self.hardness) {
            return bad("hardness must be in 0..1");
        }
        if !(0.0..=1.0).contains(&self.opacity) {
            return bad("opacity must be in 0..1");
        }
        if !self.value.is_finite() {
            return bad("value must be finite");
        }
        Ok(())
    }

    /// The points as vectors.
    pub fn point(&self, i: usize) -> DVec2 {
        let p = self.points[i];
        DVec2::new(p[0], p[1])
    }

    /// Number of segments (a dab has one degenerate segment).
    pub fn segment_count(&self) -> usize {
        self.points.len().saturating_sub(1).max(1)
    }

    /// End points of segment `i`.
    pub fn segment(&self, i: usize) -> (DVec2, DVec2) {
        if self.points.len() < 2 {
            let p = self.point(0);
            (p, p)
        } else {
            (self.point(i), self.point(i + 1))
        }
    }

    /// Bounding box of the segment `i` grown by the radius.
    pub fn segment_bbox(&self, i: usize) -> DRect {
        let (a, b) = self.segment(i);
        let r = DVec2::splat(self.radius);
        DRect {
            min: a.min(b) - r,
            max: a.max(b) + r,
        }
    }

    /// Bounding box of the points grown by the radius.
    pub fn bbox(&self) -> DRect {
        let mut min = DVec2::splat(f64::INFINITY);
        let mut max = DVec2::splat(f64::NEG_INFINITY);
        for i in 0..self.points.len() {
            let p = self.point(i);
            min = min.min(p);
            max = max.max(p);
        }
        let r = DVec2::splat(self.radius);
        DRect {
            min: min - r,
            max: max + r,
        }
    }

    /// Distance from `p` to the polyline.
    pub fn distance(&self, p: DVec2) -> f64 {
        (0..self.segment_count())
            .map(|i| {
                let (a, b) = self.segment(i);
                segment_distance(p, a, b)
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Analytic coverage at `p` (without opacity).
    pub fn coverage_at(&self, p: DVec2) -> f32 {
        coverage(self.distance(p) / self.radius, self.hardness)
    }
}

/// A uniform-grid index of bounding boxes. [`BBoxIndex::query`] returns the indices of the boxes
/// that touch a rectangle, in ascending order (the stroke order).
#[derive(Clone, Debug, Default)]
pub struct BBoxIndex {
    boxes: Vec<DRect>,
    origin: DVec2,
    cell: DVec2,
    cols: usize,
    rows: usize,
    cells: Vec<Vec<u32>>,
}

impl BBoxIndex {
    /// Builds the index (about one box per cell; at most 256 x 256 cells).
    pub fn build(boxes: &[DRect]) -> Self {
        let mut out = BBoxIndex {
            boxes: boxes.to_vec(),
            ..Default::default()
        };
        let Some(all) = boxes.iter().copied().reduce(union_rect) else {
            return out;
        };
        if !(all.min.is_finite() && all.max.is_finite()) {
            // Not reachable for validated strokes; every query then checks every box.
            out.cols = 0;
            return out;
        }
        let side = ((boxes.len() as f64).sqrt().ceil() as usize).clamp(1, 256);
        let size = (all.max - all.min).max(DVec2::splat(1e-9));
        out.origin = all.min;
        out.cell = size / side as f64;
        out.cols = side;
        out.rows = side;
        out.cells = vec![Vec::new(); side * side];
        for (i, b) in boxes.iter().enumerate() {
            let (c0, c1, r0, r1) = out.cell_range(b);
            for r in r0..=r1 {
                for c in c0..=c1 {
                    out.cells[r * out.cols + c].push(i as u32);
                }
            }
        }
        out
    }

    fn cell_range(&self, b: &DRect) -> (usize, usize, usize, usize) {
        let f = |v: f64, o: f64, s: f64, n: usize| -> usize {
            let k = ((v - o) / s).floor();
            if k.is_nan() || k < 0.0 {
                0
            } else {
                (k as usize).min(n - 1)
            }
        };
        (
            f(b.min.x, self.origin.x, self.cell.x, self.cols),
            f(b.max.x, self.origin.x, self.cell.x, self.cols),
            f(b.min.y, self.origin.y, self.cell.y, self.rows),
            f(b.max.y, self.origin.y, self.cell.y, self.rows),
        )
    }

    /// Number of boxes.
    pub fn len(&self) -> usize {
        self.boxes.len()
    }

    /// True if there are no boxes.
    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    /// The box of entry `i`.
    pub fn bbox(&self, i: usize) -> Option<&DRect> {
        self.boxes.get(i)
    }

    /// Indices of the boxes that touch `r` (closed rectangles), ascending.
    pub fn query(&self, r: &DRect) -> Vec<usize> {
        if self.boxes.is_empty() {
            return Vec::new();
        }
        if self.cols == 0 {
            return (0..self.boxes.len())
                .filter(|&i| rects_touch(&self.boxes[i], r))
                .collect();
        }
        let all = DRect {
            min: self.origin,
            max: self.origin + self.cell * DVec2::new(self.cols as f64, self.rows as f64),
        };
        if !rects_touch(&all, r) {
            // Boxes on the far edge can reach `all.max` exactly; rects_touch is closed, so a
            // rectangle that misses `all` misses every box.
            return Vec::new();
        }
        let (c0, c1, r0, r1) = self.cell_range(r);
        let mut out = Vec::new();
        for row in r0..=r1 {
            for c in c0..=c1 {
                out.extend(self.cells[row * self.cols + c].iter().map(|&i| i as usize));
            }
        }
        out.sort_unstable();
        out.dedup();
        out.retain(|&i| rects_touch(&self.boxes[i], r));
        out
    }
}

/// A sparse raster of a paint layer: blocks of `block_px`² f32 values on the world pixel grid
/// of size `px`. Block `(bx, by)` covers world pixels `bx*block_px ..` and `by*block_px ..`;
/// values are row-major, row 0 south. Missing blocks hold the layer background.
#[derive(Clone, Debug, PartialEq)]
pub struct SparseBake {
    px: f64,
    block_px: u32,
    blocks: BTreeMap<(i64, i64), Arc<[f32]>>,
}

impl SparseBake {
    /// An empty bake.
    pub fn new(px: f64, block_px: u32) -> Result<Self, PaintError> {
        if !(px > 0.0 && px.is_finite()) {
            return Err(PaintError::Bad(format!(
                "bake pixel size {px} is not positive"
            )));
        }
        if block_px == 0 || block_px > 4096 {
            return Err(PaintError::Bad(format!(
                "bake block size {block_px} not in 1..=4096"
            )));
        }
        Ok(Self {
            px,
            block_px,
            blocks: BTreeMap::new(),
        })
    }

    /// Pixel size in metres.
    pub fn px(&self) -> f64 {
        self.px
    }

    /// Block size in pixels.
    pub fn block_px(&self) -> u32 {
        self.block_px
    }

    /// Values per block.
    pub fn block_len(&self) -> usize {
        self.block_px as usize * self.block_px as usize
    }

    /// Number of stored blocks.
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Stored blocks in (bx, by) order.
    pub fn blocks(&self) -> impl Iterator<Item = ((i64, i64), &[f32])> {
        self.blocks.iter().map(|(k, v)| (*k, &v[..]))
    }

    /// The values of one block.
    pub fn block(&self, bx: i64, by: i64) -> Option<&[f32]> {
        self.blocks.get(&(bx, by)).map(|v| &v[..])
    }

    /// Stores a block; errors if the length is not `block_px²` or a value is not finite.
    pub fn set_block(&mut self, bx: i64, by: i64, values: Vec<f32>) -> Result<(), PaintError> {
        if values.len() != self.block_len() {
            return Err(PaintError::Bad(format!(
                "block has {} values, needs {}",
                values.len(),
                self.block_len()
            )));
        }
        if !values.iter().all(|v| v.is_finite()) {
            return Err(PaintError::Bad("block value is not finite".into()));
        }
        if !self.blocks.contains_key(&(bx, by)) && self.blocks.len() >= MAX_BAKE_BLOCKS {
            return Err(PaintError::TooLarge {
                blocks: self.blocks.len() as u64 + 1,
            });
        }
        self.blocks.insert((bx, by), values.into());
        Ok(())
    }

    /// Removes a block.
    pub fn remove_block(&mut self, bx: i64, by: i64) -> bool {
        self.blocks.remove(&(bx, by)).is_some()
    }

    /// The world rectangle of a block.
    pub fn block_rect(&self, bx: i64, by: i64) -> DRect {
        let s = self.block_px as f64 * self.px;
        DRect {
            min: DVec2::new(bx as f64 * s, by as f64 * s),
            max: DVec2::new((bx + 1) as f64 * s, (by + 1) as f64 * s),
        }
    }

    /// Union of the stored blocks' rectangles.
    pub fn rect(&self) -> Option<DRect> {
        self.blocks
            .keys()
            .map(|&(bx, by)| self.block_rect(bx, by))
            .reduce(union_rect)
    }

    /// The value of world pixel `(ix, iy)` of the bake grid.
    pub fn value_at_index(&self, ix: i64, iy: i64, background: f32) -> f32 {
        let b = self.block_px as i64;
        let (bx, by) = (ix.div_euclid(b), iy.div_euclid(b));
        match self.blocks.get(&(bx, by)) {
            Some(v) => {
                let (x, y) = (ix.rem_euclid(b) as usize, iy.rem_euclid(b) as usize);
                v[y * b as usize + x]
            }
            None => background,
        }
    }

    /// Bilinear sample at a world position (pixel centres at `(i + 0.5) * px`).
    pub fn sample(&self, p: DVec2, background: f32) -> f32 {
        let fx = p.x / self.px - 0.5;
        let fy = p.y / self.px - 0.5;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (ix, iy) = (x0 as i64, y0 as i64);
        let v = |dx: i64, dy: i64| self.value_at_index(ix + dx, iy + dy, background) as f64;
        let a = v(0, 0) * (1.0 - tx) + v(1, 0) * tx;
        let b = v(0, 1) * (1.0 - tx) + v(1, 1) * tx;
        (a * (1.0 - ty) + b * ty) as f32
    }

    /// Bytes of stored values.
    pub fn bytes(&self) -> u64 {
        self.blocks.len() as u64 * self.block_len() as u64 * 4
    }
}

/// A paint layer: background value, strokes in order, optional bake (see the module doc).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct PaintLayer {
    /// Value where nothing is painted (also the target of Erase).
    pub background: f32,
    strokes: Vec<Stroke>,
    bake: Option<SparseBake>,
}

#[derive(Serialize, Deserialize)]
struct TpaintHeader {
    background: f32,
    strokes: Vec<Stroke>,
    bake: Option<BakeHeader>,
}

#[derive(Serialize, Deserialize)]
struct BakeHeader {
    px: f64,
    block_px: u32,
    blocks: Vec<[i64; 2]>,
}

/// Rows `rows` of `region` as a world rectangle through the pixel centres.
fn rows_rect(region: &Region, rows: &Range<u32>) -> DRect {
    let [ix, iy] = region.world_px();
    let px = region.px;
    DRect {
        min: DVec2::new(
            (ix as f64 + 0.5) * px,
            ((iy + rows.start as i64) as f64 + 0.5) * px,
        ),
        max: DVec2::new(
            ((ix + region.w as i64 - 1) as f64 + 0.5) * px,
            ((iy + rows.end as i64 - 1) as f64 + 0.5) * px,
        ),
    }
}

/// World pixel index range (inclusive) whose centres may lie in `lo..=hi`, grown by one pixel.
fn index_span(lo: f64, hi: f64, px: f64) -> (i64, i64) {
    (
        (lo / px - 0.5).floor() as i64 - 1,
        (hi / px - 0.5).ceil() as i64 + 1,
    )
}

impl PaintLayer {
    /// An empty layer with background 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty layer with the given background.
    pub fn with_background(background: f32) -> Self {
        Self {
            background,
            ..Self::default()
        }
    }

    /// The strokes, in order.
    pub fn strokes(&self) -> &[Stroke] {
        &self.strokes
    }

    /// Number of strokes.
    pub fn len(&self) -> usize {
        self.strokes.len()
    }

    /// True if the layer has no strokes and no bake.
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty() && self.bake.as_ref().is_none_or(|b| b.block_count() == 0)
    }

    /// Appends a stroke after checking it.
    pub fn push(&mut self, s: Stroke) -> Result<(), PaintError> {
        s.validate(self.strokes.len())?;
        self.strokes.push(s);
        Ok(())
    }

    /// Removes and returns the last stroke (undo of a push).
    pub fn pop(&mut self) -> Option<Stroke> {
        self.strokes.pop()
    }

    /// Removes every stroke (keeps the bake).
    pub fn clear_strokes(&mut self) {
        self.strokes.clear();
    }

    /// The bake, if any.
    pub fn bake(&self) -> Option<&SparseBake> {
        self.bake.as_ref()
    }

    /// Replaces the bake.
    pub fn set_bake(&mut self, bake: Option<SparseBake>) {
        self.bake = bake;
    }

    /// Checks every stroke and the background.
    pub fn validate(&self) -> Result<(), PaintError> {
        if !self.background.is_finite() {
            return Err(PaintError::Bad("background is not finite".into()));
        }
        for (i, s) in self.strokes.iter().enumerate() {
            s.validate(i)?;
        }
        Ok(())
    }

    /// Union of the stroke boxes and the bake's blocks; `None` for an empty layer.
    pub fn bounds(&self) -> Option<DRect> {
        let s = self.strokes.iter().map(Stroke::bbox).reduce(union_rect);
        let b = self.bake.as_ref().and_then(SparseBake::rect);
        match (s, b) {
            (Some(a), Some(b)) => Some(union_rect(a, b)),
            (a, b) => a.or(b),
        }
    }

    /// The bounding-box index of the strokes.
    pub fn index(&self) -> BBoxIndex {
        let boxes: Vec<DRect> = self.strokes.iter().map(Stroke::bbox).collect();
        BBoxIndex::build(&boxes)
    }

    /// Renders the layer on `region` as a single-channel field of `kind` (Height, Mask or
    /// Scalar). A Mask is clamped to 0..1.
    pub fn render(&self, region: Region, kind: FieldKind) -> Result<Field, PaintError> {
        if kind.channels() != 1 {
            return Err(PaintError::Bad(format!("cannot render paint as {kind:?}")));
        }
        if region.is_empty() {
            return Err(PaintError::Bad("empty region".into()));
        }
        let mut f = Field::new(kind, region);
        self.render_into(&mut f)?;
        Ok(f)
    }

    /// Renders into an existing single-channel field (overwrites it). Rows run in `ops::par`
    /// bands; the result does not depend on the band or the thread count.
    pub fn render_into(&self, out: &mut Field) -> Result<(), PaintError> {
        if out.channels != 1 {
            return Err(PaintError::Bad("paint renders into one channel".into()));
        }
        self.validate()?;
        let clamp = out.kind == FieldKind::Mask;
        let region = out.region;
        let index = self.index();
        par::for_rows_mut(out, |rows, band| {
            self.render_rows(&index, &region, rows, band, clamp)
        });
        Ok(())
    }

    /// The single code path of every render: rows `rows` of `region` into `out` (row-major,
    /// `region.w` wide).
    fn render_rows(
        &self,
        index: &BBoxIndex,
        region: &Region,
        rows: Range<u32>,
        out: &mut [f32],
        clamp: bool,
    ) {
        let w = region.w as usize;
        let [ix0, iy0] = region.world_px();
        let px = region.px;
        let bg = self.background;
        // 1. Base: bake or background.
        for y in rows.clone() {
            let row = &mut out[(y - rows.start) as usize * w..][..w];
            let iy = iy0 + y as i64;
            match &self.bake {
                None => row.fill(bg),
                Some(b) if b.px == px => {
                    for (x, v) in row.iter_mut().enumerate() {
                        *v = b.value_at_index(ix0 + x as i64, iy, bg);
                    }
                }
                Some(b) => {
                    let cy = (iy as f64 + 0.5) * px;
                    for (x, v) in row.iter_mut().enumerate() {
                        let cx = ((ix0 + x as i64) as f64 + 0.5) * px;
                        *v = b.sample(DVec2::new(cx, cy), bg);
                    }
                }
            }
        }
        // 2. Strokes in order.
        let band = rows_rect(region, &rows);
        let mut segs: Vec<(DVec2, DVec2)> = Vec::new();
        for si in index.query(&band) {
            let s = &self.strokes[si];
            // Segments that can reach these rows; the others are farther than the radius from
            // every pixel of the band, so leaving them out never changes a coverage.
            segs.clear();
            for k in 0..s.segment_count() {
                let sb = s.segment_bbox(k);
                if sb.min.y <= band.max.y && band.min.y <= sb.max.y {
                    segs.push(s.segment(k));
                }
            }
            if segs.is_empty() {
                continue;
            }
            let bb = s.bbox();
            // World index spans of the stroke box, decided in world indices (tile invariant).
            let (sx0, sx1) = index_span(bb.min.x, bb.max.x, px);
            let (sy0, sy1) = index_span(bb.min.y, bb.max.y, px);
            let x_lo = (sx0 - ix0).max(0);
            let x_hi = (sx1 - ix0).min(region.w as i64 - 1);
            let y_lo = (sy0 - iy0).max(rows.start as i64);
            let y_hi = (sy1 - iy0).min(rows.end as i64 - 1);
            if x_lo > x_hi || y_lo > y_hi {
                continue;
            }
            for y in y_lo..=y_hi {
                let cy = ((iy0 + y) as f64 + 0.5) * px;
                let row = &mut out[(y as usize - rows.start as usize) * w..][..w];
                for x in x_lo..=x_hi {
                    let p = DVec2::new(((ix0 + x) as f64 + 0.5) * px, cy);
                    let d = segs
                        .iter()
                        .map(|&(a, b)| segment_distance(p, a, b))
                        .fold(f64::INFINITY, f64::min);
                    let a = coverage(d / s.radius, s.hardness) * s.opacity;
                    let v = &mut row[x as usize];
                    *v = s.op.apply(*v, s.value, bg, a);
                }
            }
        }
        if clamp {
            for v in out[..(rows.end - rows.start) as usize * w].iter_mut() {
                *v = v.clamp(0.0, 1.0);
            }
        }
    }

    /// Renders the layer (strokes over the current bake) into a new bake at pixel size `px`
    /// with blocks of `block_px`. Blocks that hold only the background are left out.
    pub fn baked(&self, px: f64, block_px: u32) -> Result<SparseBake, PaintError> {
        self.validate()?;
        let mut bake = SparseBake::new(px, block_px)?;
        let b = block_px as i64;
        let mut keys: BTreeSet<(i64, i64)> = BTreeSet::new();
        let mut add_rect = |r: &DRect| -> Result<(), PaintError> {
            let (x0, x1) = index_span(r.min.x, r.max.x, px);
            let (y0, y1) = index_span(r.min.y, r.max.y, px);
            let (bx0, bx1) = (x0.div_euclid(b), x1.div_euclid(b));
            let (by0, by1) = (y0.div_euclid(b), y1.div_euclid(b));
            let n = (bx1 - bx0 + 1) as u64 * (by1 - by0 + 1) as u64;
            if n + keys.len() as u64 > MAX_BAKE_BLOCKS as u64 {
                return Err(PaintError::TooLarge {
                    blocks: n + keys.len() as u64,
                });
            }
            for by in by0..=by1 {
                for bx in bx0..=bx1 {
                    keys.insert((bx, by));
                }
            }
            Ok(())
        };
        for s in &self.strokes {
            add_rect(&s.bbox())?;
        }
        if let Some(old) = &self.bake {
            if old.px == px && old.block_px == block_px {
                let ks: Vec<(i64, i64)> = old.blocks.keys().copied().collect();
                for k in ks {
                    keys.insert(k);
                }
            } else {
                for (k, _) in old.blocks() {
                    add_rect(&old.block_rect(k.0, k.1))?;
                }
            }
        }
        let keys: Vec<(i64, i64)> = keys.into_iter().collect();
        let index = self.index();
        let bg = self.background;
        let rendered: Vec<Vec<f32>> = par::map_chunks(keys.len(), 1, |r| {
            let (bx, by) = keys[r.start];
            let region = Region::on_grid(px, bx * b, by * b, block_px, block_px);
            let mut v = vec![0.0f32; bake.block_len()];
            self.render_rows(&index, &region, 0..block_px, &mut v, false);
            v
        });
        for (k, v) in keys.iter().zip(rendered) {
            if v.iter().all(|x| x.to_bits() == bg.to_bits()) {
                continue;
            }
            bake.set_block(k.0, k.1, v)?;
        }
        Ok(bake)
    }

    /// "Flatten strokes": bakes the layer at `px` (blocks of [`BAKE_BLOCK_PX`]) and removes the
    /// strokes. Renders at `px` are unchanged by it, bit for bit.
    pub fn flatten(&mut self, px: f64) -> Result<(), PaintError> {
        let bake = self.baked(px, BAKE_BLOCK_PX)?;
        self.bake = Some(bake);
        self.strokes.clear();
        Ok(())
    }

    /// The `.tpaint` bytes of the layer (layout in the module doc).
    pub fn to_tpaint(&self) -> Result<Vec<u8>, PaintError> {
        let header = TpaintHeader {
            background: self.background,
            strokes: self.strokes.clone(),
            bake: self.bake.as_ref().map(|b| BakeHeader {
                px: b.px,
                block_px: b.block_px,
                blocks: b.blocks.keys().map(|&(x, y)| [x, y]).collect(),
            }),
        };
        let json = serde_json::to_vec(&header).map_err(|e| PaintError::Format(e.to_string()))?;
        let hlen =
            u32::try_from(json.len()).map_err(|_| PaintError::Format("header too large".into()))?;
        let mut raw = Vec::new();
        if let Some(b) = &self.bake {
            raw.reserve(b.bytes() as usize);
            for v in b.blocks.values() {
                for x in v.iter() {
                    raw.extend_from_slice(&x.to_le_bytes());
                }
            }
        }
        let packed = if raw.is_empty() {
            Vec::new()
        } else {
            zstd::bulk::compress(&raw, 3).map_err(|e| PaintError::Format(e.to_string()))?
        };
        let mut out = Vec::with_capacity(28 + json.len() + packed.len());
        out.extend_from_slice(TPAINT_MAGIC);
        out.extend_from_slice(&TPAINT_VERSION.to_le_bytes());
        out.extend_from_slice(&hlen.to_le_bytes());
        out.extend_from_slice(&json);
        out.extend_from_slice(&(packed.len() as u64).to_le_bytes());
        out.extend_from_slice(&packed);
        Ok(out)
    }

    /// Reads `.tpaint` bytes. Every length is checked; nothing panics on bad input.
    pub fn from_tpaint(bytes: &[u8]) -> Result<Self, PaintError> {
        let fmt = |m: &str| PaintError::Format(m.to_string());
        let mut cur = Reader { b: bytes, at: 0 };
        if cur.take(8).ok_or_else(|| fmt("file too short"))? != TPAINT_MAGIC {
            return Err(fmt("not a tpaint file (bad magic)"));
        }
        let version = cur.u32().ok_or_else(|| fmt("file too short"))?;
        if version > TPAINT_VERSION {
            return Err(PaintError::TooNew { found: version });
        }
        if version == 0 {
            return Err(fmt("version 0 is not valid"));
        }
        let hlen = cur.u32().ok_or_else(|| fmt("file too short"))? as usize;
        let hjson = cur.take(hlen).ok_or_else(|| fmt("header is cut off"))?;
        let header: TpaintHeader =
            serde_json::from_slice(hjson).map_err(|e| fmt(&format!("header: {e}")))?;
        let clen = cur.u64().ok_or_else(|| fmt("block length missing"))?;
        let clen = usize::try_from(clen).map_err(|_| fmt("block length too large"))?;
        let packed = cur.take(clen).ok_or_else(|| fmt("block data is cut off"))?;
        if cur.at != bytes.len() {
            return Err(fmt("trailing bytes after block data"));
        }
        let mut layer = PaintLayer {
            background: header.background,
            strokes: header.strokes,
            bake: None,
        };
        layer.validate()?;
        if let Some(bh) = header.bake {
            let mut bake = SparseBake::new(bh.px, bh.block_px)?;
            if bh.blocks.len() > MAX_BAKE_BLOCKS {
                return Err(PaintError::TooLarge {
                    blocks: bh.blocks.len() as u64,
                });
            }
            let want = bh.blocks.len() as u64 * bake.block_len() as u64 * 4;
            if want > MAX_BAKE_BYTES {
                return Err(fmt("bake too large"));
            }
            let raw = if want == 0 {
                Vec::new()
            } else {
                // Check the frame's stated size before `decompress` allocates `want` bytes.
                if !matches!(zstd::zstd_safe::get_frame_content_size(packed), Ok(Some(n)) if n == want)
                {
                    return Err(fmt("block data does not match the bake header"));
                }
                zstd::bulk::decompress(packed, want as usize)
                    .map_err(|e| fmt(&format!("block data: {e}")))?
            };
            if raw.len() as u64 != want {
                return Err(fmt("block data has the wrong length"));
            }
            let n = bake.block_len();
            for (i, k) in bh.blocks.iter().enumerate() {
                let vals: Vec<f32> = raw[i * n * 4..(i + 1) * n * 4]
                    .chunks_exact(4)
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect();
                if bake.block(k[0], k[1]).is_some() {
                    return Err(fmt("a block is listed twice"));
                }
                bake.set_block(k[0], k[1], vals)?;
            }
            layer.bake = Some(bake);
        } else if !packed.is_empty() {
            return Err(fmt("block data without a bake"));
        }
        Ok(layer)
    }

    /// Writes a `.tpaint` file (temporary file, then rename).
    pub fn write_tpaint(&self, path: &Path) -> Result<(), PaintError> {
        let bytes = self.to_tpaint()?;
        crate::project::resources::write_atomic(path, &bytes)
            .map_err(|e| PaintError::Io(format!("{}: {e}", path.display())))
    }

    /// Reads a `.tpaint` file.
    pub fn read_tpaint(path: &Path) -> Result<Self, PaintError> {
        let bytes = crate::project::resources::read_capped(path, MAX_TPAINT_FILE_BYTES)
            .map_err(|e| PaintError::Io(format!("{}: {e}", path.display())))?;
        Self::from_tpaint(&bytes)
    }

    /// The layer as a document resource: `Resource::Bytes` named `paint.tpaint` holding the
    /// `.tpaint` bytes (the resource store recognises the extension).
    pub fn to_resource(&self) -> Result<Resource, PaintError> {
        Ok(Resource::Bytes {
            name: crate::project::resources::PAINT_RESOURCE_NAME.to_string(),
            bytes: self.to_tpaint()?.into(),
        })
    }

    /// Reads a layer from a resource made by [`PaintLayer::to_resource`].
    pub fn from_resource(r: &Resource) -> Result<Self, PaintError> {
        match r {
            Resource::Bytes { bytes, .. } => Self::from_tpaint(bytes),
            _ => Err(PaintError::Format("resource is not a paint layer".into())),
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        let s = self.take(4)?;
        Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64(&mut self) -> Option<u64> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Some(u64::from_le_bytes(a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::threads::EvalPool;
    use proptest::prelude::*;

    fn grid(px: f64, ix: i64, iy: i64, w: u32, h: u32) -> Region {
        Region::on_grid(px, ix, iy, w, h)
    }

    fn center(r: &Region, x: i64, y: i64) -> [f64; 2] {
        let c = r.pixel_center(x, y);
        [c.x, c.y]
    }

    #[test]
    fn coverage_formula() {
        assert_eq!(coverage(0.0, 0.5), 1.0);
        assert_eq!(coverage(0.5, 0.5), 1.0);
        assert_eq!(coverage(1.0, 0.5), 0.0);
        assert_eq!(coverage(2.0, 0.0), 0.0);
        assert_eq!(coverage(f64::NAN, 0.0), 0.0);
        // Midway between hardness 0.5 and 1: s = 0.5, smoothstep = 0.5.
        assert_eq!(coverage(0.75, 0.5), 0.5);
        // hardness 0: t = 0.25 -> s = 0.25 -> 1 - (0.0625 * 2.5) = 0.84375.
        assert_eq!(coverage(0.25, 0.0), 0.84375);
        // Hard disc.
        assert_eq!(coverage(0.999, 1.0), 1.0);
        assert_eq!(coverage(1.0, 1.0), 0.0);
    }

    #[test]
    fn ops_by_hand() {
        let bg = 0.25;
        assert_eq!(PaintOp::Paint.apply(0.0, 1.0, bg, 0.5), 0.5);
        assert_eq!(PaintOp::FlattenTo.apply(10.0, 2.0, bg, 0.25), 8.0);
        assert_eq!(PaintOp::Erase.apply(1.0, 9.0, bg, 1.0), 0.25);
        assert_eq!(PaintOp::Erase.apply(1.0, 9.0, bg, 0.5), 0.625);
        assert_eq!(PaintOp::Add.apply(0.5, 0.25, bg, 1.0), 0.75);
        assert_eq!(PaintOp::Add.apply(0.5, 0.25, bg, 0.5), 0.625);
        assert_eq!(PaintOp::Subtract.apply(0.5, 0.25, bg, 1.0), 0.25);
        assert_eq!(PaintOp::MaxWith.apply(0.5, 0.25, bg, 1.0), 0.5);
        assert_eq!(PaintOp::MaxWith.apply(0.25, 0.75, bg, 0.5), 0.5);
        assert_eq!(PaintOp::MinWith.apply(0.5, 0.25, bg, 1.0), 0.25);
        assert_eq!(PaintOp::MinWith.apply(0.25, 0.75, bg, 1.0), 0.25);
        for op in PaintOp::ALL {
            assert_eq!(op.apply(0.3, 0.7, bg, 0.0), 0.3, "{op:?} at a = 0");
        }
        assert_eq!(PaintOp::Paint.apply(0.3, 0.7, bg, 1.0), 0.7);
        assert_eq!(PaintOp::Paint.target(0.3, 0.7, bg), 0.7f32 as f64);
    }

    #[test]
    fn segment_distance_cases() {
        let a = DVec2::new(0.0, 0.0);
        let b = DVec2::new(10.0, 0.0);
        assert_eq!(segment_distance(DVec2::new(5.0, 3.0), a, b), 3.0);
        assert_eq!(segment_distance(DVec2::new(-3.0, 4.0), a, b), 5.0);
        assert_eq!(segment_distance(DVec2::new(13.0, 4.0), a, b), 5.0);
        assert_eq!(segment_distance(DVec2::new(3.0, 4.0), a, a), 5.0);
    }

    #[test]
    fn stroke_validation_and_geometry() {
        let s = Stroke::new(
            PaintOp::Paint,
            vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]],
            2.0,
        );
        assert!(s.validate(0).is_ok());
        assert_eq!(s.segment_count(), 2);
        let bb = s.bbox();
        assert_eq!(bb.min, DVec2::new(-2.0, -2.0));
        assert_eq!(bb.max, DVec2::new(12.0, 12.0));
        assert_eq!(s.segment_bbox(1).min, DVec2::new(8.0, -2.0));
        assert_eq!(s.distance(DVec2::new(5.0, 1.0)), 1.0);
        assert_eq!(s.distance(DVec2::new(11.0, 5.0)), 1.0);
        assert_eq!(s.coverage_at(DVec2::new(5.0, 0.5)), 1.0);
        assert_eq!(s.coverage_at(DVec2::new(5.0, 2.0)), 0.0);
        let d = Stroke::dab(PaintOp::Add, [1.0, 1.0], 1.0);
        assert_eq!(d.segment_count(), 1);
        assert_eq!(d.segment(0).0, d.segment(0).1);
        for bad in [
            Stroke::new(PaintOp::Paint, vec![], 1.0),
            Stroke::dab(PaintOp::Paint, [f64::NAN, 0.0], 1.0),
            Stroke::dab(PaintOp::Paint, [0.0, 0.0], 0.0),
            Stroke::dab(PaintOp::Paint, [0.0, 0.0], 1.0).hardness(1.5),
            Stroke::dab(PaintOp::Paint, [0.0, 0.0], 1.0).opacity(-0.1),
            Stroke::dab(PaintOp::Paint, [0.0, 0.0], 1.0).value(f32::INFINITY),
        ] {
            assert!(bad.validate(3).is_err(), "{bad:?}");
        }
        let mut l = PaintLayer::new();
        assert!(
            l.push(Stroke::dab(PaintOp::Paint, [0.0, 0.0], -1.0))
                .is_err()
        );
        assert!(l.is_empty());
    }

    #[test]
    fn bbox_index_queries_in_order() {
        let boxes: Vec<DRect> = (0..50)
            .map(|i| {
                let x = (i % 10) as f64 * 10.0;
                let y = (i / 10) as f64 * 10.0;
                DRect::new(DVec2::new(x, y), DVec2::new(x + 5.0, y + 5.0))
            })
            .collect();
        let idx = BBoxIndex::build(&boxes);
        assert_eq!(idx.len(), 50);
        let q = DRect::new(DVec2::new(8.0, 8.0), DVec2::new(21.0, 12.0));
        let brute: Vec<usize> = (0..50).filter(|&i| rects_touch(&boxes[i], &q)).collect();
        assert_eq!(idx.query(&q), brute);
        assert_eq!(idx.query(&q), vec![11, 12]);
        // Touching edges count.
        let edge = DRect::new(DVec2::new(5.0, 0.0), DVec2::new(5.0, 0.0));
        assert_eq!(idx.query(&edge), vec![0]);
        let far = DRect::new(DVec2::new(1e6, 1e6), DVec2::new(2e6, 2e6));
        assert!(idx.query(&far).is_empty());
        assert!(BBoxIndex::build(&[]).query(&q).is_empty());
        assert!(BBoxIndex::default().is_empty());
        assert_eq!(idx.bbox(0), Some(&boxes[0]));
    }

    proptest! {
        #[test]
        fn bbox_index_equals_brute_force(
            raw in proptest::collection::vec((-100.0f64..100.0, -100.0f64..100.0, 0.0f64..30.0, 0.0f64..30.0), 0..60),
            q in (-120.0f64..120.0, -120.0f64..120.0, 0.0f64..50.0, 0.0f64..50.0),
        ) {
            let boxes: Vec<DRect> = raw.iter().map(|&(x, y, w, h)| DRect::new(DVec2::new(x, y), DVec2::new(x + w, y + h))).collect();
            let idx = BBoxIndex::build(&boxes);
            let qr = DRect::new(DVec2::new(q.0, q.1), DVec2::new(q.0 + q.2, q.1 + q.3));
            let brute: Vec<usize> = (0..boxes.len()).filter(|&i| rects_touch(&boxes[i], &qr)).collect();
            prop_assert_eq!(idx.query(&qr), brute);
        }
    }

    #[test]
    fn hand_computed_dabs() {
        // 1 m pixels; pixel (x, y) has its centre at (x + 0.5, y + 0.5).
        let r = grid(1.0, 0, 0, 8, 8);
        let mut l = PaintLayer::new();
        // Hard dab of radius 2 at the centre of pixel (2, 2), half opacity, value 0.8.
        l.push(
            Stroke::dab(PaintOp::Paint, center(&r, 2, 2), 2.0)
                .hardness(1.0)
                .value(0.8)
                .opacity(0.5),
        )
        .unwrap();
        let f = l.render(r, FieldKind::Mask).unwrap();
        let v = |x, y| f.get(x, y, 0).unwrap();
        assert_eq!(v(2, 2), 0.4);
        assert_eq!(v(3, 2), 0.4); // distance 1
        assert_eq!(v(3, 3), 0.4); // distance sqrt 2 < 2
        assert_eq!(v(4, 2), 0.0); // distance 2 = radius: no coverage
        assert_eq!(v(7, 7), 0.0);
        // Soft dab (hardness 0, radius 4) adds 1 at pixel (6, 2): distance 0 -> 1; at (6, 3)
        // t = 0.25 -> coverage 0.84375.
        l.push(Stroke::dab(PaintOp::Add, center(&r, 6, 2), 4.0).hardness(0.0))
            .unwrap();
        let f = l.render(r, FieldKind::Scalar).unwrap();
        let v = |x, y| f.get(x, y, 0).unwrap();
        assert_eq!(v(6, 2), 1.0);
        assert_eq!(v(6, 3), 0.84375);
        // (3, 2): first dab 0.4, then Add with t = 0.75 -> s = 0.75 -> c = 1 - 0.5625 * 1.5
        let c = 1.0 - 0.5625 * 1.5;
        assert_eq!(v(3, 2), (0.4f32 as f64 + c) as f32);
        // Erase everything with a hard full stroke along row 2 back to the background.
        l.push(
            Stroke::new(
                PaintOp::Erase,
                vec![center(&r, 0, 2), center(&r, 7, 2)],
                0.5,
            )
            .hardness(1.0),
        )
        .unwrap();
        let f = l.render(r, FieldKind::Scalar).unwrap();
        for x in 0..8 {
            assert_eq!(f.get(x, 2, 0), Some(0.0));
        }
        assert_eq!(f.get(6, 3, 0), Some(0.84375));
        // A Mask clamps once, at the end: Add 5 then Subtract 4.5 gives 0.5, not 1 - 4.5 -> 0.
        let mut m = PaintLayer::new();
        m.push(
            Stroke::dab(PaintOp::Add, [4.0, 4.0], 3.0)
                .value(5.0)
                .hardness(1.0),
        )
        .unwrap();
        m.push(
            Stroke::dab(PaintOp::Subtract, [4.0, 4.0], 3.0)
                .value(4.5)
                .hardness(1.0),
        )
        .unwrap();
        let fm = m.render(r, FieldKind::Mask).unwrap();
        let fs = m.render(r, FieldKind::Scalar).unwrap();
        assert_eq!(fs.get(3, 3, 0), Some(0.5));
        assert_eq!(fm.get(3, 3, 0), Some(0.5)); // clamped once, at the end, not per stroke
    }

    #[test]
    fn polyline_segments_do_not_add_up() {
        let r = grid(1.0, 0, 0, 16, 4);
        let mut l = PaintLayer::new();
        // A stroke that runs back over itself: coverage is by minimum distance, once.
        l.push(
            Stroke::new(PaintOp::Add, vec![[1.0, 2.0], [14.0, 2.0], [1.0, 2.0]], 1.5)
                .hardness(1.0)
                .value(0.25),
        )
        .unwrap();
        let f = l.render(r, FieldKind::Scalar).unwrap();
        assert_eq!(f.get(7, 1, 0), Some(0.25));
        assert_eq!(f.get(7, 2, 0), Some(0.25));
    }

    #[test]
    fn max_min_and_order() {
        let r = grid(1.0, 0, 0, 4, 4);
        let mut l = PaintLayer::with_background(0.5);
        l.push(
            Stroke::dab(PaintOp::MaxWith, [2.0, 2.0], 10.0)
                .value(0.25)
                .hardness(1.0),
        )
        .unwrap();
        let f = l.render(r, FieldKind::Scalar).unwrap();
        assert!(f.data().iter().all(|&v| v == 0.5));
        l.push(
            Stroke::dab(PaintOp::MinWith, [2.0, 2.0], 10.0)
                .value(0.25)
                .hardness(1.0),
        )
        .unwrap();
        let f = l.render(r, FieldKind::Scalar).unwrap();
        assert!(f.data().iter().all(|&v| v == 0.25));
        // Order matters: Paint 1 then Erase gives the background; Erase then Paint gives 1.
        let mut a = PaintLayer::with_background(0.5);
        a.push(Stroke::dab(PaintOp::Paint, [2.0, 2.0], 10.0).hardness(1.0))
            .unwrap();
        a.push(Stroke::dab(PaintOp::Erase, [2.0, 2.0], 10.0).hardness(1.0))
            .unwrap();
        assert!(
            a.render(r, FieldKind::Scalar)
                .unwrap()
                .data()
                .iter()
                .all(|&v| v == 0.5)
        );
        let mut b = PaintLayer::with_background(0.5);
        b.push(Stroke::dab(PaintOp::Erase, [2.0, 2.0], 10.0).hardness(1.0))
            .unwrap();
        b.push(Stroke::dab(PaintOp::Paint, [2.0, 2.0], 10.0).hardness(1.0))
            .unwrap();
        assert!(
            b.render(r, FieldKind::Scalar)
                .unwrap()
                .data()
                .iter()
                .all(|&v| v == 1.0)
        );
        assert_eq!(b.pop().map(|s| s.op), Some(PaintOp::Paint));
        assert_eq!(b.len(), 1);
        b.clear_strokes();
        assert!(b.is_empty());
    }

    fn busy_layer(seed: u64) -> PaintLayer {
        let mut rng = crate::ops::hash::BlockRng::new(seed, 7, 0, 0);
        let mut l = PaintLayer::new();
        for i in 0..40 {
            let n = 1 + (rng.next_u32() % 5) as usize;
            let mut pts = Vec::new();
            for _ in 0..n {
                pts.push([
                    37.0 + (rng.next_unit() as f64) * 140.0,
                    -20.0 + (rng.next_unit() as f64) * 110.0,
                ]);
            }
            let op = PaintOp::ALL[i % PaintOp::ALL.len()];
            l.push(
                Stroke::new(op, pts, 2.0 + (rng.next_unit() as f64) * 15.0)
                    .hardness(rng.next_unit())
                    .value(rng.next_unit())
                    .opacity(0.2 + 0.8 * rng.next_unit()),
            )
            .unwrap();
        }
        l
    }

    #[test]
    fn tiles_equal_whole_bit_exact() {
        let l = busy_layer(11);
        // Odd offset and size; 0.75 m pixels.
        let whole = grid(0.75, 37, -29, 211, 150);
        let f = l.render(whole, FieldKind::Mask).unwrap();
        assert!(f.all_finite());
        assert!(f.min_max(0).is_some_and(|(lo, hi)| lo < hi));
        let xs = [0u32, 70, 141, 211];
        let ys = [0u32, 33, 99, 150];
        for j in 0..3 {
            for i in 0..3 {
                let t = grid(
                    0.75,
                    37 + xs[i] as i64,
                    -29 + ys[j] as i64,
                    xs[i + 1] - xs[i],
                    ys[j + 1] - ys[j],
                );
                let tile = l.render(t, FieldKind::Mask).unwrap();
                let expect = f.crop(&t).unwrap();
                assert!(tile.bits_eq(&expect), "tile {i},{j}");
            }
        }
    }

    #[test]
    fn same_bits_for_every_thread_count() {
        let l = busy_layer(3);
        let r = grid(0.5, 70, -40, 300, 230);
        let one = EvalPool::new("terrane-eval", 1, 0)
            .unwrap()
            .install(|| l.render(r, FieldKind::Scalar).unwrap());
        let three = EvalPool::new("terrane-eval", 3, 0)
            .unwrap()
            .install(|| l.render(r, FieldKind::Scalar).unwrap());
        assert!(one.bits_eq(&three));
    }

    #[test]
    fn render_rejects_bad_requests() {
        let l = PaintLayer::new();
        assert!(l.render(grid(1.0, 0, 0, 4, 4), FieldKind::Color).is_err());
        assert!(l.render(grid(1.0, 0, 0, 0, 4), FieldKind::Mask).is_err());
        let mut v = Field::new(FieldKind::Vector2, grid(1.0, 0, 0, 2, 2));
        assert!(l.render_into(&mut v).is_err());
        let bad = PaintLayer::with_background(f32::NAN);
        assert!(bad.render(grid(1.0, 0, 0, 2, 2), FieldKind::Mask).is_err());
    }

    #[test]
    fn bake_plus_later_strokes_equals_strokes_only() {
        let all = busy_layer(5);
        let (first, later) = all.strokes().split_at(25);
        let mut baked = PaintLayer::new();
        for s in first {
            baked.push(s.clone()).unwrap();
        }
        baked.flatten(0.75).unwrap();
        assert_eq!(baked.len(), 0);
        let bake = baked.bake().unwrap();
        assert!(bake.block_count() > 0);
        for s in later {
            baked.push(s.clone()).unwrap();
        }
        // At the bake's pixel size, on tiles with odd offsets: within 1/255 (in fact equal).
        for (ix, iy, w, h) in [(37, -29, 211, 150), (100, 3, 17, 64), (-5, -60, 90, 40)] {
            let r = grid(0.75, ix, iy, w, h);
            for kind in [FieldKind::Mask, FieldKind::Scalar] {
                let a = all.render(r, kind).unwrap();
                let b = baked.render(r, kind).unwrap();
                let worst = a
                    .data()
                    .iter()
                    .zip(b.data())
                    .map(|(x, y)| (x - y).abs())
                    .fold(0.0f32, f32::max);
                assert!(worst <= 1.0 / 255.0, "{kind:?} worst {worst}");
                assert!(a.bits_eq(&b), "{kind:?}");
            }
        }
        // Flattening again (bake over bake) keeps the result.
        let r = grid(0.75, 37, -29, 211, 150);
        let before = baked.render(r, FieldKind::Scalar).unwrap();
        baked.flatten(0.75).unwrap();
        assert!(baked.render(r, FieldKind::Scalar).unwrap().bits_eq(&before));
    }

    #[test]
    fn bake_sampled_at_other_pixel_sizes() {
        // Bilinear reading of the bake at another pixel size: a smooth stroke stays close.
        let mut l = PaintLayer::new();
        l.push(Stroke::new(PaintOp::Paint, vec![[10.0, 30.0], [60.0, 35.0]], 12.0).hardness(0.0))
            .unwrap();
        let mut b = l.clone();
        b.flatten(0.5).unwrap();
        let r = grid(1.0, 0, 0, 80, 70);
        let a = l.render(r, FieldKind::Mask).unwrap();
        let c = b.render(r, FieldKind::Mask).unwrap();
        let worst = a
            .data()
            .iter()
            .zip(c.data())
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(worst <= 1.0 / 255.0, "worst {worst}");
    }

    #[test]
    fn sparse_bake_basics() {
        assert!(SparseBake::new(0.0, 64).is_err());
        assert!(SparseBake::new(1.0, 0).is_err());
        let mut b = SparseBake::new(2.0, 2).unwrap();
        assert!(b.set_block(0, 0, vec![1.0; 3]).is_err());
        assert!(b.set_block(0, 0, vec![f32::NAN; 4]).is_err());
        b.set_block(-1, 0, vec![1.0, 2.0, 3.0, 4.0]).unwrap();
        assert_eq!(b.block_count(), 1);
        assert_eq!(b.bytes(), 16);
        assert_eq!(b.value_at_index(-2, 0, 9.0), 1.0);
        assert_eq!(b.value_at_index(-1, 1, 9.0), 4.0);
        assert_eq!(b.value_at_index(0, 0, 9.0), 9.0);
        assert_eq!(b.block(-1, 0), Some(&[1.0, 2.0, 3.0, 4.0][..]));
        let rr = b.rect().unwrap();
        assert_eq!(rr.min, DVec2::new(-4.0, 0.0));
        assert_eq!(rr.max, DVec2::new(0.0, 4.0));
        // Bilinear: halfway between pixel centres (-2, 0) and (-1, 0) at x = -2.0 m world.
        assert_eq!(b.sample(DVec2::new(-2.0, 1.0), 9.0), 1.5);
        assert_eq!(b.sample(DVec2::new(-3.0, 1.0), 9.0), 1.0);
        assert!(b.remove_block(-1, 0));
        assert!(b.rect().is_none());
        assert_eq!(b.blocks().count(), 0);
        assert_eq!(b.px(), 2.0);
        assert_eq!(b.block_px(), 2);
    }

    #[test]
    fn bake_skips_background_blocks_and_has_bounds() {
        let mut l = PaintLayer::new();
        assert!(l.bounds().is_none());
        l.push(Stroke::dab(PaintOp::Paint, [10.0, 10.0], 3.0))
            .unwrap();
        let bb = l.bounds().unwrap();
        assert_eq!(bb.min, DVec2::new(7.0, 7.0));
        let bake = l.baked(1.0, 64).unwrap();
        assert_eq!(bake.block_count(), 1);
        // A stroke that changes nothing (Erase on an empty layer) gives an empty bake.
        let mut e = PaintLayer::new();
        e.push(Stroke::dab(PaintOp::Erase, [10.0, 10.0], 3.0))
            .unwrap();
        assert_eq!(e.baked(1.0, 64).unwrap().block_count(), 0);
        // Huge strokes at a fine pixel size are refused, not allocated.
        let mut h = PaintLayer::new();
        h.push(Stroke::dab(PaintOp::Paint, [0.0, 0.0], 1e6))
            .unwrap();
        assert!(matches!(
            h.baked(0.01, 64),
            Err(PaintError::TooLarge { .. })
        ));
        l.flatten(1.0).unwrap();
        assert!(l.bounds().is_some());
        assert!(!l.is_empty());
        l.set_bake(None);
        assert!(l.is_empty());
    }

    #[test]
    fn tpaint_round_trip_bit_exact() {
        let mut l = busy_layer(9);
        l.background = 0.1;
        let bytes = l.to_tpaint().unwrap();
        assert_eq!(&bytes[..8], TPAINT_MAGIC);
        let back = PaintLayer::from_tpaint(&bytes).unwrap();
        assert_eq!(back, l);
        // With a bake and later strokes.
        l.flatten(0.75).unwrap();
        l.push(Stroke::dab(PaintOp::Add, [50.0, 50.0], 4.0).value(0.123_456_79))
            .unwrap();
        let bytes = l.to_tpaint().unwrap();
        let back = PaintLayer::from_tpaint(&bytes).unwrap();
        assert_eq!(back, l);
        let r = grid(0.75, 37, -29, 211, 150);
        assert!(
            back.render(r, FieldKind::Mask)
                .unwrap()
                .bits_eq(&l.render(r, FieldKind::Mask).unwrap())
        );
        // Resource form.
        let res = l.to_resource().unwrap();
        assert!(matches!(&res, Resource::Bytes { name, .. } if name.ends_with(".tpaint")));
        assert_eq!(PaintLayer::from_resource(&res).unwrap(), l);
        assert!(PaintLayer::from_resource(&Resource::Text("x".into())).is_err());
    }

    #[test]
    fn tpaint_rejects_bad_bytes_without_panic() {
        let mut l = busy_layer(2);
        l.flatten(1.0).unwrap();
        let good = l.to_tpaint().unwrap();
        // Every truncation is an error.
        for n in [0, 4, 8, 11, 15, 20, good.len() / 2, good.len() - 1] {
            assert!(PaintLayer::from_tpaint(&good[..n]).is_err(), "cut at {n}");
        }
        // Trailing bytes.
        let mut t = good.clone();
        t.push(0);
        assert!(PaintLayer::from_tpaint(&t).is_err());
        // Bad magic, newer version, version 0.
        let mut m = good.clone();
        m[0] = b'X';
        assert!(PaintLayer::from_tpaint(&m).is_err());
        let mut v = good.clone();
        v[8..12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(
            PaintLayer::from_tpaint(&v),
            Err(PaintError::TooNew { found: 2 })
        );
        v[8..12].copy_from_slice(&0u32.to_le_bytes());
        assert!(PaintLayer::from_tpaint(&v).is_err());
        // A huge declared header length.
        let mut h = good.clone();
        h[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(PaintLayer::from_tpaint(&h).is_err());
        // Garbage block data.
        let hlen = u32::from_le_bytes([good[12], good[13], good[14], good[15]]) as usize;
        let mut g = good.clone();
        let at = 16 + hlen + 8;
        for b in &mut g[at..] {
            *b = 0x55;
        }
        assert!(PaintLayer::from_tpaint(&g).is_err());
        // A stroke that breaks the rules inside a well-formed file.
        let mut bad = PaintLayer::new();
        bad.strokes
            .push(Stroke::dab(PaintOp::Paint, [0.0, 0.0], -1.0));
        let bytes = bad.to_tpaint().unwrap();
        assert!(matches!(
            PaintLayer::from_tpaint(&bytes),
            Err(PaintError::BadStroke { .. })
        ));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
            let _ = PaintLayer::from_tpaint(&bytes);
            let mut with_magic = TPAINT_MAGIC.to_vec();
            with_magic.extend_from_slice(&1u32.to_le_bytes());
            with_magic.extend_from_slice(&bytes);
            let _ = PaintLayer::from_tpaint(&with_magic);
        }

        #[test]
        fn floats_round_trip(v in any::<f32>().prop_filter("finite", |v| v.is_finite()),
                             x in -1e7f64..1e7, r in 1e-3f64..1e4) {
            let mut l = PaintLayer::with_background(v);
            l.push(Stroke::dab(PaintOp::Add, [x, -x], r).value(v)).unwrap();
            let back = PaintLayer::from_tpaint(&l.to_tpaint().unwrap()).unwrap();
            prop_assert_eq!(back.background.to_bits(), v.to_bits());
            prop_assert_eq!(back.strokes()[0].points[0][0].to_bits(), x.to_bits());
            prop_assert_eq!(back.strokes()[0].radius.to_bits(), r.to_bits());
        }
    }

    #[test]
    fn tpaint_file_io() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("layer.tpaint");
        let l = busy_layer(4);
        l.write_tpaint(&p).unwrap();
        assert_eq!(PaintLayer::read_tpaint(&p).unwrap(), l);
        assert!(matches!(
            PaintLayer::read_tpaint(&dir.path().join("missing.tpaint")),
            Err(PaintError::Io(_))
        ));
        let e: NodeError = PaintError::Io("x".into()).into();
        assert_eq!(e, NodeError::Io("x".into()));
        let e: NodeError = PaintError::Bad("y".into()).into();
        assert!(matches!(e, NodeError::Failed(_)));
    }
}
