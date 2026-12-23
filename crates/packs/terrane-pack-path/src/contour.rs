//! `path.contour_surface`: a surface through curves of known elevation. Global.
//!
//! Method (after Hnaidi et al. 2010, "Feature based terrain generation using diffusion
//! equation"): the curves are constraints and the surface between them solves the Laplace
//! equation `Δh = 0`, so it is the smoothest surface through them.
//!
//! - `prepare` (at the simulation resolution S on the world plus 5 %): a pyramid of grids, each
//!   half the resolution of the one below, down to about 8 cells. On every level the cells whose
//!   centre lies within `0.71 px` of a curve are constrained to the curve's elevation there (the
//!   nearest curve point; knot elevations are interpolated along the curve). The coarsest level
//!   starts at the mean of its constraints and is relaxed to convergence; every finer level
//!   starts from the bilinear upsample of the level above and is relaxed by `iterations`
//!   Jacobi steps (more on coarser levels). This is a cascadic multigrid: the coarse levels carry
//!   the long-range shape, the fine levels the detail. The grid edge is a no-flux (Neumann)
//!   boundary. Jacobi steps read one grid and write another, so the result does not depend on the
//!   thread count.
//! - The tile phase samples the solution bilinearly at every pixel (a function of the world
//!   position only) and re-imposes the curves exactly: within one S pixel of a curve the height
//!   blends to the curve's elevation, `h = e + (v - e) * smoothstep(0, px_S, d)`.
//!
//! A knot without an elevation takes the elevations of its neighbours along the curve; a curve
//! with none takes `base_level + interval * (curve number)`. A single knot is a point
//! constraint (a peak or a pit).

use crate::common::{
    CurveIndex, Dense, FLATTEN_TOL_M, Hit, centre, densify_all, num, render_query, render_rows,
};
use std::sync::Arc;
use terrane_core::ctx::{EvalCtx, PrepareCtx};
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{GlobalState, Node, SimState};
use terrane_core::ops::fmath;
use terrane_core::ops::par;
use terrane_core::ops::resample::{Filter, resample, sample_bilinear};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::region::Region;
use terrane_core::spec::{
    InputSpec, Locality, NodeCost, NodeSpec, OutputSpec, Upsample, framework::SIM_RES,
};

/// A cell is constrained when its centre is within this many cell sizes of a curve.
pub const CONSTRAINT_REACH_PX: f64 = 0.71;
/// The pyramid stops at this edge length (cells).
pub const COARSEST_CELLS: u32 = 8;
/// Jacobi steps on the coarsest level: `COARSE_STEPS_PER_CELL * w * h`, at most
/// [`MAX_COARSE_STEPS`].
pub const COARSE_STEPS_PER_CELL: u32 = 8;
pub const MAX_COARSE_STEPS: u32 = 4000;

static PARAMS: &[ParamSpec] = &[
    num(
        "base_level",
        "Base level",
        (-10_000.0, 10_000.0),
        (0.0, 1000.0),
        0.0,
        Unit::Metres,
    )
    .help("Elevation of the first curve that has no knot elevations, in metres.")
    .mutation(0.2),
    num(
        "interval",
        "Interval",
        (-5000.0, 5000.0),
        (0.0, 300.0),
        100.0,
        Unit::Metres,
    )
    .help("Each further curve without knot elevations is this much higher, in metres.")
    .mutation(0.2),
    ParamSpec::new(
        "iterations",
        "Iterations",
        ParamKind::Int {
            min: 4,
            max: 1000,
            default: 30,
        },
    )
    .help("Smoothing steps per level. More steps give a smoother surface and take longer."),
    ParamSpec::new(
        SIM_RES,
        "Simulation resolution",
        ParamKind::Int {
            min: 0,
            max: 8192,
            default: 0,
        },
    )
    .help("Grid size of the solve across the world. 0 uses the project setting."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Builds the smoothest surface through contour curves. Give each curve's knots an \
           elevation, or let the curves rise by a fixed interval. A single knot makes a peak.",
    params: PARAMS,
    inputs: &[InputSpec::new("contours", "Contours", PortKind::Path)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height).upsample(Upsample::Smooth)],
    locality: Locality::Global {
        base_res: 256,
        default_res: 1024,
        max_res: 4096,
    },
    cost: NodeCost {
        ns_per_px: 6800.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 3,
    },
    ..NodeSpec::new("path.contour_surface", "Contour Surface", "path")
};

/// Contour Surface settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContourSettings {
    pub base_level: f64,
    pub interval: f64,
    pub iterations: u32,
}

impl ContourSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            base_level: p.float("base_level")?,
            interval: p.float("interval")?,
            iterations: p.int("iterations")?.clamp(4, 1000) as u32,
        })
    }
}

/// The `prepare` result: the solution at S and the curves for the exact re-imposition.
pub struct ContourState {
    pub solution: Arc<Field>,
    /// Curves with elevations, search radius = one S pixel. `None` without curves.
    pub index: Option<Arc<CurveIndex>>,
}

impl SimState for ContourState {
    fn bytes(&self) -> u64 {
        self.solution.bytes()
    }
}

/// The curves of `set` with an elevation at every vertex.
pub fn curves_with_elevations(set: &PathSet, s: &ContourSettings) -> Result<Vec<Dense>, NodeError> {
    let mut v = densify_all(set, FLATTEN_TOL_M)?;
    let mut free = 0u32;
    for d in v.iter_mut() {
        if d.elevation.is_none() {
            let e = (s.base_level + s.interval * free as f64) as f32;
            d.elevation = Some(vec![e; d.pts.len()]);
            free += 1;
        }
    }
    v.retain(|d| !d.pts.is_empty());
    Ok(v)
}

/// The constraint of every cell of `r`: the curve elevation, NaN where the cell is free.
fn constraints(curves: &[Dense], r: Region) -> Result<Field, NodeError> {
    let ix = CurveIndex::new(curves.to_vec(), CONSTRAINT_REACH_PX * r.px)?;
    let blocks = ix.blocks(&r);
    let mut val = Field::filled(FieldKind::Height, r, f32::NAN);
    let w = r.w as usize;
    par::for_rows_mut(&mut val, |rows, band| {
        for (k, y) in rows.enumerate() {
            for x in 0..w {
                if !blocks.may_hit(x as u32, y) {
                    continue;
                }
                let hit = ix.nearest_in(&blocks, x as u32, y, centre(&r, x as u32, y));
                if let Some(e) = hit.and_then(|h| ix.knot(&h).elevation) {
                    band[k * w + x] = e;
                }
            }
        }
    });
    Ok(val)
}

/// One Jacobi step from `cur` into `next`: constrained cells (`val` not NaN) keep their value,
/// every other cell becomes the mean of its neighbours inside the grid (no flux across the edge).
fn jacobi(cur: &Field, next: &mut Field, val: &Field) {
    let (w, h) = (cur.w() as usize, cur.h() as usize);
    let (c, v) = (cur.data(), val.data());
    par::for_rows_mut(next, |rows, band| {
        for (k, y) in rows.enumerate() {
            let y = y as usize;
            let row = y * w;
            let up = (y > 0).then(|| &c[row - w..row]);
            let down = (y + 1 < h).then(|| &c[row + w..row + 2 * w]);
            let mid = &c[row..row + w];
            let vr = &v[row..row + w];
            let out = &mut band[k * w..(k + 1) * w];
            for x in 0..w {
                if !vr[x].is_nan() {
                    out[x] = vr[x];
                    continue;
                }
                let (mut s, mut n) = (0.0f32, 0.0f32);
                if x > 0 {
                    s += mid[x - 1];
                    n += 1.0;
                }
                if x + 1 < w {
                    s += mid[x + 1];
                    n += 1.0;
                }
                if let Some(u) = up {
                    s += u[x];
                    n += 1.0;
                }
                if let Some(d) = down {
                    s += d[x];
                    n += 1.0;
                }
                out[x] = if n > 0.0 { s / n } else { mid[x] };
            }
        }
    });
}

/// `steps` Jacobi steps on `h`; checks `cancelled` before every step.
fn relax(
    h: &mut Field,
    val: &Field,
    steps: u32,
    cancelled: &mut impl FnMut() -> Result<(), NodeError>,
) -> Result<(), NodeError> {
    let mut next = h.clone();
    for _ in 0..steps {
        cancelled()?;
        jacobi(h, &mut next, val);
        std::mem::swap(h, &mut next);
    }
    Ok(())
}

/// Solves the Laplace equation through `curves` on `r` (cascadic multigrid). `fallback` fills a
/// grid without any constraint.
pub fn solve(
    curves: &[Dense],
    r: Region,
    iterations: u32,
    fallback: f32,
    mut cancelled: impl FnMut() -> Result<(), NodeError>,
) -> Result<Field, NodeError> {
    if curves.is_empty() {
        return Ok(Field::filled(FieldKind::Height, r, fallback));
    }
    let mut levels = vec![r];
    while levels.len() < 16 {
        let last = levels[levels.len() - 1];
        if last.w.min(last.h) <= COARSEST_CELLS {
            break;
        }
        levels.push(last.coarsen(2));
    }
    let mut h: Option<Field> = None;
    for (k, lr) in levels.iter().enumerate().rev() {
        cancelled()?;
        let val = constraints(curves, *lr)?;
        let mut cur = match h.take() {
            None => {
                let (mut sum, mut n) = (0.0f64, 0u64);
                for v in val.data().iter().filter(|v| !v.is_nan()) {
                    sum += *v as f64;
                    n += 1;
                }
                let start = if n > 0 {
                    (sum / n as f64) as f32
                } else {
                    fallback
                };
                Field::filled(FieldKind::Height, *lr, start)
            }
            Some(coarse) => resample(&coarse, *lr, Filter::Bilinear),
        };
        for (c, v) in cur.data_mut().iter_mut().zip(val.data()) {
            if !v.is_nan() {
                *c = *v;
            }
        }
        let steps = if k == levels.len() - 1 {
            (COARSE_STEPS_PER_CELL * lr.w * lr.h).clamp(iterations, MAX_COARSE_STEPS)
        } else {
            iterations
                .saturating_mul(1 << k.min(4))
                .min(MAX_COARSE_STEPS)
        };
        relax(&mut cur, &val, steps, &mut cancelled)?;
        h = Some(cur);
    }
    h.ok_or_else(|| NodeError::Failed("contour solve: no level".into()))
}

/// The height at world point `p` from the solution and the exact curves.
pub fn value(st: &ContourState, p: glam::DVec2) -> f32 {
    let hit = st.index.as_ref().and_then(|ix| ix.nearest(p));
    value_from(st, p, hit)
}

/// The height at `p` given the nearest curve point within one S pixel.
pub fn value_from(st: &ContourState, p: glam::DVec2, hit: Option<Hit>) -> f32 {
    let v = sample_bilinear(&st.solution, p, 0);
    let c = match (&st.index, hit) {
        (Some(ix), Some(h)) => ix.knot(&h).elevation.map(|e| (h.near.dist, e)),
        _ => None,
    };
    match c {
        Some((d, e)) => {
            let band = st.solution.region.px;
            let t = fmath::smoothstep(0.0, band as f32, d as f32);
            e + (v - e) * t
        }
        None => v,
    }
}

/// The Contour Surface node.
pub struct ContourSurface;

impl Node for ContourSurface {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn prepare(&self, ctx: &mut PrepareCtx) -> Result<GlobalState, NodeError> {
        let s = ContourSettings::from_params(ctx.p())?;
        let r = ctx.region();
        let set = ctx
            .paths("contours")
            .ok_or_else(|| NodeError::MissingInput("contours".into()))?;
        let curves = curves_with_elevations(set, &s)?;
        if curves.is_empty() {
            ctx.warn("Contour Surface: no curve, the surface is flat at Base level".into());
        }
        let total = (s.iterations * 4) as f32;
        let mut n = 0u32;
        let solution = solve(&curves, r, s.iterations, s.base_level as f32, || {
            n += 1;
            ctx.progress((n as f32 / total).min(1.0));
            ctx.cancelled()
        })?;
        let index = if curves.is_empty() {
            None
        } else {
            Some(Arc::new(CurveIndex::new(curves, r.px)?))
        };
        Ok(GlobalState::new(ContourState {
            solution: Arc::new(solution),
            index,
        }))
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let st = ctx
            .global::<ContourState>()
            .ok_or_else(|| NodeError::Contract("path.contour_surface: no prepare state".into()))?;
        let st = ContourState {
            solution: st.solution.clone(),
            index: st.index.clone(),
        };
        let mut height = Field::new(FieldKind::Height, r);
        match st.index.clone() {
            Some(ix) => render_query(ctx, r, &ix, &mut [&mut height], |x, _, p, q, rows| {
                rows[0][x] = value_from(&st, p, q.hit);
            })?,
            None => render_rows(ctx, r, &mut [&mut height], |y, rows| {
                for (x, v) in rows[0].iter_mut().enumerate() {
                    *v = sample_bilinear(&st.solution, centre(&r, x as u32, y), 0);
                }
            })?,
        }
        ctx.set("height", height);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use terrane_core::ctx::MemBackend;
    use terrane_core::ops::fmath;
    use terrane_core::params::ParamValue;
    use terrane_core::paths::{CurveKind, Knot, PathCurve};

    fn never() -> Result<(), NodeError> {
        Ok(())
    }

    fn circle(c: DVec2, rad: f64, elev: Option<f32>, n: usize) -> PathCurve {
        PathCurve {
            knots: (0..n)
                .map(|i| {
                    let (s, co) = fmath::sin_cos64(std::f64::consts::TAU * i as f64 / n as f64);
                    let mut k = Knot::at(c + DVec2::new(co, s) * rad);
                    k.elevation = elev;
                    k
                })
                .collect(),
            closed: true,
            kind: CurveKind::Polyline,
        }
    }

    /// Definition of done: a cone rebuilt from its circular contours within 2 % of its height.
    #[test]
    fn cone_from_circular_contours_within_two_percent() {
        let c = DVec2::new(5000.0, 5000.0);
        let (radius, height) = (4000.0, 1000.0);
        let rings = 20;
        let mut set = PathSet::default();
        for k in 1..=rings {
            let rad = radius * k as f64 / rings as f64;
            let e = height * (1.0 - rad / radius);
            set.paths.push(circle(c, rad, Some(e as f32), 128));
        }
        // the summit: a single knot
        let mut top = Knot::at(c);
        top.elevation = Some(height as f32);
        set.paths.push(PathCurve {
            knots: vec![top],
            closed: false,
            kind: CurveKind::Polyline,
        });
        let s = ContourSettings {
            base_level: 0.0,
            interval: 0.0,
            iterations: 30,
        };
        let curves = curves_with_elevations(&set, &s).unwrap();
        let r = Region::on_grid(40.0, -6, -6, 262, 262); // 10 km plus margin at 40 m
        let sol = solve(&curves, r, s.iterations, 0.0, never).unwrap();
        let st = ContourState {
            solution: Arc::new(sol),
            index: Some(Arc::new(CurveIndex::new(curves, r.px).unwrap())),
        };
        let (mut worst, mut sum2, mut n) = (0.0f64, 0.0f64, 0u64);
        let out = Region::on_grid(20.0, 0, 0, 500, 500);
        for y in 0..out.h {
            for x in 0..out.w {
                let p = centre(&out, x, y);
                let d = p.distance(c);
                let want = (height * (1.0 - d / radius)).max(0.0);
                let got = value(&st, p) as f64;
                let e = (got - want).abs();
                if d < radius {
                    worst = worst.max(e);
                    sum2 += e * e;
                    n += 1;
                }
            }
        }
        let rms = (sum2 / n as f64).sqrt();
        eprintln!("cone: max {worst:.2} m, rms {rms:.2} m");
        assert!(worst < 0.02 * height, "max error {worst} m");
        assert!(rms < 0.01 * height, "rms {rms} m");
        // outside the last ring the surface stays at the ring's level
        assert!((value(&st, DVec2::new(9800.0, 9800.0)) as f64).abs() < 0.02 * height);
    }

    #[test]
    fn two_lines_give_a_linear_ramp() {
        // two straight contours across a strip: the solution between them is a plane
        let line = |x: f64, e: f32| PathCurve {
            knots: vec![
                Knot {
                    elevation: Some(e),
                    ..Knot::at(DVec2::new(x, -500.0))
                },
                Knot {
                    elevation: Some(e),
                    ..Knot::at(DVec2::new(x, 1500.0))
                },
            ],
            closed: false,
            kind: CurveKind::Polyline,
        };
        let set = PathSet {
            paths: vec![line(0.0, 0.0), line(1000.0, 500.0)],
        };
        let s = ContourSettings {
            base_level: 0.0,
            interval: 0.0,
            iterations: 200,
        };
        let curves = curves_with_elevations(&set, &s).unwrap();
        let r = Region::on_grid(10.0, 0, 0, 100, 100);
        let sol = solve(&curves, r, s.iterations, 0.0, never).unwrap();
        // the constrained cells are the pixel columns 0 and 99 (centres at 5 m and 995 m), so
        // the discrete solution is the plane through them; within 1 % of the range
        for x in [10u32, 30, 50, 70, 90] {
            let want = ((x as f32 + 0.5) * 10.0 - 5.0) * 500.0 / 990.0;
            let got = sol.get(x, 50, 0).unwrap();
            assert!((got - want).abs() < 5.0, "x {x}: {got} vs {want}");
        }
    }

    #[test]
    fn missing_elevations_use_base_and_interval() {
        let set = PathSet {
            paths: vec![
                circle(DVec2::ZERO, 10.0, None, 8),
                circle(DVec2::ZERO, 20.0, Some(7.0), 8),
                circle(DVec2::ZERO, 30.0, None, 8),
            ],
        };
        let s = ContourSettings {
            base_level: 100.0,
            interval: 50.0,
            iterations: 10,
        };
        let c = curves_with_elevations(&set, &s).unwrap();
        assert_eq!(c[0].elevation.as_ref().unwrap()[0], 100.0);
        assert_eq!(c[1].elevation.as_ref().unwrap()[0], 7.0);
        assert_eq!(c[2].elevation.as_ref().unwrap()[0], 150.0);
        // no curve: flat at the fallback
        let f = solve(&[], Region::on_grid(1.0, 0, 0, 4, 4), 10, 3.0, never).unwrap();
        assert!(f.data().iter().all(|v| *v == 3.0));
    }

    #[test]
    fn cancel_is_checked_and_prepare_then_tiles_agree() {
        let set = PathSet {
            paths: vec![
                circle(DVec2::new(320.0, 320.0), 200.0, Some(0.0), 16),
                circle(DVec2::new(320.0, 320.0), 50.0, Some(300.0), 16),
            ],
        };
        let curves = curves_with_elevations(
            &set,
            &ContourSettings {
                base_level: 0.0,
                interval: 0.0,
                iterations: 10,
            },
        )
        .unwrap();
        let mut calls = 0;
        let res = solve(
            &curves,
            Region::on_grid(10.0, 0, 0, 64, 64),
            10,
            0.0,
            || {
                calls += 1;
                if calls == 5 {
                    Err(NodeError::Cancelled)
                } else {
                    Ok(())
                }
            },
        );
        assert!(matches!(res, Err(NodeError::Cancelled)));

        let p = Params::defaults(PARAMS).with("iterations", ParamValue::Int(20));
        let s = Region::on_grid(10.0, -4, -4, 72, 72);
        let mut b = MemBackend::new(&SPEC, s)
            .with_params(&p)
            .unwrap()
            .input("contours", set.clone());
        let g = b.run_prepare(&ContourSurface).unwrap();
        let run = |r: Region| {
            let mut b = MemBackend::new(&SPEC, r)
                .with_params(&p)
                .unwrap()
                .input("contours", set.clone())
                .global(g.clone());
            b.run(&ContourSurface).unwrap();
            b.output_field("height").unwrap().as_ref().clone()
        };
        let whole = run(Region::on_grid(5.0, 0, 0, 128, 128));
        let t = Region::on_grid(5.0, 37, 11, 50, 61);
        assert!(run(t).bits_eq(&whole.crop(&t).unwrap()));
        // the inner ring is exact
        let v = whole.get(64, 64 - 10, 0).unwrap(); // (322.5, 272.5): about 50 m from the centre
        assert!(v > 250.0, "{v}");
    }
}
