//! `surface.step_terraces`: Step Terraces (plan 3.6).
//!
//! # Method
//!
//! The terrace coordinate is `z = (h - offset - level_noise * N(p)) / step` (N: gradient fBm of
//! period `noise_scale`, three octaves, so the levels wander a little). With `u = fract(z)`
//! the candidate is `F = h + (sigmoid(u) - u) * step`, where `sigmoid` is a symmetric power
//! curve of steepness `1 + 9 * sharpness`: flat treads and steep risers, no mean bias within a
//! step. When a step spans less than about three pixels across the ground the change fades
//! out (anti-aliasing). The change goes through the volume rule ([`crate::rule`]).

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, Node};
use terrane_core::noise::fbm::{FbmMode, FbmPlan};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::{
    COMMON, Cancel, cost, fade, fbm, grad_at, metres, metres_log, noise_field, number, offset_in,
    seed_of, sigmoid,
};
use crate::rule::{self, SurfaceOp};

const SALT: u32 = 0x57E9_0001;

static PARAMS: &[ParamSpec] = &[
    metres_log("step", "Step height", (0.1, 2000.0), (2.0, 200.0), 20.0)
        .group("Terraces")
        .mutation(0.2)
        .help("Height of one terrace step, in metres."),
    number(
        "sharpness",
        "Sharpness",
        (0.0, 1.0),
        (0.0, 1.0),
        0.7,
        Unit::None,
    )
    .group("Terraces")
    .mutation(0.2)
    .help("How flat the treads and how steep the risers are. 0 leaves the slope as it is."),
    metres("offset", "Offset", (-1000.0, 1000.0), (-100.0, 100.0), 0.0)
        .group("Terraces")
        .help("Moves every terrace level up or down, in metres."),
    metres("level_noise", "Level noise", (0.0, 500.0), (0.0, 50.0), 4.0)
        .group("Variation")
        .mutation(0.2)
        .help("How far the terrace edges wander up and down, in metres."),
    metres_log(
        "noise_scale",
        "Noise scale",
        (10.0, 100_000.0),
        (100.0, 5000.0),
        800.0,
    )
    .group("Variation")
    .help("Size of the wandering of the terrace edges, in metres."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Variation")
        .help("Picks another random wandering."),
    COMMON[0],
    COMMON[1],
    COMMON[2],
    COMMON[3],
    COMMON[4],
    COMMON[5],
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Cuts the slopes into flat steps with steep risers. The step edges can wander a little. The average height is kept.",
    params: PARAMS,
    inputs: crate::common::INPUTS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: cost(930.0), // Q1b: measured, docs/perf/final/node-costs.json
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("surface.step_terraces", "Step Terraces", "surface")
};

/// The Step Terraces operation.
#[derive(Clone, Debug)]
pub struct TerracesOp {
    pub step: f32,
    pub sharpness: f32,
    pub offset: f32,
    pub level_noise: f32,
    pub noise: FbmPlan,
}

impl TerracesOp {
    /// Read the parameters; `world_seed` is the world's seed.
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let step = p.float32("step")?;
        if !(step.is_finite() && step > 0.0) {
            return Err(NodeError::bad_param("step", "must be positive"));
        }
        let seed = seed_of(p, world_seed)?;
        Ok(Self {
            step,
            sharpness: p.float32("sharpness")?.clamp(0.0, 1.0),
            offset: p.float32("offset")?,
            level_noise: p.float32("level_noise")?,
            noise: fbm(
                seed,
                SALT,
                FbmMode::Standard,
                p.float32("noise_scale")?,
                3,
                0.5,
            )?,
        })
    }

    /// The candidate at one pixel: height `h`, gradient `g`, noise value `n`.
    pub fn sample(&self, h: f32, g: [f32; 2], n: f32, detail_px: f64) -> f32 {
        let z = (h - self.offset - self.level_noise * n) / self.step;
        let u = z - z.floor();
        let (s, _) = sigmoid(u, 1.0 + 9.0 * self.sharpness);
        let q = fmath::hypot(g[0], g[1]) * detail_px as f32 / self.step;
        h + fade(q) * (s - u) * self.step
    }
}

impl SurfaceOp for TerracesOp {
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
        let noise = noise_field(&self.noise, r)?;
        cancel.check()?;
        let [ox, oy] = offset_in(h, &r, "height")?;
        let hw = h.region.w as usize;
        let hc = h.channels as usize;
        let rw = r.w as usize;
        let mut f = Field::new(FieldKind::Height, r).with_unit(Unit::Metres);
        par::for_rows_mut(&mut f, |rows, band| {
            for (k, y) in rows.enumerate() {
                let y = y as usize;
                for x in 0..rw {
                    let (hx, hy) = (ox + x, oy + y);
                    let g = grad_at(h, hx, hy, r.px);
                    band[k * rw + x] = self.sample(
                        h.data()[(hy * hw + hx) * hc],
                        g,
                        noise.data()[y * rw + x],
                        detail_px,
                    );
                }
            }
        });
        Ok(f)
    }
}

/// The Step Terraces node.
pub struct StepTerraces;

fn chain(p: &Params, seed: u64) -> Result<rule::Chain, NodeError> {
    rule::single(Box::new(TerracesOp::new(p, seed)?), p)
}

impl Node for StepTerraces {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        rule::input_plan(chain(p, w.seed), out)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        let c = chain(ctx.p(), ctx.seed())?;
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
    use terrane_core::params::ParamValue;

    #[test]
    fn steps_are_flat_with_risers_at_mid_level() {
        let p = Params::defaults(PARAMS).with("sharpness", ParamValue::Float(1.0));
        let o = TerracesOp::new(&p, 1).unwrap();
        let g = [0.2, 0.0];
        // treads at multiples of 20 m: 38..42 m all map close to 40
        for h in [38.5f32, 40.0, 41.5] {
            let f = o.sample(h, g, 0.0, 1.0);
            assert!((f - 40.0).abs() < 0.05, "{h} -> {f}");
        }
        // the riser is at 50 m
        assert!((o.sample(50.0, g, 0.0, 1.0) - 50.0).abs() < 1e-3);
        // sharpness 0 is the identity
        let p = Params::defaults(PARAMS).with("sharpness", ParamValue::Float(0.0));
        let o = TerracesOp::new(&p, 1).unwrap();
        assert!((o.sample(43.3, g, 0.0, 1.0) - 43.3).abs() < 1e-4);
        // a step under three pixels fades out
        assert_eq!(o.sample(43.3, [1.0, 0.0], 0.0, 100.0), 43.3);
    }
}
