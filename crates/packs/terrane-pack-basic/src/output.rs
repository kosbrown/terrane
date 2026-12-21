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
//! | `format` | enum | `png`, `webp`, `tiff`, `exr`, `raw`, `obj`, `ply_mesh`, `csv`, `ply_points` |
//! | `depth` | enum | `u8`, `u16`, `f16`, `f32` |
//! | `layout` | enum | `single`, `tiles` |
//! | `tile_size` | int | 16 ..= 16384 pixels (2^n + 1 sizes allowed) |
//! | `shared_edge` | bool | neighbouring tiles share their edge row and column |
//! | `y_up` | bool | tile row 0 is the southern row |
//! | `naming` | text | file name template, tokens `{name} {channel} {x} {y} {row} {col} {lod}` |
//! | `normalization` | enum | `world` (the world height range), `measured` (the range found) |
//! | `skirt` | bool | meshes get a skirt down to the lowest height |
//!
//! [`ExportSettings::problems`] lists combinations that cannot be written (for example a WebP
//! height, or tiles of a mesh); the node shows them as notices and the build refuses them.

use crate::common::on_region;
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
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
    /// One file or a tile set.
    Layout, LAYOUTS {
        Single = "single" / "Single file",
        Tiles = "tiles" / "Tiles",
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
    .help("The file type. PNG, TIFF, OpenEXR and RAW suit heights and masks. WebP suits colours and masks. OBJ and PLY mesh write the height as a 3D surface. CSV and PLY points write points."),
    ParamSpec::new(
        "depth",
        "Depth",
        ParamKind::Enum {
            options: DEPTHS,
            default: "u16",
        },
    )
    .help("Bits per value. 16-bit is good for heights. 8-bit is enough for colours and masks."),
    ParamSpec::new(
        "layout",
        "Layout",
        ParamKind::Enum {
            options: LAYOUTS,
            default: "single",
        },
    )
    .ui(UiHint::Segmented)
    .help("One file, or a set of tiles for very large builds and game engines."),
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
        .help("The file name pattern. Tokens: {name} {channel} {x} {y} {row} {col} {lod}. Tiles need {x} and {y}, or {row} and {col}. Empty means {name}, or {name}_{x}_{y} for tiles."),
    ParamSpec::new(
        "normalization",
        "Height Scale",
        ParamKind::Enum {
            options: NORMS,
            default: "world",
        },
    )
    .visible_when(HEIGHT_PORT)
    .help("World height range keeps the same scale in every build. Measured range stretches the heights found over the full file range."),
    ParamSpec::new("skirt", "Skirt", ParamKind::Bool { default: false })
        .visible_when(MESH)
        .help("Add walls around the mesh down to its lowest point, so it looks solid."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Marks a result for the build and sets how it is written: which input, file format, bit depth, single file or tiles, and file names. In the graph it passes its inputs through unchanged.",
    tags: &["output"],
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height).optional(),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
        InputSpec::new("color", "Color", PortKind::Color).optional(),
        InputSpec::new("points", "Points", PortKind::Points).optional(),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("color", "Color", PortKind::Color),
        OutputSpec::new("points", "Points", PortKind::Points),
    ],
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 1.0,
        mem_layers: 0,
    },
    ..NodeSpec::new("basic.output", "Output", "output")
};

/// The export settings of one Output node (the typed form of its parameters).
#[derive(Clone, Debug, PartialEq, Eq)]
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
        matches!(self.format, Format::Obj | Format::PlyMesh)
    }

    /// The depths a format can write for the chosen port (empty for meshes and points).
    pub fn depths(&self) -> &'static [Depth] {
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

    /// The format must suit the port, and the bit depth must suit the format.
    fn format_problems(&self, v: &mut Vec<String>) {
        let fmt_ok = match self.port {
            Port::Points => matches!(self.format, Format::Csv | Format::PlyPoints),
            Port::Height => !matches!(self.format, Format::Webp | Format::Csv | Format::PlyPoints),
            Port::Mask => !matches!(
                self.format,
                Format::Obj | Format::PlyMesh | Format::Csv | Format::PlyPoints
            ),
            Port::Color => matches!(
                self.format,
                Format::Png | Format::Webp | Format::Tiff | Format::Exr
            ),
        };
        if !fmt_ok {
            v.push(format!(
                "{} cannot be written as {}.",
                label_of(PORTS, self.port.id()),
                label_of(FORMATS, self.format.id())
            ));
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
        }
    }
}

fn label_of(opts: &[(&str, &'static str)], id: &str) -> &'static str {
    opts.iter().find(|(i, _)| *i == id).map_or("?", |(_, l)| l)
}

/// The Output node.
pub struct Output;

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
        let mut fields: Vec<(&str, Field)> = Vec::new();
        for (id, kind) in FIELD_PORTS {
            if !ctx.wants(id) {
                continue;
            }
            let f = match ctx.field(id) {
                Some(f) => on_region(f, &r)?.into_owned(),
                None => Field::new(kind, r),
            };
            fields.push((id, f));
        }
        let points = if ctx.wants("points") {
            Some(Arc::new(ctx.points("points").cloned().unwrap_or_default()))
        } else {
            None
        };
        let connected = match s.port {
            Port::Height => ctx.field("height").is_some(),
            Port::Mask => ctx.field("mask").is_some(),
            Port::Color => ctx.field("color").is_some(),
            Port::Points => ctx.points("points").is_some(),
        };
        ctx.cancelled()?;
        if !connected {
            ctx.warn(format!(
                "Output writes {} but nothing is connected there.",
                label_of(PORTS, s.port.id())
            ));
        }
        for p in s.problems() {
            ctx.warn(p);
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
        )
            .prop_map(
                |(p, f, d, l, name, naming, t, (a, b, c, m))| ExportSettings {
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
}
