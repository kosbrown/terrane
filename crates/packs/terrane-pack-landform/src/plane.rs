//! `landform.plane`: a flat or tilted plane. Pointwise.
//!
//! `height = level + tan(tilt) * ((p - c) . dir)`, where `c` is the world centre and `dir` the
//! unit vector of `direction` (degrees clockwise from north: the direction the plane rises
//! towards). Every pixel is computed in f64 from its world pixel index, so tiles equal the whole
//! bit for bit.

use crate::common::{centre, num};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::{fmath, par};
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::region::Region;
use terrane_core::spec::{Locality, NodeCost, NodeSpec, OutputSpec};
use terrane_core::world::WorldInfo;

static PARAMS: &[ParamSpec] = &[
    num(
        "level",
        "Level",
        (-10_000.0, 10_000.0),
        (0.0, 2000.0),
        500.0,
        Unit::Metres,
    )
    .help("Height of the plane at the world centre, in metres.")
    .mutation(0.2),
    num("tilt", "Tilt", (0.0, 80.0), (0.0, 20.0), 0.0, Unit::Degrees)
        .help("Slope of the plane in degrees. 0 is flat.")
        .mutation(0.2),
    ParamSpec::new("direction", "Direction", ParamKind::Angle { default: 0.0 })
        .help("The direction the plane rises towards, in degrees clockwise from north.")
        .visible_when(terrane_core::params::Cond::Greater {
            param: "tilt",
            value: 0.0,
        })
        .mutation(0.2),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "A flat or tilted plane. Use it as a level base for other shapes, or as a slope.",
    params: PARAMS,
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    locality: Locality::Pointwise,
    cost: NodeCost {
        ns_per_px: 1.0, // Q1b: measured, docs/perf/final/node-costs.json
        mem_layers: 0,
    },
    ..NodeSpec::new("landform.plane", "Plane", "landform")
};

/// The plane's level and gradient (metres per metre along x and y).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlaneParams {
    pub level: f64,
    pub grad: [f64; 2],
    pub centre: [f64; 2],
}

impl PlaneParams {
    pub fn from_params(p: &Params, w: &WorldInfo) -> Result<Self, NodeError> {
        let level = p.float("level")?;
        let tilt = p.float("tilt")?.clamp(0.0, 80.0);
        let az = fmath::to_radians64(p.angle_deg("direction")?);
        let t = fmath::tan64(fmath::to_radians64(tilt));
        let (s, c) = fmath::sin_cos64(az);
        let g = [t * s, t * c];
        if !(level.is_finite() && g.iter().all(|v| v.is_finite())) {
            return Err(NodeError::bad_param("tilt", "must give a finite plane"));
        }
        let m = w.rect.center();
        Ok(Self {
            level,
            grad: g,
            centre: [m.x, m.y],
        })
    }

    /// The height at world position `(x, y)`.
    #[inline]
    pub fn at(&self, x: f64, y: f64) -> f32 {
        (self.level + self.grad[0] * (x - self.centre[0]) + self.grad[1] * (y - self.centre[1]))
            as f32
    }
}

/// The plane on `r`.
pub fn render(r: Region, pp: &PlaneParams) -> Field {
    let [ix, iy] = r.world_px();
    let w = r.w as usize;
    let xs: Vec<f64> = (0..r.w as i64).map(|x| centre(ix + x, r.px)).collect();
    let mut out = Field::new(FieldKind::Height, r);
    par::for_rows_mut(&mut out, |rows, vals| {
        for (j, y) in rows.enumerate() {
            let wy = centre(iy + y as i64, r.px);
            for (v, &wx) in vals[j * w..(j + 1) * w].iter_mut().zip(&xs) {
                *v = pp.at(wx, wy);
            }
        }
    });
    out
}

/// The Plane node.
pub struct Plane;

impl Node for Plane {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let pp = PlaneParams::from_params(ctx.p(), ctx.world())?;
        let out = render(ctx.region(), &pp);
        ctx.cancelled()?;
        ctx.set("height", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::ctx::MemBackend;
    use terrane_core::params::ParamValue;

    fn params(level: f64, tilt: f64, dir: f64) -> Params {
        Params::defaults(PARAMS)
            .with("level", ParamValue::Float(level))
            .with("tilt", ParamValue::Float(tilt))
            .with("direction", ParamValue::Angle(dir))
    }

    #[test]
    fn flat_plane_is_the_level() {
        let w = WorldInfo::default();
        let pp = PlaneParams::from_params(&params(123.0, 0.0, 40.0), &w).unwrap();
        let f = render(Region::on_grid(64.0, 3, -5, 9, 7), &pp);
        assert!(f.data().iter().all(|&v| v == 123.0));
    }

    #[test]
    fn tilt_rises_towards_the_direction() {
        let w = WorldInfo::default();
        let c = w.rect.center();
        // 45 degrees towards the east: +1 m per metre east.
        let pp = PlaneParams::from_params(&params(0.0, 45.0, 90.0), &w).unwrap();
        assert!((pp.at(c.x + 100.0, c.y) - 100.0).abs() < 1e-3);
        assert!(pp.at(c.x, c.y + 100.0).abs() < 1e-3);
        // towards the north
        let pn = PlaneParams::from_params(&params(10.0, 45.0, 0.0), &w).unwrap();
        assert!((pn.at(c.x, c.y + 50.0) - 60.0).abs() < 1e-3);
    }

    #[test]
    fn tiles_equal_the_whole_bit_for_bit() {
        let w = WorldInfo::default();
        let pp = PlaneParams::from_params(&params(300.0, 12.0, 33.0), &w).unwrap();
        let whole = Region::on_grid(16.0, 101, -77, 64, 48);
        let a = render(whole, &pp);
        for (x, y, tw, th) in [(0, 0, 17, 13), (17, 13, 47, 35)] {
            let t = Region::on_grid(16.0, 101 + x, -77 + y, tw, th);
            assert!(render(t, &pp).bits_eq(&a.crop(&t).unwrap()));
        }
    }

    #[test]
    fn node_runs_on_mem_backend() {
        let r = Region::on_grid(32.0, 0, 0, 16, 16);
        let mut b = MemBackend::new(&SPEC, r);
        b.run(&Plane).unwrap();
        let f = b.output_field("height").unwrap();
        assert_eq!(f.region, r);
        assert!(f.all_finite());
    }
}
