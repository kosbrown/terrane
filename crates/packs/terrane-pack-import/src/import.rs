//! `import.import` (Import): one node for an image or a mesh file (plan 3.9).
//!
//! **Image branch**: PNG 8/16, TIFF 8/16/32f, EXR, JPEG, WebP, SVG (rasterised), raw r16/r32.
//! One channel (luma times alpha, red, green, blue or alpha) becomes the height and the mask;
//! the colour comes out as linear RGBA. 8-bit files can be debanded (on by default for them).
//!
//! **Mesh branch**: OBJ, glTF/GLB, STL. The mesh is turned by the up axis and the 3D transform,
//! fitted and placed like an image, and rasterised top-down (top, bottom or thickness).
//!
//! The node is Pointwise with no inputs: every output pixel depends only on the file, the
//! parameters and its own world position, so tiles equal the whole bit for bit. The file is
//! read at every evaluation (nodes keep no state); see the handoff note for the cost.
//!
//! Action "Make paths from SVG" (`make_paths`): the SVG's path, line, polyline, polygon, rect,
//! circle and ellipse elements, placed like the raster, as a Paths value (the app puts them on
//! a new path node).

use crate::mesh::{self, Surface, Up};
use crate::place::{FIT_OPTIONS, Fit, Placement, pixel_centre};
use crate::raster::{
    self, Cancel, EDGE_OPTIONS, Edge, FILTER_OPTIONS, Filter, Plane, Sampler, quant_step,
};
use glam::DVec2;
use std::path::Path;
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::io::common::FileFormat;
use terrane_core::io::common::read_file;
use terrane_core::io::image_in::{
    ChannelSel, RasterImage, SampleType, rasterize_svg, read_image, svg_geometry, svg_size,
};
use terrane_core::io::mesh_in::read_mesh;
use terrane_core::node::{ActionResult, ConformanceCfg, Node};
use terrane_core::ops::par;
use terrane_core::params::{
    Cond, CondValue, ParamKind, ParamSpec, Params, Transform2D, Transform3D,
};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_core::region::Region;
use terrane_core::spec::{ActionNeeds, ActionSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

/// File name filters of the `file` parameter.
pub const FILE_FILTERS: &[&str] = &[
    "png", "tif", "tiff", "exr", "jpg", "jpeg", "webp", "svg", "r16", "r32", "obj", "gltf", "glb",
    "stl",
];

/// Largest SVG raster side (plan 3.9).
pub const MAX_SVG_PX: f64 = 16384.0;

/// The notice an 8-bit image shows in the inspector (plan 3.9).
pub const EIGHT_BIT_NOTICE: &str =
    "This image has 8 bits: 256 height levels give terraces on gentle slopes.";

/// The notice of an image that the world stretches: the user changed the shape of the world, or
/// added the image to a world of another shape.
pub const STRETCHED_NOTICE: &str =
    "The world has another shape than this image, so the image is stretched.";

const fn float(
    id: &'static str,
    label: &'static str,
    (min, max): (f64, f64),
    (soft_min, soft_max): (f64, f64),
    default: f64,
    unit: Unit,
) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            default,
            step: 0.0,
            unit,
            log: false,
        },
    )
}

const IS_SIZE: Cond = Cond::Is {
    param: "fit",
    value: CondValue::Enum("size"),
};
const DEBAND_OFF: Cond = Cond::IsNot {
    param: "deband",
    value: CondValue::Enum("off"),
};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "file",
        "File",
        ParamKind::FilePath {
            filters: FILE_FILTERS,
        },
    )
    .group("File")
    .help(
        "The image or mesh to read. Images: PNG, TIFF, EXR, JPEG, WebP, SVG, r16 and r32. \
             Meshes: OBJ, glTF, GLB and STL. The file is read again when it changes.",
    ),
    ParamSpec::new(
        "channel",
        "Channel",
        ParamKind::Enum {
            options: &[
                ("luma", "Brightness"),
                ("red", "Red"),
                ("green", "Green"),
                ("blue", "Blue"),
                ("alpha", "Alpha"),
            ],
            default: "luma",
        },
    )
    .group("Image")
    .help(
        "Which part of the image becomes the height. Brightness is the grey value times the \
         alpha, so clear parts are low. Red, Green and Blue read one colour channel. Only \
         for images.",
    ),
    ParamSpec::new(
        "levels",
        "Levels",
        ParamKind::Enum {
            options: &[
                ("map", "Black to white"),
                ("stretch", "Darkest to lightest"),
                ("metres", "Values are metres"),
            ],
            default: "map",
        },
    )
    .group("Height")
    .help(
        "How image values become heights. Black to white: black is Low and white is High. \
         Darkest to lightest: the darkest pixel is Low and the lightest is High. Values are \
         metres: for EXR, float TIFF and r32 files that store real heights. Only for images.",
    ),
    float(
        "low",
        "Low",
        (-100_000.0, 100_000.0),
        (-500.0, 500.0),
        0.0,
        Unit::Metres,
    )
    .group("Height")
    .help("The height of black. A mesh's lowest point sits here too."),
    float(
        "high",
        "High",
        (-100_000.0, 100_000.0),
        (500.0, 4000.0),
        2000.0,
        Unit::Metres,
    )
    .group("Height")
    .help("The height of white. With Stretch to world, a mesh's highest point sits here."),
    ParamSpec::new(
        "fit",
        "Fit",
        ParamKind::Enum {
            options: FIT_OPTIONS,
            default: "stretch",
        },
    )
    .group("Placement")
    .help(
        "How the file fills the world. Stretch to world fills it. Fit inside world keeps the \
         shape and fits it in. Set width keeps the shape at a width you choose.",
    ),
    float(
        "width",
        "Width",
        (1.0, 10_000_000.0),
        (500.0, 20_000.0),
        8192.0,
        Unit::Metres,
    )
    .group("Placement")
    .visible_when(IS_SIZE)
    .help("The width of the image or mesh in the world, in metres."),
    ParamSpec::new("transform", "Transform", ParamKind::Transform2D)
        .group("Placement")
        .help(
            "Move, turn and scale the import after the fit. It turns and scales about the \
             world centre. Use the Move tool to drag it in the viewport. With \
             Stretch to world, a mesh is fitted again, so Move and the vertical Scale have no \
             effect.",
        ),
    ParamSpec::new(
        "edge",
        "Edge",
        ParamKind::Enum {
            options: EDGE_OPTIONS,
            default: "cut",
        },
    )
    .group("Placement")
    .help(
        "What to show outside the image. Cut leaves it at Low with an empty mask. Clamp \
         repeats the edge pixels. Mirror reflects the image. Wrap repeats it.",
    ),
    ParamSpec::new(
        "filter",
        "Filter",
        ParamKind::Enum {
            options: FILTER_OPTIONS,
            default: "bicubic",
        },
    )
    .group("Placement")
    .help(
        "How values between pixels are read. Bicubic is smooth. Bilinear is softer. Nearest \
         keeps hard pixel steps.",
    ),
    ParamSpec::new(
        "deband",
        "Deband",
        ParamKind::Enum {
            options: &[("auto", "Auto"), ("on", "On"), ("off", "Off")],
            default: "auto",
        },
    )
    .group("Image")
    .help(
        "Smooths the steps of 8-bit and 16-bit images into ramps on gentle slopes. Each \
         value moves by less than half a step, and steep or rough ground is left as it is, so \
         real detail stays. Auto turns it on for 8-bit image files (not for SVG drawings). Only \
         for images.",
    ),
    float(
        "deband_radius",
        "Deband radius",
        (1.0, 256.0),
        (1.0, 16.0),
        4.0,
        Unit::Pixels,
    )
    .group("Image")
    .visible_when(DEBAND_OFF)
    .help("How far deband looks, in image pixels. Use more for wide terraces."),
    float(
        "svg_px",
        "SVG resolution",
        (16.0, MAX_SVG_PX),
        (128.0, 2048.0),
        2048.0,
        Unit::Pixels,
    )
    .group("Image")
    .help("An SVG drawing is drawn at this many pixels on its long side. Only for images."),
    ParamSpec::new(
        "up_axis",
        "Up axis",
        ParamKind::Enum {
            options: mesh::UP_OPTIONS,
            default: "z",
        },
    )
    .group("Mesh")
    .help("Which axis of the mesh points up. glTF files and many OBJ files use Y up. Only for meshes."),
    ParamSpec::new("mesh_transform", "Mesh transform", ParamKind::Transform3D)
        .group("Mesh")
        .help("Scale, turn and move the mesh in its own units before the fit. Only for meshes."),
    ParamSpec::new(
        "surface",
        "Surface",
        ParamKind::Enum {
            options: mesh::SURFACE_OPTIONS,
            default: "top",
        },
    )
    .group("Mesh")
    .help(
        "Which surface becomes the height. Top is the highest surface seen from above. \
         Bottom is the lowest. Thickness is top minus bottom. Only for meshes.",
    ),
];

static ACTIONS: &[ActionSpec] = &[ActionSpec {
    id: "make_paths",
    label: "Make paths from SVG",
    help: "Turn the lines and shapes of the SVG file into paths on a new path node. They are \
           placed like the image.",
    needs: ActionNeeds::NOTHING,
}];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Reads a height image or a 3D mesh. Images give a height, a mask and a colour. A mesh \
           is seen from above. Drop a file on the window to make this node.",
    tags: &["import"],
    params: PARAMS,
    actions: ACTIONS,
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("color", "Color", PortKind::Color),
    ],
    locality: Locality::Pointwise,
    // 2: Cut continues the image into the margin outside the world (`margin_point`).
    // 3: Bicubic stays between the lowest and the highest value of the image.
    impl_version: 3,
    cost: NodeCost {
        ns_per_px: 180.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 6,
    },
    ..NodeSpec::new("import.import", "Import", "Import")
};

/// What kind of file a path is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Image,
    Svg,
    Mesh,
}

/// The kind of `path` by its extension (or, without a known extension, its first bytes).
pub fn file_kind(path: &Path) -> Result<FileKind, NodeError> {
    let fmt = match FileFormat::from_path(path) {
        Some(f) => Some(f),
        None => FileFormat::sniff(&read_file(path)?),
    };
    match fmt {
        Some(FileFormat::Svg) => Ok(FileKind::Svg),
        Some(
            FileFormat::Png
            | FileFormat::Tiff
            | FileFormat::Exr
            | FileFormat::Jpeg
            | FileFormat::WebP
            | FileFormat::R16
            | FileFormat::R32,
        ) => Ok(FileKind::Image),
        Some(FileFormat::Obj | FileFormat::Gltf | FileFormat::Glb | FileFormat::Stl) => {
            Ok(FileKind::Mesh)
        }
        _ => Err(NodeError::Io(format!(
            "Import cannot read `{}`: use PNG, TIFF, EXR, JPEG, WebP, SVG, r16 or r32 for \
             images, and OBJ, glTF, GLB or STL for meshes.",
            path.display()
        ))),
    }
}

/// The path of the `file` parameter, checked: `Ok(None)` when no file is chosen, a clear
/// `NodeError::Io` when it does not exist.
pub fn checked_path(file: &str) -> Result<Option<&Path>, NodeError> {
    let f = file.trim();
    if f.is_empty() {
        return Ok(None);
    }
    let p = Path::new(f);
    match std::fs::metadata(p) {
        Ok(m) if m.is_file() => Ok(Some(p)),
        Ok(_) => Err(NodeError::Io(format!(
            "Import: `{f}` is a folder, not a file."
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(NodeError::Io(format!(
            "Import: the file `{f}` was not found. Check the path or choose the file again."
        ))),
        Err(e) => Err(NodeError::Io(format!("Import: cannot open `{f}`: {e}"))),
    }
}

/// How image values become heights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levels {
    Map,
    Stretch,
    Metres,
}

/// The parameters of one Import.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub channel: ChannelSel,
    pub levels: Levels,
    pub low: f64,
    pub high: f64,
    pub fit: Fit,
    pub width: f64,
    pub transform: Transform2D,
    pub edge: Edge,
    pub filter: Filter,
    /// `None` = auto.
    pub deband: Option<bool>,
    pub deband_radius: f32,
    pub svg_px: f64,
    pub up: Up,
    pub mesh_transform: Transform3D,
    pub surface: Surface,
}

impl Settings {
    /// Read the parameters.
    pub fn new(p: &Params) -> Result<Settings, NodeError> {
        let channel = match p.choice("channel")? {
            "luma" => ChannelSel::LumaAlpha,
            "red" => ChannelSel::Index(0),
            "green" => ChannelSel::Index(1),
            "blue" => ChannelSel::Index(2),
            "alpha" => ChannelSel::Alpha,
            o => {
                return Err(NodeError::bad_param(
                    "channel",
                    format!("unknown channel `{o}`"),
                ));
            }
        };
        let levels = match p.choice("levels")? {
            "map" => Levels::Map,
            "stretch" => Levels::Stretch,
            "metres" => Levels::Metres,
            o => {
                return Err(NodeError::bad_param(
                    "levels",
                    format!("unknown levels `{o}`"),
                ));
            }
        };
        let deband = match p.choice("deband")? {
            "auto" => None,
            "on" => Some(true),
            "off" => Some(false),
            o => {
                return Err(NodeError::bad_param(
                    "deband",
                    format!("unknown deband `{o}`"),
                ));
            }
        };
        Ok(Settings {
            channel,
            levels,
            low: p.float("low")?,
            high: p.float("high")?,
            fit: Fit::parse(p.choice("fit")?)?,
            width: p.float("width")?,
            transform: p.transform2d("transform")?,
            edge: Edge::parse(p.choice("edge")?)?,
            filter: Filter::parse(p.choice("filter")?)?,
            deband,
            deband_radius: p.float32("deband_radius")?,
            svg_px: p.float("svg_px")?,
            up: Up::parse(p.choice("up_axis")?)?,
            mesh_transform: p.transform3d("mesh_transform")?,
            surface: Surface::parse(p.choice("surface")?)?,
        })
    }

    /// The channel for an image with `channels` channels (colour channels of a grey image read
    /// the grey).
    fn channel_for(&self, channels: u8) -> ChannelSel {
        match self.channel {
            ChannelSel::Index(_) if channels < 3 => ChannelSel::Index(0),
            c => c,
        }
    }
}

/// The raster size of an SVG of canvas `size` with `long` pixels on its long side.
pub fn svg_raster_size(size: [f64; 2], long: f64) -> (u32, u32) {
    let long = if long.is_finite() {
        long.clamp(1.0, MAX_SVG_PX)
    } else {
        2048.0
    };
    let (w, h) = (size[0].max(1e-9), size[1].max(1e-9));
    let s = long / w.max(h);
    (
        ((w * s).round() as u32).clamp(1, MAX_SVG_PX as u32),
        ((h * s).round() as u32).clamp(1, MAX_SVG_PX as u32),
    )
}

/// An image read for the image branch: the raster and the source size for the fit (pixels, or
/// the SVG canvas).
pub struct Source {
    pub image: RasterImage,
    pub size: DVec2,
    pub svg: bool,
}

/// Read the image at `path` (an SVG is rasterised at `svg_px` on its long side).
pub fn load_image(path: &Path, kind: FileKind, svg_px: f64) -> Result<Source, NodeError> {
    if kind == FileKind::Svg {
        let bytes = read_file(path)?;
        let size = svg_size(&bytes)?;
        let (w, h) = svg_raster_size(size, svg_px);
        let image = rasterize_svg(&bytes, w, h)?;
        return Ok(Source {
            size: DVec2::new(f64::from(w), f64::from(h)),
            image,
            svg: true,
        });
    }
    let image = read_image(path)?;
    if image.w == 0 || image.h == 0 {
        return Err(NodeError::Io(format!(
            "{}: the image is empty",
            path.display()
        )));
    }
    Ok(Source {
        size: DVec2::new(f64::from(image.w), f64::from(image.h)),
        image,
        svg: false,
    })
}

/// Height range `(low, high)` as f64 with `high - low` never 0 for the mask.
fn span(low: f64, high: f64) -> f64 {
    let s = high - low;
    if s.abs() < 1e-9 { 1e-9 } else { s }
}

/// The outputs of an import with no file: Low, an empty mask and a clear colour.
fn eval_empty(ctx: &mut EvalCtx, s: &Settings) -> Result<(), NodeError> {
    let r = ctx.region();
    if ctx.wants("height") {
        ctx.set(
            "height",
            Field::filled(FieldKind::Height, r, s.low as f32).with_unit(Unit::Metres),
        );
    }
    if ctx.wants("mask") {
        ctx.set("mask", Field::new(FieldKind::Mask, r));
    }
    if ctx.wants("color") {
        ctx.set("color", Field::new(FieldKind::Color, r));
    }
    Ok(())
}

/// The point an image pixel at world point `p` reads. With Cut, a point outside the world
/// (the margin a simulation such as Hydraulic Erosion reads around the world) reads the nearest
/// point on the world border, so the image continues into the margin instead of dropping to
/// Low there: a cliff at the world border would be eroded into the terrain. Inside the world,
/// and with the other edges, `p` is returned unchanged.
pub fn margin_point(p: DVec2, world: &WorldInfo, edge: Edge) -> DVec2 {
    if edge != Edge::Cut {
        return p;
    }
    let (lo, hi) = (world.rect.min, world.rect.max);
    // Just inside the border: a source coordinate equal to the image size is outside the image
    // for the Cut coverage, and the y axis is flipped (north is row 0).
    let inner = |v: f64, a: f64, b: f64| {
        if v >= a && v < b {
            return v;
        }
        let eps = (b - a).abs().max(1.0) * 1e-9;
        v.clamp(a + eps, (b - eps).max(a + eps))
    };
    DVec2::new(inner(p.x, lo.x, hi.x), inner(p.y, lo.y, hi.y))
}

/// The image branch.
fn eval_image(ctx: &mut EvalCtx, s: &Settings, src: Source) -> Result<(), NodeError> {
    let cancel = Cancel(ctx.cancel_handle());
    let r = ctx.region();
    let world = ctx.world().clone();
    let img = &src.image;
    let pl = Placement::new(s.fit, s.width, src.size, &world, &s.transform)?;
    if pl.is_stretched() {
        ctx.warn(STRETCHED_NOTICE.into());
    }
    // Source pixels per output pixel along the denser axis: the reading level.
    let mpu = pl.metres_per_unit();
    let level = raster::level_for_ratio(r.px / mpu.x.max(mpu.y));
    let uv = SourceUv {
        pl: &pl,
        world: &world,
        edge: s.edge,
        r,
    };
    let want_h = ctx.wants("height") || ctx.wants("mask");
    let chan = prepare_height_channel(ctx, s, &src, want_h, &cancel)?;
    ctx.cancelled()?;
    let map = HeightMap::new(s, &chan);
    let chan = raster::box_down(&chan, level, &cancel)?;
    if want_h {
        let csampler = Sampler::new(&chan, img.w, img.h, level, s.edge, s.filter);
        let (height, mask) = sample_height_and_mask(&uv, &csampler, &map, &cancel);
        ctx.cancelled()?;
        if ctx.wants("height") {
            ctx.set("height", height);
        }
        if ctx.wants("mask") {
            ctx.set("mask", mask);
        }
    }
    if ctx.wants("color") {
        let rgba = raster::box_down(&Plane::rgba_linear(img)?, level, &cancel)?;
        let rs = Sampler::new(&rgba, img.w, img.h, level, s.edge, s.filter);
        let color = sample_color(&uv, &rs, &cancel);
        ctx.cancelled()?;
        ctx.set("color", color);
    }
    Ok(())
}

/// The height channel of the image: non-numbers read as 0 (with a warning), and an 8-bit
/// height image is debanded when `want_h` (by default; the SVG drawing is 8-bit too, but its
/// flat fills do not terrace).
fn prepare_height_channel(
    ctx: &mut EvalCtx,
    s: &Settings,
    src: &Source,
    want_h: bool,
    cancel: &Cancel,
) -> Result<Plane, NodeError> {
    let img = &src.image;
    let mut chan = Plane::channel(img, s.channel_for(img.channels))?;
    let bad = chan.sanitize();
    if bad > 0 {
        ctx.warn(format!("{bad} pixels are not numbers; they read as 0."));
    }
    let step = quant_step(img.sample);
    let eight_bit = img.sample == SampleType::U8 && !src.svg;
    if eight_bit {
        ctx.warn(EIGHT_BIT_NOTICE.into());
    }
    let deband_on = s.deband.unwrap_or(eight_bit);
    if want_h
        && deband_on
        && let Some(step) = step
    {
        chan = raster::deband(&chan, step, s.deband_radius, cancel)?;
    }
    Ok(chan)
}

/// How an image value becomes a height (the Levels setting), with the value range of the
/// channel.
struct HeightMap {
    levels: Levels,
    low: f64,
    high: f64,
    vmin: f32,
    vmax: f32,
    stretch_span: f64,
    /// `high - low`, never 0 (for the mask).
    span: f64,
}

impl HeightMap {
    fn new(s: &Settings, chan: &Plane) -> Self {
        let (vmin, vmax) = chan.min_max().unwrap_or((0.0, 1.0));
        HeightMap {
            levels: s.levels,
            low: s.low,
            high: s.high,
            vmin,
            vmax,
            stretch_span: f64::from(vmax) - f64::from(vmin),
            span: span(s.low, s.high),
        }
    }

    /// The height of image value `v`, metres. Bicubic goes past both sides of a hard edge, so a
    /// value outside the range of the image is cut to it: the file has no such height.
    fn height(&self, v: f32) -> f64 {
        let v = v.clamp(self.vmin, self.vmax);
        let (low, high) = (self.low, self.high);
        match self.levels {
            Levels::Map => low + f64::from(v) * (high - low),
            Levels::Stretch => {
                let u = if self.stretch_span > 0.0 {
                    (f64::from(v) - f64::from(self.vmin)) / self.stretch_span
                } else {
                    0.0
                };
                low + u * (high - low)
            }
            Levels::Metres => f64::from(v),
        }
    }
}

/// The source position read by each output pixel of `r`.
struct SourceUv<'a> {
    pl: &'a Placement,
    world: &'a WorldInfo,
    edge: Edge,
    r: Region,
}

impl SourceUv<'_> {
    /// The source position of output pixel `(x, y)` of `r` (see [`margin_point`]).
    fn at(&self, x: usize, y: u32) -> DVec2 {
        let [ox, oy] = self.r.world_px();
        let p = pixel_centre(ox + x as i64, oy + i64::from(y), self.r.px);
        self.pl.source_uv(margin_point(p, self.world, self.edge))
    }
}

/// Height and mask on the region: Low and 0 outside the image.
fn sample_height_and_mask(
    uv: &SourceUv,
    csampler: &Sampler,
    map: &HeightMap,
    cancel: &Cancel,
) -> (Field, Field) {
    let r = uv.r;
    let w = r.w as usize;
    let mut height = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
    let mut mask = Field::new(FieldKind::Mask, r);
    par::for_rows_mut_n(&mut [&mut height, &mut mask], |rows, out| {
        if cancel.is_set() {
            return;
        }
        let mut v = [0.0f32];
        for (j, y) in rows.enumerate() {
            for x in 0..w {
                let p = uv.at(x, y);
                let k = j * w + x;
                if csampler.coverage(p.x, p.y) == 0.0 {
                    out[0][k] = map.low as f32;
                    out[1][k] = 0.0;
                    continue;
                }
                csampler.read(p.x, p.y, &mut v);
                let hgt = map.height(v[0]);
                out[0][k] = hgt as f32;
                out[1][k] = ((hgt - map.low) / map.span).clamp(0.0, 1.0) as f32;
            }
        }
    });
    (height, mask)
}

/// Linear RGBA on the region (clear outside the image), alpha at most 1.
fn sample_color(uv: &SourceUv, rs: &Sampler, cancel: &Cancel) -> Field {
    let r = uv.r;
    let w = r.w as usize;
    let mut color = Field::new(FieldKind::Color, r);
    par::for_rows_mut(&mut color, |rows, out| {
        if cancel.is_set() {
            return;
        }
        for (j, y) in rows.enumerate() {
            for x in 0..w {
                let p = uv.at(x, y);
                let k = (j * w + x) * 4;
                if rs.coverage(p.x, p.y) == 0.0 {
                    continue;
                }
                rs.read(p.x, p.y, &mut out[k..k + 4]);
                for c in &mut out[k..k + 4] {
                    *c = c.max(0.0);
                }
                out[k + 3] = out[k + 3].min(1.0);
            }
        }
    });
    color
}

/// The mesh branch.
fn eval_mesh(ctx: &mut EvalCtx, s: &Settings, path: &Path) -> Result<(), NodeError> {
    let cancel = Cancel(ctx.cancel_handle());
    let r = ctx.region();
    let world = ctx.world().clone();
    let m = read_mesh(path)?;
    ctx.cancelled()?;
    let o = mesh::orient(&m, s.up, &s.mesh_transform)?;
    drop(m);
    let pl = Placement::new(s.fit, s.width, o.top_size(), &world, &s.transform).map_err(|_| {
        NodeError::Failed("the mesh is flat seen from above: try another up axis".into())
    })?;
    let zs = match s.fit {
        Fit::Stretch => {
            let dz = o.hi.z - o.lo.z;
            if dz > 0.0 { (s.high - s.low) / dz } else { 0.0 }
        }
        // The fit's uniform factor: the mesh keeps its proportions.
        Fit::Contain | Fit::Size => pl.fit_metres_per_unit().x,
    };
    let verts = o.place(&pl, zs);
    let (top, bot) = mesh::rasterize(&verts, &o.tris, r, &cancel)?;
    ctx.cancelled()?;
    let low = s.low;
    let mut height = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
    let mut mask = Field::new(FieldKind::Mask, r);
    let mut color = Field::new(FieldKind::Color, r);
    for (k, (&t, &b)) in top.data().iter().zip(bot.data()).enumerate() {
        let covered = t.is_finite() && b.is_finite();
        let z = if covered {
            match s.surface {
                Surface::Top => low + f64::from(t),
                Surface::Bottom => low + f64::from(b),
                Surface::Thickness => low + f64::from(t) - f64::from(b),
            }
        } else {
            low
        };
        height.data_mut()[k] = z as f32;
        mask.data_mut()[k] = if covered { 1.0 } else { 0.0 };
        if covered {
            color.data_mut()[k * 4..k * 4 + 4].copy_from_slice(&[1.0; 4]);
        }
    }
    if ctx.wants("height") {
        ctx.set("height", height);
    }
    if ctx.wants("mask") {
        ctx.set("mask", mask);
    }
    if ctx.wants("color") {
        ctx.set("color", color);
    }
    Ok(())
}

/// Evaluate an Import reading `file` (the `file` parameter, or a test's file).
pub fn eval_file(ctx: &mut EvalCtx, file: &str) -> Result<(), NodeError> {
    ctx.cancelled()?;
    let s = Settings::new(ctx.p())?;
    let Some(path) = checked_path(file)? else {
        ctx.warn("No file chosen: the height is Low everywhere.".into());
        return eval_empty(ctx, &s);
    };
    match file_kind(path)? {
        FileKind::Mesh => eval_mesh(ctx, &s, path),
        kind => {
            let src = load_image(path, kind, s.svg_px)?;
            ctx.cancelled()?;
            eval_image(ctx, &s, src)
        }
    }
}

/// The paths of the SVG `file`, placed like the raster branch places the drawing.
pub fn svg_paths(file: &str, p: &Params, world: &WorldInfo) -> Result<PathSet, NodeError> {
    let s = Settings::new(p)?;
    let Some(path) = checked_path(file)? else {
        return Err(NodeError::bad_param(
            "file",
            "Make paths from SVG needs an SVG file: choose one first.",
        ));
    };
    if file_kind(path)? != FileKind::Svg {
        return Err(NodeError::bad_param(
            "file",
            format!(
                "Make paths from SVG needs an SVG file; `{}` is not one.",
                path.display()
            ),
        ));
    }
    let geo = svg_geometry(&read_file(path)?)?;
    if geo.paths.paths.is_empty() {
        return Err(NodeError::Failed(
            "The SVG has no path, line or shape elements to turn into paths.".into(),
        ));
    }
    let size = DVec2::new(geo.size[0], geo.size[1]);
    let pl = Placement::new(s.fit, s.width, size, world, &s.transform)?;
    let fitted = geo.to_world(pl.rect);
    Ok(PathSet {
        paths: fitted
            .paths
            .into_iter()
            .map(|c| PathCurve {
                knots: c
                    .knots
                    .iter()
                    .map(|k| Knot {
                        pos: pl.to_world(k.pos),
                        handle_in: pl.linear(k.handle_in),
                        handle_out: pl.linear(k.handle_out),
                        ..*k
                    })
                    .collect(),
                ..c
            })
            .collect(),
    })
}

/// The Import node.
pub struct Import;

impl Node for Import {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let file = ctx.p().file_path("file")?.to_string();
        eval_file(ctx, &file)
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        match id {
            "make_paths" => {
                let file = ctx.p().file_path("file")?.to_string();
                let world = ctx.world().clone();
                Ok(ActionResult::Paths(svg_paths(&file, ctx.p(), &world)?))
            }
            o => Err(NodeError::Contract(format!("unknown action `{o}`"))),
        }
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg::for_locality(Locality::Pointwise)
    }
}
