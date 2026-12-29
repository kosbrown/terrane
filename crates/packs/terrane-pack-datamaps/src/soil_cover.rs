//! `datamaps.soil_cover`: where loose soil lies.
//!
//! A static estimate (no simulation). On the height smoothed by `scale` metres:
//!
//! - slope factor `f = 1 - smoothstep(max_slope / 2, max_slope, slope)` (soil slides off steep
//!   ground);
//! - concavity `k = x / (1 + |x|)` with `x = curvature * radius` (general curvature, positive in
//!   hollows, where soil gathers; negative on crests, where it is thin; a soft limit to -1..1, so
//!   the map has no hard edges along the lines where the bend changes sign);
//! - flow `q = clamp(flow / full, 0, 1)` from the optional `flow` input (water brings fine
//!   material down to the valley floors);
//! - `cover = f * clamp(base + concavity * k + flow_weight * q, 0, 1)`.
//!
//! When a `sediment` or `soil_flow` map is wired (for example from an erosion node), it
//! replaces the estimate: `cover = clamp(value / full, 0, 1)` (the larger of the two if both
//! are wired). Halo: the blur's halo plus one pixel (only when the estimate is used).

use crate::common::{
    channel0, input, number, on_region, scale_param, slope_deg, smoothed_surface, surface_halo_px,
    unit01,
};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::gradient::{self, Curvature};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    number(
        "max_slope",
        "Max Slope",
        (1.0, 90.0),
        (20.0, 60.0),
        38.0,
        Unit::Degrees,
    )
    .help("Soil thins out above half of this slope and is gone at it, in degrees."),
    scale_param(60.0),
    number("base", "Base Cover", (0.0, 1.0), (0.2, 0.8), 0.5, Unit::None)
        .help("Soil cover on flat, straight ground."),
    number("concavity", "Hollows", (0.0, 2.0), (0.0, 1.5), 0.6, Unit::None)
        .help("How much more soil lies in hollows, and how much less on crests."),
    number(
        "radius",
        "Bend Radius",
        (1.0, 1.0e6),
        (20.0, 2000.0),
        150.0,
        Unit::Metres,
    )
    .help("A hollow or crest bent this tightly (radius in metres) counts half. Larger values make the effect stronger."),
    number("flow_weight", "Flow", (0.0, 2.0), (0.0, 1.0), 0.5, Unit::None)
        .help("How much soil the wired flow map adds along water courses."),
    number("full", "Full Value", (1e-6, 1e6), (0.1, 10.0), 1.0, Unit::None)
        .help("The value of a wired flow, sediment or soil flow mask that counts as full. Lower it when those masks are faint."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Estimates where loose soil lies: on gentle slopes, in hollows and along water courses, not on steep rock or sharp crests. A wired sediment or soil flow map replaces the estimate. Then only Full Value has an effect.",
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("flow", "Flow", PortKind::Mask).optional(),
        InputSpec::new("sediment", "Sediment", PortKind::Mask).optional(),
        InputSpec::new("soil_flow", "Soil Flow", PortKind::Mask).optional(),
    ],
    outputs: &[OutputSpec::new("mask", "Soil", PortKind::Mask)],
    // Bypassed, the node passes a wired sediment map through.
    primary: Some(("sediment", "mask")),
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 25.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 3,
    },
    ..NodeSpec::new("datamaps.soil_cover", "Soil Cover", "datamaps")
};

/// The settings of the estimate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Estimate {
    pub max_slope_deg: f32,
    pub base: f32,
    pub concavity: f32,
    pub radius_m: f32,
    pub flow_weight: f32,
    pub full: f32,
}

impl Estimate {
    pub fn read(p: &Params) -> Result<Self, NodeError> {
        Ok(Estimate {
            max_slope_deg: p.float32("max_slope")?,
            base: p.float32("base")?,
            concavity: p.float32("concavity")?,
            radius_m: p.float32("radius")?,
            flow_weight: p.float32("flow_weight")?,
            full: p.float32("full")?.max(1e-6),
        })
    }

    /// Cover from a slope in degrees, a general curvature (1/m) and a flow value.
    #[inline]
    pub fn cover(&self, slope_deg: f32, curvature: f32, flow: f32) -> f32 {
        let m = self.max_slope_deg;
        let f = 1.0 - fmath::smoothstep(0.5 * m, m, slope_deg);
        let k = if curvature.is_nan() {
            0.0
        } else {
            let x = curvature * self.radius_m;
            x / (1.0 + x.abs())
        };
        let q = unit01(flow / self.full);
        let c = unit01(self.base + self.concavity * k + self.flow_weight * q);
        unit01(f * c)
    }
}

/// The Soil Cover node.
pub struct SoilCover;

/// True when a replacing map (`sediment` or `soil_flow`) is wired.
fn replaced(ctx: &EvalCtx) -> bool {
    ctx.field("sediment").is_some() || ctx.field("soil_flow").is_some()
}

impl Node for SoilCover {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, input: &str) -> f64 {
        if input != "height" {
            return 0.0;
        }
        p.float("scale")
            .map(|s| surface_halo_px(s, px) as f64 * px)
            .unwrap_or(px)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let e = Estimate::read(ctx.p())?;
        let mut out = Field::new(FieldKind::Mask, r);
        let w = r.w as usize;
        if replaced(ctx) {
            let mut srcs = Vec::new();
            for id in ["sediment", "soil_flow"] {
                if let Some(f) = ctx.field(id) {
                    srcs.push(channel0(on_region(f, &r)?.as_ref()).into_owned());
                }
            }
            let full = e.full;
            par::for_rows_mut(&mut out, |rows, band| {
                let start = rows.start as usize * w;
                for (k, d) in band.iter_mut().enumerate() {
                    *d = srcs
                        .iter()
                        .map(|s| unit01(s.data()[start + k] / full))
                        .fold(0.0, f32::max);
                }
            });
        } else {
            let scale = ctx.p().float("scale")?;
            let surf = smoothed_surface(input(ctx, "height")?, r, scale)?;
            ctx.cancelled()?;
            let slope = gradient::slope(&surf, r)?;
            let curv = gradient::curvature(&surf, r, Curvature::General)?;
            let flow = match ctx.field("flow") {
                Some(f) => Some(channel0(on_region(f, &r)?.as_ref()).into_owned()),
                None => None,
            };
            ctx.cancelled()?;
            let (sd, cd) = (slope.data(), curv.data());
            let fd = flow.as_ref().map(|f| f.data());
            par::for_rows_mut(&mut out, |rows, band| {
                let start = rows.start as usize * w;
                for (k, d) in band.iter_mut().enumerate() {
                    let i = start + k;
                    let q = fd.map_or(0.0, |f| f[i]);
                    *d = e.cover(slope_deg(sd[i]), cd[i], q);
                }
            });
        }
        ctx.set("mask", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn est() -> Estimate {
        Estimate::read(&Params::normalize(PARAMS, &Params::new()).unwrap()).unwrap()
    }

    #[test]
    fn estimate_follows_slope_hollows_and_flow() {
        let e = est();
        assert_eq!(e.cover(0.0, 0.0, 0.0), 0.5);
        assert_eq!(e.cover(38.0, 0.0, 1.0), 0.0);
        assert!(e.cover(30.0, 0.0, 0.0) < 0.5);
        assert!(e.cover(5.0, 0.001, 0.0) > 0.5);
        assert!(e.cover(5.0, -0.001, 0.0) < 0.5);
        assert!(e.cover(5.0, 0.0, 1.0) > e.cover(5.0, 0.0, 0.0));
        assert_eq!(e.cover(0.0, f32::NAN, f32::NAN), 0.5);
        assert!(e.cover(0.0, 1.0, 1.0) <= 1.0);
    }

    #[test]
    fn node_estimate_and_replacement() {
        let px = 10.0;
        let r = Region::on_grid(px, 0, 0, 20, 20);
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        let halo = surface_halo_px(60.0, px);
        // A bowl: hollow, gentle in the middle.
        let h = Field::from_fn(FieldKind::Height, r.expand_px(halo), |x, y, _| {
            let dx = x as f32 - (halo + 10) as f32;
            let dy = y as f32 - (halo + 10) as f32;
            0.05 * (dx * dx + dy * dy)
        });
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", h.clone());
        b.run(&SoilCover).unwrap();
        let m = b.output_field("mask").unwrap();
        assert!(m.get(10, 10, 0).unwrap() > 0.5);
        // A wired sediment map replaces the estimate.
        let sed = Field::from_fn(FieldKind::Mask, r, |x, _, _| x as f32 / 19.0);
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p.with("full", ParamValue::Float(0.5)))
            .unwrap()
            .input("height", h)
            .input("sediment", sed);
        b.run(&SoilCover).unwrap();
        let m = b.output_field("mask").unwrap();
        assert_eq!(m.get(0, 3, 0), Some(0.0));
        assert_eq!(m.get(19, 3, 0), Some(1.0));
        assert!((m.get(5, 3, 0).unwrap() - (5.0 / 19.0) / 0.5).abs() < 1e-6);
    }

    #[test]
    fn halo_only_on_height() {
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        assert_eq!(SoilCover.halo_m(&p, 10.0, "flow"), 0.0);
        assert_eq!(
            SoilCover.halo_m(&p, 10.0, "height"),
            surface_halo_px(60.0, 10.0) as f64 * 10.0
        );
    }
}
