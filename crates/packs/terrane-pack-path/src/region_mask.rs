//! `path.region_mask`: the area inside closed curves as a mask. Pointwise.
//!
//! Inside is the even-odd rule over every closed curve (open curves are ignored). With `sd` the
//! signed distance to the nearest curve (negative inside) and `e = sd - grow`:
//! `mask = smoothstep(-px/2, feather + px/2, -e)`, so the edge is anti-aliased over one pixel and
//! `feather` fades it inwards. `invert` gives `1 - mask`. Every pixel is a function of its world
//! position only, so tiles equal the whole bit for bit.

use crate::common::{CurveIndex, FLATTEN_TOL_M, Query, centre, densify_all, num, render_query};
use terrane_core::ctx::EvalCtx;
use terrane_core::data::PortKind;
use terrane_core::error::NodeError;
use terrane_core::field::{Field, FieldKind, Unit};
use terrane_core::node::Node;
use terrane_core::ops::fmath;
use terrane_core::params::{ParamKind, ParamSpec, Params};
use terrane_core::paths::PathSet;
use terrane_core::region::Region;
use terrane_core::spec::{InputSpec, Locality, NodeCost, NodeSpec, OutputSpec};

static PARAMS: &[ParamSpec] = &[
    num(
        "feather",
        "Feather",
        (0.0, 50_000.0),
        (0.0, 500.0),
        0.0,
        Unit::Metres,
    )
    .help("Width of the soft edge inside the area, in metres. 0 gives a sharp edge.")
    .mutation(0.3),
    num(
        "grow",
        "Grow",
        (-50_000.0, 50_000.0),
        (-300.0, 300.0),
        0.0,
        Unit::Metres,
    )
    .help("Moves the edge outwards (positive) or inwards (negative), in metres.")
    .mutation(0.3),
    ParamSpec::new("invert", "Invert", ParamKind::Bool { default: false })
        .help("Gives the outside of the area instead of the inside."),
];

pub static SPEC: NodeSpec = NodeSpec {
    help: "Turns closed curves into a mask: 1 inside, 0 outside. Open curves are ignored.",
    params: PARAMS,
    inputs: &[InputSpec::new("path", "Path", PortKind::Path)],
    outputs: &[OutputSpec::new("mask", "Mask", PortKind::Mask)],
    locality: Locality::Pointwise,
    cost: NodeCost {
        ns_per_px: 15.0,
        mem_layers: 1,
    },
    ..NodeSpec::new("path.region_mask", "Region Mask", "path")
};

/// Region Mask settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaskSettings {
    pub feather: f64,
    pub grow: f64,
    pub invert: bool,
}

impl MaskSettings {
    pub fn from_params(p: &Params) -> Result<Self, NodeError> {
        Ok(Self {
            feather: p.float("feather")?.max(0.0),
            grow: p.float("grow")?,
            invert: p.bool("invert")?,
        })
    }
}

/// The mask value of a pixel of `px` metres from its curve query (`reach` = the search radius).
pub fn mask_from(q: &Query, reach: f64, s: &MaskSettings, px: f64) -> f32 {
    let d = q.hit.map_or(reach, |h| h.near.dist);
    let sd = if q.inside { -d } else { d };
    let e = sd - s.grow;
    let lo = -0.5 * px;
    let hi = s.feather + 0.5 * px;
    let m = fmath::smoothstep(lo as f32, hi as f32, (-e) as f32);
    if s.invert { 1.0 - m } else { m }
}

/// The mask at world point `p` (the per-point path).
pub fn mask_value(ix: &CurveIndex, s: &MaskSettings, px: f64, p: glam::DVec2) -> f32 {
    mask_from(&ix.query(p), ix.grid.max_dist(), s, px)
}

/// The closed curves of `set` and the search radius for pixels of `px` metres.
pub fn index_for(
    set: &PathSet,
    s: &MaskSettings,
    px: f64,
) -> Result<Option<CurveIndex>, NodeError> {
    let closed: Vec<_> = densify_all(set, FLATTEN_TOL_M)?
        .into_iter()
        .filter(|d| d.closed)
        .collect();
    if closed.is_empty() {
        return Ok(None);
    }
    let reach = s.grow.abs() + s.feather + px + 1.0;
    CurveIndex::new(closed, reach).map(Some)
}

/// The Region Mask on `r` without a context (tests, benches).
pub fn render(set: &PathSet, s: &MaskSettings, r: Region) -> Result<Field, NodeError> {
    let mut out = Field::new(FieldKind::Mask, r);
    if let Some(ix) = index_for(set, s, r.px)? {
        for y in 0..r.h {
            for x in 0..r.w {
                out.set(x, y, 0, mask_value(&ix, s, r.px, centre(&r, x, y)));
            }
        }
    } else if s.invert {
        out = Field::filled(FieldKind::Mask, r, 1.0);
    }
    Ok(out)
}

/// The Region Mask node.
pub struct RegionMask;

impl Node for RegionMask {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }

    fn eval(&self, ctx: &mut EvalCtx) -> Result<(), NodeError> {
        ctx.cancelled()?;
        let r = ctx.region();
        let s = MaskSettings::from_params(ctx.p())?;
        let set = ctx
            .paths("path")
            .ok_or_else(|| NodeError::MissingInput("path".into()))?;
        let ix = index_for(set, &s, r.px)?;
        let mut out = Field::new(FieldKind::Mask, r);
        match &ix {
            None => {
                ctx.warn("Region Mask: no closed curve, the mask is empty".into());
                if s.invert {
                    out = Field::filled(FieldKind::Mask, r, 1.0);
                }
            }
            Some(ix) => {
                let reach = ix.grid.max_dist();
                render_query(ctx, r, ix, &mut [&mut out], |x, _, _, q, rows| {
                    rows[0][x] = mask_from(&q, reach, &s, r.px);
                })?;
            }
        }
        ctx.set("mask", out);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;
    use terrane_core::ctx::MemBackend;
    use terrane_core::paths::{CurveKind, Knot, PathCurve};

    fn square(x0: f64, s: f64, closed: bool) -> PathCurve {
        PathCurve {
            knots: [(x0, x0), (x0 + s, x0), (x0 + s, x0 + s), (x0, x0 + s)]
                .iter()
                .map(|&(x, y)| Knot::at(DVec2::new(x, y)))
                .collect(),
            closed,
            kind: CurveKind::Polyline,
        }
    }

    fn settings(feather: f64, grow: f64, invert: bool) -> MaskSettings {
        MaskSettings {
            feather,
            grow,
            invert,
        }
    }

    #[test]
    fn square_area_is_filled_with_the_right_area() {
        let set = PathSet {
            paths: vec![square(16.0, 64.0, true)],
        };
        let r = Region::on_grid(1.0, 0, 0, 96, 96);
        let m = render(&set, &settings(0.0, 0.0, false), r).unwrap();
        let area: f64 = m.data().iter().map(|v| *v as f64).sum();
        assert!((area - 64.0 * 64.0).abs() < 64.0, "{area}");
        assert_eq!(m.get(48, 48, 0), Some(1.0));
        assert_eq!(m.get(2, 2, 0), Some(0.0));
        // grow by 8 m on each side
        let g = render(&set, &settings(0.0, 8.0, false), r).unwrap();
        let ga: f64 = g.data().iter().map(|v| *v as f64).sum();
        assert!(ga > 79.0 * 79.0 && ga < 81.0 * 81.0, "{ga}");
        // invert
        let i = render(&set, &settings(0.0, 0.0, true), r).unwrap();
        assert_eq!(i.get(2, 2, 0), Some(1.0));
    }

    #[test]
    fn feather_fades_inwards_and_open_curves_are_ignored() {
        let set = PathSet {
            paths: vec![square(0.0, 100.0, true), square(200.0, 10.0, false)],
        };
        let s = settings(20.0, 0.0, false);
        let ix = index_for(&set, &s, 1.0).unwrap().unwrap();
        let at = |x: f64| mask_value(&ix, &s, 1.0, DVec2::new(x, 50.0));
        assert_eq!(at(50.0), 1.0);
        assert!(at(10.0) > 0.4 && at(10.0) < 0.6);
        assert_eq!(at(-5.0), 0.0);
        assert!(at(5.0) < at(10.0) && at(10.0) < at(15.0));
        let open = PathSet {
            paths: vec![square(0.0, 10.0, false)],
        };
        assert!(index_for(&open, &s, 1.0).unwrap().is_none());
    }

    #[test]
    fn node_runs_and_tiles_match() {
        let set = PathSet {
            paths: vec![square(5.0, 40.0, true)],
        };
        let run = |r: Region| {
            let mut b = MemBackend::new(&SPEC, r).input("path", set.clone());
            b.run(&RegionMask).unwrap();
            b.output_field("mask").unwrap().as_ref().clone()
        };
        let whole = run(Region::on_grid(1.0, 0, 0, 64, 64));
        let tile = run(Region::on_grid(1.0, 13, 7, 30, 41));
        assert!(tile.bits_eq(&whole.crop(&Region::on_grid(1.0, 13, 7, 30, 41)).unwrap()));
        // no closed curve: a notice and an empty mask
        let mut b = MemBackend::new(&SPEC, Region::on_grid(1.0, 0, 0, 4, 4)).input(
            "path",
            PathSet {
                paths: vec![square(0.0, 2.0, false)],
            },
        );
        b.run(&RegionMask).unwrap();
        assert_eq!(b.warnings().len(), 1);
    }
}
