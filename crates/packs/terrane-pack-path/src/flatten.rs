//! `path.flatten_area`: an area inside closed curves brought to one level. Pointwise.
//!
//! The level `L` comes from `level_from`:
//! - Absolute: `level`.
//! - Boundary mean: the mean of the whole-world coarse input (`ctx.coarse("height")`) sampled
//!   bilinearly along the closed curves, one sample per coarse pixel of arc length, summed in
//!   curve order in f64. Every tile sees the same coarse field, so every tile gets the same `L`.
//! - Per knot: the knot elevations (knots without one are filled along the curve), spread over
//!   the area by inverse distance squared weights (Shepard), so `L` varies smoothly.
//!
//! `offset` is added to `L`. Inside (even-odd rule over the closed curves) the height is `L`.
//! Outside, at distance `d` from the edge, the bank limits the slope:
//! `b = clamp(h, L - k d, L + k d)` with `k = tan(bank)` (a bank of 90 degrees keeps `h`); then
//! the feather softens the foot of the bank: `lerp(L, b, smoothstep(0, feather, d))`; and over the
//! last quarter of `reach` the result fades back to the input height, so the change ends at
//! `reach`. `mask` is 1 inside and falls to 0 over the feather (at least one pixel).

use crate::common::{
    CurveIndex, Dense, FLATTEN_TOL_M, Query, densify_all, input_on, num, render_query,
};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

/// Banks steeper than this (degrees) keep the input height.
pub const VERTICAL_BANK_DEG: f64 = 89.9;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "level_from",
        "Level from",
        ParamKind::Enum {
            options: &[
                ("absolute", "Absolute"),
                ("boundary_mean", "Boundary mean"),
                ("per_knot", "Per knot"),
            ],
            default: "boundary_mean",
        },
    )
    .group("Level")
    .help(
        "Absolute uses the Level value. Boundary mean uses the mean height along the edge. Per \
         knot blends the knot elevations across the area.",
    ),
    num(
        "level",
        "Level",
        (-10_000.0, 10_000.0),
        (0.0, 2000.0),
        500.0,
        Unit::Metres,
    )
    .group("Level")
    .help("The level in metres. Per knot also uses it when no knot has an elevation.")
    .visible_when(Cond::IsNot {
        param: "level_from",
        value: CondValue::Enum("boundary_mean"),
    })
    .mutation(0.2),
    num(
        "offset",
        "Offset",
        (-5000.0, 5000.0),
        (-100.0, 100.0),
        0.0,
        Unit::Metres,
    )
    .group("Level")
    .help("Raises (positive) or lowers (negative) the level, in metres.")
    .mutation(0.2),
    num(
        "feather",
        "Feather",
        (0.0, 20_000.0),
        (0.0, 300.0),
        60.0,
        Unit::Metres,
    )
    .group("Edge")
    .help("Width of the soft foot of the bank outside the edge, in metres.")
    .mutation(0.3),
    num(
        "bank",
        "Bank slope",
        (1.0, 90.0),
        (10.0, 60.0),
        35.0,
        Unit::Degrees,
    )
    .group("Edge")
    .help("Steepest slope of the bank around the area, in degrees. 90 leaves the terrain as it is.")
    .mutation(0.2),
    num(
        "reach",
        "Reach",
        (1.0, 20_000.0),
        (100.0, 2000.0),
        600.0,
        Unit::Metres,
    )
    .group("Edge")
    .help("How far the bank may reach outside the edge, in metres. Larger values are slower.")
    .mutation(0.2),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Flattens the area inside closed curves to one level, with a bank around it. Use it \
           for terraces, lakes, building pads or fields.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("area", "Area", PortKind::Path),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("height", "height")),
    context_inputs: &["height"],
    cost: NodeCost {
        ns_per_px: 40.0,
        mem_layers: 2,
    },
    ..NodeSpec::new("path.flatten_area", "Flatten Area", "path")
};

/// Where the level comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LevelFrom {
    Absolute,
    BoundaryMean,
    PerKnot,
}

/// Flatten Area settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlattenSettings {
    pub level_from: LevelFrom,
    pub level: f64,
    pub offset: f64,
    pub feather: f64,
    pub bank_deg: f64,
    pub reach: f64,
}

impl FlattenSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            level_from: match p.choice("level_from")? {
                "absolute" => LevelFrom::Absolute,
                "per_knot" => LevelFrom::PerKnot,
                _ => LevelFrom::BoundaryMean,
            },
            level: p.float("level")?,
            offset: p.float("offset")?,
            feather: p.float("feather")?.max(0.0),
            bank_deg: p.float("bank")?.clamp(1.0, 90.0),
            reach: p.float("reach")?.max(1.0),
        })
    }
}

/// How the level is found at a point.
#[derive(Clone, Debug, PartialEq)]
pub enum Level {
    Fixed(f64),
    /// Knot positions and elevations (Shepard weights).
    Knots(Vec<(DVec2, f64)>),
}

impl Level {
    /// The level at `p`.
    pub fn at(&self, p: DVec2) -> f64 {
        match self {
            Level::Fixed(l) => *l,
            Level::Knots(k) => {
                let (mut sw, mut sv) = (0.0, 0.0);
                for &(q, e) in k {
                    let d2 = p.distance_squared(q);
                    if d2 < 1e-12 {
                        return e;
                    }
                    let w = 1.0 / d2;
                    sw += w;
                    sv += w * e;
                }
                sv / sw
            }
        }
    }
}

/// Mean of `coarse` along the closed curves, one sample per coarse pixel of arc length.
pub fn boundary_mean(curves: &[Dense], coarse: &Field) -> Option<f64> {
    let step = coarse.region.px.max(1e-9);
    let (mut sum, mut n) = (0.0f64, 0u64);
    for c in curves {
        let len = c.length();
        let count = ((len / step).ceil() as u64).max(1);
        for k in 0..count {
            let s = (k as f64 + 0.5) * len / count as f64;
            let v = sample_bilinear(coarse, c.at_arc(s).pos, 0);
            if v.is_finite() {
                sum += v as f64;
                n += 1;
            }
        }
    }
    (n > 0).then(|| sum / n as f64)
}

/// The level rule for `curves` (closed ones), adding `offset`.
pub fn level_for(
    curves: &[Dense],
    s: &FlattenSettings,
    coarse: Option<&Field>,
) -> (Level, Option<String>) {
    match s.level_from {
        LevelFrom::Absolute => (Level::Fixed(s.level + s.offset), None),
        LevelFrom::BoundaryMean => match coarse.and_then(|c| boundary_mean(curves, c)) {
            Some(m) => (Level::Fixed(m + s.offset), None),
            None => (
                Level::Fixed(s.level + s.offset),
                Some("Flatten Area: no coarse height for the boundary mean, Level is used".into()),
            ),
        },
        LevelFrom::PerKnot => {
            let knots: Vec<(DVec2, f64)> = curves
                .iter()
                .filter_map(|c| c.elevation.as_ref().map(|e| (c, e)))
                .flat_map(|(c, e)| {
                    c.knot_vertex
                        .iter()
                        .map(move |&v| (c.pts[v], e[v] as f64 + s.offset))
                })
                .collect();
            if knots.is_empty() {
                (
                    Level::Fixed(s.level + s.offset),
                    Some("Flatten Area: no knot has an elevation, Level is used".into()),
                )
            } else {
                (Level::Knots(knots), None)
            }
        }
    }
}

/// `(height, mask)` at `p` over the input height `h` (the per-point path).
pub fn value(
    ix: &CurveIndex,
    level: &Level,
    s: &FlattenSettings,
    px: f64,
    p: DVec2,
    h: f64,
) -> (f64, f32) {
    value_from(&ix.query(p), level, s, px, p, h)
}

/// `(height, mask)` at `p` from its curve query.
pub fn value_from(
    q: &Query,
    level: &Level,
    s: &FlattenSettings,
    px: f64,
    p: DVec2,
    h: f64,
) -> (f64, f32) {
    if q.inside {
        return (level.at(p), 1.0);
    }
    let Some(hit) = q.hit else {
        return (h, 0.0);
    };
    let d = hit.near.dist;
    let l = level.at(p);
    let b = if s.bank_deg >= VERTICAL_BANK_DEG {
        h
    } else {
        let k = fmath::tan64(fmath::to_radians64(s.bank_deg));
        h.clamp(l - k * d, l + k * d)
    };
    let fb = if s.feather > 0.0 {
        let t = fmath::smoothstep(0.0, 1.0, (d / s.feather) as f32) as f64;
        l + (b - l) * t
    } else {
        b
    };
    let fade = fmath::smoothstep(0.75, 1.0, (d / s.reach) as f32) as f64;
    let out = fb + (h - fb) * fade;
    let m = 1.0 - fmath::smoothstep(0.0, 1.0, (d / s.feather.max(px)) as f32);
    (out, m)
}

/// The closed curves of `set` with search radius `reach`.
pub fn index_for(set: &PathSet, s: &FlattenSettings) -> Result<Option<CurveIndex>, NodeError> {
    let closed: Vec<_> = densify_all(set, FLATTEN_TOL_M)?
        .into_iter()
        .filter(|d| d.closed)
        .collect();
    if closed.is_empty() {
        return Ok(None);
    }
    CurveIndex::new(closed, s.reach).map(Some)
}

/// The Flatten Area node.
pub struct FlattenArea;

impl Node for FlattenArea {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = FlattenSettings::from_params(ctx.p())?;
        let input =
            input_on(ctx, "height", &r)?.ok_or_else(|| NodeError::MissingInput("height".into()))?;
        let set = ctx
            .paths("area")
            .ok_or_else(|| NodeError::MissingInput("area".into()))?;
        let Some(ix) = index_for(set, &s)? else {
            ctx.warn("Flatten Area: no closed curve, the height passes through".into());
            ctx.set("height", input);
            ctx.set("mask", Field::new(FieldKind::Mask, r));
            return Ok(());
        };
        let (level, note) = level_for(&ix.curves, &s, ctx.coarse("height"));
        if let Some(n) = note {
            ctx.warn(n);
        }
        let mut height = Field::new(FieldKind::Height, r);
        let mut mask = Field::new(FieldKind::Mask, r);
        let w = r.w as usize;
        let src = input.data();
        render_query(
            ctx,
            r,
            &ix,
            &mut [&mut height, &mut mask],
            |x, y, p, q, rows| {
                let hin = src[y as usize * w + x];
                let (h, m) = value_from(&q, &level, &s, r.px, p, hin as f64);
                rows[0][x] = h as f32;
                rows[1][x] = m;
            },
        )?;
        ctx.set("height", height);
        ctx.set("mask", mask);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::paths::{CurveKind, Knot, PathCurve};
    use terrane_core::region::Region;

    fn square(x0: f64, s: f64) -> PathSet {
        PathSet {
            paths: vec![PathCurve {
                knots: [(x0, x0), (x0 + s, x0), (x0 + s, x0 + s), (x0, x0 + s)]
                    .iter()
                    .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
                    .collect(),
                closed: true,
                kind: CurveKind::Polyline,
            }],
        }
    }

    fn settings(from: LevelFrom) -> FlattenSettings {
        FlattenSettings {
            level_from: from,
            level: 100.0,
            offset: 0.0,
            feather: 0.0,
            bank_deg: 45.0,
            reach: 400.0,
        }
    }

    #[test]
    fn inside_is_level_and_bank_limits_the_slope() {
        let s = settings(LevelFrom::Absolute);
        let ix = index_for(&square(0.0, 100.0), &s).unwrap().unwrap();
        let l = Level::Fixed(100.0);
        assert_eq!(
            value(&ix, &l, &s, 1.0, DVec2::new(50.0, 50.0), 900.0).0,
            100.0
        );
        // 30 m outside, terrain at 300: bank at 45 degrees gives 130
        let (h, m) = value(&ix, &l, &s, 1.0, DVec2::new(130.0, 50.0), 300.0);
        assert!((h - 130.0).abs() < 1e-9, "{h}");
        assert_eq!(m, 0.0);
        // terrain already close to the level is kept
        assert_eq!(
            value(&ix, &l, &s, 1.0, DVec2::new(130.0, 50.0), 110.0).0,
            110.0
        );
        // beyond the reach: the input
        assert_eq!(
            value(&ix, &l, &s, 1.0, DVec2::new(600.0, 50.0), 300.0).0,
            300.0
        );
        // vertical bank keeps the input outside
        let v = FlattenSettings {
            bank_deg: 90.0,
            ..s
        };
        assert_eq!(
            value(&ix, &l, &v, 1.0, DVec2::new(101.0, 50.0), 300.0).0,
            300.0
        );
    }

    #[test]
    fn feather_softens_the_foot() {
        let s = FlattenSettings {
            feather: 40.0,
            bank_deg: 90.0,
            ..settings(LevelFrom::Absolute)
        };
        let ix = index_for(&square(0.0, 100.0), &s).unwrap().unwrap();
        let l = Level::Fixed(100.0);
        let at = |x: f64| value(&ix, &l, &s, 1.0, DVec2::new(x, 50.0), 200.0);
        assert!((at(100.001).0 - 100.0).abs() < 1e-3);
        assert!(at(120.0).0 > 140.0 && at(120.0).0 < 160.0);
        assert_eq!(at(150.0).0, 200.0);
        assert!(at(120.0).1 > 0.4 && at(120.0).1 < 0.6);
    }

    #[test]
    fn boundary_mean_and_per_knot_levels() {
        let set = square(100.0, 200.0);
        let curves = densify_all(&set, 0.1).unwrap();
        // coarse plane h = x: mean along a square from 100 to 300 is 200
        let cr = Region::on_grid(10.0, 0, 0, 50, 50);
        let coarse = Field::from_fn(FieldKind::Height, cr, |x, _, _| (x as f32 + 0.5) * 10.0);
        let m = boundary_mean(&curves, &coarse).unwrap();
        assert!((m - 200.0).abs() < 1e-3, "{m}");
        let s = settings(LevelFrom::BoundaryMean);
        let (l, note) = level_for(&curves, &s, Some(&coarse));
        assert!(note.is_none());
        assert!((l.at(DVec2::ZERO) - 200.0).abs() < 1e-3);
        let (l, note) = level_for(&curves, &s, None);
        assert_eq!(l, Level::Fixed(100.0));
        assert!(note.is_some());
        // per knot: elevations 0, 0, 100, 100
        let mut set = set;
        for (k, e) in set.paths[0].knots.iter_mut().zip([0.0, 0.0, 100.0, 100.0]) {
            k.elevation = Some(e);
        }
        let curves = densify_all(&set, 0.1).unwrap();
        let (l, _) = level_for(&curves, &settings(LevelFrom::PerKnot), None);
        assert!((l.at(DVec2::new(200.0, 200.0)) - 50.0).abs() < 1e-9);
        assert_eq!(l.at(DVec2::new(300.0, 300.0)), 100.0);
        assert!(l.at(DVec2::new(200.0, 120.0)) < 50.0);
    }

    #[test]
    fn node_flattens_with_a_coarse_input() {
        let r = Region::on_grid(4.0, 0, 0, 64, 64);
        let h = Field::from_fn(FieldKind::Height, r, |x, y, _| (x + y) as f32);
        let p = Params::defaults(PARAMS).with("feather", ParamValue::Float(0.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h.clone())
            .input("area", square(64.0, 128.0))
            .coarse_input("height", h.clone());
        b.run(&FlattenArea).unwrap();
        let out = b.output_field("height").unwrap();
        let inside = out.get(32, 32, 0).unwrap();
        assert_eq!(out.get(24, 40, 0), Some(inside));
        assert!((inside - 63.0).abs() < 0.5, "{inside}");
        assert!(b.warnings().is_empty());
        let m = b.output_field("mask").unwrap();
        assert_eq!(m.get(32, 32, 0), Some(1.0));
        assert_eq!(m.get(1, 1, 0), Some(0.0));
    }
}
