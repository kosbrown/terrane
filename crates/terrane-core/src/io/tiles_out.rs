//! Tiled export (plan 5 "Formats" and "Tile sets", package B3): writes a large raster from a
//! [`FieldSource`] (a level of the tile store, or a field in memory) as a tile set or as one file.
//!
//! Owner: B3.
//!
//! - **Tile sets** ([`export_tile_set`]): a [`TileGrid`] of any tile size (2^n + 1 sizes
//!   included), with `shared_edge` (neighbours repeat their border row and column) and `y_up`
//!   (rows counted from the south). File names come from a [`NamingTemplate`] with the tokens
//!   `{name} {channel} {x} {y} {row} {col} {lod}`; [`NamingPreset`] lists tested patterns.
//!   Every format of [`ExportFormat`] can be a tile.
//! - **Single files** ([`export_single_file`]) up to the cap of the format: PNG is streamed by
//!   bands of rows; TIFF (BigTIFF above [`BIGTIFF_ABOVE`] bytes) and raw r16/r32 are written at
//!   file offsets, block by block in any order, so the file is sparse until a block arrives
//!   ([`OffsetFile`]); OpenEXR and WebP are encoded whole.
//! - **Manifest**: every file (and raw sidecar) goes into the [`ExportManifest`] with its blake3;
//!   tiles carry their placement in `meta`, the set its grid in `info`.
//!
//! The TIFF writer is ours (TIFF 6.0, Adobe 1992, uncompressed strips; BigTIFF as in the
//! libtiff BigTIFF format note, 64-bit offsets): strips at fixed offsets are what make writes in
//! any order possible, which a sequential encoder cannot do.
//!
//! Threads (plan 2.9): the export functions run on a coordinating thread that is not a pool job.
//! Reads and encoding run in the evaluation pool (`pool.install` and `ops::par::map_chunks`, one
//! tile or block per chunk); every file write is a job on the IO threads; the coordinator waits
//! for old writes when more than [`WRITE_WINDOW_BYTES`] are queued. No codec starts a thread.
//! File bytes never depend on the thread count.

use crate::eval::threads::{EvalPool, IoThreads, IoTicket};
use crate::field::Field;
use crate::io::common::{
    IoError, IoResult, MAX_PNG_PX, MAX_TIFF_PX, MAX_WEBP_PX, Norm, check_size, write_file_atomic,
};
pub use crate::io::image_out::BIGTIFF_ABOVE;
use crate::io::image_out::{
    ExrPrecision, FieldEncoding, PngLayout, PngRowWriter, encode_field, f32_from_field,
    rgba8_from_field, u8_from_field, u16_from_field,
};
use crate::io::manifest::ExportManifest;
use crate::io::raw::{RawFormat, RawSidecar, sidecar_path};
use crate::ops::par;
use crate::ops::resample::Filter;
use crate::region::Region;
use crate::tile::store::TileStore;
use serde_json::json;
use std::collections::{HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Largest single OpenEXR export in pixels per side (plan 5, format table).
pub const MAX_EXR_PX: u32 = 16_384;
/// Edge of the blocks a single offset file is written in, when the source has no preference
/// (the tile edge of the store is the usual preference).
pub const DEFAULT_BLOCK_PX: u32 = 1024;
/// Pixels read and encoded per round of pool jobs: bounds the memory of one round (at most
/// 32 Mi pixels, 512 MiB for four f32 channels) while giving every pool thread work.
const BATCH_PIXELS: u64 = 1 << 25;
/// Bytes that may wait for the IO threads before the coordinator waits for the oldest write.
pub const WRITE_WINDOW_BYTES: u64 = 512 << 20;
/// Target size of one TIFF strip: big enough for few strips, small enough for readers that load
/// one strip at a time.
const TIFF_STRIP_BYTES: u64 = 256 << 10;
/// The template tokens (plan 5, "Tile sets").
pub const NAMING_TOKENS: [&str; 7] = [
    "{name}",
    "{channel}",
    "{x}",
    "{y}",
    "{row}",
    "{col}",
    "{lod}",
];

// ---- samples and formats ----

/// How the values of a field become the samples of a TIFF or raw file (little endian, rows north
/// first). Quantisation is the one of [`crate::io::image_out`], so tiles, single files and direct
/// exports give the same samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Samples {
    /// Channel 0, 8-bit through `norm`, ordered dither at world pixels when `dither` is set.
    U8 { norm: Norm, dither: bool },
    /// Channel 0, 16-bit through `norm`.
    U16 { norm: Norm },
    /// Channel 0 as stored.
    F32,
    /// A colour field as 8-bit sRGB RGBA.
    Rgba8 { dither: bool },
}

impl Samples {
    /// Bytes of one pixel.
    pub fn bytes_per_px(self) -> u64 {
        match self {
            Self::U8 { .. } => 1,
            Self::U16 { .. } => 2,
            Self::F32 | Self::Rgba8 { .. } => 4,
        }
    }

    fn samples_per_px(self) -> u16 {
        match self {
            Self::Rgba8 { .. } => 4,
            _ => 1,
        }
    }

    fn bits_per_sample(self) -> u16 {
        match self {
            Self::U8 { .. } | Self::Rgba8 { .. } => 8,
            Self::U16 { .. } => 16,
            Self::F32 => 32,
        }
    }

    /// The pixels of `f` as file bytes, rows north first.
    pub fn encode(self, f: &Field) -> IoResult<Vec<u8>> {
        Ok(match self {
            Self::U8 { norm, dither } => u8_from_field(f, 0, norm, dither)?,
            Self::U16 { norm } => u16_from_field(f, 0, norm)?
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect(),
            Self::F32 => f32_from_field(f, 0)?
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .collect(),
            Self::Rgba8 { dither } => rgba8_from_field(f, dither)?,
        })
    }
}

/// The file format of an export (the typed form of the Output node's format and depth).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExportFormat {
    /// 16-bit grey PNG of channel 0.
    Png16 { norm: Norm },
    /// 8-bit grey PNG of channel 0.
    Png8 { norm: Norm, dither: bool },
    /// 8-bit RGBA PNG of a colour field.
    PngRgba8 { dither: bool },
    /// Lossless 8-bit RGBA WebP of a colour or mask field (never height, plan 5).
    WebP { dither: bool },
    /// OpenEXR with every channel.
    Exr { precision: ExrPrecision },
    /// Uncompressed strip TIFF; BigTIFF above [`BIGTIFF_ABOVE`] bytes.
    Tiff(Samples),
    /// Raw r16 / r32 with a JSON sidecar; r16 maps `norm` onto 0..65535.
    Raw { format: RawFormat, norm: Norm },
}

impl ExportFormat {
    /// The file name extension.
    pub fn extension(&self) -> &'static str {
        match self {
            Self::Png16 { .. } | Self::Png8 { .. } | Self::PngRgba8 { .. } => "png",
            Self::WebP { .. } => "webp",
            Self::Exr { .. } => "exr",
            Self::Tiff(_) => "tif",
            Self::Raw { format, .. } => format.extension(),
        }
    }

    /// The format name written into the manifest.
    pub fn manifest_name(&self) -> &'static str {
        match self {
            Self::Tiff(_) => "tiff",
            _ => self.extension(),
        }
    }

    /// The largest single file in pixels per side, `None` for raw (no cap).
    pub fn single_file_cap(&self) -> Option<u32> {
        match self {
            Self::Png16 { .. } | Self::Png8 { .. } | Self::PngRgba8 { .. } => Some(MAX_PNG_PX),
            Self::WebP { .. } => Some(MAX_WEBP_PX),
            Self::Exr { .. } => Some(MAX_EXR_PX),
            Self::Tiff(_) => Some(MAX_TIFF_PX),
            Self::Raw { .. } => None,
        }
    }

    /// The samples of the formats written at file offsets (TIFF and raw).
    fn offset_samples(&self) -> Option<Samples> {
        match *self {
            Self::Tiff(s) => Some(s),
            Self::Raw { format, norm } => Some(raw_samples(format, norm)),
            _ => None,
        }
    }

    /// The encoding of the formats [`encode_field`] writes whole (PNG, WebP, OpenEXR).
    fn field_encoding(&self) -> Option<FieldEncoding> {
        match *self {
            Self::Png16 { norm } => Some(FieldEncoding::Png16 { norm }),
            Self::Png8 { norm, dither } => Some(FieldEncoding::Png8 { norm, dither }),
            Self::PngRgba8 { dither } => Some(FieldEncoding::PngRgba8 { dither }),
            Self::WebP { dither } => Some(FieldEncoding::WebP { dither }),
            Self::Exr { precision } => Some(FieldEncoding::Exr { precision }),
            Self::Tiff(_) | Self::Raw { .. } => None,
        }
    }

    /// The bytes of one whole file holding `f` (a tile, or a small single file).
    pub fn encode_file(&self, f: &Field) -> IoResult<Vec<u8>> {
        if let Some(enc) = self.field_encoding() {
            return encode_field(f, enc);
        }
        match *self {
            Self::Tiff(s) => {
                let layout = TiffLayout::new(f.w(), f.h(), s)?;
                let mut bytes = layout.header;
                bytes.extend_from_slice(&s.encode(f)?);
                Ok(bytes)
            }
            Self::Raw { format, norm } => raw_samples(format, norm).encode(f),
            _ => Err(IoError::Invalid(format!("no encoder for {self:?}"))),
        }
    }

    /// The raw sidecar of a file holding `region`, `None` for other formats.
    fn raw_sidecar(&self, region: &Region) -> Option<RawSidecar> {
        let Self::Raw { format, norm } = *self else {
            return None;
        };
        let mut side = RawSidecar::new(format, region.w, region.h, norm.lo, norm.hi);
        side.px_m = Some(region.px);
        side.origin_px = Some(region.world_px());
        Some(side)
    }
}

fn raw_samples(format: RawFormat, norm: Norm) -> Samples {
    match format {
        RawFormat::R16 => Samples::U16 { norm },
        RawFormat::R32 => Samples::F32,
    }
}

// ---- sources ----

/// Where the pixels of an export come from. `read` is called inside the evaluation pool, for
/// regions on the grid of [`FieldSource::extent`] and inside it.
pub trait FieldSource: Sync {
    /// The region exported (every pixel of it).
    fn extent(&self) -> Region;
    /// The pixels of `region`.
    fn read(&self, region: Region) -> IoResult<Field>;
    /// The block edge that reads cheapest (blocks are cut from the south-west corner).
    fn block_px(&self) -> u32 {
        DEFAULT_BLOCK_PX
    }
    /// The pyramid level the pixels come from (the `{lod}` token).
    fn lod(&self) -> u8 {
        0
    }
}

/// A field in memory is its own source (direct builds).
impl FieldSource for Field {
    fn extent(&self) -> Region {
        self.region
    }

    fn read(&self, region: Region) -> IoResult<Field> {
        self.crop(&region)
            .map_err(|e| IoError::Invalid(e.to_string()))
    }
}

/// One layer of a tile store at one pyramid level, optionally a part of it.
#[derive(Clone, Debug)]
pub struct StoreSource<'a> {
    store: &'a TileStore,
    layer: String,
    lod: u8,
    region: Region,
}

impl<'a> StoreSource<'a> {
    /// The whole extent of `layer` at level `lod`.
    pub fn new(store: &'a TileStore, layer: &str, lod: u8) -> IoResult<Self> {
        store.layer_id(layer).map_err(store_err)?;
        let m = store.manifest();
        if lod >= m.lods {
            return Err(IoError::Invalid(format!(
                "the tile store has {} levels, level {lod} asked",
                m.lods
            )));
        }
        Ok(Self {
            store,
            layer: layer.to_string(),
            lod,
            region: m.region(lod),
        })
    }

    /// Only `region` (on the level's grid, inside the store) is exported.
    pub fn with_region(mut self, region: Region) -> IoResult<Self> {
        if !self.region.contains_region(&region) || region.is_empty() {
            return Err(IoError::Invalid(format!(
                "export region {region:?} is not inside level {} of the tile store {:?}",
                self.lod, self.region
            )));
        }
        self.region = region;
        Ok(self)
    }
}

impl FieldSource for StoreSource<'_> {
    fn extent(&self) -> Region {
        self.region
    }

    fn read(&self, region: Region) -> IoResult<Field> {
        // On the level grid and inside the store the filter is never used: tiles are stitched.
        self.store
            .read_region(&self.layer, region, Filter::Area)
            .map_err(store_err)
    }

    fn block_px(&self) -> u32 {
        self.store.manifest().tile_px
    }

    fn lod(&self) -> u8 {
        self.lod
    }
}

fn store_err(e: crate::tile::store::TileError) -> IoError {
    IoError::format("tile store", e)
}

/// The threads an export uses (plan 2.9).
#[derive(Clone, Copy, Debug)]
pub struct ExportThreads<'a> {
    pub pool: &'a EvalPool,
    pub io: &'a IoThreads,
}

/// What an export wrote.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExportReport {
    /// Files written (raw sidecars included).
    pub files: u64,
    /// Bytes written (the full length of offset files, sparse parts included).
    pub bytes: u64,
}

// ---- naming ----

/// The values of the naming tokens for one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileName<'a> {
    /// `{name}`: the base name of the output.
    pub name: &'a str,
    /// `{channel}`: the layer written (for example `height`).
    pub channel: &'a str,
    /// `{x}` and `{col}`: the tile column, 0 in the west.
    pub x: u32,
    /// `{y}` and `{row}`: the tile row, 0 in the north (in the south with `y_up`).
    pub y: u32,
    /// `{lod}`: the pyramid level.
    pub lod: u8,
}

/// A checked file name template: known tokens only, no folders, not empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamingTemplate(String);

impl NamingTemplate {
    /// Checks `template`.
    pub fn parse(template: &str) -> IoResult<Self> {
        let t = template.trim();
        if t.is_empty() {
            return Err(IoError::Invalid("the naming pattern is empty".into()));
        }
        if t.contains('/') || t.contains('\\') || t.contains("..") {
            return Err(IoError::Invalid(format!(
                "the naming pattern `{t}` must not contain folders"
            )));
        }
        let rest = NAMING_TOKENS
            .iter()
            .fold(t.to_string(), |s, tok| s.replace(tok, ""));
        if rest.contains('{') || rest.contains('}') {
            return Err(IoError::Invalid(format!(
                "the naming pattern `{t}` has an unknown token; use {}",
                NAMING_TOKENS.join(" ")
            )));
        }
        Ok(Self(t.to_string()))
    }

    /// The template text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The file stem (no extension) of one file.
    pub fn render(&self, n: &TileName<'_>) -> String {
        self.0
            .replace("{name}", n.name)
            .replace("{channel}", n.channel)
            .replace("{x}", &n.x.to_string())
            .replace("{y}", &n.y.to_string())
            .replace("{row}", &n.y.to_string())
            .replace("{col}", &n.x.to_string())
            .replace("{lod}", &n.lod.to_string())
    }
}

/// Tested naming patterns for tile sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamingPreset {
    /// `{name}_{x}_{y}`: the Output node's default for tiles.
    XY,
    /// `{name}_x{x}_y{y}`: the `_x0_y0` suffix that tiled heightmap importers of game engines
    /// read.
    XYPrefixed,
    /// `{name}_{row}_{col}`: matrix order.
    RowCol,
    /// `{name}_{channel}_{lod}_{x}_{y}`: several layers and levels in one folder.
    ChannelLodXY,
}

impl NamingPreset {
    /// Every preset.
    pub const ALL: [NamingPreset; 4] =
        [Self::XY, Self::XYPrefixed, Self::RowCol, Self::ChannelLodXY];

    /// The template text.
    pub fn pattern(self) -> &'static str {
        match self {
            Self::XY => "{name}_{x}_{y}",
            Self::XYPrefixed => "{name}_x{x}_y{y}",
            Self::RowCol => "{name}_{row}_{col}",
            Self::ChannelLodXY => "{name}_{channel}_{lod}_{x}_{y}",
        }
    }

    /// The checked template.
    pub fn template(self) -> NamingTemplate {
        NamingTemplate(self.pattern().to_string())
    }
}

// ---- tile grid ----

/// A rectangle of the exported image in file pixels (column `x0` from the west, row `y0` from
/// the north).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x0: u32,
    pub y0: u32,
    pub w: u32,
    pub h: u32,
}

impl PixelRect {
    /// The world region of this rectangle inside `extent` (whose row 0 is in the south).
    pub fn region_in(&self, extent: &Region) -> Region {
        let [ix, iy] = extent.world_px();
        let south = extent.h - (self.y0 + self.h);
        Region::on_grid(
            extent.px,
            ix + self.x0 as i64,
            iy + south as i64,
            self.w,
            self.h,
        )
    }

    /// The rectangle of `region` inside `extent` (same grid, inside).
    pub fn of_region(region: &Region, extent: &Region) -> Option<Self> {
        let [dx, dy] = extent.offset_of(region)?;
        Some(Self {
            x0: dx,
            y0: extent.h - (dy + region.h),
            w: region.w,
            h: region.h,
        })
    }

    fn pixels(&self) -> u64 {
        self.w as u64 * self.h as u64
    }
}

/// One tile of a [`TileGrid`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    /// Column, 0 in the west (`{x}`, `{col}`).
    pub col: u32,
    /// Row as named (`{y}`, `{row}`): 0 in the north, or in the south with `y_up`.
    pub row: u32,
    /// The pixels of the tile.
    pub rect: PixelRect,
}

/// The cut of a `width x height` image into tiles of `tile_px`. With `shared_edge` tiles start
/// every `tile_px - 1` pixels, so neighbours share their border row and column (a 4097 image
/// gives 4 x 4 tiles of 1025). Edge tiles are cut at the image border (they can be smaller).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileGrid {
    pub width: u32,
    pub height: u32,
    pub tile_px: u32,
    pub shared_edge: bool,
    pub y_up: bool,
}

impl TileGrid {
    /// Checks the sizes (a shared edge needs tiles of at least 2 pixels).
    pub fn new(
        width: u32,
        height: u32,
        tile_px: u32,
        shared_edge: bool,
        y_up: bool,
    ) -> IoResult<Self> {
        let min_tile = if shared_edge { 2 } else { 1 };
        if width == 0 || height == 0 || tile_px < min_tile {
            return Err(IoError::Invalid(format!(
                "cannot cut {width} x {height} pixels into tiles of {tile_px}"
            )));
        }
        Ok(Self {
            width,
            height,
            tile_px,
            shared_edge,
            y_up,
        })
    }

    /// Pixels from the start of one tile to the start of the next.
    pub fn step(&self) -> u32 {
        self.tile_px - u32::from(self.shared_edge)
    }

    /// Number of tile columns.
    pub fn cols(&self) -> u32 {
        self.count(self.width)
    }

    /// Number of tile rows.
    pub fn rows(&self) -> u32 {
        self.count(self.height)
    }

    /// Tiles along `n` pixels: the last one starts before `n - tile_px + step`, so every tile
    /// has pixels of its own.
    fn count(&self, n: u32) -> u32 {
        if n <= self.tile_px {
            1
        } else {
            1 + (n - self.tile_px).div_ceil(self.step())
        }
    }

    /// The tile at column `col` and file row `row_from_north`.
    pub fn tile(&self, col: u32, row_from_north: u32) -> Tile {
        let x0 = col * self.step();
        let y0 = row_from_north * self.step();
        let row = if self.y_up {
            self.rows() - 1 - row_from_north
        } else {
            row_from_north
        };
        Tile {
            col,
            row,
            rect: PixelRect {
                x0,
                y0,
                w: self.tile_px.min(self.width - x0),
                h: self.tile_px.min(self.height - y0),
            },
        }
    }

    /// Every tile, rows from the north, columns from the west.
    pub fn tiles(&self) -> Vec<Tile> {
        (0..self.rows())
            .flat_map(|r| (0..self.cols()).map(move |c| self.tile(c, r)))
            .collect()
    }
}

// ---- tile sets ----

/// How a tile set is written.
#[derive(Clone, Debug, PartialEq)]
pub struct TileSetSpec {
    /// `{name}`.
    pub name: String,
    /// `{channel}`.
    pub channel: String,
    pub naming: NamingTemplate,
    pub tile_px: u32,
    pub shared_edge: bool,
    pub y_up: bool,
    pub format: ExportFormat,
}

impl TileSetSpec {
    /// The file name (with extension) of `tile` exported from level `lod`.
    pub fn file_name(&self, tile: &Tile, lod: u8) -> String {
        let stem = self.naming.render(&TileName {
            name: &self.name,
            channel: &self.channel,
            x: tile.col,
            y: tile.row,
            lod,
        });
        format!("{stem}.{}", self.format.extension())
    }
}

/// Writes `src` as a tile set into `dir` (created if missing) and lists every file in `manifest`
/// with its placement (`meta`: `col`, `row`, `x`, `y`, `w`, `h` in file pixels, `y` from the
/// north) and the grid in `info["tile_set/<name>"]`. Refuses a pattern that names two tiles
/// alike. Call from a thread that is not a pool job.
pub fn export_tile_set<S: FieldSource + ?Sized>(
    src: &S,
    spec: &TileSetSpec,
    dir: &Path,
    threads: ExportThreads<'_>,
    manifest: &mut ExportManifest,
) -> IoResult<ExportReport> {
    let extent = src.extent();
    let grid = TileGrid::new(
        extent.w,
        extent.h,
        spec.tile_px,
        spec.shared_edge,
        spec.y_up,
    )?;
    let tiles = grid.tiles();
    let names = unique_tile_names(spec, &tiles, src.lod())?;
    let named: Vec<(Tile, String)> = tiles.into_iter().zip(names).collect();
    std::fs::create_dir_all(dir).map_err(|e| IoError::os(dir, &e))?;
    let mut writes = WriteQueue::new(threads.io);
    let mut report = ExportReport::default();
    for batch in batches(&named, |(t, _)| t.rect.pixels()) {
        let encoded = threads.pool.install(|| {
            par::map_chunks(batch.len(), 1, |r| {
                encode_tile(src, spec, &extent, &batch[r.start].0)
            })
        });
        for ((tile, tile_rel), files) in batch.iter().zip(encoded) {
            for file in files?.into_iter().flatten() {
                let rel = file.rel_for(tile_rel);
                let entry = manifest.add_bytes(&rel, file.format, &file.bytes)?;
                entry.meta = tile_meta(tile);
                report.files += 1;
                report.bytes += file.bytes.len() as u64;
                let path = dir.join(&rel);
                writes.submit(file.bytes.len() as u64, move || {
                    write_file_atomic(&path, &file.bytes)
                })?;
            }
        }
    }
    writes.finish()?;
    manifest.info.insert(
        format!("tile_set/{}", spec.name),
        tile_set_info(spec, &grid),
    );
    Ok(report)
}

/// Checks before a build that a tile set of `width` x `height` pixels can be cut and that each
/// tile gets its own name. A set of one row needs no `{y}`, and a set of one tile no position.
pub fn check_tile_names(spec: &TileSetSpec, width: u32, height: u32) -> IoResult<()> {
    let grid = TileGrid::new(width, height, spec.tile_px, spec.shared_edge, spec.y_up)?;
    // The tiles with low numbers show the fault, and a list of all tiles can have millions of
    // entries. Numbers of one, two and three digits must be there: without a separator tile 1, 11
    // and tile 11, 1 have the same name.
    let (cols, rows) = (grid.cols(), grid.rows());
    let low = |n: u32| 0..n.min(NAME_CHECK_SIDE);
    let file_row = |row: u32| if spec.y_up { rows - 1 - row } else { row };
    let tiles: Vec<Tile> = low(rows)
        .flat_map(|r| low(cols).map(move |c| (c, r)))
        .map(|(c, r)| grid.tile(c, file_row(r)))
        .collect();
    unique_tile_names(spec, &tiles, 0).map(|_| ())
}

/// The tiles of each side that [`check_tile_names`] compares.
const NAME_CHECK_SIDE: u32 = 128;

/// The file names of every tile, in the order of `tiles`; an error if two are equal.
fn unique_tile_names(spec: &TileSetSpec, tiles: &[Tile], lod: u8) -> IoResult<Vec<String>> {
    let names: Vec<String> = tiles.iter().map(|t| spec.file_name(t, lod)).collect();
    let mut seen = HashSet::with_capacity(names.len());
    if let Some(dup) = names.iter().find(|n| !seen.insert(n.as_str())) {
        return Err(IoError::Invalid(format!(
            "the naming pattern `{}` gives two tiles the name {dup}; use {{x}} and {{y}}, or {{row}} and {{col}}",
            spec.naming.as_str()
        )));
    }
    Ok(names)
}

/// One encoded file of a tile: the image itself, or its raw sidecar.
struct EncodedFile {
    is_sidecar: bool,
    format: &'static str,
    bytes: Vec<u8>,
}

impl EncodedFile {
    fn rel_for(&self, tile_rel: &str) -> String {
        if self.is_sidecar {
            sidecar_path(Path::new(tile_rel)).display().to_string()
        } else {
            tile_rel.to_string()
        }
    }
}

/// Reads and encodes one tile (a pool job): the image, and the sidecar for raw.
fn encode_tile<S: FieldSource + ?Sized>(
    src: &S,
    spec: &TileSetSpec,
    extent: &Region,
    tile: &Tile,
) -> IoResult<[Option<EncodedFile>; 2]> {
    let region = tile.rect.region_in(extent);
    let field = src.read(region)?;
    let image = EncodedFile {
        is_sidecar: false,
        format: spec.format.manifest_name(),
        bytes: spec.format.encode_file(&field)?,
    };
    let sidecar = match spec.format.raw_sidecar(&region) {
        Some(side) => Some(EncodedFile {
            is_sidecar: true,
            format: "json",
            bytes: sidecar_json(&side)?,
        }),
        None => None,
    };
    Ok([Some(image), sidecar])
}

fn sidecar_json(side: &RawSidecar) -> IoResult<Vec<u8>> {
    serde_json::to_vec_pretty(side).map_err(|e| IoError::Invalid(e.to_string()))
}

fn tile_meta(t: &Tile) -> std::collections::BTreeMap<String, serde_json::Value> {
    [
        ("col", t.col),
        ("row", t.row),
        ("x", t.rect.x0),
        ("y", t.rect.y0),
        ("w", t.rect.w),
        ("h", t.rect.h),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), json!(v)))
    .collect()
}

fn tile_set_info(spec: &TileSetSpec, grid: &TileGrid) -> serde_json::Value {
    json!({
        "channel": spec.channel,
        "format": spec.format.manifest_name(),
        "naming": spec.naming.as_str(),
        "width": grid.width,
        "height": grid.height,
        "tile_px": grid.tile_px,
        "shared_edge": grid.shared_edge,
        "y_up": grid.y_up,
        "cols": grid.cols(),
        "rows": grid.rows(),
    })
}

// ---- single files ----

/// Writes `src` as the one file `dir/rel` (plus `rel.json` for raw) and lists it in `manifest`.
/// Refuses sizes above the cap of the format. Call from a thread that is not a pool job.
pub fn export_single_file<S: FieldSource + ?Sized>(
    src: &S,
    format: ExportFormat,
    dir: &Path,
    rel: &str,
    threads: ExportThreads<'_>,
    manifest: &mut ExportManifest,
) -> IoResult<ExportReport> {
    let extent = src.extent();
    if let Some(cap) = format.single_file_cap() {
        check_size(format.manifest_name(), extent.w, extent.h, cap)?;
    }
    let path = dir.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| IoError::os(parent, &e))?;
    }
    let mut report = match format {
        ExportFormat::Tiff(_) | ExportFormat::Raw { .. } => {
            write_offset_file(src, format, &path, threads)?
        }
        ExportFormat::Png16 { .. } | ExportFormat::Png8 { .. } | ExportFormat::PngRgba8 { .. } => {
            write_png_by_bands(src, format, &path, threads)?
        }
        ExportFormat::WebP { .. } | ExportFormat::Exr { .. } => {
            write_whole_file(src, format, &path, threads)?
        }
    };
    manifest.add_file(dir, rel, format.manifest_name())?;
    if let Some(side) = format.raw_sidecar(&extent) {
        let side_rel = sidecar_path(Path::new(rel)).display().to_string();
        let bytes = sidecar_json(&side)?;
        manifest.add_bytes(&side_rel, "json", &bytes)?;
        report.files += 1;
        report.bytes += bytes.len() as u64;
        let side_path = dir.join(&side_rel);
        let mut writes = WriteQueue::new(threads.io);
        writes.submit(bytes.len() as u64, move || {
            write_file_atomic(&side_path, &bytes)
        })?;
        writes.finish()?;
    }
    Ok(report)
}

/// TIFF and raw: blocks in parallel, each written at its file offset.
fn write_offset_file<S: FieldSource + ?Sized>(
    src: &S,
    format: ExportFormat,
    path: &Path,
    threads: ExportThreads<'_>,
) -> IoResult<ExportReport> {
    let extent = src.extent();
    let file = OffsetFile::create(path, extent.w, extent.h, format)?;
    let blocks = blocks_of(&extent, src.block_px());
    write_blocks(src, &file, &blocks, threads)?;
    let bytes = file.layout.file_bytes();
    file.finish()?;
    Ok(ExportReport { files: 1, bytes })
}

/// PNG: bands of rows from the north, read and compressed in the pool, appended by IO jobs.
fn write_png_by_bands<S: FieldSource + ?Sized>(
    src: &S,
    format: ExportFormat,
    path: &Path,
    threads: ExportThreads<'_>,
) -> IoResult<ExportReport> {
    let extent = src.extent();
    let layout = match format {
        ExportFormat::Png16 { .. } => PngLayout::Gray16,
        ExportFormat::Png8 { .. } => PngLayout::Gray8,
        _ => PngLayout::Rgba8,
    };
    let sink = SharedBytes::default();
    let mut png = PngRowWriter::new(sink.clone(), extent.w, extent.h, layout)?;
    let out = PartFile::create(path)?;
    let mut writes = WriteQueue::new(threads.io);
    let mut offset = 0u64;
    let band_rows = rows_per_band(extent.w, src.block_px());
    for (y0, h) in bands_from_north(extent.h, band_rows) {
        let rect = PixelRect {
            x0: 0,
            y0,
            w: extent.w,
            h,
        };
        threads.pool.install(|| {
            let band = src.read(rect.region_in(&extent))?;
            write_png_rows(&mut png, &band, format)
        })?;
        offset += out.append_later(&mut writes, offset, sink.take())?;
    }
    threads.pool.install(|| png.finish())?;
    offset += out.append_later(&mut writes, offset, sink.take())?;
    writes.finish()?;
    out.commit()?;
    Ok(ExportReport {
        files: 1,
        bytes: offset,
    })
}

/// Feeds the rows of a band, north first, to the PNG writer.
fn write_png_rows<W: Write + 'static>(
    png: &mut PngRowWriter<W>,
    band: &Field,
    format: ExportFormat,
) -> IoResult<()> {
    let w = band.w() as usize;
    match format {
        ExportFormat::Png16 { norm } => {
            let values = u16_from_field(band, 0, norm)?;
            values
                .chunks_exact(w)
                .try_for_each(|r| png.write_row_u16(r))
        }
        ExportFormat::Png8 { norm, dither } => {
            let values = u8_from_field(band, 0, norm, dither)?;
            values.chunks_exact(w).try_for_each(|r| png.write_row_u8(r))
        }
        ExportFormat::PngRgba8 { dither } => {
            let values = rgba8_from_field(band, dither)?;
            values
                .chunks_exact(w * 4)
                .try_for_each(|r| png.write_row_u8(r))
        }
        _ => Err(IoError::Invalid(format!("{format:?} is not a PNG format"))),
    }
}

/// Rows of one PNG band: one row of source blocks, fewer when that passes [`BATCH_PIXELS`].
fn rows_per_band(width: u32, block_px: u32) -> u32 {
    let budget_rows = (BATCH_PIXELS / width.max(1) as u64).max(1);
    block_px.max(1).min(budget_rows as u32)
}

/// Bands of `rows` rows as `(first row from the north, rows)`, cut from the south like the
/// blocks of the source, so the short band (if any) is the northern one.
fn bands_from_north(height: u32, rows: u32) -> Vec<(u32, u32)> {
    let first = match height % rows {
        0 => rows.min(height),
        short => short,
    };
    let mut out = vec![(0, first)];
    out.extend((first..height).step_by(rows as usize).map(|y0| (y0, rows)));
    out
}

/// OpenEXR and WebP: read and encoded whole in the pool, written by one IO job.
fn write_whole_file<S: FieldSource + ?Sized>(
    src: &S,
    format: ExportFormat,
    path: &Path,
    threads: ExportThreads<'_>,
) -> IoResult<ExportReport> {
    let bytes = threads
        .pool
        .install(|| format.encode_file(&src.read(src.extent())?))?;
    let len = bytes.len() as u64;
    let path = path.to_path_buf();
    let mut writes = WriteQueue::new(threads.io);
    writes.submit(len, move || write_file_atomic(&path, &bytes))?;
    writes.finish()?;
    Ok(ExportReport {
        files: 1,
        bytes: len,
    })
}

/// A [`Write`] sink whose bytes the coordinator takes out after each band.
#[derive(Clone, Default)]
struct SharedBytes(Arc<Mutex<Vec<u8>>>);

impl SharedBytes {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Write for SharedBytes {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

// ---- files written at offsets ----

/// Where the pixels of a TIFF or raw file lie: `data_offset + (row * width + col) * bytes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelLayout {
    pub width: u32,
    pub height: u32,
    pub bytes_per_px: u64,
    pub data_offset: u64,
}

impl PixelLayout {
    /// The file offset of pixel `(x, y)`, `y` from the north.
    pub fn offset(&self, x: u32, y: u32) -> u64 {
        self.data_offset + (y as u64 * self.width as u64 + x as u64) * self.bytes_per_px
    }

    /// The length of the whole file.
    pub fn file_bytes(&self) -> u64 {
        self.offset(0, self.height)
    }
}

/// The header of an uncompressed strip TIFF whose strips follow each other from
/// `layout.data_offset` on, so pixel offsets are those of a raw file.
struct TiffLayout {
    /// Header, directory and tag arrays, padded to `layout.data_offset`.
    header: Vec<u8>,
    layout: PixelLayout,
}

/// TIFF tag ids and field types (TIFF 6.0 section 2 and the BigTIFF note).
mod tiff_tag {
    pub const IMAGE_WIDTH: u16 = 256;
    pub const IMAGE_LENGTH: u16 = 257;
    pub const BITS_PER_SAMPLE: u16 = 258;
    pub const COMPRESSION: u16 = 259;
    pub const PHOTOMETRIC: u16 = 262;
    pub const STRIP_OFFSETS: u16 = 273;
    pub const SAMPLES_PER_PIXEL: u16 = 277;
    pub const ROWS_PER_STRIP: u16 = 278;
    pub const STRIP_BYTE_COUNTS: u16 = 279;
    pub const PLANAR_CONFIGURATION: u16 = 284;
    pub const EXTRA_SAMPLES: u16 = 338;
    pub const SAMPLE_FORMAT: u16 = 339;
    /// Field type SHORT (u16).
    pub const SHORT: u16 = 3;
    /// Field type LONG (u32).
    pub const LONG: u16 = 4;
    /// Field type LONG8 (u64, BigTIFF only).
    pub const LONG8: u16 = 16;
}

/// One directory entry before it is laid out.
struct TiffEntry {
    tag: u16,
    field_type: u16,
    values: Vec<u64>,
}

impl TiffEntry {
    fn new(tag: u16, field_type: u16, values: Vec<u64>) -> Self {
        Self {
            tag,
            field_type,
            values,
        }
    }

    fn value_bytes(&self) -> usize {
        let size = match self.field_type {
            tiff_tag::SHORT => 2,
            tiff_tag::LONG => 4,
            _ => 8,
        };
        size * self.values.len()
    }

    fn encode_values(&self) -> Vec<u8> {
        self.values
            .iter()
            .flat_map(|&v| match self.field_type {
                tiff_tag::SHORT => (v as u16).to_le_bytes().to_vec(),
                tiff_tag::LONG => (v as u32).to_le_bytes().to_vec(),
                _ => v.to_le_bytes().to_vec(),
            })
            .collect()
    }
}

/// The two TIFF variants: offsets of 4 bytes (classic) or 8 bytes (BigTIFF).
#[derive(Clone, Copy, PartialEq, Eq)]
enum TiffVariant {
    Classic,
    Big,
}

impl TiffVariant {
    fn header_bytes(self) -> usize {
        match self {
            Self::Classic => 8,
            Self::Big => 16,
        }
    }

    fn word(self) -> usize {
        match self {
            Self::Classic => 4,
            Self::Big => 8,
        }
    }

    fn entry_bytes(self) -> usize {
        4 + 2 * self.word()
    }

    fn offset_type(self) -> u16 {
        match self {
            Self::Classic => tiff_tag::LONG,
            Self::Big => tiff_tag::LONG8,
        }
    }

    fn put_word(self, out: &mut Vec<u8>, v: u64) {
        match self {
            Self::Classic => out.extend_from_slice(&(v as u32).to_le_bytes()),
            Self::Big => out.extend_from_slice(&v.to_le_bytes()),
        }
    }
}

/// TIFF data starts on this boundary (any even offset is valid; 16 keeps rows aligned).
const TIFF_DATA_ALIGN: usize = 16;

impl TiffLayout {
    /// The layout of a `width x height` image; BigTIFF when the file would pass
    /// [`BIGTIFF_ABOVE`] bytes.
    fn new(width: u32, height: u32, samples: Samples) -> IoResult<Self> {
        let data = width as u64 * height as u64 * samples.bytes_per_px();
        let variant = if data > BIGTIFF_ABOVE {
            TiffVariant::Big
        } else {
            TiffVariant::Classic
        };
        Self::with_variant(width, height, samples, variant)
    }

    fn with_variant(
        width: u32,
        height: u32,
        samples: Samples,
        variant: TiffVariant,
    ) -> IoResult<Self> {
        check_size("TIFF", width, height, MAX_TIFF_PX)?;
        let row_bytes = width as u64 * samples.bytes_per_px();
        let rows_per_strip = (TIFF_STRIP_BYTES / row_bytes).clamp(1, height as u64);
        // First pass with zero strip offsets: sizes only, to find where the data starts.
        let sizes = tiff_entries(width, height, samples, variant, rows_per_strip, 0);
        let data_offset = tiff_data_offset(&sizes, variant);
        let entries = tiff_entries(width, height, samples, variant, rows_per_strip, data_offset);
        let header = tiff_header_bytes(&entries, variant, data_offset);
        Ok(Self {
            header,
            layout: PixelLayout {
                width,
                height,
                bytes_per_px: samples.bytes_per_px(),
                data_offset: data_offset as u64,
            },
        })
    }
}

/// The directory entries, sorted by tag as TIFF requires.
fn tiff_entries(
    width: u32,
    height: u32,
    samples: Samples,
    variant: TiffVariant,
    rows_per_strip: u64,
    data_offset: usize,
) -> Vec<TiffEntry> {
    use tiff_tag::*;
    let spp = samples.samples_per_px();
    let row_bytes = width as u64 * samples.bytes_per_px();
    let strips = (height as u64).div_ceil(rows_per_strip);
    let offsets = (0..strips)
        .map(|s| data_offset as u64 + s * rows_per_strip * row_bytes)
        .collect();
    let counts = (0..strips)
        .map(|s| rows_per_strip.min(height as u64 - s * rows_per_strip) * row_bytes)
        .collect();
    let per_sample = |v: u64| vec![v; spp as usize];
    /// PhotometricInterpretation: BlackIsZero for grey, RGB for colour.
    const BLACK_IS_ZERO: u64 = 1;
    const RGB: u64 = 2;
    /// SampleFormat: unsigned integer or IEEE float.
    const UINT: u64 = 1;
    const IEEE_FLOAT: u64 = 3;
    /// ExtraSamples: unassociated alpha (TIFF 6.0 section 18).
    const UNASSOCIATED_ALPHA: u64 = 2;
    let is_rgba = matches!(samples, Samples::Rgba8 { .. });
    let sample_format = if samples == Samples::F32 {
        IEEE_FLOAT
    } else {
        UINT
    };
    let mut v = vec![
        TiffEntry::new(IMAGE_WIDTH, LONG, vec![width as u64]),
        TiffEntry::new(IMAGE_LENGTH, LONG, vec![height as u64]),
        TiffEntry::new(
            BITS_PER_SAMPLE,
            SHORT,
            per_sample(samples.bits_per_sample() as u64),
        ),
        TiffEntry::new(COMPRESSION, SHORT, vec![1]),
        TiffEntry::new(
            PHOTOMETRIC,
            SHORT,
            vec![if is_rgba { RGB } else { BLACK_IS_ZERO }],
        ),
        TiffEntry::new(STRIP_OFFSETS, variant.offset_type(), offsets),
        TiffEntry::new(SAMPLES_PER_PIXEL, SHORT, vec![spp as u64]),
        TiffEntry::new(ROWS_PER_STRIP, LONG, vec![rows_per_strip]),
        TiffEntry::new(STRIP_BYTE_COUNTS, variant.offset_type(), counts),
        TiffEntry::new(PLANAR_CONFIGURATION, SHORT, vec![1]),
    ];
    if is_rgba {
        v.push(TiffEntry::new(
            EXTRA_SAMPLES,
            SHORT,
            vec![UNASSOCIATED_ALPHA],
        ));
    }
    v.push(TiffEntry::new(
        SAMPLE_FORMAT,
        SHORT,
        per_sample(sample_format),
    ));
    v
}

/// Header, directory, then every tag array too long to sit in its entry; data after that.
fn tiff_data_offset(entries: &[TiffEntry], variant: TiffVariant) -> usize {
    let mut end = directory_end(entries.len(), variant);
    for e in entries.iter().filter(|e| e.value_bytes() > variant.word()) {
        end = end.next_multiple_of(8) + e.value_bytes();
    }
    end.next_multiple_of(TIFF_DATA_ALIGN)
}

fn directory_end(n_entries: usize, variant: TiffVariant) -> usize {
    let count_bytes = match variant {
        TiffVariant::Classic => 2,
        TiffVariant::Big => 8,
    };
    variant.header_bytes() + count_bytes + n_entries * variant.entry_bytes() + variant.word()
}

fn tiff_header_bytes(entries: &[TiffEntry], variant: TiffVariant, data_offset: usize) -> Vec<u8> {
    /// "II": little-endian byte order; 42 classic and 43 BigTIFF version numbers.
    const LITTLE_ENDIAN: &[u8; 2] = b"II";
    let mut out = Vec::with_capacity(data_offset);
    out.extend_from_slice(LITTLE_ENDIAN);
    let ifd = variant.header_bytes() as u64;
    match variant {
        TiffVariant::Classic => {
            out.extend_from_slice(&42u16.to_le_bytes());
            out.extend_from_slice(&(ifd as u32).to_le_bytes());
        }
        TiffVariant::Big => {
            out.extend_from_slice(&43u16.to_le_bytes());
            out.extend_from_slice(&8u16.to_le_bytes()); // bytes per offset
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&ifd.to_le_bytes());
        }
    }
    match variant {
        TiffVariant::Classic => out.extend_from_slice(&(entries.len() as u16).to_le_bytes()),
        TiffVariant::Big => out.extend_from_slice(&(entries.len() as u64).to_le_bytes()),
    }
    let mut arrays: Vec<u8> = Vec::new();
    let arrays_start = directory_end(entries.len(), variant);
    for e in entries {
        out.extend_from_slice(&e.tag.to_le_bytes());
        out.extend_from_slice(&e.field_type.to_le_bytes());
        variant.put_word(&mut out, e.values.len() as u64);
        let bytes = e.encode_values();
        if bytes.len() <= variant.word() {
            let mut inline = bytes;
            inline.resize(variant.word(), 0);
            out.extend_from_slice(&inline);
        } else {
            let at = (arrays_start + arrays.len()).next_multiple_of(8);
            arrays.resize(at - arrays_start, 0);
            variant.put_word(&mut out, at as u64);
            arrays.extend_from_slice(&bytes);
        }
    }
    variant.put_word(&mut out, 0); // no next directory
    out.extend_from_slice(&arrays);
    out.resize(data_offset, 0);
    out
}

/// A TIFF or raw file written block by block at file offsets, from the IO threads, in any order.
/// It is created at its full length (sparse) under a `.part` name and renamed by
/// [`OffsetFile::finish`].
#[derive(Debug)]
pub struct OffsetFile {
    part: PartFile,
    layout: PixelLayout,
    samples: Samples,
}

impl OffsetFile {
    /// Creates the file for a `width x height` image of `format` (TIFF or raw) and writes the
    /// TIFF header.
    pub fn create(path: &Path, width: u32, height: u32, format: ExportFormat) -> IoResult<Self> {
        let samples = format.offset_samples().ok_or_else(|| {
            IoError::Invalid(format!("{format:?} is not written at file offsets"))
        })?;
        let (header, layout) = match format {
            ExportFormat::Tiff(_) => {
                let t = TiffLayout::new(width, height, samples)?;
                (t.header, t.layout)
            }
            _ => (Vec::new(), raw_layout(width, height, samples)?),
        };
        let part = PartFile::create(path)?;
        part.file
            .set_len(layout.file_bytes())
            .map_err(|e| IoError::os(&part.part, &e))?;
        part.file
            .write_all_at(&header, 0)
            .map_err(|e| IoError::os(&part.part, &e))?;
        Ok(Self {
            part,
            layout,
            samples,
        })
    }

    /// Where the pixels lie.
    pub fn layout(&self) -> PixelLayout {
        self.layout
    }

    /// Writes encoded rows (`rect.h` rows of `rect.w` pixels, north first) at their offsets.
    fn write_rect(
        file: &File,
        layout: &PixelLayout,
        rect: PixelRect,
        bytes: &[u8],
    ) -> std::io::Result<()> {
        let row_bytes = rect.w as usize * layout.bytes_per_px as usize;
        if rect.w == layout.width {
            return file.write_all_at(bytes, layout.offset(0, rect.y0));
        }
        for (r, row) in bytes.chunks_exact(row_bytes).enumerate() {
            file.write_all_at(row, layout.offset(rect.x0, rect.y0 + r as u32))?;
        }
        Ok(())
    }

    /// Flushes the data and gives the file its final name.
    pub fn finish(self) -> IoResult<()> {
        self.part.commit()
    }
}

fn raw_layout(width: u32, height: u32, samples: Samples) -> IoResult<PixelLayout> {
    if width == 0 || height == 0 {
        return Err(IoError::Invalid(
            "a raw file needs at least one pixel".into(),
        ));
    }
    Ok(PixelLayout {
        width,
        height,
        bytes_per_px: samples.bytes_per_px(),
        data_offset: 0,
    })
}

/// Reads and encodes `blocks` of `src` in the pool and writes each at its offset of `file` on
/// the IO threads; returns when every block is on the disk. Blocks not listed stay zero (sparse).
/// Call from a thread that is not a pool job.
pub fn write_blocks<S: FieldSource + ?Sized>(
    src: &S,
    file: &OffsetFile,
    blocks: &[PixelRect],
    threads: ExportThreads<'_>,
) -> IoResult<()> {
    let extent = src.extent();
    if (extent.w, extent.h) != (file.layout.width, file.layout.height) {
        return Err(IoError::Invalid(format!(
            "the source is {} x {}, the file {} x {}",
            extent.w, extent.h, file.layout.width, file.layout.height
        )));
    }
    if let Some(b) = blocks
        .iter()
        .find(|b| b.x0 + b.w > extent.w || b.y0 + b.h > extent.h)
    {
        return Err(IoError::Invalid(format!("block {b:?} is outside the file")));
    }
    let mut writes = WriteQueue::new(threads.io);
    for batch in batches(blocks, PixelRect::pixels) {
        let encoded = threads.pool.install(|| {
            par::map_chunks(batch.len(), 1, |r| {
                file.samples
                    .encode(&src.read(batch[r.start].region_in(&extent))?)
            })
        });
        for (rect, bytes) in batch.iter().copied().zip(encoded) {
            let bytes = bytes?;
            let target = Arc::clone(&file.part.file);
            let (layout, path) = (file.layout, file.part.part.clone());
            writes.submit(bytes.len() as u64, move || {
                OffsetFile::write_rect(&target, &layout, rect, &bytes)
                    .map_err(|e| IoError::os(&path, &e))
            })?;
        }
    }
    writes.finish().map(|_| ())
}

/// Blocks of `block_px` cut from the south-west corner of `extent` (the cut of the tile store),
/// as file rectangles, north rows first.
pub fn blocks_of(extent: &Region, block_px: u32) -> Vec<PixelRect> {
    let b = block_px.max(1);
    let mut out = Vec::new();
    for by in (0..extent.h.div_ceil(b)).rev() {
        for bx in 0..extent.w.div_ceil(b) {
            let (x, y) = (bx * b, by * b);
            let w = b.min(extent.w - x);
            let h = b.min(extent.h - y);
            out.push(PixelRect {
                x0: x,
                y0: extent.h - (y + h),
                w,
                h,
            });
        }
    }
    out
}

// ---- writing ----

/// A file being written under `<name>.part`, renamed when complete.
#[derive(Debug)]
struct PartFile {
    file: Arc<File>,
    part: PathBuf,
    path: PathBuf,
}

impl PartFile {
    fn create(path: &Path) -> IoResult<Self> {
        let mut name = path.file_name().unwrap_or_default().to_os_string();
        name.push(".part");
        let part = path.with_file_name(name);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&part)
            .map_err(|e| IoError::os(&part, &e))?;
        Ok(Self {
            file: Arc::new(file),
            part,
            path: path.to_path_buf(),
        })
    }

    /// Queues `bytes` at `offset`; returns their length.
    fn append_later(
        &self,
        writes: &mut WriteQueue<'_>,
        offset: u64,
        bytes: Vec<u8>,
    ) -> IoResult<u64> {
        let len = bytes.len() as u64;
        if len == 0 {
            return Ok(0);
        }
        let (file, part) = (Arc::clone(&self.file), self.part.clone());
        writes.submit(len, move || {
            file.write_all_at(&bytes, offset)
                .map_err(|e| IoError::os(&part, &e))
        })?;
        Ok(len)
    }

    fn commit(self) -> IoResult<()> {
        self.file
            .sync_all()
            .map_err(|e| IoError::os(&self.part, &e))?;
        std::fs::rename(&self.part, &self.path).map_err(|e| IoError::os(&self.path, &e))
    }
}

impl Drop for PartFile {
    /// An export that failed leaves no `.part` file behind (after `commit` it is gone already).
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.part);
    }
}

/// Write jobs on the IO threads with a bound on the bytes waiting for the disk.
struct WriteQueue<'a> {
    io: &'a IoThreads,
    in_flight: VecDeque<(u64, IoTicket<IoResult<()>>)>,
    queued_bytes: u64,
}

impl<'a> WriteQueue<'a> {
    fn new(io: &'a IoThreads) -> Self {
        Self {
            io,
            in_flight: VecDeque::new(),
            queued_bytes: 0,
        }
    }

    /// Queues `job` (writing `bytes` bytes), first waiting for old jobs while the window is full.
    fn submit(
        &mut self,
        bytes: u64,
        job: impl FnOnce() -> IoResult<()> + Send + 'static,
    ) -> IoResult<()> {
        while self.queued_bytes + bytes > WRITE_WINDOW_BYTES && !self.in_flight.is_empty() {
            self.wait_oldest()?;
        }
        self.queued_bytes += bytes;
        self.in_flight.push_back((bytes, self.io.submit(job)));
        Ok(())
    }

    fn wait_oldest(&mut self) -> IoResult<()> {
        let Some((bytes, ticket)) = self.in_flight.pop_front() else {
            return Ok(());
        };
        self.queued_bytes -= bytes;
        ticket.wait().map_err(|e| IoError::Job(e.to_string()))?
    }

    /// Waits for every job; the first error wins.
    fn finish(mut self) -> IoResult<()> {
        while !self.in_flight.is_empty() {
            self.wait_oldest()?;
        }
        Ok(())
    }
}

/// Splits `items` into rounds of about [`BATCH_PIXELS`] pixels (at least one item each).
fn batches<T>(items: &[T], pixels: impl Fn(&T) -> u64) -> Vec<&[T]> {
    let mut out = Vec::new();
    let (mut start, mut sum) = (0, 0u64);
    for (i, it) in items.iter().enumerate() {
        let p = pixels(it);
        if i > start && sum + p > BATCH_PIXELS {
            out.push(&items[start..i]);
            (start, sum) = (i, 0);
        }
        sum += p;
    }
    if start < items.len() {
        out.push(&items[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::field::FieldKind;
    use crate::io::image_in::{RasterImage, read_image};
    use crate::io::raw::read_raw;
    use crate::tile::codec::Codec;
    use crate::tile::store::{LayerSpec, StoreManifest, StoreOptions};
    use std::os::unix::fs::MetadataExt;

    const HEIGHT_NORM: Norm = Norm {
        lo: 0.0,
        hi: 1000.0,
    };

    /// A pool and IO threads for one test.
    struct Threads {
        pool: EvalPool,
        io: IoThreads,
    }

    impl Threads {
        fn new(n: u32) -> Self {
            Self {
                pool: EvalPool::new("terrane-eval", n, 0).unwrap(),
                io: IoThreads::start().unwrap(),
            }
        }

        fn get(&self) -> ExportThreads<'_> {
            ExportThreads {
                pool: &self.pool,
                io: &self.io,
            }
        }
    }

    fn terrain(region: Region) -> Field {
        Field::from_fn(FieldKind::Height, region, |x, y, _| {
            let (x, y) = (x as f32, y as f32);
            let (wave_x, _) = crate::ops::fmath::sin_cos(x * 0.07);
            let (_, wave_y) = crate::ops::fmath::sin_cos(y * 0.05);
            500.0 + 300.0 * wave_x * wave_y + 0.37 * x - 0.21 * y
        })
    }

    fn colour(region: Region) -> Field {
        Field::from_fn(FieldKind::Color, region, |x, y, c| {
            let v = (x * 3 + y * 5 + c as u32 * 17) % 101;
            v as f32 / 100.0
        })
    }

    /// A store of one height and one colour layer over `region`, written tile by tile.
    fn store_of(dir: &Path, region: Region, tile_px: u32) -> TileStore {
        let layers = vec![
            LayerSpec::new("height", FieldKind::Height, Codec::F32Lz4),
            LayerSpec::new("color", FieldKind::Color, Codec::F32Lz4),
        ];
        let store = TileStore::create(
            dir,
            StoreManifest::new(region, tile_px, layers),
            StoreOptions::default(),
        )
        .unwrap();
        let whole = [("height", terrain(region)), ("color", colour(region))];
        let m = store.manifest().clone();
        for (layer, field) in &whole {
            for ty in 0..m.tiles_y(0) {
                for tx in 0..m.tiles_x(0) {
                    let r = m.tile_region(0, tx, ty).unwrap();
                    let k = store.key(layer, 0, tx, ty).unwrap();
                    store.write_tile(k, field.crop(&r).unwrap()).unwrap();
                }
            }
        }
        store
    }

    fn decode(path: &Path, format: &ExportFormat) -> RasterImage {
        match format {
            ExportFormat::Raw { .. } => read_raw(path).unwrap().image,
            _ => read_image(path).unwrap(),
        }
    }

    fn height_formats() -> Vec<ExportFormat> {
        vec![
            ExportFormat::Png16 { norm: HEIGHT_NORM },
            ExportFormat::Png8 {
                norm: HEIGHT_NORM,
                dither: true,
            },
            ExportFormat::Exr {
                precision: ExrPrecision::F32,
            },
            ExportFormat::Exr {
                precision: ExrPrecision::F16,
            },
            ExportFormat::Tiff(Samples::U8 {
                norm: HEIGHT_NORM,
                dither: true,
            }),
            ExportFormat::Tiff(Samples::U16 { norm: HEIGHT_NORM }),
            ExportFormat::Tiff(Samples::F32),
            ExportFormat::Raw {
                format: RawFormat::R16,
                norm: HEIGHT_NORM,
            },
            ExportFormat::Raw {
                format: RawFormat::R32,
                norm: HEIGHT_NORM,
            },
        ]
    }

    fn colour_formats() -> Vec<ExportFormat> {
        vec![
            ExportFormat::PngRgba8 { dither: true },
            ExportFormat::WebP { dither: true },
            ExportFormat::Tiff(Samples::Rgba8 { dither: true }),
            ExportFormat::Exr {
                precision: ExrPrecision::F16,
            },
        ]
    }

    fn spec(format: ExportFormat, tile_px: u32, shared_edge: bool, y_up: bool) -> TileSetSpec {
        TileSetSpec {
            name: "terrain".into(),
            channel: "height".into(),
            naming: NamingPreset::XY.template(),
            tile_px,
            shared_edge,
            y_up,
            format,
        }
    }

    fn meta_u32(m: &std::collections::BTreeMap<String, serde_json::Value>, k: &str) -> u32 {
        m[k].as_u64().unwrap() as u32
    }

    /// Pastes every tile of the manifest into one image; pixels that two tiles hold (shared
    /// edges) must be equal in both.
    fn reassemble(dir: &Path, m: &ExportManifest, f: &ExportFormat, w: u32, h: u32) -> Vec<u32> {
        let mut canvas: Vec<Option<u32>> = Vec::new();
        let mut channels = 0usize;
        for file in m.files.iter().filter(|e| e.format == f.manifest_name()) {
            let img = decode(&dir.join(&file.path), f);
            let (x0, y0) = (meta_u32(&file.meta, "x"), meta_u32(&file.meta, "y"));
            assert_eq!(
                (img.w, img.h),
                (meta_u32(&file.meta, "w"), meta_u32(&file.meta, "h"))
            );
            if canvas.is_empty() {
                channels = img.channels as usize;
                canvas = vec![None; w as usize * h as usize * channels];
            }
            for y in 0..img.h {
                for x in 0..img.w {
                    for c in 0..channels {
                        let v = img.data[(y * img.w + x) as usize * channels + c].to_bits();
                        let at = ((y0 + y) * w + x0 + x) as usize * channels + c;
                        assert!(
                            canvas[at].is_none_or(|old| old == v),
                            "seam at {x0}+{x}, {y0}+{y}"
                        );
                        canvas[at] = Some(v);
                    }
                }
            }
        }
        canvas.into_iter().map(|v| v.unwrap()).collect()
    }

    fn bits(img: &RasterImage) -> Vec<u32> {
        img.data.iter().map(|v| v.to_bits()).collect()
    }

    fn export_both(
        src: &dyn FieldSource,
        s: &TileSetSpec,
        dir: &Path,
        threads: ExportThreads<'_>,
    ) -> (ExportManifest, PathBuf) {
        let mut m = ExportManifest::default();
        export_tile_set(src, s, &dir.join("tiles"), threads, &mut m).unwrap();
        let single = format!("single.{}", s.format.extension());
        let mut sm = ExportManifest::default();
        export_single_file(src, s.format, dir, &single, threads, &mut sm).unwrap();
        (m, dir.join(single))
    }

    #[test]
    fn reassembled_tiles_equal_the_single_file_for_every_format_and_grid() {
        let d = tempfile::tempdir().unwrap();
        let region = Region::on_grid(2.0, -37, 11, 300, 200);
        let store = store_of(&d.path().join("store"), region, 64);
        let t = Threads::new(3);
        let grids = [
            (64, false, false),
            (65, true, true),
            (50, false, true),
            (33, true, false),
        ];
        let cases = height_formats()
            .into_iter()
            .map(|f| ("height", f))
            .chain(colour_formats().into_iter().map(|f| ("color", f)));
        for (layer, format) in cases {
            let src = StoreSource::new(&store, layer, 0).unwrap();
            for (tile_px, shared, y_up) in grids {
                let out = tempfile::tempdir().unwrap();
                let s = spec(format, tile_px, shared, y_up);
                let (m, single) = export_both(&src, &s, out.path(), t.get());
                let tiles = reassemble(&out.path().join("tiles"), &m, &format, 300, 200);
                assert_eq!(
                    tiles,
                    bits(&decode(&single, &format)),
                    "{format:?} tiles of {tile_px}, shared {shared}"
                );
            }
        }
    }

    #[test]
    fn single_files_from_the_store_equal_a_direct_export_of_the_whole_field() {
        let d = tempfile::tempdir().unwrap();
        let region = Region::on_grid(2.0, 5, -9, 130, 70);
        let store = store_of(&d.path().join("store"), region, 32);
        let t = Threads::new(2);
        for (layer, format) in height_formats()
            .into_iter()
            .map(|f| ("height", f))
            .chain(colour_formats().into_iter().map(|f| ("color", f)))
        {
            let whole = if layer == "height" {
                terrain(region)
            } else {
                colour(region)
            };
            let src = StoreSource::new(&store, layer, 0).unwrap();
            let rel = format!("{layer}.{}", format.extension());
            let mut m = ExportManifest::default();
            export_single_file(&src, format, d.path(), &rel, t.get(), &mut m).unwrap();
            let direct = d.path().join(format!("direct_{rel}"));
            std::fs::write(&direct, format.encode_file(&whole).unwrap()).unwrap();
            if let Some(side) = format.raw_sidecar(&region) {
                std::fs::write(sidecar_path(&direct), sidecar_json(&side).unwrap()).unwrap();
            }
            let got = decode(&d.path().join(&rel), &format);
            assert_eq!(bits(&got), bits(&decode(&direct, &format)), "{format:?}");
        }
    }

    #[test]
    fn lossless_formats_give_back_the_stored_values_bit_for_bit() {
        let d = tempfile::tempdir().unwrap();
        let region = Region::on_grid(1.0, 0, 0, 97, 61);
        let store = store_of(&d.path().join("store"), region, 32);
        let t = Threads::new(2);
        let src = StoreSource::new(&store, "height", 0).unwrap();
        let want = f32_from_field(&terrain(region), 0).unwrap();
        for format in [
            ExportFormat::Tiff(Samples::F32),
            ExportFormat::Raw {
                format: RawFormat::R32,
                norm: HEIGHT_NORM,
            },
            ExportFormat::Exr {
                precision: ExrPrecision::F32,
            },
        ] {
            let s = spec(format, 40, true, false);
            let (m, single) = export_both(&src, &s, d.path(), t.get());
            let got = decode(&single, &format);
            assert_eq!(
                got.data.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                want.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
            );
            assert_eq!(
                reassemble(&d.path().join("tiles"), &m, &format, 97, 61),
                bits(&got)
            );
        }
    }

    #[test]
    fn a_field_in_memory_exports_like_the_store() {
        let d = tempfile::tempdir().unwrap();
        let region = Region::on_grid(1.0, 3, 4, 90, 50);
        let store = store_of(&d.path().join("store"), region, 32);
        let t = Threads::new(2);
        let format = ExportFormat::Png16 { norm: HEIGHT_NORM };
        let s = spec(format, 32, false, false);
        let mut from_store = ExportManifest::default();
        let src = StoreSource::new(&store, "height", 0).unwrap();
        export_tile_set(&src, &s, &d.path().join("a"), t.get(), &mut from_store).unwrap();
        let mut from_field = ExportManifest::default();
        export_tile_set(
            &terrain(region),
            &s,
            &d.path().join("b"),
            t.get(),
            &mut from_field,
        )
        .unwrap();
        assert_eq!(from_store.files, from_field.files);
    }

    #[test]
    fn manifest_hashes_verify_and_catch_a_changed_tile() {
        let d = tempfile::tempdir().unwrap();
        let region = Region::on_grid(1.0, 0, 0, 100, 80);
        let t = Threads::new(2);
        let raw = ExportFormat::Raw {
            format: RawFormat::R16,
            norm: HEIGHT_NORM,
        };
        let mut m = ExportManifest::default();
        let field = terrain(region);
        let report = export_tile_set(
            &field,
            &spec(raw, 64, false, false),
            d.path(),
            t.get(),
            &mut m,
        )
        .unwrap();
        export_single_file(
            &field,
            ExportFormat::Tiff(Samples::F32),
            d.path(),
            "whole.tif",
            t.get(),
            &mut m,
        )
        .unwrap();
        // 4 tiles with a sidecar each, the TIFF.
        assert_eq!(report.files, 8);
        assert_eq!(m.files.len(), 9);
        assert!(m.file("terrain_1_0.r16.json").is_some());
        assert_eq!(m.info["tile_set/terrain"]["cols"], 2);
        m.complete = true;
        m.write(d.path()).unwrap();
        let back = ExportManifest::read(d.path()).unwrap();
        assert!(back.verify(d.path()).is_empty());
        let victim = d.path().join("terrain_0_1.r16");
        let mut bytes = std::fs::read(&victim).unwrap();
        bytes[10] ^= 1;
        std::fs::write(&victim, bytes).unwrap();
        assert_eq!(back.verify(d.path()), vec!["terrain_0_1.r16".to_string()]);
    }

    #[test]
    fn file_bytes_do_not_depend_on_the_thread_count() {
        let region = Region::on_grid(1.0, 0, 0, 150, 90);
        let field = terrain(region);
        let hashes = |n: u32| {
            let d = tempfile::tempdir().unwrap();
            let t = Threads::new(n);
            let mut m = ExportManifest::default();
            let png = ExportFormat::Png8 {
                norm: HEIGHT_NORM,
                dither: true,
            };
            export_tile_set(
                &field,
                &spec(png, 40, true, true),
                d.path(),
                t.get(),
                &mut m,
            )
            .unwrap();
            for (rel, f) in [
                ("a.png", png),
                (
                    "a.tif",
                    ExportFormat::Tiff(Samples::U16 { norm: HEIGHT_NORM }),
                ),
            ] {
                export_single_file(&field, f, d.path(), rel, t.get(), &mut m).unwrap();
            }
            m.files
        };
        assert_eq!(hashes(1), hashes(4));
    }

    #[test]
    fn tiles_of_a_coarser_level_carry_the_level_in_their_names() {
        let d = tempfile::tempdir().unwrap();
        let region = Region::on_grid(1.0, 0, 0, 128, 64);
        let layers = vec![LayerSpec::new("height", FieldKind::Height, Codec::F32Lz4)];
        let store = TileStore::create(
            &d.path().join("store"),
            StoreManifest::new(region, 32, layers).with_lods(2),
            StoreOptions::default(),
        )
        .unwrap();
        let field = terrain(region);
        let m = store.manifest().clone();
        for ty in 0..m.tiles_y(0) {
            for tx in 0..m.tiles_x(0) {
                let k = store.key("height", 0, tx, ty).unwrap();
                store
                    .write_tile(k, field.crop(&m.tile_region(0, tx, ty).unwrap()).unwrap())
                    .unwrap();
            }
        }
        let t = Threads::new(2);
        t.pool
            .install(|| crate::tile::pyramid::build_pyramid(&store, "height", None, None))
            .unwrap();
        let src = StoreSource::new(&store, "height", 1).unwrap();
        let mut s = spec(ExportFormat::Tiff(Samples::F32), 32, false, false);
        s.naming = NamingPreset::ChannelLodXY.template();
        let mut man = ExportManifest::default();
        export_tile_set(&src, &s, d.path(), t.get(), &mut man).unwrap();
        let names: Vec<&str> = man.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            names,
            ["terrain_height_1_0_0.tif", "terrain_height_1_1_0.tif"]
        );
        let level = store
            .read_region("height", m.region(1), Filter::Area)
            .unwrap();
        let got = reassemble(d.path(), &man, &s.format, 64, 32);
        let want: Vec<u32> = f32_from_field(&level, 0)
            .unwrap()
            .iter()
            .map(|v| v.to_bits())
            .collect();
        assert_eq!(got, want);
    }

    #[test]
    fn naming_presets_give_the_documented_names() {
        let tile = TileName {
            name: "isle",
            channel: "mask",
            x: 3,
            y: 12,
            lod: 2,
        };
        let names: Vec<String> = NamingPreset::ALL
            .iter()
            .map(|p| {
                assert_eq!(NamingTemplate::parse(p.pattern()).unwrap(), p.template());
                p.template().render(&tile)
            })
            .collect();
        assert_eq!(
            names,
            ["isle_3_12", "isle_x3_y12", "isle_12_3", "isle_mask_2_3_12"]
        );
    }

    #[test]
    fn every_naming_preset_names_every_tile_of_a_grid_differently() {
        let grid = TileGrid::new(1000, 700, 128, true, true).unwrap();
        for p in NamingPreset::ALL {
            let mut s = spec(ExportFormat::Png16 { norm: HEIGHT_NORM }, 128, true, true);
            s.naming = p.template();
            let names = unique_tile_names(&s, &grid.tiles(), 0).unwrap();
            assert_eq!(names.len(), (grid.cols() * grid.rows()) as usize);
        }
    }

    #[test]
    fn bad_naming_patterns_are_refused_with_a_reason() {
        for bad in ["", "  ", "a/{x}_{y}", "..{x}{y}", "{name}_{z}", "{x}{y}}"] {
            assert!(NamingTemplate::parse(bad).is_err(), "{bad:?}");
        }
        let mut s = spec(ExportFormat::Png16 { norm: HEIGHT_NORM }, 16, false, false);
        s.naming = NamingTemplate::parse("{name}_{x}").unwrap();
        let grid = TileGrid::new(40, 40, 16, false, false).unwrap();
        let err = unique_tile_names(&s, &grid.tiles(), 0).unwrap_err();
        assert!(err.to_string().contains("terrain_0.png"), "{err}");
    }

    #[test]
    fn numbers_that_touch_are_refused_before_the_build() {
        let check = |pattern: &str, cols: u32, rows: u32, y_up: bool| {
            let mut s = spec(ExportFormat::Png16 { norm: HEIGHT_NORM }, 16, false, y_up);
            s.naming = NamingTemplate::parse(pattern).unwrap();
            let early = check_tile_names(&s, cols * 16, rows * 16);
            // the early check says the same as the names of all tiles
            let grid = TileGrid::new(cols * 16, rows * 16, 16, false, y_up).unwrap();
            assert_eq!((grid.cols(), grid.rows()), (cols, rows));
            let all = unique_tile_names(&s, &grid.tiles(), 0);
            assert_eq!(early.is_ok(), all.is_ok(), "{pattern} {cols} x {rows}");
            early.is_ok()
        };
        for y_up in [false, true] {
            for pattern in ["{name}{x}{y}", "{name}{col}{row}", "{x}1{y}"] {
                assert!(!check(pattern, 12, 12, y_up), "{pattern}");
                assert!(!check(pattern, 12, 11, y_up), "{pattern}: 1, 10 and 11, 0");
            }
            assert!(!check("{row}{col}", 12, 12, y_up));
            assert!(check("{x}{y}", 10, 10, y_up), "one digit each");
            assert!(check("{x}{y}", 200, 1, y_up), "one row");
            assert!(check("{x}_{y}", 140, 130, y_up));
        }
        // the longest list to check is short, also for a set with a million tiles
        let mut s = spec(ExportFormat::Png16 { norm: HEIGHT_NORM }, 16, false, true);
        s.naming = NamingPreset::XY.template();
        check_tile_names(&s, 16_000, 16_000).unwrap();
    }

    #[test]
    fn grid_counts_and_shared_edges_follow_the_tile_size() {
        let g = TileGrid::new(4097, 2049, 1025, true, false).unwrap();
        assert_eq!((g.cols(), g.rows(), g.step()), (4, 2, 1024));
        assert_eq!(
            g.tile(3, 1).rect,
            PixelRect {
                x0: 3072,
                y0: 1024,
                w: 1025,
                h: 1025
            }
        );
        let g = TileGrid::new(4096, 4096, 1025, true, false).unwrap();
        assert_eq!(g.cols(), 4);
        assert_eq!(g.tile(3, 0).rect.w, 1024);
        let g = TileGrid::new(300, 200, 64, false, false).unwrap();
        assert_eq!((g.cols(), g.rows()), (5, 4));
        assert_eq!(
            g.tile(4, 3).rect,
            PixelRect {
                x0: 256,
                y0: 192,
                w: 44,
                h: 8
            }
        );
        assert!(TileGrid::new(10, 10, 1, true, false).is_err());
        assert!(TileGrid::new(0, 10, 4, false, false).is_err());
    }

    #[test]
    fn grids_cover_every_pixel_and_neighbours_overlap_only_on_a_shared_edge() {
        for (w, h, t, shared) in [
            (97, 61, 16, false),
            (97, 61, 17, true),
            (5, 3, 2, true),
            (33, 33, 33, true),
        ] {
            let g = TileGrid::new(w, h, t, shared, false).unwrap();
            let mut hits = vec![0u8; (w * h) as usize];
            for tile in g.tiles() {
                let r = tile.rect;
                assert!(r.w > u32::from(shared));
                for y in r.y0..r.y0 + r.h {
                    for x in r.x0..r.x0 + r.w {
                        hits[(y * w + x) as usize] += 1;
                    }
                }
            }
            assert!(hits.iter().all(|&n| n >= 1));
            assert_eq!(
                hits.iter().any(|&n| n > 1),
                shared && (g.cols() > 1 || g.rows() > 1)
            );
        }
    }

    #[test]
    fn rows_go_north_counts_tile_rows_from_the_south() {
        let g = TileGrid::new(100, 100, 40, false, true).unwrap();
        assert_eq!(g.tile(0, 0).row, 2);
        assert_eq!(g.tile(0, 2).row, 0);
        assert_eq!(g.tile(0, 2).rect.y0, 80);
    }

    #[test]
    fn pixel_rects_map_to_world_regions_and_back() {
        let extent = Region::on_grid(4.0, -10, 20, 50, 30);
        let rect = PixelRect {
            x0: 5,
            y0: 2,
            w: 10,
            h: 7,
        };
        let r = rect.region_in(&extent);
        assert_eq!(r.world_px(), [-5, 41]);
        assert_eq!(PixelRect::of_region(&r, &extent), Some(rect));
    }

    #[test]
    fn blocks_are_cut_from_the_south_west_corner_and_cover_the_extent() {
        let extent = Region::on_grid(1.0, 0, 0, 100, 70);
        let blocks = blocks_of(&extent, 32);
        assert_eq!(blocks.len(), 4 * 3);
        assert_eq!(
            blocks[0],
            PixelRect {
                x0: 0,
                y0: 0,
                w: 32,
                h: 6
            }
        );
        assert_eq!(
            *blocks.last().unwrap(),
            PixelRect {
                x0: 96,
                y0: 38,
                w: 4,
                h: 32
            }
        );
        let px: u64 = blocks.iter().map(PixelRect::pixels).sum();
        assert_eq!(px, 7000);
    }

    #[test]
    fn single_files_above_the_format_cap_are_refused_before_writing() {
        let d = tempfile::tempdir().unwrap();
        let t = Threads::new(1);
        let field = Field::new(
            FieldKind::Height,
            Region::on_grid(1.0, 0, 0, MAX_PNG_PX + 1, 1),
        );
        let mut m = ExportManifest::default();
        let err = export_single_file(
            &field,
            ExportFormat::Png16 { norm: HEIGHT_NORM },
            d.path(),
            "a.png",
            t.get(),
            &mut m,
        );
        assert!(matches!(err, Err(IoError::TooLarge { .. })));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }

    #[test]
    fn small_bigtiff_and_classic_tiff_decode_alike() {
        let region = Region::on_grid(1.0, 0, 0, 37, 300);
        let field = terrain(region);
        for s in [
            Samples::U8 {
                norm: HEIGHT_NORM,
                dither: false,
            },
            Samples::U16 { norm: HEIGHT_NORM },
            Samples::F32,
        ] {
            let decode_variant = |v| {
                let t = TiffLayout::with_variant(37, 300, s, v).unwrap();
                let mut bytes = t.header;
                bytes.extend_from_slice(&s.encode(&field).unwrap());
                crate::io::image_in::decode_tiff(&bytes).unwrap()
            };
            assert_eq!(
                decode_variant(TiffVariant::Classic),
                decode_variant(TiffVariant::Big)
            );
        }
    }

    /// A source that computes any region on demand: a 4 GiB file without 4 GiB of memory.
    struct Pattern(Region);

    impl FieldSource for Pattern {
        fn extent(&self) -> Region {
            self.0
        }

        fn read(&self, region: Region) -> IoResult<Field> {
            let [ox, oy] = region.world_px();
            Ok(Field::from_fn(FieldKind::Height, region, |x, y, _| {
                ((ox + x as i64) * 7 + (oy + y as i64) * 13).rem_euclid(4096) as f32
            }))
        }
    }

    /// 2 x 2 blocks of 1024 at the north-west corner, the centre and the south-east corner.
    fn sparse_blocks(w: u32, h: u32) -> Vec<PixelRect> {
        let b = 1024;
        let corners = [(0, 0), (w / 2 - b, h / 2 - b), (w - 2 * b, h - 2 * b)];
        corners
            .iter()
            .flat_map(|&(x, y)| {
                [(0, 0), (b, 0), (0, b), (b, b)].map(|(dx, dy)| PixelRect {
                    x0: x + dx,
                    y0: y + dy,
                    w: b,
                    h: b,
                })
            })
            .collect()
    }

    fn sparse_export(
        format: ExportFormat,
        w: u32,
        h: u32,
    ) -> (tempfile::TempDir, PathBuf, OffsetFile, Pattern) {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join(format!("big.{}", format.extension()));
        let src = Pattern(Region::on_grid(1.0, 0, 0, w, h));
        let file = OffsetFile::create(&path, w, h, format).unwrap();
        (d, path, file, src)
    }

    fn assert_sparse(path: &Path, min_len: u64) {
        let meta = std::fs::metadata(path).unwrap();
        assert!(meta.len() > min_len, "{} bytes", meta.len());
        // Only the written blocks (and the header) take disk space.
        assert!(
            meta.blocks() * 512 < 64 << 20,
            "{} bytes on disk",
            meta.blocks() * 512
        );
    }

    #[test]
    fn sparse_r16_above_4_gib_has_its_blocks_at_the_right_offsets() {
        let (w, h) = (49_152, 49_152);
        let norm = Norm::new(0.0, 4095.0);
        let format = ExportFormat::Raw {
            format: RawFormat::R16,
            norm,
        };
        let (_d, path, file, src) = sparse_export(format, w, h);
        let blocks = sparse_blocks(w, h);
        let t = Threads::new(4);
        write_blocks(&src, &file, &blocks, t.get()).unwrap();
        let layout = file.layout();
        file.finish().unwrap();
        assert_sparse(&path, 4 << 30);
        let f = File::open(&path).unwrap();
        for rect in blocks.iter().step_by(3) {
            let want = Samples::U16 { norm }
                .encode(&src.read(rect.region_in(&src.0)).unwrap())
                .unwrap();
            let row_bytes = rect.w as usize * 2;
            for r in [0, rect.h - 1] {
                let mut got = vec![0u8; row_bytes];
                f.read_exact_at(&mut got, layout.offset(rect.x0, rect.y0 + r))
                    .unwrap();
                assert_eq!(
                    got,
                    want[r as usize * row_bytes..(r as usize + 1) * row_bytes]
                );
            }
        }
        assert!(layout.offset(w - 1, h - 1) > 1 << 32);
        let mut gap = [1u8; 2];
        f.read_exact_at(&mut gap, layout.offset(w / 4, h / 4))
            .unwrap();
        assert_eq!(gap, [0, 0]);
    }

    #[test]
    fn sparse_bigtiff_above_4_gib_reads_back_with_an_independent_decoder() {
        let (w, h) = (65_536, 40_000);
        let norm = Norm::new(0.0, 4095.0);
        let format = ExportFormat::Tiff(Samples::U16 { norm });
        let (_d, path, file, src) = sparse_export(format, w, h);
        let blocks = sparse_blocks(w, h);
        let t = Threads::new(4);
        write_blocks(&src, &file, &blocks, t.get()).unwrap();
        file.finish().unwrap();
        assert_sparse(&path, BIGTIFF_ABOVE);
        let mut dec =
            tiff::decoder::Decoder::new(std::io::BufReader::new(File::open(&path).unwrap()))
                .unwrap()
                .with_limits(tiff::decoder::Limits::unlimited());
        assert_eq!(dec.dimensions().unwrap(), (w, h));
        let (_, rows_per_strip) = dec.chunk_dimensions();
        for rect in [blocks[0], blocks[7], blocks[11]] {
            let want = Samples::U16 { norm }
                .encode(&src.read(rect.region_in(&src.0)).unwrap())
                .unwrap();
            for r in [0, rect.h / 2, rect.h - 1] {
                let y = rect.y0 + r;
                let strip = dec.read_chunk(y / rows_per_strip).unwrap();
                let tiff::decoder::DecodingResult::U16(strip) = strip else {
                    panic!("not u16");
                };
                let row = &strip[((y % rows_per_strip) * w) as usize..][..w as usize];
                let got: Vec<u8> = row[rect.x0 as usize..(rect.x0 + rect.w) as usize]
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                let at = r as usize * rect.w as usize * 2;
                assert_eq!(got, want[at..at + rect.w as usize * 2]);
            }
        }
    }

    #[test]
    fn rounds_hold_about_the_pixel_budget_and_never_split_an_item() {
        let items = [BATCH_PIXELS / 2, BATCH_PIXELS / 2, 1, BATCH_PIXELS * 3, 5];
        let rounds = batches(&items, |&p| p);
        let sizes: Vec<usize> = rounds.iter().map(|r| r.len()).collect();
        assert_eq!(sizes, [2, 1, 1, 1]);
        assert!(batches(&[] as &[u64], |&p| p).is_empty());
    }

    #[test]
    fn png_bands_follow_the_source_blocks_within_the_budget() {
        assert_eq!(rows_per_band(1000, 64), 64);
        assert_eq!(rows_per_band(1 << 24, 2048), 2);
        assert_eq!(rows_per_band(u32::MAX, 2048), 1);
        assert_eq!(bands_from_north(70, 32), [(0, 6), (6, 32), (38, 32)]);
        assert_eq!(bands_from_north(64, 32), [(0, 32), (32, 32)]);
        assert_eq!(bands_from_north(5, 32), [(0, 5)]);
    }

    #[test]
    fn exported_files_are_accepted_by_imagemagick() {
        let Ok(probe) = std::process::Command::new("identify")
            .arg("-version")
            .output()
        else {
            eprintln!("ImageMagick identify is not installed; skipped");
            return;
        };
        assert!(probe.status.success());
        let d = tempfile::tempdir().unwrap();
        let t = Threads::new(2);
        let region = Region::on_grid(1.0, 0, 0, 70, 50);
        let mut m = ExportManifest::default();
        let cases = [
            (
                "u8.tif",
                ExportFormat::Tiff(Samples::U8 {
                    norm: HEIGHT_NORM,
                    dither: false,
                }),
                terrain(region),
                "8-bit",
            ),
            (
                "u16.tif",
                ExportFormat::Tiff(Samples::U16 { norm: HEIGHT_NORM }),
                terrain(region),
                "16-bit",
            ),
            (
                "f32.tif",
                ExportFormat::Tiff(Samples::F32),
                terrain(region),
                "32-bit",
            ),
            (
                "rgba.tif",
                ExportFormat::Tiff(Samples::Rgba8 { dither: true }),
                colour(region),
                "8-bit sRGB",
            ),
            (
                "h.png",
                ExportFormat::Png16 { norm: HEIGHT_NORM },
                terrain(region),
                "16-bit",
            ),
        ];
        for (rel, format, field, want) in cases {
            export_single_file(&field, format, d.path(), rel, t.get(), &mut m).unwrap();
            let out = std::process::Command::new("identify")
                .arg(d.path().join(rel))
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && text.contains("70x50") && text.contains(want),
                "{rel}: {text}"
            );
        }
    }

    fn peak_rss_mib() -> u64 {
        let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        status
            .lines()
            .find_map(|l| l.strip_prefix("VmHWM:"))
            .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
            .map_or(0, |kib| kib >> 10)
    }

    /// Speed and memory of the exports of a 16K store (handoff B3). Run alone:
    /// `cargo test -p terrane-core --lib -- --ignored --exact io::tiles_out::tests::measure_16k_exports --nocapture`.
    #[test]
    #[ignore = "measurement: writes about 2.5 GB and takes about a minute"]
    fn measure_16k_exports() {
        let side = 16_384;
        let d = tempfile::tempdir().unwrap();
        let region = Region::on_grid(1.0, 0, 0, side, side);
        let layers = vec![LayerSpec::new("height", FieldKind::Height, Codec::F32Lz4)];
        let store = TileStore::create(
            &d.path().join("store"),
            StoreManifest::new(region, 2048, layers),
            StoreOptions::default(),
        )
        .unwrap();
        let m = store.manifest().clone();
        let src = Pattern(region);
        for ty in 0..m.tiles_y(0) {
            for tx in 0..m.tiles_x(0) {
                let k = store.key("height", 0, tx, ty).unwrap();
                let tile = src.read(m.tile_region(0, tx, ty).unwrap()).unwrap();
                store.write_tile(k, tile).unwrap();
            }
        }
        store.clear_ram();
        let t = Threads::new(4);
        let src = StoreSource::new(&store, "height", 0).unwrap();
        let norm = Norm::new(0.0, 4095.0);
        let mut man = ExportManifest::default();
        let out = d.path().join("out");
        let timed = |what: &str, f: &mut dyn FnMut() -> ExportReport| {
            // Writing 5 to clear_refs resets the peak RSS (proc(5)), so each line has its own.
            let _ = std::fs::write("/proc/self/clear_refs", "5");
            let start = std::time::Instant::now();
            let r = f();
            let s = start.elapsed().as_secs_f64();
            eprintln!(
                "{what}: {} files, {:.0} MiB in {s:.1} s = {:.0} Mpx/s, peak RSS {} MiB",
                r.files,
                r.bytes as f64 / (1 << 20) as f64,
                region.pixel_count() as f64 / s / 1e6,
                peak_rss_mib()
            );
        };
        let png = ExportFormat::Png16 { norm };
        timed("tile set png16 1025 shared", &mut || {
            export_tile_set(&src, &spec(png, 1025, true, false), &out, t.get(), &mut man).unwrap()
        });
        for (rel, f) in [
            ("h.png", png),
            (
                "h.r16",
                ExportFormat::Raw {
                    format: RawFormat::R16,
                    norm,
                },
            ),
            ("h.tif", ExportFormat::Tiff(Samples::U16 { norm })),
        ] {
            timed(rel, &mut || {
                export_single_file(&src, f, &out, rel, t.get(), &mut man).unwrap()
            });
        }
    }

    #[test]
    fn a_failed_export_leaves_no_part_file() {
        let d = tempfile::tempdir().unwrap();
        let t = Threads::new(1);
        let path = d.path().join("x.r32");
        let raw = ExportFormat::Raw {
            format: RawFormat::R32,
            norm: HEIGHT_NORM,
        };
        let file = OffsetFile::create(&path, 10, 10, raw).unwrap();
        let src = Pattern(Region::on_grid(1.0, 0, 0, 10, 10));
        let outside = [PixelRect {
            x0: 8,
            y0: 0,
            w: 4,
            h: 4,
        }];
        assert!(write_blocks(&src, &file, &outside, t.get()).is_err());
        drop(file);
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
    }
}
