//! `path.profile_sweep`: a cross-section swept along curves (an envelope). Pointwise.
//!
//! For a pixel at distance `d` from the nearest curve point, at arc length `s`:
//! `u = d / w(s)`, `w(s) = width * knot width`, `H(s) = height * knot strength`, `z(s)` = the
//! knot elevation (or `level` where no knot has one), and the swept value is
//! `e = z(s) + H(s) * c(u)` for `u < 1`, with the cross-section `c` (1 at the centre, 0 at the
//! edge for the presets; any curve for Custom). Knot values are interpolated along the curve.
//!
//! Blend with `base` (0 when not connected), inside the sweep only (`u < 1`):
//! Add `base + H c(u)` (the elevation is not used); Max `max(base, e)`; Min `min(base, e)`;
//! Smooth max (polynomial, radius `smooth`); Replace `e`. Outside the sweep the output is `base`.
//!
//! End caps of open curves: Round (the distance to the end point), Flat (cut square at the end
//! points), Taper (cut square, and the width shrinks to 0 over `taper` metres at each end).
//! `mask` is the coverage, anti-aliased over one pixel. Every pixel is a function of its world
//! position and its own `base` value, so tiles equal the whole bit for bit.

use crate::common::{CurveIndex, FLATTEN_TOL_M, Hit, densify_all, input_on, num, render_query};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::curve::MonotoneCurve;
use terrane_core::ops::fmath;
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "shape",
        "Cross-section",
        ParamKind::Enum {
            options: &[
                ("ridge", "Ridge"),
                ("round", "Round"),
                ("flat_top", "Flat top"),
                ("v", "V"),
                ("custom", "Custom curve"),
            ],
            default: "ridge",
        },
    )
    .group("Shape")
    .help("The shape across the sweep, from the centre line to the edge."),
    ParamSpec::new("profile", "Profile curve", ParamKind::Curve1D)
        .group("Shape")
        .help(
            "Custom cross-section. Left is the centre line, right is the edge. Up is the share \
             of the height.",
        )
        .visible_when(Cond::Is {
            param: "shape",
            value: CondValue::Enum("custom"),
        }),
    num(
        "width",
        "Width",
        (0.1, 50_000.0),
        (20.0, 600.0),
        150.0,
        Unit::Metres,
    )
    .group("Shape")
    .help("Half width of the sweep in metres, from the centre line to the edge. Each knot's width scales it.")
    .mutation(0.3),
    num(
        "height",
        "Height",
        (-5000.0, 5000.0),
        (-300.0, 600.0),
        200.0,
        Unit::Metres,
    )
    .group("Shape")
    .help("Height of the cross-section in metres. Negative values cut a channel. Each knot's strength scales it.")
    .mutation(0.3),
    num(
        "level",
        "Level",
        (-10_000.0, 10_000.0),
        (0.0, 2000.0),
        0.0,
        Unit::Metres,
    )
    .group("Shape")
    .help("Elevation of the centre line where no knot has an elevation. Not used by Add.")
    .mutation(0.2),
    ParamSpec::new(
        "caps",
        "End caps",
        ParamKind::Enum {
            options: &[("round", "Round"), ("flat", "Flat"), ("taper", "Taper")],
            default: "round",
        },
    )
    .group("Ends")
    .help("How open curves end: rounded, cut square, or narrowing to a point."),
    num(
        "taper",
        "Taper length",
        (0.0, 100_000.0),
        (0.0, 2000.0),
        300.0,
        Unit::Metres,
    )
    .group("Ends")
    .help("Length over which the sweep narrows at each end, in metres.")
    .visible_when(Cond::Is {
        param: "caps",
        value: CondValue::Enum("taper"),
    }),
    ParamSpec::new(
        "mode",
        "Blend",
        ParamKind::Enum {
            options: &[
                ("add", "Add"),
                ("max", "Max"),
                ("min", "Min"),
                ("smooth_max", "Smooth max"),
                ("replace", "Replace"),
            ],
            default: "add",
        },
    )
    .group("Blend")
    .help("How the sweep meets the base height."),
    num(
        "smooth",
        "Smoothness",
        (0.0, 5000.0),
        (0.0, 200.0),
        50.0,
        Unit::Metres,
    )
    .group("Blend")
    .help("Radius of the smooth max, in metres.")
    .visible_when(Cond::Is {
        param: "mode",
        value: CondValue::Enum("smooth_max"),
    }),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Sweeps a cross-section along curves to make ridges, dykes, levees or channels. Knot \
           width, strength and elevation shape it along the curve.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("base", "Base", PortKind::Height).optional(),
        InputSpec::new("path", "Path", PortKind::Path),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("mask", "Mask", PortKind::Mask),
    ],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("base", "height")),
    cost: NodeCost {
        ns_per_px: 40.0,
        mem_layers: 2,
    },
    ..NodeSpec::new("path.profile_sweep", "Profile Sweep", "path")
};

/// Cross-section presets.
#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    Ridge,
    Round,
    FlatTop,
    V,
    Custom(MonotoneCurve),
}

impl Section {
    /// `c(u)` for `u` in 0..1.
    pub fn at(&self, u: f64) -> f64 {
        let u = u.clamp(0.0, 1.0);
        match self {
            Section::Ridge => 1.0 - u * u * (3.0 - 2.0 * u),
            Section::Round => (1.0 - u * u).max(0.0).sqrt(),
            Section::FlatTop => {
                if u <= 0.5 {
                    1.0
                } else {
                    let t = (u - 0.5) * 2.0;
                    1.0 - t * t * (3.0 - 2.0 * t)
                }
            }
            Section::V => 1.0 - u,
            Section::Custom(c) => c.eval(u),
        }
    }
}

/// End caps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Caps {
    Round,
    Flat,
    Taper(f64),
}

/// Blend modes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Add,
    Max,
    Min,
    SmoothMax(f64),
    Replace,
}

/// Profile Sweep settings.
#[derive(Clone, Debug, PartialEq)]
pub struct SweepSettings {
    pub section: Section,
    pub width: f64,
    pub height: f64,
    pub level: f64,
    pub caps: Caps,
    pub mode: Mode,
}

impl SweepSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let section = match p.choice("shape")? {
            "round" => Section::Round,
            "flat_top" => Section::FlatTop,
            "v" => Section::V,
            "custom" => Section::Custom(MonotoneCurve::new(p.curve("profile")?)?),
            _ => Section::Ridge,
        };
        let caps = match p.choice("caps")? {
            "flat" => Caps::Flat,
            "taper" => Caps::Taper(p.float("taper")?.max(0.0)),
            _ => Caps::Round,
        };
        let mode = match p.choice("mode")? {
            "max" => Mode::Max,
            "min" => Mode::Min,
            "smooth_max" => Mode::SmoothMax(p.float("smooth")?.max(0.0)),
            "replace" => Mode::Replace,
            _ => Mode::Add,
        };
        Ok(Self {
            section,
            width: p.float("width")?.max(0.1),
            height: p.float("height")?,
            level: p.float("level")?,
            caps,
            mode,
        })
    }
}

/// Polynomial smooth maximum with radius `k`.
#[inline]
pub fn smax(a: f64, b: f64, k: f64) -> f64 {
    if k <= 0.0 {
        return a.max(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.max(b) + h * h * k * 0.25
}

/// The curve index for `set`: its search radius is the widest knot.
pub fn index_for(set: &PathSet, s: &SweepSettings) -> Result<Option<CurveIndex>, NodeError> {
    let curves: Vec<_> = densify_all(set, FLATTEN_TOL_M)?
        .into_iter()
        .filter(|d| !d.pts.is_empty())
        .collect();
    let widest = curves
        .iter()
        .flat_map(|c| c.width.iter())
        .fold(0.0f64, |m, w| m.max(w.abs() as f64));
    let reach = s.width * widest;
    if curves.is_empty() || reach.is_nan() || reach <= 0.0 {
        return Ok(None);
    }
    CurveIndex::new(curves, reach + 1.0).map(Some)
}

/// `(height, mask)` at world point `p` on pixels of `px` metres, over `base`.
pub fn value(ix: &CurveIndex, s: &SweepSettings, px: f64, p: DVec2, base: f64) -> (f64, f32) {
    value_from(ix, ix.nearest(p), s, px, base)
}

/// `(height, mask)` from the nearest curve point.
pub fn value_from(
    ix: &CurveIndex,
    hit: Option<Hit>,
    s: &SweepSettings,
    px: f64,
    base: f64,
) -> (f64, f32) {
    let Some(hit) = hit else {
        return (base, 0.0);
    };
    let curve = &ix.curves[hit.near.line as usize];
    let k = ix.knot(&hit);
    let mut w = s.width * k.width.abs() as f64;
    if !curve.closed && curve.pts.len() > 1 {
        match s.caps {
            Caps::Round => {}
            Caps::Flat => {
                if hit.beyond_end {
                    return (base, 0.0);
                }
            }
            Caps::Taper(t) => {
                if hit.beyond_end {
                    return (base, 0.0);
                }
                let to_end = hit.near.arc.min(curve.length() - hit.near.arc).max(0.0);
                if t > 0.0 {
                    w *= fmath::smoothstep(0.0, 1.0, (to_end / t) as f32) as f64;
                }
            }
        }
    }
    let d = hit.near.dist;
    if w <= 0.0 || d >= w {
        return (base, 0.0);
    }
    let u = d / w;
    let c = s.section.at(u);
    let hh = s.height * k.strength as f64;
    let z = k.elevation.map_or(s.level, |e| e as f64);
    let e = z + hh * c;
    let out = match s.mode {
        Mode::Add => base + hh * c,
        Mode::Max => base.max(e),
        Mode::Min => base.min(e),
        Mode::SmoothMax(r) => smax(base, e, r),
        Mode::Replace => e,
    };
    let cover = fmath::saturate(((w - d) / px.max(1e-9) + 0.5) as f32);
    (out, cover)
}

/// The Profile Sweep node.
pub struct ProfileSweep;

impl Node for ProfileSweep {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = SweepSettings::from_params(ctx.p())?;
        let set = ctx
            .paths("path")
            .ok_or_else(|| NodeError::MissingInput("path".into()))?;
        let ix = index_for(set, &s)?;
        let base = input_on(ctx, "base", &r)?;
        let mut height = Field::new(FieldKind::Height, r);
        let mut mask = Field::new(FieldKind::Mask, r);
        let w = r.w as usize;
        let bv = base.as_ref().map(|b| b.data());
        match &ix {
            Some(ix) => {
                render_query(
                    ctx,
                    r,
                    ix,
                    &mut [&mut height, &mut mask],
                    |x, y, _, q, rows| {
                        let b = bv.map_or(0.0, |b| b[y as usize * w + x]);
                        let (h, m) = value_from(ix, q.hit, &s, r.px, b as f64);
                        rows[0][x] = h as f32;
                        rows[1][x] = m;
                    },
                )?;
            }
            None => {
                ctx.warn("Profile Sweep: no curve with a width, the base passes through".into());
                if let Some(b) = base {
                    height = b;
                }
            }
        }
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

    fn line(a: (f64, f64), b: (f64, f64)) -> PathSet {
        PathSet {
            paths: vec![PathCurve {
                knots: vec![
                    Knot::at(DVec2::new(a.0, a.1)),
                    Knot::at(DVec2::new(b.0, b.1)),
                ],
                closed: false,
                kind: CurveKind::Polyline,
            }],
        }
    }

    fn settings(section: Section, caps: Caps, mode: Mode) -> SweepSettings {
        SweepSettings {
            section,
            width: 100.0,
            height: 50.0,
            level: 0.0,
            caps,
            mode,
        }
    }

    /// Definition of done: on a straight path the swept height across the path is the
    /// cross-section itself.
    #[test]
    fn straight_path_reproduces_the_cross_section() {
        let set = line((100.0, 500.0), (900.0, 500.0));
        let custom = MonotoneCurve::new(&[[0.0, 0.2], [0.3, 1.0], [0.7, 0.4], [1.0, 0.0]]).unwrap();
        for sec in [
            Section::Ridge,
            Section::Round,
            Section::FlatTop,
            Section::V,
            Section::Custom(custom),
        ] {
            let s = settings(sec.clone(), Caps::Round, Mode::Add);
            let ix = index_for(&set, &s).unwrap().unwrap();
            for k in 0..100 {
                let d = k as f64 + 0.37;
                for side in [1.0, -1.0] {
                    let (h, m) = value(&ix, &s, 1.0, DVec2::new(480.0, 500.0 + side * d), 0.0);
                    let want = 50.0 * sec.at(d / 100.0);
                    assert!((h - want).abs() < 1e-9, "{sec:?} d {d}: {h} vs {want}");
                    assert!(m > 0.0);
                }
            }
            // outside the width: the base
            assert_eq!(
                value(&ix, &s, 1.0, DVec2::new(480.0, 620.0), 7.0),
                (7.0, 0.0)
            );
        }
    }

    #[test]
    fn caps_and_taper() {
        let set = line((100.0, 500.0), (900.0, 500.0));
        let beyond = DVec2::new(950.0, 500.0);
        let round = settings(Section::Ridge, Caps::Round, Mode::Add);
        let ix = index_for(&set, &round).unwrap().unwrap();
        let (h, _) = value(&ix, &round, 1.0, beyond, 0.0);
        assert!((h - 50.0 * Section::Ridge.at(0.5)).abs() < 1e-9);
        let flat = settings(Section::Ridge, Caps::Flat, Mode::Add);
        assert_eq!(value(&ix, &flat, 1.0, beyond, 0.0).0, 0.0);
        let taper = settings(Section::Ridge, Caps::Taper(200.0), Mode::Add);
        // 50 m from the end: width = 100 * smoothstep(0.25) = 15.6 m
        let (h, _) = value(&ix, &taper, 1.0, DVec2::new(850.0, 520.0), 0.0);
        assert_eq!(h, 0.0);
        let (h, _) = value(&ix, &taper, 1.0, DVec2::new(850.0, 505.0), 0.0);
        assert!(h > 0.0 && h < 50.0);
        let (h, _) = value(&ix, &taper, 1.0, DVec2::new(500.0, 500.0), 0.0);
        assert_eq!(h, 50.0);
    }

    #[test]
    fn blend_modes_and_knot_values() {
        let mut set = line((0.0, 0.0), (1000.0, 0.0));
        set.paths[0].knots[0].elevation = Some(300.0);
        set.paths[0].knots[1].elevation = Some(500.0);
        set.paths[0].knots[1].width = 2.0;
        set.paths[0].knots[1].strength = 0.0;
        let p = DVec2::new(500.0, 0.0); // centre: z = 400, H = 25, w = 150
        let base = 410.0;
        let run = |mode| {
            let s = settings(Section::V, Caps::Round, mode);
            let ix = index_for(&set, &s).unwrap().unwrap();
            value(&ix, &s, 1.0, p, base).0
        };
        assert_eq!(run(Mode::Add), 435.0);
        assert_eq!(run(Mode::Max), 425.0f64.max(410.0));
        assert_eq!(run(Mode::Min), 410.0);
        assert_eq!(run(Mode::Replace), 425.0);
        assert!(run(Mode::SmoothMax(40.0)) > 425.0);
        // the width grows along the curve: 140 m from the centre at x = 500 is inside (w = 150)
        let s = settings(Section::V, Caps::Round, Mode::Add);
        let ix = index_for(&set, &s).unwrap().unwrap();
        assert!(value(&ix, &s, 1.0, DVec2::new(500.0, 140.0), 0.0).0 > 0.0);
        assert_eq!(smax(1.0, 5.0, 0.0), 5.0);
        assert_eq!(smax(1.0, 1.0, 4.0), 2.0);
    }

    #[test]
    fn node_runs_with_and_without_base() {
        let r = Region::on_grid(10.0, 0, 0, 64, 32);
        let set = line((0.0, 160.0), (640.0, 160.0));
        let p = Params::defaults(PARAMS).with("width", ParamValue::Float(50.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("path", set.clone())
            .input("base", Field::filled(FieldKind::Height, r, 100.0));
        b.run(&ProfileSweep).unwrap();
        let h = b.output_field("height").unwrap();
        assert!(h.get(10, 15, 0).unwrap() > 290.0);
        assert_eq!(h.get(10, 0, 0), Some(100.0));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("path", set);
        b.run(&ProfileSweep).unwrap();
        assert_eq!(b.output_field("height").unwrap().get(10, 0, 0), Some(0.0));
    }
}
