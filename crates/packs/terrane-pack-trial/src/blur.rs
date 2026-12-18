//! `trial.blur`: the Halo trial node. A separable box mean of radius `radius` metres (rounded
//! up to whole pixels), maskable. Sums run in f32 in a fixed order and end with one multiply by
//! `1 / (2r + 1)^2`, so the trial GPU kernel (`tests/gpu_kernels`) gives the same bits.

use crate::common::{input, metres, offset_in};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::Field;
use terrane_core::node::{Node, halo_px};
use terrane_core::ops::par;
use terrane_core::params::{ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[metres(
    "radius",
    "Radius",
    (0.0, 4000.0),
    (40.0, 400.0),
    200.0,
)];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial Halo node: box mean with a radius in metres.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Halo,
    maskable: true,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 30.0,
        mem_layers: 1,
    },
    ..NodeSpec::new("trial.blur", "Trial Blur", "trial")
};

/// The radius in pixels for pixel size `px`.
pub fn radius_px(p: &Params, px: f64) -> Result<u32, NodeError> {
    Ok(halo_px(p.float("radius")?, px))
}

/// `1 / (2 rad + 1)^2` as f32.
pub fn inv_count(rad: u32) -> f32 {
    let n = 2 * rad as u64 + 1;
    1.0 / (n * n) as f32
}

/// Box mean of channel 0 with radius `rad` pixels written on `out`; `src` covers `out` grown by
/// `rad`. Horizontal sums over the grown rows first, then vertical sums, both in f32 in index
/// order; the result is `sum * inv_count(rad)`.
pub fn box_mean(src: &Field, out: Region, rad: u32) -> Result<Field, NodeError> {
    let grown = out.expand_px(rad);
    let [ax, ay] = offset_in(&src.region, &grown, "trial.blur")?;
    let (w, gh) = (out.w as usize, grown.h as usize);
    let taps = 2 * rad as usize + 1;
    // horizontal pass: rows of the grown region, columns of the output
    let mut tmp = Field::new(src.kind, Region::on_grid(out.px, 0, 0, out.w, grown.h));
    par::for_rows_mut(&mut tmp, |rows, vals| {
        for (j, y) in rows.enumerate() {
            let row = src.row(ay + y);
            for x in 0..w {
                let base = ax as usize + x;
                let mut s = 0.0f32;
                for k in 0..taps {
                    s += row[base + k];
                }
                vals[j * w + x] = s;
            }
        }
    });
    let inv = inv_count(rad);
    let mut o = Field::new(src.kind, out).with_unit(src.unit);
    let t = tmp.data();
    par::for_rows_mut(&mut o, |rows, vals| {
        for (j, y) in rows.enumerate() {
            for x in 0..w {
                let mut s = 0.0f32;
                for k in 0..taps {
                    s += t[(y as usize + k) * w + x];
                }
                vals[j * w + x] = s * inv;
            }
        }
    });
    debug_assert_eq!(gh, tmp.h() as usize);
    Ok(o)
}

/// The Halo trial node.
pub struct TrialBlur;

impl Node for TrialBlur {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn halo_m(&self, p: &Params, px: f64, _input: &str) -> f64 {
        radius_px(p, px).map(|r| r as f64 * px).unwrap_or(0.0)
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let rad = radius_px(ctx.p(), r.px)?;
        let o = box_mean(input(ctx, "height")?, r, rad)?;
        ctx.cancelled()?;
        ctx.set("height", o);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::field::FieldKind;
    use terrane_core::params::ParamValue;

    #[test]
    fn inv_count_values() {
        assert_eq!(inv_count(0), 1.0);
        assert_eq!(inv_count(1), 1.0 / 9.0);
        assert_eq!(inv_count(2), 1.0 / 25.0);
    }

    #[test]
    fn box_mean_of_a_plane_is_the_plane_and_constants_stay() {
        let out = Region::on_grid(1.0, 10, -5, 20, 12);
        let src = Field::from_fn(FieldKind::Height, out.expand_px(3), |x, _, _| x as f32);
        let o = box_mean(&src, out, 3).unwrap();
        for y in 0..out.h {
            for x in 0..out.w {
                // the mean of a linear ramp over a symmetric window is the centre value
                let e = (x + 3) as f32;
                assert!((o.get(x, y, 0).unwrap() - e).abs() < 1e-4);
            }
        }
        let c = Field::filled(FieldKind::Height, out.expand_px(2), 7.0);
        let o = box_mean(&c, out, 2).unwrap();
        assert!(o.data().iter().all(|v| (v - 7.0).abs() < 1e-5));
        assert!(box_mean(&c, out, 3).is_err(), "source too small");
    }

    #[test]
    fn halo_is_whole_pixels_of_the_radius() {
        let p = Params::defaults(PARAMS).with("radius", ParamValue::Float(50.0));
        assert_eq!(TrialBlur.halo_m(&p, 16.0, "height"), 64.0);
        assert_eq!(radius_px(&p, 10.0).unwrap(), 5);
    }

    #[test]
    fn node_runs_on_mem_backend() {
        let r = Region::on_grid(32.0, 4, 4, 16, 16);
        let p = Params::defaults(PARAMS);
        let rad = radius_px(&p, 32.0).unwrap();
        let src = Field::from_fn(FieldKind::Height, r.expand_px(rad), |x, y, _| {
            (x * y) as f32
        });
        let mut b = MemBackend::new(&SPEC, r).input("height", src);
        b.run(&TrialBlur).unwrap();
        assert_eq!(b.output_field("height").unwrap().region, r);
    }
}
