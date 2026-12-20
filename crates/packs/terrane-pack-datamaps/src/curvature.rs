//! `datamaps.curvature`: how the ground bends (hollows and crests).
//!
//! The height is smoothed by a Gaussian of `scale` metres (none at 0), then the
//! Zevenbergen-Thorne curvature (`ops::gradient::curvature`, 1/m, **positive where the ground is
//! concave**: valleys and hollows) of the chosen kind is taken. With `k = curvature * radius`
//! (`radius` = the bend radius in metres that gives a full mask):
//!
//! - Both: `mask = 0.5 + 0.5 * clamp(k, -1, 1)` (0 crests, 0.5 straight, 1 hollows);
//! - Convex: `mask = clamp(-k, 0, 1)` (crests and ridges);
//! - Concave: `mask = clamp(k, 0, 1)` (hollows and valleys).
//!
//! Halo: the blur's halo plus one pixel. Exact for quadratic surfaces (a Gaussian adds only a
//! constant to a quadratic, so the curvature does not change).

use crate::common::{input, map1, number, scale_param, smoothed_surface, surface_halo_px, unit01};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::gradient::{self, Curvature as Kind};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

const KINDS: &[(&str, &str)] = &[
    ("general", "General"),
    ("profile", "Profile"),
    ("plan", "Plan"),
];
const SELECT: &[(&str, &str)] = &[
    ("both", "Both"),
    ("convex", "Convex"),
    ("concave", "Concave"),
];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "kind",
        "Kind",
        ParamKind::Enum {
            options: KINDS,
            default: "general",
        },
    )
    .ui(UiHint::Segmented)
    .help("General measures the bend in every direction. Profile measures it down the slope (where water speeds up or slows down). Plan measures it across the slope (where water spreads or gathers)."),
    scale_param(50.0),
    ParamSpec::new(
        "select",
        "Show",
        ParamKind::Enum {
            options: SELECT,
            default: "both",
        },
    )
    .ui(UiHint::Segmented)
    .help("Both shows crests dark and hollows bright around a middle grey. Convex shows only crests and ridges. Concave shows only hollows and valleys."),
    number(
        "radius",
        "Bend Radius",
        (1.0, 1.0e6),
        (20.0, 2000.0),
        150.0,
        Unit::Metres,
    )
    .help("A bend this tight (radius in metres) gives a full mask. Larger values show gentler bends."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shows how the ground bends. Hollows and valleys are concave, crests and ridges are convex. The Curvature output gives the value in 1/m, positive in hollows.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("curvature", "Curvature", PortKind::Scalar),
    ],
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 25.0,
        mem_layers: 2,
    },
    ..NodeSpec::new("datamaps.curvature", "Curvature", "datamaps")
};

/// The curvature kind of a `kind` option id.
pub fn kind_of(id: &str) -> Result<Kind, NodeError> {
    match id {
        "general" => Ok(Kind::General),
        "profile" => Ok(Kind::Profile),
        "plan" => Ok(Kind::Plan),
        o => Err(NodeError::bad_param("kind", format!("unknown `{o}`"))),
    }
}

/// Which part of the curvature the mask shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    Both,
    Convex,
    Concave,
}

impl Select {
    pub fn of(id: &str) -> Result<Self, NodeError> {
        match id {
            "both" => Ok(Select::Both),
            "convex" => Ok(Select::Convex),
            "concave" => Ok(Select::Concave),
            o => Err(NodeError::bad_param("select", format!("unknown `{o}`"))),
        }
    }

    /// The mask of curvature `c` (1/m) with full-mask bend radius `radius` (m).
    #[inline]
    pub fn mask(self, c: f32, radius: f32) -> f32 {
        if c.is_nan() {
            return if self == Select::Both { 0.5 } else { 0.0 };
        }
        let k = c * radius;
        match self {
            Select::Both => 0.5 + 0.5 * k.clamp(-1.0, 1.0),
            Select::Convex => unit01(-k),
            Select::Concave => unit01(k),
        }
    }
}

/// The Curvature node.
pub struct Curvature;

impl Node for Curvature {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        p.float("scale")
            .map(|s| surface_halo_px(s, px) as f64 * px)
            .unwrap_or(px)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let p = ctx.p();
        let kind = kind_of(p.choice("kind")?)?;
        let select = Select::of(p.choice("select")?)?;
        let scale = p.float("scale")?;
        let radius = p.float32("radius")?;
        let surf = smoothed_surface(input(ctx, "height")?, r, scale)?;
        ctx.cancelled()?;
        let c = gradient::curvature(&surf, r, kind)?;
        if ctx.wants("mask") {
            let m = map1(FieldKind::Mask, Unit::None, &c, |v| select.mask(v, radius));
            ctx.set("mask", m);
        }
        ctx.set("curvature", c.with_unit(Unit::None));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::Field;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    /// Elliptic paraboloid `z = a dx^2 + b dy^2` around `c`.
    fn paraboloid(r: Region, a: f64, b: f64, c: [f64; 2]) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            let (dx, dy) = (p.x - c[0], p.y - c[1]);
            (a * dx * dx + b * dy * dy) as f32
        })
    }

    fn run(p: &Params, h: Field, r: Region) -> (Field, Field) {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h);
        b.run(&Curvature).unwrap();
        (
            b.output_field("mask").unwrap().as_ref().clone(),
            b.output_field("curvature").unwrap().as_ref().clone(),
        )
    }

    fn params(kind: &str, scale: f64) -> Params {
        Params::new()
            .with("kind", ParamValue::Enum(kind.into()))
            .with("scale", ParamValue::Float(scale))
    }

    #[test]
    fn analytic_curvature_of_a_paraboloid() {
        // z = a r^2 (a bowl): general 4a, profile 2a, plan 2a everywhere (concave, positive).
        let a = 0.0004;
        let c = [37.0, 11.0];
        let r = Region::on_grid(5.0, -12, -9, 40, 30);
        for (kind, want) in [
            ("general", 4.0 * a),
            ("profile", 2.0 * a),
            ("plan", 2.0 * a),
        ] {
            for scale in [0.0, 15.0] {
                let halo = surface_halo_px(scale, 5.0);
                let h = paraboloid(r.expand_px(halo), a, a, c);
                let (_, cv) = run(&params(kind, scale), h, r);
                for (i, v) in cv.data().iter().enumerate() {
                    // Skip the pixel at the apex, where profile and plan are undefined (flat).
                    let (x, y) = (i as u32 % r.w, i as u32 / r.w);
                    let p = r.pixel_center(x as i64, y as i64);
                    if kind != "general" && (p.x - c[0]).abs() < 6.0 && (p.y - c[1]).abs() < 6.0 {
                        continue;
                    }
                    let rel = ((*v as f64) - want).abs() / want;
                    assert!(rel < 2e-3, "{kind} scale {scale}: {v} vs {want}");
                }
            }
        }
    }

    #[test]
    fn saddle_profile_and_plan_differ() {
        // z = a x^2 - a y^2: general 0; along the x axis (gradient along x) profile 2a, plan -2a.
        let a = 0.001;
        let r = Region::on_grid(2.0, 10, -1, 8, 3);
        // Centred on y = 1 m, the centre of the middle row, so the gradient there is along x.
        let h = paraboloid(r.expand_px(1), a, -a, [0.0, 1.0]);
        let (_, g) = run(&params("general", 0.0), h.clone(), r);
        let (_, pr) = run(&params("profile", 0.0), h.clone(), r);
        let (_, pl) = run(&params("plan", 0.0), h, r);
        let y = 1;
        for x in 0..r.w {
            assert!(g.get(x, y, 0).unwrap().abs() < 1e-6);
            assert!((pr.get(x, y, 0).unwrap() as f64 - 2.0 * a).abs() < 1e-5);
            assert!((pl.get(x, y, 0).unwrap() as f64 + 2.0 * a).abs() < 1e-5);
        }
    }

    #[test]
    fn masks_of_select() {
        assert_eq!(Select::Both.mask(0.0, 100.0), 0.5);
        assert_eq!(Select::Both.mask(0.02, 100.0), 1.0);
        assert_eq!(Select::Both.mask(-0.002, 100.0), 0.4);
        assert_eq!(Select::Convex.mask(-0.005, 100.0), 0.5);
        assert_eq!(Select::Convex.mask(0.005, 100.0), 0.0);
        assert_eq!(Select::Concave.mask(0.005, 100.0), 0.5);
        assert_eq!(Select::Concave.mask(f32::NAN, 1.0), 0.0);
        assert_eq!(Select::Both.mask(f32::NAN, 1.0), 0.5);
        assert!(Select::of("x").is_err());
        assert!(kind_of("x").is_err());
        // A bowl is concave: the default mask is above 0.5.
        let r = Region::on_grid(5.0, 0, 0, 6, 6);
        let h = paraboloid(
            r.expand_px(surface_halo_px(50.0, 5.0)),
            1e-4,
            1e-4,
            [0.0, 0.0],
        );
        let (m, _) = run(&Params::new(), h, r);
        // General curvature 4e-4 1/m times the default bend radius 150 m: 0.5 + 0.5 * 0.06.
        assert!(
            m.data().iter().all(|v| (v - 0.53).abs() < 1e-3),
            "{:?}",
            &m.data()[..3]
        );
    }
}
