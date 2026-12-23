//! `surface.fine_detail`: Fine Detail. Band-limited noise, scaled by the slope (plan 3.6).
//!
//! # Method
//!
//! `F = h + a(slope) * N(p)`, where `N` is gradient fBm (smooth or ridged, lacunarity 2, gain
//! `roughness`) from the period `scale` down to two pixels of the request (octaves finer than
//! two pixels are left out, so the detail is band-limited and never aliases), and
//! `a = amplitude * (1 - slope_scale + slope_scale * min(1, |grad h|))`: with `slope_scale` 1
//! flat ground keeps no detail and slopes of 45 degrees and more get all of it. The change goes
//! through the volume rule ([`crate::rule`]). The node is a detail node: its finest octaves
//! depend on the pixel size.

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::{ConformanceCfg, InputPlan, Node};
use terrane_core::noise::fbm::FbmMode;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

use crate::common::{
    COMMON, Cancel, cost, fbm, grad_at, metres, metres_log, noise_field, number, offset_in, seed_of,
};
use crate::rule::{self, SurfaceOp};

const SALT: u32 = 0xF1DE_0001;
/// The most octaves of the detail noise.
pub const MAX_OCTAVES: u32 = 12;

static KINDS: &[(&str, &str)] = &[("smooth", "Smooth"), ("ridged", "Ridged")];

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new(
        "kind",
        "Kind",
        ParamKind::Enum {
            options: KINDS,
            default: "smooth",
        },
    )
    .group("Detail")
    .help("Smooth gives rounded bumps; Ridged gives sharp little crests."),
    metres_log("scale", "Scale", (0.5, 5000.0), (2.0, 200.0), 25.0)
        .group("Detail")
        .mutation(0.2)
        .help("Size of the largest detail, in metres. Smaller detail is added down to the pixel size."),
    metres("amplitude", "Amplitude", (0.0, 500.0), (0.0, 20.0), 1.5)
        .group("Detail")
        .mutation(0.2)
        .help("Height of the detail, in metres."),
    number("roughness", "Roughness", (0.0, 1.0), (0.3, 0.7), 0.5, Unit::None)
        .group("Detail")
        .mutation(0.2)
        .help("How strong the small detail is against the large detail."),
    number("slope_scale", "Slope scale", (0.0, 1.0), (0.0, 1.0), 0.7, Unit::None)
        .group("Detail")
        .mutation(0.2)
        .help("How much more detail steep ground gets than flat ground. 0 gives the same detail everywhere."),
    ParamSpec::new("seed", "Seed", ParamKind::Seed)
        .group("Detail")
        .help("Picks another random detail."),
    COMMON[0],
    COMMON[1],
    COMMON[2],
    COMMON[3],
    COMMON[4],
    COMMON[5],
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Adds fine bumps down to the pixel size. Steep ground can get more detail than flat ground. The average height is kept.",
    params: PARAMS,
    inputs: crate::common::INPUTS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: cost(240.0), // Q1b: measured, docs/perf/final/node-costs.json
    detail: true,
    // Volume rule: the Output-adjust group (HL18) would break it.
    output_adjust: false,
    ..NodeSpec::new("surface.fine_detail", "Fine Detail", "surface")
};

/// The Fine Detail operation.
#[derive(Clone, Debug)]
pub struct DetailOp {
    /// The `kind` parameter: smooth (standard) or ridged fBm.
    pub mode: FbmMode,
    pub scale: f32,
    pub amplitude: f32,
    pub roughness: f32,
    pub slope_scale: f32,
    pub seed: u64,
}

/// Octaves from the period `scale` down to two pixels of `detail_px` (0: no detail fits).
pub fn octaves_for(scale: f64, detail_px: f64) -> u32 {
    if !(scale.is_finite() && detail_px > 0.0) || scale < 2.0 * detail_px {
        return 0;
    }
    let n = fmath::log2_64(scale / (2.0 * detail_px)).floor() as i64 + 1;
    n.clamp(1, MAX_OCTAVES as i64) as u32
}

impl DetailOp {
    /// Read the parameters; `world_seed` is the world's seed.
    pub fn new(p: &Params, world_seed: u64) -> Result<Self, NodeError> {
        let scale = p.float32("scale")?;
        if !(scale.is_finite() && scale > 0.0) {
            return Err(NodeError::bad_param("scale", "must be positive"));
        }
        Ok(Self {
            mode: if p.choice("kind")? == "ridged" {
                FbmMode::Ridged
            } else {
                FbmMode::Standard
            },
            scale,
            amplitude: p.float32("amplitude")?,
            roughness: p.float32("roughness")?.clamp(0.0, 1.0),
            slope_scale: p.float32("slope_scale")?.clamp(0.0, 1.0),
            seed: seed_of(p, world_seed)?,
        })
    }
}

impl SurfaceOp for DetailOp {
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
        let [ox, oy] = offset_in(h, &r, "height")?;
        let n = octaves_for(self.scale as f64, detail_px);
        let noise = if n > 0 {
            Some(noise_field(
                &fbm(self.seed, SALT, self.mode, self.scale, n, self.roughness)?,
                r,
            )?)
        } else {
            None
        };
        cancel.check()?;
        let hw = h.region.w as usize;
        let hc = h.channels as usize;
        let rw = r.w as usize;
        par::for_rows_mut(&mut f, |rows, band| {
            for (k, y) in rows.enumerate() {
                let y = y as usize;
                for x in 0..rw {
                    let (hx, hy) = (ox + x, oy + y);
                    let hv = h.data()[(hy * hw + hx) * hc];
                    let v = match &noise {
                        Some(nf) => {
                            let g = grad_at(h, hx, hy, r.px);
                            let s = fmath::hypot(g[0], g[1]).min(1.0);
                            let a =
                                self.amplitude * (1.0 - self.slope_scale + self.slope_scale * s);
                            hv + a * nf.data()[y * rw + x]
                        }
                        None => hv,
                    };
                    band[k * rw + x] = v;
                }
            }
        });
        Ok(f)
    }
}

/// The Fine Detail node.
pub struct FineDetail;

fn chain(p: &Params, seed: u64) -> Result<rule::Chain, NodeError> {
    rule::single(Box::new(DetailOp::new(p, seed)?), p)
}

impl Node for FineDetail {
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
    fn octaves_stop_at_two_pixels() {
        assert_eq!(octaves_for(25.0, 1.0), 4); // 25, 12.5, 6.25, 3.1
        assert_eq!(octaves_for(25.0, 12.5), 1);
        assert_eq!(octaves_for(25.0, 13.0), 0);
        assert_eq!(octaves_for(1e9, 0.001), MAX_OCTAVES);
    }

    #[test]
    fn flat_ground_gets_less_detail_and_amplitude_bounds_it() {
        let p = Params::defaults(PARAMS).with("slope_scale", ParamValue::Float(1.0));
        let o = DetailOp::new(&p, 1).unwrap();
        let r = Region::on_grid(1.0, 0, 0, 32, 32);
        let flat = Field::filled(FieldKind::Height, r.expand_px(1), 100.0);
        let f = o.candidate(&flat, r, 1.0, &Cancel::default()).unwrap();
        assert!(f.data().iter().all(|&v| v == 100.0));
        let steep = Field::from_fn(FieldKind::Height, r.expand_px(1), |x, _, _| 2.0 * x as f32);
        let f = o.candidate(&steep, r, 1.0, &Cancel::default()).unwrap();
        let mut moved = 0.0f32;
        for y in 0..32 {
            for x in 0..32 {
                let d = f.get(x, y, 0).unwrap() - 2.0 * (x + 1) as f32;
                assert!(d.abs() <= 1.5 + 1e-3);
                moved = moved.max(d.abs());
            }
        }
        assert!(moved > 0.2);
    }
}
