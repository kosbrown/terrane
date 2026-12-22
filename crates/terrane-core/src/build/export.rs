//! Export of Output nodes (plan 2.5 "Build driver" step 7, plan 5 "Formats").
//!
//! Owner: B2. The build stores every raster an Output node writes as a layer of the scratch
//! tile store; this module turns those layers (and point sets) into files: PNG (streamed by
//! bands of rows), WebP, TIFF, OpenEXR, RAW with its JSON sidecar (written tile by tile at
//! file offsets), OBJ and PLY grid meshes (terrain, and a water surface when the Output's
//! `mask` input is connected), and CSV or PLY point clouds. Direct and tiled builds use the same
//! path, so both give the same files.
//!
//! [`OutputSettings`] reads the parameters of an Output node (`basic.output`, tag `output`) by
//! their stable ids, listed in `terrane-pack-basic/src/output.rs`. terrane-core cannot depend on
//! a pack, so the typed form is repeated here; the ids and option ids are the interface.
//!
//! Tile-set layouts are written by B3's tile-set writer (`io/tiles_out.rs`); until it exists
//! this module refuses them with [`ExportError::NotAvailable`]. The Splat RGBA and Normal map
//! layouts (HL1) are written by [`crate::build::export_splat`], the Adaptive mesh layout (HL10)
//! by [`crate::build::export_mesh`].

use crate::build::export_mesh::export_adaptive_mesh;
use crate::build::export_splat::{NormalConvention, SplatPreset, export_normal_map, export_splat};
use crate::field::{Field, FieldKind};
use crate::graph::{NodeId, PortRef};
use crate::io::common::{IoError, MAX_MESH_VERTS, MAX_PNG_PX, Norm, write_file_with};
use crate::io::image_out::{
    ExrPrecision, FieldEncoding, PngLayout, PngRowWriter, encode_field, rgba8_from_field,
    u8_from_field, u16_from_field, write_tiff_u8,
};
use crate::io::mesh_out::{GridMesh, GridMeshOptions};
use crate::io::points_out::{write_points_csv, write_points_ply};
use crate::io::raw::{RawFormat, RawSidecar, RawWriter};
use crate::ops::resample::Filter;
use crate::params::Params;
use crate::points::PointSet;
use crate::region::Region;
use crate::tile::store::{TileError, TileStore};
use crate::world::WorldInfo;
use std::path::Path;
use thiserror::Error;

/// The tag of Output nodes.
pub const OUTPUT_TAG: &str = "output";
/// Default base name of the files (the same as the Output node's).
pub const DEFAULT_NAME: &str = "terrain";
/// Largest single-file raster held in memory for formats that are not streamed (TIFF, EXR,
/// WebP): 4 GiB of f32 values. Larger layers are written as PNG (streamed), RAW or tiles.
pub const MAX_IN_MEMORY_BYTES: u64 = 4 << 30;

/// Errors of an export.
#[derive(Debug, Error)]
pub enum ExportError {
    #[error("{0}")]
    Io(#[from] IoError),
    #[error("scratch store: {0}")]
    Tile(#[from] TileError),
    /// The Output node's settings cannot be written.
    #[error("Output {node:?}: {msg}")]
    Settings { node: NodeId, msg: String },
    /// The combination is valid but not written by this version.
    #[error("Output {node:?}: {msg}")]
    NotAvailable { node: NodeId, msg: String },
}

macro_rules! options {
    ($(#[$m:meta])* $name:ident { $($var:ident = $id:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($var),+ }

        impl $name {
            /// The option id of the Output node's parameter.
            pub fn id(self) -> &'static str {
                match self { $($name::$var => $id),+ }
            }

            /// The value of an option id.
            pub fn parse(s: &str) -> Option<Self> {
                match s { $($id => Some($name::$var),)+ _ => None }
            }
        }
    };
}

options!(
    /// The input an Output node writes.
    OutPort { Height = "height", Mask = "mask", Color = "color", Points = "points" }
);
options!(
    /// The file format.
    OutFormat {
        Png = "png", Webp = "webp", Tiff = "tiff", Exr = "exr", Raw = "raw", Obj = "obj",
        PlyMesh = "ply_mesh", Csv = "csv", PlyPoints = "ply_points", Glb = "glb",
    }
);
options!(
    /// Bits per value.
    OutDepth { U8 = "u8", U16 = "u16", F16 = "f16", F32 = "f32" }
);
options!(
    /// One file, a tile set, a splat set (HL1), a normal map (HL1) or an adaptive mesh (HL10).
    OutLayout {
        Single = "single", Tiles = "tiles", Splat = "splat", NormalMap = "normal_map",
        AdaptiveMesh = "adaptive_mesh",
    }
);
options!(
    /// How heights become file values.
    OutNorm { World = "world", Measured = "measured" }
);

impl OutPort {
    /// The field kind of a raster port; `None` for points.
    pub fn field_kind(self) -> Option<FieldKind> {
        match self {
            OutPort::Height => Some(FieldKind::Height),
            OutPort::Mask => Some(FieldKind::Mask),
            OutPort::Color => Some(FieldKind::Color),
            OutPort::Points => None,
        }
    }
}

/// The export settings of one Output node.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputSettings {
    pub port: OutPort,
    pub name: String,
    pub format: OutFormat,
    pub depth: OutDepth,
    pub layout: OutLayout,
    pub tile_size: u32,
    pub shared_edge: bool,
    pub y_up: bool,
    pub naming: String,
    pub normalization: OutNorm,
    pub skirt: bool,
    /// File set of the Splat RGBA layout (HL1).
    pub splat_preset: SplatPreset,
    /// Green channel of the Normal map layout (HL1).
    pub normal_convention: NormalConvention,
    /// Gradient factor of the Normal map layout (HL1).
    pub normal_strength: f64,
    /// Largest vertical error of the Adaptive mesh layout in metres (HL10).
    pub mesh_max_error: f64,
    /// Largest triangle count of the Adaptive mesh layout (HL10).
    pub mesh_max_triangles: u64,
}

/// Default gradient factor of a normal map (the height as it is).
pub const DEFAULT_NORMAL_STRENGTH: f64 = 1.0;
/// Default largest vertical error of an adaptive mesh in metres (the same as the Output node's
/// `mesh_error` default).
pub const DEFAULT_MESH_MAX_ERROR: f64 = 1.0;
/// Default largest triangle count of an adaptive mesh (the Output node's `mesh_triangles`).
pub const DEFAULT_MESH_MAX_TRIANGLES: u64 = 1_000_000;

fn option<T>(p: &Params, id: &str, parse: fn(&str) -> Option<T>) -> Result<T, String> {
    let s = p.choice(id).map_err(|e| e.to_string())?;
    parse(s).ok_or_else(|| format!("unknown option `{s}` of `{id}`"))
}

/// An option that graphs saved before HL1 do not carry: absent means `default`.
fn option_or<T>(
    p: &Params,
    id: &str,
    parse: fn(&str) -> Option<T>,
    default: T,
) -> Result<T, String> {
    match p.get(id) {
        None => Ok(default),
        Some(_) => option(p, id, parse),
    }
}

/// A number that older graphs do not carry: absent means `default`.
fn float_or(p: &Params, id: &str, default: f64) -> Result<f64, String> {
    match p.get(id) {
        None => Ok(default),
        Some(_) => p.float(id).map_err(|e| e.to_string()),
    }
}

impl OutputSettings {
    /// Read the settings from the normalised parameters of an Output node.
    pub fn from_params(p: &Params) -> Result<Self, String> {
        let text = |id: &str| p.text(id).map(str::to_string).map_err(|e| e.to_string());
        let flag = |id: &str| p.bool(id).map_err(|e| e.to_string());
        Ok(Self {
            port: option(p, "port", OutPort::parse)?,
            name: text("name")?,
            format: option(p, "format", OutFormat::parse)?,
            depth: option(p, "depth", OutDepth::parse)?,
            layout: option(p, "layout", OutLayout::parse)?,
            tile_size: p.int("tile_size").map_err(|e| e.to_string())?.max(1) as u32,
            shared_edge: flag("shared_edge")?,
            y_up: flag("y_up")?,
            naming: text("naming")?,
            normalization: option(p, "normalization", OutNorm::parse)?,
            skirt: flag("skirt")?,
            splat_preset: option_or(p, "splat_preset", SplatPreset::parse, SplatPreset::Unity)?,
            normal_convention: option_or(
                p,
                "normal_convention",
                NormalConvention::parse,
                NormalConvention::OpenGl,
            )?,
            normal_strength: float_or(p, "normal_strength", DEFAULT_NORMAL_STRENGTH)?,
            mesh_max_error: float_or(p, "mesh_error", DEFAULT_MESH_MAX_ERROR)?,
            mesh_max_triangles: match p.get("mesh_triangles") {
                None => DEFAULT_MESH_MAX_TRIANGLES,
                Some(_) => p.int("mesh_triangles").map_err(|e| e.to_string())?.max(0) as u64,
            },
        })
    }

    /// The base name (`name`, or [`DEFAULT_NAME`]).
    pub fn name_or_default(&self) -> &str {
        if self.name.trim().is_empty() {
            DEFAULT_NAME
        } else {
            self.name.trim()
        }
    }

    /// The file name of a single-file output: the naming template (default `{name}`) with
    /// `{name}` and `{channel}` filled in and position tokens at 0, plus the extension.
    pub fn file_name(&self) -> String {
        let template = if self.naming.trim().is_empty() {
            "{name}"
        } else {
            self.naming.trim()
        };
        let stem = template
            .replace("{name}", self.name_or_default())
            .replace("{channel}", self.port.id());
        let stem = ["{x}", "{y}", "{row}", "{col}", "{lod}"]
            .iter()
            .fold(stem, |s, t| s.replace(t, "0"));
        format!("{stem}.{}", self.extension())
    }

    /// The file extension.
    pub fn extension(&self) -> &'static str {
        match (self.format, self.depth) {
            (OutFormat::Png, _) => "png",
            (OutFormat::Webp, _) => "webp",
            (OutFormat::Tiff, _) => "tif",
            (OutFormat::Exr, _) => "exr",
            (OutFormat::Raw, OutDepth::F32 | OutDepth::F16) => "r32",
            (OutFormat::Raw, _) => "r16",
            (OutFormat::Obj, _) => "obj",
            (OutFormat::PlyMesh | OutFormat::PlyPoints, _) => "ply",
            (OutFormat::Csv, _) => "csv",
            (OutFormat::Glb, _) => "glb",
        }
    }

    /// True for OBJ and PLY grid meshes (the Adaptive mesh layout is written by
    /// [`crate::build::export_mesh`]).
    pub fn is_mesh(&self) -> bool {
        matches!(self.format, OutFormat::Obj | OutFormat::PlyMesh)
    }

    /// The format name written into the manifest.
    pub fn format_name(&self) -> &'static str {
        match self.format {
            OutFormat::Raw => self.extension(),
            f => f.id(),
        }
    }

    /// Bytes per pixel of the file (uncompressed; an upper bound for PNG, WebP and EXR).
    /// A splat set adds these bytes once per layer (see [`PlannedOutput::file_bytes_per_px`]).
    pub fn file_bytes_per_px(&self) -> u64 {
        let channels: u64 = match (self.layout, self.port) {
            (OutLayout::NormalMap, _) => 3,
            (OutLayout::Splat, _) => 1,
            (_, OutPort::Color) => 4,
            _ => 1,
        };
        let sample = match self.depth {
            OutDepth::U8 => 1,
            OutDepth::U16 | OutDepth::F16 => 2,
            OutDepth::F32 => 4,
        };
        channels * sample
    }
}

/// One stored layer of an Output node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputLayer {
    /// The port of the Output node (`height`, `mask`, `color`), or `layers<i>` for slot `i` of
    /// the splat input.
    pub port: String,
    pub kind: FieldKind,
    /// Layer name in the scratch store (`n<id>-<port>`).
    pub layer: String,
    /// The port the sweep evaluates for this layer: `None` for the Output node's own output
    /// `port`; the connected source for a splat layer (the Output node has no output per
    /// slot of a variadic input).
    pub source: Option<PortRef>,
}

impl OutputLayer {
    /// The layer of port `port` of Output node `node`.
    pub fn new(node: NodeId, port: &str, kind: FieldKind) -> Self {
        Self {
            port: port.into(),
            kind,
            layer: format!("n{}-{port}", node.0),
            source: None,
        }
    }

    /// Splat layer `slot` of Output node `node`, read from the source connected to that slot.
    pub fn splat(node: NodeId, slot: usize, source: PortRef) -> Self {
        Self {
            source: Some(source),
            ..Self::new(node, &format!("{SPLAT_INPUT}{slot}"), FieldKind::Mask)
        }
    }

    /// The port the sweep evaluates for this layer of Output node `node`.
    pub fn target(&self, node: NodeId) -> PortRef {
        self.source
            .clone()
            .unwrap_or_else(|| PortRef::new(node, &self.port))
    }
}

/// The variadic mask input of the Output node whose slots are the splat layers (HL1).
pub const SPLAT_INPUT: &str = "layers";

/// An Output node of a build: its settings and the layers the sweep stores for it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedOutput {
    pub node: NodeId,
    pub label: String,
    pub settings: OutputSettings,
    /// Raster layers (empty for points). The first is the written port; a mesh with a
    /// connected `mask` input also stores the mask (water surface masked to depth > 0).
    pub layers: Vec<OutputLayer>,
}

impl PlannedOutput {
    /// Bytes per pixel of all files of this output (uncompressed upper bound).
    pub fn file_bytes_per_px(&self) -> u64 {
        let per_layer = self.settings.file_bytes_per_px();
        match self.settings.layout {
            OutLayout::Splat => per_layer * self.layers.len().div_ceil(4) as u64 * 4,
            _ => per_layer,
        }
    }

    /// True when the output writes a point set (evaluated once, not tiled).
    pub fn is_points(&self) -> bool {
        self.settings.port == OutPort::Points
    }

    /// The mask layer of a water-surface mesh.
    pub fn water_mask(&self) -> Option<&OutputLayer> {
        if self.settings.is_mesh() {
            self.layers.iter().find(|l| l.port == "mask")
        } else {
            None
        }
    }

    /// Why this output cannot be written by this version (`None` when it can).
    pub fn unavailable(&self) -> Option<String> {
        let s = &self.settings;
        if s.layout == OutLayout::Tiles {
            return Some("tile sets are written by the tile-set writer, which is not part of this build yet; use a single file".into());
        }
        if s.format == OutFormat::Glb && s.layout != OutLayout::AdaptiveMesh {
            return Some("GLB mesh is written with the Adaptive mesh layout".into());
        }
        if s.format == OutFormat::Tiff && s.port == OutPort::Color {
            return Some("colour TIFF is not written; use PNG, WebP or OpenEXR".into());
        }
        None
    }
}

/// A file the export wrote, for the manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct WrittenFile {
    /// Path relative to the output folder.
    pub rel: String,
    pub format: String,
    pub meta: Vec<(String, serde_json::Value)>,
}

/// What an export reads from.
pub struct ExportSource<'a> {
    pub store: &'a TileStore,
    pub world: &'a WorldInfo,
    /// The build region (the store's level 0).
    pub region: Region,
    pub out_dir: &'a Path,
}

/// Write one Output node. `points` is the evaluated point set of a points output.
pub fn export_output(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    points: Option<&PointSet>,
) -> Result<Vec<WrittenFile>, ExportError> {
    if let Some(msg) = out.unavailable() {
        return Err(ExportError::NotAvailable {
            node: out.node,
            msg,
        });
    }
    std::fs::create_dir_all(src.out_dir).map_err(|e| IoError::os(src.out_dir, &e))?;
    match out.settings.layout {
        OutLayout::Splat => return export_splat(src, out),
        OutLayout::NormalMap => return export_normal_map(src, out),
        OutLayout::AdaptiveMesh => return export_adaptive_mesh(src, out),
        OutLayout::Single | OutLayout::Tiles => {}
    }
    let rel = out.settings.file_name();
    let path = src.out_dir.join(&rel);
    let mut meta = vec![("node".to_string(), serde_json::json!(out.node.0))];
    if out.is_points() {
        let count = write_points(&path, out, points)?;
        meta.push(("points".into(), serde_json::json!(count)));
    } else if out.settings.is_mesh() {
        let [verts, tris] = write_mesh(src, out, &path)?;
        meta.push(("vertices".into(), serde_json::json!(verts)));
        meta.push(("triangles".into(), serde_json::json!(tris)));
    } else {
        let norm = write_raster(src, out, &path)?;
        meta.push(("width".into(), serde_json::json!(src.region.w)));
        meta.push(("height".into(), serde_json::json!(src.region.h)));
        meta.push(("range".into(), serde_json::json!([norm.lo, norm.hi])));
    }
    Ok(vec![WrittenFile {
        rel,
        format: out.settings.format_name().into(),
        meta,
    }])
}

pub(crate) fn settings_error(out: &PlannedOutput, msg: impl Into<String>) -> ExportError {
    ExportError::Settings {
        node: out.node,
        msg: msg.into(),
    }
}

// ---- points ----

fn write_points(
    path: &Path,
    out: &PlannedOutput,
    points: Option<&PointSet>,
) -> Result<u64, ExportError> {
    let empty = PointSet::default();
    let set = points.unwrap_or(&empty);
    match out.settings.format {
        OutFormat::Csv => Ok(write_points_csv(path, set)?),
        OutFormat::PlyPoints => Ok(write_points_ply(path, set)?),
        _ => Err(settings_error(
            out,
            "points are written as CSV or PLY points",
        )),
    }
}

// ---- meshes ----

/// The pixel-size factor that keeps a mesh of `region` within [`MAX_MESH_VERTS`] per side.
pub fn mesh_coarsen_factor(region: &Region) -> u32 {
    let side = region.w.max(region.h);
    side.div_ceil(MAX_MESH_VERTS).max(1)
}

fn write_mesh(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    path: &Path,
) -> Result<[u64; 2], ExportError> {
    let height_layer = out
        .layers
        .first()
        .ok_or_else(|| settings_error(out, "no height layer"))?;
    let grid = src.region.coarsen(mesh_coarsen_factor(&src.region));
    let height = src
        .store
        .read_region(&height_layer.layer, grid, Filter::Area)?;
    let mask = match out.water_mask() {
        Some(l) => Some(src.store.read_region(&l.layer, grid, Filter::Area)?),
        None => None,
    };
    let skirt = out.settings.skirt.then(|| skirt_depth(&height, src.world));
    let mesh = GridMesh::new(
        &height,
        GridMeshOptions {
            skirt,
            mask: mask.as_ref(),
            origin: src.world.rect.min,
            ..GridMeshOptions::default()
        },
    )?;
    let counts = [mesh.vertex_count(), mesh.triangle_count()];
    write_file_with(path, |w| match out.settings.format {
        OutFormat::Obj => mesh.write_obj(w),
        _ => mesh.write_ply(w),
    })?;
    Ok(counts)
}

/// Skirt depth: from each edge vertex down to the lowest height of the mesh (at least 1 m).
fn skirt_depth(height: &Field, world: &WorldInfo) -> f32 {
    let (lo, hi) = height
        .min_max(0)
        .unwrap_or((world.height_range.0, world.height_range.1));
    (hi - lo).max(1.0)
}

// ---- rasters ----

/// The value range a raster is written with.
fn raster_norm(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    layer: &str,
) -> Result<Norm, ExportError> {
    match (out.settings.port, out.settings.normalization) {
        (OutPort::Height, OutNorm::World) => Ok(Norm::new(
            src.world.height_range.0,
            src.world.height_range.1,
        )),
        (OutPort::Height, OutNorm::Measured) => measured_range(src.store, layer),
        _ => Ok(Norm::unit()),
    }
}

/// The finite range of channel 0 over every stored tile of a layer.
pub fn measured_range(store: &TileStore, layer: &str) -> Result<Norm, ExportError> {
    let mut range: Option<(f32, f32)> = None;
    for [tx, ty] in store.tiles_done(layer, 0)? {
        let f = store.read_tile(store.key(layer, 0, tx, ty)?)?;
        if let Some((lo, hi)) = f.min_max(0) {
            range = Some(match range {
                Some((a, b)) => (a.min(lo), b.max(hi)),
                None => (lo, hi),
            });
        }
    }
    let (lo, hi) = range.unwrap_or((0.0, 1.0));
    Ok(Norm::new(lo, hi))
}

fn write_raster(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    path: &Path,
) -> Result<Norm, ExportError> {
    let layer = out
        .layers
        .first()
        .ok_or_else(|| settings_error(out, "no raster layer"))?;
    let norm = raster_norm(src, out, &layer.layer)?;
    let s = &out.settings;
    match s.format {
        OutFormat::Png => write_png_streamed(src, out, &layer.layer, norm, path)?,
        OutFormat::Raw => write_raw_tiles(src, out, &layer.layer, norm, path)?,
        OutFormat::Webp | OutFormat::Tiff | OutFormat::Exr => {
            write_in_memory(src, out, &layer.layer, norm, path)?
        }
        _ => {
            return Err(settings_error(
                out,
                format!("{} cannot hold a raster", s.format.id()),
            ));
        }
    }
    Ok(norm)
}

/// PNG, written north first in bands of tile rows read from the store.
fn write_png_streamed(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    layer: &str,
    norm: Norm,
    path: &Path,
) -> Result<(), ExportError> {
    let r = src.region;
    if r.w > MAX_PNG_PX || r.h > MAX_PNG_PX {
        return Err(settings_error(
            out,
            format!("PNG holds at most {MAX_PNG_PX} pixels per side; use RAW or tiles"),
        ));
    }
    let s = &out.settings;
    let layout = match (s.port, s.depth) {
        (OutPort::Color, _) => PngLayout::Rgba8,
        (_, OutDepth::U8) => PngLayout::Gray8,
        (_, OutDepth::U16) => PngLayout::Gray16,
        _ => return Err(settings_error(out, "PNG is 8-bit or 16-bit")),
    };
    let band_rows = src.store.manifest().tile_px.max(1);
    let mut writer = PngRowWriter::create(path, r.w, r.h, layout)?;
    let [ix, iy] = r.world_px();
    let mut top = i64::from(r.h);
    while top > 0 {
        let h = band_rows.min(top as u32);
        let band = Region::on_grid(r.px, ix, iy + top - i64::from(h), r.w, h);
        let f = src.store.read_region(layer, band, Filter::Nearest)?;
        write_png_band(&mut writer, &f, layout, norm)?;
        top -= i64::from(h);
    }
    writer.finish()?;
    Ok(())
}

/// One band of rows (north first) into the PNG writer.
fn write_png_band(
    writer: &mut PngRowWriter<std::io::BufWriter<std::fs::File>>,
    f: &Field,
    layout: PngLayout,
    norm: Norm,
) -> Result<(), ExportError> {
    let w = f.w() as usize;
    match layout {
        PngLayout::Gray16 => {
            for row in u16_from_field(f, 0, norm)?.chunks(w) {
                writer.write_row_u16(row)?;
            }
        }
        PngLayout::Gray8 => {
            for row in u8_from_field(f, 0, norm, true)?.chunks(w) {
                writer.write_row_u8(row)?;
            }
        }
        PngLayout::Rgba8 => {
            for row in rgba8_from_field(f, true)?.chunks(w * 4) {
                writer.write_row_u8(row)?;
            }
        }
    }
    Ok(())
}

/// RAW, written stored tile by stored tile at file offsets (any size).
fn write_raw_tiles(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    layer: &str,
    norm: Norm,
    path: &Path,
) -> Result<(), ExportError> {
    let r = src.region;
    let format = match out.settings.depth {
        OutDepth::U16 => RawFormat::R16,
        OutDepth::F32 => RawFormat::R32,
        _ => return Err(settings_error(out, "RAW is 16-bit or 32-bit float")),
    };
    let mut side = RawSidecar::new(format, r.w, r.h, norm.lo, norm.hi);
    side.px_m = Some(r.px);
    side.origin_px = Some(r.world_px());
    let writer = RawWriter::create(path, side)?;
    for [tx, ty] in src.store.tiles_done(layer, 0)? {
        let f = src.store.read_tile(src.store.key(layer, 0, tx, ty)?)?;
        let [fx, fy] = f.region.world_px();
        let [ox, oy] = r.world_px();
        let x0 = (fx - ox) as u32;
        let y_north = (oy + i64::from(r.h) - (fy + i64::from(f.h()))) as u32;
        let rows: Vec<f32> = (0..f.h())
            .rev()
            .flat_map(|y| f.row(y).iter().copied())
            .collect();
        writer.write_block(x0, y_north, f.w(), f.h(), &rows)?;
    }
    writer.finish()?;
    Ok(())
}

/// TIFF, EXR and WebP: the whole layer is read into memory and encoded.
fn write_in_memory(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    layer: &str,
    norm: Norm,
    path: &Path,
) -> Result<(), ExportError> {
    let r = src.region;
    let channels = u64::from(out.layers.first().map_or(1, |l| l.kind.channels()));
    if r.pixel_count() * channels * 4 > MAX_IN_MEMORY_BYTES {
        return Err(settings_error(
            out,
            "this layer is too large to encode in memory; use PNG, RAW or tiles",
        ));
    }
    let f = src.store.read_region(layer, r, Filter::Nearest)?;
    let s = &out.settings;
    let bytes = match (s.format, s.depth) {
        (OutFormat::Webp, _) => {
            encode_field(&as_rgba(&f, norm)?, FieldEncoding::WebP { dither: true })?
        }
        (OutFormat::Tiff, OutDepth::U8) => {
            let mut c = std::io::Cursor::new(Vec::new());
            write_tiff_u8(&mut c, f.w(), f.h(), &u8_from_field(&f, 0, norm, true)?)?;
            c.into_inner()
        }
        (OutFormat::Tiff, OutDepth::U16) => encode_field(&f, FieldEncoding::TiffU16 { norm })?,
        (OutFormat::Tiff, OutDepth::F32) => encode_field(&f, FieldEncoding::TiffF32)?,
        (OutFormat::Exr, OutDepth::F16) => encode_field(
            &f,
            FieldEncoding::Exr {
                precision: ExrPrecision::F16,
            },
        )?,
        (OutFormat::Exr, OutDepth::F32) => encode_field(
            &f,
            FieldEncoding::Exr {
                precision: ExrPrecision::F32,
            },
        )?,
        (fmt, d) => {
            return Err(settings_error(
                out,
                format!("{} cannot hold {} values", fmt.id(), d.id()),
            ));
        }
    };
    crate::io::common::write_file_atomic(path, &bytes)?;
    Ok(())
}

/// A mask as an RGBA grey image (WebP is RGBA only); colour passes through.
fn as_rgba(f: &Field, norm: Norm) -> Result<Field, ExportError> {
    if f.channels == 4 {
        return Ok(f.clone());
    }
    Ok(Field::from_fn(FieldKind::Color, f.region, |x, y, c| {
        if c == 3 {
            1.0
        } else {
            let v = f.get(x, y, 0).unwrap_or(0.0);
            let u = norm.to_unit(v);
            terrane_color::oklab::srgb_decode(u)
        }
    }))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::params::ParamValue;
    use crate::tile::codec::Codec;
    use crate::tile::store::{LayerSpec, StoreManifest, StoreOptions};

    fn params(pairs: &[(&str, ParamValue)]) -> Params {
        let e = |s: &str| ParamValue::Enum(s.into());
        let mut p = Params::new()
            .with("port", e("height"))
            .with("name", ParamValue::Text(String::new()))
            .with("format", e("png"))
            .with("depth", e("u16"))
            .with("layout", e("single"))
            .with("tile_size", ParamValue::Int(1024))
            .with("shared_edge", ParamValue::Bool(false))
            .with("y_up", ParamValue::Bool(false))
            .with("naming", ParamValue::Text(String::new()))
            .with("normalization", e("world"))
            .with("skirt", ParamValue::Bool(false));
        for (k, v) in pairs {
            p.set(*k, v.clone());
        }
        p
    }

    #[test]
    fn settings_read_every_id() {
        let s = OutputSettings::from_params(&params(&[])).unwrap();
        assert_eq!(s.port, OutPort::Height);
        assert_eq!(s.file_name(), "terrain.png");
        assert_eq!(s.file_bytes_per_px(), 2);
        let s = OutputSettings::from_params(&params(&[
            ("format", ParamValue::Enum("raw".into())),
            ("depth", ParamValue::Enum("f32".into())),
            ("name", ParamValue::Text("isle".into())),
            ("naming", ParamValue::Text("{name}_{channel}_{x}".into())),
        ]))
        .unwrap();
        assert_eq!(s.file_name(), "isle_height_0.r32");
        assert_eq!(s.format_name(), "r32");
        assert!(
            OutputSettings::from_params(&params(&[("port", ParamValue::Enum("x".into()))]))
                .is_err()
        );
        assert!(OutputSettings::from_params(&Params::new()).is_err());
        for f in [
            "png",
            "webp",
            "tiff",
            "exr",
            "raw",
            "obj",
            "ply_mesh",
            "csv",
            "ply_points",
            "glb",
        ] {
            assert_eq!(OutFormat::parse(f).unwrap().id(), f);
        }
    }

    fn store_with(dir: &Path, region: Region, f: impl Fn(u32, u32) -> f32) -> TileStore {
        let m = StoreManifest::new(
            region,
            16,
            vec![
                LayerSpec::new("n1-height", FieldKind::Height, Codec::F32Lz4),
                LayerSpec::new("n1-mask", FieldKind::Mask, Codec::F32Lz4),
            ],
        );
        let store = TileStore::create(dir, m, StoreOptions::default()).unwrap();
        for (layer, kind) in [
            ("n1-height", FieldKind::Height),
            ("n1-mask", FieldKind::Mask),
        ] {
            for ty in 0..store.manifest().tiles_y(0) {
                for tx in 0..store.manifest().tiles_x(0) {
                    let k = store.key(layer, 0, tx, ty).unwrap();
                    let tr = store.tile_region(k).unwrap();
                    let [ox, oy] = tr.world_px();
                    let [rx, ry] = region.world_px();
                    let tile = Field::from_fn(kind, tr, |x, y, _| {
                        f((ox - rx) as u32 + x, (oy - ry) as u32 + y)
                    });
                    store.write_tile(k, tile).unwrap();
                }
            }
        }
        store
    }

    fn planned(pairs: &[(&str, ParamValue)], mask: bool) -> PlannedOutput {
        let settings = OutputSettings::from_params(&params(pairs)).unwrap();
        let mut layers = vec![OutputLayer::new(NodeId(1), "height", FieldKind::Height)];
        if mask {
            layers.push(OutputLayer::new(NodeId(1), "mask", FieldKind::Mask));
        }
        PlannedOutput {
            node: NodeId(1),
            label: "Out".into(),
            settings,
            layers,
        }
    }

    #[test]
    fn rasters_meshes_and_points_are_written() {
        let tmp = tempfile::tempdir().unwrap();
        let region = Region::on_grid(4.0, 0, 0, 40, 24);
        let store = store_with(&tmp.path().join("s"), region, |x, y| (x * 3 + y) as f32);
        let world = WorldInfo::default();
        let out_dir = tmp.path().join("out");
        let src = ExportSource {
            store: &store,
            world: &world,
            region,
            out_dir: &out_dir,
        };
        let e = |s: &str| ParamValue::Enum(s.into());
        let cases: Vec<(Vec<(&str, ParamValue)>, bool)> = vec![
            (vec![], false),
            (vec![("depth", e("u8"))], false),
            (
                vec![("format", e("raw")), ("name", ParamValue::Text("r".into()))],
                false,
            ),
            (
                vec![
                    ("format", e("tiff")),
                    ("name", ParamValue::Text("t".into())),
                ],
                false,
            ),
            (vec![("format", e("exr")), ("depth", e("f32"))], false),
            (
                vec![("format", e("obj")), ("skirt", ParamValue::Bool(true))],
                false,
            ),
            (
                vec![
                    ("format", e("ply_mesh")),
                    ("name", ParamValue::Text("water".into())),
                ],
                true,
            ),
        ];
        for (pairs, mask) in cases {
            let out = planned(&pairs, mask);
            let files = export_output(&src, &out, None).unwrap();
            let p = out_dir.join(&files[0].rel);
            assert!(p.metadata().unwrap().len() > 0, "{}", files[0].rel);
        }
        // the PNG round trips through the reader, north first
        let img = crate::io::image_in::read_image(&out_dir.join("terrain.exr")).unwrap();
        assert_eq!((img.w, img.h), (40, 24));
        assert_eq!(img.get(1, 23, 0), Some(3.0));
        let raw = crate::io::raw::read_raw(&out_dir.join("r.r16")).unwrap();
        assert_eq!(raw.sidecar.origin_px, Some([0, 0]));
        let pts = PointSet::default();
        let mut out = planned(&[("port", e("points")), ("format", e("csv"))], false);
        out.layers.clear();
        let files = export_output(&src, &out, Some(&pts)).unwrap();
        assert_eq!(files[0].rel, "terrain.csv");
    }

    #[test]
    fn unavailable_and_bad_combinations_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let region = Region::on_grid(4.0, 0, 0, 16, 16);
        let store = store_with(&tmp.path().join("s"), region, |x, _| x as f32);
        let world = WorldInfo::default();
        let src = ExportSource {
            store: &store,
            world: &world,
            region,
            out_dir: tmp.path(),
        };
        let e = |s: &str| ParamValue::Enum(s.into());
        let tiles = planned(&[("layout", e("tiles"))], false);
        assert!(matches!(
            export_output(&src, &tiles, None),
            Err(ExportError::NotAvailable { .. })
        ));
        let bad = planned(&[("depth", e("f16"))], false);
        assert!(matches!(
            export_output(&src, &bad, None),
            Err(ExportError::Settings { .. })
        ));
        assert_eq!(
            mesh_coarsen_factor(&Region::on_grid(1.0, 0, 0, 16384, 100)),
            4
        );
        assert_eq!(
            mesh_coarsen_factor(&Region::on_grid(1.0, 0, 0, 4096, 4096)),
            1
        );
    }

    #[test]
    fn measured_range_spans_every_tile() {
        let tmp = tempfile::tempdir().unwrap();
        let region = Region::on_grid(4.0, 0, 0, 40, 24);
        let store = store_with(tmp.path(), region, |x, y| x as f32 - y as f32);
        let n = measured_range(&store, "n1-height").unwrap();
        assert_eq!((n.lo, n.hi), (-23.0, 39.0));
    }
}
