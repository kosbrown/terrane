//! `surface.rock_layers`: Rock Layers (strata). Tilted, folded beds with hard and soft layers
//! and shaped risers (plan 3.6).
//!
//! # Method
//!
//! The strata coordinate of a pixel is `s = h + tan(tilt) (p . dip) + fold * N_fold(p) +
//! distortion * N_warp(p)` (metres; `p` the world position, `dip` the unit vector of the dip
//! direction, `N` gradient fBm). Layer `i` spans `b_i <= s / thickness < b_(i+1)` with
//! `b_i = i + 0.45 variation hash(i)` (so layers differ in thickness and never overlap). A layer
//! is hard when `hash(i) < hard_ratio`. Inside a layer, with `u` the position in the layer
//! (0..1), the candidate height is remapped by a symmetric sigmoid of steepness
//! `p = 1 + 8 riser` (hard) or `1 + riser` (soft): `F = h + (sigmoid(u) - u) * layer thickness`.
//! Hard layers make a steep riser between two flat benches; soft layers stay close to the
//! slope. The sigmoid is symmetric, so the change has no mean bias within a layer.
//!
//! Anti-aliasing: when a layer spans less than about three pixels across the ground
//! (`|grad s| px / thickness` above 0.35) the change fades out, so far views do not alias.
//!
//! Outputs besides `height` (from the input height): `layer_id` (the layer index, nearest
//! upsampling), `riser` (1 on the steep part of a hard layer), `hardness` (per layer: 0.6..1
//! hard, 0..0.4 soft; layers too thin to see blend to the mean). The change goes through the
//! volume rule ([`crate::rule`]).
//!
//! Resolution coherence (rule 4) is tested by the pack itself (`tests/nodes.rs`) on every
//! output but `layer_id`: an id map cannot be box-filtered.

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, Node};
use terrane_core::noise::fbm::{FbmMode, FbmPlan};
use terrane_core::ops::hash::{hash, hash_unit, to_signed};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec, Upsample};
use terrane_core::world::WorldInfo;

use crate::common::{
    COMMON, Cancel, centre, cost, fade, fbm, grad_at, metres, metres_log, noise_field, number,
    offset_in, seed_of, sigmoid,
};
use crate::rule::{self, SurfaceOp};

const SALT_BOUND: u32 = 0x5157_0001;
const SALT_HARD: u32 = 0x5157_0002;
const SALT_HARDNESS: u32 = 0x5157_0003;
const SALT_FOLD: u32 = 0x5157_0004;
const SALT_WARP: u32 = 0x5157_0005;

static PARAMS: &[ParamSpec] = &[
    metres_log("thickness", "Thickness", (0.5, 2000.0), (5.0, 200.0), 30.0)
        .group("Layers")
        .mutation(0.2)
        .help("Average thickness of one layer, in metres."),
    number(
        "variation",
        "Variation",
        (0.0, 1.0),
        (0.0, 1.0),
        0.5,
        Unit::None,
    )
    .group("Layers")
    .mutation(0.2)
    .help("How much the layers differ in thickness."),
    number(
        "hard_ratio",
        "Hard layers",
        (0.0, 1.0),
        (0.0, 1.0),
        0.4,
        Unit::None,
    )
    .group("Layers")
    .mutation(0.2)
    .help("Share of hard layers. Hard layers form steep risers; soft layers form gentle slopes."),
    number(
        "riser",
        "Riser sharpness",
        (0.0, 1.0),
        (0.0, 1.0),
        0.7,
        Unit::None,
    )
    .group("Layers")
    .mutation(0.2)
    .help("How steep the risers of the hard layers are."),
    number("tilt", "Tilt", (0.0, 60.0), (0.0, 20.0), 4.0, Unit::Degrees)
        .group("Shape")
        .mutation(0.3)
        .help("How steeply the layers dip, in degrees."),
    ParamSpec::new(
        "dip_direction",
        "Dip direction",
        ParamKind::Angle { default: 90.0 },
    )
    .group("Shape")
    .mutation(0.3)
    .help("The compass direction the layers dip towards (degrees clockwise from north)."),
    metres(
        "fold_amount",
        "Fold amount",
        (0.0, 2000.0),
        (0.0, 200.0),
        40.0,
    )
    .group("Shape")
    .mutation(0.3)
    .help("How far the layers bend up and down, in metres."),
    metres_log(
        "fold_scale",
        "Fold scale",
        (50.0, 100_000.0),
        (500.0, 10_000.0),
        3000.0,
    )
    .group("Shape")
    .help("The size of the folds, in metres."),
    metres("distortion", "Distortion", (0.0, 500.0), (0.0, 50.0), 6.0)
        .group("Shape")
        .mutation(0.3)
        .help("Small wiggles of the layer edges, in metres."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Shape")
        .help("Picks another random layer pattern."),
    COMMON[0],
    COMMON[1],
    COMMON[2],
    COMMON[3],
    COMMON[4],
    COMMON[5],
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Cuts the ground into rock layers. Hard layers form steep risers between flat benches, soft layers form gentle slopes. The layers can tilt and fold. The average height is kept.",
    params: PARAMS,
    inputs: crate::common::INPUTS,
    outputs: &[
        OutputSpec::new("height", "Height", PortKind::Height),
        OutputSpec::new("layer_id", "Layer id", PortKind::Scalar).upsample(Upsample::Nearest),
        OutputSpec::new("riser", "Riser", PortKind::Mask),
        OutputSpec::new("hardness", "Hardness", PortKind::Mask),
    ],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: cost(5100.0), // Q1b: measured, docs/perf/final/node-costs.json
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("surface.rock_layers", "Rock Layers", "surface")
};

/// The Rock Layers operation.
#[derive(Clone, Debug)]
pub struct LayersOp {
    pub thickness: f64,
    pub variation: f32,
    pub hard_ratio: f32,
    pub riser: f32,
    /// `tan(tilt) * dip` (east, north).
    pub tilt: [f64; 2],
    pub fold_amount: f32,
    pub distortion: f32,
    pub fold: FbmPlan,
    pub warp: FbmPlan,
    pub seed: u64,
}

/// One pixel of the layer model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerSample {
    /// The candidate height.
    pub height: f32,
    pub layer: i64,
    pub hard: bool,
    /// 0..1, 1 on the steep part of a hard layer.
    pub riser: f32,
    pub hardness: f32,
}

impl LayersOp {
    /// Read the parameters; `world_seed` is the world's seed (`ctx.seed()`).
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let thickness = p.float("thickness")?;
        if !(thickness.is_finite() && thickness > 0.0) {
            return Err(NodeError::bad_param("thickness", "must be positive"));
        }
        let seed = seed_of(p, world_seed)?;
        let tilt = fmath::to_radians64(p.float("tilt")?.clamp(0.0, 89.0));
        let (ts, tc) = fmath::sin_cos64(tilt);
        let t = ts / tc;
        let (ds, dc) = fmath::sin_cos64(fmath::to_radians64(p.angle_deg("dip_direction")?));
        let fold_scale = p.float32("fold_scale")?;
        Ok(Self {
            thickness,
            variation: p.float32("variation")?.clamp(0.0, 1.0),
            hard_ratio: p.float32("hard_ratio")?,
            riser: p.float32("riser")?.clamp(0.0, 1.0),
            tilt: [t * ds, t * dc],
            fold_amount: p.float32("fold_amount")?,
            distortion: p.float32("distortion")?,
            fold: fbm(seed, SALT_FOLD, FbmMode::Standard, fold_scale, 3, 0.5)?,
            warp: fbm(
                seed,
                SALT_WARP,
                FbmMode::Standard,
                (thickness as f32 * 12.0).max(1.0),
                3,
                0.5,
            )?,
            seed,
        })
    }

    /// Lower boundary of layer `i` in layer units.
    fn boundary(&self, i: i64) -> f64 {
        i as f64
            + 0.45 * self.variation as f64 * to_signed(hash(self.seed, SALT_BOUND, i, 0, 0)) as f64
    }

    /// The layer holding the coordinate `sp` (layer units) and its two boundaries.
    pub fn locate(&self, sp: f64) -> (i64, f64, f64) {
        let i0 = sp.floor() as i64;
        let b0 = self.boundary(i0);
        if sp < b0 {
            return (i0 - 1, self.boundary(i0 - 1), b0);
        }
        let b1 = self.boundary(i0 + 1);
        if sp >= b1 {
            (i0 + 1, b1, self.boundary(i0 + 2))
        } else {
            (i0, b0, b1)
        }
    }

    /// The model at one pixel: input height `h`, its gradient `g`, world position `(x, y)`,
    /// fold and warp noise values, detail pixel size.
    #[allow(clippy::too_many_arguments)]
    pub fn sample(
        &self,
        h: f32,
        g: [f32; 2],
        x: f64,
        y: f64,
        n_fold: f32,
        n_warp: f32,
        detail_px: f64,
    ) -> LayerSample {
        let s = h as f64
            + self.tilt[0] * x
            + self.tilt[1] * y
            + (self.fold_amount * n_fold) as f64
            + (self.distortion * n_warp) as f64;
        let sp = s / self.thickness;
        let (i, b0, b1) = self.locate(sp);
        let width = (b1 - b0).max(1e-9);
        let u = ((sp - b0) / width) as f32;
        let hard = hash_unit(self.seed, SALT_HARD, i, 0, 0) < self.hard_ratio;
        let p = if hard {
            1.0 + 8.0 * self.riser
        } else {
            1.0 + self.riser
        };
        let (sv, sd) = sigmoid(u, p);
        let gs = [g[0] as f64 + self.tilt[0], g[1] as f64 + self.tilt[1]];
        let q = (fmath::hypot64(gs[0], gs[1]) * detail_px / (self.thickness * width)) as f32;
        let f = fade(q);
        let height = h + f * (sv - u) * (width * self.thickness) as f32;
        // the riser band is narrower than the layer: it needs about five pixels per layer
        let fr = 1.0 - fmath::smoothstep(0.08, 0.2, q);
        let riser = if hard && p > 1.0 {
            fr * fmath::saturate((sd - 1.0) / (p - 1.0))
        } else {
            0.0
        };
        // the hardness is averaged over the layers one pixel spans (a box filter in strata
        // units), so it does not alias
        let span = fmath::hypot64(gs[0], gs[1]) * detail_px / self.thickness;
        LayerSample {
            height,
            layer: i,
            hard,
            riser,
            hardness: self.hardness_over(sp - 0.5 * span, sp + 0.5 * span, i),
        }
    }

    /// The hardness of layer `i`: 0.6..1 for a hard layer, 0..0.4 for a soft one.
    pub fn hardness_of(&self, i: i64) -> f32 {
        let hv = hash_unit(self.seed, SALT_HARDNESS, i, 0, 0);
        if hash_unit(self.seed, SALT_HARD, i, 0, 0) < self.hard_ratio {
            0.6 + 0.4 * hv
        } else {
            0.4 * hv
        }
    }

    /// The mean hardness over the strata interval `lo..hi` (layer units); `i` is the layer at
    /// its centre. Intervals over 16 layers give the expected mean.
    fn hardness_over(&self, lo: f64, hi: f64, i: i64) -> f32 {
        let len = hi - lo;
        if len.is_nan() || len <= 1e-6 {
            return self.hardness_of(i);
        }
        if len > 16.0 {
            let r = self.hard_ratio.clamp(0.0, 1.0);
            return 0.8 * r + 0.2 * (1.0 - r);
        }
        let (mut k, _, mut top) = self.locate(lo);
        let mut acc = 0.0f64;
        let mut at = lo;
        loop {
            let end = top.min(hi);
            acc += (end - at) * self.hardness_of(k) as f64;
            if top >= hi {
                break;
            }
            at = top;
            k += 1;
            top = self.boundary(k + 1);
        }
        (acc / len) as f32
    }

    /// Every pixel of `r` from `h` (covering `r` grown by 1): calls `put(x, y, sample)` per row
    /// band through `ops::par`.
    fn render(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        outs: &mut [&mut Field],
        cancel: &Cancel,
        put: impl Fn(&LayerSample, &mut [&mut [f32]], usize) + Sync,
    ) -> Result<(), NodeError> {
        let fold = noise_field(&self.fold, r)?;
        let warp = noise_field(&self.warp, r)?;
        let [ox, oy] = offset_in(h, &r, "height")?;
        let hw = h.region.w as usize;
        let rw = r.w as usize;
        par::for_rows_mut_n(outs, |rows, bands| {
            if cancel.is_set() {
                return;
            }
            for (k, y) in rows.enumerate() {
                let y = y as usize;
                for x in 0..rw {
                    let (hx, hy) = (ox + x, oy + y);
                    let hv = h.data()[(hy * hw + hx) * h.channels as usize];
                    let g = grad_at(h, hx, hy, r.px);
                    let (wx, wy) = centre(&r, x, y);
                    let i = y * rw + x;
                    let s = self.sample(hv, g, wx, wy, fold.data()[i], warp.data()[i], detail_px);
                    put(&s, bands, k * rw + x);
                }
            }
        });
        cancel.check()
    }

    /// The extra outputs on `r` from the input height `h` (covering `r` grown by 1):
    /// `layer_id`, `riser`, `hardness`.
    pub fn extras(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<[Field; 3], NodeError> {
        let mut id = Field::new(FieldKind::Scalar, r).with_unit(Unit::Count);
        let mut riser = Field::new(FieldKind::Mask, r);
        let mut hard = Field::new(FieldKind::Mask, r);
        self.render(
            h,
            r,
            detail_px,
            &mut [&mut id, &mut riser, &mut hard],
            cancel,
            |s, b, i| {
                b[0][i] = s.layer as f32;
                b[1][i] = s.riser;
                b[2][i] = s.hardness;
            },
        )?;
        Ok([id, riser, hard])
    }
}

impl SurfaceOp for LayersOp {
    fn halo_px(&self, _px: f64) -> u32 {
        1
    }

    fn candidate(
        &self,
        h: &Field,
        r: Region,
        detail_px: f64,
        cancel: &Cancel,
    ) -> Result<Field, NodeError> {
        let mut f = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        self.render(h, r, detail_px, &mut [&mut f], cancel, |s, b, i| {
            b[0][i] = s.height;
        })?;
        Ok(f)
    }
}

/// The Rock Layers node.
pub struct RockLayers;

fn chain(p: &Params, seed: u64) -> Result<rule::Chain, NodeError> {
    rule::single(Box::new(LayersOp::new(p, seed)?), p)
}

impl Node for RockLayers {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        rule::input_plan(chain(p, w.seed), out)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let op = LayersOp::new(ctx.p(), ctx.seed())?;
        let c = rule::single(Box::new(op.clone()), ctx.p())?;
        let (out, hin) = rule::eval_node(ctx, &c)?;
        let r = ctx.region();
        let cancel = crate::common::Cancel(ctx.cancel_handle());
        let [id, riser, hard] = op.extras(&hin, r, r.px, &cancel)?;
        ctx.set("height", out);
        ctx.set("layer_id", id);
        ctx.set("riser", riser);
        ctx.set("hardness", hard);
        Ok(())
    }

    fn conformance(&self) -> ConformanceCfg {
        // rule 4 on the outputs except the id map: tests/nodes.rs
        ConformanceCfg {
            volume: true,
            coherence_rms: None,
            ..ConformanceCfg::for_locality(SPEC.locality)
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::params::ParamValue;

    fn op(p: Params) -> LayersOp {
        LayersOp::new(&p, 7).unwrap()
    }

    #[test]
    fn layers_are_contiguous_and_ordered() {
        let o = op(Params::defaults(PARAMS));
        let mut prev = o.locate(-50.0);
        for k in -4990..5000 {
            let sp = k as f64 * 0.01;
            let l = o.locate(sp);
            assert!(l.1 <= sp && sp < l.2, "{sp} {l:?}");
            assert!(l.0 == prev.0 || l.0 == prev.0 + 1);
            prev = l;
        }
    }

    #[test]
    fn flat_tilt_free_ground_is_terraced_by_hard_layers() {
        let p = Params::defaults(PARAMS)
            .with("tilt", ParamValue::Float(0.0))
            .with("fold_amount", ParamValue::Float(0.0))
            .with("distortion", ParamValue::Float(0.0))
            .with("hard_ratio", ParamValue::Float(1.0))
            .with("variation", ParamValue::Float(0.0));
        let o = op(p);
        // a gentle slope: the candidate is a staircase with flat benches
        let g = [0.1, 0.0];
        let a = o.sample(301.0, g, 0.0, 0.0, 0.0, 0.0, 1.0);
        let b = o.sample(302.0, g, 0.0, 0.0, 0.0, 0.0, 1.0);
        assert!((a.height - b.height).abs() < 0.2, "bench {a:?} {b:?}");
        assert!(a.hard && a.hardness >= 0.6);
        let mid = o.sample(315.0, g, 0.0, 0.0, 0.0, 0.0, 1.0);
        assert!(mid.riser > 0.9, "{mid:?}");
        assert_eq!(mid.layer, 10);
        // far away (coarse pixels): no change
        let far = o.sample(301.0, g, 0.0, 0.0, 0.0, 0.0, 1000.0);
        assert_eq!(far.height, 301.0);
    }

    #[test]
    fn soft_layers_change_little() {
        let p = Params::defaults(PARAMS).with("hard_ratio", ParamValue::Float(0.0));
        let o = op(p);
        for k in 0..100 {
            let s = o.sample(k as f32 * 0.7, [0.05, 0.0], 0.0, 0.0, 0.0, 0.0, 1.0);
            assert!((s.height - k as f32 * 0.7).abs() < 0.2 * 30.0 * 1.45);
            assert_eq!(s.riser, 0.0);
            assert!(s.hardness < 0.4);
        }
    }

    #[test]
    fn rejects_bad_thickness() {
        let mut p = Params::defaults(PARAMS);
        p.set("thickness", ParamValue::Float(0.0));
        assert!(LayersOp::new(&p, 1).is_err());
    }
}
