//! `basic.blur`: Gaussian blur. Halo of 3 sigma, maskable.
//!
//! # The CPU reference (GP4a ports exactly this)
//!
//! `out = ops::blur::gaussian(height, region, radius)`: the separable Gaussian of E2 with the
//! tap table `ops::blur::gauss_taps(radius / px)` (horizontal pass first, then vertical, the
//! summation order in the `ops::blur` docs). The halo is `ops::blur::halo_px(radius, px)`
//! pixels (`ceil(3 sigma)`). Channel 0 only (the input is a height). When the halo is above
//! 512 pixels the evaluator runs the node on a coarser grid and upsamples it (plan 2.3, Halo).

use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Unit;
use terrane_core::node::Node;
use terrane_core::ops::blur;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[ParamSpec::new(
    "radius",
    "Radius",
    ParamKind::Float {
        min: 0.0,
        max: 50_000.0,
        soft_min: 10.0,
        soft_max: 1000.0,
        default: 100.0,
        step: 0.0,
        unit: Unit::Metres,
        log: true,
    },
)
.mutation(0.2)
.help("The size of the blur in metres (the standard deviation of the Gaussian). The blur reaches about three times this far.")];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Smooths the heights with a Gaussian blur. Small radii remove noise; large radii keep only the broad shapes. Cost grows with the radius.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Halo,
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 12.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 1,
    },
    ..NodeSpec::new("basic.blur", "Blur", "basic")
};

/// The radius (sigma) in metres, checked.
pub fn radius_m(p: &Params) -> Result<f64, NodeError> {
    let s = p.float("radius")?;
    if !(s.is_finite() && s >= 0.0) {
        return Err(NodeError::bad_param("radius", "must be a positive number"));
    }
    Ok(s)
}

/// The Blur node.
pub struct Blur;

impl Node for Blur {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        radius_m(p)
            .map(|s| blur::halo_px(s, px) as f64 * px)
            .unwrap_or(0.0)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let sigma = radius_m(ctx.p())?;
        let out = {
            let src = ctx
                .field("height")
                .ok_or_else(|| NodeError::MissingInput("height".into()))?;
            let src = crate::common::channel0(src);
            blur::gaussian(&src, r, sigma)?.with_unit(Unit::Metres)
        };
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
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    fn run(src: Field, r: Region, sigma: f64) -> Field {
        let p = Params::defaults(PARAMS).with("radius", ParamValue::Float(sigma));
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(&p)
            .unwrap()
            .input("height", src);
        b.run(&Blur).unwrap();
        (**b.output_field("height").unwrap()).clone()
    }

    #[test]
    fn halo_is_three_sigma_in_whole_pixels() {
        let p = Params::defaults(PARAMS).with("radius", ParamValue::Float(10.0));
        assert_eq!(Blur.halo_m(&p, 4.0, "height"), 32.0);
        let z = Params::defaults(PARAMS).with("radius", ParamValue::Float(0.0));
        assert_eq!(Blur.halo_m(&z, 4.0, "height"), 0.0);
    }

    #[test]
    fn keeps_planes_and_spreads_an_impulse_with_unit_sum() {
        let r = Region::on_grid(1.0, 5, -9, 40, 30);
        let sigma = 3.0;
        let h = blur::halo_px(sigma, 1.0);
        let plane = Field::from_fn(FieldKind::Height, r.expand_px(h), |x, y, _| {
            2.0 * x as f32 + 0.5 * y as f32
        });
        let o = run(plane, r, sigma);
        for (x, y) in [(0, 0), (20, 15), (39, 29)] {
            let e = 2.0 * (x + h) as f32 + 0.5 * (y + h) as f32;
            assert!((o.get(x, y, 0).unwrap() - e).abs() < 1e-3, "{x},{y}");
        }
        let imp = Field::from_fn(FieldKind::Height, r.expand_px(h), |x, y, _| {
            if x == 20 + h && y == 15 + h { 1.0 } else { 0.0 }
        });
        let o = run(imp, r, sigma);
        let sum: f64 = o.data().iter().map(|&v| v as f64).sum();
        assert!((sum - 1.0).abs() < 1e-5);
        assert!(o.get(20, 15, 0).unwrap() > o.get(23, 15, 0).unwrap());
        assert_eq!(o.get(20, 15, 0), o.get(20, 15, 0));
        // symmetric
        assert_eq!(o.get(17, 15, 0), o.get(23, 15, 0));
    }

    #[test]
    fn zero_radius_is_identity() {
        let r = Region::on_grid(1.0, 0, 0, 8, 8);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| (x * y) as f32);
        let o = run(f.clone(), r, 0.0);
        assert!(o.bits_eq(&f.clone().with_unit(Unit::Metres)) || o.data() == f.data());
    }
}
