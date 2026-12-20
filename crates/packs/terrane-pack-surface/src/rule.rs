//! The volume rule for chains of surface operations (plan 3.6, `ops::volume`).
//!
//! A surface node is a [`Chain`] of one [`Stage`]; Surface Style is a chain of two or three.
//! Every stage proposes a candidate `F(h)` ([`SurfaceOp::candidate`]) and applies
//!
//! ```text
//! d   = mask * strength * range_weight * (F(h) - h)       (ops::volume::masked_delta)
//! out = h + d - LP_keep(d)                               (ops::volume::preserve / preserve_lod)
//! ```
//!
//! `range_weight` is the product of the slope and altitude band weights
//! (`ops::volume::range_weight`) of the stage input. The low-pass of `d` takes the exact path
//! (Gaussian, halo 3 sigma) while `keep / px <= 48` and the coarse path above it: the stage's
//! change is then computed again over the coarse region of `ops::volume::plan` (level `lod`),
//! from the stage input at the level `lod - 2` (or the request's level when `lod < 2`), with
//! the anti-aliasing of that level (so patterns finer than its pixels count with their mean),
//! box-averaged onto level `lod` ([`SUPERSAMPLE`]), and `LP` is taken there.
//!
//! On the coarse level the chain before a stage runs as it would run as separate nodes at that
//! pixel size, so a chain gives the same bits as its stages wired as nodes (the Expand action of
//! Surface Style relies on this). [`plan`] lists the input regions a chain reads (at most two
//! pixel sizes per input: the request's and the coarse level's); [`run`] evaluates it from a
//! [`Source`] holding exactly those regions.

use std::sync::Arc;
use terrane_core::ctx::EvalCtx;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{InputPlan, InputRequest};
use terrane_core::ops::blur::LowPassPlan;
use terrane_core::ops::{fmath, par, pyramid, volume};
use terrane_core::params::Params;
use terrane_core::region::Region;

use crate::common::{Cancel, Common, crop, grad_at, offset_in};

/// One surface operation: the candidate `F(h)` of a stage.
pub trait SurfaceOp: Send + Sync {
    /// Pixels of input the candidate reads around its region at pixel size `px` (0 for a
    /// pointwise candidate). The stage always reads at least one more pixel for the slope.
    fn halo_px(&self, px: f64) -> u32;

    /// The candidate on `r`. `h` covers `r` grown by `max(1, halo_px(r.px))`. `detail_px` is
    /// the pixel size that sets the finest detail (the request's pixel size, also on the coarse
    /// level of the volume rule).
    fn candidate(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<Field, NodeError>;
}

/// A stage: an operation and its volume and limit settings.
pub struct Stage {
    pub op: Box<dyn SurfaceOp>,
    pub common: Common,
}

impl Stage {
    /// The input halo of this stage at pixel size `px`: the candidate's halo, at least 1 (slope).
    pub fn reach(&self, px: f64) -> u32 {
        self.op.halo_px(px).max(1)
    }
}

/// Stages applied in order. Every stage uses the same keep scale (`keep_m`, metres).
pub struct Chain {
    pub stages: Vec<Stage>,
    pub keep_m: f64,
}

/// The regions of the output of stage `k - 1` (of the source for `k = 1`) that stage `k`
/// (counted from 1) reads to give `out`, and the mask regions it reads.
fn stage_needs(c: &Chain, k: usize, out: Region) -> (Vec<Region>, Vec<Region>) {
    let s = &c.stages[k - 1];
    match volume::plan(c.keep_m, out) {
        LowPassPlan::Exact { region, .. } => {
            (vec![region.expand_px(s.reach(out.px))], vec![region])
        }
        LowPassPlan::Lod { lod, region } => {
            let rs = supersampled(region, lod);
            (
                vec![out.expand_px(s.reach(out.px)), rs.expand_px(s.reach(rs.px))],
                vec![out, rs],
            )
        }
    }
}

/// The regions on which each stage of the first `n` is evaluated to give `out`: entry `k` holds
/// the regions of the output of stage `k` (entry 0: of the source), one bounding region per
/// pixel size, so each is computed once however many later regions read it (the same regions
/// as the stages wired as separate nodes, cropped: every stage is crop-invariant). Also the mask
/// regions of all stages, merged the same way.
fn levels(c: &Chain, n: usize, out: Region) -> (Vec<Vec<Region>>, Vec<Region>) {
    let mut lv = vec![Vec::new(); n + 1];
    lv[n] = vec![out];
    let mut masks = Vec::new();
    for k in (1..=n).rev() {
        let mut need = Vec::new();
        for r in &lv[k] {
            let (h, m) = stage_needs(c, k, *r);
            need.extend(h);
            masks.extend(m);
        }
        lv[k - 1] = merge(&need, out.px);
    }
    (lv, merge(&masks, out.px))
}

/// Levels of supersampling of the coarse change: `d_c` is computed `2^SUPERSAMPLE` times finer
/// than the coarse level (never finer than the request) and box-averaged onto it, so a pattern
/// near the coarse pixel size does not alias into its mean.
pub const SUPERSAMPLE: u32 = 2;

/// The region on which the coarse change of a plan at level `lod` with region `region` is
/// computed.
pub fn supersampled(region: Region, lod: u32) -> Region {
    region.refine(1 << SUPERSAMPLE.min(lod))
}

/// The bounding region of two regions on the same grid.
pub fn union(a: Region, b: Region) -> Region {
    let [ax, ay] = a.world_px();
    let [bx, by] = b.world_px();
    let x0 = ax.min(bx);
    let y0 = ay.min(by);
    let x1 = (ax + a.w as i64).max(bx + b.w as i64);
    let y1 = (ay + a.h as i64).max(by + b.h as i64);
    Region::on_grid(a.px, x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
}

/// One bounding region per pixel size; the request's pixel size first, then the others from
/// fine to coarse.
fn merge(regions: &[Region], first_px: f64) -> Vec<Region> {
    let mut out: Vec<Region> = Vec::new();
    for r in regions {
        match out.iter_mut().find(|o| o.same_grid(r)) {
            Some(o) => *o = union(*o, *r),
            None => out.push(*r),
        }
    }
    out.sort_by(|a, b| {
        let ka = (a.px != first_px, a.px);
        let kb = (b.px != first_px, b.px);
        ka.partial_cmp(&kb).unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// The input regions of a chain for the output region `out`: `height` and `mask`, one region
/// per pixel size, the request's pixel size first (so `ctx.field` gives it).
pub fn plan(c: &Chain, out: Region) -> Vec<InputRequest> {
    let (lv, masks) = levels(c, c.stages.len(), out);
    let mut v = Vec::new();
    for (input, list) in [("height", &lv[0]), ("mask", &masks)] {
        for r in list.iter().copied() {
            let lod = level_of(r.px, out.px);
            v.push(InputRequest {
                input,
                region: r,
                lod,
            });
        }
    }
    v
}

/// The level of pixel size `px` above `base` (0 when equal or not a power of two).
fn level_of(px: f64, base: f64) -> u32 {
    let k = (px / base).round();
    if k >= 2.0 && (k as u64).is_power_of_two() {
        (k as u64).trailing_zeros()
    } else {
        0
    }
}

/// The input fields of a chain: every region of [`plan`] (any order).
pub struct Source {
    pub height: Vec<Arc<Field>>,
    pub mask: Vec<Arc<Field>>,
}

impl Source {
    fn pick(list: &[Arc<Field>], r: &Region, what: &str) -> Result<Field, NodeError> {
        let f = list
            .iter()
            .find(|f| f.region.contains_region(r))
            .ok_or_else(|| {
                NodeError::Contract(format!("surface: no `{what}` input covers {r:?}"))
            })?;
        crop(f, r)
    }

    fn height(&self, r: &Region) -> Result<Field, NodeError> {
        Self::pick(&self.height, r, "height")
    }

    fn mask(&self, r: &Region) -> Result<Option<Field>, NodeError> {
        if self.mask.is_empty() {
            return Ok(None);
        }
        Self::pick(&self.mask, r, "mask").map(Some)
    }
}

/// Slope and altitude weight of a stage on `r`; `h` covers `r` grown by one pixel.
fn range_weight(h: &Field, r: Region, c: &Common) -> Result<Field, NodeError> {
    let [ox, oy] = offset_in(h, &r, "height")?;
    let mut w = Field::new(FieldKind::Mask, r);
    let rw = r.w as usize;
    let px = r.px;
    let to_deg = (180.0 / std::f64::consts::PI) as f32;
    par::for_rows_mut(&mut w, |rows, band| {
        for (k, y) in rows.enumerate() {
            for (x, v) in band[k * rw..(k + 1) * rw].iter_mut().enumerate() {
                let (hx, hy) = (ox + x, oy + y as usize);
                let g = grad_at(h, hx, hy, px);
                let s = fmath::atan2(fmath::hypot(g[0], g[1]), 1.0) * to_deg;
                let z = h.data()[(hy * h.region.w as usize + hx) * h.channels as usize];
                *v = volume::range_weight(s, c.slope[0], c.slope[1], c.slope_feather)
                    * volume::range_weight(z, c.altitude[0], c.altitude[1], c.altitude_feather);
            }
        }
    });
    Ok(w)
}

/// The masked change `d` of a stage on `r` from its input `hin` (covering `r` grown by the
/// stage's reach).
fn stage_delta(
    s: &Stage,
    hin: &Field,
    r: Region,
    detail_px: f64,
    mask: Option<&Field>,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    cancel.check()?;
    let f = s.op.candidate(hin, r, detail_px, cancel)?;
    cancel.check()?;
    let weight = if s.common.unlimited() {
        None
    } else {
        Some(range_weight(hin, r, &s.common)?)
    };
    let h = crop(hin, &r)?;
    volume::masked_delta(&h, &f, mask, weight.as_ref(), s.common.strength)
}

/// The crop to `r` of the first field of `list` that covers it.
fn pick(list: &[Field], r: &Region) -> Result<Field, NodeError> {
    let f = list
        .iter()
        .find(|f| f.region.contains_region(r))
        .ok_or_else(|| NodeError::Contract(format!("surface: no stage result covers {r:?}")))?;
    crop(f, r)
}

/// Stage `k` (counted from 1) on `r`, from the results of stage `k - 1` in `prev`.
fn stage_on(
    c: &Chain,
    k: usize,
    r: Region,
    prev: &[Field],
    src: &Source,
    cancel: &Cancel,
) -> Result<Field, NodeError> {
    let s = &c.stages[k - 1];
    let o = match volume::plan(c.keep_m, r) {
        LowPassPlan::Exact { region, .. } => {
            let hin = pick(prev, &region.expand_px(s.reach(r.px)))?;
            let mask = src.mask(&region)?;
            let d = stage_delta(s, &hin, region, r.px, mask.as_ref(), cancel)?;
            let h = crop(&hin, &r)?;
            volume::preserve(&h, &d, r, c.keep_m)?
        }
        LowPassPlan::Lod { lod, region } => {
            let hin = pick(prev, &r.expand_px(s.reach(r.px)))?;
            let mask = src.mask(&r)?;
            let d = stage_delta(s, &hin, r, r.px, mask.as_ref(), cancel)?;
            let rs = supersampled(region, lod);
            let hs = pick(prev, &rs.expand_px(s.reach(rs.px)))?;
            let mask_s = src.mask(&rs)?;
            let ds = stage_delta(s, &hs, rs, rs.px, mask_s.as_ref(), cancel)?;
            let dc = pyramid::downsample(&ds, 1 << SUPERSAMPLE.min(lod))?;
            let h = crop(&hin, &r)?;
            volume::preserve_lod(&h, &d, &dc, r, c.keep_m)?
        }
    };
    Ok(o.with_unit(Unit::Metres))
}

/// The first `n` stages of `c` on `out` (the request's pixel size is `out.px`). Returns the
/// output and the input of the last stage on `out` grown by its reach (for the node's extra
/// outputs); with `n = 0` both are the source height on `out`.
pub fn run_stages(
    c: &Chain,
    n: usize,
    out: Region,
    src: &Source,
    cancel: &Cancel,
) -> Result<(Field, Field), NodeError> {
    if n == 0 {
        let h = src.height(&out)?;
        return Ok((h.clone(), h));
    }
    let (lv, _) = levels(c, n, out);
    let mut prev = lv[0]
        .iter()
        .map(|r| src.height(r))
        .collect::<Result<Vec<_>, _>>()?;
    for (k, regions) in lv.iter().enumerate().skip(1) {
        let mut cur = Vec::with_capacity(regions.len());
        for r in regions {
            cur.push(stage_on(c, k, *r, &prev, src, cancel)?);
        }
        if k == n {
            let s = &c.stages[n - 1];
            let hin = pick(&prev, &out.expand_px(s.reach(out.px)))?;
            let o = pick(&cur, &out)?;
            return Ok((o, hin));
        }
        prev = cur;
    }
    Err(NodeError::Contract("surface: empty chain".into()))
}

/// The [`Source`] of a node from its declared regions (`plan`), fetched on the thread that
/// entered `eval`. An unconnected `mask` gives no mask fields.
pub fn fetch_source(ctx: &EvalCtx, reqs: &[InputRequest]) -> Result<Source, NodeError> {
    let has_mask = ctx.field("mask").is_some();
    let mut s = Source {
        height: Vec::new(),
        mask: Vec::new(),
    };
    for q in reqs {
        match q.input {
            "height" => s.height.push(ctx.fetch("height", q.region)?),
            "mask" if has_mask => s.mask.push(ctx.fetch("mask", q.region)?),
            _ => {}
        }
    }
    Ok(s)
}

/// A one-stage chain of `op` with the node's common parameters.
pub fn single(op: Box<dyn SurfaceOp>, p: &Params) -> Result<Chain, NodeError> {
    let common = Common::from_params(p)?;
    Ok(Chain {
        stages: vec![Stage { op, common }],
        keep_m: common.keep_m,
    })
}

/// The input plan of a node whose chain is `chain` (or, when its parameters are invalid, the
/// output region alone: eval then reports the parameter error).
pub fn input_plan(chain: Result<Chain, NodeError>, out: Region) -> InputPlan {
    match chain {
        Ok(c) => InputPlan::Explicit(plan(&c, out)),
        Err(_) => InputPlan::Explicit(vec![
            InputRequest {
                input: "height",
                region: out,
                lod: 0,
            },
            InputRequest {
                input: "mask",
                region: out,
                lod: 0,
            },
        ]),
    }
}

/// Evaluate a node's chain on `ctx.region()`: the output height and the input of the last
/// stage (covering the region grown by the stage's reach).
pub fn eval_node(ctx: &EvalCtx, c: &Chain) -> Result<(Field, Field), NodeError> {
    ctx.cancelled()?;
    let out = ctx.region();
    let reqs = plan(c, out);
    let src = fetch_source(ctx, &reqs)?;
    let cancel = Cancel(ctx.cancel_handle());
    run_stages(c, c.stages.len(), out, &src, &cancel)
}

/// The masked change `d` of every stage on `out` (before the high-pass), each from the stage's
/// input on `out`: the scale the volume accuracy of plan 3.6 is measured against. `src` must
/// hold the regions of [`plan`] for `out`.
pub fn changes(
    c: &Chain,
    out: Region,
    src: &Source,
    cancel: &Cancel,
) -> Result<Vec<Field>, NodeError> {
    let mut v = Vec::new();
    for (k, s) in c.stages.iter().enumerate() {
        let (hin, _) = run_stages(c, k, out.expand_px(s.reach(out.px)), src, cancel)?;
        let mask = src.mask(&out)?;
        v.push(stage_delta(s, &hin, out, out.px, mask.as_ref(), cancel)?);
    }
    Ok(v)
}

/// The whole chain on `out`.
pub fn run(c: &Chain, out: Region, src: &Source, cancel: &Cancel) -> Result<Field, NodeError> {
    run_stages(c, c.stages.len(), out, src, cancel).map(|(o, _)| o)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::common::COMMON;

    /// A pointwise op: F(h) = h + amp * sin-like pattern of the world x.
    struct Bump(f32);
    impl SurfaceOp for Bump {
        fn halo_px(&self, _: f64) -> u32 {
            0
        }
        fn candidate(&self, h: &Field, r: Region, _: f64, _: &Cancel) -> Result<Field, NodeError> {
            let hc = crop(h, &r)?;
            Ok(Field::from_fn(FieldKind::Height, r, |x, y, _| {
                let base = hc.get(x, y, 0).unwrap_or(0.0);
                let (wx, _) = crate::common::centre(&r, x as usize, y as usize);
                base + self.0 * (((wx / 37.0).floor() as i64 & 1) as f32 - 0.5)
            }))
        }
    }

    fn chain(n: usize, keep: f64) -> Chain {
        let common = Common::from_params(&Params::defaults(&COMMON)).unwrap();
        Chain {
            stages: (0..n)
                .map(|i| Stage {
                    op: Box::new(Bump(3.0 + i as f32)),
                    common,
                })
                .collect(),
            keep_m: keep,
        }
    }

    fn source(c: &Chain, out: Region, with_mask: bool) -> Source {
        let mut s = Source {
            height: vec![],
            mask: vec![],
        };
        for q in plan(c, out) {
            let r = q.region;
            match q.input {
                "height" => {
                    s.height
                        .push(Arc::new(Field::from_fn(FieldKind::Height, r, |x, y, _| {
                            let (wx, wy) = crate::common::centre(&r, x as usize, y as usize);
                            (100.0 + 0.1 * wx + 0.05 * wy) as f32
                        })))
                }
                _ if with_mask => {
                    s.mask
                        .push(Arc::new(Field::from_fn(FieldKind::Mask, r, |x, y, _| {
                            let (wx, wy) = crate::common::centre(&r, x as usize, y as usize);
                            if fmath::hypot64(wx - 200.0, wy - 200.0) < 120.0 {
                                1.0
                            } else {
                                0.0
                            }
                        })))
                }
                _ => {}
            }
        }
        s
    }

    #[test]
    fn plan_lists_request_grid_first_and_one_region_per_grid() {
        let out = Region::on_grid(1.0, 3, 5, 64, 48);
        let c = chain(3, 10.0);
        let p = plan(&c, out);
        assert_eq!(p[0].input, "height");
        assert_eq!(p[0].region.px, 1.0);
        assert!(p[0].region.contains_region(&out.expand_px(3 * 31)));
        let c = chain(2, 200.0); // 200 px: coarse path at level 3
        let p = plan(&c, out);
        let hs: Vec<_> = p.iter().filter(|q| q.input == "height").collect();
        assert_eq!(hs.len(), 2);
        assert_eq!(hs[0].region.px, 1.0);
        // The coarse change is computed SUPERSAMPLE levels finer than level 3.
        assert_eq!(hs[1].region.px, 2.0);
        assert_eq!(hs[1].lod, 1);
    }

    #[test]
    fn chains_run_on_planned_regions_and_tiles_agree() {
        for keep in [6.0, 120.0] {
            for n in [1, 2] {
                let c = chain(n, keep);
                let out = Region::on_grid(1.0, 0, 0, 96, 64);
                let whole = run(&c, out, &source(&c, out, true), &Cancel::default()).unwrap();
                let part = Region::on_grid(1.0, 37, 11, 30, 40);
                let tile = run(&c, part, &source(&c, part, true), &Cancel::default()).unwrap();
                let cut = whole.crop(&part).unwrap();
                for (a, b) in cut.data().iter().zip(tile.data()) {
                    assert!((a - b).abs() <= 1e-4, "keep {keep} n {n}: {a} {b}");
                }
            }
        }
    }

    #[test]
    fn missing_regions_are_contract_errors() {
        let c = chain(1, 6.0);
        let out = Region::on_grid(1.0, 0, 0, 16, 16);
        let s = Source {
            height: vec![Arc::new(Field::new(FieldKind::Height, out))],
            mask: vec![],
        };
        assert!(matches!(
            run(&c, out, &s, &Cancel::default()),
            Err(NodeError::Contract(_))
        ));
        assert_eq!(level_of(4.0, 1.0), 2);
        assert_eq!(level_of(3.0, 1.0), 0);
        let u = union(
            Region::on_grid(1.0, 0, 0, 2, 2),
            Region::on_grid(1.0, 5, -1, 1, 1),
        );
        assert_eq!(u, Region::on_grid(1.0, 0, -1, 6, 3));
    }
}
