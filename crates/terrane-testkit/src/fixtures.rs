//! Fixture terrains and the fixture source nodes the harness wires into a node's inputs
//! (plan 2.3, 9).
//!
//! Owner: E7.
//!
//! Every fixture is a function of world position in metres (pixel centres), so it is the same
//! under any tiling and band-limited on the test grids (shortest wavelength 900 m, test pixels
//! 8-64 m), which keeps rule 4 meaningful for the node under test. All maths is libm through
//! `terrane_core::ops::fmath`, so values are the same on every machine.
//!
//! Source nodes (pack id `testkit`, all Pointwise except the Vector path source):
//! `testkit.height`, `testkit.mask`, `testkit.scalar`, `testkit.vector2`, `testkit.color`,
//! `testkit.paths`, `testkit.points`, `testkit.masks`. Params: `variant` (Int, see [`Terrain`]
//! and [`MaskShape`]) and `salt` (Int, varies phases so variadic slots differ).

use std::f64::consts::TAU;
use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::{Data, PortKind};
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::maskset::MaskSet;
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::ops::hash::{hash_unit, to_unit};
use terrane_core::params::{ParamKind, ParamSpec};
use terrane_core::paths::{Knot, PathCurve, PathSet};
use terrane_core::points::{Point, PointSet};
use terrane_core::region::Region;
use terrane_core::registry::Registry;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

pub const HEIGHT: &str = "testkit.height";
pub const MASK: &str = "testkit.mask";
pub const SCALAR: &str = "testkit.scalar";
pub const VECTOR2: &str = "testkit.vector2";
pub const COLOR: &str = "testkit.color";
pub const PATHS: &str = "testkit.paths";
pub const POINTS: &str = "testkit.points";
pub const MASKS: &str = "testkit.masks";

/// Height fixtures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terrain {
    /// Four octaves of rotated sines around 1,000 m (range about 0..2,200 m).
    Rolling,
    /// A plain at 300 m with one smooth hill of 800 m and compact support (radius 30 % of the
    /// world) at the world centre: a change made by a node lies inside the world (rule 8).
    CompactHill,
    /// Ridged sines (sharp crests) around 800 m.
    Ridges,
    /// A tilted plane: `100 + 0.05 x + 0.02 y` metres.
    Plane,
}

impl Terrain {
    /// The variant of the `variant` param (0 Rolling, 1 CompactHill, 2 Ridges, 3 Plane; others
    /// Rolling).
    pub fn from_variant(v: i64) -> Terrain {
        match v {
            1 => Terrain::CompactHill,
            2 => Terrain::Ridges,
            3 => Terrain::Plane,
            _ => Terrain::Rolling,
        }
    }

    pub fn variant(self) -> i64 {
        match self {
            Terrain::Rolling => 0,
            Terrain::CompactHill => 1,
            Terrain::Ridges => 2,
            Terrain::Plane => 3,
        }
    }
}

/// Mask fixtures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaskShape {
    /// A smooth 0..1 pattern of two sines.
    Pattern,
    /// A painted disc: 1 inside 20 % of the world size around the centre, smooth edge 5 %, 0
    /// outside 25 %.
    Disc,
}

impl MaskShape {
    /// 0 Pattern, 1 Disc; others Pattern.
    pub fn from_variant(v: i64) -> MaskShape {
        if v == 1 {
            MaskShape::Disc
        } else {
            MaskShape::Pattern
        }
    }

    pub fn variant(self) -> i64 {
        match self {
            MaskShape::Pattern => 0,
            MaskShape::Disc => 1,
        }
    }
}

const OCTAVES: [(f64, f64); 4] = [
    (6000.0, 600.0),
    (3100.0, 300.0),
    (1700.0, 150.0),
    (900.0, 70.0),
];

fn phase(salt: u32, i: u32) -> (f64, f64) {
    let a = hash_unit(0x7e57, salt, i as i64, 0, 0) as f64;
    let b = hash_unit(0x7e57, salt, i as i64, 1, 0) as f64;
    (a * TAU, b * TAU)
}

/// Height of a fixture terrain at world position `(x, y)` metres.
pub fn height_at(t: Terrain, salt: u32, world: &WorldInfo, x: f64, y: f64) -> f32 {
    match t {
        Terrain::Rolling | Terrain::Ridges => {
            let mut h = if t == Terrain::Rolling { 1000.0 } else { 800.0 };
            for (i, (wl, amp)) in OCTAVES.iter().enumerate() {
                let (ph, ang) = phase(salt, i as u32);
                let (s, c) = fmath::sin_cos64(ang);
                let u = (x * c + y * s) / wl * TAU + ph;
                let v = fmath::sin64(u);
                h += if t == Terrain::Rolling {
                    amp * v
                } else {
                    amp * (1.0 - 2.0 * v.abs())
                };
            }
            h as f32
        }
        Terrain::CompactHill => {
            let c = world.rect.center();
            let rad = 0.3 * world.rect.size().x;
            let d2 = ((x - c.x) * (x - c.x) + (y - c.y) * (y - c.y)) / (rad * rad);
            let q = (1.0 - d2).max(0.0);
            (300.0 + 800.0 * q * q * q) as f32
        }
        Terrain::Plane => (100.0 + 0.05 * x + 0.02 * y) as f32,
    }
}

/// A fixture terrain on a region (pixel centres).
pub fn terrain(t: Terrain, salt: u32, world: &WorldInfo, r: Region) -> Field {
    Field::from_fn(FieldKind::Height, r, |px, py, _| {
        let p = r.pixel_center(px as i64, py as i64);
        height_at(t, salt, world, p.x, p.y)
    })
}

/// Mask value of a fixture mask at `(x, y)` metres (0..1).
pub fn mask_at(m: MaskShape, salt: u32, world: &WorldInfo, x: f64, y: f64) -> f32 {
    match m {
        MaskShape::Pattern => {
            let (p0, p1) = phase(salt, 7);
            let a = fmath::sin64(x / 2300.0 * TAU + p0);
            let b = fmath::sin64(y / 1900.0 * TAU + p1);
            (0.5 + 0.25 * (a + b)) as f32
        }
        MaskShape::Disc => {
            let c = world.rect.center();
            let size = world.rect.size().x;
            let d = ((x - c.x) * (x - c.x) + (y - c.y) * (y - c.y)).sqrt() / size;
            1.0 - fmath::smoothstep(0.20, 0.25, d as f32)
        }
    }
}

/// A fixture mask on a region.
pub fn mask(m: MaskShape, salt: u32, world: &WorldInfo, r: Region) -> Field {
    Field::from_fn(FieldKind::Mask, r, |px, py, _| {
        let p = r.pixel_center(px as i64, py as i64);
        mask_at(m, salt, world, p.x, p.y)
    })
}

/// A field of any kind: Height = Rolling, Mask = Pattern, Scalar = Pattern x 50 - 10, Vector2 =
/// a smooth unit-length direction, Color = a smooth opaque colour in 0..1.
pub fn field_of(kind: FieldKind, salt: u32, world: &WorldInfo, r: Region) -> Field {
    match kind {
        FieldKind::Height => terrain(Terrain::Rolling, salt, world, r),
        FieldKind::Mask => mask(MaskShape::Pattern, salt, world, r),
        _ => Field::from_fn(kind, r, |px, py, c| {
            let p = r.pixel_center(px as i64, py as i64);
            let ch_salt = if kind == FieldKind::Vector2 {
                0
            } else {
                c as u32
            };
            let m = mask_at(
                MaskShape::Pattern,
                salt.wrapping_add(ch_salt),
                world,
                p.x,
                p.y,
            );
            match kind {
                FieldKind::Scalar => m * 50.0 - 10.0,
                FieldKind::Vector2 => {
                    let a = m as f64 * TAU;
                    if c == 0 {
                        fmath::cos64(a) as f32
                    } else {
                        fmath::sin64(a) as f32
                    }
                }
                _ => {
                    if c == 3 {
                        1.0
                    } else {
                        m
                    }
                }
            }
        }),
    }
}

/// Fixture paths: an open three-knot curve and a closed square, inside the world.
pub fn paths(world: &WorldInfo, salt: u32) -> PathSet {
    let s = world.rect.size().x;
    let o = world.rect.min;
    let j = to_unit(salt.wrapping_mul(0x9e37_79b9)) as f64 * 0.05 * s;
    let k = |fx: f64, fy: f64| Knot::at(o + glam::DVec2::new(fx * s + j, fy * s));
    PathSet {
        paths: vec![
            PathCurve {
                knots: vec![k(0.1, 0.2), k(0.5, 0.6), k(0.8, 0.3)],
                closed: false,
                ..PathCurve::default()
            },
            PathCurve {
                knots: vec![k(0.3, 0.3), k(0.4, 0.3), k(0.4, 0.4), k(0.3, 0.4)],
                closed: true,
                ..PathCurve::default()
            },
        ],
    }
}

/// Fixture points: 64 points on a jittered 8 x 8 lattice over the world (independent of any
/// request region).
pub fn points(world: &WorldInfo, salt: u32) -> PointSet {
    let s = world.rect.size();
    let o = world.rect.min;
    let mut p = PointSet::default();
    for j in 0..8i64 {
        for i in 0..8i64 {
            let jx = hash_unit(0x7e57, salt, i, j, 1) as f64;
            let jy = hash_unit(0x7e57, salt, i, j, 2) as f64;
            let mut q = Point::at([
                o.x + (i as f64 + jx) / 8.0 * s.x,
                o.y + (j as f64 + jy) / 8.0 * s.y,
            ]);
            q.class = ((i + j) % 3) as u16;
            q.yaw = (jx * 360.0) as f32;
            p.push(q);
        }
    }
    p
}

/// Fixture mask set: `flow` (Pattern) and `user.fixture` (Disc) on a region.
pub fn masks(world: &WorldInfo, salt: u32, r: Region) -> Result<MaskSet, NodeError> {
    let mut m = MaskSet::default();
    m.insert("flow", Arc::new(mask(MaskShape::Pattern, salt, world, r)))?;
    m.insert(
        "user.fixture",
        Arc::new(mask(MaskShape::Disc, salt, world, r)),
    )?;
    Ok(m)
}

// ---- source nodes ---------------------------------------------------------------------------

const P_SRC: &[ParamSpec] = &[
    ParamSpec::new(
        "variant",
        "Variant",
        ParamKind::Int {
            min: 0,
            max: 15,
            default: 0,
        },
    ),
    ParamSpec::new(
        "salt",
        "Salt",
        ParamKind::Int {
            min: 0,
            max: 1 << 20,
            default: 0,
        },
    ),
];

macro_rules! source_spec {
    ($name:ident, $id:expr, $label:expr, $kind:expr, $loc:expr) => {
        static $name: NodeSpec = NodeSpec {
            params: P_SRC,
            outputs: &[OutputSpec::new("out", $label, $kind)],
            locality: $loc,
            ..NodeSpec::new($id, $label, "testkit")
        };
    };
}

source_spec!(
    S_HEIGHT,
    HEIGHT,
    "Height",
    PortKind::Height,
    Locality::Pointwise
);
source_spec!(S_MASK, MASK, "Mask", PortKind::Mask, Locality::Pointwise);
source_spec!(
    S_SCALAR,
    SCALAR,
    "Scalar",
    PortKind::Scalar,
    Locality::Pointwise
);
source_spec!(
    S_VECTOR2,
    VECTOR2,
    "Vector2",
    PortKind::Vector2,
    Locality::Pointwise
);
source_spec!(
    S_COLOR,
    COLOR,
    "Color",
    PortKind::Color,
    Locality::Pointwise
);
source_spec!(S_PATHS, PATHS, "Paths", PortKind::Path, Locality::Vector);
source_spec!(
    S_POINTS,
    POINTS,
    "Points",
    PortKind::Points,
    Locality::Pointwise
);
source_spec!(
    S_MASKS,
    MASKS,
    "Masks",
    PortKind::Masks,
    Locality::Pointwise
);

/// Rows per cancel check of a source node.
pub const STRIP_ROWS: u32 = 32;

/// One fixture source node per port kind.
pub struct Source {
    kind: PortKind,
}

impl Source {
    pub fn new(kind: PortKind) -> Self {
        Source { kind }
    }
}

/// The `type_id` of the fixture source for a port kind.
pub fn source_type(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Height => HEIGHT,
        PortKind::Mask => MASK,
        PortKind::Scalar => SCALAR,
        PortKind::Vector2 => VECTOR2,
        PortKind::Color => COLOR,
        PortKind::Path => PATHS,
        PortKind::Points => POINTS,
        PortKind::Masks => MASKS,
    }
}

impl Node for Source {
    fn spec(&self) -> &'static NodeSpec {
        match self.kind {
            PortKind::Height => &S_HEIGHT,
            PortKind::Mask => &S_MASK,
            PortKind::Scalar => &S_SCALAR,
            PortKind::Vector2 => &S_VECTOR2,
            PortKind::Color => &S_COLOR,
            PortKind::Path => &S_PATHS,
            PortKind::Points => &S_POINTS,
            PortKind::Masks => &S_MASKS,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let variant = ctx.p().int("variant")?;
        let salt = ctx.p().int("salt")?.clamp(0, u32::MAX as i64) as u32;
        let r = ctx.region();
        let w = ctx.world().clone();
        // Fields are made in strips of STRIP_ROWS rows with a cancel check between strips.
        let strips = |kind: FieldKind, make: &dyn Fn(Region) -> Field| -> Result<Data, NodeError> {
            let mut out = Field::new(kind, r);
            let [x0, y0] = r.world_px();
            let mut y = 0;
            while y < r.h {
                ctx.cancelled()?;
                let h = STRIP_ROWS.min(r.h - y);
                out.paste(&make(Region::on_grid(r.px, x0, y0 + y as i64, r.w, h)))?;
                y += h;
            }
            Ok(out.into())
        };
        let d: Data = match self.kind {
            PortKind::Height => strips(FieldKind::Height, &|q| {
                terrain(Terrain::from_variant(variant), salt, &w, q)
            })?,
            PortKind::Mask => strips(FieldKind::Mask, &|q| {
                mask(MaskShape::from_variant(variant), salt, &w, q)
            })?,
            PortKind::Scalar => strips(FieldKind::Scalar, &|q| {
                field_of(FieldKind::Scalar, salt, &w, q)
            })?,
            PortKind::Vector2 => strips(FieldKind::Vector2, &|q| {
                field_of(FieldKind::Vector2, salt, &w, q)
            })?,
            PortKind::Color => strips(FieldKind::Color, &|q| {
                field_of(FieldKind::Color, salt, &w, q)
            })?,
            PortKind::Path => Data::Paths(Arc::new(paths(&w, salt))),
            PortKind::Points => Data::Points(Arc::new(points(&w, salt))),
            PortKind::Masks => Data::Masks(Arc::new(masks(&w, salt, r)?)),
        };
        ctx.set("out", d);
        Ok(())
    }
}

/// All port kinds, in a fixed order.
pub const PORT_KINDS: [PortKind; 8] = [
    PortKind::Height,
    PortKind::Mask,
    PortKind::Scalar,
    PortKind::Vector2,
    PortKind::Color,
    PortKind::Path,
    PortKind::Points,
    PortKind::Masks,
];

/// Register the fixture source nodes (one per port kind).
pub fn register(r: &mut Registry) {
    for k in PORT_KINDS {
        r.add(Source::new(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;

    #[test]
    fn terrains_are_functions_of_world_position() {
        let w = WorldInfo::default();
        let whole = Region::on_grid(32.0, 3, 5, 40, 30);
        let part = Region::on_grid(32.0, 13, 9, 7, 11);
        for t in [
            Terrain::Rolling,
            Terrain::CompactHill,
            Terrain::Ridges,
            Terrain::Plane,
        ] {
            let a = terrain(t, 3, &w, whole);
            let b = terrain(t, 3, &w, part);
            assert!(a.crop(&part).unwrap().bits_eq(&b), "{t:?}");
            assert_eq!(Terrain::from_variant(t.variant()), t);
            assert!(a.all_finite());
        }
        assert_eq!(Terrain::from_variant(99), Terrain::Rolling);
        // salt changes the rolling terrain
        assert!(!terrain(Terrain::Rolling, 0, &w, part).bits_eq(&terrain(
            Terrain::Rolling,
            1,
            &w,
            part
        )));
    }

    #[test]
    fn analytic_values() {
        let w = WorldInfo::default();
        let c = w.rect.center();
        assert_eq!(height_at(Terrain::CompactHill, 0, &w, c.x, c.y), 1100.0);
        assert_eq!(height_at(Terrain::CompactHill, 0, &w, 0.0, 0.0), 300.0);
        assert_eq!(height_at(Terrain::Plane, 0, &w, 100.0, 50.0), 106.0);
        // rolling stays inside its amplitude bound
        let r = terrain(Terrain::Rolling, 0, &w, w.grid_region(128));
        let (lo, hi) = r.min_max(0).unwrap();
        assert!(lo >= 1000.0 - 1120.0 && hi <= 1000.0 + 1120.0, "{lo} {hi}");
        assert!(hi - lo > 500.0);
        assert_eq!(mask_at(MaskShape::Disc, 0, &w, c.x, c.y), 1.0);
        assert_eq!(mask_at(MaskShape::Disc, 0, &w, 0.0, 0.0), 0.0);
        assert_eq!(
            MaskShape::from_variant(MaskShape::Disc.variant()),
            MaskShape::Disc
        );
        let m = mask(MaskShape::Pattern, 2, &w, w.grid_region(64));
        let (lo, hi) = m.min_max(0).unwrap();
        assert!(lo >= 0.0 && hi <= 1.0);
    }

    #[test]
    fn field_kinds_and_vector_sets() {
        let w = WorldInfo::default();
        let r = Region::on_grid(64.0, 0, 0, 8, 8);
        for k in [
            FieldKind::Height,
            FieldKind::Mask,
            FieldKind::Scalar,
            FieldKind::Vector2,
            FieldKind::Color,
        ] {
            let f = field_of(k, 1, &w, r);
            assert_eq!((f.kind, f.channels), (k, k.channels()));
            assert!(f.all_finite());
        }
        let v = field_of(FieldKind::Vector2, 1, &w, r);
        for p in v.data().chunks(2) {
            assert!(((p[0] * p[0] + p[1] * p[1]) - 1.0).abs() < 1e-5);
        }
        let c = field_of(FieldKind::Color, 1, &w, r);
        assert!(c.data().chunks(4).all(|p| p[3] == 1.0));
        let p = paths(&w, 0);
        assert_eq!(p.len(), 2);
        assert!(p.paths[1].closed);
        let pts = points(&w, 4);
        assert_eq!(pts.len(), 64);
        assert!(pts.is_consistent());
        assert!(
            pts.pos
                .iter()
                .all(|q| w.rect.contains(glam::DVec2::new(q[0], q[1])))
        );
        let m = masks(&w, 0, r).unwrap();
        assert_eq!(m.keys().collect::<Vec<_>>(), vec!["flow", "user.fixture"]);
    }

    #[test]
    fn sources_register_and_run() {
        let mut reg = Registry::new();
        register(&mut reg);
        assert!(reg.problems().is_empty(), "{:?}", reg.problems());
        assert_eq!(reg.len(), 8);
        let r = Region::on_grid(64.0, 2, 3, 6, 5);
        for k in PORT_KINDS {
            let node = Source::new(k);
            assert_eq!(source_type(k), node.spec().type_id);
            let mut b = MemBackend::new(node.spec(), r);
            b.run(&node).unwrap();
            assert_eq!(b.output("out").unwrap().kind(), k);
        }
        let mut b = MemBackend::new(&S_HEIGHT, r)
            .with_params(
                &terrane_core::params::Params::new()
                    .with("variant", terrane_core::params::ParamValue::Int(3)),
            )
            .unwrap();
        b.run(&Source::new(PortKind::Height)).unwrap();
        let f = b.output_field("out").unwrap();
        assert!(f.bits_eq(&terrain(Terrain::Plane, 0, &WorldInfo::default(), r)));
    }
}
