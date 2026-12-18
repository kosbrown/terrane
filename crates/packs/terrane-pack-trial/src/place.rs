//! `trial.place`: the Pull trial node. Places the input rotated by `angle` about the world
//! centre and shifted by `offset` metres: output pixel centre `p` reads the input at
//! `q = R(-angle) (p - c - offset) + c`, bilinearly. `input_regions` declares the pixel box of
//! every `q` of the output region (plus one pixel); `eval` fetches exactly that region.
//!
//! Grid coordinates are `q / px - 0.5`; their integer part and fraction are exact in f64, so tiles
//! equal the whole bit for bit.

use crate::common::{metres, mix};
use glam::DVec2;
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind};
use terrane_core::node::{InputPlan, InputRequest, Node};
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

static PARAMS: &[ParamSpec] = &[
    ParamSpec::new("angle", "Angle", ParamKind::Angle { default: 30.0 }),
    ParamSpec::new(
        "offset",
        "Offset m",
        ParamKind::Vec2 {
            default: [400.0, -250.0],
        },
    ),
    metres("lift", "Lift", (-2000.0, 2000.0), (-200.0, 200.0), 0.0),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Trial Pull node: rotated and shifted placement of the input.",
    params: PARAMS,
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pull,
    primary: Some(("height", "height")),
    cost: NodeCost {
        ns_per_px: 15.0,
        mem_layers: 1,
    },
    ..NodeSpec::new("trial.place", "Trial Place", "trial")
};

/// The placement: `q = rot * (p - centre - offset) + centre`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    centre: DVec2,
    offset: DVec2,
    cos: f64,
    sin: f64,
}

impl Placement {
    pub fn new(p: &Params, w: &WorldInfo) -> Result<Self, NodeError> {
        let a = fmath::to_radians64(p.angle_deg("angle")?);
        let (sin, cos) = fmath::sin_cos64(-a);
        let offset = p.vec2("offset")?;
        if !(offset.is_finite() && sin.is_finite()) {
            return Err(NodeError::bad_param("offset", "must be finite"));
        }
        Ok(Self {
            centre: (w.rect.min + w.rect.max) * 0.5,
            offset,
            cos,
            sin,
        })
    }

    /// The input position read by the output position `p` (world metres).
    pub fn source(&self, p: DVec2) -> DVec2 {
        let d = p - self.centre - self.offset;
        DVec2::new(
            self.cos * d.x - self.sin * d.y,
            self.sin * d.x + self.cos * d.y,
        ) + self.centre
    }

    /// The input region on `out`'s grid that every bilinear read of `out` lies in.
    pub fn input_region(&self, out: Region) -> Region {
        let r = out.rect();
        let half = DVec2::splat(0.5 * out.px);
        let corners = [
            r.min + half,
            DVec2::new(r.max.x, r.min.y) + DVec2::new(-half.x, half.y),
            DVec2::new(r.min.x, r.max.y) + DVec2::new(half.x, -half.y),
            r.max - half,
        ];
        let (mut lo, mut hi) = (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY));
        for c in corners {
            let g = self.source(c) / out.px - 0.5;
            lo = lo.min(g);
            hi = hi.max(g);
        }
        let x0 = lo.x.floor() as i64 - 1;
        let y0 = lo.y.floor() as i64 - 1;
        let x1 = hi.x.floor() as i64 + 2;
        let y1 = hi.y.floor() as i64 + 2;
        Region::on_grid(
            out.px,
            x0,
            y0,
            (x1 - x0 + 1).clamp(1, u32::MAX as i64) as u32,
            (y1 - y0 + 1).clamp(1, u32::MAX as i64) as u32,
        )
    }
}

/// Bilinear read of `f` at world grid coordinates `g` (`q / px - 0.5`); clamps at the border.
fn bilinear(f: &Field, g: DVec2) -> f32 {
    let [fx, fy] = f.region.world_px();
    let (ix, iy) = (g.x.floor(), g.y.floor());
    let (tx, ty) = ((g.x - ix) as f32, (g.y - iy) as f32);
    let (x, y) = (ix as i64 - fx, iy as i64 - fy);
    let v = |dx: i64, dy: i64| f.get_clamped(x + dx, y + dy, 0);
    mix(mix(v(0, 0), v(1, 0), tx), mix(v(0, 1), v(1, 1), tx), ty)
}

/// The Pull trial node.
pub struct TrialPlace;

impl Node for TrialPlace {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn input_regions(&self, p: &Params, out: Region, w: &WorldInfo) -> InputPlan {
        match Placement::new(p, w) {
            Ok(pl) => InputPlan::Explicit(vec![InputRequest {
                input: "height",
                region: pl.input_region(out),
                lod: 0,
            }]),
            // Bad params: eval reports them; read the output region only.
            Err(_) => InputPlan::FromHalo,
        }
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let pl = Placement::new(ctx.p(), ctx.world())?;
        let lift = ctx.p().float32("lift")?;
        let src = ctx.fetch("height", pl.input_region(r))?;
        let [ox, oy] = r.world_px();
        let w = r.w as usize;
        let mut out = Field::new(FieldKind::Height, r).with_unit(src.unit);
        par::for_rows_mut(&mut out, |rows, vals| {
            for (j, y) in rows.enumerate() {
                for x in 0..w {
                    let p = DVec2::new(
                        ((ox + x as i64) as f64 + 0.5) * r.px,
                        ((oy + y as i64) as f64 + 0.5) * r.px,
                    );
                    let g = pl.source(p) / r.px - 0.5;
                    vals[j * w + x] = bilinear(&src, g) + lift;
                }
            }
        });
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::node::plan_inputs;
    use terrane_core::params::ParamValue;

    fn params(angle: f64, off: [f64; 2]) -> Params {
        Params::defaults(PARAMS)
            .with("angle", ParamValue::Angle(angle))
            .with("offset", ParamValue::Vec2(off))
    }

    #[test]
    fn zero_rotation_is_a_shift() {
        let w = WorldInfo::default();
        let pl = Placement::new(&params(0.0, [10.0, -4.0]), &w).unwrap();
        let q = pl.source(DVec2::new(100.0, 50.0));
        assert!((q - DVec2::new(90.0, 54.0)).length() < 1e-9);
        let out = Region::on_grid(2.0, 0, 0, 8, 8);
        let ir = pl.input_region(out);
        assert!(ir.contains_region(&Region::on_grid(2.0, -5, 2, 8, 8)));
    }

    #[test]
    fn quarter_turn_about_the_centre() {
        let w = WorldInfo::default();
        let c = (w.rect.min + w.rect.max) * 0.5;
        let pl = Placement::new(&params(90.0, [0.0, 0.0]), &w).unwrap();
        // the input is turned by +90 degrees, so output c + (1, 0) reads input c + (0, -1)
        let q = pl.source(c + DVec2::new(1.0, 0.0));
        assert!((q - (c + DVec2::new(0.0, -1.0))).length() < 1e-9);
    }

    #[test]
    fn bilinear_reads_are_exact_on_a_plane() {
        let r = Region::on_grid(1.0, -3, -3, 10, 10);
        let f = Field::from_fn(FieldKind::Height, r, |x, y, _| 2.0 * x as f32 + y as f32);
        let v = bilinear(&f, DVec2::new(0.5, 1.25));
        // grid (0.5, 1.25) is field index (3.5, 4.25)
        assert!((v - (7.0 + 4.25)).abs() < 1e-5);
    }

    #[test]
    fn declared_region_is_what_eval_fetches() {
        let w = WorldInfo::default();
        let out = Region::on_grid(16.0, 100, 200, 24, 20);
        let p = params(37.0, [123.0, 45.0]);
        let plan = plan_inputs(&TrialPlace, &p, out, &w);
        assert_eq!(plan.len(), 1);
        let src = Field::from_fn(FieldKind::Height, plan[0].region, |x, y, _| (x + y) as f32);
        let mut b = MemBackend::new(&SPEC, out)
            .with_params(&p)
            .unwrap()
            .fetch_source("height", src)
            .declare_plan(&TrialPlace);
        b.run(&TrialPlace).unwrap();
        assert!(b.output_field("height").unwrap().all_finite());
    }
}
