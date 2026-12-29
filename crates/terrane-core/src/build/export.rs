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
//! Tile-set layouts are written by B3's tile-set writer (`io/tiles_out.rs`) straight from the
//! scratch store, in the pool and IO threads of [`ExportSource::threads`]. The Splat RGBA and
//! Normal map layouts (HL1) are written by [`crate::build::export_splat`], the Adaptive mesh
//! layout (HL10) by [`crate::build::export_mesh`], the USD scene layout (HL25) by
//! [`crate::build::export_usd`], the Tempestarium layout (X1) by
//! [`crate::build::export_tempestarium`].

use crate::build::export_mesh::{check_adaptive_mesh, check_mesh_settings, export_adaptive_mesh};
use crate::build::export_splat::{
    NormalConvention, SplatImage, SplatPreset, check_normal_map, check_splat, export_normal_map,
    export_splat, splat_images,
};
use crate::build::export_tempestarium::export_tempestarium;
use crate::build::export_usd::{SceneCurveSet, export_usd_scene};
use crate::field::{Field, FieldKind};
use crate::graph::{NodeId, PortRef};
use crate::io::common::{IoError, MAX_MESH_VERTS, MAX_PNG_PX, Norm, write_file_with};
use crate::io::image_out::{
    ExrPrecision, FieldEncoding, PngLayout, PngRowWriter, encode_field, rgba8_from_field,
    u8_from_field, u16_from_field, write_tiff_u8,
};
use crate::io::manifest::ExportManifest;
use crate::io::mesh_out::{GridMesh, GridMeshOptions};
use crate::io::points_out::{write_points_csv, write_points_ply};
use crate::io::raw::{RawFormat, RawSidecar, RawWriter};
use crate::io::tempestarium::TempestariumExport;
use crate::io::tiles_out::{
    ExportFormat, ExportThreads, NamingTemplate, Samples, StoreSource, TileSetSpec,
    check_tile_names, export_tile_set,
};
use crate::io::usda::{USDA_EXTENSION, UpAxis};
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
    /// One file, a tile set, a splat set (HL1), a normal map (HL1), an adaptive mesh (HL10),
    /// a USD scene (HL25) or the Tempestarium heightmap and settings (X1).
    OutLayout {
        Single = "single", Tiles = "tiles", Splat = "splat", NormalMap = "normal_map",
        AdaptiveMesh = "adaptive_mesh", UsdScene = "usd_scene", Tempestarium = "tempestarium",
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

    /// The name of the port in the app (the same as in the Output node).
    pub fn label(self) -> &'static str {
        match self {
            OutPort::Height => "Height",
            OutPort::Mask => "Mask",
            OutPort::Color => "Color",
            OutPort::Points => "Points",
        }
    }
}

impl OutFormat {
    /// The name of the format in the app (the same as in the Output node).
    pub fn label(self) -> &'static str {
        match self {
            OutFormat::Png => "PNG",
            OutFormat::Webp => "WebP",
            OutFormat::Tiff => "TIFF",
            OutFormat::Exr => "OpenEXR",
            OutFormat::Raw => "RAW",
            OutFormat::Obj => "OBJ mesh",
            OutFormat::PlyMesh => "PLY mesh",
            OutFormat::Csv => "CSV points",
            OutFormat::PlyPoints => "PLY points",
            OutFormat::Glb => "GLB mesh",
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
    /// Up axis of the USD scene layout (HL25).
    pub usd_up_axis: UpAxis,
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

/// A file name part (`name`, `naming`): a folder separator or `..` could write outside the
/// output folder, so both are refused.
fn file_part(id: &str, value: String) -> Result<String, String> {
    if value.contains(['/', '\\', '\0']) || value.contains("..") {
        return Err(format!(
            "`{id}` must not contain folders or `..`: {value:?}"
        ));
    }
    Ok(value)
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
    /// Read the settings from the normalised parameters of an Output node. A name or naming
    /// pattern that would place files outside the output folder is refused.
    pub fn from_params(p: &Params) -> Result<Self, String> {
        let text = |id: &str| p.text(id).map(str::to_string).map_err(|e| e.to_string());
        let flag = |id: &str| p.bool(id).map_err(|e| e.to_string());
        Ok(Self {
            port: option(p, "port", OutPort::parse)?,
            name: file_part("name", text("name")?)?,
            format: option(p, "format", OutFormat::parse)?,
            depth: option(p, "depth", OutDepth::parse)?,
            layout: option(p, "layout", OutLayout::parse)?,
            tile_size: p.int("tile_size").map_err(|e| e.to_string())?.max(1) as u32,
            shared_edge: flag("shared_edge")?,
            y_up: flag("y_up")?,
            naming: file_part("naming", text("naming")?)?,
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
            usd_up_axis: option_or(p, "usd_up_axis", UpAxis::parse, UpAxis::Z)?,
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
        if self.layout == OutLayout::UsdScene {
            return USDA_EXTENSION;
        }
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
        if self.layout == OutLayout::UsdScene {
            return USDA_EXTENSION;
        }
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
    /// The slot of a splat layer: the number of its material (0 for every other layer).
    pub slot: u32,
}

impl OutputLayer {
    /// The layer of port `port` of Output node `node`.
    pub fn new(node: NodeId, port: &str, kind: FieldKind) -> Self {
        Self {
            port: port.into(),
            kind,
            layer: format!("n{}-{port}", node.0),
            source: None,
            slot: 0,
        }
    }

    /// Splat layer `slot` of Output node `node`, read from the source connected to that slot.
    pub fn splat(node: NodeId, slot: u32, source: PortRef) -> Self {
        Self {
            source: Some(source),
            slot,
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
            OutLayout::Splat => {
                let channels: usize = self.splat_files().iter().map(|f| f.channels()).sum();
                per_layer * channels as u64
            }
            _ => per_layer,
        }
    }

    /// The files of the Splat RGBA layout.
    pub fn splat_files(&self) -> Vec<SplatImage> {
        let slots: Vec<u32> = self.layers.iter().map(|l| l.slot).collect();
        splat_images(
            self.settings.splat_preset,
            self.settings.name_or_default(),
            &slots,
        )
    }

    /// Why the export would refuse the settings of this output for a build of `region`: the
    /// format cannot hold the values, or two tiles get one name. The plan asks this before the
    /// sweep, because the export itself comes after hours of evaluation.
    pub fn settings_problem(&self, region: &Region) -> Option<String> {
        self.check_settings(region).err().map(|e| match e {
            ExportError::Settings { msg, .. } | ExportError::NotAvailable { msg, .. } => msg,
            other => other.to_string(),
        })
    }

    fn check_settings(&self, region: &Region) -> Result<(), ExportError> {
        match self.settings.layout {
            OutLayout::Splat => check_splat(self),
            OutLayout::NormalMap => check_normal_map(self),
            OutLayout::AdaptiveMesh => check_adaptive_mesh(self),
            OutLayout::UsdScene => check_mesh_settings(self),
            OutLayout::Tempestarium => Ok(()),
            OutLayout::Tiles => check_tile_set(self, region),
            OutLayout::Single if self.is_points() => check_points(self),
            OutLayout::Single if self.settings.is_mesh() => check_grid_mesh(self),
            OutLayout::Single => check_raster(self),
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
        if s.layout == OutLayout::Tiles && (self.is_points() || s.is_mesh()) {
            return Some("tile sets hold images; write meshes and points as a single file".into());
        }
        if s.format == OutFormat::Glb && s.layout != OutLayout::AdaptiveMesh {
            return Some("GLB mesh is written with the Adaptive mesh layout".into());
        }
        if s.layout == OutLayout::UsdScene && s.port != OutPort::Height {
            return Some("USD scene writes Height (with the points and curves wired in)".into());
        }
        if s.layout == OutLayout::Tempestarium && s.port != OutPort::Height {
            return Some("Tempestarium writes Height".into());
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
    /// The evaluation pool and IO threads the tile-set writer encodes and writes with.
    pub threads: ExportThreads<'a>,
}

/// Write one Output node. `points` is the evaluated point set of a points output.
pub fn export_output(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    points: Option<&PointSet>,
) -> Result<Vec<WrittenFile>, ExportError> {
    export_output_with(
        src,
        out,
        &OutputInputs {
            points,
            ..OutputInputs::default()
        },
    )
}

/// The evaluated non-raster inputs of an Output node.
#[derive(Clone, Copy, Debug, Default)]
pub struct OutputInputs<'a> {
    /// The point set of a points output, or of a USD scene with points wired in.
    pub points: Option<&'a PointSet>,
    /// The label of the node wired into Points (names the USD scene's points prim).
    pub points_label: Option<&'a str>,
    /// The curve sets wired into a USD scene's Curves input, in slot order.
    pub curves: &'a [SceneCurveSet],
    /// The image and settings of a Tempestarium output (X1), made from its CPU-evaluated height.
    pub tempestarium: Option<&'a TempestariumExport>,
}

/// Write one Output node with its evaluated point and curve inputs.
pub fn export_output_with(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    inputs: &OutputInputs<'_>,
) -> Result<Vec<WrittenFile>, ExportError> {
    let points = inputs.points;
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
        OutLayout::UsdScene => return export_usd_scene(src, out, inputs),
        OutLayout::Tempestarium => return export_tempestarium(src, out, inputs.tempestarium),
        OutLayout::Tiles => return write_tile_set(src, out),
        OutLayout::Single => {}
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

/// A port that the format cannot hold, in the words of the Output node.
fn wrong_port(out: &PlannedOutput) -> ExportError {
    let s = &out.settings;
    settings_error(
        out,
        format!(
            "{} cannot be written as {}.",
            s.port.label(),
            s.format.label()
        ),
    )
}

/// RAW has one channel, so a colour would lose two of its three.
fn check_raw_port(out: &PlannedOutput) -> Result<(), ExportError> {
    let s = &out.settings;
    if s.format == OutFormat::Raw && s.port == OutPort::Color {
        return Err(wrong_port(out));
    }
    Ok(())
}

// ---- points ----

fn check_points(out: &PlannedOutput) -> Result<(), ExportError> {
    match out.settings.format {
        OutFormat::Csv | OutFormat::PlyPoints => Ok(()),
        _ => Err(settings_error(
            out,
            "points are written as CSV or PLY points",
        )),
    }
}

fn write_points(
    path: &Path,
    out: &PlannedOutput,
    points: Option<&PointSet>,
) -> Result<u64, ExportError> {
    let empty = PointSet::default();
    let set = points.unwrap_or(&empty);
    check_points(out)?;
    Ok(match out.settings.format {
        OutFormat::Csv => write_points_csv(path, set)?,
        _ => write_points_ply(path, set)?,
    })
}

// ---- meshes ----

/// The pixel-size factor that keeps a mesh of `region` within [`MAX_MESH_VERTS`] per side.
pub fn mesh_coarsen_factor(region: &Region) -> u32 {
    let side = region.w.max(region.h);
    side.div_ceil(MAX_MESH_VERTS).max(1)
}

/// A grid mesh is made from heights: a mask or a colour is not in metres.
fn check_grid_mesh(out: &PlannedOutput) -> Result<(), ExportError> {
    if out.settings.port == OutPort::Height {
        Ok(())
    } else {
        Err(wrong_port(out))
    }
}

fn write_mesh(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
    path: &Path,
) -> Result<[u64; 2], ExportError> {
    check_grid_mesh(out)?;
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

/// One raster file: the format must hold the values. These are the pairs that the writers
/// below take; a colour PNG or TIFF is always 8-bit, for every Depth.
fn check_raster(out: &PlannedOutput) -> Result<(), ExportError> {
    check_raw_port(out)?;
    let s = &out.settings;
    let (ok, msg) = match s.format {
        OutFormat::Png => (
            s.port == OutPort::Color || matches!(s.depth, OutDepth::U8 | OutDepth::U16),
            "PNG is 8-bit or 16-bit".to_string(),
        ),
        OutFormat::Raw => (
            matches!(s.depth, OutDepth::U16 | OutDepth::F32),
            "RAW is 16-bit or 32-bit float".into(),
        ),
        OutFormat::Webp => (true, String::new()),
        OutFormat::Tiff | OutFormat::Exr => {
            let ok = match s.format {
                OutFormat::Tiff => s.port == OutPort::Color || s.depth != OutDepth::F16,
                _ => matches!(s.depth, OutDepth::F16 | OutDepth::F32),
            };
            let (f, d) = (s.format.id(), s.depth.id());
            (ok, format!("{f} cannot hold {d} values"))
        }
        f => (false, format!("{} cannot hold a raster", f.id())),
    };
    if ok {
        Ok(())
    } else {
        Err(settings_error(out, msg))
    }
}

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
    check_raster(out)?;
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
        (OutFormat::Tiff, _) if s.port == OutPort::Color => {
            ExportFormat::Tiff(Samples::Rgba8 { dither: true }).encode_file(&f)?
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

// ---- tile sets ----

/// The naming template of a tile set when the Output node's `naming` is empty.
pub const DEFAULT_TILE_NAMING: &str = "{name}_{x}_{y}";

/// The tile-set writer's format for the Output node's format and depth (B3 handoff, "Mapping
/// from ExportSettings"); the samples are quantised as in single files.
fn tile_format(out: &PlannedOutput, norm: Norm) -> Result<ExportFormat, ExportError> {
    check_raw_port(out)?;
    let s = &out.settings;
    let colour = s.port == OutPort::Color;
    Ok(match (s.format, s.depth) {
        (OutFormat::Png, _) if colour => ExportFormat::PngRgba8 { dither: true },
        (OutFormat::Png, OutDepth::U8) => ExportFormat::Png8 { norm, dither: true },
        (OutFormat::Png, OutDepth::U16) => ExportFormat::Png16 { norm },
        (OutFormat::Webp, _) => ExportFormat::WebP { dither: true },
        (OutFormat::Exr, OutDepth::F16) => ExportFormat::Exr {
            precision: ExrPrecision::F16,
        },
        (OutFormat::Exr, OutDepth::F32) => ExportFormat::Exr {
            precision: ExrPrecision::F32,
        },
        (OutFormat::Tiff, _) if colour => ExportFormat::Tiff(Samples::Rgba8 { dither: true }),
        (OutFormat::Tiff, OutDepth::U8) => ExportFormat::Tiff(Samples::U8 { norm, dither: true }),
        (OutFormat::Tiff, OutDepth::U16) => ExportFormat::Tiff(Samples::U16 { norm }),
        (OutFormat::Tiff, OutDepth::F32) => ExportFormat::Tiff(Samples::F32),
        (OutFormat::Raw, OutDepth::U16) => ExportFormat::Raw {
            format: RawFormat::R16,
            norm,
        },
        (OutFormat::Raw, OutDepth::F32) => ExportFormat::Raw {
            format: RawFormat::R32,
            norm,
        },
        (fmt, d) => {
            return Err(settings_error(
                out,
                format!("{} tiles cannot hold {} values", fmt.id(), d.id()),
            ));
        }
    })
}

/// The settings of the tile set of `out` with the value range `norm`.
pub(crate) fn tile_set_spec(out: &PlannedOutput, norm: Norm) -> Result<TileSetSpec, ExportError> {
    let s = &out.settings;
    let naming = match s.naming.trim() {
        "" => DEFAULT_TILE_NAMING,
        n => n,
    };
    Ok(TileSetSpec {
        name: s.name_or_default().to_string(),
        channel: s.port.id().to_string(),
        naming: NamingTemplate::parse(naming)?,
        tile_px: s.tile_size,
        shared_edge: s.shared_edge,
        y_up: s.y_up,
        format: tile_format(out, norm)?,
    })
}

/// A tile set: the format must hold the values, and each tile of the build needs its own name.
fn check_tile_set(out: &PlannedOutput, region: &Region) -> Result<(), ExportError> {
    let spec = tile_set_spec(out, Norm::unit())?;
    Ok(check_tile_names(&spec, region.w, region.h)?)
}

/// The Tiles layout: the stored layer cut into files by B3's tile-set writer. Every tile is
/// listed with its placement (`col`, `row`, `x`, `y`, `w`, `h` in file pixels, `y` from the
/// north), the node and the value range.
fn write_tile_set(
    src: &ExportSource<'_>,
    out: &PlannedOutput,
) -> Result<Vec<WrittenFile>, ExportError> {
    let layer = out
        .layers
        .first()
        .ok_or_else(|| settings_error(out, "no raster layer"))?;
    let norm = raster_norm(src, out, &layer.layer)?;
    let spec = tile_set_spec(out, norm)?;
    let store_src = StoreSource::new(src.store, &layer.layer, 0)?.with_region(src.region)?;
    let mut manifest = ExportManifest::default();
    export_tile_set(&store_src, &spec, src.out_dir, src.threads, &mut manifest)?;
    Ok(manifest
        .files
        .into_iter()
        .map(|f| {
            let mut meta = vec![
                ("node".to_string(), serde_json::json!(out.node.0)),
                ("range".to_string(), serde_json::json!([norm.lo, norm.hi])),
            ];
            meta.extend(f.meta);
            WrittenFile {
                rel: f.path,
                format: f.format,
                meta,
            }
        })
        .collect())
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
    use crate::eval::threads::{EVAL_PREFIX, EvalPool, IoThreads};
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
        for (id, bad) in [
            ("name", "../escaped"),
            ("name", "/tmp/abs"),
            ("name", "a\\b"),
            ("naming", "{name}/{x}_{y}"),
            ("naming", "..{name}"),
        ] {
            let p = params(&[(id, ParamValue::Text(bad.into()))]);
            assert!(OutputSettings::from_params(&p).is_err(), "{id} = {bad}");
        }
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
                LayerSpec::new("n1-color", FieldKind::Color, Codec::F32Lz4),
            ],
        );
        let store = TileStore::create(dir, m, StoreOptions::default()).unwrap();
        for (layer, kind) in [
            ("n1-height", FieldKind::Height),
            ("n1-mask", FieldKind::Mask),
            ("n1-color", FieldKind::Color),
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

    fn threads() -> (EvalPool, IoThreads) {
        (
            EvalPool::new(EVAL_PREFIX, 2, 0).unwrap(),
            IoThreads::start().unwrap(),
        )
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
        let (pool, io) = threads();
        let src = ExportSource {
            store: &store,
            world: &world,
            region,
            out_dir: &out_dir,
            threads: ExportThreads {
                pool: &pool,
                io: &io,
            },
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
        let (pool, io) = threads();
        let src = ExportSource {
            store: &store,
            world: &world,
            region,
            out_dir: tmp.path(),
            threads: ExportThreads {
                pool: &pool,
                io: &io,
            },
        };
        let e = |s: &str| ParamValue::Enum(s.into());
        let mesh_tiles = planned(&[("layout", e("tiles")), ("format", e("obj"))], false);
        assert!(matches!(
            export_output(&src, &mesh_tiles, None),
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

    /// The Tiles layout writes B3 tile sets from the store; reassembled they equal the single
    /// file, shared edges repeat the border column, and colour TIFF is RGBA.
    #[test]
    fn tile_sets_reassemble_to_the_single_file() {
        let tmp = tempfile::tempdir().unwrap();
        let region = Region::on_grid(4.0, 32, 16, 40, 24);
        let store = store_with(&tmp.path().join("s"), region, |x, y| (x * 7 + y * 3) as f32);
        let world = WorldInfo::default();
        let out_dir = tmp.path().join("out");
        let (pool, io) = threads();
        let src = ExportSource {
            store: &store,
            world: &world,
            region,
            out_dir: &out_dir,
            threads: ExportThreads {
                pool: &pool,
                io: &io,
            },
        };
        let e = |s: &str| ParamValue::Enum(s.into());
        let text = |s: &str| ParamValue::Text(s.into());
        let single = planned(&[("format", e("raw")), ("depth", e("f32"))], false);
        export_output(&src, &single, None).unwrap();
        let whole = crate::io::raw::read_raw(&out_dir.join("terrain.r32"))
            .unwrap()
            .image;
        let tiles = planned(
            &[
                ("format", e("raw")),
                ("depth", e("f32")),
                ("layout", e("tiles")),
                ("tile_size", ParamValue::Int(16)),
                ("shared_edge", ParamValue::Bool(true)),
                ("name", text("t")),
            ],
            false,
        );
        let files = export_output(&src, &tiles, None).unwrap();
        let images: Vec<&WrittenFile> = files.iter().filter(|f| f.format == "r32").collect();
        // shared edge: tiles start every 15 px, so 3 columns and 2 rows
        assert_eq!(images.len(), 6);
        let meta = |f: &WrittenFile, k: &str| {
            f.meta
                .iter()
                .find(|(m, _)| m == k)
                .unwrap()
                .1
                .as_u64()
                .unwrap() as u32
        };
        for f in &images {
            let tile = crate::io::raw::read_raw(&out_dir.join(&f.rel))
                .unwrap()
                .image;
            let (x, y, w, h) = (meta(f, "x"), meta(f, "y"), meta(f, "w"), meta(f, "h"));
            assert_eq!((tile.w, tile.h), (w, h), "{}", f.rel);
            for ty in 0..h {
                for tx in 0..w {
                    assert_eq!(
                        tile.get(tx, ty, 0),
                        whole.get(x + tx, y + ty, 0),
                        "{} at {tx},{ty}",
                        f.rel
                    );
                }
            }
        }
        assert!(out_dir.join("t_1_0.r32").exists());
        assert!(out_dir.join("t_1_0.r32.json").exists());
        for layout in ["tiles", "single"] {
            let mut colour = planned(
                &[
                    ("port", e("color")),
                    ("format", e("tiff")),
                    ("depth", e("u8")),
                    ("layout", e(layout)),
                    ("tile_size", ParamValue::Int(32)),
                    ("name", text("c")),
                ],
                false,
            );
            colour.layers = vec![OutputLayer::new(NodeId(1), "color", FieldKind::Color)];
            let files = export_output(&src, &colour, None).unwrap();
            assert_eq!(files.len(), if layout == "tiles" { 2 } else { 1 });
        }
        let rgba = crate::io::image_in::read_image(&out_dir.join("c.tif")).unwrap();
        assert_eq!((rgba.w, rgba.h, rgba.channels), (40, 24, 4));
        // A colour TIFF is RGBA with 8 bits for every Depth, like a colour PNG.
        let eight_bit = std::fs::read(out_dir.join("c.tif")).unwrap();
        for depth in ["u16", "f16", "f32"] {
            let mut colour = planned(
                &[
                    ("port", e("color")),
                    ("format", e("tiff")),
                    ("depth", e(depth)),
                    ("name", text(depth)),
                ],
                false,
            );
            colour.layers = vec![OutputLayer::new(NodeId(1), "color", FieldKind::Color)];
            let files = export_output(&src, &colour, None).unwrap();
            let bytes = std::fs::read(out_dir.join(&files[0].rel)).unwrap();
            assert!(bytes == eight_bit, "{depth}");
        }
        let png = planned(
            &[
                ("layout", e("tiles")),
                ("tile_size", ParamValue::Int(20)),
                ("naming", text("{name}-{row}-{col}")),
                ("name", text("p")),
            ],
            false,
        );
        let files = export_output(&src, &png, None).unwrap();
        let rels: Vec<&str> = files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(rels, ["p-0-0.png", "p-0-1.png", "p-1-0.png", "p-1-1.png"]);
    }
}
