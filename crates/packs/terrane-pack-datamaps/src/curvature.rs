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
//! **Scales** (HR13): with `scales = n > 1` the curvature is measured at the `n` Gaussian scales
//! `scale * 2^i` (`i = 0..n`) and combined as the mean of the scale-normalised curvatures
//! `c_i * 2^i` (curvature times the scale over the first scale, so features of every size weigh
//! alike: the curvature of a feature falls as one over its size). This is the multi-scale view of
//! surface shape of Koenderink and van Doorn 1992 ("Surface shape and curvature scales", Image
//! and Vision Computing 10(8)). The value stays in 1/m at the first scale. With `n = 1` (the
//! default) the result is the one-scale curvature, bit for bit; with `scale = 0` there is only
//! one scale to measure, so `n` is ignored.
//!
//! Halo: the blur's halo of the largest scale plus one pixel. Exact for quadratic surfaces (a
//! Gaussian adds only a constant to a quadratic, so the curvature does not change at any scale).

use crate::common::{input, map1, number, scale_param, smoothed_surface, surface_halo_px, unit01};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::gradient::{self, Curvature as Kind};
use terrane_core::params::{ParamKind, ParamSpec, Params, UiHint};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Most scales of the `scales` parameter (and of Feature Select).
pub const MAX_SCALES: i64 = 4;

/// The `scales` spec: how many doubling Gaussian scales the curvature is averaged over.
pub const fn scales_param(default: i64) -> ParamSpec {
    ParamSpec::new(
        "scales",
        "Scales",
        ParamKind::Int {
            min: 1,
            max: MAX_SCALES,
            default,
        },
    )
}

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
    scales_param(1).help("Measures the bend at this many sizes (Scale, 2 x Scale, 4 x Scale, 8 x Scale) and averages them, each weighted by its size, so large and small features show together. 1 measures at the Scale only."),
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
        match (p.float("scale"), p.int("scales")) {
            (Ok(s), Ok(n)) => surface_halo_px(largest_scale(s, n), px) as f64 * px,
            _ => px,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let p = ctx.p();
        let kind = kind_of(p.choice("kind")?)?;
        let select = Select::of(p.choice("select")?)?;
        let scale = p.float("scale")?;
        let scales = p.int("scales")?;
        let radius = p.float32("radius")?;
        let height = input(ctx, "height")?;
        let c = multi_scale_curvature(height, r, scale, scales, kind, &|| ctx.cancelled())?;
        if ctx.wants("mask") {
            let m = map1(FieldKind::Mask, Unit::None, &c, |v| select.mask(v, radius));
            ctx.set("mask", m);
        }
        ctx.set("curvature", c.with_unit(Unit::None));
        Ok(())
    }
}

/// The number of scales measured for `scale` and the `scales` parameter `n`: 1 when the scale
/// is 0 (every scale would be the unsmoothed ground), else `n` clamped to `1..=MAX_SCALES`.
pub fn effective_scales(scale_m: f64, n: i64) -> u32 {
    if scale_m > 0.0 {
        n.clamp(1, MAX_SCALES) as u32
    } else {
        1
    }
}

/// The largest Gaussian sigma in metres of `scale_m` with `n` scales: `scale_m * 2^(n - 1)`.
pub fn largest_scale(scale_m: f64, n: i64) -> f64 {
    scale_m * (1u32 << (effective_scales(scale_m, n) - 1)) as f64
}

/// The curvature of `kind` (1/m, positive in hollows) on `out` from `height`, which must cover
/// `out` grown by `surface_halo_px(largest_scale(scale_m, n))`: with one scale the curvature
/// of the ground smoothed by `scale_m`; with more, the mean over the scales `scale_m * 2^i` of
/// `curvature_i * 2^i` (see the module doc). `cancelled` is asked between the scales.
pub fn multi_scale_curvature(
    height: &Field,
    out: Region,
    scale_m: f64,
    n: i64,
    kind: Kind,
    cancelled: &dyn Fn() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    let scales = effective_scales(scale_m, n);
    let surf = smoothed_surface(height, out, scale_m)?;
    cancelled()?;
    let first = gradient::curvature(&surf, out, kind)?;
    if scales == 1 {
        return Ok(first);
    }
    let mut sum = first;
    for i in 1..scales {
        cancelled()?;
        let weight = (1u32 << i) as f32;
        let surf = smoothed_surface(height, out, scale_m * weight as f64)?;
        let c = gradient::curvature(&surf, out, kind)?;
        for (s, v) in sum.data_mut().iter_mut().zip(c.data()) {
            *s += v * weight;
        }
    }
    let inv = 1.0 / scales as f32;
    for s in sum.data_mut() {
        *s *= inv;
    }
    Ok(sum)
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
    fn several_scales_average_the_normalised_curvature() {
        // A bowl has the curvature 4a at every scale: with n scales the mean of 4a * 2^i.
        let a = 0.0004;
        let r = Region::on_grid(5.0, -6, -6, 12, 12);
        for (n, factor) in [(1, 1.0), (2, 1.5), (3, 7.0 / 3.0), (4, 15.0 / 4.0)] {
            let p = params("general", 10.0).with("scales", ParamValue::Int(n));
            let halo = surface_halo_px(largest_scale(10.0, n), 5.0);
            assert_eq!(
                Curvature.halo_m(&Params::normalize(PARAMS, &p).unwrap(), 5.0, "height"),
                halo as f64 * 5.0
            );
            let h = paraboloid(r.expand_px(halo), a, a, [0.0, 0.0]);
            let (_, cv) = run(&p, h, r);
            let want = 4.0 * a * factor;
            for v in cv.data() {
                assert!(
                    ((*v as f64) - want).abs() / want < 2e-3,
                    "{n}: {v} vs {want}"
                );
            }
        }
    }

    #[test]
    fn one_scale_is_the_old_curvature_and_scale_zero_has_one_scale() {
        assert_eq!(effective_scales(0.0, 4), 1);
        assert_eq!(effective_scales(10.0, 9), 4);
        assert_eq!(largest_scale(10.0, 3), 40.0);
        assert_eq!(largest_scale(0.0, 3), 0.0);
        let r = Region::on_grid(4.0, 0, 0, 16, 16);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(40), |x, y, _| {
            ((x * 7 + y * 13) % 11) as f32
        });
        let ok = || Ok(());
        let old =
            gradient::curvature(&smoothed_surface(&h, r, 30.0).unwrap(), r, Kind::Plan).unwrap();
        let one = multi_scale_curvature(&h, r, 30.0, 1, Kind::Plan, &ok).unwrap();
        assert!(old.bits_eq(&one));
        let flat = multi_scale_curvature(&h, r, 0.0, 4, Kind::Plan, &ok).unwrap();
        let unsmoothed =
            gradient::curvature(&smoothed_surface(&h, r, 0.0).unwrap(), r, Kind::Plan).unwrap();
        assert!(flat.bits_eq(&unsmoothed));
        let stop = || Err(NodeError::Cancelled);
        assert!(multi_scale_curvature(&h, r, 30.0, 2, Kind::Plan, &stop).is_err());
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
