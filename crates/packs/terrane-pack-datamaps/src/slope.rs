//! `datamaps.slope`: the steepness of the ground.
//!
//! The height is smoothed by a Gaussian of `scale` metres (none at 0), then the Horn gradient
//! (`ops::gradient::slope`) gives the rise over run `s`; the slope in degrees is `atan(s)`. The
//! mask is `(deg - low) / (high - low)` clamped to 0..1 (a step at `low` when `high <= low`).
//! Halo: the blur's halo plus one pixel. Exact for planes and quadratic surfaces away from the
//! blur (Horn's central differences are exact for quadratics).

use crate::common::{
    input, map1, number, scale_param, slope_deg, smoothed_surface, surface_halo_px, unit01,
};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::gradient;
use terrane_core::params::{ParamSpec, Params};
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    scale_param(0.0),
    number("low", "Low", (0.0, 90.0), (0.0, 45.0), 0.0, Unit::Degrees)
        .help("Slope in degrees where the mask starts to rise from 0."),
    number(
        "high",
        "High",
        (0.0, 90.0),
        (10.0, 90.0),
        45.0,
        Unit::Degrees,
    )
    .help("Slope in degrees where the mask reaches 1."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Shows how steep the ground is. The mask goes from 0 on flat ground to 1 at the High slope. The Slope output gives the angle in degrees.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[
        OutputSpec::new("mask", "Mask", PortKind::Mask),
        OutputSpec::new("slope", "Slope", PortKind::Scalar),
    ],
    locality: Locality::Halo,
    cost: NodeCost {
        ns_per_px: 25.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 2,
    },
    ..NodeSpec::new("datamaps.slope", "Slope", "datamaps")
};

/// The mask of a slope in degrees for the band `low..high`.
#[inline]
pub fn slope_mask(deg: f32, low: f32, high: f32) -> f32 {
    if deg.is_nan() {
        return 0.0;
    }
    if high > low {
        unit01((deg - low) / (high - low))
    } else if deg >= low {
        1.0
    } else {
        0.0
    }
}

/// The Slope node.
pub struct Slope;

impl Node for Slope {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        p.float("scale")
            .map(|s| surface_halo_px(s, px) as f64 * px)
            .unwrap_or(px)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let p = ctx.p();
        let (scale, low, high) = (p.float("scale")?, p.float32("low")?, p.float32("high")?);
        let surf = smoothed_surface(input(ctx, "height")?, r, scale)?;
        ctx.cancelled()?;
        let s = gradient::slope(&surf, r)?;
        let deg = map1(FieldKind::Scalar, Unit::Degrees, &s, slope_deg);
        if ctx.wants("mask") {
            let m = map1(FieldKind::Mask, Unit::None, &deg, |d| {
                slope_mask(d, low, high)
            });
            ctx.set("mask", m);
        }
        ctx.set("slope", deg);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::Field;
    use terrane_core::ops::fmath;
    use terrane_core::params::ParamValue;
    use terrane_core::region::Region;

    /// Paraboloid `z = a (x^2 + y^2)` around world point `c`.
    fn paraboloid(r: Region, a: f64, c: [f64; 2]) -> Field {
        Field::from_fn(FieldKind::Height, r, |x, y, _| {
            let p = r.pixel_center(x as i64, y as i64);
            let (dx, dy) = (p.x - c[0], p.y - c[1]);
            (a * (dx * dx + dy * dy)) as f32
        })
    }

    fn run(p: &Params, h: Field, r: Region) -> (Field, Field) {
        let mut b = MemBackend::new(&SPEC, r)
            .with_params(p)
            .unwrap()
            .input("height", h);
        b.run(&Slope).unwrap();
        (
            b.output_field("mask").unwrap().as_ref().clone(),
            b.output_field("slope").unwrap().as_ref().clone(),
        )
    }

    #[test]
    fn analytic_slope_of_a_paraboloid() {
        let a = 0.0005; // 1/m
        let c = [130.0, -70.0];
        let r = Region::on_grid(4.0, 10, -40, 64, 48);
        let h = paraboloid(r.expand_px(1), a, c);
        let (_, deg) = run(&Params::new(), h, r);
        let mut worst = 0.0f64;
        for y in 0..r.h {
            for x in 0..r.w {
                let p = r.pixel_center(x as i64, y as i64);
                let (dx, dy) = (p.x - c[0], p.y - c[1]);
                let want = fmath::atan64(2.0 * a * (dx * dx + dy * dy).sqrt()).to_degrees();
                worst = worst.max((deg.get(x, y, 0).unwrap() as f64 - want).abs());
            }
        }
        assert!(worst < 2e-3, "worst slope error {worst} degrees");
    }

    #[test]
    fn smoothing_keeps_a_paraboloid_slope() {
        // A Gaussian adds a constant to a quadratic, so the slope does not change.
        let a = 0.0005;
        let c = [0.0, 0.0];
        let r = Region::on_grid(4.0, -20, -20, 40, 40);
        let p = Params::new().with("scale", ParamValue::Float(12.0));
        let halo = surface_halo_px(12.0, 4.0);
        let h = paraboloid(r.expand_px(halo), a, c);
        let (_, deg) = run(&p, h, r);
        for (x, y) in [(0, 0), (20, 20), (39, 5), (7, 33)] {
            let q = r.pixel_center(x, y);
            let want = fmath::atan64(2.0 * a * (q.x * q.x + q.y * q.y).sqrt()).to_degrees();
            let got = deg.get(x as u32, y as u32, 0).unwrap() as f64;
            assert!((got - want).abs() < 0.02, "{got} vs {want}");
        }
    }

    #[test]
    fn mask_band_and_plane() {
        assert_eq!(slope_mask(0.0, 0.0, 45.0), 0.0);
        assert_eq!(slope_mask(45.0, 0.0, 45.0), 1.0);
        assert!((slope_mask(22.5, 0.0, 45.0) - 0.5).abs() < 1e-6);
        assert_eq!(slope_mask(10.0, 20.0, 20.0), 0.0);
        assert_eq!(slope_mask(20.0, 20.0, 10.0), 1.0);
        assert_eq!(slope_mask(f32::NAN, 0.0, 1.0), 0.0);
        // A 45 degree plane gives mask 1 and slope 45 everywhere.
        let r = Region::on_grid(2.0, 3, 3, 9, 7);
        let h = Field::from_fn(FieldKind::Height, r.expand_px(1), |x, _, _| 2.0 * x as f32);
        let (m, d) = run(&Params::new(), h, r);
        assert!(d.data().iter().all(|v| (v - 45.0).abs() < 1e-4));
        assert!(m.data().iter().all(|v| (v - 1.0).abs() < 1e-5));
    }

    #[test]
    fn halo_follows_the_scale() {
        let p = Params::normalize(PARAMS, &Params::new()).unwrap();
        assert_eq!(Slope.halo_m(&p, 4.0, "height"), 4.0);
        let p = p.with("scale", ParamValue::Float(20.0));
        assert_eq!(
            Slope.halo_m(&p, 4.0, "height"),
            surface_halo_px(20.0, 4.0) as f64 * 4.0
        );
    }
}
