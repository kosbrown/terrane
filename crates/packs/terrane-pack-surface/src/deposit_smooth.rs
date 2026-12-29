//! `surface.deposit_smooth`: Deposit Smooth. Flux-form, slope-limited diffusion that
//! conserves volume by construction (plan 3.6).
//!
//! # Method
//!
//! Material moves between 4-neighbours with the flux `D * g(s) * (h_j - h_i)` per step
//! (`D = 0.2`, stable below 0.25), where `s = |h_j - h_i| / px` is the slope of the edge and
//! `g = 1 - smoothstep(tan(limit - 10 deg), tan(limit), s)`: gentle ground is smoothed, ground
//! steeper than `slope_limit` keeps its shape. The flux of an edge is computed the same way from
//! both sides, so every step only moves material: the sum is kept up to float rounding (no
//! flux leaves the working area).
//!
//! To reach `radius` metres at any pixel size the diffusion runs on a world-aligned pyramid
//! (box averages, factor 2): on the coarsest level `k` (the first with
//! `radius / (px 2^k) <= 2`) up to 10 steps, then on each finer level 3 steps after adding the
//! coarser level's change, brought down by the conservative bilinear 2x upsampling of cell
//! values (weights 9, 3, 3, 1 / 16, edge cells reflected). Every level is aligned on the world
//! grid (the node's working area is aligned to `2^k`), so tiles give the same result. The
//! margin read around the request covers how far the area's edge can reach in (about seven
//! times the radius).
//!
//! The change also goes through the volume rule ([`crate::rule`]), which keeps the mask and
//! the limits exact.

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, Node};
use terrane_core::ops::{fmath, par, pyramid};
use terrane_core::params::{ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::{COMMON, Cancel, cost, crop, metres_log, number};
use crate::rule::{self, SurfaceOp};

/// Diffusion coefficient per step.
pub const D: f32 = 0.2;
/// Steps on the finer levels.
pub const FINE_STEPS: u32 = 3;
/// Most steps on the coarsest level.
pub const TOP_STEPS: u32 = 10;
/// Most pyramid levels above the request.
pub const MAX_LEVELS: u32 = 12;
/// Largest margin of the working area around the request, in request pixels (see
/// [`Levels::new`]). 4096 keeps a 1024 px tile's working area below about 9,300 px a side.
pub const MAX_MARGIN_PX: u32 = 4096;

static PARAMS: &[ParamSpec] = &[
    metres_log("radius", "Radius", (0.5, 5000.0), (5.0, 500.0), 40.0)
        .group("Smoothing")
        .mutation(0.2)
        .help("How far material spreads, in metres. Bumps and hollows smaller than this are smoothed."),
    number(
        "slope_limit",
        "Slope limit",
        (1.0, 89.0),
        (10.0, 60.0),
        32.0,
        Unit::Degrees,
    )
    .group("Smoothing")
    .mutation(0.2)
    .help("Ground steeper than this keeps its shape; gentler ground is smoothed. A large Radius also changes steeper ground."),
    COMMON[0],
    COMMON[1],
    COMMON[2],
    COMMON[3],
    COMMON[4],
    COMMON[5],
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Lets loose material settle: bumps flow into hollows on gentle ground, steep rock keeps its shape. Material only moves, so the volume stays the same.",
    params: PARAMS,
    inputs: crate::common::INPUTS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: cost(450.0), // Q1b: measured, docs/perf/final/node-costs.json
    // 2: the working area is bounded (MAX_MARGIN_PX); the M2 contract verifier.
    impl_version: 2,
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("surface.deposit_smooth", "Deposit Smooth", "surface")
};

/// The Deposit Smooth operation.
#[derive(Clone, Debug)]
pub struct SmoothOp {
    pub radius: f64,
    /// Edge slopes (rise over run) where the flux starts to fade and where it is 0.
    pub limit: [f32; 2],
}

/// The pyramid plan of one pixel size: the coarsest level and the steps per level
/// (`steps[l]` for level `l`, 0 = the request's pixel size).
#[derive(Clone, Debug, PartialEq)]
pub struct Levels {
    pub top: u32,
    pub steps: Vec<u32>,
}

impl Levels {
    /// The plan for `radius` metres at pixel size `px`.
    pub fn new(radius: f64, px: f64) -> Self {
        let mut top = 0u32;
        while top < MAX_LEVELS && radius / (px * f64::from(1u32 << top)) > 2.0 {
            top += 1;
        }
        let ratio = radius / (px * f64::from(1u32 << top));
        let n_top = (10.0 * (ratio / 2.0) * (ratio / 2.0)).round();
        let n_top = if n_top.is_finite() {
            (n_top as u32).min(TOP_STEPS)
        } else {
            0
        };
        let mut steps = vec![FINE_STEPS; top as usize + 1];
        steps[top as usize] = n_top;
        let mut l = Self { top, steps };
        // Bound the working area: a large radius at a fine pixel size would read (and copy)
        // a margin of about seven radii in request pixels, gigabytes per tile at a 256K grid
        // or with a radius of kilometres at a 4K build. Above MAX_MARGIN_PX the pyramid gets
        // fewer levels, with the most steps on its top: the spread is then shorter than the
        // radius (about MAX_MARGIN_PX / 7 pixels), but the node keeps working.
        while l.top > 0 && l.margin() > MAX_MARGIN_PX {
            l.top -= 1;
            l.steps.truncate(l.top as usize + 1);
            l.steps[l.top as usize] = TOP_STEPS;
        }
        l
    }

    /// Pixels (at level 0) the working area must reach beyond the request so that the edge of
    /// the area does not show inside it.
    pub fn margin(&self) -> u32 {
        let mut c = self.steps[self.top as usize];
        for l in (0..self.top as usize).rev() {
            c = 2 * (c + 1) + self.steps[l];
        }
        c + 1
    }

    /// The alignment of the working area.
    pub fn align(&self) -> u32 {
        1 << self.top
    }
}

impl SmoothOp {
    /// Read the parameters.
    pub fn new(p: &Params) -> Result<Self, NodeError> {
        let radius = p.float("radius")?;
        if !(radius.is_finite() && radius > 0.0) {
            return Err(NodeError::bad_param("radius", "must be positive"));
        }
        let lim = p.float32("slope_limit")?.clamp(1.0, 89.0);
        let t = |deg: f32| {
            let (s, c) = fmath::sin_cos(fmath::to_radians(deg.max(0.0)));
            s / c
        };
        Ok(Self {
            radius,
            limit: [t(lim - 10.0), t(lim)],
        })
    }

    /// The smoothing on a working area `w` (aligned to `2^levels.top`); the result has the sum
    /// of `w` up to float rounding.
    pub fn smooth_area(
        &self,
        w: &Field,
        levels: &Levels,
        cancel: &Cancel,
    ) -> Result<Field, NodeError> {
        let mut lv = vec![w.clone()];
        for l in 1..=levels.top as usize {
            let next = pyramid::downsample(&lv[l - 1], 2)?;
            lv.push(next);
        }
        let top = levels.top as usize;
        let mut cur = self.diffuse(&lv[top], levels.steps[top], cancel)?;
        for l in (0..top).rev() {
            let delta = sub(&cur, &lv[l + 1]);
            let up = upsample2(&delta);
            cur = self.diffuse(&add(&lv[l], &up), levels.steps[l], cancel)?;
        }
        Ok(cur)
    }

    /// `n` steps of the flux-form diffusion on the whole field (no flux across its edge).
    pub fn diffuse(&self, f: &Field, n: u32, cancel: &Cancel) -> Result<Field, NodeError> {
        let mut cur = f.clone();
        let w = f.region.w as usize;
        let h = f.region.h as usize;
        let px = f.region.px as f32;
        let [lo, hi] = self.limit;
        for _ in 0..n {
            cancel.check()?;
            let prev = cur.clone();
            let src = prev.data();
            par::for_rows_mut(&mut cur, |rows, band| {
                for (k, y) in rows.enumerate() {
                    let y = y as usize;
                    for x in 0..w {
                        let i = y * w + x;
                        let v = src[i];
                        let mut acc = 0.0f32;
                        let mut edge = |j: usize| {
                            let dh = src[j] - v;
                            let s = dh.abs() / px;
                            let g = 1.0 - fmath::smoothstep(lo, hi, s);
                            acc += D * g * dh;
                        };
                        if x > 0 {
                            edge(i - 1);
                        }
                        if x + 1 < w {
                            edge(i + 1);
                        }
                        if y > 0 {
                            edge(i - w);
                        }
                        if y + 1 < h {
                            edge(i + w);
                        }
                        band[k * w + x] = v + acc;
                    }
                }
            });
        }
        Ok(cur)
    }
}

fn zip(a: &Field, b: &Field, f: impl Fn(f32, f32) -> f32) -> Field {
    let mut o = a.clone();
    for (v, &x) in o.data_mut().iter_mut().zip(b.data()) {
        *v = f(*v, x);
    }
    o
}

fn sub(a: &Field, b: &Field) -> Field {
    zip(a, b, |x, y| x - y)
}

fn add(a: &Field, b: &Field) -> Field {
    zip(a, b, |x, y| x + y)
}

/// Conservative bilinear 2x upsampling of cell values (weights 9, 3, 3, 1 over 16; neighbours
/// outside the field are the cell itself, which keeps the sum).
pub fn upsample2(c: &Field) -> Field {
    let dst = c.region.refine(2);
    let mut o = Field::new(c.kind, dst);
    let cw = c.region.w as i64;
    let ch = c.region.h as i64;
    let dw = dst.w as usize;
    let s = c.data();
    let at = |x: i64, y: i64| s[(y.clamp(0, ch - 1) * cw + x.clamp(0, cw - 1)) as usize];
    par::for_rows_mut(&mut o, |rows, band| {
        for (k, y) in rows.enumerate() {
            let cy = y as i64 / 2;
            let dy = if y % 2 == 0 { -1 } else { 1 };
            for x in 0..dw {
                let cx = x as i64 / 2;
                let dx = if x % 2 == 0 { -1 } else { 1 };
                band[k * dw + x] = (9.0 * at(cx, cy)
                    + 3.0 * at(cx + dx, cy)
                    + 3.0 * at(cx, cy + dy)
                    + at(cx + dx, cy + dy))
                    / 16.0;
            }
        }
    });
    o
}

impl SurfaceOp for SmoothOp {
    fn halo_px(&self, px: f64) -> u32 {
        let l = Levels::new(self.radius, px);
        l.margin() + l.align()
    }

    fn candidate(
        &self,
        h: &Field,
        r: Region,
        _detail_px: f64,
        cancel: &Cancel,
    ) -> Result<Field, NodeError> {
        let levels = Levels::new(self.radius, r.px);
        let area = r.expand_px(levels.margin()).align_to(levels.align());
        let w = crop(h, &area)?;
        let s = self.smooth_area(&w, &levels, cancel)?;
        Ok(crop(&s, &r)?.with_unit(Unit::Metres))
    }
}

/// The Deposit Smooth node.
pub struct DepositSmooth;

fn chain(p: &Params) -> Result<rule::Chain, NodeError> {
    rule::single(Box::new(SmoothOp::new(p)?), p)
}

impl Node for DepositSmooth {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        rule::input_plan(chain(p), out)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let c = chain(ctx.p())?;
        let (out, _) = rule::eval_node(ctx, &c)?;
        ctx.set("height", out);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        ConformanceCfg {
            volume: true,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;

    fn sum(f: &Field) -> f64 {
        f.data().iter().map(|&v| v as f64).sum()
    }

    fn bumpy(r: Region) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let h = ((x * 7919 + y * 104_729) % 97) as f32 * 0.003;
            100.0 + 0.05 * x as f32 + h
        })
    }

    #[test]
    fn levels_reach_the_radius() {
        let l = Levels::new(40.0, 1.0);
        assert_eq!(l.top, 5);
        assert_eq!(l.steps.len(), 6);
        assert!(l.margin() > 40);
        let l = Levels::new(10.0, 16.0);
        assert_eq!((l.top, l.steps[0]), (0, 1));
        assert_eq!(Levels::new(1.0, 100.0).steps[0], 0);
    }

    #[test]
    fn working_area_is_bounded_at_fine_pixel_sizes() {
        // radius 40 m at the far corner of a 256K grid of a 5 km world (0.02 m pixels) asked
        // for a margin of about 16,000 px (a 4.3 GB working area) and aborted the process
        // (found by the M2 contract verifier).
        for (radius, px) in [(40.0, 5120.0 / 262_144.0), (5000.0, 4.0), (5000.0, 1e-3)] {
            let l = Levels::new(radius, px);
            assert!(
                l.margin() <= MAX_MARGIN_PX,
                "{radius} m at {px} m: {}",
                l.margin()
            );
            assert_eq!(l.steps.len(), l.top as usize + 1);
            assert!(l.top >= 6, "{radius} m at {px} m: top {}", l.top);
        }
        // below the bound nothing changes
        let l = Levels::new(40.0, 1.0);
        assert_eq!((l.top, l.steps.len()), (5, 6));
    }

    #[test]
    fn diffusion_and_pyramid_conserve_volume() {
        let p = Params::defaults(PARAMS).with("radius", ParamValue::Float(12.0));
        let o = SmoothOp::new(&p).unwrap();
        let r = Region::on_grid(1.0, 0, 0, 64, 64);
        let f = bumpy(r);
        let d = o.diffuse(&f, 20, &Cancel::default()).unwrap();
        let rel = (sum(&d) - sum(&f)).abs() / sum(&f);
        assert!(rel < 1e-6, "{rel}");
        let l = Levels::new(12.0, 1.0);
        let s = o.smooth_area(&f, &l, &Cancel::default()).unwrap();
        let rel = (sum(&s) - sum(&f)).abs() / sum(&f);
        assert!(rel < 1e-6, "{rel}");
        // it smooths: the Laplacian roughness drops
        let rough = |g: &Field| {
            let mut a = 0.0f64;
            for y in 1..63 {
                for x in 1..63 {
                    let v = |dx: i64, dy: i64| {
                        g.get((x + dx) as u32, (y + dy) as u32, 0).unwrap() as f64
                    };
                    a += (v(1, 0) + v(-1, 0) + v(0, 1) + v(0, -1) - 4.0 * v(0, 0)).abs();
                }
            }
            a
        };
        assert!(rough(&s) < 0.3 * rough(&f));
    }

    #[test]
    fn steep_ground_keeps_its_shape() {
        let p = Params::defaults(PARAMS).with("slope_limit", ParamValue::Float(20.0));
        let o = SmoothOp::new(&p).unwrap();
        let r = Region::on_grid(1.0, 0, 0, 16, 16);
        // a 1:1 staircase in x: every edge is at 45 degrees or more
        let f = Field::from_fn(FieldKind::Height, r, |x, _, _| 2.0 * x as f32);
        let d = o.diffuse(&f, 10, &Cancel::default()).unwrap();
        assert!(d.bits_eq(&f));
    }

    #[test]
    fn upsampling_keeps_the_sum() {
        let r = Region::on_grid(2.0, 3, -2, 5, 4);
        let c = Field::from_fn(FieldKind::Height, r, |x, y, _| (x * x + 3 * y) as f32);
        let u = upsample2(&c);
        assert_eq!(u.region, r.refine(2));
        assert!((sum(&u) - 4.0 * sum(&c)).abs() < 1e-3);
    }
}
