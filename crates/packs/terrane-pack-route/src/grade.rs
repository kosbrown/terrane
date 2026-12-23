//! `route.route_grade`: a road along route curves (plan 3.4). Pointwise, maskable, with the
//! whole-world height as a context input.
//!
//! **Profile (the plan's `prepare` part).** The route is flattened per knot span (0.1 m), sharp
//! corners are rounded (`corner_round`), and stations are placed at most `ds` apart with every
//! knot a station; `ds` is the coarse pixel (at most 25 m, at least 1 m and `smooth_length / 64`).
//! The terrain is sampled bilinearly from the whole-world coarse height (`ctx.coarse("height")`)
//! and [`crate::profile::solve`] gives the road centre height. Every tile sees the same coarse
//! field, so every tile gets the same profile. The contract gives `prepare` only to Global nodes,
//! which run at the simulation resolution and are resampled below it; the profile solve is cheap
//! (a few thousand stations), so it runs at the start of every `eval` instead and the node stays
//! Pointwise: the output equals the input bit for bit outside `max_influence`, at any resolution.
//!
//! **Cross-section** at distance `d` from the centre line, centre height `zc`:
//! - road (`d <= width / 2`) and shoulder (up to `e = width / 2 + shoulder`): the formed surface
//!   `F(d) = zc - crossfall * d` (a crown that falls to both sides);
//! - beyond `e`, with `ze = F(e)`: the cut surface `U(d)` is a V ditch (`ditch_width` wide,
//!   `ditch_depth` deep) and then the cut slope `ze + tan(cut_slope) (d - e - ditch_width)`; the
//!   fill surface is `L(d) = ze - tan(fill_slope) (d - e)`;
//! - the new height is `F(d)` on the road and shoulder, and `clamp(h, L(d), U(d))` beyond (terrain
//!   above the cut surface is cut down to it, terrain below the fill surface is filled up to it,
//!   terrain between is kept). So a ditch appears only in cuts.
//! - Over the last 10 % of `max_influence` the result blends back to the input; at and beyond
//!   `max_influence` the input passes unchanged (bit for bit).
//!
//! A span whose start knot has `attrs[0] >= 0.5` has "no earthwork": the road lies on the ground
//! there (height unchanged, `surface` and `shoulder` still drawn, no cut or fill).
//!
//! Outputs: `height`; `surface` and `shoulder` (masks with a one-pixel soft edge); `cut` and
//! `fill` (masks, 1 where the earthwork is 0.5 m deep or more, linear below); `route_out` (the
//! centre line as a polyline whose knots carry the solved elevation, simplified within 0.1 m).

use crate::geom::{self, Hit, RouteLine, SegIndex};
use crate::profile::{self, Profile, ProfileSettings};
use glam::DVec2;
use terrane_core::ctx::{ActionCtx, EvalCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ActionResult, Node};
use terrane_core::ops::fmath;
use terrane_core::ops::par;
use terrane_core::ops::resample::sample_bilinear;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::{CurveKind, Knot, PathCurve, PathSet};
use terrane_core::region::Region;
use terrane_core::spec::{
    ActionNeeds, ActionSpec, InputSpec, Locality, NodeCost, NodeSpec, OutputSpec,
};

/// Earthwork depth (metres) at which the `cut` and `fill` masks reach 1.
pub const EARTHWORK_MASK_DEPTH_M: f64 = 0.5;
/// The result blends back to the input over this last fraction of `max_influence`.
pub const INFLUENCE_FADE: f64 = 0.1;
/// Largest station spacing in metres.
pub const MAX_STATION_M: f64 = 25.0;
/// Most stations per route line (the spacing grows to fit).
pub const MAX_STATIONS: f64 = 200_000.0;
/// Tolerance of the `route_out` simplification in metres.
pub const ROUTE_OUT_TOL_M: f64 = 0.1;

/// A float parameter with a soft range and a unit.
pub const fn num(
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

const fn int(id: &'static str, label: &'static str, max: i64, default: i64) -> ParamSpec {
    ParamSpec::new(
        id,
        label,
        ParamKind::Int {
            min: 1,
            max,
            default,
        },
    )
}

static PARAMS: &[ParamSpec] = &[
    num(
        "width",
        "Width",
        (1.0, 200.0),
        (3.0, 30.0),
        8.0,
        Unit::Metres,
    )
    .group("Road")
    .help("Width of the road surface in metres.")
    .mutation(0.2),
    num(
        "shoulder",
        "Shoulder",
        (0.0, 50.0),
        (0.0, 5.0),
        1.5,
        Unit::Metres,
    )
    .group("Road")
    .help("Width of the flat strip on each side of the road, in metres.")
    .mutation(0.2),
    num(
        "crossfall",
        "Crossfall",
        (0.0, 20.0),
        (0.0, 6.0),
        2.0,
        Unit::Percent,
    )
    .group("Road")
    .help("How much the road falls from its centre to each side, in percent.")
    .mutation(0.2),
    num(
        "max_grade",
        "Max grade",
        (0.1, 100.0),
        (2.0, 20.0),
        8.0,
        Unit::Percent,
    )
    .group("Profile")
    .help("The steepest the road may climb or fall along its length, in percent.")
    .mutation(0.2),
    num(
        "smooth_length",
        "Smooth length",
        (0.0, 5000.0),
        (0.0, 1000.0),
        200.0,
        Unit::Metres,
    )
    .group("Profile")
    .help("Bumps in the terrain shorter than this are smoothed out of the road, in metres.")
    .mutation(0.3),
    num(
        "follow",
        "Follow terrain",
        (0.0, 1.0),
        (0.0, 1.0),
        0.8,
        Unit::Ratio,
    )
    .group("Profile")
    .help(
        "1 lets the road follow the terrain. 0 makes a straight grade between the knot \
             elevations and the ends.",
    )
    .mutation(0.2),
    num(
        "corner_round",
        "Corner radius",
        (0.0, 2000.0),
        (0.0, 200.0),
        30.0,
        Unit::Metres,
    )
    .group("Profile")
    .help("Sharp corners of the route are rounded with this radius, in metres.")
    .mutation(0.3),
    num(
        "cut_slope",
        "Cut slope",
        (5.0, 89.0),
        (25.0, 70.0),
        45.0,
        Unit::Degrees,
    )
    .group("Earthwork")
    .help("Slope of the bank where the road cuts into the terrain, in degrees.")
    .mutation(0.2),
    num(
        "fill_slope",
        "Fill slope",
        (5.0, 89.0),
        (20.0, 50.0),
        34.0,
        Unit::Degrees,
    )
    .group("Earthwork")
    .help("Slope of the embankment where the road is built up, in degrees.")
    .mutation(0.2),
    num(
        "ditch_depth",
        "Ditch depth",
        (0.0, 10.0),
        (0.0, 2.0),
        0.6,
        Unit::Metres,
    )
    .group("Earthwork")
    .help("Depth of the ditch beside the road in cuts, in metres. 0 means no ditch.")
    .mutation(0.2),
    num(
        "ditch_width",
        "Ditch width",
        (0.0, 20.0),
        (0.0, 5.0),
        2.0,
        Unit::Metres,
    )
    .group("Earthwork")
    .help("Width of the ditch beside the road in cuts, in metres.")
    .mutation(0.2),
    num(
        "max_influence",
        "Max influence",
        (5.0, 5000.0),
        (50.0, 1000.0),
        250.0,
        Unit::Metres,
    )
    .group("Earthwork")
    .help(
        "The terrain further than this from the road centre is never changed, in metres. \
             Larger values are slower.",
    )
    .mutation(0.2),
    int("assist_curve", "Curve", 4096, 1)
        .group("Assist route")
        .help("Assist route works on this curve of the route (1 is the first).")
        .mutation(0.0),
    int("assist_from", "From knot", 100_000, 1)
        .group("Assist route")
        .help("Assist route starts at this knot (1 is the first).")
        .mutation(0.0),
    int("assist_to", "To knot", 100_000, 2)
        .group("Assist route")
        .help("Assist route ends at this knot.")
        .mutation(0.0),
];

static ACTIONS: &[ActionSpec] = &[ActionSpec {
    id: crate::assist::ACTION_ID,
    label: "Assist route",
    help: "Finds an easy way across the terrain between the From and To knots and puts editable \
           knots along it.",
    needs: ActionNeeds {
        inputs_res: Some(crate::assist::ASSIST_RES),
        viewport: false,
        out_dir: false,
    },
}];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Builds a road along the route curves. It smooths the road profile, keeps it under the \
           max grade, and cuts and fills the terrain with banks and a ditch. Knot elevations are \
           kept as fixed heights.",
    params: PARAMS,
    actions: ACTIONS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("route", "Route", PortKind::Path),
    ],
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("surface", "Surface", PortKind::Mask),
        OutputSpec::new("shoulder", "Shoulder", PortKind::Mask),
        OutputSpec::new("cut", "Cut", PortKind::Mask),
        OutputSpec::new("fill", "Fill", PortKind::Mask),
        OutputSpec::new("route_out", "Route", PortKind::Path),
    ],
    locality: Locality::Pointwise,
    maskable: true,
    primary: Some(("height", "height")),
    context_inputs: &["height"],
    cost: NodeCost {
        ns_per_px: 110.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 6,
    },
    ..NodeSpec::new("route.route_grade", "Route Grade", "route")
};

/// Route Grade settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradeSettings {
    pub width: f64,
    pub shoulder: f64,
    /// Ratio (0.02 = 2 %).
    pub crossfall: f64,
    pub profile: ProfileSettings,
    pub corner_round: f64,
    /// tan of the slopes.
    pub cut_k: f64,
    pub fill_k: f64,
    pub ditch_depth: f64,
    pub ditch_width: f64,
    pub max_influence: f64,
}

impl GradeSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        let slope = |id: &str| -> Result<f64, NodeError> {
            Ok(fmath::tan64(fmath::to_radians64(
                p.float(id)?.clamp(1.0, 89.0),
            )))
        };
        Ok(Self {
            width: p.float("width")?.max(0.01),
            shoulder: p.float("shoulder")?.max(0.0),
            crossfall: p.float("crossfall")?.max(0.0) / 100.0,
            profile: ProfileSettings {
                max_grade: p.float("max_grade")?.max(0.001) / 100.0,
                smooth_length: p.float("smooth_length")?.max(0.0),
                follow: p.float("follow")?.clamp(0.0, 1.0),
            },
            corner_round: p.float("corner_round")?.max(0.0),
            cut_k: slope("cut_slope")?,
            fill_k: slope("fill_slope")?,
            ditch_depth: p.float("ditch_depth")?.max(0.0),
            ditch_width: p.float("ditch_width")?.max(0.0),
            max_influence: p.float("max_influence")?.max(0.01),
        })
    }

    /// Distance from the centre line to the outer edge of the shoulder.
    pub fn edge(&self) -> f64 {
        0.5 * self.width + self.shoulder
    }
}

/// Station spacing for a coarse pixel `coarse_px` and a line `len` metres long.
pub fn station_spacing(coarse_px: f64, smooth_length: f64, len: f64) -> f64 {
    let mut ds = coarse_px
        .clamp(1.0, MAX_STATION_M)
        .max(smooth_length / 64.0);
    if len / ds > MAX_STATIONS {
        ds = len / MAX_STATIONS;
    }
    ds
}

/// One route line with its solved profile.
#[derive(Clone, Debug)]
pub struct Solved {
    pub line: RouteLine,
    pub profile: Profile,
}

/// The road: geometry, profiles and the segment index.
pub struct Road {
    pub lines: Vec<Solved>,
    pub index: SegIndex,
    pub settings: GradeSettings,
}

/// Terrain height at `p` from `coarse` (`None`: 0).
fn terrain_at(coarse: Option<&Field>, p: DVec2) -> f64 {
    coarse.map_or(0.0, |c| {
        let v = sample_bilinear(c, p, 0) as f64;
        if v.is_finite() { v } else { 0.0 }
    })
}

/// Solve the road for `set` on the terrain `coarse` (whole world).
pub fn solve_road(
    set: &PathSet,
    coarse: Option<&Field>,
    s: &GradeSettings,
) -> Result<Road, NodeError> {
    let lines = geom::route_lines(set, s.corner_round)?;
    let coarse_px = coarse.map_or(MAX_STATION_M, |c| c.region.px);
    let solved: Vec<Solved> = lines
        .into_iter()
        .map(|line| {
            let ds = station_spacing(coarse_px, s.profile.smooth_length, line.length());
            let (st, knots) = geom::stations(&line, ds);
            let terrain: Vec<f64> = st
                .iter()
                .map(|&a| terrain_at(coarse, line.at_arc(a)))
                .collect();
            let mut pins = vec![None; st.len()];
            for (k, &i) in knots.iter().enumerate() {
                if let Some(p) = line.pins[k] {
                    pins[i] = Some(p);
                }
            }
            let profile = profile::solve(&st, &terrain, &pins, line.closed, &s.profile);
            Solved { line, profile }
        })
        .collect();
    let geo: Vec<RouteLine> = solved.iter().map(|l| l.line.clone()).collect();
    let index = SegIndex::new(&geo, s.max_influence);
    Ok(Road {
        lines: solved,
        index,
        settings: *s,
    })
}

/// One pixel of the result.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Px {
    pub height: f64,
    pub surface: f32,
    pub shoulder: f32,
    pub cut: f32,
    pub fill: f32,
}

/// Coverage of `x` metres of edge at pixel size `px` (a one-pixel soft edge).
fn cover(x: f64, px: f64) -> f32 {
    (x / px.max(1e-9) + 0.5).clamp(0.0, 1.0) as f32
}

/// The cross-section (module docs) at distance `d` from the centre line, centre height `zc`,
/// over the terrain `h`. `earthwork` false: the terrain is kept.
pub fn section(s: &GradeSettings, d: f64, zc: f64, h: f64, px: f64, earthwork: bool) -> Px {
    let half = 0.5 * s.width;
    let e = s.edge();
    let road = cover(half - d, px);
    let outer = cover(e - d, px);
    let mut out = Px {
        height: h,
        surface: road,
        shoulder: (outer - road).max(0.0),
        cut: 0.0,
        fill: 0.0,
    };
    if d >= s.max_influence {
        return out;
    }
    if !earthwork {
        return out;
    }
    let formed = |x: f64| zc - s.crossfall * x;
    let v = if d <= e {
        formed(d)
    } else {
        let ze = formed(e);
        let x = d - e;
        let upper = if x <= s.ditch_width && s.ditch_width > 0.0 {
            let t = x / s.ditch_width;
            ze - s.ditch_depth * (1.0 - (2.0 * t - 1.0).abs())
        } else {
            ze + s.cut_k * (x - s.ditch_width)
        };
        let lower = ze - s.fill_k * x;
        if h > upper {
            upper
        } else if h < lower {
            lower
        } else {
            h
        }
    };
    let fade_start = s.max_influence * (1.0 - INFLUENCE_FADE);
    let v = if d > fade_start {
        let t = fmath::smoothstep(
            0.0,
            1.0,
            ((d - fade_start) / (s.max_influence - fade_start)) as f32,
        ) as f64;
        v + (h - v) * t
    } else {
        v
    };
    out.height = v;
    out.cut = ((h - v) / EARTHWORK_MASK_DEPTH_M).clamp(0.0, 1.0) as f32;
    out.fill = ((v - h) / EARTHWORK_MASK_DEPTH_M).clamp(0.0, 1.0) as f32;
    out
}

impl Road {
    /// The nearest centre-line point of `p`.
    pub fn hit(&self, p: DVec2) -> Option<Hit> {
        self.index.nearest(p)
    }

    /// The result at `p` over the terrain `h`.
    pub fn at(&self, p: DVec2, h: f64, px: f64) -> Px {
        match self.hit(p) {
            None => Px {
                height: h,
                surface: 0.0,
                shoulder: 0.0,
                cut: 0.0,
                fill: 0.0,
            },
            Some(hit) => {
                let l = &self.lines[hit.line as usize];
                let zc = l.profile.at(hit.arc);
                let earthwork = !l.line.no_earthwork[l.line.span_at(hit.arc)];
                section(&self.settings, hit.dist, zc, h, px, earthwork)
            }
        }
    }

    /// The centre lines as polylines with the solved elevations at the knots (simplified within
    /// [`ROUTE_OUT_TOL_M`]; every input knot stays).
    pub fn route_out(&self) -> PathSet {
        let mut out = PathSet::default();
        for l in &self.lines {
            let p = &l.profile;
            let pts: Vec<[f64; 3]> =
                p.s.iter()
                    .zip(&p.z)
                    .map(|(&a, &z)| {
                        let q = l.line.at_arc(a);
                        [q.x, q.y, z]
                    })
                    .collect();
            let mut keep = vec![false; pts.len()];
            // knot stations (exact arc matches) always stay
            let mut ki = 0;
            for (i, &a) in p.s.iter().enumerate() {
                while ki < l.line.knot_arc.len() && l.line.knot_arc[ki] < a {
                    ki += 1;
                }
                if ki < l.line.knot_arc.len() && l.line.knot_arc[ki] == a {
                    keep[i] = true;
                }
            }
            if let Some(k) = keep.first_mut() {
                *k = true;
            }
            if let Some(k) = keep.last_mut() {
                *k = true;
            }
            let fixed: Vec<usize> = (0..pts.len()).filter(|&i| keep[i]).collect();
            for w in fixed.windows(2) {
                simplify(&pts, w[0], w[1], ROUTE_OUT_TOL_M, &mut keep);
            }
            let mut knots: Vec<Knot> = (0..pts.len())
                .filter(|&i| keep[i])
                .map(|i| {
                    let mut k = Knot::at(DVec2::new(pts[i][0], pts[i][1]));
                    k.elevation = Some(pts[i][2] as f32);
                    k
                })
                .collect();
            if l.line.closed && knots.len() > 1 {
                knots.pop();
            }
            out.paths.push(PathCurve {
                knots,
                closed: l.line.closed,
                kind: CurveKind::Polyline,
            });
        }
        out
    }
}

/// Douglas-Peucker in 3D between the kept points `a` and `b` (iterative).
pub fn simplify(pts: &[[f64; 3]], a: usize, b: usize, tol: f64, keep: &mut [bool]) {
    let mut stack = vec![(a, b)];
    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let p = pts[i];
        let q = pts[j];
        let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
        let l2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
        let (mut worst, mut wi) = (-1.0, i);
        for (k, r) in pts.iter().enumerate().take(j).skip(i + 1) {
            let v = [r[0] - p[0], r[1] - p[1], r[2] - p[2]];
            let t = if l2 > 0.0 {
                ((v[0] * d[0] + v[1] * d[1] + v[2] * d[2]) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let e = [v[0] - d[0] * t, v[1] - d[1] * t, v[2] - d[2] * t];
            let dist = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
            if dist > worst {
                worst = dist;
                wi = k;
            }
        }
        if worst > tol {
            keep[wi] = true;
            stack.push((i, wi));
            stack.push((wi, j));
        }
    }
}

/// Pixels per cancel block.
const BLOCK_PX: u64 = 1 << 17;

/// Fill `outs` (on `r`) row by row in blocks, checking the cancel flag between blocks.
pub fn render_rows(
    ctx: &EvalCtx,
    r: Region,
    outs: &mut [&mut Field],
    row: impl Fn(u32, &mut [&mut [f32]]) + Sync,
) -> Result<(), NodeError> {
    let block_rows = ((BLOCK_PX / r.w.max(1) as u64) as u32).clamp(par::BAND_ROWS, 4096);
    let [ix, iy] = r.world_px();
    let w = r.w as usize;
    let mut y0 = 0u32;
    while y0 < r.h {
        ctx.cancelled()?;
        let bh = block_rows.min(r.h - y0);
        let br = Region::on_grid(r.px, ix, iy + y0 as i64, r.w, bh);
        let mut blocks: Vec<Field> = outs
            .iter()
            .map(|o| Field::new(o.kind, br).with_unit(o.unit))
            .collect();
        let mut refs: Vec<&mut Field> = blocks.iter_mut().collect();
        par::for_rows_mut_n(&mut refs, |rows, bands| {
            for (k, y) in rows.enumerate() {
                let mut rs: Vec<&mut [f32]> = bands
                    .iter_mut()
                    .map(|b| &mut b[k * w..(k + 1) * w])
                    .collect();
                row(y0 + y, &mut rs);
            }
        });
        for (o, b) in outs.iter_mut().zip(&blocks) {
            o.paste(b)?;
        }
        y0 += bh;
        ctx.progress(y0 as f32 / r.h as f32);
    }
    ctx.cancelled()
}

/// The raster outputs of Route Grade, in the order `render_rows` fills them.
const RASTER_OUTPUTS: [(&str, FieldKind); 5] = [
    ("height", FieldKind::Height),
    ("surface", FieldKind::Mask),
    ("shoulder", FieldKind::Mask),
    ("cut", FieldKind::Mask),
    ("fill", FieldKind::Mask),
];

/// The warnings of a solved road: no whole-world height, no curve, and pin pairs too steep
/// for Max grade.
fn road_notes(road: &Road, coarse_missing: bool) -> Vec<String> {
    let mut notes = Vec::new();
    if coarse_missing {
        notes.push("Route Grade: no whole-world height, the road profile uses sea level".into());
    }
    if road.lines.is_empty() {
        notes.push(
            "Route Grade: the route has no curve with two knots, the height passes through"
                .to_string(),
        );
    }
    for l in &road.lines {
        for c in &l.profile.conflicts {
            notes.push(format!(
                "Route Grade: two knot elevations {:.0} m apart along the route need a grade of {:.1} %, more than Max grade",
                l.profile.s[c.to.max(c.from)] - l.profile.s[c.to.min(c.from)],
                c.grade * 100.0
            ));
        }
    }
    notes
}

/// Cut and fill volumes (m3) of the profiles at road width `width`, and the steepest grade.
fn road_stats(road: &Road, width: f64) -> (f64, f64, f64) {
    let (mut cut, mut fill, mut grade) = (0.0, 0.0, 0.0f64);
    for l in &road.lines {
        let (c, f) = l.profile.balance(width);
        cut += c;
        fill += f;
        grade = grade.max(l.profile.max_grade());
    }
    (cut, fill, grade)
}

/// The Route Grade node.
pub struct RouteGrade;

impl Node for RouteGrade {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = GradeSettings::from_params(ctx.p())?;
        let input = match ctx.field("height") {
            None => return Err(NodeError::MissingInput("height".into())),
            Some(f) if f.region == r => f.clone(),
            Some(f) => f.crop(&r)?,
        };
        let set = ctx
            .paths("route")
            .cloned()
            .ok_or_else(|| NodeError::MissingInput("route".into()))?;
        let coarse = ctx.coarse("height");
        let coarse_missing = coarse.is_none();
        let road = solve_road(&set, coarse, &s)?;
        ctx.cancelled()?;
        for n in road_notes(&road, coarse_missing) {
            ctx.warn(n);
        }
        let mut fields: Vec<Field> = RASTER_OUTPUTS
            .iter()
            .map(|&(_, k)| Field::new(k, r))
            .collect();
        {
            let mut refs: Vec<&mut Field> = fields.iter_mut().collect();
            let w = r.w as usize;
            let src = input.data();
            render_rows(ctx, r, &mut refs, |y, rows| {
                for x in 0..w {
                    let hin = src[y as usize * w + x];
                    let p = r.pixel_center(x as i64, y as i64);
                    let v = road.at(p, hin as f64, r.px);
                    rows[0][x] = if v.height == hin as f64 {
                        hin
                    } else {
                        v.height as f32
                    };
                    rows[1][x] = v.surface;
                    rows[2][x] = v.shoulder;
                    rows[3][x] = v.cut;
                    rows[4][x] = v.fill;
                }
            })?;
        }
        let (cut, fill, grade) = road_stats(&road, s.width);
        ctx.stat("profile_cut_m3", cut);
        ctx.stat("profile_fill_m3", fill);
        ctx.stat("max_grade_pct", grade * 100.0);
        if ctx.wants("route_out") {
            ctx.set("route_out", road.route_out());
        }
        for ((name, _), f) in RASTER_OUTPUTS.iter().zip(fields) {
            if ctx.wants(name) {
                ctx.set(name, f);
            }
        }
        Ok(())
    }

    fn run_action(&self, id: &str, ctx: &mut ActionCtx) -> Result<ActionResult, NodeError> {
        if id == crate::assist::ACTION_ID {
            crate::assist::run(ctx)
        } else {
            Err(NodeError::Contract(format!(
                "Route Grade has no action `{id}`"
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::world::WorldInfo;

    fn settings() -> GradeSettings {
        GradeSettings::from_params(&Params::defaults(PARAMS)).unwrap()
    }

    #[test]
    fn section_forms_road_cuts_and_fills() {
        let s = settings();
        // on the road: the formed crown
        let v = section(&s, 2.0, 100.0, 140.0, 1.0, true);
        assert!((v.height - (100.0 - 0.02 * 2.0)).abs() < 1e-12);
        assert_eq!(v.surface, 1.0);
        assert_eq!(v.cut, 1.0);
        // far beyond in a deep cut: the cut slope (45 degrees) from the ditch edge
        let e = s.edge();
        let ze = 100.0 - 0.02 * e;
        let v = section(&s, e + 2.0 + 10.0, 100.0, 500.0, 1.0, true);
        assert!((v.height - (ze + 10.0)).abs() < 1e-9, "{}", v.height);
        // the ditch bottom in a cut
        let v = section(&s, e + 1.0, 100.0, 500.0, 1.0, true);
        assert!((v.height - (ze - 0.6)).abs() < 1e-9);
        // fill: tan(34 deg) below the edge
        let v = section(&s, e + 10.0, 100.0, -50.0, 1.0, true);
        let k = fmath::tan64(fmath::to_radians64(34.0));
        assert!((v.height - (ze - 10.0 * k)).abs() < 1e-9);
        assert_eq!(v.fill, 1.0);
        // terrain between the two surfaces is kept
        let v = section(&s, e + 10.0, 100.0, ze + 1.0, 1.0, true);
        assert_eq!(v.height, ze + 1.0);
        // beyond the influence: the input
        assert_eq!(section(&s, 250.0, 100.0, 7.0, 1.0, true).height, 7.0);
        // no earthwork: the terrain, masks still drawn
        let v = section(&s, 1.0, 100.0, 7.0, 1.0, false);
        assert_eq!((v.height, v.surface), (7.0, 1.0));
    }

    fn line(pts: &[(f64, f64, Option<f32>)]) -> PathSet {
        PathSet {
            paths: vec![PathCurve {
                knots: pts
                    .iter()
                    .map(|&(x, y, e)| {
                        let mut k = Knot::at(DVec2::new(x, y));
                        k.elevation = e;
                        k
                    })
                    .collect(),
                closed: false,
                kind: CurveKind::Polyline,
            }],
        }
    }

    fn world() -> WorldInfo {
        WorldInfo {
            rect: terrane_core::region::DRect {
                min: DVec2::ZERO,
                max: DVec2::splat(2048.0),
            },
            ..WorldInfo::default()
        }
    }

    /// A tilted wavy terrain on `r`.
    fn terrain(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            (200.0 + 0.15 * p.x + 40.0 * fmath::sin64(p.y / 90.0) + 25.0 * fmath::cos64(p.x / 70.0))
                as f32
        })
    }

    fn run(set: &PathSet, params: &Params) -> MemBackend {
        let w = world();
        let r = w.grid_region(256);
        let coarse = terrain(w.grid_region(128));
        let mut b = MemBackend::new(&SPEC, r)
            .with_world(w)
            .with_params(params)
            .unwrap()
            .input("height", terrain(r))
            .input("route", set.clone())
            .coarse_input("height", coarse);
        b.run(&RouteGrade).unwrap();
        b
    }

    #[test]
    fn node_meets_grade_pins_and_leaves_far_terrain_alone() {
        let set = line(&[
            (200.0, 300.0, Some(300.0)),
            (900.0, 1100.0, None),
            (1800.0, 1500.0, Some(420.0)),
        ]);
        let params = Params::defaults(PARAMS).with("max_grade", ParamValue::Float(6.0));
        let b = run(&set, &params);
        let out = b.output_field("height").unwrap();
        let input = terrain(out.region);
        let s = GradeSettings::from_params(&Params::normalize(PARAMS, &params).unwrap()).unwrap();
        let road = solve_road(&set, Some(&terrain(world().grid_region(128))), &s).unwrap();
        // grade and pins of the solved profile
        let p = &road.lines[0].profile;
        assert!(p.max_grade() <= 0.06 * 1.001, "{}", p.max_grade());
        assert!((road.lines[0].profile.at(0.0) - 300.0).abs() < 0.01);
        let end = road.lines[0].line.length();
        assert!((road.lines[0].profile.at(end) - 420.0).abs() < 0.01);
        // outside max influence: bit for bit
        let mut outside = 0;
        for y in 0..out.h() {
            for x in 0..out.w() {
                let c = out.region.pixel_center(x as i64, y as i64);
                if road.hit(c).is_none_or(|h| h.dist >= s.max_influence) {
                    outside += 1;
                    assert_eq!(
                        out.get_clamped(x as i64, y as i64, 0).to_bits(),
                        input.get_clamped(x as i64, y as i64, 0).to_bits(),
                        "{x} {y}"
                    );
                }
            }
        }
        assert!(outside > 1000);
        // route_out carries the solved elevations; pins kept within 1 cm
        let Some(terrane_core::data::Data::Paths(ro)) = b.outputs().get("route_out") else {
            panic!("no route_out");
        };
        let k = &ro.paths[0].knots;
        assert!((k[0].elevation.unwrap() - 300.0).abs() < 0.01);
        assert!((k.last().unwrap().elevation.unwrap() - 420.0).abs() < 0.01);
        assert!(b.stats().iter().any(|(k, _)| *k == "max_grade_pct"));
    }

    #[test]
    fn rendered_centre_line_keeps_the_grade() {
        // a straight road along x at 8 m pixels; sample the output on the centre line
        let set = line(&[(100.0, 1028.0, None), (1950.0, 1028.0, None)]);
        let params = Params::defaults(PARAMS)
            .with("max_grade", ParamValue::Float(5.0))
            .with("crossfall", ParamValue::Float(0.0));
        let b = run(&set, &params);
        let out = b.output_field("height").unwrap();
        let y = 128; // centre 1028 m
        let mut prev: Option<f64> = None;
        for x in 20..240 {
            let v = out.get_clamped(x as i64, y, 0) as f64;
            if let Some(p) = prev {
                assert!(
                    ((v - p) / 8.0).abs() <= 0.05 * 1.001 + 1e-4,
                    "{x}: {}",
                    (v - p) / 8.0
                );
            }
            prev = Some(v);
        }
    }

    #[test]
    fn no_route_passes_through_and_missing_inputs_fail() {
        let b = run(&PathSet::default(), &Params::defaults(PARAMS));
        let out = b.output_field("height").unwrap();
        assert!(out.bits_eq(&terrain(out.region)));
        assert!(!b.warnings().is_empty());
        let w = world();
        let mut m = MemBackend::new(&SPEC, w.grid_region(64)).with_world(w);
        assert!(m.run(&RouteGrade).is_err());
    }

    #[test]
    fn no_earthwork_span_keeps_terrain() {
        let mut set = line(&[
            (200.0, 1000.0, None),
            (1000.0, 1000.0, None),
            (1800.0, 1000.0, None),
        ]);
        set.paths[0].knots[1].attrs[0] = 1.0;
        let s = settings();
        let road = solve_road(&set, Some(&terrain(world().grid_region(128))), &s).unwrap();
        let p = DVec2::new(1400.0, 1001.0);
        assert_eq!(road.at(p, 123.0, 8.0).height, 123.0);
        assert_eq!(road.at(p, 123.0, 1.0).surface, 1.0);
        let q = DVec2::new(600.0, 1001.0);
        assert_ne!(road.at(q, 123.0, 8.0).height, 123.0);
    }

    #[test]
    fn simplify_keeps_corners() {
        let pts: Vec<[f64; 3]> = (0..=20)
            .map(|i| [i as f64, 0.0, if i <= 10 { 0.0 } else { (i - 10) as f64 }])
            .collect();
        let mut keep = vec![false; pts.len()];
        keep[0] = true;
        keep[20] = true;
        simplify(&pts, 0, 20, 0.1, &mut keep);
        let k: Vec<usize> = (0..pts.len()).filter(|&i| keep[i]).collect();
        assert_eq!(k, vec![0, 10, 20]);
    }

    #[test]
    fn spacing_rules() {
        assert_eq!(station_spacing(16.0, 200.0, 1000.0), 16.0);
        assert_eq!(station_spacing(64.0, 200.0, 1000.0), 25.0);
        assert_eq!(station_spacing(0.25, 0.0, 1000.0), 1.0);
        assert_eq!(station_spacing(4.0, 3200.0, 1000.0), 50.0);
        assert_eq!(station_spacing(1.0, 0.0, 1.0e6), 5.0);
    }
}
