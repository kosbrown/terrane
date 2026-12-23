//! `form3d.variant`: a variant of a fixed input (plan 3.10, Pull).
//!
//! The input is split into a **layout** (a Gaussian low-pass, `L = LP_sigma(in)`) and a
//! **detail** (`D = in - L`). The layout is warped by a smooth seeded noise; the detail is
//! "reseeded": the world is cut into square patches, and each patch copies the detail from a
//! seeded place up to **Shift** metres away (whole pixels, so the detail keeps its sharpness).
//! Neighbouring patches cross-fade over the **Blend** width. With Warp 0 and Shift 0 the output
//! equals the input.
//!
//! `out(p) = L(p + w(p)) + detail * sum_c weight_c(p) * D(p + o_c)`
//!
//! `input_regions` declares the full-resolution input on the request region grown by the
//! largest read distance (plus the low-pass halo), and for a large sigma the world-aligned
//! coarse level the low-pass reads (`ops::blur::low_pass_plan`).

use crate::common::{
    Cancel, centre_of, finite, metres, metres_log, offset_in, px_of, ratio, seed_of, smooth64,
};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::noise::fbm::{Basis, Fbm, FbmMode, FbmPlan};
use terrane_core::noise::value::{Grid, NoiseKey};
use terrane_core::ops::{blur, hash, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

static PARAMS: &[ParamSpec] = &[
    metres("warp", "Layout warp", (0.0, 2000.0), (0.0, 500.0), 150.0)
        .group("Layout")
        .help("How far the large shapes are pushed around, in metres. 0 keeps the layout.")
        .mutation(0.2),
    metres_log("warp_scale", "Warp size", (10.0, 1.0e5), (200.0, 8000.0), 1500.0)
        .group("Layout")
        .help("Size of the warp swirls in metres.")
        .mutation(0.15),
    metres_log("layout_scale", "Layout size", (1.0, 2.0e4), (10.0, 1000.0), 120.0)
        .group("Layout")
        .help("Shapes larger than this (in metres) count as layout and are warped. Smaller shapes count as detail and are reseeded.")
        .mutation(0.1),
    metres("shift", "Detail shift", (0.0, 4000.0), (0.0, 1000.0), 400.0)
        .group("Detail")
        .help("How far away each patch takes its detail from, in metres. 0 keeps the detail.")
        .mutation(0.2),
    metres_log("cell", "Patch size", (8.0, 1.0e5), (64.0, 4000.0), 600.0)
        .group("Detail")
        .help("Size of the patches that take their detail from another place, in metres.")
        .mutation(0.15),
    ratio("blend", "Blend", (0.0, 1.0), 0.5)
        .group("Detail")
        .help("Width of the cross-fade between patches, as a part of a patch.")
        .mutation(0.2),
    ratio("detail", "Detail strength", (0.0, 2.0), 1.0)
        .group("Detail")
        .help("Strength of the detail. 1 keeps it as strong as in the input.")
        .mutation(0.1),
    ParamSpec::new("seed", "Seed", ParamKind::Seed).help("Picks another variant."),
];

const INPUTS: &[InputSpec] = &[InputSpec::new("height", "Height", PortKind::Height)];
const OUTPUTS: &[OutputSpec] = &[OutputSpec::new("height", "Height", PortKind::Height)];

/// The spec of Variant.
pub static SPEC: NodeSpec = NodeSpec {
    help: "Makes a variant of a fixed height field: warps its large shapes and takes its fine \
           detail from other places. Change the seed for another variant. With Layout warp 0 \
           and Detail shift 0 the output equals the input.",
    params: PARAMS,
    inputs: INPUTS,
    outputs: OUTPUTS,
    locality: Locality::Pull,
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 180.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 3,
    },
    ..NodeSpec::new("form3d.variant", "Variant", "form3d")
};

/// The settings of a Variant node.
#[derive(Clone, Debug)]
pub struct VariantOp {
    pub warp: f64,
    pub warp_scale: f64,
    pub sigma: f64,
    pub shift: f64,
    pub cell: f64,
    pub blend: f64,
    pub detail: f64,
    pub seed: u64,
}

/// The regions a request reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VariantPlan {
    /// The layout is computed on this region (request grown by the read distance).
    pub work: Region,
    /// Full-resolution input region.
    pub fine: Region,
    /// The low-pass path.
    pub low: blur::LowPassPlan,
    /// Pixels of the largest warp read (bilinear included).
    pub warp_px: u32,
    /// Pixels of the largest detail shift.
    pub shift_px: u32,
}

const SALT_WX: u32 = 0x7A21_0001;
const SALT_WY: u32 = 0x7A21_0002;
const SALT_OX: u32 = 0x7A21_0003;
const SALT_OY: u32 = 0x7A21_0004;

impl VariantOp {
    /// The settings from normalised params and the world seed.
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let pos = |id: &str| -> Result<f64, NodeError> {
            let v = finite(p, id)?;
            if v > 0.0 {
                Ok(v)
            } else {
                Err(NodeError::bad_param(id, "must be positive"))
            }
        };
        Ok(Self {
            warp: finite(p, "warp")?.max(0.0),
            warp_scale: pos("warp_scale")?,
            sigma: pos("layout_scale")?,
            shift: finite(p, "shift")?.max(0.0),
            cell: pos("cell")?,
            blend: finite(p, "blend")?.clamp(0.0, 1.0),
            detail: finite(p, "detail")?.clamp(0.0, 2.0),
            seed: seed_of(p, world_seed)?,
        })
    }

    /// The regions read for the request region `out`.
    pub fn plan(&self, out: Region) -> VariantPlan {
        let warp_px = if self.warp > 0.0 {
            px_of(self.warp, out.px) + 2
        } else {
            0
        };
        let shift_px = px_of(self.shift, out.px);
        let work = out.expand_px(warp_px.max(shift_px));
        let low = blur::low_pass_plan(self.sigma, work);
        let fine = match low {
            blur::LowPassPlan::Exact { region, .. } => region,
            blur::LowPassPlan::Lod { .. } => work,
        };
        VariantPlan {
            work,
            fine,
            low,
            warp_px,
            shift_px,
        }
    }

    /// The input requests of `out`.
    pub fn requests(&self, out: Region) -> Vec<InputRequest> {
        let pl = self.plan(out);
        let mut v = vec![InputRequest {
            input: "height",
            region: pl.fine,
            lod: 0,
        }];
        if let blur::LowPassPlan::Lod { lod, region } = pl.low {
            v.push(InputRequest {
                input: "height",
                region,
                lod,
            });
        }
        v
    }

    /// The detail offset of patch `(cx, cy)` in whole pixels of size `px`.
    pub fn offset(&self, cx: i64, cy: i64, px: f64, max_px: u32) -> [i64; 2] {
        if self.shift <= 0.0 {
            return [0, 0];
        }
        let o = |salt: u32| {
            let u = f64::from(hash::to_unit(hash::hash(self.seed, salt, cx, cy, 0)));
            let m = (self.shift * (2.0 * u - 1.0) / px).round() as i64;
            m.clamp(-i64::from(max_px), i64::from(max_px))
        };
        [o(SALT_OX), o(SALT_OY)]
    }

    /// The two patch indices and the weight of the second along one axis at world
    /// coordinate `a` metres.
    pub fn patch_axis(&self, a: f64) -> (i64, f64) {
        let c = a / self.cell - 0.5;
        let k = c.floor();
        let t = c - k;
        let b = 0.5 * self.blend;
        (k as i64, smooth64(0.5 - b, 0.5 + b, t))
    }

    fn warp_plans(&self) -> Result<Option<(FbmPlan, FbmPlan)>, NodeError> {
        if self.warp <= 0.0 {
            return Ok(None);
        }
        let f = |salt: u32| {
            Fbm::new(
                NoiseKey::new(self.seed, salt),
                Basis::Gradient,
                FbmMode::Standard,
                self.warp_scale as f32,
                3,
                2.0,
                0.5,
            )?
            .plan()
        };
        Ok(Some((f(SALT_WX)?, f(SALT_WY)?)))
    }
}

/// Bilinear read of `f` at grid coordinates `(gx, gy)` relative to the field's pixel (0, 0)
/// centres; exact at whole numbers. Edge-clamped.
fn bilinear(f: &Field, gx: f64, gy: f64) -> f64 {
    let (x0, y0) = (gx.floor(), gy.floor());
    let (tx, ty) = (gx - x0, gy - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let g = |x: i64, y: i64| f64::from(f.get_clamped(x, y, 0));
    let a = g(x0, y0) + (g(x0 + 1, y0) - g(x0, y0)) * tx;
    let b = g(x0, y0 + 1) + (g(x0 + 1, y0 + 1) - g(x0, y0 + 1)) * tx;
    a + (b - a) * ty
}

/// The Variant node.
pub struct Variant;

impl Node for Variant {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, _w: &WorldInfo) -> InputPlan {
        match VariantOp::new(p, 0) {
            Ok(op) => InputPlan::Explicit(op.requests(out)),
            Err(_) => InputPlan::FromHalo,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let op = VariantOp::new(ctx.p(), ctx.world().seed)?;
        let r = ctx.region();
        let px = r.px;
        let pl = op.plan(r);
        let fine = ctx.fetch("height", pl.fine)?;
        let low = match pl.low {
            blur::LowPassPlan::Exact { .. } => blur::gaussian(&fine, pl.work, op.sigma)?,
            blur::LowPassPlan::Lod { region, lod } => {
                let coarse = ctx.fetch("height", region)?;
                debug_assert_eq!(region.px, px * f64::from(1u32 << lod));
                blur::low_pass_lod(&coarse, pl.work, op.sigma)?
            }
        };
        ctx.cancelled()?;
        let warp = op.warp_plans()?;
        let grid = Grid::from_region(&r)?;
        let cancel = Cancel(ctx.cancel_handle());
        let [fox, foy] = offset_in(&fine, &pl.work, "height")?;
        let [wx0, wy0] = pl.work.world_px();
        let [ox, oy] = r.world_px();
        let w = r.w as usize;
        let ww = pl.work.w as usize;
        let fw = fine.region.w as usize;
        let fdata = fine.data();
        let ldata = low.data();
        // detail input minus layout at world pixel (i, j) (inside the work region)
        let detail_at = |i: i64, j: i64| -> f64 {
            let (a, b) = ((i - wx0) as usize, (j - wy0) as usize);
            f64::from(fdata[(foy + b) * fw + fox + a]) - f64::from(ldata[b * ww + a])
        };
        let mut out = Field::new(FieldKind::Height, r).with_unit(fine.unit);
        par::for_rows_mut(&mut out, |rows, vals| {
            let mut wxs = vec![0.0f32; w];
            let mut wys = vec![0.0f32; w];
            let mut pos = Vec::with_capacity(w);
            for (k, y) in rows.enumerate() {
                if cancel.is_set() {
                    return;
                }
                if let Some((fx, fy)) = &warp {
                    pos.clear();
                    pos.extend((0..w as u32).map(|x| grid.center(x, y)));
                    fx.eval_many(&pos, &mut wxs);
                    fy.eval_many(&pos, &mut wys);
                }
                let j = oy + i64::from(y);
                for x in 0..w {
                    let i = ox + x as i64;
                    // layout, warped (grid coordinates in the work region)
                    let (dx, dy) = if warp.is_some() {
                        (
                            op.warp * f64::from(wxs[x].clamp(-1.0, 1.0)) / px,
                            op.warp * f64::from(wys[x].clamp(-1.0, 1.0)) / px,
                        )
                    } else {
                        (0.0, 0.0)
                    };
                    let lw = bilinear(&low, (i - wx0) as f64 + dx, (j - wy0) as f64 + dy);
                    // detail, reseeded by patches
                    let (cxm, cym) = centre_of(px, i, j);
                    let (kx, sx) = op.patch_axis(cxm);
                    let (ky, sy) = op.patch_axis(cym);
                    let mut d = 0.0f64;
                    for (cy, wy) in [(ky, 1.0 - sy), (ky + 1, sy)] {
                        for (cx, wxw) in [(kx, 1.0 - sx), (kx + 1, sx)] {
                            let wt = wy * wxw;
                            if wt <= 0.0 {
                                continue;
                            }
                            let [ax, ay] = op.offset(cx, cy, px, pl.shift_px);
                            d += wt * detail_at(i + ax, j + ay);
                        }
                    }
                    vals[k * w + x] = (lw + op.detail * d) as f32;
                }
            }
        });
        cancel.check()?;
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::ParamValue;

    fn terrain(r: Region) -> Field {
        let [ox, oy] = r.world_px();
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let (cx, cy) = centre_of(r.px, ox + x as i64, oy + y as i64);
            let big = 800.0
                + 600.0
                    * terrane_core::ops::fmath::sin64(cx * 0.002)
                    * terrane_core::ops::fmath::cos64(cy * 0.0015);
            let small = 15.0 * terrane_core::ops::fmath::sin64(cx * 0.09 + cy * 0.05);
            (big + small) as f32
        })
    }

    /// Runs the node on `r` with the fine (and coarse) input regions it declares.
    fn run(p: &Params, r: Region) -> Field {
        let w = WorldInfo::default();
        let pn = Params::normalize(PARAMS, p).unwrap();
        let reqs = plan_inputs(&Variant, &pn, r, &w);
        let mut b = MemBackend::new(&SPEC, r).with_params(p).unwrap();
        for q in &reqs {
            b = b.fetch_source("height", terrain(q.region));
        }
        let mut b = b.declare_plan(&Variant);
        b.run(&Variant).unwrap();
        b.output_field("height").unwrap().as_ref().clone()
    }

    #[test]
    fn zero_warp_and_shift_give_the_input() {
        let r = Region::on_grid(4.0, -20, 7, 120, 90);
        for detail in [1.0] {
            let p = Params::defaults(PARAMS)
                .with("warp", ParamValue::Float(0.0))
                .with("shift", ParamValue::Float(0.0))
                .with("detail", ParamValue::Float(detail));
            let out = run(&p, r);
            let want = terrain(r);
            for (a, b) in out.data().iter().zip(want.data()) {
                assert!((a - b).abs() <= 1e-4, "{a} {b}");
            }
        }
    }

    #[test]
    fn a_variant_differs_and_keeps_the_range() {
        let r = Region::on_grid(4.0, 0, 0, 128, 128);
        let out = run(&Params::defaults(PARAMS), r);
        let src = terrain(r);
        assert!(out.all_finite());
        let diff: f64 = out
            .data()
            .iter()
            .zip(src.data())
            .map(|(a, b)| f64::from((a - b).abs()))
            .sum::<f64>()
            / out.data().len() as f64;
        assert!(diff > 1.0, "{diff}");
        let (lo, hi) = out.min_max(0).unwrap();
        let (slo, shi) = src.min_max(0).unwrap();
        assert!(lo > slo - 100.0 && hi < shi + 100.0);
    }

    #[test]
    fn tiles_equal_the_whole_and_seeds_differ() {
        let whole = Region::on_grid(4.0, 3, 5, 100, 80);
        let p = Params::defaults(PARAMS);
        let all = run(&p, whole);
        for t in [
            Region::on_grid(4.0, 3, 5, 41, 37),
            Region::on_grid(4.0, 44, 42, 59, 43),
        ] {
            assert!(run(&p, t).bits_eq(&all.crop(&t).unwrap()));
        }
        let other = run(&p.clone().with("seed", ParamValue::Seed(77)), whole);
        assert!(!other.bits_eq(&all));
    }

    #[test]
    fn large_layout_scale_reads_a_coarse_level() {
        let p = Params::defaults(PARAMS).with("layout_scale", ParamValue::Float(800.0));
        let op = VariantOp::new(&Params::normalize(PARAMS, &p).unwrap(), 0).unwrap();
        let reqs = op.requests(Region::on_grid(4.0, 0, 0, 64, 64));
        assert_eq!(reqs.len(), 2);
        assert!(reqs[1].lod >= 2);
        assert_eq!(reqs[1].region.px, 4.0 * f64::from(1u32 << reqs[1].lod));
        // the engine run of this path is in tests/nodes.rs
    }

    #[test]
    fn patch_weights_and_offsets() {
        let p = Params::normalize(PARAMS, &Params::defaults(PARAMS)).unwrap();
        let op = VariantOp::new(&p, 1).unwrap();
        // at a patch centre the weight is all on one patch
        let (k, s) = op.patch_axis(300.0);
        assert_eq!((k, s), (0, 0.0));
        let (_, s) = op.patch_axis(600.0);
        assert!((s - 0.5).abs() < 1e-12);
        let o = op.offset(3, -4, 4.0, 100);
        assert!(o[0].abs() <= 100 && o[1].abs() <= 100);
        assert_eq!(o, op.offset(3, -4, 4.0, 100));
        assert!(VariantOp::new(&p.clone().with("cell", ParamValue::Float(0.0)), 0).is_err());
    }
}
