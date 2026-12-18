//! Fixture nodes: one node per `ParamKind` (`trial.param_<kind>`, 21 kinds) and a Convert node.
//!
//! Each `trial.param_<kind>` node has one parameter `value` of its kind, reads it with the typed
//! getter of that kind and writes the Scalar field `value = s + RAMP * y` (`s` a number made
//! from the parameter, `y` the world y in metres), so the inspector, the document format and the
//! harness see every kind once. Exceptions:
//! - `trial.param_paint` (tag `paint-mask`) renders its paint layer as the Mask output `mask`;
//! - `trial.param_layer_list` adds its variadic `items` inputs to the value.
//!
//! `trial.convert_color` (tag `convert`) turns a colour into a height: the luminance mapped onto
//! the world's height range.

use crate::common::metres;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::par;
use terrane_core::paint::PaintLayer;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{InputSpec, NodeSpec, OutputSpec};

/// Slope of the ramp added to every fixture value, per metre of world y.
pub const RAMP: f64 = 1e-3;

/// Number of nodes this module registers.
pub const FIXTURE_COUNT: usize = 22;

/// The kinds, in `ParamKind` order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Float,
    Int,
    Bool,
    Enum,
    Seed,
    Vec2,
    Vec3,
    Angle,
    Color,
    Gradient,
    Curve1D,
    Text,
    FilePath,
    Transform2D,
    Transform3D,
    Region,
    Paths,
    Paint,
    PaletteRef,
    LayerList,
    Table,
}

const VALUE_OUT: &[OutputSpec] = &[OutputSpec::new("value", "Value", PortKind::Scalar)];
const ITEM: &[ParamSpec] = &[ParamSpec::float("weight", "Weight", 0.0, 1.0, 1.0)];
const COLUMNS: &[ParamSpec] = &[
    ParamSpec::new("name", "Name", ParamKind::Text),
    metres("size", "Size", (0.0, 100.0), (0.0, 100.0), 10.0),
];

macro_rules! fixture {
    ($spec:ident, $id:literal, $label:literal, $kind:expr) => {
        fixture!(
            $spec,
            $id,
            $label,
            $kind,
            NodeSpec {
                ..NodeSpec::new($id, $label, "trial")
            }
        );
    };
    ($spec:ident, $id:literal, $label:literal, $kind:expr, $base:expr) => {
        static $spec: NodeSpec = NodeSpec {
            help: "Trial fixture: one parameter of one kind.",
            params: &[ParamSpec::new("value", "Value", $kind)],
            outputs: VALUE_OUT,
            ..$base
        };
    };
}

fixture!(FLOAT, "trial.param_float", "Fixture Float", metres_kind());
fixture!(
    INT,
    "trial.param_int",
    "Fixture Int",
    ParamKind::Int {
        min: -100,
        max: 100,
        default: 3
    }
);
fixture!(
    BOOL,
    "trial.param_bool",
    "Fixture Bool",
    ParamKind::Bool { default: true }
);
fixture!(
    ENUM,
    "trial.param_enum",
    "Fixture Enum",
    ParamKind::Enum {
        options: &[("low", "Low"), ("mid", "Middle"), ("high", "High")],
        default: "mid",
    }
);
fixture!(SEED, "trial.param_seed", "Fixture Seed", ParamKind::Seed);
fixture!(
    VEC2,
    "trial.param_vec2",
    "Fixture Vec2",
    ParamKind::Vec2 {
        default: [1.0, 2.0]
    }
);
fixture!(
    VEC3,
    "trial.param_vec3",
    "Fixture Vec3",
    ParamKind::Vec3 {
        default: [1.0, 2.0, 3.0]
    }
);
fixture!(
    ANGLE,
    "trial.param_angle",
    "Fixture Angle",
    ParamKind::Angle { default: 45.0 }
);
fixture!(
    COLOR,
    "trial.param_color",
    "Fixture Colour",
    ParamKind::Color {
        default: [0.2, 0.4, 0.6, 1.0]
    }
);
fixture!(
    GRADIENT,
    "trial.param_gradient",
    "Fixture Gradient",
    ParamKind::Gradient
);
fixture!(
    CURVE,
    "trial.param_curve",
    "Fixture Curve",
    ParamKind::Curve1D
);
fixture!(TEXT, "trial.param_text", "Fixture Text", ParamKind::Text);
fixture!(
    FILE,
    "trial.param_file_path",
    "Fixture File",
    ParamKind::FilePath {
        filters: &["png", "tif"]
    }
);
fixture!(
    T2,
    "trial.param_transform2d",
    "Fixture Transform 2D",
    ParamKind::Transform2D
);
fixture!(
    T3,
    "trial.param_transform3d",
    "Fixture Transform 3D",
    ParamKind::Transform3D
);
fixture!(
    REGION,
    "trial.param_region",
    "Fixture Region",
    ParamKind::Region
);
fixture!(
    PATHS,
    "trial.param_paths",
    "Fixture Paths",
    ParamKind::Paths {
        closed: Some(false),
        per_knot: &["width", "strength"],
    }
);
fixture!(
    PALETTE,
    "trial.param_palette_ref",
    "Fixture Palette",
    ParamKind::PaletteRef
);
fixture!(
    LAYERS,
    "trial.param_layer_list",
    "Fixture Layer List",
    ParamKind::LayerList {
        item: ITEM,
        inputs: &["items"],
    },
    NodeSpec {
        inputs: &[InputSpec::new("items", "Items", PortKind::Height)
            .optional()
            .variadic()],
        ..NodeSpec::new("trial.param_layer_list", "Fixture Layer List", "trial")
    }
);
fixture!(
    TABLE,
    "trial.param_table",
    "Fixture Table",
    ParamKind::Table {
        columns: COLUMNS,
        max_rows: 8,
    }
);

static PAINT: NodeSpec = NodeSpec {
    help: "Trial fixture: a paint layer rendered as a mask.",
    tags: &["paint-mask"],
    params: &[ParamSpec::new(
        "value",
        "Strokes",
        ParamKind::Paint {
            kind: FieldKind::Mask,
        },
    )],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    ..NodeSpec::new("trial.param_paint", "Fixture Paint", "trial")
};

const fn metres_kind() -> ParamKind {
    ParamKind::Float {
        min: -1000.0,
        max: 1000.0,
        soft_min: -100.0,
        soft_max: 100.0,
        default: 12.5,
        step: 0.5,
        unit: Unit::Metres,
        log: false,
    }
}

/// The spec of a kind's fixture node.
pub fn spec_of(k: Kind) -> &'static NodeSpec {
    match k {
        Kind::Float => &FLOAT,
        Kind::Int => &INT,
        Kind::Bool => &BOOL,
        Kind::Enum => &ENUM,
        Kind::Seed => &SEED,
        Kind::Vec2 => &VEC2,
        Kind::Vec3 => &VEC3,
        Kind::Angle => &ANGLE,
        Kind::Color => &COLOR,
        Kind::Gradient => &GRADIENT,
        Kind::Curve1D => &CURVE,
        Kind::Text => &TEXT,
        Kind::FilePath => &FILE,
        Kind::Transform2D => &T2,
        Kind::Transform3D => &T3,
        Kind::Region => &REGION,
        Kind::Paths => &PATHS,
        Kind::Paint => &PAINT,
        Kind::PaletteRef => &PALETTE,
        Kind::LayerList => &LAYERS,
        Kind::Table => &TABLE,
    }
}

/// Every kind.
pub const KINDS: [Kind; 21] = [
    Kind::Float,
    Kind::Int,
    Kind::Bool,
    Kind::Enum,
    Kind::Seed,
    Kind::Vec2,
    Kind::Vec3,
    Kind::Angle,
    Kind::Color,
    Kind::Gradient,
    Kind::Curve1D,
    Kind::Text,
    Kind::FilePath,
    Kind::Transform2D,
    Kind::Transform3D,
    Kind::Region,
    Kind::Paths,
    Kind::Paint,
    Kind::PaletteRef,
    Kind::LayerList,
    Kind::Table,
];

/// `y` at 0.5 of a sorted curve (linear between points; clamped at the ends).
fn curve_mid(c: &[[f32; 2]]) -> f64 {
    let x = 0.5f32;
    match c.iter().position(|p| p[0] >= x) {
        None => c.last().map_or(0.0, |p| p[1] as f64),
        Some(0) => c[0][1] as f64,
        Some(i) => {
            let (a, b) = (c[i - 1], c[i]);
            let t = if b[0] > a[0] {
                (x - a[0]) / (b[0] - a[0])
            } else {
                0.0
            };
            (a[1] + (b[1] - a[1]) * t) as f64
        }
    }
}

/// The number a fixture node makes of its `value` parameter (read with the kind's getter).
pub fn scalar(k: Kind, p: &Params) -> Result<f64, NodeError> {
    let id = "value";
    Ok(match k {
        Kind::Float => p.float(id)?,
        Kind::Int => p.int(id)? as f64,
        Kind::Bool => f64::from(u8::from(p.bool(id)?)),
        Kind::Enum => match p.choice(id)? {
            "low" => 0.0,
            "mid" => 1.0,
            "high" => 2.0,
            o => return Err(NodeError::bad_param(id, format!("unknown option `{o}`"))),
        },
        Kind::Seed => (p.seed(id)? % 1000) as f64,
        Kind::Vec2 => {
            let v = p.vec2(id)?;
            v.x + v.y
        }
        Kind::Vec3 => p.vec3(id)?.iter().sum(),
        Kind::Angle => p.angle_deg(id)?,
        Kind::Color => p.color(id)?.iter().map(|c| *c as f64).sum(),
        Kind::Gradient => {
            let g = p.gradient(id)?;
            g.stops.len() as f64 + g.stops.iter().map(|s| s.pos as f64).sum::<f64>()
        }
        Kind::Curve1D => curve_mid(p.curve(id)?),
        Kind::Text => p.text(id)?.chars().count() as f64,
        Kind::FilePath => p.file_path(id)?.chars().count() as f64,
        Kind::Transform2D => {
            let t = p.transform2d(id)?;
            t.translate[0] + t.translate[1] + t.rotate_deg + t.scale[0] + t.scale[1]
        }
        Kind::Transform3D => {
            let t = p.transform3d(id)?;
            t.translate
                .iter()
                .chain(&t.rotate_deg)
                .chain(&t.scale)
                .sum()
        }
        Kind::Region => p.region(id)?.map_or(0.0, |r| r.max.x - r.min.x),
        Kind::Paths => p
            .paths(id)?
            .paths
            .iter()
            .map(|c| c.knots.len())
            .sum::<usize>() as f64,
        Kind::Paint => f64::from(u8::from(p.paint(id)?.is_some())),
        Kind::PaletteRef => p.palette_ref(id)?.map_or(0.0, |s| 1.0 + s.len() as f64),
        Kind::LayerList | Kind::Table => p.list(id)?.len() as f64,
    })
}

/// `s + RAMP * y` on `r` (f64 per pixel, stored f32).
pub fn ramp(r: Region, s: f64) -> Field {
    let mut f = Field::new(FieldKind::Scalar, r);
    let [_, iy] = r.world_px();
    let w = r.w as usize;
    par::for_rows_mut(&mut f, |rows, vals| {
        for (j, y) in rows.enumerate() {
            let wy = ((iy + y as i64) as f64 + 0.5) * r.px;
            vals[j * w..(j + 1) * w].fill((s + RAMP * wy) as f32);
        }
    });
    f
}

/// A fixture node of one kind.
pub struct ParamFixture(pub Kind);

impl Node for ParamFixture {
    fn spec(&self) -> &'static NodeSpec {
        spec_of(self.0)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        if self.0 == Kind::Paint {
            let mask = match ctx.p().paint("value")? {
                None => Field::new(FieldKind::Mask, r),
                Some(id) => match ctx.resource(id) {
                    Some(res) => PaintLayer::from_resource(&res)?.render(r, FieldKind::Mask)?,
                    None => {
                        ctx.warn(format!("paint layer {} is missing", id.0));
                        Field::new(FieldKind::Mask, r)
                    }
                },
            };
            ctx.set("mask", mask);
            return Ok(());
        }
        let s = scalar(self.0, ctx.p())?;
        let mut f = ramp(r, s);
        if self.0 == Kind::LayerList {
            for item in ctx.fields("items").to_vec() {
                let c = item.crop(&r)?;
                for (a, b) in f.data_mut().iter_mut().zip(c.data()) {
                    *a += *b;
                }
            }
        }
        ctx.set("value", f);
        Ok(())
    }
}

static CONVERT: NodeSpec = NodeSpec {
    help: "Trial Convert node: colour luminance to height.",
    tags: &["convert"],
    inputs: &[InputSpec::new("color", "Colour", PortKind::Color)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new("trial.convert_color", "Colour to Height", "trial")
};

/// Rec.709 luminance of linear RGB.
pub fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The Convert fixture node (Color to Height).
pub struct ConvertColor;

impl Node for ConvertColor {
    fn spec(&self) -> &'static NodeSpec {
        &CONVERT
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let c = ctx
            .field("color")
            .ok_or_else(|| NodeError::MissingInput("color".into()))?
            .crop(&r)?;
        let (lo, span) = (ctx.world().height_range.0, ctx.world().height_span());
        let mut h = Field::new(FieldKind::Height, r);
        let cv = c.data();
        let ch = c.channels as usize;
        for (i, v) in h.data_mut().iter_mut().enumerate() {
            let p = &cv[i * ch..i * ch + 3];
            *v = lo + span * luminance([p[0], p[1], p[2]]);
        }
        ctx.set("height", h);
        Ok(())
    }
}

/// Registers the fixture nodes.
pub fn register(r: &mut Registry) {
    for k in KINDS {
        r.add(ParamFixture(k));
    }
    r.add(ConvertColor);
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::data::ResourceId;
    use terrane_core::paint::{PaintOp, Stroke};
    use terrane_core::params::ParamValue;

    #[test]
    fn every_kind_has_a_node_with_a_value_param_of_that_kind() {
        let mut names = std::collections::BTreeSet::new();
        for k in KINDS {
            let s = spec_of(k);
            assert!(s.validate().is_ok(), "{k:?}: {:?}", s.validate());
            let p = s.param("value").unwrap();
            let kind_name = format!("{:?}", p.kind);
            let head = kind_name.split([' ', '{']).next().unwrap().to_string();
            assert_eq!(head, format!("{k:?}"), "{}", s.type_id);
            assert!(names.insert(head));
        }
        assert_eq!(names.len(), 21);
    }

    #[test]
    fn defaults_give_the_expected_numbers() {
        let expect = [
            (Kind::Float, 12.5),
            (Kind::Int, 3.0),
            (Kind::Bool, 1.0),
            (Kind::Enum, 1.0),
            (Kind::Seed, 0.0),
            (Kind::Vec2, 3.0),
            (Kind::Vec3, 6.0),
            (Kind::Angle, 45.0),
            (Kind::Curve1D, 0.5),
            (Kind::Text, 0.0),
            (Kind::Region, 0.0),
            (Kind::Paths, 0.0),
            (Kind::Paint, 0.0),
            (Kind::PaletteRef, 0.0),
            (Kind::LayerList, 0.0),
            (Kind::Table, 0.0),
        ];
        for (k, e) in expect {
            let p = Params::defaults(spec_of(k).params);
            assert!((scalar(k, &p).unwrap() - e).abs() < 1e-6, "{k:?}");
        }
        let p = Params::defaults(TEXT.params).with("value", ParamValue::Text("héllo".into()));
        assert_eq!(scalar(Kind::Text, &p).unwrap(), 5.0);
        let wrong = Params::defaults(TEXT.params).with("value", ParamValue::Bool(true));
        assert!(scalar(Kind::Text, &wrong).is_err());
    }

    #[test]
    fn curve_mid_interpolates() {
        assert_eq!(curve_mid(&[[0.0, 0.0], [1.0, 2.0]]), 1.0);
        assert_eq!(curve_mid(&[[0.0, 3.0]]), 3.0);
        assert_eq!(curve_mid(&[[0.6, 4.0], [1.0, 2.0]]), 4.0);
        assert_eq!(curve_mid(&[]), 0.0);
    }

    #[test]
    fn ramp_and_nodes_on_mem_backend() {
        let r = Region::on_grid(10.0, 0, 3, 4, 2);
        let f = ramp(r, 1.0);
        assert!((f.get(0, 0, 0).unwrap() as f64 - (1.0 + RAMP * 35.0)).abs() < 1e-6);
        for k in KINDS {
            let mut b = MemBackend::new(spec_of(k), r);
            b.run(&ParamFixture(k))
                .unwrap_or_else(|e| panic!("{k:?}: {e}"));
        }
        let mut b = MemBackend::new(&LAYERS, r)
            .input("items", Field::filled(FieldKind::Height, r, 2.0))
            .input("items", Field::filled(FieldKind::Height, r, 3.0));
        b.run(&ParamFixture(Kind::LayerList)).unwrap();
        let v = b.output_field("value").unwrap();
        assert!((v.get(0, 0, 0).unwrap() as f64 - (5.0 + RAMP * 35.0)).abs() < 1e-5);
    }

    #[test]
    fn paint_fixture_renders_its_layer() {
        let r = Region::on_grid(10.0, 0, 0, 20, 20);
        let mut layer = PaintLayer::new();
        layer
            .push(Stroke::dab(PaintOp::Paint, [100.0, 100.0], 50.0).hardness(1.0))
            .unwrap();
        let id = ResourceId(3);
        let p = Params::defaults(PAINT.params).with("value", ParamValue::Paint(Some(id)));
        let mut b = MemBackend::new(&PAINT, r)
            .with_params(&p)
            .unwrap()
            .resource(id, layer.to_resource().unwrap());
        b.run(&ParamFixture(Kind::Paint)).unwrap();
        let m = b.output_field("mask").unwrap();
        assert_eq!(m.get(9, 9, 0), Some(1.0));
        assert_eq!(m.get(0, 0, 0), Some(0.0));
        // a missing layer is a warning and an empty mask
        let mut b = MemBackend::new(&PAINT, r).with_params(&p).unwrap();
        b.run(&ParamFixture(Kind::Paint)).unwrap();
        assert_eq!(b.warnings().len(), 1);
    }

    #[test]
    fn convert_maps_luminance_onto_the_height_range() {
        let r = Region::on_grid(1.0, 0, 0, 2, 1);
        let c = Field::from_vec(
            FieldKind::Color,
            r,
            4,
            &[1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, 1.0],
        )
        .unwrap();
        let mut b = MemBackend::new(&CONVERT, r).input("color", c);
        b.run(&ConvertColor).unwrap();
        let h = b.output_field("height").unwrap();
        assert!((h.data()[0] - 4096.0).abs() < 1e-2);
        assert_eq!(h.data()[1], 0.0);
    }
}
