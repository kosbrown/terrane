//! `basic.output` (tag `output`): marks what a build writes, and how. Pointwise.
//!
//! In the graph the node passes its inputs through unchanged (the viewport shows them). The
//! build (B2, `build/export.rs`) reads its parameters as [`ExportSettings`] and writes the
//! input named by `port`. The parameter ids and option ids below are the stable interface:
//!
//! | id | kind | values |
//! |---|---|---|
//! | `port` | enum | `height`, `mask`, `color`, `points` |
//! | `name` | text | base file name (letters, digits, `-`, `_`, `.`, no path) |
//! | `format` | enum | `png`, `webp`, `tiff`, `exr`, `raw`, `obj`, `ply_mesh`, `csv`, `ply_points`, `glb` |
//! | `depth` | enum | `u8`, `u16`, `f16`, `f32` |
//! | `layout` | enum | `single`, `tiles`, `splat` (Splat RGBA), `normal_map` (Normal map), `adaptive_mesh` (Adaptive mesh), `usd_scene` (USD scene), `tempestarium` (Tempestarium) |
//! | `tile_size` | int | 16 ..= 16384 pixels (2^n + 1 sizes allowed) |
//! | `shared_edge` | bool | neighbouring tiles share their edge row and column |
//! | `y_up` | bool | tile row 0 is the southern row |
//! | `naming` | text | file name template, tokens `{name} {channel} {x} {y} {row} {col} {lod}` |
//! | `normalization` | enum | `world` (the world height range), `measured` (the range found) |
//! | `skirt` | bool | meshes get a skirt down to the lowest height |
//! | `splat_preset` | enum | `unity`, `unreal`, `godot`: the file set of a splat map |
//! | `normal_convention` | enum | `opengl` (Y up), `directx` (Y down): the green channel |
//! | `normal_strength` | float | 0 ..= 100, factor on the gradient of a normal map |
//! | `mesh_error` | float | 0 ..= 10000 metres, largest vertical error of an adaptive mesh |
//! | `mesh_triangles` | int | 2 ..= 50 000 000, largest triangle count of an adaptive mesh |
//! | `usd_up_axis` | enum | `z` (Z up), `y` (Y up): the up axis of a USD scene |
//!
//! The variadic `layers` input carries the masks of a splat map, one per material, in slot
//! order. The build writes the Splat RGBA and Normal map layouts with
//! `terrane_core::build::export_splat` (HL1), the Adaptive mesh layout with
//! `terrane_core::build::export_mesh` (HL10), the USD scene layout with
//! `terrane_core::build::export_usd` (HL25): the adaptive mesh of Height, the colour wired into
//! Color as its texture, the points wired into Points and the curves wired into the variadic
//! `curves` input, in one `.usda` file. The Tempestarium layout (X1) is written with
//! `terrane_core::build::export_tempestarium`: the heightmap and settings files that
//! Tempestarium's "Your own world" panel reads (plan 5.1), with fixed file names; its range
//! warnings become Build notices.
//!
//! [`ExportSettings::problems`] lists combinations that cannot be written (for example a WebP
//! height, or tiles of a mesh); the node shows them as notices and the build refuses them.

use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, ParamValue, Params, UiHint};
use terrane_core::points::PointSet;
use terrane_core::spec::{InputSpec, NodeCost, NodeSpec, OutputSpec};

macro_rules! choice_enum {
    ($(#[$m:meta])* $name:ident, $opts:ident { $($var:ident = $id:literal / $label:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($var),+ }

        const $opts: &[(&str, &str)] = &[$(($id, $label)),+];

        impl $name {
            /// Every value, in option order.
            pub const ALL: &'static [$name] = &[$($name::$var),+];

            /// The option id.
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

choice_enum!(
    /// The input a build writes.
    Port, PORTS {
        Height = "height" / "Height",
        Mask = "mask" / "Mask",
        Color = "color" / "Color",
        Points = "points" / "Points",
    }
);

choice_enum!(
    /// The file format.
    Format, FORMATS {
        Png = "png" / "PNG",
        Webp = "webp" / "WebP",
        Tiff = "tiff" / "TIFF",
        Exr = "exr" / "OpenEXR",
        Raw = "raw" / "RAW",
        Obj = "obj" / "OBJ mesh",
        PlyMesh = "ply_mesh" / "PLY mesh",
        Csv = "csv" / "CSV points",
        PlyPoints = "ply_points" / "PLY points",
        Glb = "glb" / "GLB mesh",
    }
);

choice_enum!(
    /// The sample type of image and raw files.
    Depth, DEPTHS {
        U8 = "u8" / "8-bit",
        U16 = "u16" / "16-bit",
        F16 = "f16" / "16-bit float",
        F32 = "f32" / "32-bit float",
    }
);

choice_enum!(
    /// One file, a tile set, a splat map, a normal map, an adaptive mesh, a USD scene or the
    /// files of Tempestarium.
    Layout, LAYOUTS {
        Single = "single" / "Single file",
        Tiles = "tiles" / "Tiles",
        Splat = "splat" / "Splat RGBA",
        NormalMap = "normal_map" / "Normal map",
        AdaptiveMesh = "adaptive_mesh" / "Adaptive mesh",
        UsdScene = "usd_scene" / "USD scene",
        Tempestarium = "tempestarium" / "Tempestarium",
    }
);

choice_enum!(
    /// The up axis of a USD scene.
    UsdUpAxis, USD_UP_AXES {
        Z = "z" / "Z up",
        Y = "y" / "Y up",
    }
);

choice_enum!(
    /// The file set of a splat map (named after the engines whose layout it follows).
    SplatPreset, SPLAT_PRESETS {
        Unity = "unity" / "Unity",
        Unreal = "unreal" / "Unreal",
        Godot = "godot" / "Godot",
    }
);

choice_enum!(
    /// The direction of the green channel of a normal map.
    NormalConvention, NORMAL_CONVENTIONS {
        OpenGl = "opengl" / "OpenGL (Y up)",
        DirectX = "directx" / "DirectX (Y down)",
    }
);

choice_enum!(
    /// How heights become file values.
    Normalization, NORMS {
        World = "world" / "World height range",
        Measured = "measured" / "Measured range",
    }
);

/// Tokens of the naming template.
pub const NAMING_TOKENS: &[&str] = &[
    "{name}",
    "{channel}",
    "{x}",
    "{y}",
    "{row}",
    "{col}",
    "{lod}",
];
/// Smallest and largest tile edge.
pub const TILE_MIN: i64 = 16;
pub const TILE_MAX: i64 = 16_384;

const TILES: Cond = Cond::Is {
    param: "layout",
    value: CondValue::Enum("tiles"),
};
const MESH: Cond = Cond::Any(&[
    Cond::Is {
        param: "format",
        value: CondValue::Enum("obj"),
    },
    Cond::Is {
        param: "format",
        value: CondValue::Enum("ply_mesh"),
    },
]);
const HEIGHT_PORT: Cond = Cond::Is {
    param: "port",
    value: CondValue::Enum("height"),
};
const SPLAT: Cond = Cond::Is {
    param: "layout",
    value: CondValue::Enum("splat"),
};
const NORMAL_MAP: Cond = Cond::Is {
    param: "layout",
    value: CondValue::Enum("normal_map"),
};
const ADAPTIVE_MESH: Cond = Cond::Is {
    param: "layout",
    value: CondValue::Enum("adaptive_mesh"),
};
const USD_SCENE: Cond = Cond::Is {
    param: "layout",
    value: CondValue::Enum("usd_scene"),
};
const NOT_USD_SCENE: Cond = Cond::IsNot {
    param: "layout",
    value: CondValue::Enum("usd_scene"),
};
const NOT_TEMPESTARIUM: Cond = Cond::IsNot {
    param: "layout",
    value: CondValue::Enum("tempestarium"),
};
/// Layouts whose files have a format and a name of their own (not a `.usda` scene or the fixed
/// Tempestarium files).
const OWN_FORMAT: Cond = Cond::All(&[NOT_USD_SCENE, NOT_TEMPESTARIUM]);
/// Layouts that mesh the height adaptively.
const MESHED: Cond = Cond::Any(&[ADAPTIVE_MESH, USD_SCENE]);
/// Largest vertical error of an adaptive mesh in metres (a whole mountain range).
pub const MESH_ERROR_MAX_M: f64 = 10_000.0;
/// Upper end of the error slider in metres.
const MESH_ERROR_SOFT_MAX_M: f64 = 50.0;
/// Default vertical error in metres: below what a viewer sees on a 1 m to 10 m grid at game
/// view distances.
pub const MESH_ERROR_DEFAULT_M: f64 = 1.0;
/// Fewest triangles of an adaptive mesh (the two triangles of one tile).
pub const MESH_TRIANGLES_MIN: i64 = 2;
/// Most triangles of an adaptive mesh: 50 million keep a GLB file below its 4 GiB limit
/// (about 32 bytes a triangle).
pub const MESH_TRIANGLES_MAX: i64 = 50_000_000;
/// Default triangle budget: one million, a detailed terrain that game engines draw at ease.
pub const MESH_TRIANGLES_DEFAULT: i64 = 1_000_000;
/// Largest normal map strength (a factor on the slope).
pub const NORMAL_STRENGTH_MAX: f64 = 100.0;
/// Upper end of the strength slider.
const NORMAL_STRENGTH_SOFT_MAX: f64 = 10.0;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "port",
        "Write",
        ParamKind::Enum {
            options: PORTS,
            default: "height",
        },
    )
    .ui(UiHint::Segmented)
    .help("Which input the build writes to a file."),
    ParamSpec::new("name", "Name", ParamKind::Text)
        .visible_when(NOT_TEMPESTARIUM)
        .help("The base name of the files. Letters, digits, dashes, dots and underscores."),
    ParamSpec::new(
        "format",
        "Format",
        ParamKind::Enum {
            options: FORMATS,
            default: "png",
        },
    )
    .ui(UiHint::Dropdown)
    .visible_when(OWN_FORMAT)
    .help("The file type. PNG, TIFF, OpenEXR and RAW suit heights and masks. WebP suits colours and masks. OBJ and PLY mesh write the height as a 3D surface. GLB mesh writes an adaptive mesh for game engines and 3D programs. CSV and PLY points write points."),
    ParamSpec::new(
        "depth",
        "Depth",
        ParamKind::Enum {
            options: DEPTHS,
            default: "u16",
        },
    )
    .visible_when(NOT_TEMPESTARIUM)
    .help("Bits per value. 16-bit is good for heights. 8-bit is enough for colours and masks."),
    ParamSpec::new(
        "layout",
        "Layout",
        ParamKind::Enum {
            options: LAYOUTS,
            default: "single",
        },
    )
    .ui(UiHint::Dropdown)
    .help("One file, a set of tiles for very large builds and game engines, a splat map of the masks wired into Layers (Splat RGBA), a normal map of the height (Normal map), a mesh with few triangles on flat ground and many on detail (Adaptive mesh, as GLB or OBJ), a scene for 3D programs with that mesh, the points wired into Points and the curves wired into Curves (USD scene, a .usda file), or a 1000 x 1000 heightmap and the four values to type for the weather sandbox Tempestarium (Tempestarium; always made with the CPU, warnings go to the Build notices)."),
    ParamSpec::new(
        "tile_size",
        "Tile Size",
        ParamKind::Int {
            min: TILE_MIN,
            max: TILE_MAX,
            default: 1024,
        },
    )
    .visible_when(TILES)
    .help("Width and height of one tile in pixels. Sizes like 1025 work with Shared Edge."),
    ParamSpec::new("shared_edge", "Shared Edge", ParamKind::Bool { default: false })
        .visible_when(TILES)
        .help("Neighbouring tiles repeat their border row and column, as many game engines need."),
    ParamSpec::new("y_up", "Rows Go North", ParamKind::Bool { default: false })
        .visible_when(TILES)
        .help("Count tile rows from the south instead of the north."),
    ParamSpec::new("naming", "Naming", ParamKind::Text)
        .visible_when(NOT_TEMPESTARIUM)
        .help("The file name pattern. Tokens: {name} {channel} {x} {y} {row} {col} {lod}. Tiles need {x} and {y}, or {row} and {col}. Empty means {name}, or {name}_{x}_{y} for tiles."),
    ParamSpec::new(
        "normalization",
        "Height Scale",
        ParamKind::Enum {
            options: NORMS,
            default: "world",
        },
    )
    .visible_when(Cond::All(&[HEIGHT_PORT, NOT_TEMPESTARIUM]))
    .help("World height range keeps the same scale in every build. Measured range stretches the heights found over the full file range."),
    ParamSpec::new("skirt", "Skirt", ParamKind::Bool { default: false })
        .visible_when(MESH)
        .help("Add walls around the mesh down to its lowest point, so it looks solid."),
    ParamSpec::new(
        "splat_preset",
        "Preset",
        ParamKind::Enum {
            options: SPLAT_PRESETS,
            default: "unity",
        },
    )
    .visible_when(SPLAT)
    .help("The file set of the splat map. Unity and Godot pack four layers into each RGBA image. Unreal writes one greyscale image per layer. The weights of every pixel add up to full weight over all files."),
    ParamSpec::new(
        "normal_convention",
        "Convention",
        ParamKind::Enum {
            options: NORMAL_CONVENTIONS,
            default: "opengl",
        },
    )
    .ui(UiHint::Segmented)
    .visible_when(NORMAL_MAP)
    .help("Which way green points. OpenGL (Y up) suits Blender, Unity and Godot. DirectX (Y down) suits Unreal."),
    ParamSpec::new(
        "normal_strength",
        "Strength",
        ParamKind::Float {
            min: 0.0,
            max: NORMAL_STRENGTH_MAX,
            soft_min: 0.0,
            soft_max: NORMAL_STRENGTH_SOFT_MAX,
            default: 1.0,
            step: 0.0,
            unit: Unit::None,
            log: false,
        },
    )
    .visible_when(NORMAL_MAP)
    .help("How strongly slopes tilt the normals. 1 uses the true slopes; higher values exaggerate small bumps. Not used when a normal colour is wired into Color."),
    ParamSpec::new(
        "mesh_error",
        "Max Error",
        ParamKind::Float {
            min: 0.0,
            max: MESH_ERROR_MAX_M,
            soft_min: 0.0,
            soft_max: MESH_ERROR_SOFT_MAX_M,
            default: MESH_ERROR_DEFAULT_M,
            step: 0.0,
            unit: Unit::Metres,
            log: false,
        },
    )
    .visible_when(MESHED)
    .help("How far the mesh may be from the height, up or down. Smaller values keep more detail and need more triangles."),
    ParamSpec::new(
        "mesh_triangles",
        "Max Triangles",
        ParamKind::Int {
            min: MESH_TRIANGLES_MIN,
            max: MESH_TRIANGLES_MAX,
            default: MESH_TRIANGLES_DEFAULT,
        },
    )
    .visible_when(MESHED)
    .help("The most triangles the mesh may have. When it is reached the mesh stops before Max Error is met; the build reports the error it reached. Large builds share the budget evenly between their tiles."),
    ParamSpec::new(
        "usd_up_axis",
        "Up Axis",
        ParamKind::Enum {
            options: USD_UP_AXES,
            default: "z",
        },
    )
    .ui(UiHint::Segmented)
    .visible_when(USD_SCENE)
    .help("Which axis points up in the USD scene. Z up suits Blender, Unreal and Houdini; Y up suits Maya and Unity. Positions are in metres either way."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Marks a result for the build and sets how it is written: which input, file format, bit depth, single file or tiles, and file names. It can also write a splat map of the masks wired into Layers, a normal map of the height, an adaptive mesh of the height (textured with the colour wired into Color), a USD scene with that mesh, the points wired into Points and the roads and rivers wired into Curves, or the heightmap and settings files of the weather sandbox Tempestarium. In the graph it passes its inputs through unchanged.",
    tags: &["output"],
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
        InputSpec::new("points", "Points", PortKind::Points).optional(),
        InputSpec::new("layers", "Layers", PortKind::Mask).variadic(),
        InputSpec::new(CURVES_INPUT, "Curves", PortKind::Path).variadic(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("color", "Color", PortKind::Color),
        OutputSpec::new("points", "Points", PortKind::Points),
    ],
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 3.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.output", "Output", "output")
};

/// The export settings of one Output node (the typed form of its parameters).
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    pub port: Port,
    pub name: String,
    pub format: Format,
    pub depth: Depth,
    pub layout: Layout,
    pub tile_size: u32,
    pub shared_edge: bool,
    pub y_up: bool,
    /// The naming template as stored (may be empty: see [`ExportSettings::naming_or_default`]).
    pub naming: String,
    pub normalization: Normalization,
    pub skirt: bool,
    pub splat_preset: SplatPreset,
    pub normal_convention: NormalConvention,
    pub normal_strength: f64,
    /// Largest vertical error of an adaptive mesh in metres.
    pub mesh_max_error: f64,
    /// Largest triangle count of an adaptive mesh.
    pub mesh_max_triangles: u32,
    /// Up axis of a USD scene.
    pub usd_up_axis: UsdUpAxis,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            port: Port::Height,
            name: String::new(),
            format: Format::Png,
            depth: Depth::U16,
            layout: Layout::Single,
            tile_size: 1024,
            shared_edge: false,
            y_up: false,
            naming: String::new(),
            normalization: Normalization::World,
            skirt: false,
            splat_preset: SplatPreset::Unity,
            normal_convention: NormalConvention::OpenGl,
            normal_strength: 1.0,
            mesh_max_error: MESH_ERROR_DEFAULT_M,
            mesh_max_triangles: MESH_TRIANGLES_DEFAULT as u32,
            usd_up_axis: UsdUpAxis::Z,
        }
    }
}

fn enum_of<T>(p: &Params, id: &str, parse: fn(&str) -> Option<T>) -> Result<T, NodeError> {
    let s = p.choice(id)?;
    parse(s).ok_or_else(|| NodeError::bad_param(id, format!("unknown option `{s}`")))
}

impl ExportSettings {
    /// The default base name when `name` is empty.
    pub const DEFAULT_NAME: &'static str = "terrain";

    /// Read the settings from (normalised) parameters.
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            port: enum_of(p, "port", Port::parse)?,
            name: p.text("name")?.to_string(),
            format: enum_of(p, "format", Format::parse)?,
            depth: enum_of(p, "depth", Depth::parse)?,
            layout: enum_of(p, "layout", Layout::parse)?,
            tile_size: p.int("tile_size")?.clamp(TILE_MIN, TILE_MAX) as u32,
            shared_edge: p.bool("shared_edge")?,
            y_up: p.bool("y_up")?,
            naming: p.text("naming")?.to_string(),
            normalization: enum_of(p, "normalization", Normalization::parse)?,
            skirt: p.bool("skirt")?,
            splat_preset: enum_of(p, "splat_preset", SplatPreset::parse)?,
            normal_convention: enum_of(p, "normal_convention", NormalConvention::parse)?,
            normal_strength: p.float("normal_strength")?,
            mesh_max_error: p.float("mesh_error")?,
            mesh_max_triangles: p
                .int("mesh_triangles")?
                .clamp(MESH_TRIANGLES_MIN, MESH_TRIANGLES_MAX)
                as u32,
            usd_up_axis: enum_of(p, "usd_up_axis", UsdUpAxis::parse)?,
        })
    }

    /// The parameters of these settings (every id of the node).
    pub fn to_params(&self) -> Params {
        let e = |s: &str| ParamValue::Enum(s.to_string());
        Params::new()
            .with("port", e(self.port.id()))
            .with("name", ParamValue::Text(self.name.clone()))
            .with("format", e(self.format.id()))
            .with("depth", e(self.depth.id()))
            .with("layout", e(self.layout.id()))
            .with("tile_size", ParamValue::Int(self.tile_size as i64))
            .with("shared_edge", ParamValue::Bool(self.shared_edge))
            .with("y_up", ParamValue::Bool(self.y_up))
            .with("naming", ParamValue::Text(self.naming.clone()))
            .with("normalization", e(self.normalization.id()))
            .with("skirt", ParamValue::Bool(self.skirt))
            .with("splat_preset", e(self.splat_preset.id()))
            .with("normal_convention", e(self.normal_convention.id()))
            .with("normal_strength", ParamValue::Float(self.normal_strength))
            .with("mesh_error", ParamValue::Float(self.mesh_max_error))
            .with(
                "mesh_triangles",
                ParamValue::Int(i64::from(self.mesh_max_triangles)),
            )
            .with("usd_up_axis", e(self.usd_up_axis.id()))
    }

    /// The base name used (`name`, or [`Self::DEFAULT_NAME`] when empty).
    pub fn name_or_default(&self) -> &str {
        if self.name.trim().is_empty() {
            Self::DEFAULT_NAME
        } else {
            &self.name
        }
    }

    /// The naming template used (`naming`, or the default of the layout when empty).
    pub fn naming_or_default(&self) -> &str {
        if !self.naming.trim().is_empty() {
            &self.naming
        } else if self.layout == Layout::Tiles {
            "{name}_{x}_{y}"
        } else {
            "{name}"
        }
    }

    /// Whether the format writes a mesh.
    pub fn is_mesh(&self) -> bool {
        matches!(self.format, Format::Obj | Format::PlyMesh | Format::Glb)
    }

    /// True when Skirt is on but the export leaves it out: with a wire on Mask the mesh is only
    /// the part where the mask is above 0, and that part has no straight border.
    fn skirt_is_off(&self, mask_has_a_wire: bool) -> bool {
        mask_has_a_wire && self.skirt && self.is_mesh() && self.layout == Layout::Single
    }

    /// The depths a format can write for the chosen port and layout (empty for meshes and
    /// points, and for formats a splat or normal map cannot use).
    pub fn depths(&self) -> &'static [Depth] {
        match (self.layout, self.format) {
            (Layout::Splat, Format::Png) | (Layout::NormalMap, Format::Png) => {
                return &[Depth::U8, Depth::U16];
            }
            (Layout::Splat, Format::Exr) => return &[Depth::F32],
            (Layout::AdaptiveMesh | Layout::UsdScene | Layout::Tempestarium, _) => return &[],
            _ => {}
        }
        match (self.format, self.port) {
            (Format::Png, Port::Color) => &[Depth::U8],
            (Format::Png, _) => &[Depth::U8, Depth::U16],
            (Format::Webp, _) => &[Depth::U8],
            (Format::Tiff, Port::Color) => &[Depth::U8],
            (Format::Tiff, _) => &[Depth::U8, Depth::U16, Depth::F32],
            (Format::Exr, _) => &[Depth::F16, Depth::F32],
            (Format::Raw, _) => &[Depth::U16, Depth::F32],
            _ => &[],
        }
    }

    /// Everything that keeps these settings from being written, in plain sentences (empty when
    /// they can be written).
    pub fn problems(&self) -> Vec<String> {
        let mut v = Vec::new();
        self.name_problems(&mut v);
        self.format_problems(&mut v);
        self.naming_problems(&mut v);
        v
    }

    /// The file name may use only letters, digits, dashes, dots and underscores.
    fn name_problems(&self, v: &mut Vec<String>) {
        let name = self.name_or_default();
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            || name.starts_with('.')
        {
            v.push(format!(
                "The name `{name}` may use only letters, digits, dashes, dots and underscores."
            ));
        }
    }

    /// The format must suit the port (or the layout), and the bit depth must suit the format.
    fn format_problems(&self, v: &mut Vec<String>) {
        let fmt_ok = match self.layout {
            Layout::Splat => self.splat_format_ok(v),
            Layout::NormalMap => self.normal_map_format_ok(v),
            Layout::AdaptiveMesh => self.adaptive_mesh_format_ok(v),
            Layout::UsdScene => self.usd_scene_port_ok(v),
            Layout::Tempestarium => self.tempestarium_port_ok(v),
            Layout::Single | Layout::Tiles => self.port_format_ok(v),
        };
        if !fmt_ok {
            return;
        }
        let depths = self.depths();
        if !depths.is_empty() && !depths.contains(&self.depth) {
            v.push(format!(
                "{} cannot hold {} values here; use {}.",
                label_of(FORMATS, self.format.id()),
                label_of(DEPTHS, self.depth.id()),
                depths
                    .iter()
                    .map(|d| label_of(DEPTHS, d.id()))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ));
        }
    }

    /// A splat map is a PNG or OpenEXR file set.
    fn splat_format_ok(&self, v: &mut Vec<String>) -> bool {
        let ok = matches!(self.format, Format::Png | Format::Exr);
        if !ok {
            v.push("Splat RGBA is written as PNG or OpenEXR.".into());
        }
        ok
    }

    /// A normal map is a PNG made from Height, or from a normal colour wired into Color.
    fn normal_map_format_ok(&self, v: &mut Vec<String>) -> bool {
        let ok = self.format == Format::Png;
        if !ok {
            v.push("Normal map is written as PNG.".into());
        }
        let port_ok = matches!(self.port, Port::Height | Port::Color);
        if !port_ok {
            v.push("Normal map writes Height, or a normal colour wired into Color.".into());
        }
        ok && port_ok
    }

    /// An adaptive mesh is a GLB or OBJ mesh of Height.
    fn adaptive_mesh_format_ok(&self, v: &mut Vec<String>) -> bool {
        let ok = matches!(self.format, Format::Glb | Format::Obj);
        if !ok {
            v.push("Adaptive mesh is written as GLB mesh or OBJ mesh.".into());
        }
        let port_ok = self.port == Port::Height;
        if !port_ok {
            v.push(
                "Adaptive mesh writes Height (a colour wired into Color becomes its texture)."
                    .into(),
            );
        }
        ok && port_ok
    }

    /// A USD scene is made from Height (any format choice is ignored: the file is `.usda`).
    fn usd_scene_port_ok(&self, v: &mut Vec<String>) -> bool {
        let ok = self.port == Port::Height;
        if !ok {
            v.push("USD scene writes Height (with the colour, points and curves wired in).".into());
        }
        ok
    }

    /// Tempestarium reads a heightmap (Format, Depth and Name are not used: the files are
    /// fixed, plan 5.1).
    fn tempestarium_port_ok(&self, v: &mut Vec<String>) -> bool {
        let ok = self.port == Port::Height;
        if !ok {
            v.push("Tempestarium writes Height.".into());
        }
        ok
    }

    /// Single files and tiles: the format must suit the written port.
    fn port_format_ok(&self, v: &mut Vec<String>) -> bool {
        if self.format == Format::Glb {
            v.push("GLB mesh is written with the Adaptive mesh layout.".into());
            return false;
        }
        let ok = match self.port {
            Port::Points => matches!(self.format, Format::Csv | Format::PlyPoints),
            Port::Height => !matches!(self.format, Format::Webp | Format::Csv | Format::PlyPoints),
            Port::Mask => !matches!(
                self.format,
                Format::Obj | Format::PlyMesh | Format::Glb | Format::Csv | Format::PlyPoints
            ),
            Port::Color => matches!(
                self.format,
                Format::Png | Format::Webp | Format::Tiff | Format::Exr
            ),
        };
        if !ok {
            v.push(format!(
                "{} cannot be written as {}.",
                label_of(PORTS, self.port.id()),
                label_of(FORMATS, self.format.id())
            ));
        }
        ok
    }

    /// Tiles need a raster port and a naming pattern with position tokens; no naming pattern
    /// may name folders or unknown tokens.
    fn naming_problems(&self, v: &mut Vec<String>) {
        let n = self.naming_or_default();
        if self.layout == Layout::Tiles {
            if self.is_mesh() || self.port == Port::Points {
                v.push("Meshes and points are written as one file, not as tiles.".into());
            }
            let xy = n.contains("{x}") && n.contains("{y}");
            let rc = n.contains("{row}") && n.contains("{col}");
            if !(xy || rc) {
                v.push("Tile names need {x} and {y}, or {row} and {col}.".into());
            }
        }
        if n.contains('/') || n.contains('\\') || n.contains("..") {
            v.push("The naming pattern must not contain folders.".into());
        }
        let mut rest = n.to_string();
        for t in NAMING_TOKENS {
            rest = rest.replace(t, "");
        }
        if rest.contains('{') || rest.contains('}') {
            v.push(format!(
                "The naming pattern has an unknown token; use {}.",
                NAMING_TOKENS.join(" ")
            ));
        }
    }

    /// The file name (without extension) of a tile or of the single file: the template with
    /// its tokens filled in.
    pub fn file_stem(&self, channel: &str, x: u32, y: u32, row: u32, col: u32, lod: u32) -> String {
        self.naming_or_default()
            .replace("{name}", self.name_or_default())
            .replace("{channel}", channel)
            .replace("{x}", &x.to_string())
            .replace("{y}", &y.to_string())
            .replace("{row}", &row.to_string())
            .replace("{col}", &col.to_string())
            .replace("{lod}", &lod.to_string())
    }

    /// The file extension of the format.
    pub fn extension(&self) -> &'static str {
        match self.layout {
            Layout::UsdScene => return "usda",
            Layout::Tempestarium => return "png",
            _ => {}
        }
        match self.format {
            Format::Png => "png",
            Format::Webp => "webp",
            Format::Tiff => "tif",
            Format::Exr => "exr",
            Format::Raw => match self.depth {
                Depth::F32 | Depth::F16 => "r32",
                _ => "r16",
            },
            Format::Obj => "obj",
            Format::PlyMesh | Format::PlyPoints => "ply",
            Format::Csv => "csv",
            Format::Glb => "glb",
        }
    }
}

fn label_of(opts: &[(&str, &'static str)], id: &str) -> &'static str {
    opts.iter().find(|(i, _)| *i == id).map_or("?", |(_, l)| l)
}

/// The Output node.
pub struct Output;

/// The variadic mask input whose slots are the layers of a splat map.
pub const SPLAT_INPUT: &str = "layers";
/// The variadic path input whose slots are the curves of a USD scene (roads, rivers).
pub const CURVES_INPUT: &str = "curves";

const FIELD_PORTS: [(&str, FieldKind); 3] = [
    ("height", FieldKind::Height),
    ("mask", FieldKind::Mask),
    ("color", FieldKind::Color),
];

impl Node for Output {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = ExportSettings::from_params(ctx.p())?;
        let mut fields: Vec<(&str, Arc<Field>)> = Vec::new();
        for (id, kind) in FIELD_PORTS {
            if !ctx.wants(id) {
                continue;
            }
            let f = match ctx.fields(id).first() {
                // the same map, not a copy
                Some(f) if f.region == r => f.clone(),
                Some(f) => Arc::new(f.crop(&r)?),
                None => Arc::new(Field::new(kind, r)),
            };
            fields.push((id, f));
        }
        let points = if ctx.wants("points") {
            Some(Arc::new(ctx.points("points").cloned().unwrap_or_default()))
        } else {
            None
        };
        let has = |port: Port| match port {
            Port::Height => ctx.field("height").is_some(),
            Port::Mask => ctx.field("mask").is_some(),
            Port::Color => ctx.field("color").is_some(),
            Port::Points => ctx.points("points").is_some(),
        };
        let connected = match s.layout {
            Layout::Splat => !ctx.fields(SPLAT_INPUT).is_empty(),
            _ => has(s.port),
        };
        let wired = [Port::Height, Port::Mask, Port::Color, Port::Points]
            .into_iter()
            .find(|p| has(*p));
        ctx.cancelled()?;
        if !connected {
            ctx.warn(not_connected_warning(&s, wired));
        }
        for p in s.problems() {
            ctx.warn(p);
        }
        if s.skirt_is_off(ctx.field("mask").is_some()) {
            ctx.warn("Skirt has no effect when Mask has a wire.".into());
        }
        for (id, f) in fields {
            ctx.set(id, f);
        }
        if let Some(p) = points {
            ctx.set("points", p);
        }
        Ok(())
    }
}

/// The warning of an Output whose written input has nothing connected. With a `wired` input,
/// it also says how to write that one (an Output added after a color node still writes Height).
fn not_connected_warning(s: &ExportSettings, wired: Option<Port>) -> String {
    if s.layout == Layout::Splat {
        return "Splat RGBA writes the masks wired into Layers, but none is connected.".into();
    }
    let mut w = format!(
        "Output writes {} but nothing is connected there.",
        label_of(PORTS, s.port.id())
    );
    if let Some(p) = wired {
        w.push_str(&format!(
            " Below Write in the inspector, click {}.",
            label_of(PORTS, p.id())
        ));
    }
    w
}

/// An empty point set (for callers that need the Output default).
pub fn no_points() -> PointSet {
    PointSet::default()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use proptest::prelude::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::region::Region;

    #[test]
    fn the_not_connected_warning_names_the_input_that_has_a_wire() {
        let s = ExportSettings::default();
        assert_eq!(
            not_connected_warning(&s, None),
            "Output writes Height but nothing is connected there."
        );
        assert_eq!(
            not_connected_warning(&s, Some(Port::Color)),
            "Output writes Height but nothing is connected there. \
             Below Write in the inspector, click Color."
        );
    }

    #[test]
    fn a_map_of_the_region_goes_through_without_a_copy() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let part = Region::on_grid(1.0, 2, 2, 4, 4);
        let height = Arc::new(Field::filled(FieldKind::Height, r, 5.0));
        let mut b = MemBackend::new(&SPEC, r).input("height", height.clone());
        b.run(&Output).unwrap();
        assert!(Arc::ptr_eq(b.output_field("height").unwrap(), &height));
        let mut b = MemBackend::new(&SPEC, r).input("height", height.clone());
        b.set_region(part);
        b.run(&Output).unwrap();
        assert_eq!(
            **b.output_field("height").unwrap(),
            height.crop(&part).unwrap()
        );
    }

    #[test]
    fn skirt_with_a_mask_gives_a_notice() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let warnings = |skirt: bool, format: &str, mask: bool| {
            let p = Params::defaults(PARAMS)
                .with("skirt", ParamValue::Bool(skirt))
                .with("format", ParamValue::Enum(format.into()));
            let mut b = MemBackend::new(&SPEC, r)
                .with_params(&p)
                .unwrap()
                .input("height", Field::filled(FieldKind::Height, r, 5.0));
            if mask {
                b = b.input("mask", Field::filled(FieldKind::Mask, r, 1.0));
            }
            b.run(&Output).unwrap();
            b.warnings().to_vec()
        };
        assert_eq!(
            warnings(true, "obj", true),
            ["Skirt has no effect when Mask has a wire."]
        );
        for (skirt, format, mask) in [
            (true, "obj", false),
            (false, "obj", true),
            (true, "png", true),
        ] {
            assert_eq!(
                warnings(skirt, format, mask),
                [""; 0],
                "{skirt} {format} {mask}"
            );
        }
    }

    #[test]
    fn defaults_read_from_the_spec() {
        let s = ExportSettings::from_params(&Params::defaults(PARAMS)).unwrap();
        assert_eq!(s, ExportSettings::default());
        assert!(s.problems().is_empty(), "{:?}", s.problems());
        assert_eq!(s.file_stem("height", 0, 0, 0, 0, 0), "terrain");
        assert_eq!(s.extension(), "png");
    }

    #[test]
    fn every_option_round_trips() {
        for &port in Port::ALL {
            for &format in Format::ALL {
                for &depth in Depth::ALL {
                    for &layout in Layout::ALL {
                        let s = ExportSettings {
                            port,
                            format,
                            depth,
                            layout,
                            name: "isle_01".into(),
                            naming: "{name}_{row}_{col}".into(),
                            tile_size: 1025,
                            shared_edge: true,
                            y_up: true,
                            normalization: Normalization::Measured,
                            skirt: true,
                            splat_preset: SplatPreset::Godot,
                            normal_convention: NormalConvention::DirectX,
                            normal_strength: 2.5,
                            mesh_max_error: 0.25,
                            mesh_max_triangles: 12_345,
                            usd_up_axis: UsdUpAxis::Y,
                        };
                        let p = Params::normalize(PARAMS, &s.to_params()).unwrap();
                        let back = Params::from_json(&p.to_json()).unwrap();
                        assert_eq!(back, p);
                        assert_eq!(ExportSettings::from_params(&back).unwrap(), s);
                    }
                }
            }
        }
    }

    fn any_settings() -> impl Strategy<Value = ExportSettings> {
        (
            0..Port::ALL.len(),
            0..Format::ALL.len(),
            0..Depth::ALL.len(),
            0..Layout::ALL.len(),
            "[a-z0-9_.-]{0,12}",
            "[a-z{}_]{0,16}",
            TILE_MIN..=TILE_MAX,
            any::<(bool, bool, bool, bool)>(),
            (
                0..SplatPreset::ALL.len(),
                0..NormalConvention::ALL.len(),
                0.0..NORMAL_STRENGTH_MAX,
            ),
            (
                0.0..MESH_ERROR_MAX_M,
                MESH_TRIANGLES_MIN..=MESH_TRIANGLES_MAX,
            ),
        )
            .prop_map(
                |(p, f, d, l, name, naming, t, (a, b, c, m), (sp, nc, ns), (me, mt))| {
                    ExportSettings {
                        port: Port::ALL[p],
                        format: Format::ALL[f],
                        depth: Depth::ALL[d],
                        layout: Layout::ALL[l],
                        name,
                        naming,
                        tile_size: t as u32,
                        shared_edge: a,
                        y_up: b,
                        skirt: c,
                        normalization: if m {
                            Normalization::Measured
                        } else {
                            Normalization::World
                        },
                        splat_preset: SplatPreset::ALL[sp],
                        normal_convention: NormalConvention::ALL[nc],
                        normal_strength: ns,
                        mesh_max_error: me,
                        mesh_max_triangles: mt as u32,
                        usd_up_axis: if m { UsdUpAxis::Y } else { UsdUpAxis::Z },
                    }
                },
            )
    }

    proptest! {
        #[test]
        fn settings_round_trip_through_params_and_json(s in any_settings()) {
            let p = Params::normalize(PARAMS, &s.to_params()).unwrap();
            let back = Params::from_json(&p.to_json()).unwrap();
            prop_assert_eq!(ExportSettings::from_params(&back).unwrap(), s);
        }
    }

    #[test]
    fn problems_name_bad_combinations() {
        let ok = ExportSettings::default();
        let bad = |f: &dyn Fn(&mut ExportSettings)| {
            let mut s = ok.clone();
            f(&mut s);
            s.problems()
        };
        assert_eq!(bad(&|s| s.format = Format::Webp).len(), 1, "webp height");
        assert_eq!(bad(&|s| s.depth = Depth::F16).len(), 1, "png f16");
        assert_eq!(bad(&|s| s.format = Format::Csv).len(), 1, "csv height");
        assert!(
            bad(&|s| {
                s.format = Format::Obj;
                s.layout = Layout::Tiles;
            })
            .iter()
            .any(|p| p.contains("tiles"))
        );
        assert!(!bad(&|s| s.name = "../x".into()).is_empty());
        assert!(!bad(&|s| s.naming = "{name}/{x}".into()).is_empty());
        assert!(!bad(&|s| s.naming = "{nme}".into()).is_empty());
        assert!(
            bad(&|s| {
                s.layout = Layout::Tiles;
                s.naming = "{name}_{x}".into();
            })
            .iter()
            .any(|p| p.contains("Tile names"))
        );
        assert!(
            bad(&|s| s.layout = Layout::Tiles).is_empty(),
            "default tile naming"
        );
        assert!(
            bad(&|s| {
                s.port = Port::Points;
                s.format = Format::PlyPoints;
            })
            .is_empty()
        );
        assert!(
            bad(&|s| {
                s.port = Port::Color;
                s.format = Format::Png;
                s.depth = Depth::U8;
            })
            .is_empty()
        );
        assert!(
            bad(&|s| {
                s.format = Format::Raw;
                s.depth = Depth::F32;
            })
            .is_empty()
        );
    }

    #[test]
    fn file_stems_and_extensions() {
        let s = ExportSettings {
            name: "isle".into(),
            layout: Layout::Tiles,
            ..ExportSettings::default()
        };
        assert_eq!(s.file_stem("height", 3, 4, 1, 2, 0), "isle_3_4");
        let s = ExportSettings {
            naming: "{name}_{channel}_r{row}c{col}_l{lod}".into(),
            ..s
        };
        assert_eq!(s.file_stem("mask", 3, 4, 1, 2, 5), "isle_mask_r1c2_l5");
        let raw = ExportSettings {
            format: Format::Raw,
            ..ExportSettings::default()
        };
        assert_eq!(raw.extension(), "r16");
        assert!(no_points().is_empty());
    }

    #[test]
    fn passes_inputs_through_and_warns() {
        let r = Region::on_grid(4.0, 1, 2, 6, 6);
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + y) as f32);
        let mut b = MemBackend::new(&SPEC, r).input("height", h.clone());
        b.run(&Output).unwrap();
        assert!(b.output_field("height").unwrap().bits_eq(&h));
        assert!(
            b.output_field("mask")
                .unwrap()
                .data()
                .iter()
                .all(|&v| v == 0.0)
        );
        assert_eq!(b.output_field("color").unwrap().channels, 4);
        assert!(b.warnings().is_empty(), "{:?}", b.warnings());

        let p = ExportSettings {
            port: Port::Points,
            ..ExportSettings::default()
        }
        .to_params();
        let mut b = MemBackend::new(&SPEC, r).with_params(&p).unwrap();
        b.run(&Output).unwrap();
        // nothing connected, and PNG cannot hold points
        assert_eq!(b.warnings().len(), 2, "{:?}", b.warnings());
    }

    #[test]
    fn usd_scene_layout_writes_a_usda_file_of_height() {
        let usd = ExportSettings {
            layout: Layout::UsdScene,
            usd_up_axis: UsdUpAxis::Y,
            ..ExportSettings::default()
        };
        assert!(usd.problems().is_empty(), "{:?}", usd.problems());
        assert!(usd.depths().is_empty());
        assert_eq!(usd.extension(), "usda");
        assert_eq!(ExportSettings::from_params(&usd.to_params()).unwrap(), usd);
        let color = ExportSettings {
            port: Port::Color,
            ..usd
        };
        assert_eq!(
            color.problems(),
            vec![
                "USD scene writes Height (with the colour, points and curves wired in)."
                    .to_string()
            ]
        );
        let p = usd_params();
        assert!(!visible(&p, "format"), "Format is not used by a USD scene");
        assert!(visible(&p, "mesh_error") && visible(&p, "usd_up_axis"));
    }

    #[test]
    fn tempestarium_layout_writes_height_with_fixed_files() {
        let t = ExportSettings {
            layout: Layout::Tempestarium,
            ..ExportSettings::default()
        };
        assert!(t.problems().is_empty(), "{:?}", t.problems());
        assert!(t.depths().is_empty());
        assert_eq!(t.extension(), "png");
        assert_eq!(ExportSettings::from_params(&t.to_params()).unwrap(), t);
        let mask = ExportSettings {
            port: Port::Mask,
            ..t.clone()
        };
        assert_eq!(
            mask.problems(),
            vec!["Tempestarium writes Height.".to_string()]
        );
        let p = t.to_params();
        for hidden in ["format", "depth", "name", "naming", "normalization"] {
            assert!(!visible(&p, hidden), "{hidden} is not used by Tempestarium");
        }
        assert!(visible(&p, "port") && visible(&p, "layout"));
        let single = ExportSettings::default().to_params();
        assert!(
            ["format", "depth", "name", "naming", "normalization"]
                .iter()
                .all(|id| visible(&single, id))
        );
    }

    fn usd_params() -> Params {
        ExportSettings {
            layout: Layout::UsdScene,
            ..ExportSettings::default()
        }
        .to_params()
    }

    fn visible(p: &Params, id: &str) -> bool {
        let spec = PARAMS.iter().find(|s| s.id == id).unwrap();
        spec.visible_when.is_none_or(|c| c.eval(p))
    }

    #[test]
    fn adaptive_mesh_layout_writes_glb_or_obj_of_height() {
        let glb = ExportSettings {
            layout: Layout::AdaptiveMesh,
            format: Format::Glb,
            ..ExportSettings::default()
        };
        assert!(glb.problems().is_empty(), "{:?}", glb.problems());
        assert!(glb.depths().is_empty());
        assert_eq!((glb.extension(), glb.is_mesh()), ("glb", true));
        let obj = ExportSettings {
            format: Format::Obj,
            ..glb.clone()
        };
        assert!(obj.problems().is_empty(), "{:?}", obj.problems());
        let png = ExportSettings {
            format: Format::Png,
            ..glb.clone()
        };
        assert_eq!(png.problems().len(), 1, "{:?}", png.problems());
        let mask = ExportSettings {
            port: Port::Mask,
            ..glb.clone()
        };
        assert_eq!(mask.problems().len(), 1, "{:?}", mask.problems());
        let single = ExportSettings {
            layout: Layout::Single,
            ..glb
        };
        assert_eq!(
            single.problems(),
            vec!["GLB mesh is written with the Adaptive mesh layout.".to_string()]
        );
    }

    #[test]
    fn splat_and_normal_map_layouts_check_their_formats() {
        let splat = ExportSettings {
            layout: Layout::Splat,
            depth: Depth::U8,
            ..ExportSettings::default()
        };
        assert!(splat.problems().is_empty(), "{:?}", splat.problems());
        let exr = ExportSettings {
            format: Format::Exr,
            depth: Depth::F32,
            ..splat.clone()
        };
        assert!(exr.problems().is_empty(), "{:?}", exr.problems());
        let half = ExportSettings {
            depth: Depth::F16,
            ..exr.clone()
        };
        assert_eq!(half.problems().len(), 1, "{:?}", half.problems());
        let tiff = ExportSettings {
            format: Format::Tiff,
            ..splat.clone()
        };
        assert!(tiff.problems()[0].contains("Splat RGBA"));
        let normal = ExportSettings {
            layout: Layout::NormalMap,
            ..ExportSettings::default()
        };
        assert!(normal.problems().is_empty(), "{:?}", normal.problems());
        let from_mask = ExportSettings {
            port: Port::Mask,
            ..normal.clone()
        };
        assert_eq!(from_mask.problems().len(), 1);
        let raw = ExportSettings {
            format: Format::Raw,
            ..normal
        };
        assert!(raw.problems()[0].contains("PNG"));
    }

    #[test]
    fn splat_layout_warns_without_layers() {
        let r = Region::on_grid(4.0, 0, 0, 4, 4);
        let p = ExportSettings {
            layout: Layout::Splat,
            depth: Depth::U8,
            ..ExportSettings::default()
        }
        .to_params();
        let mut b = MemBackend::new(&SPEC, r).with_params(&p).unwrap();
        b.run(&Output).unwrap();
        assert_eq!(b.warnings().len(), 1, "{:?}", b.warnings());
        assert!(b.warnings()[0].contains("Layers"));
        let m = Field::filled(FieldKind::Mask, r, 0.5);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input(SPLAT_INPUT, m.clone())
            .input(SPLAT_INPUT, m);
        b.run(&Output).unwrap();
        assert!(b.warnings().is_empty(), "{:?}", b.warnings());
    }
}
